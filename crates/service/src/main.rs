use eqty_faucet_service::{
    Policy, Service, api,
    listener::{LimitedListener, Peer},
};
use std::{env, net::SocketAddr, time::Duration};

#[tokio::main]
async fn main() {
    if run().await.is_err() {
        // Configuration can include connection credentials. Never print input or sources.
        eprintln!("Service startup or execution failed; check policy, key and database readiness.");
        std::process::exit(1);
    }
}

async fn run() -> Result<(), Box<dyn std::error::Error>> {
    let policy: Policy = serde_json::from_slice(&std::fs::read(env::var("FAUCET_POLICY_FILE")?)?)?;
    let mut key = [0u8; 32];
    hex::decode_to_slice(env::var("FAUCET_CHALLENGE_KEY")?, &mut key)?;
    let database = env::var("FAUCET_DATABASE_URL")?;
    let service = Service::connect(&database, policy, key, 4).await?;
    let address: SocketAddr = env::var("FAUCET_LISTEN")
        .unwrap_or_else(|_| "127.0.0.1:8080".into())
        .parse()?;
    let listener = tokio::net::TcpListener::bind(address).await?;
    let address = listener.local_addr()?;
    let maintenance = service.clone();
    let task = tokio::spawn(async move {
        let mut interval = tokio::time::interval(Duration::from_secs(5));
        loop {
            interval.tick().await;
            if maintenance.maintain().await.is_err() {
                eprintln!("Reservation maintenance temporarily unavailable");
            }
        }
    });
    eprintln!("EQTY faucet service listening on {address}");
    let result = axum::serve(
        LimitedListener::new(listener, 256)?,
        api::router(service).into_make_service_with_connect_info::<Peer>(),
    )
    .with_graceful_shutdown(async {
        let _ = tokio::signal::ctrl_c().await;
    })
    .await;
    task.abort();
    result?;
    Ok(())
}
