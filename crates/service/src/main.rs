use eqty_faucet_service::{
    Policy, Service, api,
    listener::{LimitedListener, Peer},
};
use std::{env, net::SocketAddr, time::Duration};

#[tokio::main]
async fn main() {
    if env::args().nth(1).as_deref() == Some("--version") {
        println!(
            "eqty-faucet-service {} ({})",
            env!("CARGO_PKG_VERSION"),
            option_env!("FAUCET_BUILD_REVISION").unwrap_or("unreleased")
        );
        return;
    }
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
    let joint = if let Ok(path) = env::var("FAUCET_JOINT_NATIVE_POLICY_FILE") {
        let native_policy: Policy = serde_json::from_slice(&std::fs::read(path)?)?;
        let mut native_key = [0; 32];
        hex::decode_to_slice(
            env::var("FAUCET_JOINT_NATIVE_CHALLENGE_KEY")?,
            &mut native_key,
        )?;
        Some(
            eqty_faucet_service::joint::JointService::connect(
                &database,
                policy.clone(),
                key,
                native_policy,
                native_key,
                4,
            )
            .await?,
        )
    } else {
        None
    };
    let service = if let Some(joint) = &joint {
        joint.eqty.clone()
    } else {
        Service::connect(&database, policy, key, 4).await?
    };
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
    let native_worker = if let Some(joint) = &joint {
        let native: eqty_faucet_service::payouts::PayoutPolicy = serde_json::from_slice(
            &std::fs::read(env::var("FAUCET_JOINT_NATIVE_PAYOUT_POLICY_FILE")?)?,
        )?;
        let primary: eqty_faucet_service::payouts::PayoutPolicy =
            serde_json::from_slice(&std::fs::read(env::var("FAUCET_PAYOUT_POLICY_FILE")?)?)?;
        if native.signer == primary.signer {
            return Err("joint payout workers require different signers".into());
        }
        let signer = eqty_faucet_service::payouts::Signer::load(
            std::path::Path::new(&env::var("FAUCET_JOINT_NATIVE_SIGNER_KEY_FILE")?),
            native.signer,
        )?;
        Some(
            eqty_faucet_service::worker::Worker::new(
                joint.eth.clone(),
                eqty_faucet_service::rpc::Rpc::new(&env::var("FAUCET_RPC_URL")?)?,
                signer,
                native,
            )
            .await?,
        )
    } else {
        None
    };
    if let Some(command) = env::args().nth(1) {
        if let Some(joint) = &joint {
            match command.as_str() {
                "pause-issuance" => joint.eth.set_issuance_paused(true).await?,
                "resume-issuance" => joint.eth.set_issuance_paused(false).await?,
                "pause-payouts" => joint.eth.set_payouts_paused(true).await?,
                "resume-payouts" => joint.eth.set_payouts_paused(false).await?,
                _ => {}
            }
        }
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
    let metrics_address: SocketAddr = env::var("FAUCET_METRICS_LISTEN")
        .unwrap_or_else(|_| "127.0.0.1:9090".into())
        .parse()?;
    let metrics_listener = tokio::net::TcpListener::bind(metrics_address).await?;
    let metrics_address = metrics_listener.local_addr()?;
    let metrics_service = service.clone();
    let metrics_native = joint.as_ref().map(|j| j.eth.clone());
    let metrics_task = tokio::spawn(async move {
        axum::serve(
            LimitedListener::new(metrics_listener, 16).expect("fixed socket limit"),
            {
                let mut router = eqty_faucet_service::metrics::router(metrics_service);
                if let Some(native) = metrics_native {
                    router = router.nest("/eth", eqty_faucet_service::metrics::router(native));
                }
                router.into_make_service_with_connect_info::<Peer>()
            },
        )
        .await
    });
    let payout_task = payout_worker.map(|worker| tokio::spawn(worker.run()));
    let native_task = native_worker.map(|worker| tokio::spawn(worker.run()));
    let address: SocketAddr = env::var("FAUCET_LISTEN")
        .unwrap_or_else(|_| "127.0.0.1:8080".into())
        .parse()?;
    let listener = tokio::net::TcpListener::bind(address).await?;
    let address = listener.local_addr()?;
    let maintenance = service.clone();
    let native_maintenance = joint.as_ref().map(|j| j.eth.clone());
    let task = tokio::spawn(async move {
        let mut interval = tokio::time::interval(Duration::from_secs(5));
        loop {
            interval.tick().await;
            if let Some(native) = &native_maintenance {
                let _ = native.maintain().await;
            }
            if maintenance.maintain().await.is_err() {
                eprintln!("Reservation maintenance temporarily unavailable");
            }
        }
    });
    eprintln!("EQTY faucet service listening on {address}");
    eprintln!("Operator metrics listening on {metrics_address}");
    let router = if let Some(joint) = joint {
        api::joint_router(joint)
    } else {
        api::router(service)
    };
    let result = axum::serve(
        LimitedListener::new(listener, 256)?,
        eqty_faucet_service::site::router()
            .merge(router)
            .into_make_service_with_connect_info::<Peer>(),
    )
    .with_graceful_shutdown(shutdown_signal())
    .await;
    task.abort();
    metrics_task.abort();
    if let Some(task) = native_task {
        task.abort();
    }
    if let Some(task) = payout_task {
        task.abort();
    }
    result?;
    Ok(())
}

async fn shutdown_signal() {
    #[cfg(unix)]
    {
        let mut terminate =
            tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
                .expect("install SIGTERM handler");
        tokio::select! { _=tokio::signal::ctrl_c()=>{}, _=terminate.recv()=>{} }
    }
    #[cfg(not(unix))]
    {
        let _ = tokio::signal::ctrl_c().await;
    }
}
