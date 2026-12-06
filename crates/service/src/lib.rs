//! Persistent faucet accounting. The inventory adapter is trusted, not an HTTP API.
pub mod api;
pub mod config;
pub mod joint;
pub mod listener;
pub mod metrics;
mod payout_store;
pub mod payouts;
pub mod rpc;
pub mod site;
mod store;
pub mod worker;

pub use config::{AssetPolicy, InventorySnapshot, Policy};
pub use store::Service;

use axum::{
    http::StatusCode,
    response::{IntoResponse, Response},
};
use eqty_faucet_protocol::{ApiError, ErrorCode};

pub type Result<T> = std::result::Result<T, Error>;

#[derive(Debug, thiserror::Error)]
#[error("{message}")]
pub struct Error {
    pub code: ErrorCode,
    pub status: StatusCode,
    message: &'static str,
}

impl Error {
    pub fn new(code: ErrorCode) -> Self {
        let (status, message) = match code {
            ErrorCode::InvalidRequest => (StatusCode::BAD_REQUEST, "invalid request"),
            ErrorCode::InsufficientCredit
            | ErrorCode::PayoutPending
            | ErrorCode::IdempotencyConflict => (
                StatusCode::CONFLICT,
                "payout conflicts with available credit or existing request",
            ),
            ErrorCode::InvalidProof => (StatusCode::BAD_REQUEST, "invalid proof"),
            ErrorCode::StaleChallenge => (StatusCode::CONFLICT, "challenge expired or exhausted"),
            ErrorCode::UnauthorizedSession => {
                (StatusCode::UNAUTHORIZED, "invalid session credential")
            }
            ErrorCode::UnsupportedAsset => (StatusCode::BAD_REQUEST, "unsupported asset"),
            ErrorCode::UnsupportedVersion => {
                (StatusCode::BAD_REQUEST, "unsupported protocol version")
            }
            ErrorCode::CapacityExhausted => (
                StatusCode::SERVICE_UNAVAILABLE,
                "issuance capacity exhausted",
            ),
            ErrorCode::TreasuryUnavailable => (
                StatusCode::SERVICE_UNAVAILABLE,
                "treasury unavailable; credit is preserved",
            ),
            ErrorCode::Overloaded => (
                StatusCode::TOO_MANY_REQUESTS,
                "capacity temporarily unavailable",
            ),
            _ => (StatusCode::INTERNAL_SERVER_ERROR, "internal service error"),
        };
        Self {
            code,
            status,
            message,
        }
    }
    pub(crate) fn configuration() -> Self {
        Self {
            code: ErrorCode::Internal,
            status: StatusCode::INTERNAL_SERVER_ERROR,
            message: "invalid service configuration or persisted identity; inspect operator configuration",
        }
    }
}

impl IntoResponse for Error {
    fn into_response(self) -> Response {
        let retry = matches!(
            self.code,
            ErrorCode::CapacityExhausted | ErrorCode::TreasuryUnavailable | ErrorCode::Overloaded
        )
        .then_some(5);
        let mut response = (
            self.status,
            axum::Json(ApiError {
                code: self.code,
                message: self.message.into(),
                retry_after_seconds: retry,
            }),
        )
            .into_response();
        if retry.is_some() {
            response
                .headers_mut()
                .insert("Retry-After", "5".parse().unwrap());
        }
        response
    }
}

impl From<tokio_postgres::Error> for Error {
    fn from(error: tokio_postgres::Error) -> Self {
        // Never log query parameters, bearer credentials or connection strings.
        if let Some(db) = error.as_db_error() {
            if db.code().code() == "P0001" {
                return Self::new(match db.message() {
                    "joint_treasury" => ErrorCode::TreasuryUnavailable,
                    "joint_capacity" => ErrorCode::CapacityExhausted,
                    "joint_overloaded" => ErrorCode::Overloaded,
                    "joint_stale" => ErrorCode::StaleChallenge,
                    _ => ErrorCode::InvalidProof,
                });
            }
            eprintln!(
                "PostgreSQL operation failed (SQLSTATE {})",
                db.code().code()
            );
        }
        if error
            .as_db_error()
            .is_none_or(|db| matches!(db.code().code(), "55P03" | "57014" | "40001" | "40P01"))
        {
            return Self::new(ErrorCode::Overloaded);
        }
        Self::new(ErrorCode::Internal)
    }
}

impl From<deadpool_postgres::PoolError> for Error {
    fn from(_: deadpool_postgres::PoolError) -> Self {
        Self::new(ErrorCode::Overloaded)
    }
}

impl From<serde_json::Error> for Error {
    fn from(_: serde_json::Error) -> Self {
        Self::new(ErrorCode::Internal)
    }
}
