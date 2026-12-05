//! Durable payout policy and standard Ethereum signing. RPC uncertainty never spends credit twice.
use crate::{Error, Result};
use alloy::{
    consensus::{SignableTransaction, TxEip1559, TxEnvelope},
    eips::eip2718::Encodable2718,
    network::TxSignerSync,
    primitives::{Address as EthAddress, Bytes, TxKind, U256, keccak256},
    signers::local::PrivateKeySigner,
    sol,
    sol_types::SolCall,
};
use eqty_faucet_protocol::{Address, Amount, Hash32};
use serde::{Deserialize, Serialize};
use std::path::Path;

sol! {
    interface Erc20 {
        function symbol() external view returns (string);
        function decimals() external view returns (uint8);
        function balanceOf(address account) external view returns (uint256);
        function transfer(address to, uint256 amount) external returns (bool);
    }
    interface GasPriceOracle {
        function getL1Fee(bytes transactionBytes) external view returns (uint256);
        function getL1FeeUpperBound(uint256 transactionSize) external view returns (uint256);
        function getOperatorFee(uint256 gasUsed) external view returns (uint256);
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PayoutPolicy {
    pub version: u32,
    pub chain_id: u64,
    /// None identifies the native currency; Some identifies an ERC20 contract.
    pub token: Option<Address>,
    pub code_hash: Hash32,
    pub signer: Address,
    pub required_confirmations: u64,
    pub max_gas: u64,
    pub max_fee_per_gas: Amount,
    pub max_priority_fee_per_gas: Amount,
    pub native_reserve_per_job: Amount,
    pub native_daily_allocation_limit: Amount,
    pub min_native_balance: Amount,
    pub payout_daily_allocation_limit: Amount,
    pub max_pending_jobs: u32,
    pub max_broadcast_attempts: u32,
    pub max_replacements: u32,
    pub broadcast_interval_seconds: u32,
    pub replacement_delay_seconds: u32,
    pub poll_interval_seconds: u32,
    pub max_head_age_seconds: u32,
}

impl PayoutPolicy {
    pub fn validate(&self) -> Result<()> {
        let execution = self
            .max_fee_per_gas
            .0
            .checked_mul(self.max_gas.into())
            .ok_or_else(Error::configuration)?;
        if self.version == 0
            || self.chain_id != 84532
            || self.token == Some(Address::default())
            || self.signer == Address::default()
            || (self.token.is_some() && self.code_hash == Hash32::default())
            || (self.token.is_none() && self.code_hash != Hash32::default())
            || !(1..=1_000_000).contains(&self.required_confirmations)
            || !(21000..=1_000_000).contains(&self.max_gas)
            || self.max_fee_per_gas.0 == 0
            || self.max_priority_fee_per_gas > self.max_fee_per_gas
            || execution >= self.native_reserve_per_job.0
            || self.native_reserve_per_job > self.native_daily_allocation_limit
            || self
                .native_reserve_per_job
                .0
                .checked_add(self.min_native_balance.0)
                .is_none()
            || self.payout_daily_allocation_limit.0 == 0
            || !(1..=1024).contains(&self.max_pending_jobs)
            || !(1..=100).contains(&self.max_broadcast_attempts)
            || self.max_replacements > 8
            || !(1..=3600).contains(&self.broadcast_interval_seconds)
            || self.replacement_delay_seconds < self.broadcast_interval_seconds
            || self.replacement_delay_seconds > 86400
            || !(1..=60).contains(&self.poll_interval_seconds)
            || !(1..=600).contains(&self.max_head_age_seconds)
        {
            return Err(Error::configuration());
        }
        Ok(())
    }
}

/// No Debug implementation: this object contains a private signing credential.
pub struct Signer {
    key: PrivateKeySigner,
    address: Address,
}

impl Signer {
    #[cfg(unix)]
    pub fn load(path: &Path, expected: Address) -> Result<Self> {
        use std::{
            fs::OpenOptions,
            io::Read,
            os::unix::fs::{MetadataExt, OpenOptionsExt},
        };
        let mut file = OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_NOFOLLOW)
            .open(path)
            .map_err(|_| Error::configuration())?;
        let info = file.metadata().map_err(|_| Error::configuration())?;
        // SAFETY: geteuid has no preconditions or arguments.
        let uid = unsafe { libc::geteuid() };
        if !info.is_file()
            || info.uid() != uid
            || info.mode() & 0o077 != 0
            || info.nlink() != 1
            || info.len() > 128
        {
            return Err(Error::configuration());
        }
        let mut secret = zeroize::Zeroizing::new(String::new());
        file.read_to_string(&mut secret)
            .map_err(|_| Error::configuration())?;
        let key: PrivateKeySigner = secret.trim().parse().map_err(|_| Error::configuration())?;
        let address = Address(
            key.address()
                .as_slice()
                .try_into()
                .map_err(|_| Error::configuration())?,
        );
        if address != expected {
            return Err(Error::configuration());
        }
        Ok(Self { key, address })
    }

    #[cfg(not(unix))]
    pub fn load(_path: &Path, _expected: Address) -> Result<Self> {
        Err(Error::configuration())
    }

    pub fn address(&self) -> Address {
        self.address
    }

    pub(crate) fn sign(
        &self,
        policy: &PayoutPolicy,
        recipient: Address,
        amount: Amount,
        nonce: u64,
        fee: u128,
        priority: u128,
    ) -> Result<SignedPayment> {
        policy.validate()?;
        if self.address != policy.signer
            || fee > policy.max_fee_per_gas.0
            || priority > policy.max_priority_fee_per_gas.0
            || priority > fee
            || amount.0 == 0
        {
            return Err(Error::configuration());
        }
        let mut tx = TxEip1559 {
            chain_id: policy.chain_id,
            nonce,
            gas_limit: policy.max_gas,
            max_fee_per_gas: fee,
            max_priority_fee_per_gas: priority,
            to: TxKind::Call(eth_address(policy.token.unwrap_or(recipient))),
            value: if policy.token.is_none() {
                U256::from(amount.0)
            } else {
                U256::ZERO
            },
            access_list: Default::default(),
            input: if policy.token.is_none() {
                Bytes::new()
            } else {
                Bytes::from(transfer_data(recipient, amount))
            },
        };
        let signature = self
            .key
            .sign_transaction_sync(&mut tx)
            .map_err(|_| Error::configuration())?;
        let envelope: TxEnvelope = tx.into_signed(signature).into();
        let raw = envelope.encoded_2718();
        let hash = Hash32(keccak256(&raw).into());
        Ok(SignedPayment {
            raw,
            hash,
            nonce,
            fee,
            priority,
        })
    }
}

pub(crate) struct SignedPayment {
    pub raw: Vec<u8>,
    pub hash: Hash32,
    pub nonce: u64,
    pub fee: u128,
    pub priority: u128,
}

pub(crate) fn eth_address(value: Address) -> EthAddress {
    EthAddress::from_slice(&value.0)
}
pub(crate) fn transfer_data(recipient: Address, amount: Amount) -> Vec<u8> {
    Erc20::transferCall {
        to: eth_address(recipient),
        amount: U256::from(amount.0),
    }
    .abi_encode()
}
