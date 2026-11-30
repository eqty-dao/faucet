use crate::{
    Error, Result, Service,
    payouts::{PayoutPolicy, Signer},
    store::amount,
};
use deadpool_postgres::Transaction;
use eqty_faucet_protocol::*;
use serde_json::Value;
use tokio_postgres::Row;
use uuid::Uuid;

fn internal() -> Error {
    Error::new(ErrorCode::Internal)
}
fn capacity() -> Error {
    Error::new(ErrorCode::CapacityExhausted)
}
fn address(row: &Row, name: &str) -> Result<Address> {
    Ok(Address(
        row.get::<_, Vec<u8>>(name)
            .try_into()
            .map_err(|_| internal())?,
    ))
}
fn hash(row: &Row, name: &str) -> Result<Hash32> {
    Ok(Hash32(
        row.get::<_, Vec<u8>>(name)
            .try_into()
            .map_err(|_| internal())?,
    ))
}
fn state(value: &str) -> Result<PayoutState> {
    match value {
        "queued" => Ok(PayoutState::Queued),
        "prepared" => Ok(PayoutState::Prepared),
        "broadcast" => Ok(PayoutState::Broadcast),
        "reconciling" => Ok(PayoutState::Reconciling),
        "confirmed" => Ok(PayoutState::Confirmed),
        "failed" => Ok(PayoutState::Failed),
        _ => Err(internal()),
    }
}
fn active(value: PayoutState) -> bool {
    !matches!(value, PayoutState::Confirmed | PayoutState::Failed)
}

pub(crate) struct Job {
    pub payout: Payout,
    pub recipient: Address,
    pub native_reserved: Amount,
    pub nonce: Option<u64>,
}
pub(crate) struct Preparation {
    pub latest: u64,
    pub pending: u64,
    pub fee: u128,
    pub priority: u128,
    pub replacing: Option<Hash32>,
}
pub(crate) struct Settlement {
    pub hash: Hash32,
    pub block: u64,
    pub block_hash: Hash32,
    pub success: bool,
    pub native_spent: Amount,
    pub confirmations: u64,
}
pub(crate) struct Attempt {
    pub id: Uuid,
    pub hash: Hash32,
    pub raw: Vec<u8>,
    pub sequence: i32,
    pub fee: u128,
    pub priority: u128,
    pub created_at: i64,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Anchor {
    pub number: u64,
    pub hash: Option<Hash32>,
}
pub(crate) struct Observation {
    pub previous: Anchor,
    pub number: u64,
    pub hash: Hash32,
    pub observed_at: i64,
    pub tokens: Amount,
    pub native: Amount,
}

async fn public(tx: &Transaction<'_>, row: &Row) -> Result<Payout> {
    let id: Uuid = row.get("id");
    let hashes = tx
        .query(
            "SELECT hash FROM faucet_transactions WHERE payout_id=$1 ORDER BY sequence",
            &[&id],
        )
        .await?
        .iter()
        .map(|r| hash(r, "hash"))
        .collect::<Result<Vec<_>>>()?;
    Ok(Payout {
        id,
        session_id: row.get("session_id"),
        amount: amount(row, "amount_text")?,
        state: state(row.get("state"))?,
        transaction_hashes: hashes,
        confirmations: row
            .get::<_, i64>("confirmations")
            .try_into()
            .map_err(|_| internal())?,
        required_confirmations: row
            .get::<_, i64>("required_confirmations")
            .try_into()
            .map_err(|_| internal())?,
        error: row.get("error"),
    })
}

impl Service {
    pub(crate) async fn configure_payouts(&self, policy: &PayoutPolicy) -> Result<()> {
        policy.validate()?;
        if policy.chain_id != self.policy().asset.chain_id
            || policy.token != self.policy().asset.token
            || policy.payout_daily_allocation_limit < self.policy().asset.min_payout
        {
            return Err(Error::configuration());
        }
        let mut connection = self.pool.get().await?;
        let tx = connection.transaction().await?;
        let asset = self.lock(&tx).await?;
        let previous = asset
            .get::<_, Option<Value>>("payout_policy")
            .map(serde_json::from_value::<PayoutPolicy>)
            .transpose()?;
        if let Some(old) = &previous
            && (old.chain_id != policy.chain_id
                || old.token != policy.token
                || old.signer != policy.signer
                || old.code_hash != policy.code_hash
                || (old != policy && policy.version <= old.version))
        {
            return Err(Error::configuration());
        }
        if previous.as_ref().is_some_and(|old| old!=policy)
            && tx.query_one("SELECT COUNT(*) FROM faucet_payouts WHERE state IN ('queued','prepared','broadcast','reconciling')",&[]).await?.get::<_,i64>(0)>0 {
            return Err(Error::configuration());
        }
        let saved = serde_json::to_value(policy)?;
        if previous.as_ref() != Some(policy) {
            tx.execute(
                "UPDATE faucet_assets SET payout_policy=$2,inventory_healthy=false WHERE id=$1",
                &[&self.policy().asset.id, &saved],
            )
            .await?;
        }
        tx.execute("INSERT INTO faucet_signers(asset_id,chain_id,sender) VALUES($1,$2,$3) ON CONFLICT DO NOTHING", &[&self.policy().asset.id,&(policy.chain_id as i64),&&policy.signer.0[..]]).await?;
        let signer = tx
            .query_one(
                "SELECT chain_id,sender FROM faucet_signers WHERE asset_id=$1",
                &[&self.policy().asset.id],
            )
            .await?;
        if signer.get::<_, i64>("chain_id") != policy.chain_id as i64
            || address(&signer, "sender")? != policy.signer
        {
            return Err(Error::configuration());
        }
        tx.commit().await?;
        Ok(())
    }

