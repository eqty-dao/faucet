//! RPC-driven payout reconciliation. Persisted raw transactions are the only broadcast source.
use crate::{
    Error, Result, Service,
    payout_store::{Attempt, Job, Observation, Preparation, Settlement},
    payouts::{Erc20, GasPriceOracle, PayoutPolicy, Signer, eth_address, transfer_data},
    rpc::{Receipt, Rpc, bytes, quantity, unavailable, word},
};
use alloy::{
    primitives::{U256, keccak256},
    sol_types::SolCall,
};
use eqty_faucet_protocol::{Address, Amount, Hash32, PayoutState};
use serde_json::json;
use std::{sync::Arc, time::Duration};
use uuid::Uuid;

const ORACLE: Address = Address([
    0x42, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0x0f,
]);

#[derive(Clone)]
pub struct Worker {
    service: Service,
    rpc: Rpc,
    signer: Arc<Signer>,
    policy: PayoutPolicy,
}
struct Head {
    latest: u64,
    finalized: u64,
    base_fee: u128,
}
fn number(value: U256) -> Result<u128> {
    value.try_into().map_err(|_| unavailable())
}
fn terminal(state: PayoutState) -> bool {
    matches!(state, PayoutState::Confirmed | PayoutState::Failed)
}

impl Worker {
    pub async fn new(
        service: Service,
        rpc: Rpc,
        signer: Signer,
        policy: PayoutPolicy,
    ) -> Result<Self> {
        if signer.address() != policy.signer {
            return Err(Error::configuration());
        }
        service.configure_payouts(&policy).await?;
        Ok(Self {
            service,
            rpc,
            signer: Arc::new(signer),
            policy,
        })
    }

    pub async fn run(self) {
        let mut interval = tokio::time::interval(Duration::from_secs(
            self.policy.poll_interval_seconds.into(),
        ));
        interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        loop {
            interval.tick().await;
            if self.tick().await.is_err() {
                eprintln!(
                    "Payout RPC or accounting temporarily unavailable; reservations retained"
                );
            }
        }
    }

    async fn fault<T>(&self, reason: &'static str) -> Result<T> {
        self.service.payout_fault(reason).await?;
        Err(Error::configuration())
    }

    async fn identity(&self, block: u64) -> Result<()> {
        if self.rpc.chain().await? != self.policy.chain_id {
            return self.fault("rpc_chain_mismatch").await;
        }
        let Some(token) = self.policy.token else {
            return Ok(());
        };
        let code = self.rpc.code(token, block).await?;
        if Hash32(keccak256(&code).into()) != self.policy.code_hash {
            return self.fault("token_code_mismatch").await;
        }
        let symbol = Erc20::symbolCall::abi_decode_returns_validate(
            &self
                .rpc
                .eth_call(token, &Erc20::symbolCall {}.abi_encode(), block)
                .await?,
        )
        .map_err(|_| unavailable())?;
        let decimals = Erc20::decimalsCall::abi_decode_returns_validate(
            &self
                .rpc
                .eth_call(token, &Erc20::decimalsCall {}.abi_encode(), block)
                .await?,
        )
        .map_err(|_| unavailable())?;
        if symbol != self.service.policy().asset.symbol
            || decimals != self.service.policy().asset.decimals
        {
            return self.fault("token_metadata_mismatch").await;
        }
        Ok(())
    }

