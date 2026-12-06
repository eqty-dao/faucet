use crate::{Api, ClientError, PendingPayout, SavedState, StateStore};
use eqty_faucet_pow::{Mode, Solver};
use eqty_faucet_protocol::*;
use serde::Serialize;
use std::{
    future::Future,
    path::Path,
    thread::JoinHandle,
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use tokio::{sync::mpsc, time::Instant};
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

#[derive(Clone, Debug)]
pub struct MiningOptions {
    pub threads: usize,
    pub duration: Option<Duration>,
    pub until: Option<Amount>,
}

impl MiningOptions {
    fn validate(&self) -> Result<(), ClientError> {
        if !(1..=256).contains(&self.threads) {
            return Err(ClientError::Configuration(
                "threads must be between 1 and 256",
            ));
        }
        if self
            .duration
            .is_some_and(|d| d.is_zero() || d > Duration::from_secs(86400))
        {
            return Err(ClientError::Configuration(
                "duration must be positive and at most 24 hours",
            ));
        }
        if self.until == Some(Amount(0)) {
            return Err(ClientError::Configuration("token target must be positive"));
        }
        Ok(())
    }
}

#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum StopReason {
    Duration,
    Target,
    Interrupted,
}

#[derive(Clone, Debug, Serialize)]
pub struct CompanionSummary {
    pub asset: Asset,
    pub earned_this_run: Amount,
    pub balance: Balance,
}

#[derive(Clone, Debug, Serialize)]
pub struct MiningSummary {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub companion: Option<CompanionSummary>,
    pub reason: StopReason,
    pub earned_this_run: Amount,
    pub balance: Balance,
}

#[derive(Clone, Debug, Serialize)]
#[serde(tag = "event", rename_all = "snake_case")]
pub enum Event {
    Companion {
        asset: Asset,
    },
    AssetEvent {
        asset: Asset,
        data: Box<Event>,
    },
    Configured {
        asset: Asset,
        recipient: Address,
        threads: usize,
    },
    Credited {
        credited: Amount,
        duplicate: bool,
        balance: Balance,
    },
    Payout {
        payout: Payout,
        explorer_links: Vec<String>,
    },
    Stopped {
        summary: MiningSummary,
    },
}

pub struct FaucetClient {
    api: Api,
    store: StateStore,
    state: Option<SavedState>,
    balance: Balance,
}

impl FaucetClient {
    pub fn open(endpoint: &str, state_directory: &Path) -> Result<Self, ClientError> {
        let api = Api::new(endpoint)?;
        let store = StateStore::open(state_directory)?;
        let state = store.load()?;
        if state.as_ref().is_some_and(|s| s.endpoint != api.endpoint()) {
            return Err(ClientError::SessionMismatch);
        }
        Ok(Self {
            api,
            store,
            state,
            balance: Balance::default(),
        })
    }

    pub(crate) async fn attach(
        &mut self,
        shared: &SessionCreated,
        asset: Asset,
    ) -> Result<(), ClientError> {
        if let Some(state) = &self.state {
            if state.session.session_id != shared.session_id
                || state.session.resume_token != shared.resume_token
                || !same_asset(&state.session.asset, &asset)
            {
                return Err(ClientError::SessionMismatch);
            }
        } else {
            self.state = Some(SavedState {
                version: 1,
                endpoint: self.api.endpoint().into(),
                session: SessionCreated {
                    asset,
                    ..shared.clone()
                },
                pending_proof: None,
                pending_payout: None,
            });
            self.save()?;
        }
        if self
            .state
            .as_ref()
            .is_some_and(|s| s.pending_proof.is_some())
        {
            return Err(ClientError::InvalidState);
        }
        self.status().await?;
        Ok(())
    }

    pub fn endpoint(&self) -> &str {
        self.api.endpoint()
    }

    pub fn asset(&self) -> Result<&Asset, ClientError> {
        Ok(&self.session()?.asset)
    }

    pub(crate) fn session(&self) -> Result<&SessionCreated, ClientError> {
        self.state
            .as_ref()
            .map(|s| &s.session)
            .ok_or(ClientError::NoSession)
    }

    fn save(&self) -> Result<(), ClientError> {
        self.store
            .save(self.state.as_ref().ok_or(ClientError::NoSession)?)
    }