    pub(crate) async fn observation_start(&self) -> Result<(Anchor, i64)> {
        let mut connection = self.pool.get().await?;
        let tx = connection.transaction().await?;
        let row = self.lock(&tx).await?;
        let anchor = Anchor {
            number: row
                .get::<_, i64>("inventory_block")
                .try_into()
                .map_err(|_| internal())?,
            hash: row
                .get::<_, Option<Vec<u8>>>("inventory_block_hash")
                .map(|v| v.try_into().map(Hash32).map_err(|_| internal()))
                .transpose()?,
        };
        let now = Self::clock(&tx).await?;
        tx.commit().await?;
        Ok((anchor, now))
    }

    pub(crate) async fn apply_observation(
        &self,
        policy: &PayoutPolicy,
        observation: Observation,
    ) -> Result<()> {
        let number: i64 = observation.number.try_into().map_err(|_| internal())?;
        let mut connection = self.pool.get().await?;
        let tx = connection.transaction().await?;
        let row = self.lock(&tx).await?;
        if row.get::<_, Option<Value>>("payout_policy") != Some(serde_json::to_value(policy)?) {
            return Err(capacity());
        }
        let now = Self::clock(&tx).await?;
        if observation.observed_at > now
            || now - observation.observed_at > i64::from(self.policy().inventory_max_age_seconds)
        {
            return Err(Error::new(ErrorCode::TreasuryUnavailable));
        }
        let current = Anchor {
            number: row
                .get::<_, i64>("inventory_block")
                .try_into()
                .map_err(|_| internal())?,
            hash: row
                .get::<_, Option<Vec<u8>>>("inventory_block_hash")
                .map(|v| v.try_into().map(Hash32).map_err(|_| internal()))
                .transpose()?,
        };
        if observation.number < current.number {
            return Ok(());
        }
        if observation.number == current.number
            && current.hash.is_some_and(|v| v != observation.hash)
        {
            return Err(internal());
        }
        if current != observation.previous && observation.number != current.number {
            return Ok(());
        }
        if observation.number == current.number
            && current.hash.is_some()
            && (amount(&row, "inventory")? != observation.tokens
                || amount(&row, "native_balance")? != observation.native)
        {
            return Err(internal());
        }
        tx.execute("UPDATE faucet_assets SET inventory=$2::text::numeric,native_balance=$3::text::numeric,inventory_at=$4,inventory_block=$5,inventory_block_hash=$6,inventory_healthy=true WHERE id=$1", &[&self.policy().asset.id,&observation.tokens.to_string(),&observation.native.to_string(),&observation.observed_at,&number,&&observation.hash.0[..]]).await?;
        tx.commit().await?;
        Ok(())
    }

