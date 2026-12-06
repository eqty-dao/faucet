//! cargo run -p eqty-faucet-client --example bounded -- ENDPOINT PRIVATE_STATE_DIR ADDRESS
use eqty_faucet_client::joint::ENDPOINT;
use eqty_faucet_client::{CancellationToken, JointClient, JointOptions};
use eqty_faucet_protocol::Address;
use std::{path::PathBuf, time::Duration};

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args().skip(1);
    let endpoint = args.next().unwrap_or_else(|| ENDPOINT.to_owned());
    let state = PathBuf::from(args.next().ok_or("provide a private state directory")?);
    let recipient: Address = args.next().ok_or("provide a recipient address")?.parse()?;
    let mut client = JointClient::open(&endpoint, &state)?;
    client.prepare("base-sepolia", recipient).await?;
    let cancel = CancellationToken::new();
    let signal_cancel = cancel.clone();
    let signal = tokio::spawn(async move {
        if tokio::signal::ctrl_c().await.is_ok() {
            signal_cancel.cancel();
        }
    });
    let result = client
        .mine(
            JointOptions {
                threads: 1,
                duration: Some(Duration::from_secs(30)),
                ..JointOptions::default()
            },
            cancel,
            |event| {
                println!(
                    "{}",
                    serde_json::to_string(&event).expect("event is serializable")
                );
                Ok(())
            },
        )
        .await;
    signal.abort();
    result?;
    Ok(())
}
