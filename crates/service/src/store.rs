use crate::{Error, InventorySnapshot, Policy, Result};
use deadpool_postgres::{Manager, ManagerConfig, Pool, RecyclingMethod, Runtime, Transaction};
use eqty_faucet_protocol::*;
use hmac::{Hmac, Mac};
use sha2::{Digest, Sha256};
use std::{
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
    time::Duration,
};
use tokio::sync::Semaphore;
use tokio_postgres::{NoTls, Row};
use uuid::Uuid;

type HmacSha256 = Hmac<Sha256>;
const MIGRATIONS: &[&str] = &[
    include_str!("../migrations/0001.sql"),
    include_str!("../migrations/0002.sql"),
];

#[derive(Clone)]
pub struct Service {
    pub(crate) pool: Pool,
    pub(crate) policy: Arc<Policy>,
    schema: &'static str,
    pub(crate) native_reward: Option<NativeReward>,
    key: Arc<[u8; 32]>,
    verifiers: Arc<Semaphore>,
    verifier_limit: usize,
    verifications: Arc<AtomicU64>,
}

pub(crate) fn amount(row: &Row, column: &str) -> Result<Amount> {
    row.get::<_, String>(column)
        .parse()
        .map_err(|_| Error::new(ErrorCode::Internal))
}

fn digest(token: &str) -> Vec<u8> {
    let mut h = Sha256::new();
    h.update(b"eqty-faucet/session/v1\0");
    h.update(token.as_bytes());
    h.finalize().to_vec()
}

fn secret() -> Result<[u8; 32]> {
    let mut bytes = [0; 32];
    getrandom::fill(&mut bytes).map_err(|_| Error::new(ErrorCode::Internal))?;
    Ok(bytes)
}

pub(crate) fn budget_windows(now: i64, expires: i64) -> Vec<(i64, i64)> {
    let mut windows = Vec::new();
    for period in [3600, 86400] {
        let mut start = now / period * period;
        while start < expires {
            windows.push((period, start));
            start += period;
        }
    }
    windows
}

impl Service {
    /// Use a dedicated database. NoTls requires a local socket/private database network.
    pub async fn connect(
        database_url: &str,
        policy: Policy,
        key: [u8; 32],
        verifier_limit: usize,
    ) -> Result<Self> {
        Self::connect_schema(database_url, policy, key, verifier_limit, "public").await
    }

    pub(crate) async fn connect_schema(
        database_url: &str,
        policy: Policy,
        key: [u8; 32],
        verifier_limit: usize,
        schema: &'static str,
    ) -> Result<Self> {
        policy.validate()?;
        if !(1..=64).contains(&verifier_limit) || key.iter().all(|b| *b == 0) {
            return Err(Error::configuration());
        }
        let mut pg: tokio_postgres::Config =
            database_url.parse().map_err(|_| Error::configuration())?;
        pg.connect_timeout(Duration::from_secs(5));
        if !["public", "eqty", "eth"].contains(&schema) {
            return Err(Error::configuration());
        }
        pg.options(format!("-c search_path={schema} -c statement_timeout=5000 -c lock_timeout=3000 -c idle_in_transaction_session_timeout=10000"));
        let manager = Manager::from_config(
            pg,
            NoTls,
            ManagerConfig {
                recycling_method: RecyclingMethod::Verified,
            },
        );
        let pool = Pool::builder(manager)
            .runtime(Runtime::Tokio1)
            .max_size(16)
            .wait_timeout(Some(Duration::from_secs(3)))
            .build()
            .map_err(|_| Error::configuration())?;
        let service = Self {
            pool,
            schema,
            native_reward: None,
            policy: Arc::new(policy),
            key: Arc::new(key),
            verifiers: Arc::new(Semaphore::new(verifier_limit)),
            verifier_limit,
            verifications: Arc::new(AtomicU64::new(0)),
        };
        tokio::task::spawn_blocking(|| {
            let mut seed = [0; 32];
            let input = b"This is a test seed for hashwx";
            seed[..input.len()].copy_from_slice(input);
            let native = eqty_faucet_pow::NativeHash::new(eqty_faucet_pow::Mode::Compiled, &seed)
                .map_err(|_| Error::configuration())?;
            if native.hash(0) != 0x973684176f8ee362 {
                return Err(Error::configuration());
            }
            Ok(())
        })
        .await
        .map_err(|_| Error::configuration())??;
        service.initialize().await?;
        Ok(service)
    }