    pub(crate) async fn inventory_unhealthy(&self) -> Result<()> {
        let mut connection = self.pool.get().await?;
        let tx = connection.transaction().await?;
        self.lock(&tx).await?;
        tx.execute(
            "UPDATE faucet_assets SET inventory_healthy=false WHERE id=$1",
            &[&self.policy().asset.id],
        )
        .await?;
        tx.commit().await?;
        Ok(())
    }

    pub(crate) async fn payout_fault(&self, reason: &'static str) -> Result<()> {
        let mut connection = self.pool.get().await?;
        let tx = connection.transaction().await?;
        self.lock(&tx).await?;
        tx.execute("UPDATE faucet_assets SET inventory_healthy=false,paused=true,payout_fault=$2 WHERE id=$1", &[&self.policy().asset.id,&reason]).await?;
        tx.commit().await?;
        Ok(())
    }

    pub(crate) async fn payout_capacity(
        &self,
        tx: &Transaction<'_>,
        row: &Row,
        now: i64,
    ) -> Result<()> {
        let Some(value) = row.get::<_, Option<Value>>("payout_policy") else {
            return Ok(());
        };
        let policy: PayoutPolicy = serde_json::from_value(value)?;
        if row.get::<_, bool>("payouts_paused")
            || row.get::<_, Option<String>>("payout_fault").is_some()
        {
            return Err(capacity());
        }
        let count=tx.query_one("SELECT COUNT(*) FROM faucet_payouts WHERE state IN ('queued','prepared','broadcast','reconciling')", &[]).await?.get::<_,i64>(0);
        if count >= i64::from(policy.max_pending_jobs) {
            return Err(capacity());
        }
        let day = now / 86400 * 86400;
        if let Some(b)=tx.query_opt("SELECT token_allocated::text,(native_reserved+native_spent)::text AS native_used FROM faucet_payout_budgets WHERE asset_id=$1 AND start_at=$2", &[&self.policy().asset.id,&day]).await?
            && (amount(&b,"token_allocated")?.0.checked_add(self.policy().asset.min_payout.0).is_none_or(|v|v>policy.payout_daily_allocation_limit.0)
                || amount(&b,"native_used")?.0.checked_add(policy.native_reserve_per_job.0).is_none_or(|v|v>policy.native_daily_allocation_limit.0)) {return Err(capacity());}
        Ok(())
    }

