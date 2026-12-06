//! Explicitly opt-in, loopback-only test service. No real tokens or production storage.

use axum::{
    Router,
    body::Bytes,
    extract::State,
    http::{HeaderMap, Method, StatusCode, Uri},
    response::{IntoResponse, Response},
};
use eqty_faucet_protocol::*;
use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
    time::{SystemTime, UNIX_EPOCH},
};
use uuid::Uuid;

#[derive(Clone, Debug, Default)]
pub struct Faults {
    pub lost_proof_responses: usize,
    pub lost_payout_responses: usize,
    pub overloaded_challenges: usize,
    pub reject_stale_proofs: usize,
    pub payout_stays_pending: bool,
    pub redirect_authenticated: bool,
    pub tamper_challenge: bool,
}

#[derive(Clone)]
struct Session {
    token: String,
    recipient: Address,
    balance: Balance,
    challenges: HashMap<Uuid, ChallengeEnvelope>,
    proofs: HashMap<(Uuid, Word), ProofAccepted>,
    payouts: HashMap<Uuid, Payout>,
    payout_keys: HashMap<Uuid, (Uuid, Amount)>,
}

#[derive(Clone)]
struct TestState {
    companion: Option<Box<TestState>>,
    asset: Asset,
    sessions: HashMap<Uuid, Session>,
    faults: Faults,
    accepted_proofs: usize,
    payout_creations: usize,
    challenge_requests: usize,
    #[cfg(test)]
    interrupt_after_proof: Option<tokio_util::sync::CancellationToken>,
}

pub struct TestService {
    pub endpoint: String,
    state: Arc<Mutex<TestState>>,
    task: tokio::task::JoinHandle<()>,
}

impl TestService {
    pub async fn start(auto_payout: bool, faults: Faults) -> Self {
        Self::start_asset(auto_payout, faults, false).await
    }

    pub async fn start_joint(auto_payout: bool, faults: Faults) -> Self {
        let mut service = Self::start_asset(auto_payout, faults, true).await;
        {
            let mut state = service.state.lock().unwrap();
            state.asset.id = "eth-base-sepolia".into();
            let mut companion = state.clone();
            companion.asset.id = "eqty-base-sepolia".into();
            companion.asset.token = Some(Address([4; 20]));
            companion.asset.symbol = "EQTY".into();
            companion.asset.decimals = 6;
            state.companion = Some(Box::new(companion));
        }
        service.endpoint = service.endpoint.replace("/api/v2", "/api/v3");
        service
    }

    pub async fn start_asset(auto_payout: bool, faults: Faults, native: bool) -> Self {
        let asset = Asset {
            id: "eqty-base-sepolia".into(),
            network: "base-sepolia".into(),
            chain_id: 84532,
            token: if native { None } else { Some(Address([4; 20])) },
            symbol: if native { "ETH" } else { "EQTY" }.into(),
            decimals: if native { 18 } else { 6 },
            policy_version: 1,
            reward: Amount(1),
            difficulty: Word(2),
            min_payout: Amount(3),
            max_payout: Amount(100),
            auto_payout: auto_payout.then_some(Amount(3)),
            available: true,
            explorer_transaction_url: "https://sepolia.basescan.org/tx/".into(),
        };
        let state = Arc::new(Mutex::new(TestState {
            asset,
            companion: None,
            sessions: HashMap::new(),
            faults,
            accepted_proofs: 0,
            payout_creations: 0,
            challenge_requests: 0,
            #[cfg(test)]
            interrupt_after_proof: None,
        }));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let endpoint = format!(
            "http://{}/api/v{}",
            listener.local_addr().unwrap(),
            if native { 2 } else { 1 }
        );
        let router = Router::new().fallback(handle).with_state(state.clone());
        let task = tokio::spawn(async move {
            axum::serve(listener, router).await.unwrap();
        });
        Self {
            endpoint,
            state,
            task,
        }
    }

    pub fn counts(&self) -> (usize, usize, usize) {
        let state = self.state.lock().unwrap();
        (
            state.accepted_proofs,
            state.payout_creations,
            state.challenge_requests,
        )
    }

