//! Actual PostgreSQL transactions across the two asset schemas, with one real PoW.
use eqty_faucet_pow::{Mode, Solver};
use eqty_faucet_protocol::*;
use eqty_faucet_service::{
    joint::JointService,
    payouts::{PayoutPolicy, Signer},
    rpc::Rpc,
    worker::Worker,
};
use tokio_postgres::NoTls;
use uuid::Uuid;

struct Fixture {
    db: String,
    base: String,
    joint: JointService,
    sql: tokio_postgres::Client,
    _keys: Vec<tempfile::NamedTempFile>,
}
impl Fixture {
    async fn new() -> Self {
        let base =
            std::env::var("FAUCET_TEST_DATABASE_URL").expect("dedicated test database required");
        let mut url = reqwest::Url::parse(&base).unwrap();
        assert_eq!(url.path(), "/faucet_test");
        let (admin, driver) = tokio_postgres::connect(&base, NoTls).await.unwrap();
        tokio::spawn(async move {
            let _ = driver.await;
        });
        let name = format!("faucet_test_{}", Uuid::new_v4().simple());
        admin
            .batch_execute(&format!("CREATE DATABASE {name}"))
            .await
            .unwrap();
        url.set_path(&format!("/{name}"));
        let db = url.to_string();
        let (sql, driver) = tokio_postgres::connect(&db, NoTls).await.unwrap();
        tokio::spawn(async move {
            let _ = driver.await;
        });
        let eqty: eqty_faucet_service::Policy =
            serde_json::from_str(include_str!("../examples/policy.fixture.json")).unwrap();
        let mut eth = eqty.clone();
        eth.asset.id = "eth-base-sepolia".into();
        eth.asset.token = None;
        eth.asset.symbol = "ETH".into();
        eth.asset.decimals = 18;
        eth.asset.reward = Amount(3);
        eth.asset.min_payout = Amount(30);
        let joint = JointService::connect(&db, eqty, [13; 32], eth, [14; 32], 4)
            .await
            .unwrap();
        let mut keys = vec![];
        for (service, value, address) in [
            (&joint.eqty, 1, "0x7e5f4552091a69125d5dfcb7b8c2659029395bdf"),
            (&joint.eth, 2, "0x2b5ad5c4795c026514f8317c7a215e218dccd6cf"),
        ] {
            use std::io::Write;
            let mut key = tempfile::NamedTempFile::new().unwrap();
            write!(key, "{value:064x}").unwrap();
            let p = PayoutPolicy {
                version: 1,
                chain_id: 84532,
                token: service.policy().asset.token,
                code_hash: if service.policy().asset.token.is_some() {
                    Hash32([1; 32])
                } else {
                    Hash32::default()
                },
                signer: address.parse().unwrap(),
                required_confirmations: 1,
                max_gas: 100000,
                max_fee_per_gas: Amount(1000000000),
                max_priority_fee_per_gas: Amount(100000000),
                native_reserve_per_job: Amount(200000000000000),
                native_daily_allocation_limit: Amount(20000000000000000),
                min_native_balance: Amount(100000),
                payout_daily_allocation_limit: Amount(10000),
                max_pending_jobs: 32,
                max_broadcast_attempts: 8,
                max_replacements: 2,
                broadcast_interval_seconds: 1,
                replacement_delay_seconds: 120,
                poll_interval_seconds: 1,
                max_head_age_seconds: 300,
            };
            Worker::new(
                service.clone(),
                Rpc::new("http://127.0.0.1:1").unwrap(),
                Signer::load(key.path(), p.signer).unwrap(),
                p,
            )
            .await
            .unwrap();
            keys.push(key);
        }
        sql.batch_execute("UPDATE eqty.faucet_assets SET inventory=1000000,native_balance=1000000000000000000,inventory_healthy=true,inventory_at=floor(extract(epoch FROM clock_timestamp()))::bigint,paused=false;UPDATE eth.faucet_assets SET inventory=1000000000000000000,native_balance=1000000000000000000,inventory_healthy=true,inventory_at=floor(extract(epoch FROM clock_timestamp()))::bigint,paused=false").await.unwrap();
        Self {
            db,
            base,
            joint,
            sql,
            _keys: keys,
        }
    }
    async fn session(&self) -> SessionCreated {
        self.joint
            .create_session(SessionRequest {
                asset_id: "eth-base-sepolia".into(),
                recipient: Address([9; 20]),
            })
            .await
            .unwrap()
    }
    async fn proof(&self, s: &SessionCreated) -> ProofRequest {
        let envelope = self
            .joint
            .challenge(s.session_id, &s.resume_token)
            .await
            .unwrap();
        assert_eq!(envelope.challenge.protocol_version, 3);
        let mut solver = Solver::new(&envelope.challenge, Mode::Compiled).unwrap();
        let proof = (0..).find_map(|n| solver.attempt(n)).unwrap();
        ProofRequest { envelope, proof }
    }
    async fn destroy(self) {
        let name = reqwest::Url::parse(&self.db)
            .unwrap()
            .path()
            .trim_start_matches('/')
            .to_owned();
        let (admin, driver) = tokio_postgres::connect(&self.base, NoTls).await.unwrap();
        tokio::spawn(async move {
            let _ = driver.await;
        });
        admin
            .batch_execute(&format!("DROP DATABASE {name} WITH (FORCE)"))
            .await
            .unwrap();
    }
}
#[tokio::test]
#[ignore = "requires dedicated PostgreSQL"]
async fn one_proof_credits_both_once_and_rolls_back_both_on_a_native_failure() {
    let f = Fixture::new().await;
    let s = f.session().await;
    let request = f.proof(&s).await;
    f.sql
        .batch_execute("UPDATE eth.faucet_assets SET inventory=0")
        .await
        .unwrap();
    assert!(
        f.joint
            .submit(s.session_id, &s.resume_token, request.clone())
            .await
            .is_err()
    );
    assert_eq!(
        f.joint
            .eqty
            .session(s.session_id, &s.resume_token)
            .await
            .unwrap()
            .balance
            .earned,
        Amount(0)
    );
    assert_eq!(
        f.joint
            .eth
            .session(s.session_id, &s.resume_token)
            .await
            .unwrap()
            .balance
            .earned,
        Amount(0)
    );
    f.sql
        .batch_execute("UPDATE eth.faucet_assets SET inventory=1000000000000000000")
        .await
        .unwrap();
    let first = f
        .joint
        .submit(s.session_id, &s.resume_token, request.clone())
        .await
        .unwrap();
    assert_eq!(first.credited, Amount(3));
    assert!(!first.duplicate);
    let second = f
        .joint
        .submit(s.session_id, &s.resume_token, request)
        .await
        .unwrap();
    assert!(second.duplicate);
    assert_eq!(
        f.joint
            .eqty
            .session(s.session_id, &s.resume_token)
            .await
            .unwrap()
            .balance
            .earned,
        Amount(7)
    );
    assert_eq!(
        f.joint
            .eth
            .session(s.session_id, &s.resume_token)
            .await
            .unwrap()
            .balance
            .earned,
        Amount(3)
    );
    f.destroy().await;
}
#[tokio::test]
#[ignore = "requires dedicated PostgreSQL"]
async fn native_budget_failure_rolls_back_the_primary_quote() {
    let f = Fixture::new().await;
    let s = f.session().await;
    f.sql
        .batch_execute("UPDATE eth.faucet_assets SET paused=true")
        .await
        .unwrap();
    assert!(
        f.joint
            .challenge(s.session_id, &s.resume_token)
            .await
            .is_err()
    );
    assert_eq!(
        f.sql
            .query_one("SELECT count(*) FROM eqty.faucet_challenges", &[])
            .await
            .unwrap()
            .get::<_, i64>(0),
        0
    );
    assert_eq!(
        f.sql
            .query_one(
                "SELECT challenge_reserved::text FROM eqty.faucet_assets",
                &[]
            )
            .await
            .unwrap()
            .get::<_, String>(0),
        "0"
    );
    f.destroy().await;
}

