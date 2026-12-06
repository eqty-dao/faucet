use eqty_faucet_client::test_support::{Faults, TestService};

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let service = TestService::start_joint(true, Faults::default()).await;
    println!("Local test fixture, no real tokens or persistent service ledger.");
    println!("Endpoint: {}", service.endpoint);
    println!("Use --until 0.000005 EQTY --duration 30s with the CLI.");
    tokio::signal::ctrl_c().await?;
    Ok(())
}
