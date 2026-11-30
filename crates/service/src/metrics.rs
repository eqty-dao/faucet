//! Aggregate operator telemetry on a separate private listener. Never expose session or signer secrets.
use crate::{Error, Result, Service};
use axum::{
    Router,
    extract::State,
    response::{IntoResponse, Response},
    routing::get,
};
use eqty_faucet_protocol::ErrorCode;
use std::sync::Arc;
use tokio::sync::Semaphore;
#[derive(Clone)]
struct Metrics {
    service: Service,
    permits: Arc<Semaphore>,
}
pub fn router(service: Service) -> Router {
    Router::new()
        .route("/metrics", get(handle))
        .with_state(Metrics {
            service,
            permits: Arc::new(Semaphore::new(2)),
        })
}
async fn handle(State(state): State<Metrics>) -> Response {
    let Ok(_permit) = state.permits.try_acquire() else {
        return Error::new(ErrorCode::Overloaded).into_response();
    };
    match tokio::time::timeout(std::time::Duration::from_secs(8), render(&state.service)).await {
        Ok(Ok(value)) => (
            [
                ("Content-Type", "text/plain; version=0.0.4; charset=utf-8"),
                ("Cache-Control", "no-store"),
            ],
            value,
        )
            .into_response(),
        _ => Error::new(ErrorCode::TreasuryUnavailable).into_response(),
    }
}
async fn render(service: &Service) -> Result<String> {
    let connection = service.pool.get().await?;
    let row=connection.query_one("SELECT liability::text,challenge_reserved::text,inventory::text,native_balance::text,native_reserved::text,paused,payouts_paused,payout_fault IS NOT NULL AS fault,inventory_healthy,inventory_block,GREATEST(0,floor(extract(epoch FROM clock_timestamp()))::bigint-inventory_at) AS inventory_age FROM faucet_assets WHERE id=$1",&[&service.policy().asset.id]).await?;
    let mut output = String::new();
    for (name, column) in [
        ("credit_liability_base_units", "liability"),
        ("challenge_reserved_base_units", "challenge_reserved"),
        ("token_inventory_base_units", "inventory"),
        ("native_balance_wei", "native_balance"),
        ("native_reserved_wei", "native_reserved"),
    ] {
        let value: String = row.get(column);
        output.push_str(&format!(
            "# TYPE eqty_faucet_{name} gauge\neqty_faucet_{name} {value}\n"
        ));
    }
    for (name, column) in [
        ("issuance_paused", "paused"),
        ("payouts_paused", "payouts_paused"),
        ("critical_fault", "fault"),
        ("inventory_healthy", "inventory_healthy"),
    ] {
        let value = i32::from(row.get::<_, bool>(column));
        output.push_str(&format!(
            "# TYPE eqty_faucet_{name} gauge\neqty_faucet_{name} {value}\n"
        ));
    }
    for column in ["inventory_block", "inventory_age"] {
        let value: i64 = row.get(column);
        output.push_str(&format!(
            "# TYPE eqty_faucet_{column} gauge\neqty_faucet_{column} {value}\n"
        ));
    }
    let jobs=connection.query("SELECT state,COUNT(*) AS count FROM faucet_payouts WHERE state IN ('queued','prepared','broadcast','reconciling') GROUP BY state",&[]).await?;
    output.push_str("# TYPE eqty_faucet_pending_payouts gauge\n");
    for state in ["queued", "prepared", "broadcast", "reconciling"] {
        let count = jobs
            .iter()
            .find(|r| r.get::<_, &str>("state") == state)
            .map_or(0, |r| r.get::<_, i64>("count"));
        output.push_str(&format!(
            "eqty_faucet_pending_payouts{{state=\"{state}\"}} {count}\n"
        ));
    }
    let budgets=connection.query("SELECT period,issued::text,reserved::text FROM faucet_budgets WHERE asset_id=$1 AND start_at=(floor(extract(epoch FROM clock_timestamp()))::bigint/period)*period",&[&service.policy().asset.id]).await?;
    for period in [3600i64, 86400] {
        let budget = budgets.iter().find(|r| r.get::<_, i64>("period") == period);
        for column in ["issued", "reserved"] {
            let value = budget.map_or_else(|| "0".into(), |r| r.get::<_, String>(column));
            output.push_str(&format!("eqty_faucet_credit_budget_{column}_base_units{{period_seconds=\"{period}\"}} {value}\n"));
        }
    }
    let gas=connection.query_opt("SELECT native_reserved::text,native_spent::text,token_allocated::text FROM faucet_payout_budgets WHERE asset_id=$1 AND start_at=(floor(extract(epoch FROM clock_timestamp()))::bigint/86400)*86400",&[&service.policy().asset.id]).await?;
    for (name, column) in [
        ("payout_native_allocated_reserved_wei", "native_reserved"),
        ("payout_native_allocated_spent_wei", "native_spent"),
        ("payout_token_allocated_base_units", "token_allocated"),
    ] {
        let value = gas
            .as_ref()
            .map_or_else(|| "0".into(), |r| r.get::<_, String>(column));
        output.push_str(&format!(
            "# TYPE eqty_faucet_{name} gauge\neqty_faucet_{name} {value}\n"
        ));
    }
    output.push_str(&format!("# TYPE eqty_faucet_pow_verifications_total counter\neqty_faucet_pow_verifications_total {}\n# TYPE eqty_faucet_active_verifiers gauge\neqty_faucet_active_verifiers {}\n",service.verification_count(),service.active_verifiers()));
    Ok(output)
}
