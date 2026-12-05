use crate::{
    test_support::{Faults, TestService},
    *,
};
use eqty_faucet_protocol::*;
use std::time::Duration;

const RECIPIENT: Address = Address([5; 20]);

fn private_directory() -> tempfile::TempDir {
    let directory = tempfile::tempdir().unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(directory.path(), std::fs::Permissions::from_mode(0o700)).unwrap();
    }
    directory
}

fn options(target: u128) -> MiningOptions {
    MiningOptions {
        threads: 2,
        duration: Some(Duration::from_secs(10)),
        until: Some(Amount(target)),
    }
}

#[tokio::test]
async fn bounded_work_accrues_small_credits_and_automatically_pays() {
    let service = TestService::start(true, Faults::default()).await;
    let directory = private_directory();
    let mut client = FaucetClient::open(&service.endpoint, directory.path()).unwrap();
    client.prepare("base-sepolia", RECIPIENT).await.unwrap();
    let mut events = Vec::new();
    let summary = client
        .mine(options(5), CancellationToken::new(), |event| {
            events.push(event);
            Ok(())
        })
        .await
        .unwrap();
    assert_eq!(summary.reason, StopReason::Target);
    assert_eq!(summary.earned_this_run, Amount(5));
    assert_eq!(summary.balance.available, Amount(2));
    assert_eq!(summary.balance.paid, Amount(3));
    assert_eq!(service.counts(), (5, 1, 2));
    assert!(events.iter().any(
        |event| matches!(event, Event::Payout { payout, .. } if payout.state == PayoutState::Confirmed)
    ));
}

#[tokio::test]
async fn lost_responses_retry_the_same_proof_and_payout_exactly_once() {
    let service = TestService::start(
        true,
        Faults {
            lost_proof_responses: 1,
            lost_payout_responses: 1,
            ..Default::default()
        },
    )
    .await;
    let directory = private_directory();
    let mut client = FaucetClient::open(&service.endpoint, directory.path()).unwrap();
    client.prepare("base-sepolia", RECIPIENT).await.unwrap();
    let mut recovered = false;
    let summary = client
        .mine(options(3), CancellationToken::new(), |event| {
            recovered |= matches!(
                event,
                Event::Credited {
                    duplicate: true,
                    ..
                }
            );
            Ok(())
        })
        .await
        .unwrap();
    assert!(recovered);
    assert_eq!(summary.balance.paid, Amount(3));
    assert_eq!(service.counts().0, 3);
    assert_eq!(service.counts().1, 1);
}

#[tokio::test]
async fn resume_preserves_credit_and_target_counts_only_new_work() {
    let service = TestService::start(false, Faults::default()).await;
    let directory = private_directory();
    {
        let mut client = FaucetClient::open(&service.endpoint, directory.path()).unwrap();
        client.prepare("base-sepolia", RECIPIENT).await.unwrap();
        client
            .mine(options(3), CancellationToken::new(), |_| Ok(()))
            .await
            .unwrap();
    }
    let mut client = FaucetClient::open(&service.endpoint, directory.path()).unwrap();
    client.prepare("base-sepolia", RECIPIENT).await.unwrap();
    let summary = client
        .mine(options(2), CancellationToken::new(), |_| Ok(()))
        .await
        .unwrap();
    assert_eq!(summary.earned_this_run, Amount(2));
    assert_eq!(summary.balance.available, Amount(5));
    let payout = client.payout(None, &mut |_| Ok(())).await.unwrap();
    assert_eq!(payout.amount, Amount(5));
    assert_eq!(payout.state, PayoutState::Confirmed);
    assert_eq!(service.counts().1, 1);
}