    pub async fn create_payout(
        &self,
        session: Uuid,
        credential: &str,
        key: Uuid,
        request: PayoutRequest,
    ) -> Result<Payout> {
        if key.is_nil() {
            return Err(Error::new(ErrorCode::InvalidRequest));
        }
        let mut connection = self.pool.get().await?;
        let tx = connection.transaction().await?;
        let row = self.lock(&tx).await?;
        let account = self.authenticate(&tx, session, credential).await?;
        if let Some(existing)=tx.query_opt("SELECT *,amount::text AS amount_text FROM faucet_payouts WHERE session_id=$1 AND idempotency_key=$2", &[&session,&key]).await? {
            if amount(&existing,"amount_text")?!=request.amount {return Err(Error::new(ErrorCode::IdempotencyConflict));}
            return public(&tx,&existing).await;
        }
        if request.amount < self.policy().asset.min_payout
            || request.amount > self.policy().asset.max_payout
            || request.amount > Self::balance(&account)?.available
        {
            return Err(Error::new(ErrorCode::InsufficientCredit));
        }
        let now = Self::clock(&tx).await?;
        self.funded(&row, now)?;
        let policy: PayoutPolicy = serde_json::from_value(
            row.get::<_, Option<Value>>("payout_policy")
                .ok_or_else(|| Error::new(ErrorCode::TreasuryUnavailable))?,
        )?;
        if tx.query_opt("SELECT id FROM faucet_payouts WHERE session_id=$1 AND state IN ('queued','prepared','broadcast','reconciling')", &[&session]).await?.is_some() {return Err(Error::new(ErrorCode::PayoutPending));}
        self.payout_capacity(&tx, &row, now).await?;
        let day = now / 86400 * 86400;
        let id = Uuid::new_v4();
        tx.execute("INSERT INTO faucet_payout_budgets(asset_id,start_at) VALUES($1,$2) ON CONFLICT DO NOTHING", &[&self.policy().asset.id,&day]).await?;
        let budget=tx.query_opt("UPDATE faucet_payout_budgets SET token_allocated=token_allocated+$3::text::numeric,native_reserved=native_reserved+$4::text::numeric WHERE asset_id=$1 AND start_at=$2 AND token_allocated+$3::text::numeric <= $5::text::numeric AND native_reserved+native_spent+$4::text::numeric <= $6::text::numeric RETURNING start_at", &[&self.policy().asset.id,&day,&request.amount.to_string(),&policy.native_reserve_per_job.to_string(),&policy.payout_daily_allocation_limit.to_string(),&policy.native_daily_allocation_limit.to_string()]).await?;
        if budget.is_none() {
            return Err(capacity());
        }
        tx.execute(
            "UPDATE faucet_sessions SET reserved=reserved+$2::text::numeric WHERE id=$1",
            &[&session, &request.amount.to_string()],
        )
        .await?;
        tx.execute("UPDATE faucet_assets SET native_reserved=native_reserved+$2::text::numeric WHERE id=$1", &[&self.policy().asset.id,&policy.native_reserve_per_job.to_string()]).await?;
        let recipient: Vec<u8> = account.get("recipient");
        let job=tx.query_one("INSERT INTO faucet_payouts(id,session_id,idempotency_key,amount,recipient,state,native_reserved,budget_day,required_confirmations,created_at,policy) VALUES($1,$2,$3,$4::text::numeric,$5,'queued',$6::text::numeric,$7,$8,$9,$10) RETURNING *,amount::text AS amount_text", &[&id,&session,&key,&request.amount.to_string(),&recipient,&policy.native_reserve_per_job.to_string(),&day,&(policy.required_confirmations as i64),&now,&serde_json::to_value(&policy)?]).await?;
        tx.execute(
            "INSERT INTO faucet_payout_events(payout_id,state,created_at) VALUES($1,'queued',$2)",
            &[&id, &now],
        )
        .await?;
        let result = public(&tx, &job).await?;
        tx.commit().await?;
        Ok(result)
    }

    pub async fn payout(&self, session: Uuid, credential: &str, id: Uuid) -> Result<Payout> {
        let mut connection = self.pool.get().await?;
        let tx = connection.transaction().await?;
        self.authenticate(&tx, session, credential).await?;
        let job=tx.query_opt("SELECT *,amount::text AS amount_text FROM faucet_payouts WHERE id=$1 AND session_id=$2", &[&id,&session]).await?.ok_or_else(||Error::new(ErrorCode::InvalidRequest))?;
        public(&tx, &job).await
    }

