//! Real Anvil EVM transfers and PostgreSQL accounting with explicit RPC failure injection.
#![cfg(unix)]
use alloy::{
    primitives::{U256, keccak256},
    sol,
    sol_types::SolCall,
};
use axum::{Json, Router, extract::State, routing::post};
use eqty_faucet_pow::{Mode, Solver};
use eqty_faucet_protocol::*;
use eqty_faucet_service::{
    Policy, Service,
    payouts::{PayoutPolicy, Signer},
    rpc::Rpc,
    worker::Worker,
};
use serde_json::{Value, json};
use std::{
    process::{Child, Command, Stdio},
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicI64, Ordering},
    },
    time::Duration,
};
use tokio_postgres::{Client, NoTls};
use uuid::Uuid;

sol! {interface LocalToken {function fund(address account,uint256 amount) external;function behavior(bool reverts,bool omit) external;function balanceOf(address account) external view returns(uint256);}}
const TOKEN: Address = Address([7; 20]);
const SIGNER: &str = "0x7e5f4552091a69125d5dfcb7b8c2659029395bdf";
const ORACLE: &str = "0x420000000000000000000000000000000000000f";
#[derive(Clone)]
struct Proxy {
    db: String,
    url: String,
    http: reqwest::Client,
    finalized: Arc<AtomicI64>,
    lose: Arc<AtomicBool>,
    drop: Arc<AtomicBool>,
    hide: Arc<AtomicBool>,
}
async fn rpc_proxy(State(state): State<Proxy>, Json(mut request): Json<Value>) -> Json<Value> {
    let method = request["method"].as_str().unwrap().to_owned();
    if method == "eth_getBlockByNumber" && request["params"][0] == "finalized" {
        let n = state.finalized.load(Ordering::SeqCst);
        request["params"][0] = if n < 0 {
            json!("latest")
        } else {
            json!(format!("0x{n:x}"))
        };
    }
    if method == "eth_getTransactionReceipt" && state.hide.load(Ordering::SeqCst) {
        return Json(json!({"jsonrpc":"2.0","id":request["id"],"result":null}));
    }
    if method == "eth_sendRawTransaction" {
        let raw = hex::decode(
            request["params"][0]
                .as_str()
                .unwrap()
                .trim_start_matches("0x"),
        )
        .unwrap();
        let (sql, driver) = tokio_postgres::connect(&state.db, NoTls).await.unwrap();
        tokio::spawn(async move {
            let _ = driver.await;
        });
        let row=sql.query_one("SELECT t.raw,t.broadcast_count,n.nonce::text FROM faucet_transactions t JOIN faucet_nonce_allocations n ON n.payout_id=t.payout_id WHERE hash=$1",&[&keccak256(&raw).as_slice()]).await.unwrap();
        assert_eq!(
            row.get::<_, Vec<u8>>("raw"),
            raw,
            "raw bytes must be committed before any network broadcast"
        );
        assert!(row.get::<_, i32>("broadcast_count") > 0);
    }
    if method == "eth_sendRawTransaction" && state.drop.load(Ordering::SeqCst) {
        let raw = hex::decode(
            request["params"][0]
                .as_str()
                .unwrap()
                .trim_start_matches("0x"),
        )
        .unwrap();
        return Json(
            json!({"jsonrpc":"2.0","id":request["id"],"result":format!("{:#x}",keccak256(raw))}),
        );
    }
    let mut result: Value = state
        .http
        .post(&state.url)
        .json(&request)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    // Anvil charges no L1 fee. Supply that explicit local-chain fact, never alter EVM logs/status.
    if method == "eth_getTransactionReceipt" && result["result"].is_object() {
        result["result"]["l1Fee"] = json!("0x0");
    }
    if method == "eth_sendRawTransaction" && state.lose.swap(false, Ordering::SeqCst) {
        result = json!({"jsonrpc":"2.0","id":request["id"],"error":{"code":-32000,"message":"injected lost response"}});
    }
    Json(result)
}
struct Chain(Child);
impl Drop for Chain {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}
struct Fixture {
    db: String,
    admin: Client,
    sql: Client,
    service: Service,
    worker: Worker,
    settings: PayoutPolicy,
    key: tempfile::NamedTempFile,
    _chain: Chain,
    proxy: Proxy,
    endpoint: String,
    task: tokio::task::JoinHandle<()>,
    _directory: tempfile::TempDir,
}
impl Drop for Fixture {
    fn drop(&mut self) {
        self.task.abort();
    }
}
impl Fixture {
    async fn rpc(&self, method: &str, params: Value) -> Value {
        let value: Value = self
            .proxy
            .http
            .post(&self.proxy.url)
            .json(&json!({"jsonrpc":"2.0","id":1,"method":method,"params":params}))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert!(value.get("error").is_none(), "local RPC failed: {value}");
        value["result"].clone()
    }
    async fn transaction(&self, input: Vec<u8>) {
        let accounts = self.rpc("eth_accounts", json!([])).await;
        self.rpc("eth_sendTransaction",json!([{"from":accounts[0],"to":TOKEN,"data":format!("0x{}",hex::encode(input)),"gas":"0x186a0"}])).await;
    }
    async fn new() -> Self {
        Self::with_replacement_delay(2).await
    }
    async fn with_replacement_delay(replacement_delay_seconds: u32) -> Self {
        Self::with_asset(replacement_delay_seconds, false).await
    }
    async fn with_asset(replacement_delay_seconds: u32, native: bool) -> Self {
        let base =
            std::env::var("FAUCET_TEST_DATABASE_URL").expect("dedicated PostgreSQL URL required");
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
        let directory = tempfile::tempdir().unwrap();
        let port = std::net::TcpListener::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap()
            .port();
        let chain = Chain(
            Command::new("anvil")
                .args([
                    "--host",
                    "127.0.0.1",
                    "--port",
                    &port.to_string(),
                    "--chain-id",
                    "84532",
                    "--silent",
                ])
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()
                .expect("install pinned Anvil for EVM tests"),
        );
        let direct = format!("http://127.0.0.1:{port}");
        let _ = rustls::crypto::ring::default_provider().install_default();
        let http = reqwest::Client::new();
        for attempt in 0..100 {
            if http
                .post(&direct)
                .json(&json!({"jsonrpc":"2.0","id":1,"method":"eth_chainId","params":[]}))
                .send()
                .await
                .is_ok()
            {
                break;
            }
            assert!(attempt < 99);
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        let proxy = Proxy {
            db: db.clone(),
            url: direct,
            http,
            finalized: Arc::new(AtomicI64::new(-1)),
            lose: Arc::new(AtomicBool::new(false)),
            drop: Arc::new(AtomicBool::new(false)),
            hide: Arc::new(AtomicBool::new(false)),
        };
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let endpoint = format!("http://{}", listener.local_addr().unwrap());
        let router = Router::new()
            .route("/", post(rpc_proxy))
            .with_state(proxy.clone());
        let task = tokio::spawn(async move {
            axum::serve(listener, router).await.unwrap();
        });
        let mut policy: Policy =
            serde_json::from_str(include_str!("../examples/policy.fixture.json")).unwrap();
        policy.asset.reward = Amount(100);
        if native {
            policy.asset.token = None;
            policy.asset.symbol = "ETH".into();
            policy.asset.decimals = 18;
        }
        let service = Service::connect(&db, policy, [13; 32], 4).await.unwrap();
        let token: Value = serde_json::from_str(include_str!("evm/token.runtime.json")).unwrap();
        let oracle: Value = serde_json::from_str(include_str!("evm/oracle.runtime.json")).unwrap();
        let mut key = tempfile::NamedTempFile::new().unwrap();
        use std::io::Write;
        write!(key, "{:064x}", 1).unwrap();
        let settings = PayoutPolicy {
            version: 1,
            chain_id: 84532,
            token: if native { None } else { Some(TOKEN) },
            code_hash: if native {
                Hash32::default()
            } else {
                Hash32(
                    keccak256(
                        hex::decode(token["runtime"].as_str().unwrap().trim_start_matches("0x"))
                            .unwrap(),
                    )
                    .into(),
                )
            },
            signer: SIGNER.parse().unwrap(),
            required_confirmations: 1,
            max_gas: 100000,
            max_fee_per_gas: Amount(10_000_000_000),
            max_priority_fee_per_gas: Amount(1_000_000_000),
            native_reserve_per_job: Amount(2_000_000_000_000_000),
            native_daily_allocation_limit: Amount(100_000_000_000_000_000),
            min_native_balance: Amount(100000),
            payout_daily_allocation_limit: Amount(10000),
            max_pending_jobs: 16,
            max_broadcast_attempts: 8,
            max_replacements: 2,
            broadcast_interval_seconds: 1,
            replacement_delay_seconds,
            poll_interval_seconds: 1,
            max_head_age_seconds: 300,
        };
        let worker = Worker::new(
            service.clone(),
            Rpc::new(&endpoint).unwrap(),
            Signer::load(key.path(), settings.signer).unwrap(),
            settings.clone(),
        )
        .await
        .unwrap();
        let f = Self {
            db,
            admin,
            sql,
            service,
            worker,
            settings,
            key,
            _chain: chain,
            proxy,
            endpoint,
            task,
            _directory: directory,
        };
        f.rpc("anvil_setCode", json!([TOKEN, token["runtime"]]))
            .await;
        f.rpc("anvil_setCode", json!([ORACLE, oracle["runtime"]]))
            .await;
        f.rpc("anvil_setBalance", json!([SIGNER, "0xde0b6b3a7640000"]))
            .await;
        f.transaction(
            LocalToken::fundCall {
                account: SIGNER.parse().unwrap(),
                amount: U256::from(10000),
            }
            .abi_encode(),
        )
        .await;
        f.worker.tick().await.unwrap();
        f.service.set_issuance_paused(false).await.unwrap();
        f
    }
    async fn session(&self) -> SessionCreated {
        let s = self
            .service
            .create_session(SessionRequest {
                asset_id: "eqty-base-sepolia".into(),
                recipient: Address([9; 20]),
            })
            .await
            .unwrap();
        let c = self
            .service
            .challenge(s.session_id, &s.resume_token)
            .await
            .unwrap();
        let mut solver = Solver::new(&c.challenge, Mode::Compiled).unwrap();
        let proof = (0..).find_map(|n| solver.attempt(n)).unwrap();
        self.service
            .submit(
                s.session_id,
                &s.resume_token,
                ProofRequest { envelope: c, proof },
            )
            .await
            .unwrap();
        s
    }
    async fn job(&self, s: &SessionCreated) -> Payout {
        self.service
            .create_payout(
                s.session_id,
                &s.resume_token,
                Uuid::new_v4(),
                PayoutRequest {
                    amount: Amount(100),
                },
            )
            .await
            .unwrap()
    }
    async fn status(&self, s: &SessionCreated, id: Uuid) -> Payout {
        self.service
            .payout(s.session_id, &s.resume_token, id)
            .await
            .unwrap()
    }
    async fn recipient_balance(&self) -> U256 {
        let value=self.rpc("eth_call",json!([{"to":TOKEN,"data":format!("0x{}",hex::encode(LocalToken::balanceOfCall{account:alloy::primitives::Address::from_slice(&[9;20])}.abi_encode()))},"latest"])).await;
        U256::from_str_radix(value.as_str().unwrap().trim_start_matches("0x"), 16).unwrap()
    }
    async fn destroy(self) {
        let name = reqwest::Url::parse(&self.db)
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

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "requires dedicated PostgreSQL and Anvil"]
async fn lost_response_concurrent_workers_restart_and_finality_pay_once() {
    let f = Fixture::new().await;
    let s = f.session().await;
    let key = Uuid::new_v4();
    let request = PayoutRequest {
        amount: Amount(100),
    };
    let (a, b) = tokio::join!(
        f.service
            .create_payout(s.session_id, &s.resume_token, key, request.clone()),
        f.service
            .create_payout(s.session_id, &s.resume_token, key, request)
    );
    let a = a.unwrap();
    assert_eq!(a.id, b.unwrap().id);
    assert_eq!(
        f.service
            .create_payout(
                s.session_id,
                &s.resume_token,
                key,
                PayoutRequest { amount: Amount(99) }
            )
            .await
            .unwrap_err()
            .code,
        ErrorCode::IdempotencyConflict
    );
    f.proxy.lose.store(true, Ordering::SeqCst);
    f.worker.tick().await.unwrap();
    assert_eq!(f.recipient_balance().await, U256::from(100));
    let restarted = Service::connect(&f.db, f.service.policy().clone(), [13; 32], 4)
        .await
        .unwrap();
    let worker = Worker::new(
        restarted.clone(),
        Rpc::new(&f.endpoint).unwrap(),
        Signer::load(f.key.path(), f.settings.signer).unwrap(),
        f.settings.clone(),
    )
    .await
    .unwrap();
    let h = f.rpc("eth_blockNumber", json!([])).await;
    let h = i64::from_str_radix(h.as_str().unwrap().trim_start_matches("0x"), 16).unwrap();
    f.proxy.finalized.store(h - 1, Ordering::SeqCst);
    let (a, b) = tokio::join!(worker.tick(), f.worker.tick());
    a.unwrap();
    b.unwrap();
    assert_eq!(
        f.status(&s, a_id(&f, &s).await).await.state,
        PayoutState::Reconciling
    );
    f.proxy.finalized.store(-1, Ordering::SeqCst);
    let (a, b) = tokio::join!(worker.tick(), f.worker.tick());
    a.unwrap();
    b.unwrap();
    let status = f.status(&s, a_id(&f, &s).await).await;
    assert_eq!(status.state, PayoutState::Confirmed);
    assert_eq!(f.recipient_balance().await, U256::from(100));
    assert_eq!(
        restarted
            .session(s.session_id, &s.resume_token)
            .await
            .unwrap()
            .balance
            .paid,
        Amount(100)
    );
    assert_eq!(
        f.sql
            .query_one("SELECT COUNT(*) FROM faucet_settlements", &[])
            .await
            .unwrap()
            .get::<_, i64>(0),
        1
    );
    f.destroy().await;
}
async fn a_id(f: &Fixture, s: &SessionCreated) -> Uuid {
    f.sql
        .query_one(
            "SELECT id FROM faucet_payouts WHERE session_id=$1",
            &[&s.session_id],
        )
        .await
        .unwrap()
        .get(0)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "requires dedicated PostgreSQL and Anvil"]
async fn dropped_payment_replacement_and_definitive_revert() {
    let f = Fixture::new().await;
    let s = f.session().await;
    let job = f.job(&s).await;
    f.proxy.drop.store(true, Ordering::SeqCst);
    f.worker.tick().await.unwrap();
    assert_eq!(f.recipient_balance().await, U256::ZERO);
    f.sql
        .execute(
            "UPDATE faucet_transactions SET created_at=created_at-5,last_broadcast_at=0",
            &[],
        )
        .await
        .unwrap();
    f.worker.tick().await.unwrap();
    let status = f.status(&s, job.id).await;
    assert_eq!(status.transaction_hashes.len(), 2);
    let rows = f
        .sql
        .query("SELECT nonce::text FROM faucet_nonce_allocations", &[])
        .await
        .unwrap();
    assert_eq!(rows.len(), 1);
    // Submit the already prepared transfer after changing local contract behavior. A definitive revert costs gas, releases credit once.
    f.transaction(
        LocalToken::behaviorCall {
            reverts: true,
            omit: false,
        }
        .abi_encode(),
    )
    .await;
    f.proxy.drop.store(false, Ordering::SeqCst);
    f.sql
        .execute("UPDATE faucet_transactions SET last_broadcast_at=0", &[])
        .await
        .unwrap();
    f.worker.tick().await.unwrap();
    f.worker.tick().await.unwrap();
    assert_eq!(f.status(&s, job.id).await.state, PayoutState::Failed);
    let balance = f
        .service
        .session(s.session_id, &s.resume_token)
        .await
        .unwrap()
        .balance;
    assert_eq!(balance.available, Amount(100));
    assert_eq!(balance.reserved, Amount(0));
    assert_eq!(balance.paid, Amount(0));
    assert_eq!(f.recipient_balance().await, U256::ZERO);
    f.destroy().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "requires dedicated PostgreSQL and Anvil"]
async fn reorg_keeps_nonce_credit_reserved_and_rebroadcasts_original() {
    let f = Fixture::with_replacement_delay(120).await;
    let s = f.session().await;
    let job = f.job(&s).await;
    let snapshot = f.rpc("evm_snapshot", json!([])).await;
    let h = f.rpc("eth_blockNumber", json!([])).await;
    f.proxy.finalized.store(
        i64::from_str_radix(h.as_str().unwrap().trim_start_matches("0x"), 16).unwrap(),
        Ordering::SeqCst,
    );
    f.worker.tick().await.unwrap();
    f.worker.tick().await.unwrap();
    assert_eq!(f.status(&s, job.id).await.state, PayoutState::Reconciling);
    assert_eq!(f.rpc("evm_revert", json!([snapshot])).await, json!(true));
    // Broadcast admission does not imply inclusion. Control mining across the reorg.
    f.rpc("evm_setAutomine", json!([false])).await;
    f.sql
        .execute("UPDATE faucet_transactions SET last_broadcast_at=0", &[])
        .await
        .unwrap();
    f.worker.tick().await.unwrap();
    assert_eq!(f.recipient_balance().await, U256::ZERO);
    let balance = f
        .service
        .session(s.session_id, &s.resume_token)
        .await
        .unwrap()
        .balance;
    assert_eq!(balance.reserved, Amount(100));
    assert_eq!(balance.paid, Amount(0));
    f.rpc("evm_mine", json!([])).await;
    assert_eq!(f.recipient_balance().await, U256::from(100));
    f.proxy.finalized.store(-1, Ordering::SeqCst);
    f.worker.tick().await.unwrap();
    assert_eq!(f.status(&s, job.id).await.state, PayoutState::Confirmed);
    assert_eq!(f.status(&s, job.id).await.transaction_hashes.len(), 1);
    f.destroy().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "requires dedicated PostgreSQL and Anvil"]
async fn missing_transfer_or_unexplained_nonce_pauses_without_repaying() {
    let f = Fixture::new().await;
    let s = f.session().await;
    let job = f.job(&s).await;
    f.transaction(
        LocalToken::behaviorCall {
            reverts: false,
            omit: true,
        }
        .abi_encode(),
    )
    .await;
    f.worker.tick().await.unwrap();
    assert!(f.worker.tick().await.is_err());
    assert!(!f.service.asset().await.unwrap().available);
    assert_ne!(f.status(&s, job.id).await.state, PayoutState::Confirmed);
    assert_eq!(
        f.service
            .session(s.session_id, &s.resume_token)
            .await
            .unwrap()
            .balance
            .reserved,
        Amount(100)
    );
    assert_eq!(f.recipient_balance().await, U256::from(100));
    f.destroy().await;
    let f = Fixture::new().await;
    let s = f.session().await;
    let job = f.job(&s).await;
    f.worker.tick().await.unwrap();
    f.proxy.hide.store(true, Ordering::SeqCst);
    assert!(f.worker.tick().await.is_err());
    assert_eq!(
        f.status(&s, job.id).await.error.as_deref(),
        Some("unexplained_nonce_consumption")
    );
    assert_eq!(f.recipient_balance().await, U256::from(100));
    f.destroy().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "requires dedicated PostgreSQL and Anvil"]
async fn gas_and_daily_caps_pending_policy_freeze_and_bounded_attempts() {
    let mut f = Fixture::new().await;
    f.settings.version = 2;
    f.settings.max_pending_jobs = 1;
    f.settings.max_broadcast_attempts = 1;
    f.settings.max_replacements = 0;
    f.settings.native_daily_allocation_limit = f.settings.native_reserve_per_job;
    f.settings.payout_daily_allocation_limit = Amount(100);
    let worker = Worker::new(
        f.service.clone(),
        Rpc::new(&f.endpoint).unwrap(),
        Signer::load(f.key.path(), f.settings.signer).unwrap(),
        f.settings.clone(),
    )
    .await
    .unwrap();
    worker.tick().await.unwrap();
    let s = f.session().await;
    let other = f.session().await;
    let job = f.job(&s).await;
    assert!(!f.service.asset().await.unwrap().available);
    assert_eq!(
        f.service
            .create_payout(
                other.session_id,
                &other.resume_token,
                Uuid::new_v4(),
                PayoutRequest {
                    amount: Amount(100)
                }
            )
            .await
            .unwrap_err()
            .code,
        ErrorCode::CapacityExhausted
    );
    let mut changed = f.settings.clone();
    changed.version += 1;
    changed.max_gas += 1;
    assert!(
        Worker::new(
            f.service.clone(),
            Rpc::new(&f.endpoint).unwrap(),
            Signer::load(f.key.path(), changed.signer).unwrap(),
            changed
        )
        .await
        .is_err()
    );
    f.proxy.drop.store(true, Ordering::SeqCst);
    worker.tick().await.unwrap();
    f.sql
        .execute("UPDATE faucet_transactions SET last_broadcast_at=0", &[])
        .await
        .unwrap();
    worker.tick().await.unwrap();
    assert_eq!(
        f.sql
            .query_one(
                "SELECT SUM(broadcast_count)::bigint FROM faucet_transactions",
                &[]
            )
            .await
            .unwrap()
            .get::<_, i64>(0),
        1
    );
    assert_eq!(f.status(&s, job.id).await.transaction_hashes.len(), 1);
    assert_eq!(
        f.service
            .session(s.session_id, &s.resume_token)
            .await
            .unwrap()
            .balance
            .reserved,
        Amount(100)
    );
    f.destroy().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "requires dedicated PostgreSQL and Anvil"]
async fn actual_replacement_keeps_same_nonce_and_transfers_once() {
    use alloy::{
        consensus::{Transaction, TxEnvelope},
        eips::eip2718::Decodable2718,
    };
    let f = Fixture::new().await;
    let s = f.session().await;
    let job = f.job(&s).await;
    f.proxy.drop.store(true, Ordering::SeqCst);
    f.worker.tick().await.unwrap();
    f.sql
        .execute(
            "UPDATE faucet_transactions SET created_at=created_at-5,last_broadcast_at=0",
            &[],
        )
        .await
        .unwrap();
    f.proxy.drop.store(false, Ordering::SeqCst);
    f.worker.tick().await.unwrap();
    f.worker.tick().await.unwrap();
    assert_eq!(f.status(&s, job.id).await.state, PayoutState::Confirmed);
    assert_eq!(f.recipient_balance().await, U256::from(100));
    let rows = f
        .sql
        .query("SELECT raw FROM faucet_transactions ORDER BY sequence", &[])
        .await
        .unwrap();
    assert_eq!(rows.len(), 2);
    let transactions = rows
        .iter()
        .map(|r| TxEnvelope::decode_2718(&mut &r.get::<_, Vec<u8>>(0)[..]).unwrap())
        .collect::<Vec<_>>();
    assert_eq!(transactions[0].nonce(), transactions[1].nonce());
    assert_eq!(transactions[0].to(), transactions[1].to());
    assert_eq!(transactions[0].input(), transactions[1].input());
    assert_eq!(transactions[0].value(), transactions[1].value());
    assert!(transactions[1].max_fee_per_gas() > transactions[0].max_fee_per_gas());
    f.destroy().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "requires dedicated PostgreSQL and Anvil"]
async fn native_lost_response_restart_pays_value_once_without_transfer_log() {
    let f = Fixture::with_asset(2, true).await;
    let s = f.session().await;
    assert!(s.asset.token.is_none());
    let job = f.job(&s).await;
    f.proxy.lose.store(true, Ordering::SeqCst);
    f.worker.tick().await.unwrap();
    let service = Service::connect(&f.db, f.service.policy().clone(), [13; 32], 4)
        .await
        .unwrap();
    let restarted = Worker::new(
        service,
        Rpc::new(&f.endpoint).unwrap(),
        Signer::load(f.key.path(), f.settings.signer).unwrap(),
        f.settings.clone(),
    )
    .await
    .unwrap();
    restarted.tick().await.unwrap();
    restarted.tick().await.unwrap();
    assert_eq!(f.status(&s, job.id).await.state, PayoutState::Confirmed);
    let balance = f
        .rpc("eth_getBalance", json!([s.recipient, "latest"]))
        .await;
    assert_eq!(
        U256::from_str_radix(balance.as_str().unwrap().trim_start_matches("0x"), 16).unwrap(),
        U256::from(100)
    );
    assert_eq!(
        f.service
            .session(s.session_id, &s.resume_token)
            .await
            .unwrap()
            .balance
            .paid,
        Amount(100)
    );
    let row = f
        .sql
        .query_one("SELECT COUNT(*) FROM faucet_nonce_allocations", &[])
        .await
        .unwrap();
    assert_eq!(row.get::<_, i64>(0), 1);
    f.destroy().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "requires dedicated PostgreSQL and Anvil"]
async fn native_principal_and_gas_share_backing_and_unfunded_quotes_are_rejected() {
    let f = Fixture::with_asset(2, true).await;
    // Enough for the operating floor and one gas reservation, but no proof principal.
    let minimum = f.settings.native_reserve_per_job.0 + f.settings.min_native_balance.0;
    f.rpc(
        "anvil_setBalance",
        json!([SIGNER, format!("0x{minimum:x}")]),
    )
    .await;
    f.rpc("evm_mine", json!([])).await;
    f.worker.tick().await.unwrap();
    let s = f
        .service
        .create_session(SessionRequest {
            asset_id: "eqty-base-sepolia".into(),
            recipient: Address([9; 20]),
        })
        .await
        .unwrap();
    assert!(
        f.service
            .challenge(s.session_id, &s.resume_token)
            .await
            .is_err()
    );
    assert_eq!(
        f.service
            .session(s.session_id, &s.resume_token)
            .await
            .unwrap()
            .balance
            .earned,
        Amount(0)
    );
    f.destroy().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "requires dedicated PostgreSQL and Anvil"]
async fn native_reorg_preserves_reserved_credit_and_original_nonce() {
    let f = Fixture::with_asset(120, true).await;
    let s = f.session().await;
    let job = f.job(&s).await;
    let snapshot = f.rpc("evm_snapshot", json!([])).await;
    let h = f.rpc("eth_blockNumber", json!([])).await;
    f.proxy.finalized.store(
        i64::from_str_radix(h.as_str().unwrap().trim_start_matches("0x"), 16).unwrap(),
        Ordering::SeqCst,
    );
    f.worker.tick().await.unwrap();
    f.worker.tick().await.unwrap();
    assert_eq!(f.status(&s, job.id).await.state, PayoutState::Reconciling);
    assert_eq!(f.rpc("evm_revert", json!([snapshot])).await, json!(true));
    // Broadcast admission does not imply inclusion. Control mining across the reorg.
    f.rpc("evm_setAutomine", json!([false])).await;
    f.sql
        .execute("UPDATE faucet_transactions SET last_broadcast_at=0", &[])
        .await
        .unwrap();
    f.worker.tick().await.unwrap();
    assert_eq!(
        U256::from_str_radix(
            f.rpc("eth_getBalance", json!([s.recipient, "latest"]))
                .await
                .as_str()
                .unwrap()
                .trim_start_matches("0x"),
            16
        )
        .unwrap(),
        U256::ZERO
    );
    let balance = f
        .service
        .session(s.session_id, &s.resume_token)
        .await
        .unwrap()
        .balance;
    assert_eq!(balance.reserved, Amount(100));
    assert_eq!(balance.paid, Amount(0));
    f.rpc("evm_mine", json!([])).await;
    assert_eq!(
        U256::from_str_radix(
            f.rpc("eth_getBalance", json!([s.recipient, "latest"]))
                .await
                .as_str()
                .unwrap()
                .trim_start_matches("0x"),
            16
        )
        .unwrap(),
        U256::from(100)
    );
    f.proxy.finalized.store(-1, Ordering::SeqCst);
    f.worker.tick().await.unwrap();
    assert_eq!(f.status(&s, job.id).await.state, PayoutState::Confirmed);
    assert_eq!(f.status(&s, job.id).await.transaction_hashes.len(), 1);
    f.destroy().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "requires dedicated PostgreSQL and Anvil"]
async fn native_recipient_revert_releases_principal_once_and_charges_gas() {
    let f = Fixture::with_asset(120, true).await;
    let s = f.session().await;
    let job = f.job(&s).await;
    f.proxy.drop.store(true, Ordering::SeqCst);
    f.worker.tick().await.unwrap();
    // The prepared recipient changes to a reverting contract before inclusion.
    f.rpc("anvil_setCode", json!([s.recipient, "0x60006000fd"]))
        .await;
    f.proxy.drop.store(false, Ordering::SeqCst);
    f.sql
        .execute("UPDATE faucet_transactions SET last_broadcast_at=0", &[])
        .await
        .unwrap();
    f.worker.tick().await.unwrap();
    f.worker.tick().await.unwrap();
    f.worker.tick().await.unwrap();
    assert_eq!(f.status(&s, job.id).await.state, PayoutState::Failed);
    let balance = f
        .service
        .session(s.session_id, &s.resume_token)
        .await
        .unwrap()
        .balance;
    assert_eq!(balance.available, Amount(100));
    assert_eq!(balance.reserved, Amount(0));
    assert_eq!(balance.paid, Amount(0));
    let row = f
        .sql
        .query_one(
            "SELECT COUNT(*),SUM(native_spent)::text FROM faucet_settlements",
            &[],
        )
        .await
        .unwrap();
    assert_eq!(row.get::<_, i64>(0), 1);
    assert!(row.get::<_, String>(1).parse::<u128>().unwrap() > 0);
    f.destroy().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "requires dedicated PostgreSQL and Anvil"]
async fn native_real_client_http_pow_and_value_transfer_end_to_end() {
    use eqty_faucet_client::{CancellationToken, FaucetAsset, FaucetClient, MiningOptions};
    let f = Fixture::with_asset(120, true).await;
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let origin = format!("http://{}", listener.local_addr().unwrap());
    let app = eqty_faucet_service::api::router(f.service.clone());
    let server = tokio::spawn(async move {
        axum::serve(listener, app).await.unwrap();
    });
    let wrong = reqwest::get(format!("{origin}/api/v1/assets"))
        .await
        .unwrap();
    assert_eq!(wrong.status(), 400);
    let state = tempfile::tempdir().unwrap();
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(state.path(), std::fs::Permissions::from_mode(0o700)).unwrap();
    let mut client = FaucetClient::open(&format!("{origin}/api/v2"), state.path()).unwrap();
    client
        .prepare_asset(FaucetAsset::Eth, "base-sepolia", Address([9; 20]))
        .await
        .unwrap();
    let summary = client
        .mine(
            MiningOptions {
                threads: 1,
                duration: Some(Duration::from_secs(10)),
                until: Some(Amount(100)),
            },
            CancellationToken::new(),
            |_| Ok(()),
        )
        .await
        .unwrap();
    assert_eq!(summary.earned_this_run, Amount(100));
    let payout = client
        .payout(Some(Amount(100)), &mut |_| Ok(()))
        .await
        .unwrap();
    f.worker.tick().await.unwrap();
    f.worker.tick().await.unwrap();
    let status = client.status().await.unwrap();
    assert_eq!(status.balance.paid, Amount(100));
    assert!(status.pending_payouts.iter().all(|p| p.id != payout.id));
    let balance = f
        .rpc("eth_getBalance", json!([Address([9; 20]), "latest"]))
        .await;
    assert_eq!(
        U256::from_str_radix(balance.as_str().unwrap().trim_start_matches("0x"), 16).unwrap(),
        U256::from(100)
    );
    server.abort();
    f.destroy().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "requires dedicated PostgreSQL and Anvil"]
async fn native_always_reverting_recipient_does_not_block_the_asset() {
    let f = Fixture::with_asset(120, true).await;
    let s = f.session().await;
    f.rpc("anvil_setCode", json!([s.recipient, "0x60006000fd"]))
        .await;
    let job = f.job(&s).await;
    f.worker.tick().await.unwrap();
    f.worker.tick().await.unwrap();
    assert_eq!(f.status(&s, job.id).await.state, PayoutState::Failed);
    let balance = f
        .service
        .session(s.session_id, &s.resume_token)
        .await
        .unwrap()
        .balance;
    assert_eq!(balance.available, Amount(100));
    assert_eq!(balance.reserved, Amount(0));
    assert!(f.service.asset().await.unwrap().available);
    f.destroy().await;
}