    pub fn set_faults(&self, faults: Faults) {
        self.state.lock().unwrap().faults = faults;
    }

    #[cfg(test)]
    pub(crate) fn interrupt_after_next_proof(&self, token: tokio_util::sync::CancellationToken) {
        self.state.lock().unwrap().interrupt_after_proof = Some(token);
    }

    pub fn set_difficulty(&self, difficulty: u64) {
        self.state.lock().unwrap().asset.difficulty = Word(difficulty);
    }

    pub fn confirm_payouts(&self) {
        for session in self.state.lock().unwrap().sessions.values_mut() {
            for payout in session.payouts.values_mut() {
                if payout.state == PayoutState::Broadcast {
                    payout.state = PayoutState::Confirmed;
                    payout.confirmations = payout.required_confirmations;
                    session.balance.reserved.0 -= payout.amount.0;
                    session.balance.paid.0 += payout.amount.0;
                }
            }
        }
    }
}

impl Drop for TestService {
    fn drop(&mut self) {
        self.task.abort();
    }
}

fn json(status: StatusCode, value: impl serde::Serialize) -> Response {
    (status, axum::Json(value)).into_response()
}

fn error(code: ErrorCode, status: StatusCode) -> Response {
    json(
        status,
        ApiError {
            code,
            message: "test-service error".into(),
            retry_after_seconds: Some(1),
        },
    )
}

async fn handle(
    State(shared): State<Arc<Mutex<TestState>>>,
    method: Method,
    uri: Uri,
    headers: HeaderMap,
    bytes: Bytes,
) -> Response {
    let mut state = shared.lock().unwrap();
    if uri.path().starts_with("/api/v1/") && state.companion.is_some() {
        return dispatch(
            state.companion.as_mut().unwrap(),
            method,
            uri,
            headers,
            bytes,
        );
    }
    let before: HashMap<_, _> = state
        .sessions
        .iter()
        .map(|(id, s)| (*id, s.balance.earned))
        .collect();
    let uri = if state.companion.is_some() {
        uri.to_string()
            .replace("/api/v3/", "/api/v2/")
            .parse()
            .unwrap()
    } else {
        uri
    };
    let response = dispatch(&mut state, method, uri, headers, bytes);
    // Mirror committed credits even when the response is deliberately lost.
    let sessions = state.sessions.clone();
    if let Some(companion) = state.companion.as_mut() {
        for (id, session) in sessions {
            let delta = session.balance.earned.0 - before.get(&id).copied().unwrap_or_default().0;
            let target = companion.sessions.entry(id).or_insert_with(|| Session {
                token: session.token,
                recipient: session.recipient,
                balance: Balance::default(),
                challenges: HashMap::new(),
                proofs: HashMap::new(),
                payouts: HashMap::new(),
                payout_keys: HashMap::new(),
            });
            target.balance.earned.0 += delta;
            target.balance.available.0 += delta;
        }
    }
    response
}

