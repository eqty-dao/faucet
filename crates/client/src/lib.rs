//! Reusable, bounded headless faucet flow. The public service need not exist for local tests.

mod api;
pub mod joint;
mod mining;
mod state;

#[cfg(any(test, feature = "test-support"))]
pub mod test_support;

#[cfg(test)]
mod tests;

pub use api::Api;
pub use joint::{Goal, JointClient, JointOptions};
pub use mining::{CompanionSummary, Event, FaucetClient, MiningOptions, MiningSummary, StopReason};
pub use state::{PendingPayout, SavedState, StateStore};
pub use tokio_util::sync::CancellationToken;

use eqty_faucet_protocol::{ErrorCode, ProtocolError};
use thiserror::Error;

#[derive(Debug, Error)]
pub enum ClientError {
    #[error("invalid client configuration: {0}")]
    Configuration(&'static str),
    #[error(
        "saved session belongs to another endpoint, asset or recipient; use a separate state directory"
    )]
    SessionMismatch,
    #[error("another faucet process owns this state directory")]
    StateLocked,
    #[error("state directory or file is insecure, invalid or a symbolic link")]
    InsecureState,
    #[error("state file is corrupt or belongs to an unsupported version")]
    InvalidState,
    #[error("filesystem operation failed: {0}")]
    Io(#[from] std::io::Error),
    #[error("network request failed")]
    Network(#[source] reqwest::Error),
    #[error("unexpected HTTP response ({0}); no redirect was followed")]
    Http(u16),
    #[error("service returned {code:?} (HTTP {status})")]
    Remote {
        code: ErrorCode,
        status: u16,
        retry_after: Option<u64>,
    },
    #[error("service response violates the faucet protocol")]
    InvalidResponse,
    #[error("service response exceeds the size limit")]
    ResponseTooLarge,
    #[error("no saved session; run mine with a recipient first")]
    NoSession,
    #[error("payout definitively failed; inspect status before starting another payout")]
    PayoutFailed,
    #[error("CPU worker failed")]
    Worker,
    #[error(transparent)]
    Protocol(#[from] ProtocolError),
    #[error(transparent)]
    Pow(#[from] eqty_faucet_pow::PowError),
}

impl ClientError {
    pub fn exit_code(&self) -> i32 {
        match self {
            Self::Configuration(_) | Self::SessionMismatch | Self::NoSession => 2,
            Self::Remote {
                code:
                    ErrorCode::CapacityExhausted
                    | ErrorCode::TreasuryUnavailable
                    | ErrorCode::InsufficientCredit,
                ..
            } => 3,
            Self::Network(_)
            | Self::Http(429 | 502 | 503 | 504)
            | Self::Remote {
                status: 429 | 502 | 503 | 504,
                ..
            } => 4,
            _ => 5,
        }
    }

    pub(crate) fn retry_delay(&self, attempt: usize) -> Option<std::time::Duration> {
        let delay = match self {
            Self::Network(_) | Self::Http(429 | 502 | 503 | 504) => 1u64 << attempt.min(4),
            Self::Remote {
                code: ErrorCode::Overloaded | ErrorCode::PayoutPending,
                retry_after,
                ..
            } => retry_after.unwrap_or(1u64 << attempt.min(4)),
            _ => return None,
        };
        Some(std::time::Duration::from_secs(delay.clamp(1, 30)))
    }
}

/// Explicit public asset selection. Existing callers continue to select EQTY.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FaucetAsset {
    Eqty,
    Eth,
}
impl FaucetAsset {
    pub fn endpoint(self) -> &'static str {
        match self {
            Self::Eqty => eqty_faucet_protocol::DEFAULT_ENDPOINT,
            Self::Eth => "https://faucet.eqty.me/api/v2",
        }
    }
    pub fn matches(self, asset: &eqty_faucet_protocol::Asset) -> bool {
        match self {
            Self::Eqty => asset.token.is_some() && asset.symbol == "EQTY",
            Self::Eth => asset.token.is_none() && asset.symbol == "ETH",
        }
    }
}
