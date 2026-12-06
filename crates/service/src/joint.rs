//! One proof, two ledgers, one PostgreSQL commit. Payout workers remain isolated by schema.
use crate::{Error, Policy, Result, Service};
use eqty_faucet_protocol::*;
use sha2::{Digest, Sha256};
use uuid::Uuid;

#[derive(Clone)]
pub struct JointService {
    pub eqty: Service,
    pub eth: Service,
}
impl JointService {
    pub async fn connect(
        database: &str,
        eqty: Policy,
        eqty_key: [u8; 32],
        eth: Policy,
        eth_key: [u8; 32],
        verifiers: usize,
    ) -> Result<Self> {
        if eqty.asset.token.is_none()
            || eth.asset.token.is_some()
            || eqty.asset.chain_id != 84532
            || eqty.asset.network != "base-sepolia"
            || eth.asset.network != eqty.asset.network
            || eqty.asset.symbol != "EQTY"
            || eth.asset.symbol != "ETH"
            || eqty.asset.chain_id != eth.asset.chain_id
            || eqty.asset.difficulty != eth.asset.difficulty
            || eqty.proofs_per_challenge != eth.proofs_per_challenge
            || eqty.challenge_lifetime_seconds != eth.challenge_lifetime_seconds
        {
            return Err(Error::configuration());
        }
        // Refuse to hide an unmigrated legacy ledger behind fresh empty schemas.
        let (preflight, driver) = tokio_postgres::connect(database, tokio_postgres::NoTls).await?;
        tokio::spawn(async move {
            let _ = driver.await;
        });
        if preflight
            .query_one(
                "SELECT to_regclass('public.faucet_assets') IS NOT NULL",
                &[],
            )
            .await?
            .get::<_, bool>(0)
        {
            return Err(Error::configuration());
        }
        drop(preflight);
        let mut eqty = Service::connect_schema(database, eqty, eqty_key, verifiers, "eqty").await?;
        let eth = Service::connect_schema(database, eth, eth_key, verifiers, "eth").await?;
        eqty.native_reward = Some(NativeReward {
            asset_id: eth.policy().asset.id.clone(),
            policy_version: eth.policy().asset.policy_version,
            reward: eth.policy().asset.reward,
        });
        let joint = Self { eqty, eth };
        let mut connection = joint.eqty.pool.get().await?;
        let tx = connection.transaction().await?;
        tx.execute("SELECT pg_advisory_xact_lock(706873501195)", &[])
            .await?;
        tx.batch_execute("CREATE TABLE IF NOT EXISTS public.faucet_joint_schema(version integer PRIMARY KEY,checksum bytea NOT NULL)").await?;
        let sql = include_str!("joint.sql");
        let checksum = Sha256::digest(sql.as_bytes()).to_vec();
        if let Some(row) = tx
            .query_opt(
                "SELECT checksum FROM public.faucet_joint_schema WHERE version=1",
                &[],
            )
            .await?
        {
            if row.get::<_, Vec<u8>>(0) != checksum {
                return Err(Error::configuration());
            }
        } else {
            tx.batch_execute(sql).await?;
            tx.execute(
                "INSERT INTO public.faucet_joint_schema VALUES(1,$1)",
                &[&checksum],
            )
            .await?;
        }
        tx.commit().await?;
        drop(connection);
        Ok(joint)
    }
    pub async fn assets(&self) -> Result<Vec<Asset>> {
        let mut eth = self.eth.asset().await?;
        let mut eqty = self.eqty.asset().await?;
        let check=self.eqty.pool.get().await?.query_one("SELECT public.joint_native_funded($1::text::numeric,floor(extract(epoch FROM clock_timestamp()))::bigint)", &[&(self.eth.policy().asset.reward.0*u128::from(self.eth.policy().proofs_per_challenge)).to_string()]).await.is_ok();
        let available = eth.available && eqty.available && check;
        eth.available = available;
        eqty.available = available;
        Ok(vec![eth, eqty])
    }
    pub async fn create_session(&self, request: SessionRequest) -> Result<SessionCreated> {
        if request.asset_id != self.eth.policy().asset.id {
            return Err(Error::new(ErrorCode::UnsupportedAsset));
        }
        let created = self
            .eqty
            .create_session(SessionRequest {
                asset_id: self.eqty.policy().asset.id.clone(),
                recipient: request.recipient,
            })
            .await?;
        Ok(SessionCreated {
            asset: self.assets().await?.remove(0),
            ..created
        })
    }
    pub async fn authenticate(&self, id: Uuid, token: &str) -> Result<()> {
        self.eqty.authenticate_session(id, token).await?;
        if self
            .eqty
            .pool
            .get()
            .await?
            .query_opt(
                "SELECT id FROM public.faucet_joint_sessions WHERE id=$1",
                &[&id],
            )
            .await?
            .is_none()
        {
            return Err(Error::new(ErrorCode::UnsupportedVersion));
        }
        Ok(())
    }
    pub async fn session(&self, id: Uuid, token: &str) -> Result<SessionStatus> {
        self.authenticate(id, token).await?;
        let mut status = self.eth.session(id, token).await?;
        status.asset = self.assets().await?.remove(0);
        Ok(status)
    }
    pub async fn challenge(&self, id: Uuid, token: &str) -> Result<ChallengeEnvelope> {
        self.authenticate(id, token).await?;
        self.eqty.challenge(id, token).await
    }
    pub async fn submit(
        &self,
        id: Uuid,
        token: &str,
        request: ProofRequest,
    ) -> Result<ProofAccepted> {
        self.authenticate(id, token).await?;
        let native = request
            .envelope
            .challenge
            .native_reward
            .as_ref()
            .ok_or_else(|| Error::new(ErrorCode::InvalidProof))?
            .reward;
        let result = self.eqty.submit(id, token, request).await?;
        Ok(ProofAccepted {
            credited: native,
            balance: self.eth.session(id, token).await?.balance,
            ..result
        })
    }
}