#[tokio::test]
async fn interrupted_uncertain_proof_is_recovered_after_restart() {
    let cancel = CancellationToken::new();
    let service = TestService::start(
        false,
        Faults {
            lost_proof_responses: 1,
            ..Default::default()
        },
    )
    .await;
    service.interrupt_after_next_proof(cancel.clone());
    let directory = private_directory();
    {
        let mut client = FaucetClient::open(&service.endpoint, directory.path()).unwrap();
        client.prepare("base-sepolia", RECIPIENT).await.unwrap();
        let result = client.mine(options(1), cancel, |_| Ok(())).await.unwrap();
        assert_eq!(result.reason, StopReason::Interrupted);
        assert_eq!(result.earned_this_run, Amount(0));
    }
    assert_eq!(service.counts().0, 1);
    let store = StateStore::open(directory.path()).unwrap();
    assert!(store.load().unwrap().unwrap().pending_proof.is_some());
    drop(store);
    let mut client = FaucetClient::open(&service.endpoint, directory.path()).unwrap();
    client.prepare("base-sepolia", RECIPIENT).await.unwrap();
    let mut recovered = false;
    let summary = client
        .mine(options(1), CancellationToken::new(), |event| {
            recovered |= matches!(
                event,
                Event::Credited {
                    duplicate: true,
                    ..
                }
            );
            Ok(())
        })
        .await
        .unwrap();
    assert!(recovered);
    assert_eq!(summary.earned_this_run, Amount(1));
    assert_eq!(summary.balance.available, Amount(2));
    assert_eq!(service.counts().0, 2);
}

#[tokio::test]
async fn pending_payout_is_reconciled_instead_of_created_again() {
    let service = TestService::start(
        false,
        Faults {
            payout_stays_pending: true,
            ..Default::default()
        },
    )
    .await;
    let directory = private_directory();
    {
        let mut client = FaucetClient::open(&service.endpoint, directory.path()).unwrap();
        client.prepare("base-sepolia", RECIPIENT).await.unwrap();
        client
            .mine(options(3), CancellationToken::new(), |_| Ok(()))
            .await
            .unwrap();
        let payout = client.payout(None, &mut |_| Ok(())).await.unwrap();
        assert_eq!(payout.state, PayoutState::Broadcast);
    }
    let mut client = FaucetClient::open(&service.endpoint, directory.path()).unwrap();
    let payout = client
        .payout(Some(Amount(99)), &mut |_| Ok(()))
        .await
        .unwrap();
    assert_eq!(payout.state, PayoutState::Broadcast);
    assert_eq!(payout.amount, Amount(3));
    assert_eq!(service.counts().1, 1);
    assert_eq!(client.status().await.unwrap().balance.reserved, Amount(3));
    let pending = client
        .track_payout(
            payout,
            Duration::from_millis(100),
            CancellationToken::new(),
            &mut |_| Ok(()),
        )
        .await
        .unwrap();
    assert_eq!(pending.state, PayoutState::Broadcast);
    service.confirm_payouts();
    let confirmed = client
        .track_payout(
            pending,
            Duration::from_secs(5),
            CancellationToken::new(),
            &mut |_| Ok(()),
        )
        .await
        .unwrap();
    assert_eq!(confirmed.state, PayoutState::Confirmed);
    assert_eq!(client.status().await.unwrap().balance.paid, Amount(3));
    assert_eq!(service.counts().1, 1);
}

#[tokio::test]
async fn stale_proof_and_overload_do_not_lose_previously_accepted_credit() {
    let service = TestService::start(
        false,
        Faults {
            overloaded_challenges: 1,
            reject_stale_proofs: 1,
            ..Default::default()
        },
    )
    .await;
    let directory = private_directory();
    let mut client = FaucetClient::open(&service.endpoint, directory.path()).unwrap();
    client.prepare("base-sepolia", RECIPIENT).await.unwrap();
    let summary = client
        .mine(options(4), CancellationToken::new(), |_| Ok(()))
        .await
        .unwrap();
    assert_eq!(summary.reason, StopReason::Target);
    assert_eq!(summary.balance.available, Amount(4));
    assert_eq!(service.counts(), (4, 0, 3));
}