    pub async fn prepare(
        &mut self,
        network: &str,
        recipient: Address,
    ) -> Result<Asset, ClientError> {
        self.prepare_asset(crate::FaucetAsset::Eqty, network, recipient)
            .await
    }

    pub async fn prepare_asset(
        &mut self,
        selection: crate::FaucetAsset,
        network: &str,
        recipient: Address,
    ) -> Result<Asset, ClientError> {
        if network != "base-sepolia" || recipient == Address::default() {
            return Err(ClientError::Configuration(
                "v1 requires Base Sepolia and a nonzero recipient",
            ));
        }
        if let Some(state) = &self.state {
            if state.session.recipient != recipient
                || state.session.asset.network != network
                || !selection.matches(&state.session.asset)
            {
                return Err(ClientError::SessionMismatch);
            }
            self.status().await?;
            return Ok(self.asset()?.clone());
        }
        let assets = retry(|| self.api.assets()).await?;
        let mut candidates = assets
            .into_iter()
            .filter(|a| a.network == network && selection.matches(a));
        let asset = candidates.next().ok_or(ClientError::Configuration(
            "service does not advertise this network",
        ))?;
        if candidates.next().is_some() {
            return Err(ClientError::InvalidResponse);
        }
        validate_asset(&asset)?;
        if !asset.available {
            return Err(ClientError::Remote {
                code: ErrorCode::CapacityExhausted,
                status: 503,
                retry_after: None,
            });
        }
        let session = self
            .api
            .create_session(&SessionRequest {
                asset_id: asset.id.clone(),
                recipient,
            })
            .await?;
        if session.session_id.is_nil()
            || session.resume_token.len() < 32
            || session.recipient != recipient
            || !same_asset(&session.asset, &asset)
        {
            return Err(ClientError::InvalidResponse);
        }
        validate_asset(&session.asset)?;
        self.state = Some(SavedState {
            version: 1,
            endpoint: self.api.endpoint().to_owned(),
            session,
            pending_proof: None,
            pending_payout: None,
        });
        self.save()?;
        Ok(self.asset()?.clone())
    }

    pub async fn status(&mut self) -> Result<SessionStatus, ClientError> {
        let session = self.session()?;
        let status = retry(|| self.api.status(session)).await?;
        if status.session_id != session.session_id
            || status.recipient != session.recipient
            || !same_asset(&status.asset, &session.asset)
        {
            return Err(ClientError::InvalidResponse);
        }
        validate_asset(&status.asset)?;
        validate_balance(&status.balance)?;
        for payout in &status.pending_payouts {
            if payout.session_id != session.session_id {
                return Err(ClientError::InvalidResponse);
            }
            validate_payout(payout)?;
        }
        self.balance = status.balance.clone();
        self.state
            .as_mut()
            .ok_or(ClientError::NoSession)?
            .session
            .asset = status.asset.clone();
        self.save()?;
        Ok(status)
    }

    async fn submit_pending(
        &mut self,
        emit: &mut impl FnMut(Event) -> Result<(), ClientError>,
    ) -> Result<(), ClientError> {
        let pending = self.state.as_ref().and_then(|s| s.pending_proof.clone());
        let Some(pending) = pending else {
            return Ok(());
        };
        let session = self.session()?;
        let response = retry(|| self.api.submit(session, &pending)).await;
        match response {
            Ok(accepted) => {
                if accepted.challenge_id != pending.proof.challenge_id
                    || accepted.nonce != pending.proof.nonce
                    || Some(accepted.credited)
                        != pending
                            .envelope
                            .challenge
                            .reward_for(session.asset.token)
                            .map(|r| r.0)
                {
                    return Err(ClientError::InvalidResponse);
                }
                validate_balance(&accepted.balance)?;
                self.balance = accepted.balance.clone();
                self.state
                    .as_mut()
                    .ok_or(ClientError::NoSession)?
                    .pending_proof = None;
                self.save()?;
                emit(Event::Credited {
                    credited: accepted.credited,
                    duplicate: accepted.duplicate,
                    balance: accepted.balance,
                })?;
            }
            Err(ClientError::Remote {
                code: ErrorCode::StaleChallenge,
                ..
            }) => {
                // The server must return an accepted duplicate even after expiry.
                // StaleChallenge therefore definitively means no credit for this proof.
                self.state
                    .as_mut()
                    .ok_or(ClientError::NoSession)?
                    .pending_proof = None;
                self.save()?;
            }
            Err(error) => return Err(error),
        }
        Ok(())
    }