    async fn observe(&self) -> Result<Head> {
        let (previous, now) = self.service.observation_start().await?;
        let latest = self.rpc.block("latest").await?;
        let height = word(&latest.number)?;
        let timestamp = word(&latest.timestamp)?;
        if timestamp > now as u64 + 15
            || (now as u64).saturating_sub(timestamp) > self.policy.max_head_age_seconds.into()
        {
            return Err(unavailable());
        }
        let finalized = self.rpc.block("finalized").await?;
        let block = word(&finalized.number)?;
        if block > height || block < previous.number {
            return Err(unavailable());
        }
        if let Some(expected) = previous.hash
            && self
                .rpc
                .block(&format!("0x{:x}", previous.number))
                .await?
                .hash
                != expected
        {
            return self.fault("finalized_anchor_changed").await;
        }
        self.identity(block).await?;
        let native = self.rpc.balance(self.policy.signer, block).await?;
        let tokens = if let Some(token) = self.policy.token {
            Erc20::balanceOfCall::abi_decode_returns_validate(
                &self
                    .rpc
                    .eth_call(
                        token,
                        &Erc20::balanceOfCall {
                            account: eth_address(self.policy.signer),
                        }
                        .abi_encode(),
                        block,
                    )
                    .await?,
            )
            .map_err(|_| unavailable())?
        } else {
            U256::from(native.0)
        };
        if self.rpc.block(&format!("0x{block:x}")).await?.hash != finalized.hash {
            return Err(unavailable());
        }
        self.service
            .apply_observation(
                &self.policy,
                Observation {
                    previous,
                    number: block,
                    hash: finalized.hash,
                    observed_at: now,
                    tokens: Amount(number(tokens)?),
                    native,
                },
            )
            .await?;
        Ok(Head {
            latest: height,
            finalized: block,
            base_fee: quantity(latest.base_fee_per_gas.as_deref().ok_or_else(unavailable)?)?,
        })
    }

    pub async fn tick(&self) -> Result<()> {
        let head = match self.observe().await {
            Ok(head) => head,
            Err(error) => {
                self.service.inventory_unhealthy().await?;
                return Err(error);
            }
        };
        let mut failure = None;
        for id in self.service.poll_jobs().await? {
            if let Err(error) = self.process(id, &head).await {
                self.service.inventory_unhealthy().await?;
                failure = Some(error);
            }
        }
        if let Some(error) = failure {
            return Err(error);
        }
        Ok(())
    }

    async fn oracle_fee<C: SolCall<Return = U256>>(&self, call: C, block: u64) -> Result<u128> {
        number(
            C::abi_decode_returns_validate(
                &self.rpc.eth_call(ORACLE, &call.abi_encode(), block).await?,
            )
            .map_err(|_| unavailable())?,
        )
    }

    async fn affordable(
        &self,
        job: &Job,
        nonce: u64,
        fee: u128,
        priority: u128,
        head: &Head,
    ) -> Result<()> {
        let sample = self.signer.sign(
            &self.policy,
            job.recipient,
            job.payout.amount,
            nonce,
            fee,
            priority,
        )?;
        let l1 = self
            .oracle_fee(
                GasPriceOracle::getL1FeeCall {
                    transactionBytes: sample.raw.clone().into(),
                },
                head.latest,
            )
            .await?;
        let upper = self
            .oracle_fee(
                GasPriceOracle::getL1FeeUpperBoundCall {
                    transactionSize: U256::from(sample.raw.len()),
                },
                head.latest,
            )
            .await?;
        let operator = self
            .oracle_fee(
                GasPriceOracle::getOperatorFeeCall {
                    gasUsed: U256::from(self.policy.max_gas),
                },
                head.latest,
            )
            .await?;
        // Execution is capped in the signed envelope. L1/operator estimates have a separate margin, not a hard network cap.
        let required = self
            .policy
            .max_fee_per_gas
            .0
            .checked_mul(self.policy.max_gas.into())
            .and_then(|v| {
                l1.max(upper)
                    .checked_add(operator)
                    .and_then(|extra| extra.checked_mul(2))
                    .and_then(|extra| v.checked_add(extra))
            })
            .ok_or_else(unavailable)?;
        if required > job.native_reserved.0 {
            return Err(unavailable());
        }
        // A native recipient can revert or change code after simulation. Send the bounded
        // envelope and settle its real receipt instead of blocking every job on preflight.
        if self.policy.token.is_none() {
            return Ok(());
        }
        let input = transfer_data(job.recipient, job.payout.amount);
        let transaction = if let Some(token) = self.policy.token {
            json!({"from":self.policy.signer,"to":token,"data":format!("0x{}",hex::encode(input))})
        } else {
            json!({"from":self.policy.signer,"to":job.recipient,"value":format!("0x{:x}",job.payout.amount.0),"data":"0x"})
        };
        let result = bytes(
            &self
                .rpc
                .call::<String>(
                    "eth_call",
                    json!([transaction, format!("0x{:x}", head.latest)]),
                )
                .await?,
        )?;
        if self.policy.token.is_some()
            && !Erc20::transferCall::abi_decode_returns_validate(&result)
                .map_err(|_| unavailable())?
        {
            return self.fault("token_transfer_returned_false").await;
        }
        let gas = quantity(
            &self
                .rpc
                .call::<String>("eth_estimateGas", json!([transaction]))
                .await?,
        )?;
        if gas > self.policy.max_gas as u128 {
            return Err(unavailable());
        }
        Ok(())
    }