#[tokio::test]
async fn cancellation_and_duration_stop_cpu_work() {
    let service = TestService::start(false, Faults::default()).await;
    service.set_difficulty(MAX_DIFFICULTY);
    let directory = private_directory();
    let mut client = FaucetClient::open(&service.endpoint, directory.path()).unwrap();
    client.prepare("base-sepolia", RECIPIENT).await.unwrap();
    let started = std::time::Instant::now();
    let summary = client
        .mine(
            MiningOptions {
                duration: Some(Duration::from_millis(100)),
                until: None,
                threads: 2,
            },
            CancellationToken::new(),
            |_| Ok(()),
        )
        .await
        .unwrap();
    assert_eq!(summary.reason, StopReason::Duration);
    assert!(started.elapsed() < Duration::from_secs(2));
    let cancel = CancellationToken::new();
    let signal = cancel.clone();
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(100)).await;
        signal.cancel();
    });
    let summary = client.mine(options(1), cancel, |_| Ok(())).await.unwrap();
    assert_eq!(summary.reason, StopReason::Interrupted);
    assert_eq!(service.counts().0, 0);
}

#[tokio::test]
async fn uncertain_payout_survives_restart_with_the_same_idempotency_key() {
    let service = TestService::start(
        false,
        Faults {
            lost_payout_responses: 4,
            ..Default::default()
        },
    )
    .await;
    // Cancel after the server commits, before the client retries the lost response.
    let directory = private_directory();
    {
        let mut client = FaucetClient::open(&service.endpoint, directory.path()).unwrap();
        client.prepare("base-sepolia", RECIPIENT).await.unwrap();
        client
            .mine(options(3), CancellationToken::new(), |_| Ok(()))
            .await
            .unwrap();
        let operation = async { client.payout(None, &mut |_| Ok(())).await };
        tokio::select! {
            result = operation => panic!("expected cancellation during recovery, got {result:?}"),
            _ = async {
                while service.counts().1 == 0 { tokio::time::sleep(Duration::from_millis(5)).await; }
            } => {}
        }
    }
    service.set_faults(Faults::default());
    let store = StateStore::open(directory.path()).unwrap();
    let pending = store.load().unwrap().unwrap().pending_payout.unwrap();
    assert!(pending.payout_id.is_none());
    assert_eq!(pending.amount, Amount(3));
    drop(store);
    let mut client = FaucetClient::open(&service.endpoint, directory.path()).unwrap();
    let recovered = client.payout(None, &mut |_| Ok(())).await.unwrap();
    assert_eq!(recovered.state, PayoutState::Confirmed);
    assert_eq!(service.counts().1, 1);
}

#[tokio::test]
async fn response_size_and_remote_error_redaction_are_enforced() {
    use axum::{Router, http::StatusCode, routing::get};
    let router = Router::new()
        .route("/assets", get(|| async { "x".repeat(256 * 1024 + 1) }))
        .route(
            "/error/assets",
            get(|| async {
                (
                    StatusCode::BAD_REQUEST,
                    axum::Json(ApiError {
                        code: ErrorCode::InvalidRequest,
                        message: "reflected-secret\u{1b}[2J".into(),
                        retry_after_seconds: None,
                    }),
                )
            }),
        );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let endpoint = format!("http://{}", listener.local_addr().unwrap());
    let server = tokio::spawn(async move {
        axum::serve(listener, router).await.unwrap();
    });
    assert!(matches!(
        Api::new(&endpoint).unwrap().assets().await,
        Err(ClientError::ResponseTooLarge)
    ));
    let error = Api::new(&format!("{endpoint}/error"))
        .unwrap()
        .assets()
        .await
        .unwrap_err();
    assert!(!error.to_string().contains("reflected-secret"));
    assert!(!format!("{error:?}").contains("reflected-secret"));
    server.abort();
}