    async fn reconcile_payout(
        &mut self,
        emit: &mut impl FnMut(Event) -> Result<(), ClientError>,
    ) -> Result<Option<Payout>, ClientError> {
        let Some(pending) = self.state.as_ref().and_then(|s| s.pending_payout.clone()) else {
            return Ok(None);
        };
        let session = self.session()?;
        let payout = if let Some(id) = pending.payout_id {
            retry(|| self.api.payout_status(session, id)).await?
        } else {
            match retry(|| self.api.payout(session, pending.amount, pending.key)).await {
                Ok(payout) => payout,
                Err(
                    error @ ClientError::Remote {
                        code: ErrorCode::InsufficientCredit | ErrorCode::InvalidRequest,
                        ..
                    },
                ) => {
                    // These responses definitively reject creation. Keep uncertain
                    // requests for recovery, but do not permanently lock rejected input.
                    self.state
                        .as_mut()
                        .ok_or(ClientError::NoSession)?
                        .pending_payout = None;
                    self.save()?;
                    return Err(error);
                }
                Err(error) => return Err(error),
            }
        };
        if payout.session_id != session.session_id
            || payout.amount != pending.amount
            || pending.payout_id.is_some_and(|id| id != payout.id)
        {
            return Err(ClientError::InvalidResponse);
        }
        validate_payout(&payout)?;
        if matches!(payout.state, PayoutState::Confirmed | PayoutState::Failed) {
            self.state
                .as_mut()
                .ok_or(ClientError::NoSession)?
                .pending_payout = None;
        } else {
            self.state
                .as_mut()
                .ok_or(ClientError::NoSession)?
                .pending_payout
                .as_mut()
                .ok_or(ClientError::InvalidState)?
                .payout_id = Some(payout.id);
        }
        self.save()?;
        emit(Event::Payout {
            payout: payout.clone(),
            explorer_links: self.explorer_links(&payout)?,
        })?;
        self.status().await?;
        if payout.state == PayoutState::Failed {
            return Err(ClientError::PayoutFailed);
        }
        Ok(Some(payout))
    }

    pub async fn payout(
        &mut self,
        amount: Option<Amount>,
        emit: &mut impl FnMut(Event) -> Result<(), ClientError>,
    ) -> Result<Payout, ClientError> {
        self.submit_pending(emit).await?;
        if let Some(existing) = self.reconcile_payout(emit).await? {
            return Ok(existing);
        }
        let status = self.status().await?;
        let amount = amount.unwrap_or(Amount(
            status.balance.available.0.min(status.asset.max_payout.0),
        ));
        if amount.0 < status.asset.min_payout.0
            || amount.0 > status.asset.max_payout.0
            || amount.0 > status.balance.available.0
        {
            return Err(ClientError::Remote {
                code: ErrorCode::InsufficientCredit,
                status: 409,
                retry_after: None,
            });
        }
        self.state
            .as_mut()
            .ok_or(ClientError::NoSession)?
            .pending_payout = Some(PendingPayout {
            key: Uuid::new_v4(),
            amount,
            payout_id: None,
        });
        self.save()?;
        self.reconcile_payout(emit)
            .await?
            .ok_or(ClientError::InvalidResponse)
    }

    /// Poll an existing payout within an explicit bound. Timeout/interruption returns
    /// its last known state, retaining the durable request for the next invocation.
    pub async fn track_payout(
        &mut self,
        initial: Payout,
        duration: Duration,
        cancel: CancellationToken,
        emit: &mut impl FnMut(Event) -> Result<(), ClientError>,
    ) -> Result<Payout, ClientError> {
        if duration.is_zero() || duration > Duration::from_secs(86400) {
            return Err(ClientError::Configuration(
                "payout wait must be positive and at most 24 hours",
            ));
        }
        validate_payout(&initial)?;
        if initial.session_id != self.session()?.session_id {
            return Err(ClientError::InvalidResponse);
        }
        if initial.state == PayoutState::Failed {
            return Err(ClientError::PayoutFailed);
        }
        let deadline = Instant::now() + duration;
        let mut latest = initial;
        while !matches!(latest.state, PayoutState::Confirmed | PayoutState::Failed) {
            let poll = async {
                tokio::time::sleep(Duration::from_secs(2)).await;
                self.reconcile_payout(emit).await
            };
            tokio::select! {
                biased;
                _ = cancel.cancelled() => break,
                _ = tokio::time::sleep_until(deadline) => break,
                result = poll => {
                    latest = result?.ok_or(ClientError::InvalidState)?;
                }
            }
        }
        Ok(latest)
    }

