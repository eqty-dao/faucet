//! Version 1 wire types and canonical PoW inputs. All monetary values are base units.

use serde::{Deserialize, Deserializer, Serialize, Serializer, de};
use sha2::{Digest, Sha256};
use std::{fmt, str::FromStr};
use thiserror::Error;
use uuid::Uuid;

pub const API_VERSION: u32 = 1;
pub const DEFAULT_ENDPOINT: &str = "https://faucet.eqty.me/api/v1";
pub const ALGORITHM: &str = "hashwx-v1";
pub const NONCES_PER_SEED: u64 = 463;
pub const MAX_DIFFICULTY: u64 = 1 << 48;
pub const CONFORMANCE_VECTORS: &str = include_str!("../vectors/pow-v1.json");

#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum ProtocolError {
    #[error("expected a canonical unsigned decimal integer")]
    InvalidInteger,
    #[error("amount is out of range or has too many decimal places")]
    InvalidAmount,
    #[error("expected {0} bytes of hexadecimal data")]
    InvalidHex(usize),
    #[error("unsupported protocol or PoW algorithm")]
    UnsupportedVersion,
    #[error("invalid challenge policy")]
    InvalidChallenge,
}

fn canonical_integer(s: &str) -> bool {
    !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit()) && (s == "0" || !s.starts_with('0'))
}

macro_rules! decimal_type {
    ($name:ident, $inner:ty) => {
        #[derive(Clone, Copy, Default, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
        pub struct $name(pub $inner);

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                self.0.fmt(f)
            }
        }

        impl FromStr for $name {
            type Err = ProtocolError;
            fn from_str(s: &str) -> Result<Self, Self::Err> {
                if !canonical_integer(s) {
                    return Err(ProtocolError::InvalidInteger);
                }
                s.parse()
                    .map(Self)
                    .map_err(|_| ProtocolError::InvalidInteger)
            }
        }

        impl Serialize for $name {
            fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
                serializer.serialize_str(&self.to_string())
            }
        }

        impl<'de> Deserialize<'de> for $name {
            fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
                String::deserialize(deserializer)?
                    .parse()
                    .map_err(de::Error::custom)
            }
        }
    };
}

decimal_type!(Amount, u128);
decimal_type!(Word, u64);

impl Amount {
    pub fn parse_tokens(input: &str, decimals: u8) -> Result<Self, ProtocolError> {
        let scale = 10u128
            .checked_pow(decimals.into())
            .ok_or(ProtocolError::InvalidAmount)?;
        let (whole, fraction) = input.split_once('.').unwrap_or((input, ""));
        if !canonical_integer(whole)
            || (input.contains('.') && fraction.is_empty())
            || fraction.len() > usize::from(decimals)
            || !fraction.bytes().all(|b| b.is_ascii_digit())
        {
            return Err(ProtocolError::InvalidAmount);
        }
        let whole: u128 = whole.parse().map_err(|_| ProtocolError::InvalidAmount)?;
        let fraction_value: u128 = if fraction.is_empty() {
            0
        } else {
            fraction.parse().map_err(|_| ProtocolError::InvalidAmount)?
        };
        let fraction_scale = 10u128
            .checked_pow(u32::from(decimals) - fraction.len() as u32)
            .ok_or(ProtocolError::InvalidAmount)?;
        whole
            .checked_mul(scale)
            .and_then(|v| {
                fraction_value
                    .checked_mul(fraction_scale)
                    .and_then(|f| v.checked_add(f))
            })
            .map(Self)
            .ok_or(ProtocolError::InvalidAmount)
    }

    pub fn format_tokens(self, decimals: u8) -> Result<String, ProtocolError> {
        let scale = 10u128
            .checked_pow(decimals.into())
            .ok_or(ProtocolError::InvalidAmount)?;
        if decimals == 0 {
            return Ok(self.to_string());
        }
        let whole = self.0 / scale;
        let fraction = format!("{:0width$}", self.0 % scale, width = decimals.into());
        let fraction = fraction.trim_end_matches('0');
        Ok(if fraction.is_empty() {
            whole.to_string()
        } else {
            format!("{whole}.{fraction}")
        })
    }
}

macro_rules! hex_type {
    ($name:ident, $size:expr) => {
        #[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
        pub struct $name(pub [u8; $size]);
        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                write!(f, "0x{}", hex::encode(self.0))
            }
        }
        impl FromStr for $name {
            type Err = ProtocolError;
            fn from_str(s: &str) -> Result<Self, Self::Err> {
                let bytes = s
                    .strip_prefix("0x")
                    .ok_or(ProtocolError::InvalidHex($size))?;
                if bytes.len() != $size * 2 {
                    return Err(ProtocolError::InvalidHex($size));
                }
                let mut out = [0; $size];
                hex::decode_to_slice(bytes, &mut out)
                    .map_err(|_| ProtocolError::InvalidHex($size))?;
                Ok(Self(out))
            }
        }
        impl Serialize for $name {
            fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
                serializer.serialize_str(&self.to_string())
            }
        }
        impl<'de> Deserialize<'de> for $name {
            fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
                String::deserialize(deserializer)?
                    .parse()
                    .map_err(de::Error::custom)
            }
        }
    };
}