#[tokio::test]
#[ignore = "requires dedicated PostgreSQL"]
async fn concurrent_retries_restart_and_late_primary_failure_preserve_atomicity() {
    let f = Fixture::new().await;
    let s = f.session().await;
    let request = f.proof(&s).await;
    // The native mirror executes before the primary earned update. Fail that later update.
    f.sql
        .batch_execute(
            "ALTER TABLE eqty.faucet_sessions ADD CONSTRAINT injected_failure CHECK(earned=0)",
        )
        .await
        .unwrap();
    assert!(
        f.joint
            .submit(s.session_id, &s.resume_token, request.clone())
            .await
            .is_err()
    );
    for schema in ["eqty", "eth"] {
        let count: i64 = f
            .sql
            .query_one(&format!("SELECT count(*) FROM {schema}.faucet_ledger"), &[])
            .await
            .unwrap()
            .get(0);
        assert_eq!(count, 0);
    }
    f.sql
        .batch_execute("ALTER TABLE eqty.faucet_sessions DROP CONSTRAINT injected_failure")
        .await
        .unwrap();
    let (a, b) = tokio::join!(
        f.joint
            .submit(s.session_id, &s.resume_token, request.clone()),
        f.joint
            .submit(s.session_id, &s.resume_token, request.clone())
    );
    assert_ne!(a.unwrap().duplicate, b.unwrap().duplicate);
    let restarted = JointService::connect(
        &f.db,
        f.joint.eqty.policy().clone(),
        [13; 32],
        f.joint.eth.policy().clone(),
        [14; 32],
        4,
    )
    .await
    .unwrap();
    assert!(
        restarted
            .submit(s.session_id, &s.resume_token, request)
            .await
            .unwrap()
            .duplicate
    );
    assert_eq!(
        restarted
            .eqty
            .session(s.session_id, &s.resume_token)
            .await
            .unwrap()
            .balance
            .earned,
        Amount(7)
    );
    assert_eq!(
        restarted
            .eth
            .session(s.session_id, &s.resume_token)
            .await
            .unwrap()
            .balance
            .earned,
        Amount(3)
    );
    f.destroy().await;
}