    async fn process(&self, id: Uuid, head: &Head) -> Result<()> {
        let job = self.service.job(id).await?;
        if terminal(job.payout.state) {
            return Ok(());
        }
        let attempts = self.service.attempts(id).await?;
        for attempt in &attempts {
            if let Some(receipt) = self.rpc.receipt(attempt.hash).await?
                && self.receipt(&job, attempt, &receipt, head).await?
            {
                return Ok(());
            }
        }
        let latest = self.rpc.nonce(self.policy.signer, "latest").await?;
        let pending = self.rpc.nonce(self.policy.signer, "pending").await?;
        if job.nonce.is_some_and(|nonce| latest > nonce) {
            // No known canonical receipt explained the consumed nonce. Never release or pay at a new nonce.
            self.service
                .reconcile_payment(id, 0, Some("unexplained_nonce_consumption"))
                .await?;
            return self.fault("unexplained_nonce_consumption").await;
        }
        if attempts.is_empty() {
            let priority = if self.policy.max_priority_fee_per_gas.0 == 0 {
                0
            } else {
                (self.policy.max_priority_fee_per_gas.0 / 4).max(1)
            };
            let fee = head
                .base_fee
                .checked_mul(2)
                .and_then(|v| v.checked_add(priority))
                .ok_or_else(unavailable)?;
            if fee > self.policy.max_fee_per_gas.0 {
                return Err(unavailable());
            }
            self.affordable(&job, latest, fee, priority, head).await?;
            self.identity(head.latest).await?;
            self.service
                .prepare_payment(
                    id,
                    &self.policy,
                    &self.signer,
                    Preparation {
                        latest,
                        pending,
                        fee,
                        priority,
                        replacing: None,
                    },
                )
                .await?;
        } else if let Some(last) = attempts.last() {
            let (_, now) = self.service.observation_start().await?;
            if now - last.created_at >= i64::from(self.policy.replacement_delay_seconds)
                && last.sequence < (self.policy.max_replacements as i32)
            {
                let bump = |v: u128| {
                    v.checked_add(v / 8)
                        .and_then(|v| v.checked_add(1))
                        .ok_or_else(unavailable)
                };
                let priority = bump(last.priority)?;
                let fee = bump(last.fee)?.max(
                    head.base_fee
                        .checked_mul(2)
                        .and_then(|v| v.checked_add(priority))
                        .ok_or_else(unavailable)?,
                );
                if fee <= self.policy.max_fee_per_gas.0
                    && priority <= self.policy.max_priority_fee_per_gas.0
                {
                    self.affordable(
                        &job,
                        job.nonce.ok_or_else(unavailable)?,
                        fee,
                        priority,
                        head,
                    )
                    .await?;
                    self.identity(head.latest).await?;
                    self.service
                        .prepare_payment(
                            id,
                            &self.policy,
                            &self.signer,
                            Preparation {
                                latest,
                                pending,
                                fee,
                                priority,
                                replacing: Some(last.hash),
                            },
                        )
                        .await?;
                }
            }
        }
        let attempts = self.service.attempts(id).await?;
        if let Some(attempt) = attempts.last() {
            self.identity(head.latest).await?;
            if self
                .service
                .admit_broadcast(id, attempt.id, &self.policy)
                .await?
            {
                match self.rpc.broadcast(&attempt.raw).await {
                    Ok(hash) if hash != attempt.hash => {
                        return self.fault("rpc_transaction_hash_mismatch").await;
                    }
                    Ok(_) => {}
                    Err(_) => {
                        self.service
                            .reconcile_payment(id, 0, Some("broadcast_outcome_unknown"))
                            .await?
                    }
                }
            }
        }
        Ok(())
    }