    async fn initialize(&self) -> Result<()> {
        let mut connection = self.pool.get().await?;
        let tx = connection.transaction().await?;
        tx.execute("SELECT pg_advisory_xact_lock(706873501194)", &[])
            .await?;
        if self.schema != "public" {
            tx.batch_execute(&format!("CREATE SCHEMA IF NOT EXISTS {}", self.schema))
                .await?;
        }
        let existing = tx
            .query_one(
                "SELECT to_regclass($1)::text AS schema",
                &[&format!("{}.faucet_schema", self.schema)],
            )
            .await?;
        if existing.get::<_, Option<String>>("schema").is_none()
            && tx
                .query_one(
                    "SELECT COUNT(*) FROM information_schema.tables WHERE table_schema=$1",
                    &[&self.schema],
                )
                .await?
                .get::<_, i64>(0)
                != 0
        {
            return Err(Error::configuration());
        }
        tx.batch_execute("CREATE TABLE IF NOT EXISTS faucet_schema (version integer PRIMARY KEY, checksum bytea NOT NULL)").await?;
        let versions = tx
            .query(
                "SELECT version, checksum FROM faucet_schema ORDER BY version",
                &[],
            )
            .await?;
        if versions.len() > MIGRATIONS.len() {
            return Err(Error::configuration());
        }
        for (index, row) in versions.iter().enumerate() {
            let checksum = Sha256::digest(MIGRATIONS[index].as_bytes()).to_vec();
            if row.get::<_, i32>("version") != index as i32 + 1
                || row.get::<_, Vec<u8>>("checksum") != checksum
            {
                return Err(Error::configuration());
            }
        }
        for (index, migration) in MIGRATIONS.iter().enumerate().skip(versions.len()) {
            tx.batch_execute(migration).await?;
            let version = index as i32 + 1;
            let checksum = Sha256::digest(migration.as_bytes()).to_vec();
            tx.execute(
                "INSERT INTO faucet_schema(version,checksum) VALUES($1,$2)",
                &[&version, &checksum],
            )
            .await?;
        }
        let key_digest = Sha256::digest(self.key.as_ref()).to_vec();
        let policy = serde_json::to_value(self.policy.as_ref())?;
        let existing = tx
            .query_opt(
                "SELECT policy,key_digest FROM faucet_assets WHERE id=$1 FOR UPDATE",
                &[&self.policy.asset.id],
            )
            .await?;
        if let Some(row) = existing {
            let previous: Policy = serde_json::from_value(row.get("policy"))?;
            let old = &previous.asset;
            let new = &self.policy.asset;
            if row.get::<_, Vec<u8>>("key_digest") != key_digest
                || old.chain_id != new.chain_id
                || old.token != new.token
                || old.decimals != new.decimals
                || old.network != new.network
                || (previous != *self.policy && new.policy_version <= old.policy_version)
            {
                return Err(Error::configuration());
            }
            tx.execute(
                "UPDATE faucet_assets SET policy=$2 WHERE id=$1",
                &[&new.id, &policy],
            )
            .await?;
        } else {
            // V1 serves exactly one configured asset. A different ID cannot bypass liabilities.
            if tx
                .query_one("SELECT COUNT(*) AS count FROM faucet_assets", &[])
                .await?
                .get::<_, i64>("count")
                != 0
            {
                return Err(Error::configuration());
            }
            tx.execute(
                "INSERT INTO faucet_assets(id,policy,key_digest) VALUES($1,$2,$3)",
                &[&self.policy.asset.id, &policy, &key_digest],
            )
            .await?;
        }
        tx.commit().await?;
        Ok(())
    }

    pub fn policy(&self) -> &Policy {
        &self.policy
    }
    pub fn active_verifiers(&self) -> usize {
        self.verifier_limit
            .saturating_sub(self.verifiers.available_permits())
    }
    pub fn verification_count(&self) -> u64 {
        self.verifications.load(Ordering::Relaxed)
    }