    pub(crate) async fn pending_payouts(&self, session: Uuid) -> Result<Vec<Payout>> {
        let mut connection = self.pool.get().await?;
        let tx = connection.transaction().await?;
        let jobs=tx.query("SELECT *,amount::text AS amount_text FROM faucet_payouts WHERE session_id=$1 AND state IN ('queued','prepared','broadcast','reconciling') ORDER BY created_at,id", &[&session]).await?;
        let mut payouts = Vec::new();
        for row in jobs {
            payouts.push(public(&tx, &row).await?);
        }
        Ok(payouts)
    }

    pub(crate) async fn poll_jobs(&self) -> Result<Vec<Uuid>> {
        let rows=self.pool.get().await?.query("UPDATE faucet_payouts SET last_polled_at=clock_timestamp() WHERE id IN (SELECT id FROM faucet_payouts WHERE state IN ('queued','prepared','broadcast','reconciling') ORDER BY last_polled_at,id LIMIT 8 FOR UPDATE SKIP LOCKED) RETURNING id", &[]).await?;
        Ok(rows.iter().map(|r| r.get("id")).collect())
    }

    pub(crate) async fn job(&self, id: Uuid) -> Result<Job> {
        let mut connection = self.pool.get().await?;
        let tx = connection.transaction().await?;
        let row=tx.query_one("SELECT p.*,p.amount::text AS amount_text,p.native_reserved::text AS native_reserved_text,n.nonce::text AS nonce FROM faucet_payouts p LEFT JOIN faucet_nonce_allocations n ON n.payout_id=p.id WHERE p.id=$1", &[&id]).await?;
        let payout = public(&tx, &row).await?;
        Ok(Job {
            payout,
            recipient: address(&row, "recipient")?,
            native_reserved: amount(&row, "native_reserved_text")?,
            nonce: row
                .get::<_, Option<String>>("nonce")
                .map(|s| s.parse::<u64>().map_err(|_| internal()))
                .transpose()?,
        })
    }

    pub(crate) async fn attempts(&self, id: Uuid) -> Result<Vec<Attempt>> {
        let rows=self.pool.get().await?.query("SELECT id,hash,raw,sequence,fee::text,priority::text,created_at FROM faucet_transactions WHERE payout_id=$1 ORDER BY sequence", &[&id]).await?;
        rows.iter()
            .map(|r| {
                Ok(Attempt {
                    id: r.get("id"),
                    hash: hash(r, "hash")?,
                    raw: r.get("raw"),
                    sequence: r.get("sequence"),
                    fee: amount(r, "fee")?.0,
                    priority: amount(r, "priority")?.0,
                    created_at: r.get("created_at"),
                })
            })
            .collect()
    }
}

impl Service {
    pub async fn payouts_configured(&self) -> Result<bool> {
        let row = self
            .pool
            .get()
            .await?
            .query_one(
                "SELECT payout_policy IS NOT NULL FROM faucet_assets WHERE id=$1",
                &[&self.policy().asset.id],
            )
            .await?;
        Ok(row.get(0))
    }

    /// A critical fault can only be acknowledged after every uncertain job has a recorded outcome.
    pub async fn acknowledge_payout_fault(&self, expected: &str) -> Result<()> {
        let mut connection = self.pool.get().await?;
        let tx = connection.transaction().await?;
        let asset = self.lock(&tx).await?;
        if asset.get::<_,Option<String>>("payout_fault").as_deref()!=Some(expected)
            || tx.query_one("SELECT COUNT(*) FROM faucet_payouts WHERE state IN ('queued','prepared','broadcast','reconciling')",&[]).await?.get::<_,i64>(0)!=0 {return Err(Error::configuration());}
        tx.execute("UPDATE faucet_assets SET payout_fault=NULL,paused=true,inventory_healthy=false WHERE id=$1",&[&self.policy().asset.id]).await?;
        tx.commit().await?;
        Ok(())
    }