    pub fn explorer_links(&self, payout: &Payout) -> Result<Vec<String>, ClientError> {
        let base = &self.asset()?.explorer_transaction_url;
        Ok(payout
            .transaction_hashes
            .iter()
            .map(|hash| format!("{base}{hash}"))
            .collect())
    }

    async fn automatic_payout(
        &mut self,
        emit: &mut impl FnMut(Event) -> Result<(), ClientError>,
    ) -> Result<(), ClientError> {
        if self
            .state
            .as_ref()
            .is_some_and(|s| s.pending_payout.is_some())
        {
            self.reconcile_payout(emit).await?;
        } else if self
            .asset()?
            .auto_payout
            .is_some_and(|threshold| self.balance.available >= threshold)
        {
            self.payout(None, emit).await?;
        }
        Ok(())
    }

    pub async fn mine(
        &mut self,
        options: MiningOptions,
        cancel: CancellationToken,
        mut emit: impl FnMut(Event) -> Result<(), ClientError>,
    ) -> Result<MiningSummary, ClientError> {
        self.mine_impl(options, false, None, cancel, &mut emit)
            .await
    }

    pub(crate) async fn mine_impl(
        &mut self,
        mut options: MiningOptions,
        continuous: bool,
        mut companion: Option<&mut Self>,
        cancel: CancellationToken,
        mut emit: impl FnMut(Event) -> Result<(), ClientError>,
    ) -> Result<MiningSummary, ClientError> {
        if continuous && (options.until.is_some() || options.duration.is_some()) {
            return Err(ClientError::Configuration(
                "continuous conflicts with until and duration",
            ));
        }
        if !continuous && options.until.is_none() && options.duration.is_none() {
            options.until = Some(self.asset()?.min_payout);
        }
        options.validate()?;
        self.session()?;
        let start = Instant::now();
        let deadline = options.duration.map(|duration| start + duration);
        let mut baseline = None;
        let mut companion_baseline = None;
        emit(Event::Configured {
            asset: self.asset()?.clone(),
            recipient: self.session()?.recipient,
            threads: options.threads,
        })?;
        let reason = tokio::select! {
            biased;
            _ = cancel.cancelled() => StopReason::Interrupted,
            _ = async {
                if let Some(deadline) = deadline { tokio::time::sleep_until(deadline).await; }
                else { std::future::pending::<()>().await; }
            } => StopReason::Duration,
            result = self.run(&options, &cancel, &mut baseline, &mut companion, &mut companion_baseline, &mut emit) => result?,
        };
        let earned = self
            .balance
            .earned
            .0
            .checked_sub(baseline.unwrap_or(self.balance.earned).0)
            .ok_or(ClientError::InvalidResponse)?;
        let companion = if let Some(client) = companion {
            Some(CompanionSummary {
                asset: client.asset()?.clone(),
                earned_this_run: Amount(
                    client
                        .balance
                        .earned
                        .0
                        .checked_sub(companion_baseline.unwrap_or(client.balance.earned).0)
                        .ok_or(ClientError::InvalidResponse)?,
                ),
                balance: client.balance.clone(),
            })
        } else {
            None
        };
        let summary = MiningSummary {
            companion,
            reason,
            earned_this_run: Amount(earned),
            balance: self.balance.clone(),
        };
        emit(Event::Stopped {
            summary: summary.clone(),
        })?;
        Ok(summary)
    }