    pub(crate) async fn clock(tx: &Transaction<'_>) -> Result<i64> {
        Ok(tx
            .query_one(
                "SELECT floor(extract(epoch FROM clock_timestamp()))::bigint AS now",
                &[],
            )
            .await?
            .get("now"))
    }

    pub(crate) async fn lock(&self, tx: &Transaction<'_>) -> Result<Row> {
        let row = tx.query_one("SELECT policy, liability::text, challenge_reserved::text, inventory::text, inventory_at, inventory_healthy, paused, payout_policy, payout_fault, payouts_paused, inventory_block, inventory_block_hash, native_balance::text, native_reserved::text FROM faucet_assets WHERE id=$1 FOR UPDATE", &[&self.policy.asset.id]).await?;
        // An old process must stop quoting after another process changes policy.
        if row.get::<_, serde_json::Value>("policy") != serde_json::to_value(self.policy.as_ref())?
        {
            return Err(Error::new(ErrorCode::CapacityExhausted));
        }
        Ok(row)
    }

    pub(crate) fn funded(&self, row: &Row, now: i64) -> Result<()> {
        if row.get::<_, Option<String>>("payout_fault").is_some()
            || !row.get::<_, bool>("inventory_healthy")
            || now < row.get::<_, i64>("inventory_at")
            || now - row.get::<_, i64>("inventory_at")
                > i64::from(self.policy.inventory_max_age_seconds)
            || amount(row, "liability")?
                .0
                .checked_add(amount(row, "challenge_reserved")?.0)
                .is_none_or(|required| required > amount(row, "inventory").map_or(0, |v| v.0))
        {
            return Err(Error::new(ErrorCode::TreasuryUnavailable));
        }
        if let Some(value) = row.get::<_, Option<serde_json::Value>>("payout_policy") {
            let policy: crate::payouts::PayoutPolicy = serde_json::from_value(value)?;
            let required = amount(row, "native_reserved")?
                .0
                .checked_add(policy.native_reserve_per_job.0)
                .and_then(|v| v.checked_add(policy.min_native_balance.0))
                .and_then(|v| {
                    if self.policy.asset.token.is_none() {
                        v.checked_add(amount(row, "liability").ok()?.0)?
                            .checked_add(amount(row, "challenge_reserved").ok()?.0)
                    } else {
                        Some(v)
                    }
                });
            if required.is_none_or(|v| v > amount(row, "native_balance").map_or(0, |v| v.0)) {
                return Err(Error::new(ErrorCode::TreasuryUnavailable));
            }
        }
        Ok(())
    }

    /// No HTTP route exposes this method. F3 supplies independently verified RPC observations.
    pub async fn update_inventory(&self, snapshot: InventorySnapshot) -> Result<()> {
        if snapshot.chain_id != self.policy.asset.chain_id
            || snapshot.token != self.policy.asset.token
        {
            return Err(Error::configuration());
        }
        let mut connection = self.pool.get().await?;
        let tx = connection.transaction().await?;
        let state = self.lock(&tx).await?;
        if state
            .get::<_, Option<serde_json::Value>>("payout_policy")
            .is_some()
        {
            return Err(Error::configuration());
        }
        let now = Self::clock(&tx).await?;
        tx.execute("UPDATE faucet_assets SET inventory=$2::text::numeric,inventory_at=$3,inventory_healthy=$4 WHERE id=$1",
            &[&self.policy.asset.id,&snapshot.balance.to_string(),&now,&(snapshot.gas_sufficient && snapshot.rpc_healthy)]).await?;
        tx.commit().await?;
        Ok(())
    }

    pub async fn set_issuance_paused(&self, paused: bool) -> Result<()> {
        let mut connection = self.pool.get().await?;
        let tx = connection.transaction().await?;
        let row = self.lock(&tx).await?;
        if !paused && row.get::<_, Option<String>>("payout_fault").is_some() {
            return Err(Error::configuration());
        }
        tx.execute(
            "UPDATE faucet_assets SET paused=$2 WHERE id=$1",
            &[&self.policy.asset.id, &paused],
        )
        .await?;
        tx.commit().await?;
        Ok(())
    }