fn dispatch(
    state: &mut TestState,
    method: Method,
    uri: Uri,
    headers: HeaderMap,
    bytes: Bytes,
) -> Response {
    let prefix = if state.asset.token.is_none() {
        "/api/v2/"
    } else {
        "/api/v1/"
    };
    let path = uri.path().strip_prefix(prefix).unwrap_or("");
    if path == "assets" && method == Method::GET {
        return json(StatusCode::OK, {
            let mut assets = vec![state.asset.clone()];
            if let Some(other) = &state.companion {
                assets.push(other.asset.clone());
            }
            assets
        });
    }
    if path == "sessions" && method == Method::POST {
        let Ok(request) = serde_json::from_slice::<SessionRequest>(&bytes) else {
            return error(ErrorCode::InvalidRequest, StatusCode::BAD_REQUEST);
        };
        if request.asset_id != state.asset.id {
            return error(ErrorCode::UnsupportedAsset, StatusCode::BAD_REQUEST);
        }
        let id = Uuid::new_v4();
        let token = format!("{}{}", Uuid::new_v4().simple(), Uuid::new_v4().simple());
        state.sessions.insert(
            id,
            Session {
                token: token.clone(),
                recipient: request.recipient,
                balance: Balance::default(),
                challenges: HashMap::new(),
                proofs: HashMap::new(),
                payouts: HashMap::new(),
                payout_keys: HashMap::new(),
            },
        );
        return json(
            StatusCode::CREATED,
            SessionCreated {
                session_id: id,
                resume_token: token,
                asset: state.asset.clone(),
                recipient: request.recipient,
            },
        );
    }
    let parts: Vec<_> = path.split('/').collect();
    if parts.len() < 2 || parts[0] != "sessions" {
        return error(ErrorCode::InvalidRequest, StatusCode::NOT_FOUND);
    }
    let Ok(id) = parts[1].parse::<Uuid>() else {
        return error(ErrorCode::InvalidRequest, StatusCode::BAD_REQUEST);
    };
    let Some(session) = state.sessions.get(&id) else {
        return error(ErrorCode::UnauthorizedSession, StatusCode::UNAUTHORIZED);
    };
    let expected = format!("Bearer {}", session.token);
    if headers.get("Authorization").and_then(|v| v.to_str().ok()) != Some(&expected) {
        return error(ErrorCode::UnauthorizedSession, StatusCode::UNAUTHORIZED);
    }
    if state.faults.redirect_authenticated {
        return (
            StatusCode::TEMPORARY_REDIRECT,
            [("Location", "http://127.0.0.1:1/stolen")],
        )
            .into_response();
    }
    let asset = state.asset.clone();
    if parts.len() == 2 && method == Method::GET {
        let session = &state.sessions[&id];
        return json(
            StatusCode::OK,
            SessionStatus {
                session_id: id,
                recipient: session.recipient,
                asset,
                balance: session.balance.clone(),
                pending_payouts: session
                    .payouts
                    .values()
                    .filter(|p| !matches!(p.state, PayoutState::Confirmed | PayoutState::Failed))
                    .cloned()
                    .collect(),
            },
        );
    }
    if parts.get(2) == Some(&"challenges") && method == Method::POST {
        state.challenge_requests += 1;
        if state.faults.overloaded_challenges > 0 {
            state.faults.overloaded_challenges -= 1;
            return error(ErrorCode::Overloaded, StatusCode::TOO_MANY_REQUESTS);
        }
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_secs();
        let session = state.sessions.get_mut(&id).unwrap();
        let challenge = Challenge {
            protocol_version: if state.companion.is_some() {
                3
            } else if asset.token.is_none() {
                2
            } else {
                API_VERSION
            },
            native_reward: state.companion.as_ref().map(|_| NativeReward {
                asset_id: asset.id.clone(),
                policy_version: asset.policy_version,
                reward: asset.reward,
            }),
            algorithm: ALGORITHM.into(),
            policy_version: 1,
            session_id: id,
            challenge_id: Uuid::new_v4(),
            seed: Hash32([3; 32]),
            chain_id: asset.chain_id,
            token: state
                .companion
                .as_ref()
                .map_or(asset.token, |other| other.asset.token),
            recipient: session.recipient,
            reward: asset.reward,
            difficulty: asset.difficulty,
            nonces_per_seed: NONCES_PER_SEED as u32,
            max_proofs: 4,
            issued_at: now,
            expires_at: now + 300,
        };
        let mut envelope = ChallengeEnvelope {
            challenge,
            authentication: Hash32([7; 32]),
        };
        session
            .challenges
            .insert(envelope.challenge.challenge_id, envelope.clone());
        if state.faults.tamper_challenge {
            envelope.challenge.recipient = Address([8; 20]);
        }
        return json(StatusCode::CREATED, envelope);
    }
    if parts.get(2) == Some(&"proofs") && method == Method::POST {
        let Ok(request) = serde_json::from_slice::<ProofRequest>(&bytes) else {
            return error(ErrorCode::InvalidRequest, StatusCode::BAD_REQUEST);
        };
        let session = state.sessions.get_mut(&id).unwrap();
        let key = (request.proof.challenge_id, request.proof.nonce);
        if let Some(original) = session.proofs.get(&key) {
            let mut original = original.clone();
            original.duplicate = true;
            original.balance = session.balance.clone();
            return json(StatusCode::OK, original);
        }
        if session.challenges.get(&request.proof.challenge_id) != Some(&request.envelope)
            || eqty_faucet_pow::verify(&request.envelope.challenge, &request.proof).is_err()
        {
            return error(ErrorCode::InvalidProof, StatusCode::BAD_REQUEST);
        }
        if state.faults.reject_stale_proofs > 0 {
            state.faults.reject_stale_proofs -= 1;
            return error(ErrorCode::StaleChallenge, StatusCode::BAD_REQUEST);
        }
        let session = state.sessions.get_mut(&id).unwrap();
        session.balance.earned.0 += asset.reward.0;
        session.balance.available.0 += asset.reward.0;
        let response = ProofAccepted {
            challenge_id: request.proof.challenge_id,
            nonce: request.proof.nonce,
            credited: asset.reward,
            duplicate: false,
            balance: session.balance.clone(),
        };
        session.proofs.insert(key, response.clone());
        state.accepted_proofs += 1;
        #[cfg(test)]
        if let Some(token) = state.interrupt_after_proof.take() {
            token.cancel();
        }
        if state.faults.lost_proof_responses > 0 {
            state.faults.lost_proof_responses -= 1;
            return error(ErrorCode::Overloaded, StatusCode::SERVICE_UNAVAILABLE);
        }
        return json(StatusCode::OK, response);
    }
    if parts.get(2) == Some(&"payouts") && method == Method::POST && parts.len() == 3 {
        let Ok(request) = serde_json::from_slice::<PayoutRequest>(&bytes) else {
            return error(ErrorCode::InvalidRequest, StatusCode::BAD_REQUEST);
        };
        let Some(key) = headers
            .get("Idempotency-Key")
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.parse::<Uuid>().ok())
        else {
            return error(ErrorCode::InvalidRequest, StatusCode::BAD_REQUEST);
        };
        let stays_pending = state.faults.payout_stays_pending;
        let session = state.sessions.get_mut(&id).unwrap();
        if let Some((payout_id, amount)) = session.payout_keys.get(&key) {
            if *amount != request.amount {
                return error(ErrorCode::IdempotencyConflict, StatusCode::CONFLICT);
            }
            return json(StatusCode::CREATED, &session.payouts[payout_id]);
        }
        if request.amount < asset.min_payout
            || request.amount > asset.max_payout
            || request.amount > session.balance.available
        {
            return error(ErrorCode::InsufficientCredit, StatusCode::CONFLICT);
        }
        let payout = Payout {
            id: Uuid::new_v4(),
            session_id: id,
            amount: request.amount,
            state: if stays_pending {
                PayoutState::Broadcast
            } else {
                PayoutState::Confirmed
            },
            transaction_hashes: vec![Hash32([9; 32])],
            confirmations: if stays_pending { 0 } else { 2 },
            required_confirmations: 2,
            error: None,
        };
        session.balance.available.0 -= request.amount.0;
        if stays_pending {
            session.balance.reserved.0 += request.amount.0;
        } else {
            session.balance.paid.0 += request.amount.0;
        }
        session.payout_keys.insert(key, (payout.id, request.amount));
        session.payouts.insert(payout.id, payout.clone());
        state.payout_creations += 1;
        if state.faults.lost_payout_responses > 0 {
            state.faults.lost_payout_responses -= 1;
            return error(ErrorCode::Overloaded, StatusCode::SERVICE_UNAVAILABLE);
        }
        return json(StatusCode::CREATED, payout);
    }
    if parts.get(2) == Some(&"payouts") && method == Method::GET && parts.len() == 4 {
        let Some(payout) = parts[3]
            .parse::<Uuid>()
            .ok()
            .and_then(|p| state.sessions[&id].payouts.get(&p))
        else {
            return error(ErrorCode::InvalidRequest, StatusCode::NOT_FOUND);
        };
        return json(StatusCode::OK, payout);
    }
    error(ErrorCode::InvalidRequest, StatusCode::NOT_FOUND)
}