    async fn run(
        &mut self,
        options: &MiningOptions,
        cancel: &CancellationToken,
        baseline: &mut Option<Amount>,
        companion: &mut Option<&mut Self>,
        companion_baseline: &mut Option<Amount>,
        emit: &mut impl FnMut(Event) -> Result<(), ClientError>,
    ) -> Result<StopReason, ClientError> {
        self.submit_pending(emit).await?;
        self.reconcile_payout(emit).await?;
        self.status().await?;
        *baseline = Some(self.balance.earned);
        if let Some(other) = companion.as_deref_mut() {
            other.status().await?;
            *companion_baseline = Some(other.balance.earned);
            emit(Event::Companion {
                asset: other.asset()?.clone(),
            })?;
            let asset = other.asset()?.clone();
            other
                .reconcile_payout(&mut |event| {
                    emit(Event::AssetEvent {
                        asset: asset.clone(),
                        data: Box::new(event),
                    })
                })
                .await?;
        }
        loop {
            self.status().await?;
            if !self.asset()?.available {
                return Err(ClientError::Remote {
                    code: ErrorCode::CapacityExhausted,
                    status: 503,
                    retry_after: None,
                });
            }
            let session = self.session()?;
            let envelope = retry(|| self.api.challenge(session)).await?;
            validate_challenge(&envelope.challenge, session)?;
            if let Some(other) = companion.as_deref() {
                validate_challenge(&envelope.challenge, other.session()?)?;
                if envelope.challenge.protocol_version != 3
                    || envelope
                        .challenge
                        .native_reward
                        .as_ref()
                        .map(|r| r.asset_id.as_str())
                        != Some(self.asset()?.id.as_str())
                {
                    return Err(ClientError::InvalidResponse);
                }
            }
            let mut workers = Workers::new(&envelope.challenge, options.threads, cancel)?;
            for _ in 0..envelope.challenge.max_proofs {
                if unix_seconds()? >= envelope.challenge.expires_at {
                    break;
                }
                let proof = tokio::select! {
                    result = workers.receive() => result?,
                    _ = tokio::time::sleep(Duration::from_secs(envelope.challenge.expires_at.saturating_sub(unix_seconds()?))) => break,
                };
                self.state
                    .as_mut()
                    .ok_or(ClientError::NoSession)?
                    .pending_proof = Some(ProofRequest {
                    envelope: envelope.clone(),
                    proof,
                });
                self.save()?;
                self.submit_pending(emit).await?;
                self.automatic_payout(emit).await?;
                if let Some(other) = companion.as_deref_mut() {
                    let before = other.balance.earned;
                    other.status().await?;
                    let asset = other.asset()?.clone();
                    let delta = other
                        .balance
                        .earned
                        .0
                        .checked_sub(before.0)
                        .ok_or(ClientError::InvalidResponse)?;
                    if delta > 0 {
                        emit(Event::AssetEvent {
                            asset: asset.clone(),
                            data: Box::new(Event::Credited {
                                credited: Amount(delta),
                                duplicate: false,
                                balance: other.balance.clone(),
                            }),
                        })?;
                    }
                    other
                        .automatic_payout(&mut |event| {
                            emit(Event::AssetEvent {
                                asset: asset.clone(),
                                data: Box::new(event),
                            })
                        })
                        .await?;
                }
                let earned = self
                    .balance
                    .earned
                    .0
                    .checked_sub(baseline.ok_or(ClientError::InvalidState)?.0)
                    .ok_or(ClientError::InvalidResponse)?;
                if options.until.is_some_and(|target| earned >= target.0) {
                    return Ok(StopReason::Target);
                }
            }
        }
    }
}

async fn retry<T, F, Fut>(mut operation: F) -> Result<T, ClientError>
where
    F: FnMut() -> Fut,
    Fut: Future<Output = Result<T, ClientError>>,
{
    for attempt in 0..=3 {
        match operation().await {
            Ok(value) => return Ok(value),
            Err(error) => {
                let Some(delay) = error.retry_delay(attempt) else {
                    return Err(error);
                };
                if attempt == 3 {
                    return Err(error);
                }
                tokio::time::sleep(delay).await;
            }
        }
    }
    unreachable!("retry loop always returns")
}

fn validate_asset(asset: &Asset) -> Result<(), ClientError> {
    let explorer = reqwest::Url::parse(&asset.explorer_transaction_url)
        .map_err(|_| ClientError::InvalidResponse)?;
    if explorer.scheme() != "https"
        || explorer.host_str().is_none()
        || !explorer.username().is_empty()
        || explorer.password().is_some()
        || explorer.query().is_some()
        || explorer.fragment().is_some()
        || !asset.explorer_transaction_url.ends_with('/')
    {
        return Err(ClientError::InvalidResponse);
    }
    if asset.id.is_empty()
        || asset.id.len() > 128
        || asset.network != "base-sepolia"
        || asset.chain_id != 84532
        || asset.token == Some(Address::default())
        || (asset.token.is_none() && (asset.symbol != "ETH" || asset.decimals != 18))
        || asset.decimals > 38
        || asset.reward.0 == 0
        || asset.symbol.is_empty()
        || asset.symbol.len() > 16
        || !asset
            .symbol
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_')
        || !(2..=MAX_DIFFICULTY).contains(&asset.difficulty.0)
        || asset.policy_version == 0
        || asset.min_payout.0 == 0
        || asset.max_payout < asset.min_payout
        || asset
            .auto_payout
            .is_some_and(|v| v < asset.min_payout || v > asset.max_payout)
    {
        return Err(ClientError::InvalidResponse);
    }
    Ok(())
}