    /// Returns true while a canonical known receipt exists, even before finality.
    async fn receipt(
        &self,
        job: &Job,
        attempt: &Attempt,
        receipt: &Receipt,
        head: &Head,
    ) -> Result<bool> {
        let block = word(&receipt.block_number)?;
        if receipt.transaction_hash != attempt.hash
            || receipt.from != self.policy.signer
            || receipt.to != Some(self.policy.token.unwrap_or(job.recipient))
        {
            return self.fault("receipt_identity_mismatch").await;
        }
        if block > head.latest
            || self.rpc.block(&format!("0x{block:x}")).await?.hash != receipt.block_hash
        {
            self.service
                .reconcile_payment(job.payout.id, 0, Some("receipt_reorged"))
                .await?;
            return Ok(false);
        }
        let confirmations = head.latest - block + 1;
        self.service
            .reconcile_payment(job.payout.id, confirmations, None)
            .await?;
        if block > head.finalized || confirmations < job.payout.required_confirmations {
            return Ok(true);
        }
        let status = word(&receipt.status)?;
        if status > 1 {
            return self.fault("invalid_receipt_status").await;
        }
        if status == 1
            && self.policy.token.is_some()
            && !valid_transfer(
                receipt,
                self.policy.token.ok_or_else(unavailable)?,
                self.policy.signer,
                job.recipient,
                job.payout.amount,
            )?
        {
            self.service
                .reconcile_payment(
                    job.payout.id,
                    confirmations,
                    Some("missing_expected_transfer"),
                )
                .await?;
            return self.fault("missing_expected_transfer").await;
        }
        if self.policy.token.is_none() {
            let transaction: Option<crate::rpc::Transaction> = self
                .rpc
                .call("eth_getTransactionByHash", json!([attempt.hash]))
                .await?;
            let Some(transaction) = transaction else {
                return Err(unavailable());
            };
            if transaction.hash != attempt.hash
                || transaction.from != self.policy.signer
                || transaction.to != Some(job.recipient)
                || quantity(&transaction.value)? != job.payout.amount.0
                || Some(word(&transaction.nonce)?) != job.nonce
                || !bytes(&transaction.input)?.is_empty()
                || transaction.block_hash != Some(receipt.block_hash)
            {
                return self.fault("native_transaction_mismatch").await;
            }
        }
        let gas = quantity(&receipt.gas_used)?;
        let price = quantity(&receipt.effective_gas_price)?;
        if gas > self.policy.max_gas.into() || price > attempt.fee {
            return self.fault("receipt_fee_mismatch").await;
        }
        let l1 = quantity(receipt.l1_fee.as_deref().ok_or_else(unavailable)?)?;
        let operator = self
            .oracle_fee(
                GasPriceOracle::getOperatorFeeCall {
                    gasUsed: U256::from(gas),
                },
                block,
            )
            .await?;
        let native = gas
            .checked_mul(price)
            .and_then(|v| v.checked_add(l1))
            .and_then(|v| v.checked_add(operator))
            .ok_or_else(unavailable)?;
        // A second canonical lookup closes the observation-to-settlement gap as far as a trusted RPC allows.
        if self.rpc.block(&format!("0x{block:x}")).await?.hash != receipt.block_hash {
            return Ok(false);
        }
        self.service
            .settle_payment(
                job.payout.id,
                Settlement {
                    hash: attempt.hash,
                    block,
                    block_hash: receipt.block_hash,
                    success: status == 1,
                    native_spent: Amount(native),
                    confirmations,
                },
            )
            .await?;
        Ok(true)
    }
}

fn valid_transfer(
    receipt: &Receipt,
    token: Address,
    sender: Address,
    recipient: Address,
    amount: Amount,
) -> Result<bool> {
    let signature = Hash32(keccak256(b"Transfer(address,address,uint256)").into());
    let topic = |address: Address| {
        let mut data = [0u8; 32];
        data[12..].copy_from_slice(&address.0);
        Hash32(data)
    };
    let expected = U256::from(amount.0).to_be_bytes::<32>();
    let mut matched = 0;
    for log in &receipt.logs {
        if log.address == token
            && log.topics == [signature, topic(sender), topic(recipient)]
            && bytes(&log.data)? == expected
        {
            matched += 1;
        }
    }
    Ok(matched == 1)
}