    pub async fn set_payouts_paused(&self, paused: bool) -> Result<()> {
        let mut connection = self.pool.get().await?;
        let tx = connection.transaction().await?;
        self.lock(&tx).await?;
        tx.execute(
            "UPDATE faucet_assets SET payouts_paused=$2 WHERE id=$1",
            &[&self.policy().asset.id, &paused],
        )
        .await?;
        tx.commit().await?;
        Ok(())
    }

    pub(crate) async fn prepare_payment(
        &self,
        id: Uuid,
        policy: &PayoutPolicy,
        signer: &Signer,
        preparation: Preparation,
    ) -> Result<()> {
        let Preparation {
            latest,
            pending,
            fee,
            priority,
            replacing,
        } = preparation;
        let mut connection = self.pool.get().await?;
        let tx = connection.transaction().await?;
        let asset = self.lock(&tx).await?;
        if asset.get::<_, Option<Value>>("payout_policy") != Some(serde_json::to_value(policy)?)
            || asset.get::<_, Option<String>>("payout_fault").is_some()
            || asset.get::<_, bool>("payouts_paused")
        {
            return Err(capacity());
        }
        let row = tx
            .query_one(
                "SELECT *,amount::text AS amount_text FROM faucet_payouts WHERE id=$1 FOR UPDATE",
                &[&id],
            )
            .await?;
        if !active(state(row.get("state"))?) {
            return Ok(());
        }
        let now = Self::clock(&tx).await?;
        let attempts=tx.query("SELECT hash,sequence,created_at FROM faucet_transactions WHERE payout_id=$1 ORDER BY sequence DESC", &[&id]).await?;
        let nonce;
        let sequence;
        if let Some(previous) = attempts.first() {
            if replacing != Some(hash(previous, "hash")?)
                || now - previous.get::<_, i64>("created_at")
                    < i64::from(policy.replacement_delay_seconds)
            {
                return Ok(());
            }
            sequence = previous.get::<_, i32>("sequence") + 1;
            if sequence > policy.max_replacements as i32 {
                return Ok(());
            }
            nonce = tx
                .query_one(
                    "SELECT nonce::text FROM faucet_nonce_allocations WHERE payout_id=$1",
                    &[&id],
                )
                .await?
                .get::<_, String>(0)
                .parse::<u64>()
                .map_err(|_| internal())?;
            let old=tx.query_one("SELECT fee::text,priority::text FROM faucet_transactions WHERE payout_id=$1 AND sequence=$2", &[&id,&(sequence-1)]).await?;
            if fee <= amount(&old, "fee")?.0 || priority <= amount(&old, "priority")?.0 {
                return Ok(());
            }
        } else {
            if replacing.is_some() {
                return Ok(());
            }
            let next = tx
                .query_one(
                    "SELECT next_nonce::text FROM faucet_signers WHERE asset_id=$1 FOR UPDATE",
                    &[&self.policy().asset.id],
                )
                .await?
                .get::<_, Option<String>>(0)
                .map(|s| s.parse::<u64>().map_err(|_| internal()))
                .transpose()?;
            if next.is_none() && pending != latest
                || next.is_some_and(|n| pending > n || latest > n)
            {
                tx.execute("UPDATE faucet_assets SET paused=true,inventory_healthy=false,payout_fault='unexplained_nonce_consumption' WHERE id=$1", &[&self.policy().asset.id]).await?;
                tx.commit().await?;
                return Err(Error::configuration());
            }
            nonce = next.unwrap_or(latest);
            sequence = 0;
            let following = nonce.checked_add(1).ok_or_else(internal)?;
            tx.execute("INSERT INTO faucet_nonce_allocations(asset_id,nonce,payout_id) VALUES($1,$2::text::numeric,$3)", &[&self.policy().asset.id,&nonce.to_string(),&id]).await?;
            tx.execute(
                "UPDATE faucet_signers SET next_nonce=$2::text::numeric WHERE asset_id=$1",
                &[&self.policy().asset.id, &following.to_string()],
            )
            .await?;
        }
        let payment = signer.sign(
            policy,
            address(&row, "recipient")?,
            amount(&row, "amount_text")?,
            nonce,
            fee,
            priority,
        )?;
        if payment.nonce != nonce {
            return Err(internal());
        }
        let attempt = Uuid::new_v4();
        tx.execute("INSERT INTO faucet_transactions(id,payout_id,sequence,hash,raw,fee,priority,created_at) VALUES($1,$2,$3,$4,$5,$6::text::numeric,$7::text::numeric,$8)", &[&attempt,&id,&sequence,&&payment.hash.0[..],&payment.raw,&payment.fee.to_string(),&payment.priority.to_string(),&now]).await?;
        tx.execute(
            "UPDATE faucet_payouts SET state='prepared',error=NULL,confirmations=0 WHERE id=$1",
            &[&id],
        )
        .await?;
        tx.execute("INSERT INTO faucet_payout_events(payout_id,state,transaction_hash,created_at) VALUES($1,'prepared',$2,$3)", &[&id,&&payment.hash.0[..],&now]).await?;
        tx.commit().await?;
        Ok(())
    }