    pub async fn ready(&self) -> Result<()> {
        self.pool.get().await?.simple_query("SELECT 1").await?;
        Ok(())
    }

    pub async fn maintain(&self) -> Result<()> {
        let mut connection = self.pool.get().await?;
        let tx = connection.transaction().await?;
        self.lock(&tx).await?;
        self.expire(&tx, Self::clock(&tx).await?).await?;
        tx.execute("DELETE FROM faucet_session_admission WHERE asset_id=$1 AND minute < floor(extract(epoch FROM clock_timestamp()))::bigint - 86400", &[&self.policy.asset.id]).await?;
        tx.commit().await?;
        Ok(())
    }

    /// Expiry changes reservations, never earned credit. Asset lock is held by every caller.
    async fn expire(&self, tx: &Transaction<'_>, now: i64) -> Result<()> {
        let rows = tx.query("UPDATE faucet_challenges c SET released=true WHERE c.id IN (SELECT c2.id FROM faucet_challenges c2 JOIN faucet_sessions s ON s.id=c2.session_id WHERE NOT c2.released AND c2.expires_at <= $1 AND s.asset_id=$2 ORDER BY c2.expires_at LIMIT 512) RETURNING c.id,c.reward::text,c.remaining", &[&now,&self.policy.asset.id]).await?;
        for row in rows {
            let id: Uuid = row.get("id");
            let value = amount(&row, "reward")?
                .0
                .checked_mul(row.get::<_, i32>("remaining") as u128)
                .ok_or_else(|| Error::new(ErrorCode::Internal))?
                .to_string();
            tx.execute("UPDATE faucet_assets SET challenge_reserved=challenge_reserved-$2::text::numeric WHERE id=$1", &[&self.policy.asset.id,&value]).await?;
            tx.execute("UPDATE faucet_budgets b SET reserved=b.reserved-$2::text::numeric FROM faucet_challenge_budgets cb WHERE cb.challenge_id=$1 AND b.asset_id=cb.asset_id AND b.period=cb.period AND b.start_at=cb.start_at", &[&id,&value]).await?;
        }
        Ok(())
    }

    pub async fn asset(&self) -> Result<Asset> {
        let mut connection = self.pool.get().await?;
        let tx = connection.transaction().await?;
        self.lock(&tx).await?;
        let now = Self::clock(&tx).await?;
        self.expire(&tx, now).await?;
        let row = self.lock(&tx).await?;
        let cost = self.policy.asset.reward.0 * u128::from(self.policy.proofs_per_challenge);
        let mut available = self.funded(&row, now).is_ok()
            && self.payout_capacity(&tx, &row, now).await.is_ok()
            && !row.get::<_, bool>("paused")
            && amount(&row, "liability")?
                .0
                .checked_add(amount(&row, "challenge_reserved")?.0)
                .and_then(|v| v.checked_add(cost))
                .is_some_and(|v| {
                    v <= self.policy.liability_limit.0
                        && v <= amount(&row, "inventory").map_or(0, |a| a.0)
                });
        for (period, start) in
            budget_windows(now, now + i64::from(self.policy.challenge_lifetime_seconds))
        {
            if let Some(b) = tx.query_opt("SELECT (issued+reserved)::text AS used FROM faucet_budgets WHERE asset_id=$1 AND period=$2 AND start_at=$3", &[&self.policy.asset.id,&period,&start]).await? {
                let limit = if period == 3600 {self.policy.hour_budget} else {self.policy.day_budget};
                available &= amount(&b,"used")?.0.checked_add(cost).is_some_and(|v| v <= limit.0);
            } else {
                available &= cost <= if period == 3600 {self.policy.hour_budget.0} else {self.policy.day_budget.0};
            }
        }
        tx.commit().await?;
        Ok(self.policy.advertised(available))
    }

