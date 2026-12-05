//! Actual PostgreSQL and HTTP integration. No live tokens, signer or RPC involved.
use eqty_faucet_pow::{Mode, Solver};
use eqty_faucet_protocol::*;
use eqty_faucet_service::{InventorySnapshot, Policy, Service};
use std::{net::SocketAddr, time::Duration};
use tokio_postgres::{Client, NoTls};
use uuid::Uuid;

const KEY: [u8; 32] = [13; 32];
fn policy() -> Policy {
    serde_json::from_str(include_str!("../examples/policy.fixture.json")).unwrap()
}

struct Database {
    url: String,
    admin: Client,
}
impl Database {
    async fn new() -> Self {
        let _ = rustls::crypto::ring::default_provider().install_default();
        let base = std::env::var("FAUCET_TEST_DATABASE_URL")
            .expect("set the dedicated faucet_test database URL");
        let mut url = reqwest::Url::parse(&base).unwrap();
        assert_eq!(
            url.path(),
            "/faucet_test",
            "integration tests require a dedicated faucet_test database"
        );
        let (admin, driver) = tokio_postgres::connect(&base, NoTls).await.unwrap();
        tokio::spawn(async move {
            driver.await.unwrap();
        });
        let name = format!("faucet_test_{}", Uuid::new_v4().simple());
        admin
            .batch_execute(&format!("CREATE DATABASE {name}"))
            .await
            .unwrap();
        url.set_path(&format!("/{name}"));
        Self {
            url: url.to_string(),
            admin,
        }
    }
    async fn connect(&self) -> Client {
        let (client, driver) = tokio_postgres::connect(&self.url, NoTls).await.unwrap();
        tokio::spawn(async move {
            let _ = driver.await;
        });
        client
    }
    async fn service(&self, policy: Policy) -> Service {
        Service::connect(&self.url, policy, KEY, 4).await.unwrap()
    }
    async fn destroy(self) {
        let name = reqwest::Url::parse(&self.url)
            .unwrap()
            .path()
            .trim_start_matches('/')
            .to_owned();
        self.admin
            .batch_execute(&format!("DROP DATABASE {name} WITH (FORCE)"))
            .await
            .unwrap();
    }
}
async fn fund(service: &Service, balance: u128) {
    service
        .update_inventory(InventorySnapshot {
            chain_id: 84532,
            token: Some(Address([7; 20])),
            balance: Amount(balance),
            gas_sufficient: true,
            rpc_healthy: true,
        })
        .await
        .unwrap();
    service.set_issuance_paused(false).await.unwrap();
}
async fn session(service: &Service) -> SessionCreated {
    service
        .create_session(SessionRequest {
            asset_id: "eqty-base-sepolia".into(),
            recipient: Address([9; 20]),
        })
        .await
        .unwrap()
}
fn proof(envelope: &ChallengeEnvelope, start: u64) -> ProofRequest {
    let mut solver = Solver::new(&envelope.challenge, Mode::Compiled).unwrap();
    let found = (start..).find_map(|n| solver.attempt(n)).unwrap();
    ProofRequest {
        envelope: envelope.clone(),
        proof: found,
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "requires dedicated PostgreSQL; run in the service-postgres CI job"]
async fn concurrent_credit_retry_restart_and_transaction_rollback() {
    let db = Database::new().await;
    let service = db.service(policy()).await;
    fund(&service, 10000).await;
    let s = session(&service).await;
    let c = service
        .challenge(s.session_id, &s.resume_token)
        .await
        .unwrap();
    let request = proof(&c, 0);
    let other = db.service(policy()).await;
    let (a, b) = tokio::join!(
        service.submit(s.session_id, &s.resume_token, request.clone()),
        other.submit(s.session_id, &s.resume_token, request.clone())
    );
    let a = a.unwrap();
    let b = b.unwrap();
    assert_ne!(a.duplicate, b.duplicate);
    assert_eq!(a.credited, Amount(7));
    assert_eq!(b.credited, Amount(7));
    assert_eq!(a.balance.available, Amount(7));
    assert_eq!(b.balance.available, Amount(7));
    let sql = db.connect().await;
    assert_eq!(
        sql.query_one("SELECT COUNT(*) FROM faucet_ledger", &[])
            .await
            .unwrap()
            .get::<_, i64>(0),
        1
    );
    assert_eq!(
        sql.query_one("SELECT liability::text FROM faucet_assets", &[])
            .await
            .unwrap()
            .get::<_, String>(0),
        "7"
    );
    assert_eq!(
        sql.query_one("SELECT challenge_reserved::text FROM faucet_assets", &[])
            .await
            .unwrap()
            .get::<_, String>(0),
        "7"
    );
    let second = proof(&c, request.proof.nonce.0 + 1);
    // Force a crash-equivalent failure after proof insertion, before ledger completion.
    sql.batch_execute(
        "ALTER TABLE faucet_ledger ADD CONSTRAINT injected_failure CHECK(amount=0) NOT VALID",
    )
    .await
    .unwrap();
    assert!(
        service
            .submit(s.session_id, &s.resume_token, second.clone())
            .await
            .is_err()
    );
    assert_eq!(
        sql.query_one("SELECT COUNT(*) FROM faucet_proofs", &[])
            .await
            .unwrap()
            .get::<_, i64>(0),
        1
    );
    assert_eq!(
        service
            .session(s.session_id, &s.resume_token)
            .await
            .unwrap()
            .balance
            .earned,
        Amount(7)
    );
    sql.batch_execute("ALTER TABLE faucet_ledger DROP CONSTRAINT injected_failure")
        .await
        .unwrap();
    drop(service);
    drop(other);
    let restarted = db.service(policy()).await;
    assert!(
        restarted
            .submit(s.session_id, &s.resume_token, request.clone())
            .await
            .unwrap()
            .duplicate
    );
    assert!(
        !restarted
            .submit(s.session_id, &s.resume_token, second.clone())
            .await
            .unwrap()
            .duplicate
    );
    let third = proof(&c, second.proof.nonce.0 + 1);
    assert!(matches!(
        restarted
            .submit(s.session_id, &s.resume_token, third)
            .await
            .unwrap_err()
            .code,
        ErrorCode::StaleChallenge
    ));
    assert_eq!(
        restarted
            .session(s.session_id, &s.resume_token)
            .await
            .unwrap()
            .balance
            .available,
        Amount(14)
    );
    assert_eq!(
        sql.query_one("SELECT COUNT(*) FROM faucet_ledger", &[])
            .await
            .unwrap()
            .get::<_, i64>(0),
        2
    );
    let raw = sql
        .query_one(
            "SELECT token_digest FROM faucet_sessions WHERE id=$1",
            &[&s.session_id],
        )
        .await
        .unwrap()
        .get::<_, Vec<u8>>(0);
    assert_eq!(raw.len(), 32);
    assert_ne!(raw, s.resume_token.as_bytes());
    drop(sql);
    drop(restarted);
    db.destroy().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "requires dedicated PostgreSQL; run in the service-postgres CI job"]
async fn reservation_capacity_expiry_keeps_credit_and_retries() {
    let db = Database::new().await;
    let mut p = policy();
    p.hour_budget = Amount(28);
    p.day_budget = Amount(56);
    p.challenge_lifetime_seconds = 5;
    let service = db.service(p).await;
    fund(&service, 10000).await;
    let a = session(&service).await;
    let b = session(&service).await;
    let c = service
        .challenge(a.session_id, &a.resume_token)
        .await
        .unwrap();
    let request = proof(&c, 0);
    service
        .submit(a.session_id, &a.resume_token, request.clone())
        .await
        .unwrap();
    let second = service
        .challenge(b.session_id, &b.resume_token)
        .await
        .unwrap();
    assert!(matches!(
        service
            .challenge(b.session_id, &b.resume_token)
            .await
            .unwrap_err()
            .code,
        ErrorCode::CapacityExhausted
    ));
    assert!(!service.asset().await.unwrap().available);
    let sql = db.connect().await;
    let expiry = c.challenge.expires_at.max(second.challenge.expires_at) as i64;
    tokio::time::timeout(Duration::from_secs(10), async {
        loop {
            let now: i64 = sql
                .query_one(
                    "SELECT floor(extract(epoch FROM clock_timestamp()))::bigint",
                    &[],
                )
                .await
                .unwrap()
                .get(0);
            if now >= expiry {
                break;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    })
    .await
    .unwrap();
    service.maintain().await.unwrap();
    assert_eq!(
        service
            .session(a.session_id, &a.resume_token)
            .await
            .unwrap()
            .balance
            .available,
        Amount(7)
    );
    assert!(
        service
            .submit(a.session_id, &a.resume_token, request.clone())
            .await
            .unwrap()
            .duplicate
    );
    let count = service.verification_count();
    assert!(matches!(
        service
            .submit(
                a.session_id,
                &a.resume_token,
                proof(&c, request.proof.nonce.0 + 1)
            )
            .await
            .unwrap_err()
            .code,
        ErrorCode::StaleChallenge
    ));
    assert_eq!(service.verification_count(), count);
    assert!(service.asset().await.unwrap().available);
    service
        .challenge(b.session_id, &b.resume_token)
        .await
        .unwrap();
    let sql = db.connect().await;
    assert_eq!(
        sql.query_one("SELECT challenge_reserved::text FROM faucet_assets", &[])
            .await
            .unwrap()
            .get::<_, String>(0),
        "14"
    );
    assert_eq!(
        sql.query_one(
            "SELECT SUM(issued)::text FROM faucet_budgets WHERE period=3600",
            &[]
        )
        .await
        .unwrap()
        .get::<_, String>(0),
        "7"
    );
    drop(sql);
    drop(service);
    db.destroy().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "requires dedicated PostgreSQL; run in the service-postgres CI job"]
async fn authentication_tamper_inventory_pause_and_immutable_policy() {
    let db = Database::new().await;
    let service = db.service(policy()).await;
    assert!(!service.asset().await.unwrap().available);
    let a = session(&service).await;
    assert!(matches!(
        service
            .challenge(a.session_id, &a.resume_token)
            .await
            .unwrap_err()
            .code,
        ErrorCode::TreasuryUnavailable
    ));
    fund(&service, 14).await;
    let b = session(&service).await;
    let c = service
        .challenge(a.session_id, &a.resume_token)
        .await
        .unwrap();
    assert!(matches!(
        service
            .challenge(b.session_id, &b.resume_token)
            .await
            .unwrap_err()
            .code,
        ErrorCode::TreasuryUnavailable
    ));
    let valid = proof(&c, 0);
    assert!(matches!(
        service
            .submit(a.session_id, &b.resume_token, valid.clone())
            .await
            .unwrap_err()
            .code,
        ErrorCode::UnauthorizedSession
    ));
    assert!(matches!(
        service
            .submit(b.session_id, &b.resume_token, valid.clone())
            .await
            .unwrap_err()
            .code,
        ErrorCode::InvalidProof
    ));
    let original = serde_json::to_value(&valid).unwrap();
    for field in [
        "reward",
        "difficulty",
        "recipient",
        "token",
        "chain_id",
        "seed",
        "policy_version",
        "expires_at",
        "max_proofs",
    ] {
        let mut mutated = original.clone();
        let value = &mut mutated["envelope"]["challenge"][field];
        *value = match field {
            "recipient" | "token" => serde_json::json!(Address([8; 20])),
            "seed" => serde_json::json!(Hash32([8; 32])),
            "reward" => serde_json::json!("8"),
            "difficulty" => serde_json::json!("3"),
            _ => serde_json::json!(value.as_u64().unwrap() + 1),
        };
        let request: ProofRequest = serde_json::from_value(mutated).unwrap();
        assert!(matches!(
            service
                .submit(a.session_id, &a.resume_token, request)
                .await
                .unwrap_err()
                .code,
            ErrorCode::InvalidProof
        ));
    }
    assert_eq!(service.verification_count(), 0);
    let mut fake_hash = valid.clone();
    fake_hash.proof.hash = Word(if valid.proof.hash.0 == 0 { 1 } else { 0 });
    assert!(matches!(
        service
            .submit(a.session_id, &a.resume_token, fake_hash)
            .await
            .unwrap_err()
            .code,
        ErrorCode::InvalidProof
    ));
    assert_eq!(service.verification_count(), 1);
    service
        .submit(a.session_id, &a.resume_token, valid.clone())
        .await
        .unwrap();
    service
        .update_inventory(InventorySnapshot {
            chain_id: 84532,
            token: Some(Address([7; 20])),
            balance: Amount(14),
            gas_sufficient: false,
            rpc_healthy: true,
        })
        .await
        .unwrap();
    assert!(!service.asset().await.unwrap().available);
    let count = service.verification_count();
    assert!(matches!(
        service
            .submit(
                a.session_id,
                &a.resume_token,
                proof(&c, valid.proof.nonce.0 + 1)
            )
            .await
            .unwrap_err()
            .code,
        ErrorCode::TreasuryUnavailable
    ));
    assert_eq!(service.verification_count(), count);
    assert!(
        service
            .submit(a.session_id, &a.resume_token, valid.clone())
            .await
            .unwrap()
            .duplicate
    );
    assert_eq!(
        service
            .session(a.session_id, &a.resume_token)
            .await
            .unwrap()
            .balance
            .earned,
        Amount(7)
    );
    assert!(
        Service::connect(&db.url, policy(), [14; 32], 4)
            .await
            .is_err()
    );
    let mut changed = policy();
    changed.asset.reward = Amount(8);
    assert!(
        Service::connect(&db.url, changed.clone(), KEY, 4)
            .await
            .is_err()
    );
    changed.asset.policy_version = 2;
    let updated = db.service(changed).await;
    fund(&updated, 10000).await;
    // Existing challenge keeps its original reward after a policy change.
    assert_eq!(
        updated
            .submit(
                a.session_id,
                &a.resume_token,
                proof(&c, valid.proof.nonce.0 + 1)
            )
            .await
            .unwrap()
            .credited,
        Amount(7)
    );
    assert!(
        service
            .challenge(b.session_id, &b.resume_token)
            .await
            .is_err()
    );
    drop(updated);
    drop(service);
    db.destroy().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "requires dedicated PostgreSQL; run in the service-postgres CI job"]
async fn day_budget_failure_rolls_back_hour_reservation_and_admission_is_global() {
    let db = Database::new().await;
    let mut p = policy();
    p.hour_budget = Amount(14);
    p.day_budget = Amount(14);
    p.sessions_per_minute = 2;
    p.max_sessions = 2;
    let service = db.service(p.clone()).await;
    fund(&service, 10000).await;
    let a = session(&service).await;
    session(&service).await;
    let other = db.service(p).await;
    assert!(
        other
            .create_session(SessionRequest {
                asset_id: "eqty-base-sepolia".into(),
                recipient: Address([10; 20])
            })
            .await
            .is_err()
    );
    let sql = db.connect().await;
    sql.execute("INSERT INTO faucet_budgets(asset_id,period,start_at,issued) VALUES('eqty-base-sepolia',86400,floor(extract(epoch FROM clock_timestamp())/86400)::bigint*86400,7)",&[]).await.unwrap();
    assert!(matches!(
        service
            .challenge(a.session_id, &a.resume_token)
            .await
            .unwrap_err()
            .code,
        ErrorCode::CapacityExhausted
    ));
    assert_eq!(
        sql.query_one("SELECT COUNT(*) FROM faucet_challenges", &[])
            .await
            .unwrap()
            .get::<_, i64>(0),
        0
    );
    assert_eq!(
        sql.query_one("SELECT COUNT(*) FROM faucet_budgets WHERE reserved>0", &[])
            .await
            .unwrap()
            .get::<_, i64>(0),
        0
    );
    sql.execute("UPDATE faucet_budgets SET issued=0", &[])
        .await
        .unwrap();
    service
        .challenge(a.session_id, &a.resume_token)
        .await
        .unwrap();
    drop(sql);
    drop(service);
    drop(other);
    db.destroy().await;
}

struct Server {
    address: SocketAddr,
    metrics_address: Option<SocketAddr>,
    child: tokio::process::Child,
    _policy: tempfile::TempDir,
    _stderr: tokio::io::BufReader<tokio::process::ChildStderr>,
}
impl Server {
    async fn start(db: &Database, policy: &Policy, address: SocketAddr) -> Self {
        Self::start_binary(
            db,
            policy,
            address,
            std::path::Path::new(env!("CARGO_BIN_EXE_eqty-faucet-service")),
        )
        .await
    }
    async fn start_binary(
        db: &Database,
        policy: &Policy,
        address: SocketAddr,
        binary: &std::path::Path,
    ) -> Self {
        use tokio::io::AsyncBufReadExt;
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("policy.json");
        std::fs::write(&path, serde_json::to_vec(policy).unwrap()).unwrap();
        let mut child = tokio::process::Command::new(binary)
            .env("FAUCET_POLICY_FILE", path)
            .env("FAUCET_CHALLENGE_KEY", hex::encode(KEY))
            .env("FAUCET_DATABASE_URL", &db.url)
            .env("FAUCET_LISTEN", address.to_string())
            .env("FAUCET_METRICS_LISTEN", "127.0.0.1:0")
            .kill_on_drop(true)
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::piped())
            .spawn()
            .unwrap();
        let mut stderr = tokio::io::BufReader::new(child.stderr.take().unwrap());
        let mut line = String::new();
        tokio::time::timeout(Duration::from_secs(10), stderr.read_line(&mut line))
            .await
            .unwrap()
            .unwrap();
        let address = line
            .trim()
            .strip_prefix("EQTY faucet service listening on ")
            .expect("service did not start")
            .parse()
            .unwrap();
        let metrics_address =
            if binary == std::path::Path::new(env!("CARGO_BIN_EXE_eqty-faucet-service")) {
                line.clear();
                tokio::time::timeout(Duration::from_secs(5), stderr.read_line(&mut line))
                    .await
                    .unwrap()
                    .unwrap();
                Some(
                    line.trim()
                        .strip_prefix("Operator metrics listening on ")
                        .expect("metrics startup missing")
                        .parse()
                        .unwrap(),
                )
            } else {
                None
            };
        Self {
            address,
            metrics_address,
            child,
            _policy: directory,
            _stderr: stderr,
        }
    }
    fn endpoint(&self) -> String {
        format!("http://{}/api/v1", self.address)
    }
    async fn stop(mut self) {
        self.child.kill().await.unwrap();
        self.child.wait().await.unwrap();
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "requires dedicated PostgreSQL; run in the service-postgres CI job"]
async fn actual_client_mines_against_persistent_http_service_and_resumes_after_restart() {
    use eqty_faucet_client::{CancellationToken, FaucetClient, MiningOptions};
    let db = Database::new().await;
    let mut p = policy();
    p.asset.reward = Amount(1);
    p.proofs_per_challenge = 4;
    let (service, server) = if let Some(previous) = std::env::var_os("FAUCET_TEST_PREVIOUS_SERVICE")
    {
        let server = Server::start_binary(
            &db,
            &p,
            "127.0.0.1:0".parse().unwrap(),
            std::path::Path::new(&previous),
        )
        .await;
        let sql = db.connect().await;
        sql.execute("UPDATE faucet_assets SET inventory=10000,inventory_healthy=true,paused=false,inventory_at=floor(extract(epoch FROM clock_timestamp()))::bigint",&[]).await.unwrap();
        assert_eq!(
            sql.query_one("SELECT COUNT(*) FROM faucet_schema", &[])
                .await
                .unwrap()
                .get::<_, i64>(0),
            1
        );
        (None, server)
    } else {
        let service = db.service(p.clone()).await;
        fund(&service, 10000).await;
        let server = Server::start(&db, &p, "127.0.0.1:0".parse().unwrap()).await;
        (Some(service), server)
    };
    let endpoint = server.endpoint();
    let directory = tempfile::tempdir().unwrap();
    let state = directory.path().join("private");
    let mut client = FaucetClient::open(&endpoint, &state).unwrap();
    let http = reqwest::Client::new();
    let response = http
        .get(format!("{endpoint}/health/ready"))
        .send()
        .await
        .unwrap();
    assert!(response.status().is_success());
    let oversized = http
        .post(format!("{endpoint}/sessions"))
        .body(vec![b'x'; 9000])
        .send()
        .await
        .unwrap();
    assert_eq!(oversized.status(), 413);
    let error = oversized.json::<ApiError>().await.unwrap();
    assert!(matches!(error.code, ErrorCode::InvalidRequest));
    client
        .prepare("base-sepolia", Address([9; 20]))
        .await
        .unwrap();
    let summary = client
        .mine(
            MiningOptions {
                threads: 1,
                duration: Some(Duration::from_secs(10)),
                until: Some(Amount(3)),
            },
            CancellationToken::new(),
            |_| Ok(()),
        )
        .await
        .unwrap();
    assert_eq!(summary.earned_this_run, Amount(3));
    drop(client);
    drop(http);
    let address = server.address;
    server.stop().await;
    drop(service);
    let restarted = db.service(p.clone()).await;
    let server = Server::start(&db, &p, address).await;
    let mut client = FaucetClient::open(&endpoint, &state).unwrap();
    assert_eq!(client.status().await.unwrap().balance.available, Amount(3));
    let summary = client
        .mine(
            MiningOptions {
                threads: 1,
                duration: Some(Duration::from_secs(10)),
                until: Some(Amount(2)),
            },
            CancellationToken::new(),
            |_| Ok(()),
        )
        .await
        .unwrap();
    assert_eq!(summary.balance.earned, Amount(5));
    let sql = db.connect().await;
    assert_eq!(
        sql.query_one("SELECT SUM(amount)::text FROM faucet_ledger", &[])
            .await
            .unwrap()
            .get::<_, String>(0),
        "5"
    );
    drop(client);
    drop(sql);
    server.stop().await;
    drop(restarted);
    db.destroy().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "requires dedicated PostgreSQL; run in the service-postgres CI job"]
async fn slow_requests_are_bounded_with_retry_and_liveness_stays_available() {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let db = Database::new().await;
    let p = policy();
    let _service = db.service(p.clone()).await;
    let server = Server::start(&db, &p, "127.0.0.1:0".parse().unwrap()).await;
    let mut clients = tokio::task::JoinSet::new();
    for _ in 0..129 {
        let address = server.address;
        clients.spawn(async move {
            let mut stream=tokio::net::TcpStream::connect(address).await.unwrap();
            stream.write_all(b"POST /api/v1/sessions HTTP/1.1\r\nHost: localhost\r\nContent-Length: 1\r\n\r\n").await.unwrap();
            let mut output=vec![0;2048];
            let n=stream.read(&mut output).await.unwrap();
            output.truncate(n);String::from_utf8(output).unwrap()
        });
    }
    let response = tokio::time::timeout(Duration::from_secs(8), clients.join_next())
        .await
        .unwrap()
        .unwrap()
        .unwrap()
        .to_ascii_lowercase();
    assert!(response.starts_with("http/1.1 429"), "{response}");
    assert!(response.contains("retry-after: 5"));
    eqty_faucet_client::Api::new(&server.endpoint()).unwrap();
    let health = reqwest::Client::new()
        .get(format!("{}/health/live", server.endpoint()))
        .send()
        .await
        .unwrap();
    assert_eq!(health.status(), 200);
    clients.abort_all();
    while clients.join_next().await.is_some() {}
    server.stop().await;
    drop(_service);
    db.destroy().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "requires dedicated PostgreSQL; run in the service-postgres CI job"]
async fn unrelated_database_is_untouched_and_liability_is_independently_capped() {
    let db = Database::new().await;
    let sql = db.connect().await;
    sql.batch_execute("CREATE TABLE unrelated_application(id integer)")
        .await
        .unwrap();
    assert!(Service::connect(&db.url, policy(), KEY, 4).await.is_err());
    assert!(
        sql.query_one("SELECT to_regclass('public.faucet_schema')::text", &[])
            .await
            .unwrap()
            .get::<_, Option<String>>(0)
            .is_none()
    );
    sql.batch_execute("DROP TABLE unrelated_application")
        .await
        .unwrap();
    let mut p = policy();
    p.liability_limit = Amount(14);
    p.max_sessions = 2;
    let service = db.service(p).await;
    fund(&service, 10000).await;
    let a = session(&service).await;
    session(&service).await;
    assert!(matches!(
        service
            .create_session(SessionRequest {
                asset_id: "eqty-base-sepolia".into(),
                recipient: Address([10; 20])
            })
            .await
            .err()
            .unwrap()
            .code,
        ErrorCode::CapacityExhausted
    ));
    let c = service
        .challenge(a.session_id, &a.resume_token)
        .await
        .unwrap();
    assert!(matches!(
        service
            .challenge(a.session_id, &a.resume_token)
            .await
            .unwrap_err()
            .code,
        ErrorCode::CapacityExhausted
    ));
    service.set_issuance_paused(true).await.unwrap();
    assert!(!service.asset().await.unwrap().available);
    let request = proof(&c, 0);
    assert_eq!(
        service
            .submit(a.session_id, &a.resume_token, request.clone())
            .await
            .unwrap()
            .credited,
        Amount(7)
    );
    sql.execute("UPDATE faucet_assets SET inventory_at=0", &[])
        .await
        .unwrap();
    service.set_issuance_paused(false).await.unwrap();
    let attempts = service.verification_count();
    assert!(matches!(
        service
            .submit(
                a.session_id,
                &a.resume_token,
                proof(&c, request.proof.nonce.0 + 1)
            )
            .await
            .unwrap_err()
            .code,
        ErrorCode::TreasuryUnavailable
    ));
    assert_eq!(service.verification_count(), attempts);
    assert_eq!(
        service
            .session(a.session_id, &a.resume_token)
            .await
            .unwrap()
            .balance
            .available,
        Amount(7)
    );
    drop(sql);
    drop(service);
    db.destroy().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "requires dedicated PostgreSQL; run in the service-postgres CI job"]
async fn database_amounts_preserve_more_than_64_bits() {
    let db = Database::new().await;
    let mut p = policy();
    p.asset.reward = Amount(1u128 << 100);
    p.hour_budget = Amount(u128::MAX);
    p.day_budget = Amount(u128::MAX);
    p.liability_limit = Amount(u128::MAX);
    let service = db.service(p).await;
    fund(&service, u128::MAX).await;
    let a = session(&service).await;
    let c = service
        .challenge(a.session_id, &a.resume_token)
        .await
        .unwrap();
    let request = proof(&c, 0);
    let credited = service
        .submit(a.session_id, &a.resume_token, request.clone())
        .await
        .unwrap();
    assert_eq!(credited.balance.earned, Amount(1u128 << 100));
    assert_eq!(
        service
            .submit(a.session_id, &a.resume_token, request)
            .await
            .unwrap()
            .balance
            .available,
        Amount(1u128 << 100)
    );
    drop(service);
    db.destroy().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "requires dedicated PostgreSQL; run in the service-postgres CI job"]
async fn full_quote_reserves_every_overlapping_window_and_credits_the_acceptance_window() {
    let db = Database::new().await;
    let mut p = policy();
    p.challenge_lifetime_seconds = 3600;
    let service = db.service(p).await;
    fund(&service, 10000).await;
    let s = session(&service).await;
    let c = service
        .challenge(s.session_id, &s.resume_token)
        .await
        .unwrap();
    let sql = db.connect().await;
    let windows=sql.query("SELECT period,start_at,issued::text,reserved::text FROM faucet_budgets ORDER BY period,start_at",&[]).await.unwrap();
    for window in &windows {
        assert_eq!(window.get::<_, String>("issued"), "0");
        assert_eq!(window.get::<_, String>("reserved"), "14");
        let period = window.get::<_, i64>("period") as u64;
        let start = window.get::<_, i64>("start_at") as u64;
        assert!(start < c.challenge.expires_at && start + period > c.challenge.issued_at);
    }
    for period in [3600u64, 86400] {
        let expected = (c.challenge.expires_at - 1) / period - c.challenge.issued_at / period + 1;
        assert_eq!(
            windows
                .iter()
                .filter(|w| w.get::<_, i64>("period") == period as i64)
                .count() as u64,
            expected
        );
    }
    service
        .submit(s.session_id, &s.resume_token, proof(&c, 0))
        .await
        .unwrap();
    let accepted_at = sql
        .query_one("SELECT accepted_at FROM faucet_proofs", &[])
        .await
        .unwrap()
        .get::<_, i64>(0);
    for window in sql
        .query(
            "SELECT period,start_at,issued::text,reserved::text FROM faucet_budgets",
            &[],
        )
        .await
        .unwrap()
    {
        let period = window.get::<_, i64>("period");
        assert_eq!(window.get::<_, String>("reserved"), "7");
        assert_eq!(
            window.get::<_, String>("issued"),
            if window.get::<_, i64>("start_at") == accepted_at / period * period {
                "7"
            } else {
                "0"
            }
        );
    }
    drop(sql);
    drop(service);
    db.destroy().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "requires dedicated PostgreSQL"]
async fn version_one_database_upgrade_preserves_credit_and_concurrent_sessions_do_not_starve_pool()
{
    use sha2::{Digest, Sha256};
    let db = Database::new().await;
    let sql = db.connect().await;
    let migration = include_str!("../migrations/0001.sql");
    sql.batch_execute(
        "CREATE TABLE faucet_schema(version integer PRIMARY KEY,checksum bytea NOT NULL)",
    )
    .await
    .unwrap();
    sql.batch_execute(migration).await.unwrap();
    sql.execute(
        "INSERT INTO faucet_schema(version,checksum) VALUES(1,$1)",
        &[&Sha256::digest(migration.as_bytes()).to_vec()],
    )
    .await
    .unwrap();
    let policy = policy();
    sql.execute("INSERT INTO faucet_assets(id,policy,key_digest,liability,inventory,inventory_at,inventory_healthy,paused) VALUES($1,$2,$3,7,10000,floor(extract(epoch FROM clock_timestamp()))::bigint,true,false)",&[&policy.asset.id,&serde_json::to_value(&policy).unwrap(),&Sha256::digest(KEY).to_vec()]).await.unwrap();
    let id = Uuid::new_v4();
    let credential = "abababababababababababababababababababababababababababababababab";
    // Match the exact v1 credential digest contract before applying v2.
    let mut digest = Sha256::new();
    digest.update(b"eqty-faucet/session/v1\0");
    digest.update(credential.as_bytes());
    sql.execute("INSERT INTO faucet_sessions(id,asset_id,recipient,token_digest,earned,created_at) VALUES($1,$2,$3,$4,7,1)",&[&id,&policy.asset.id,&&[9u8;20][..],&digest.finalize().to_vec()]).await.unwrap();
    let service = db.service(policy).await;
    assert_eq!(
        sql.query_one("SELECT COUNT(*) FROM faucet_schema", &[])
            .await
            .unwrap()
            .get::<_, i64>(0),
        2
    );
    assert_eq!(
        service
            .session(id, credential)
            .await
            .unwrap()
            .balance
            .available,
        Amount(7)
    );
    // Verify the stored amount and authenticated client view survive the schema upgrade.
    assert_eq!(
        sql.query_one(
            "SELECT earned::text FROM faucet_sessions WHERE id=$1",
            &[&id]
        )
        .await
        .unwrap()
        .get::<_, String>(0),
        "7"
    );
    let mut tasks = tokio::task::JoinSet::new();
    for _ in 0..32 {
        let service = service.clone();
        tasks.spawn(async move { session(&service).await });
    }
    tokio::time::timeout(Duration::from_secs(8), async {
        while let Some(result) = tasks.join_next().await {
            result.unwrap();
        }
    })
    .await
    .unwrap();
    drop(service);
    drop(sql);
    db.destroy().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "requires dedicated PostgreSQL"]
async fn actual_service_serves_canonical_skill_and_openapi_without_changing_api() {
    let db = Database::new().await;
    let service = db.service(policy()).await;
    let server = Server::start(&db, service.policy(), "127.0.0.1:0".parse().unwrap()).await;
    let http = reqwest::Client::new();
    let origin = format!("http://{}", server.address);
    for (path, kind, expected) in [
        ("/", "text/html", include_str!("../../../web/index.html")),
        (
            "/assets/style.css",
            "text/css",
            include_str!("../../../web/style.css"),
        ),
        (
            "/assets/app.mjs",
            "text/javascript",
            include_str!("../../../web/app.mjs"),
        ),
        (
            "/skill.md",
            "text/markdown",
            include_str!("../../../skills/eqty-faucet/SKILL.md"),
        ),
        (
            "/openapi.json",
            "application/json",
            include_str!("../../../docs/openapi.json"),
        ),
    ] {
        let response = http.get(format!("{origin}{path}")).send().await.unwrap();
        assert!(response.status().is_success());
        assert!(
            response.headers()["content-type"]
                .to_str()
                .unwrap()
                .starts_with(kind)
        );
        assert_eq!(response.headers()["x-content-type-options"], "nosniff");
        assert!(
            response.headers()["content-security-policy"]
                .to_str()
                .unwrap()
                .contains("frame-ancestors 'none'")
        );
        assert_eq!(response.text().await.unwrap(), expected);
    }
    let metrics = http
        .get(format!(
            "http://{}/metrics",
            server.metrics_address.unwrap()
        ))
        .send()
        .await
        .unwrap();
    assert!(metrics.status().is_success());
    let telemetry = metrics.text().await.unwrap();
    assert!(telemetry.contains("eqty_faucet_credit_liability_base_units 0"));
    assert!(telemetry.contains("eqty_faucet_inventory_healthy 0"));
    assert!(!telemetry.contains("session_id"));
    assert!(
        !http
            .get(format!("{origin}/metrics"))
            .send()
            .await
            .unwrap()
            .status()
            .is_success()
    );
    let build = http
        .get(format!("{origin}/api/v1/build"))
        .send()
        .await
        .unwrap()
        .json::<serde_json::Value>()
        .await
        .unwrap();
    assert_eq!(build["version"], env!("CARGO_PKG_VERSION"));
    let response = http
        .get(format!("{origin}/api/v1/status"))
        .send()
        .await
        .unwrap();
    assert_eq!(response.headers()["cache-control"], "no-store");
    assert!(!response.json::<ServiceStatus>().await.unwrap().available);
    server.stop().await;
    drop(service);
    db.destroy().await;
}
