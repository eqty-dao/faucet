//! The public mining action always earns both assets with one solver.
use crate::*;
use eqty_faucet_protocol::*;
use std::{path::Path, time::Duration};

pub const ENDPOINT: &str = "https://faucet.eqty.me/api/v3";
#[derive(Clone, Debug)]
pub struct Goal {
    pub amount: Amount,
    pub asset: FaucetAsset,
}
#[derive(Clone, Debug)]
pub struct JointOptions {
    pub threads: usize,
    pub duration: Option<Duration>,
    pub until: Option<Goal>,
    pub continuous: bool,
}
impl Default for JointOptions {
    fn default() -> Self {
        Self {
            threads: 1,
            duration: None,
            until: None,
            continuous: false,
        }
    }
}
pub struct JointClient {
    pub eth: FaucetClient,
    pub eqty: FaucetClient,
}
fn proofs(amount: Amount, reward: Amount) -> Result<u128, ClientError> {
    if amount.0 == 0 || reward.0 == 0 {
        return Err(ClientError::Configuration(
            "target and reward must be positive",
        ));
    }
    Ok(amount.0 / reward.0 + u128::from(!amount.0.is_multiple_of(reward.0)))
}
impl JointClient {
    pub fn open(endpoint: &str, directory: &Path) -> Result<Self, ClientError> {
        let mut url = reqwest::Url::parse(endpoint)
            .map_err(|_| ClientError::Configuration("invalid joint endpoint"))?;
        if url.path().trim_end_matches('/') != "/api/v3" {
            return Err(ClientError::Configuration("joint mining requires /api/v3"));
        }
        url.set_path("/api/v1");
        Ok(Self {
            eth: FaucetClient::open(endpoint, &directory.join("eth"))?,
            eqty: FaucetClient::open(url.as_str(), &directory.join("eqty"))?,
        })
    }
    pub async fn prepare(&mut self, network: &str, recipient: Address) -> Result<(), ClientError> {
        self.eth
            .prepare_asset(FaucetAsset::Eth, network, recipient)
            .await?;
        // Both HTTP origins are the supplied joint endpoint; the companion path is fixed.
        let mut url =
            reqwest::Url::parse(self.eth.endpoint()).map_err(|_| ClientError::InvalidState)?;
        url.set_path("/api/v3");
        let assets = Api::new(url.as_str())?.assets().await?;
        let asset = assets
            .into_iter()
            .find(|a| FaucetAsset::Eqty.matches(a))
            .ok_or(ClientError::InvalidResponse)?;
        self.eqty.attach(self.eth.session()?, asset).await?;
        Ok(())
    }
    pub fn target(&self, options: &JointOptions) -> Result<Option<Amount>, ClientError> {
        if options.continuous {
            if options.until.is_some() || options.duration.is_some() {
                return Err(ClientError::Configuration(
                    "continuous conflicts with until and duration",
                ));
            }
            return Ok(None);
        }
        let native = self.eth.asset()?;
        let eqty = self.eqty.asset()?;
        let count = if let Some(goal) = &options.until {
            proofs(
                goal.amount,
                if goal.asset == FaucetAsset::Eth {
                    native.reward
                } else {
                    eqty.reward
                },
            )?
        } else if options.duration.is_some() {
            return Ok(None);
        } else {
            proofs(native.min_payout, native.reward)?.max(proofs(eqty.min_payout, eqty.reward)?)
        };
        Ok(Some(Amount(count.checked_mul(native.reward.0).ok_or(
            ClientError::Configuration("target exceeds supported amount"),
        )?)))
    }
    pub async fn mine(
        &mut self,
        options: JointOptions,
        cancel: CancellationToken,
        emit: impl FnMut(Event) -> Result<(), ClientError>,
    ) -> Result<MiningSummary, ClientError> {
        let until = self.target(&options)?;
        self.eth
            .mine_impl(
                MiningOptions {
                    threads: options.threads,
                    duration: options.duration,
                    until,
                },
                options.continuous,
                Some(&mut self.eqty),
                cancel,
                emit,
            )
            .await
    }
    pub async fn status(&mut self) -> Result<Vec<SessionStatus>, ClientError> {
        Ok(vec![self.eth.status().await?, self.eqty.status().await?])
    }
    pub async fn payouts(
        &mut self,
        mut emit: impl FnMut(Event) -> Result<(), ClientError>,
    ) -> Result<(), ClientError> {
        for client in [&mut self.eth, &mut self.eqty] {
            let status = client.status().await?;
            if status.balance.available < status.asset.min_payout
                && status.pending_payouts.is_empty()
            {
                continue;
            }
            let asset = status.asset;
            client
                .payout(None, &mut |event| {
                    emit(Event::AssetEvent {
                        asset: asset.clone(),
                        data: Box::new(event),
                    })
                })
                .await?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{Faults, TestService};
    #[tokio::test]
    async fn duration_and_cancel_bound_joint_work_without_losing_either_balance() {
        let service = TestService::start_joint(false, Faults::default()).await;
        let state = tempfile::tempdir().unwrap();
        let mut client = JointClient::open(&service.endpoint, state.path()).unwrap();
        client
            .prepare("base-sepolia", Address([5; 20]))
            .await
            .unwrap();
        let summary = client
            .mine(
                JointOptions {
                    duration: Some(Duration::from_millis(100)),
                    ..JointOptions::default()
                },
                CancellationToken::new(),
                |_| Ok(()),
            )
            .await
            .unwrap();
        assert_eq!(summary.reason, StopReason::Duration);
        let token = CancellationToken::new();
        let cancel = token.clone();
        let summary = client
            .mine(
                JointOptions {
                    continuous: true,
                    ..JointOptions::default()
                },
                token,
                |event| {
                    if matches!(event, Event::AssetEvent { .. }) {
                        cancel.cancel();
                    }
                    Ok(())
                },
            )
            .await
            .unwrap();
        assert_eq!(summary.reason, StopReason::Interrupted);
        let statuses = client.status().await.unwrap();
        assert_eq!(statuses[0].balance.earned, statuses[1].balance.earned);
    }
}