    pub async fn create_session(&self, request: SessionRequest) -> Result<SessionCreated> {
        if request.asset_id != self.policy.asset.id {
            return Err(Error::new(ErrorCode::UnsupportedAsset));
        }
        if request.recipient == Address::default() {
            return Err(Error::new(ErrorCode::InvalidRequest));
        }
        let mut connection = self.pool.get().await?;
        let tx = connection.transaction().await?;
        self.lock(&tx).await?;
        let now = Self::clock(&tx).await?;
        let minute = now / 60 * 60;
        if tx
            .query_one(
                "SELECT COUNT(*) AS count FROM faucet_sessions WHERE asset_id=$1",
                &[&request.asset_id],
            )
            .await?
            .get::<_, i64>("count")
            >= i64::from(self.policy.max_sessions)
        {
            return Err(Error::new(ErrorCode::CapacityExhausted));
        }
        if tx.query_opt("INSERT INTO faucet_session_admission(asset_id,minute,count) VALUES($1,$2,1) ON CONFLICT(asset_id,minute) DO UPDATE SET count=faucet_session_admission.count+1 WHERE faucet_session_admission.count < $3 RETURNING count", &[&request.asset_id,&minute,&(self.policy.sessions_per_minute as i32)]).await?.is_none() {
            return Err(Error::new(ErrorCode::Overloaded));
        }
        let id = Uuid::new_v4();
        let token = hex::encode(secret()?);
        tx.execute("INSERT INTO faucet_sessions(id,asset_id,recipient,token_digest,created_at) VALUES($1,$2,$3,$4,$5)", &[&id,&request.asset_id,&&request.recipient.0[..],&digest(&token),&now]).await?;
        tx.commit().await?;
        drop(connection);
        Ok(SessionCreated {
            session_id: id,
            resume_token: token,
            asset: self.asset().await?,
            recipient: request.recipient,
        })
    }