    /// Attempt admission is committed before the network call, including calls whose response is lost.
    pub(crate) async fn admit_broadcast(
        &self,
        id: Uuid,
        attempt: Uuid,
        policy: &PayoutPolicy,
    ) -> Result<bool> {
        let mut connection = self.pool.get().await?;
        let tx = connection.transaction().await?;
        let asset = self.lock(&tx).await?;
        if asset.get::<_, Option<Value>>("payout_policy") != Some(serde_json::to_value(policy)?)
            || asset.get::<_, Option<String>>("payout_fault").is_some()
            || asset.get::<_, bool>("payouts_paused")
        {
            return Ok(false);
        }
        let job = tx
            .query_one(
                "SELECT state FROM faucet_payouts WHERE id=$1 FOR UPDATE",
                &[&id],
            )
            .await?;
        if !active(state(job.get("state"))?) {
            return Ok(false);
        }
        let now = Self::clock(&tx).await?;
        let row=tx.query_opt("UPDATE faucet_transactions SET broadcast_count=broadcast_count+1,last_broadcast_at=$3 WHERE id=$1 AND payout_id=$2 AND last_broadcast_at <= $3::bigint-$4::bigint AND (SELECT COALESCE(SUM(broadcast_count),0) FROM faucet_transactions WHERE payout_id=$2) < $5 RETURNING hash", &[&attempt,&id,&now,&i64::from(policy.broadcast_interval_seconds),&i64::from(policy.max_broadcast_attempts)]).await?;
        let Some(row) = row else {
            return Ok(false);
        };
        tx.execute(
            "UPDATE faucet_payouts SET state='broadcast',error=NULL WHERE id=$1",
            &[&id],
        )
        .await?;
        tx.execute("INSERT INTO faucet_payout_events(payout_id,state,transaction_hash,created_at) VALUES($1,'broadcast',$2,$3)", &[&id,&row.get::<_,Vec<u8>>("hash"),&now]).await?;
        tx.commit().await?;
        Ok(true)
    }

    pub(crate) async fn reconcile_payment(
        &self,
        id: Uuid,
        confirmations: u64,
        reason: Option<&'static str>,
    ) -> Result<()> {
        let mut connection = self.pool.get().await?;
        let tx = connection.transaction().await?;
        self.lock(&tx).await?;
        let now = Self::clock(&tx).await?;
        let changed=tx.execute("UPDATE faucet_payouts SET state='reconciling',confirmations=$2,error=$3 WHERE id=$1 AND state IN ('queued','prepared','broadcast','reconciling') AND (state!='reconciling' OR confirmations!=$2 OR error IS DISTINCT FROM $3)", &[&id,&(confirmations.min(i64::MAX as u64) as i64),&reason]).await?;
        if changed > 0 {
            tx.execute("INSERT INTO faucet_payout_events(payout_id,state,reason,created_at) VALUES($1,'reconciling',$2,$3)", &[&id,&reason,&now]).await?;
        }
        tx.commit().await?;
        Ok(())
    }