fn same_asset(a: &Asset, b: &Asset) -> bool {
    a.id == b.id
        && a.network == b.network
        && a.chain_id == b.chain_id
        && a.token == b.token
        && a.decimals == b.decimals
        && a.symbol == b.symbol
}

fn validate_balance(balance: &Balance) -> Result<(), ClientError> {
    if balance
        .available
        .0
        .checked_add(balance.reserved.0)
        .and_then(|v| v.checked_add(balance.paid.0))
        != Some(balance.earned.0)
    {
        return Err(ClientError::InvalidResponse);
    }
    Ok(())
}

fn validate_payout(payout: &Payout) -> Result<(), ClientError> {
    if payout.id.is_nil() || payout.amount.0 == 0 || payout.required_confirmations == 0 {
        return Err(ClientError::InvalidResponse);
    }
    if payout.state == PayoutState::Confirmed
        && (payout.transaction_hashes.is_empty()
            || payout.confirmations < payout.required_confirmations
            || payout.error.is_some())
    {
        return Err(ClientError::InvalidResponse);
    }
    Ok(())
}

fn validate_challenge(challenge: &Challenge, session: &SessionCreated) -> Result<(), ClientError> {
    challenge.validate()?;
    let asset = &session.asset;
    let now = unix_seconds()?;
    if challenge.session_id != session.session_id
        || challenge.chain_id != asset.chain_id
        || challenge.reward_for(asset.token) != Some((asset.reward, asset.policy_version))
        || challenge.recipient != session.recipient
        || challenge.difficulty != asset.difficulty
        || challenge.expires_at <= now
        || challenge.issued_at > now.saturating_add(30)
    {
        return Err(ClientError::InvalidResponse);
    }
    Ok(())
}

fn unix_seconds() -> Result<u64, ClientError> {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .map_err(|_| ClientError::Configuration("system clock predates the Unix epoch"))
}

struct Workers {
    cancel: CancellationToken,
    receiver: Option<mpsc::Receiver<Result<Proof, eqty_faucet_pow::PowError>>>,
    handles: Vec<JoinHandle<()>>,
}

impl Workers {
    fn new(
        challenge: &Challenge,
        count: usize,
        parent: &CancellationToken,
    ) -> Result<Self, ClientError> {
        let cancel = parent.child_token();
        let (sender, receiver) = mpsc::channel(count * 2);
        let mut workers = Self {
            cancel,
            receiver: Some(receiver),
            handles: vec![],
        };
        for worker in 0..count {
            let challenge = challenge.clone();
            let sender = sender.clone();
            let cancel = workers.cancel.clone();
            workers.handles.push(
                std::thread::Builder::new()
                    .name(format!("eqty-pow-{worker}"))
                    .spawn(move || {
                        let mut solver = match Solver::new(&challenge, Mode::Compiled) {
                            Ok(solver) => solver,
                            Err(error) => {
                                let _ = sender.blocking_send(Err(error));
                                return;
                            }
                        };
                        let mut nonce = worker as u64;
                        while !cancel.is_cancelled() {
                            if let Some(proof) = solver.attempt(nonce)
                                && sender.blocking_send(Ok(proof)).is_err()
                            {
                                return;
                            }
                            let Some(next) = nonce.checked_add(count as u64) else {
                                return;
                            };
                            nonce = next;
                        }
                    })?,
            );
        }
        Ok(workers)
    }

    async fn receive(&mut self) -> Result<Proof, ClientError> {
        self.receiver
            .as_mut()
            .ok_or(ClientError::Worker)?
            .recv()
            .await
            .ok_or(ClientError::Worker)?
            .map_err(ClientError::Pow)
    }
}

impl Drop for Workers {
    fn drop(&mut self) {
        self.cancel.cancel();
        self.receiver.take();
        for handle in self.handles.drain(..) {
            let _ = handle.join();
        }
    }
}