    pub(crate) async fn authenticate(
        &self,
        tx: &Transaction<'_>,
        id: Uuid,
        token: &str,
    ) -> Result<Row> {
        if token.len() != 64 || !token.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(Error::new(ErrorCode::UnauthorizedSession));
        }
        tx.query_opt("SELECT recipient,earned::text,reserved::text,paid::text FROM faucet_sessions WHERE id=$1 AND asset_id=$2 AND token_digest=$3", &[&id,&self.policy.asset.id,&digest(token)]).await?
            .ok_or_else(|| Error::new(ErrorCode::UnauthorizedSession))
    }

    pub(crate) fn balance(row: &Row) -> Result<Balance> {
        let earned = amount(row, "earned")?;
        let reserved = amount(row, "reserved")?;
        let paid = amount(row, "paid")?;
        Ok(Balance {
            earned,
            reserved,
            paid,
            available: Amount(
                earned
                    .0
                    .checked_sub(reserved.0)
                    .and_then(|v| v.checked_sub(paid.0))
                    .ok_or_else(|| Error::new(ErrorCode::Internal))?,
            ),
        })
    }

    pub async fn session(&self, id: Uuid, token: &str) -> Result<SessionStatus> {
        let mut connection = self.pool.get().await?;
        let tx = connection.transaction().await?;
        let row = self.authenticate(&tx, id, token).await?;
        let bytes: Vec<u8> = row.get("recipient");
        let recipient = Address(
            bytes
                .try_into()
                .map_err(|_| Error::new(ErrorCode::Internal))?,
        );
        let balance = Self::balance(&row)?;
        tx.commit().await?;
        drop(connection);
        Ok(SessionStatus {
            session_id: id,
            recipient,
            asset: self.asset().await?,
            balance,
            pending_payouts: self.pending_payouts(id).await?,
        })
    }

    pub async fn authenticate_session(&self, id: Uuid, token: &str) -> Result<()> {
        let mut connection = self.pool.get().await?;
        let tx = connection.transaction().await?;
        self.authenticate(&tx, id, token).await?;
        tx.commit().await?;
        Ok(())
    }

    fn sign(&self, challenge: &Challenge) -> Result<Hash32> {
        let bytes = challenge
            .canonical_bytes()
            .map_err(|_| Error::new(ErrorCode::InvalidProof))?;
        let mut mac =
            HmacSha256::new_from_slice(self.key.as_ref()).map_err(|_| Error::configuration())?;
        mac.update(&bytes);
        Ok(Hash32(mac.finalize().into_bytes().into()))
    }

    fn authenticate_envelope(&self, envelope: &ChallengeEnvelope) -> Result<()> {
        let bytes = envelope
            .challenge
            .canonical_bytes()
            .map_err(|_| Error::new(ErrorCode::InvalidProof))?;
        let mut mac =
            HmacSha256::new_from_slice(self.key.as_ref()).map_err(|_| Error::configuration())?;
        mac.update(&bytes);
        mac.verify_slice(&envelope.authentication.0)
            .map_err(|_| Error::new(ErrorCode::InvalidProof))
    }

    pub async fn challenge(&self, id: Uuid, token: &str) -> Result<ChallengeEnvelope> {
        let mut connection = self.pool.get().await?;
        let tx = connection.transaction().await?;
        let session = self.authenticate(&tx, id, token).await?;
        self.lock(&tx).await?;
        let now = Self::clock(&tx).await?;
        self.expire(&tx, now).await?;
        let row = self.lock(&tx).await?;
        self.funded(&row, now)?;
        self.payout_capacity(&tx, &row, now).await?;
        if row.get::<_, bool>("paused") {
            return Err(Error::new(ErrorCode::CapacityExhausted));
        }
        if tx.query_one("SELECT COUNT(*) AS count FROM faucet_challenges WHERE session_id=$1 AND NOT released AND remaining>0", &[&id]).await?.get::<_,i64>("count") >= i64::from(self.policy.max_open_challenges_per_session) {
            return Err(Error::new(ErrorCode::Overloaded));
        }
        let cost = self.policy.asset.reward.0 * u128::from(self.policy.proofs_per_challenge);
        let used = amount(&row, "liability")?
            .0
            .checked_add(amount(&row, "challenge_reserved")?.0)
            .and_then(|v| v.checked_add(cost))
            .ok_or_else(|| Error::new(ErrorCode::CapacityExhausted))?;
        if used > self.policy.liability_limit.0 {
            return Err(Error::new(ErrorCode::CapacityExhausted));
        }
        let required = if self.policy.asset.token.is_none() {
            let payout: crate::payouts::PayoutPolicy = serde_json::from_value(
                row.get::<_, Option<serde_json::Value>>("payout_policy")
                    .ok_or_else(Error::configuration)?,
            )?;
            used.checked_add(amount(&row, "native_reserved")?.0)
                .and_then(|v| v.checked_add(payout.native_reserve_per_job.0))
                .and_then(|v| v.checked_add(payout.min_native_balance.0))
                .ok_or_else(|| Error::new(ErrorCode::TreasuryUnavailable))?
        } else {
            used
        };
        if required > amount(&row, "inventory")?.0 {
            return Err(Error::new(ErrorCode::TreasuryUnavailable));
        }
        let expires = now + i64::from(self.policy.challenge_lifetime_seconds);
        for (period, start) in budget_windows(now, expires) {
            tx.execute("INSERT INTO faucet_budgets(asset_id,period,start_at) VALUES($1,$2,$3) ON CONFLICT DO NOTHING", &[&self.policy.asset.id,&period,&start]).await?;
            let limit = if period == 3600 {
                self.policy.hour_budget
            } else {
                self.policy.day_budget
            };
            if tx.query_opt("UPDATE faucet_budgets SET reserved=reserved+$4::text::numeric WHERE asset_id=$1 AND period=$2 AND start_at=$3 AND issued+reserved+$4::text::numeric <= $5::text::numeric RETURNING start_at", &[&self.policy.asset.id,&period,&start,&cost.to_string(),&limit.to_string()]).await?.is_none() {
                return Err(Error::new(ErrorCode::CapacityExhausted));
            }
        }
        let recipient: Vec<u8> = session.get("recipient");
        let challenge = Challenge {
            protocol_version: if self.native_reward.is_some() {
                3
            } else if self.policy.asset.token.is_some() {
                API_VERSION
            } else {
                2
            },
            native_reward: self.native_reward.clone(),
            algorithm: ALGORITHM.into(),
            policy_version: self.policy.asset.policy_version,
            session_id: id,
            challenge_id: Uuid::new_v4(),
            seed: Hash32(secret()?),
            chain_id: self.policy.asset.chain_id,
            token: self.policy.asset.token,
            recipient: Address(
                recipient
                    .try_into()
                    .map_err(|_| Error::new(ErrorCode::Internal))?,
            ),
            reward: self.policy.asset.reward,
            difficulty: self.policy.asset.difficulty,
            nonces_per_seed: NONCES_PER_SEED as u32,
            max_proofs: self.policy.proofs_per_challenge,
            issued_at: now as u64,
            expires_at: expires as u64,
        };
        let envelope = ChallengeEnvelope {
            authentication: self.sign(&challenge)?,
            challenge,
        };
        let cid = envelope.challenge.challenge_id;
        tx.execute("INSERT INTO faucet_challenges(id,session_id,envelope,reward,remaining,expires_at) VALUES($1,$2,$3,$4::text::numeric,$5,$6)", &[&cid,&id,&serde_json::to_value(&envelope)?,&self.policy.asset.reward.to_string(),&(self.policy.proofs_per_challenge as i32),&expires]).await?;
        for (period, start) in budget_windows(now, expires) {
            tx.execute("INSERT INTO faucet_challenge_budgets(challenge_id,asset_id,period,start_at) VALUES($1,$2,$3,$4)", &[&cid,&self.policy.asset.id,&period,&start]).await?;
        }
        tx.execute("UPDATE faucet_assets SET challenge_reserved=challenge_reserved+$2::text::numeric WHERE id=$1", &[&self.policy.asset.id,&cost.to_string()]).await?;
        tx.commit().await?;
        Ok(envelope)
    }

    async fn inspect_proof(
        &self,
        tx: &Transaction<'_>,
        id: Uuid,
        request: &ProofRequest,
        now: i64,
    ) -> Result<Option<Amount>> {
        self.authenticate_envelope(&request.envelope)?;
        let c = &request.envelope.challenge;
        if c.session_id != id
            || request.proof.challenge_id != c.challenge_id
            || request.proof.hash.0
                >= c.threshold()
                    .map_err(|_| Error::new(ErrorCode::InvalidProof))?
        {
            return Err(Error::new(ErrorCode::InvalidProof));
        }
        let row=tx.query_opt("SELECT envelope,remaining,expires_at FROM faucet_challenges WHERE id=$1 AND session_id=$2", &[&c.challenge_id,&id]).await?.ok_or_else(||Error::new(ErrorCode::InvalidProof))?;
        let stored: ChallengeEnvelope = serde_json::from_value(row.get("envelope"))?;
        if stored != request.envelope {
            return Err(Error::new(ErrorCode::InvalidProof));
        }
        if let Some(proof)=tx.query_opt("SELECT hash::text,reward::text FROM faucet_proofs WHERE challenge_id=$1 AND nonce=$2::text::numeric", &[&c.challenge_id,&request.proof.nonce.to_string()]).await? {
            if proof.get::<_,String>("hash")!=request.proof.hash.to_string() {return Err(Error::new(ErrorCode::InvalidProof));}
            return Ok(Some(amount(&proof,"reward")?));
        }
        if now < c.issued_at as i64
            || now >= row.get::<_, i64>("expires_at")
            || row.get::<_, i32>("remaining") == 0
        {
            return Err(Error::new(ErrorCode::StaleChallenge));
        }
        Ok(None)
    }

    pub async fn submit(
        &self,
        id: Uuid,
        token: &str,
        request: ProofRequest,
    ) -> Result<ProofAccepted> {
        // Cheap authentication/replay/bounds checks precede native compilation.
        let mut connection = self.pool.get().await?;
        let tx = connection.transaction().await?;
        self.authenticate(&tx, id, token).await?;
        let now = Self::clock(&tx).await?;
        if let Some(credited) = self.inspect_proof(&tx, id, &request, now).await? {
            // READ COMMITTED can observe a newly committed proof after the
            // initial credential read. Read its updated balance afterwards.
            let session = self.authenticate(&tx, id, token).await?;
            return Ok(ProofAccepted {
                challenge_id: request.proof.challenge_id,
                nonce: request.proof.nonce,
                credited,
                duplicate: true,
                balance: Self::balance(&session)?,
            });
        }
        self.funded(&self.lock(&tx).await?, now)?;
        tx.commit().await?;
        drop(connection);
        let permit = self
            .verifiers
            .clone()
            .try_acquire_owned()
            .map_err(|_| Error::new(ErrorCode::Overloaded))?;
        let check = request.clone();
        self.verifications.fetch_add(1, Ordering::Relaxed);
        tokio::task::spawn_blocking(move || {
            let _permit = permit;
            eqty_faucet_pow::verify(&check.envelope.challenge, &check.proof)
        })
        .await
        .map_err(|_| Error::new(ErrorCode::Internal))?
        .map_err(|error| match error {
            eqty_faucet_pow::PowError::InvalidProof | eqty_faucet_pow::PowError::Protocol(_) => {
                Error::new(ErrorCode::InvalidProof)
            }
            _ => Error::new(ErrorCode::Overloaded),
        })?;
        // Recheck under the shared asset lock after verification. No DB lock spans CPU work.
        let mut connection = self.pool.get().await?;
        let tx = connection.transaction().await?;
        self.lock(&tx).await?;
        let session = self.authenticate(&tx, id, token).await?;
        let now = Self::clock(&tx).await?;
        let duplicate = self.inspect_proof(&tx, id, &request, now).await?;
        if let Some(credited) = duplicate {
            return Ok(ProofAccepted {
                challenge_id: request.proof.challenge_id,
                nonce: request.proof.nonce,
                credited,
                duplicate: true,
                balance: Self::balance(&session)?,
            });
        }
        let row = self.lock(&tx).await?;
        self.funded(&row, now)?;
        let c = &request.envelope.challenge;
        let value = c.reward.to_string();
        let nonce = request.proof.nonce.to_string();
        tx.execute("INSERT INTO faucet_proofs(challenge_id,nonce,hash,reward,accepted_at) VALUES($1,$2::text::numeric,$3::text::numeric,$4::text::numeric,$5)", &[&c.challenge_id,&nonce,&request.proof.hash.to_string(),&value,&now]).await?;
        tx.execute("INSERT INTO faucet_ledger(session_id,challenge_id,nonce,amount,created_at) VALUES($1,$2,$3::text::numeric,$4::text::numeric,$5)", &[&id,&c.challenge_id,&nonce,&value,&now]).await?;
        tx.execute(
            "UPDATE faucet_challenges SET remaining=remaining-1 WHERE id=$1",
            &[&c.challenge_id],
        )
        .await?;
        tx.execute("UPDATE faucet_assets SET liability=liability+$2::text::numeric,challenge_reserved=challenge_reserved-$2::text::numeric WHERE id=$1", &[&self.policy.asset.id,&value]).await?;
        tx.execute("UPDATE faucet_budgets b SET reserved=b.reserved-$2::text::numeric FROM faucet_challenge_budgets cb WHERE cb.challenge_id=$1 AND b.asset_id=cb.asset_id AND b.period=cb.period AND b.start_at=cb.start_at", &[&c.challenge_id,&value]).await?;
        for period in [3600i64, 86400] {
            let start = now / period * period;
            tx.execute("UPDATE faucet_budgets SET issued=issued+$4::text::numeric WHERE asset_id=$1 AND period=$2 AND start_at=$3", &[&self.policy.asset.id,&period,&start,&value]).await?;
        }
        let balance=tx.query_one("UPDATE faucet_sessions SET earned=earned+$2::text::numeric WHERE id=$1 RETURNING earned::text,reserved::text,paid::text", &[&id,&value]).await?;
        let result = ProofAccepted {
            challenge_id: c.challenge_id,
            nonce: request.proof.nonce,
            credited: c.reward,
            duplicate: false,
            balance: Self::balance(&balance)?,
        };
        tx.commit().await?;
        Ok(result)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn reservations_cover_both_sides_of_hour_and_day_boundaries() {
        assert_eq!(
            budget_windows(86399, 86401),
            vec![(3600, 82800), (3600, 86400), (86400, 0), (86400, 86400)]
        );
        assert_eq!(budget_windows(3600, 7200), vec![(3600, 3600), (86400, 0)]);
    }
}