    pub(crate) async fn settle_payment(&self, id: Uuid, settlement: Settlement) -> Result<()> {
        let Settlement {
            hash,
            block,
            block_hash,
            success,
            native_spent,
            confirmations,
        } = settlement;
        let mut connection = self.pool.get().await?;
        let tx = connection.transaction().await?;
        let asset = self.lock(&tx).await?;
        let row=tx.query_one("SELECT *,amount::text AS amount_text,native_reserved::text AS reserve_text FROM faucet_payouts WHERE id=$1 FOR UPDATE", &[&id]).await?;
        if !active(state(row.get("state"))?) {
            return Ok(());
        }
        if block > asset.get::<_, i64>("inventory_block") as u64
            || confirmations < row.get::<_, i64>("required_confirmations") as u64
        {
            return Err(capacity());
        }
        if tx
            .query_opt(
                "SELECT id FROM faucet_transactions WHERE payout_id=$1 AND hash=$2",
                &[&id, &&hash.0[..]],
            )
            .await?
            .is_none()
        {
            return Err(internal());
        }
        let value = amount(&row, "amount_text")?.to_string();
        let reserve = amount(&row, "reserve_text")?;
        let session: Uuid = row.get("session_id");
        let day: i64 = row.get("budget_day");
        let now = Self::clock(&tx).await?;
        tx.execute("INSERT INTO faucet_settlements(payout_id,transaction_hash,block_number,block_hash,succeeded,amount,native_spent,settled_at) VALUES($1,$2,$3,$4,$5,$6::text::numeric,$7::text::numeric,$8)", &[&id,&&hash.0[..],&(block as i64),&&block_hash.0[..],&success,&value,&native_spent.to_string(),&now]).await?;
        tx.execute("UPDATE faucet_sessions SET reserved=reserved-$2::text::numeric,paid=paid+CASE WHEN $3 THEN $2::text::numeric ELSE 0 END WHERE id=$1", &[&session,&value,&success]).await?;
        tx.execute("UPDATE faucet_assets SET liability=liability-CASE WHEN $3 THEN $2::text::numeric ELSE 0 END,native_reserved=native_reserved-$4::text::numeric WHERE id=$1", &[&self.policy().asset.id,&value,&success,&reserve.to_string()]).await?;
        tx.execute("UPDATE faucet_payout_budgets SET native_reserved=native_reserved-$3::text::numeric,native_spent=native_spent+$4::text::numeric WHERE asset_id=$1 AND start_at=$2", &[&self.policy().asset.id,&day,&reserve.to_string(),&native_spent.to_string()]).await?;
        let state = if success { "confirmed" } else { "failed" };
        let reason = if success {
            None
        } else {
            Some("transaction_reverted")
        };
        tx.execute(
            "UPDATE faucet_payouts SET state=$2,error=$3,confirmations=$4 WHERE id=$1",
            &[
                &id,
                &state,
                &reason,
                &(confirmations.min(i64::MAX as u64) as i64),
            ],
        )
        .await?;
        tx.execute("INSERT INTO faucet_payout_events(payout_id,state,transaction_hash,block_number,block_hash,reason,created_at) VALUES($1,$2,$3,$4,$5,$6,$7)", &[&id,&state,&&hash.0[..],&(block as i64),&&block_hash.0[..],&reason,&now]).await?;
        if native_spent > reserve {
            tx.execute("UPDATE faucet_assets SET paused=true,payout_fault='native_fee_reserve_exceeded',inventory_healthy=false WHERE id=$1", &[&self.policy().asset.id]).await?;
        }
        tx.commit().await?;
        Ok(())
    }
}
