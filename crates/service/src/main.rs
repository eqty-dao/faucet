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
    let payout_settings = [
        "FAUCET_RPC_URL",
        "FAUCET_PAYOUT_POLICY_FILE",
        "FAUCET_SIGNER_KEY_FILE",
    ]
    .map(env::var);
    let payout_worker = match payout_settings {
        [Ok(endpoint), Ok(policy_file), Ok(key_file)] => {
            let payout_policy: eqty_faucet_service::payouts::PayoutPolicy =
                serde_json::from_slice(&std::fs::read(policy_file)?)?;
            let signer = eqty_faucet_service::payouts::Signer::load(
                std::path::Path::new(&key_file),
                payout_policy.signer,
            )?;
            Some(
                eqty_faucet_service::worker::Worker::new(
                    service.clone(),
                    eqty_faucet_service::rpc::Rpc::new(&endpoint)?,
                    signer,
                    payout_policy,
                )
                .await?,
            )
        }
        [
            Err(env::VarError::NotPresent),
            Err(env::VarError::NotPresent),
            Err(env::VarError::NotPresent),
        ] => {
            if service.payouts_configured().await? {
                return Err("configured payouts require RPC, policy and signer on restart".into());
            }
            None
        }
        _ => {
            return Err(
                "payout RPC, policy and signer configuration must be supplied together".into(),
            );
        }
    };
    if let Some(command) = env::args().nth(1) {
        match command.as_str() {
            "acknowledge-payout-fault" => {
                service
                    .acknowledge_payout_fault(&env::var("FAUCET_ACKNOWLEDGE_FAULT")?)
                    .await?
            }
            "pause-issuance" => service.set_issuance_paused(true).await?,
            "resume-issuance" => service.set_issuance_paused(false).await?,
            "pause-payouts" => service.set_payouts_paused(true).await?,
            "resume-payouts" => service.set_payouts_paused(false).await?,
            _ => return Err("unknown operator command".into()),
        }
        return Ok(());
    }
    let payout_task = payout_worker.map(|worker| tokio::spawn(worker.run()));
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
        eqty_faucet_service::site::router()
            .merge(api::router(service))
            .into_make_service_with_connect_info::<Peer>(),
    )
    .with_graceful_shutdown(async {
        let _ = tokio::signal::ctrl_c().await;
    })
    .await;
    task.abort();
    if let Some(task) = payout_task {
        task.abort();
    }
    result?;
    Ok(())
}