hex_type!(Address, 20);
hex_type!(Hash32, 32);

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NativeReward {
    pub asset_id: String,
    pub policy_version: u32,
    pub reward: Amount,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Challenge {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub native_reward: Option<NativeReward>,
    pub protocol_version: u32,
    pub algorithm: String,
    pub policy_version: u32,
    pub session_id: Uuid,
    pub challenge_id: Uuid,
    pub seed: Hash32,
    pub chain_id: u64,
    /// None identifies the native currency; Some identifies an ERC20 contract.
    pub token: Option<Address>,
    pub recipient: Address,
    pub reward: Amount,
    pub difficulty: Word,
    pub nonces_per_seed: u32,
    pub max_proofs: u32,
    pub issued_at: u64,
    pub expires_at: u64,
}

impl Challenge {
    pub fn reward_for(&self, token: Option<Address>) -> Option<(Amount, u32)> {
        if self.token == token {
            Some((self.reward, self.policy_version))
        } else if token.is_none() {
            self.native_reward
                .as_ref()
                .map(|r| (r.reward, r.policy_version))
        } else {
            None
        }
    }

    pub fn validate(&self) -> Result<(), ProtocolError> {
        if self.protocol_version
            != if self.native_reward.is_some() {
                3
            } else if self.token.is_some() {
                API_VERSION
            } else {
                2
            }
            || self.algorithm != ALGORITHM
        {
            return Err(ProtocolError::UnsupportedVersion);
        }
        if let Some(native) = &self.native_reward
            && (self.token.is_none()
                || self.chain_id != 84532
                || native.reward.0 == 0
                || native.policy_version == 0
                || native.asset_id.is_empty()
                || native.asset_id.len() > 80
                || !native
                    .asset_id
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_'))
        {
            return Err(ProtocolError::InvalidChallenge);
        }
        if !(2..=MAX_DIFFICULTY).contains(&self.difficulty.0)
            || self.nonces_per_seed != NONCES_PER_SEED as u32
            || self.max_proofs == 0
            || self.max_proofs > 4096
            || self.reward.0 == 0
            || self.chain_id == 0
            || self.policy_version == 0
            || self.expires_at <= self.issued_at
            || self.expires_at - self.issued_at > 3600
            || self.session_id.is_nil()
            || self.challenge_id.is_nil()
            || self.recipient == Address::default()
            || self.token == Some(Address::default())
        {
            return Err(ProtocolError::InvalidChallenge);
        }
        Ok(())
    }

    /// Domain, then fixed-width fields in the order below. All integers are big endian.
    /// The algorithm ID is fixed by protocol v1 rather than encoded as arbitrary text.
    pub fn canonical_bytes(&self) -> Result<Vec<u8>, ProtocolError> {
        self.validate()?;
        let mut bytes = if self.native_reward.is_some() {
            b"eqty-faucet/pow/v3\0joint\0hashwx-v1\0".to_vec()
        } else if self.token.is_some() {
            b"eqty-faucet/pow/v1\0hashwx-v1\0".to_vec()
        } else {
            b"eqty-faucet/pow/v2\0native\0hashwx-v1\0".to_vec()
        };
        bytes.extend(self.protocol_version.to_be_bytes());
        bytes.extend(self.policy_version.to_be_bytes());
        bytes.extend(self.session_id.as_bytes());
        bytes.extend(self.challenge_id.as_bytes());
        bytes.extend(self.seed.0);
        bytes.extend(self.chain_id.to_be_bytes());
        if let Some(token) = self.token {
            bytes.extend(token.0);
        }
        bytes.extend(self.recipient.0);
        bytes.extend(self.reward.0.to_be_bytes());
        bytes.extend(self.difficulty.0.to_be_bytes());
        bytes.extend(self.nonces_per_seed.to_be_bytes());
        bytes.extend(self.max_proofs.to_be_bytes());
        bytes.extend(self.issued_at.to_be_bytes());
        bytes.extend(self.expires_at.to_be_bytes());
        if let Some(native) = &self.native_reward {
            bytes.extend((native.asset_id.len() as u16).to_be_bytes());
            bytes.extend(native.asset_id.as_bytes());
            bytes.extend(native.policy_version.to_be_bytes());
            bytes.extend(native.reward.0.to_be_bytes());
        }
        Ok(bytes)
    }

    pub fn digest(&self) -> Result<Hash32, ProtocolError> {
        Ok(Hash32(Sha256::digest(self.canonical_bytes()?).into()))
    }

    pub fn threshold(&self) -> Result<u64, ProtocolError> {
        self.validate()?;
        Ok(((1u128 << 64) / u128::from(self.difficulty.0)) as u64)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ChallengeEnvelope {
    pub challenge: Challenge,
    /// Server HMAC over the canonical challenge. Clients return it unchanged.
    pub authentication: Hash32,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Proof {
    pub challenge_id: Uuid,
    pub nonce: Word,
    pub hash: Word,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProofRequest {
    pub envelope: ChallengeEnvelope,
    pub proof: Proof,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Asset {
    pub id: String,
    pub network: String,
    pub chain_id: u64,
    /// None identifies the native currency; Some identifies an ERC20 contract.
    pub token: Option<Address>,
    pub symbol: String,
    pub decimals: u8,
    pub policy_version: u32,
    pub reward: Amount,
    pub difficulty: Word,
    pub min_payout: Amount,
    pub max_payout: Amount,
    pub auto_payout: Option<Amount>,
    pub available: bool,
    pub explorer_transaction_url: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SessionRequest {
    pub asset_id: String,
    pub recipient: Address,
}

/// Contains a bearer secret: deliberately does not implement Debug.
#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SessionCreated {
    pub session_id: Uuid,
    pub resume_token: String,
    pub asset: Asset,
    pub recipient: Address,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Balance {
    pub earned: Amount,
    pub available: Amount,
    pub reserved: Amount,
    pub paid: Amount,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SessionStatus {
    pub session_id: Uuid,
    pub asset: Asset,
    pub recipient: Address,
    pub balance: Balance,
    pub pending_payouts: Vec<Payout>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProofAccepted {
    pub challenge_id: Uuid,
    pub nonce: Word,
    pub credited: Amount,
    pub duplicate: bool,
    pub balance: Balance,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PayoutRequest {
    pub amount: Amount,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PayoutState {
    Queued,
    Prepared,
    Broadcast,
    Confirmed,
    Failed,
    Reconciling,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Payout {
    pub id: Uuid,
    pub session_id: Uuid,
    pub amount: Amount,
    pub state: PayoutState,
    pub transaction_hashes: Vec<Hash32>,
    pub confirmations: u64,
    pub required_confirmations: u64,
    pub error: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ErrorCode {
    InvalidRequest,
    InvalidProof,
    StaleChallenge,
    DuplicateProof,
    UnauthorizedSession,
    InsufficientCredit,
    CapacityExhausted,
    TreasuryUnavailable,
    Overloaded,
    UnsupportedAsset,
    UnsupportedVersion,
    PayoutPending,
    IdempotencyConflict,
    Internal,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ApiError {
    pub code: ErrorCode,
    pub message: String,
    pub retry_after_seconds: Option<u64>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ServiceStatus {
    pub protocol_version: u32,
    pub available: bool,
    pub message: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Health {
    pub status: String,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn amounts_preserve_all_base_units_without_float_rounding() {
        let amount = Amount::parse_tokens("500000000.000000000000000001", 18).unwrap();
        assert_eq!(amount.0, 500_000_000_000_000_000_000_000_001);
        assert_eq!(
            amount.format_tokens(18).unwrap(),
            "500000000.000000000000000001"
        );
        assert_eq!(Amount::parse_tokens("0.001", 3).unwrap(), Amount(1));
        assert_eq!(Amount(12300).format_tokens(4).unwrap(), "1.23");
        for bad in ["01", "1.", ".1", "-1", "1e3", " 1", "1.0001", "NaN"] {
            assert!(Amount::parse_tokens(bad, 3).is_err(), "{bad}");
        }
        assert!(Amount::parse_tokens(&u128::MAX.to_string(), 18).is_err());
    }

    #[test]
    fn wire_integers_are_canonical_strings() {
        assert_eq!(
            serde_json::to_string(&Amount(u128::MAX)).unwrap(),
            format!("\"{}\"", u128::MAX)
        );
        for bad in ["12", "\"012\"", "\"+12\"", "\"1e2\"", "\" 12\""] {
            assert!(serde_json::from_str::<Word>(bad).is_err());
        }
        assert_eq!(
            serde_json::from_str::<Word>("\"18446744073709551615\"").unwrap(),
            Word(u64::MAX)
        );
    }

    #[test]
    fn addresses_are_normalized_and_exact_length() {
        let address: Address = "0xabcdefABCDEFabcdefABCDEFabcdefABCDEFabcd"
            .parse()
            .unwrap();
        assert_eq!(
            address.to_string(),
            "0xabcdefabcdefabcdefabcdefabcdefabcdefabcd"
        );
        assert!("0x1234".parse::<Address>().is_err());
        assert!(
            "abcdefghijklmnopqrstuvwxzy1234567890123456"
                .parse::<Address>()
                .is_err()
        );
    }
}
