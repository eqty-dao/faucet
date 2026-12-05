use crate::{Error, Result};
use eqty_faucet_protocol::*;
use serde::{Deserialize, Serialize};

/// Economic values have no defaults: publication requires an explicit operator policy.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Policy {
    pub asset: AssetPolicy,
    pub hour_budget: Amount,
    pub day_budget: Amount,
    pub liability_limit: Amount,
    pub challenge_lifetime_seconds: u32,
    pub proofs_per_challenge: u32,
    pub max_open_challenges_per_session: u32,
    pub inventory_max_age_seconds: u32,
    pub sessions_per_minute: u32,
    pub max_sessions: u32,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AssetPolicy {
    pub id: String,
    pub network: String,
    pub chain_id: u64,
    /// None identifies the native currency; Some identifies an ERC20 contract.
    pub token: Option<Address>,
    pub symbol: String,
    pub decimals: u8,
    pub policy_version: u32,
    pub reward: Amount,
    pub difficulty: Word,
    pub min_payout: Amount,
    pub max_payout: Amount,
    pub auto_payout: Option<Amount>,
    pub explorer_transaction_url: String,
}

impl Policy {
    pub fn validate(&self) -> Result<()> {
        let a = &self.asset;
        let quote_cost = a
            .reward
            .0
            .checked_mul(self.proofs_per_challenge.into())
            .ok_or_else(Error::configuration)?;
        if a.id.is_empty()
            || a.id.len() > 80
            || a.network != "base-sepolia"
            || a.chain_id != 84532
            || a.token == Some(Address::default())
            || (a.token.is_some() && a.symbol != "EQTY")
            || (a.token.is_none() && (a.symbol != "ETH" || a.decimals != 18))
            || a.decimals > 38
            || a.policy_version == 0
            || a.reward.0 == 0
            || !(2..=MAX_DIFFICULTY).contains(&a.difficulty.0)
            || a.min_payout.0 == 0
            || a.max_payout < a.min_payout
            || a.auto_payout
                .is_some_and(|v| v < a.min_payout || v > a.max_payout)
            || !a.explorer_transaction_url.starts_with("https://")
            || !(1..=3600).contains(&self.challenge_lifetime_seconds)
            || !(1..=4096).contains(&self.proofs_per_challenge)
            || !(1..=16).contains(&self.max_open_challenges_per_session)
            || !(1..=300).contains(&self.inventory_max_age_seconds)
            || self.sessions_per_minute == 0
            || self.sessions_per_minute > 100_000
            || self.max_sessions == 0
            || self.max_sessions > 10_000_000
            || self.hour_budget.0 == 0
            || self.day_budget < self.hour_budget
            || self.liability_limit.0 == 0
            || quote_cost > self.hour_budget.0
            || quote_cost > self.day_budget.0
            || quote_cost > self.liability_limit.0
        {
            return Err(Error::configuration());
        }
        Ok(())
    }

    pub fn advertised(&self, available: bool) -> Asset {
        let a = &self.asset;
        Asset {
            id: a.id.clone(),
            network: a.network.clone(),
            chain_id: a.chain_id,
            token: a.token,
            symbol: a.symbol.clone(),
            decimals: a.decimals,
            policy_version: a.policy_version,
            reward: a.reward,
            difficulty: a.difficulty,
            min_payout: a.min_payout,
            max_payout: a.max_payout,
            auto_payout: a.auto_payout,
            available,
            explorer_transaction_url: a.explorer_transaction_url.clone(),
        }
    }
}

/// An observation from a trusted inventory adapter, never a public HTTP request.
pub struct InventorySnapshot {
    pub chain_id: u64,
    /// None identifies the native currency; Some identifies an ERC20 contract.
    pub token: Option<Address>,
    pub balance: Amount,
    pub gas_sufficient: bool,
    pub rpc_healthy: bool,
}