#[tokio::test]
#[ignore = "requires dedicated PostgreSQL"]
async fn joint_client_uses_one_solver_and_resumes_both_real_ledgers() {
    use eqty_faucet_client::{CancellationToken, JointClient, JointOptions};
    use eqty_faucet_service::api;
    let f = Fixture::new().await;
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let endpoint = format!("http://{}/api/v3", listener.local_addr().unwrap());
    let router = api::joint_router(f.joint.clone())
        .into_make_service_with_connect_info::<std::net::SocketAddr>();
    let server = tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
    let directory = tempfile::tempdir().unwrap();
    let mut client = JointClient::open(&endpoint, directory.path()).unwrap();
    client
        .prepare("base-sepolia", Address([9; 20]))
        .await
        .unwrap();
    let summary = client
        .mine(
            JointOptions::default(),
            CancellationToken::new(),
            |_| Ok(()),
        )
        .await
        .unwrap();
    // EQTY requires ceil(100/7)=15 proofs, ETH requires 10. Stop at 15, with both funded.
    assert_eq!(summary.earned_this_run, Amount(45));
    assert_eq!(summary.companion.unwrap().earned_this_run, Amount(105));
    drop(client);
    let mut resumed = JointClient::open(&endpoint, directory.path()).unwrap();
    let status = resumed.status().await.unwrap();
    assert_eq!(status[0].balance.earned, Amount(45));
    assert_eq!(status[1].balance.earned, Amount(105));
    let proofs: i64 = f
        .sql
        .query_one("SELECT count(*) FROM eqty.faucet_proofs", &[])
        .await
        .unwrap()
        .get(0);
    assert_eq!(proofs, 15);
    server.abort();
    f.destroy().await;
}