#[tokio::test]
async fn rejects_wrong_recipient_challenge_and_authenticated_redirect() {
    let service = TestService::start(false, Faults::default()).await;
    let directory = private_directory();
    let mut client = FaucetClient::open(&service.endpoint, directory.path()).unwrap();
    client.prepare("base-sepolia", RECIPIENT).await.unwrap();
    assert!(matches!(
        client.prepare("base-sepolia", Address([6; 20])).await,
        Err(ClientError::SessionMismatch)
    ));
    service.set_faults(Faults {
        tamper_challenge: true,
        ..Default::default()
    });
    assert!(matches!(
        client
            .mine(options(1), CancellationToken::new(), |_| Ok(()))
            .await,
        Err(ClientError::InvalidResponse)
    ));
    assert_eq!(service.counts().0, 0);
    service.set_faults(Faults {
        redirect_authenticated: true,
        ..Default::default()
    });
    assert!(matches!(client.status().await, Err(ClientError::Http(307))));
}

#[tokio::test]
async fn private_state_is_locked_roundtrips_and_is_endpoint_bound() {
    let service = TestService::start(false, Faults::default()).await;
    let directory = private_directory();
    let mut client = FaucetClient::open(&service.endpoint, directory.path()).unwrap();
    client.prepare("base-sepolia", RECIPIENT).await.unwrap();
    assert!(matches!(
        StateStore::open(directory.path()),
        Err(ClientError::StateLocked)
    ));
    drop(client);
    let store = StateStore::open(directory.path()).unwrap();
    let state = store.load().unwrap().unwrap();
    store.save(&state).unwrap();
    assert_eq!(
        store.load().unwrap().unwrap().session.resume_token,
        state.session.resume_token
    );
    #[cfg(windows)]
    assert!(
        !std::fs::read(directory.path().join("session.dat"))
            .unwrap()
            .windows(state.session.resume_token.len())
            .any(|bytes| bytes == state.session.resume_token.as_bytes())
    );
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(
            std::fs::metadata(directory.path().join("session.dat"))
                .unwrap()
                .permissions()
                .mode()
                & 0o777,
            0o600
        );
    }
    drop(store);
    assert!(matches!(
        FaucetClient::open("https://example.com/api/v1", directory.path()),
        Err(ClientError::SessionMismatch)
    ));
}

#[test]
fn rejects_insecure_remote_endpoints_and_embedded_credentials() {
    for endpoint in [
        "http://example.com",
        "https://user:secret@example.com",
        "https://example.com/?secret=x",
        "https://example.com/#fragment",
    ] {
        assert!(matches!(
            Api::new(endpoint),
            Err(ClientError::Configuration(_))
        ));
    }
}

#[cfg(unix)]
#[test]
fn rejects_shared_state_directory_and_symlink() {
    use std::os::unix::fs::{PermissionsExt, symlink};
    let directory = private_directory();
    std::fs::set_permissions(directory.path(), std::fs::Permissions::from_mode(0o755)).unwrap();
    assert!(matches!(
        StateStore::open(directory.path()),
        Err(ClientError::InsecureState)
    ));
    let other = tempfile::tempdir().unwrap();
    let link = other.path().join("link");
    symlink(directory.path(), &link).unwrap();
    assert!(matches!(
        StateStore::open(&link),
        Err(ClientError::InsecureState)
    ));
}

#[tokio::test]
async fn native_asset_selection_mines_resumes_and_cannot_reuse_eqty_session() {
    let service = TestService::start_asset(true, Faults::default(), true).await;
    let directory = private_directory();
    let mut client = FaucetClient::open(&service.endpoint, directory.path()).unwrap();
    assert!(client.prepare("base-sepolia", RECIPIENT).await.is_err());
    let asset = client
        .prepare_asset(FaucetAsset::Eth, "base-sepolia", RECIPIENT)
        .await
        .unwrap();
    assert!(asset.token.is_none());
    let summary = client
        .mine(options(5), CancellationToken::new(), |_| Ok(()))
        .await
        .unwrap();
    assert_eq!(summary.balance.paid, Amount(3));
    drop(client);
    let mut resumed = FaucetClient::open(&service.endpoint, directory.path()).unwrap();
    assert!(resumed.prepare("base-sepolia", RECIPIENT).await.is_err());
    resumed
        .prepare_asset(FaucetAsset::Eth, "base-sepolia", RECIPIENT)
        .await
        .unwrap();
    assert_eq!(resumed.status().await.unwrap().balance.available, Amount(2));
}
