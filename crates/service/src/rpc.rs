//! Bounded JSON-RPC transport. Endpoint credentials and remote error text are never logged.
use crate::{Error, Result};
use eqty_faucet_protocol::{Address, Amount, ErrorCode, Hash32};
use reqwest::{Client, Url};
use serde::{Deserialize, de::DeserializeOwned};
use serde_json::{Value, json};
use std::{
    net::IpAddr,
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
    time::Duration,
};

#[derive(Clone)]
pub struct Rpc {
    http: Client,
    url: Url,
    next_id: Arc<AtomicU64>,
}

pub fn unavailable() -> Error {
    Error::new(ErrorCode::TreasuryUnavailable)
}

pub(crate) fn quantity(value: &str) -> Result<u128> {
    let hex = value.strip_prefix("0x").ok_or_else(unavailable)?;
    if hex.is_empty()
        || (hex.len() > 1 && hex.starts_with('0'))
        || !hex.bytes().all(|b| b.is_ascii_hexdigit())
    {
        return Err(unavailable());
    }
    u128::from_str_radix(hex, 16).map_err(|_| unavailable())
}
pub(crate) fn word(value: &str) -> Result<u64> {
    quantity(value)?.try_into().map_err(|_| unavailable())
}
pub(crate) fn bytes(value: &str) -> Result<Vec<u8>> {
    hex::decode(value.strip_prefix("0x").ok_or_else(unavailable)?).map_err(|_| unavailable())
}

impl Rpc {
    pub fn new(endpoint: &str) -> Result<Self> {
        let url = Url::parse(endpoint).map_err(|_| Error::configuration())?;
        let loopback = url.host_str().is_some_and(|host| {
            host.trim_matches(['[', ']'])
                .parse::<IpAddr>()
                .is_ok_and(|ip| ip.is_loopback())
        });
        if url.fragment().is_some()
            || (url.scheme() != "https" && !(url.scheme() == "http" && loopback))
        {
            return Err(Error::configuration());
        }
        let _ = rustls::crypto::ring::default_provider().install_default();
        let http = Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .retry(reqwest::retry::never())
            .timeout(Duration::from_secs(8))
            .connect_timeout(Duration::from_secs(3))
            .user_agent(concat!("eqty-faucet-service/", env!("CARGO_PKG_VERSION")))
            .build()
            .map_err(|_| Error::configuration())?;
        Ok(Self {
            http,
            url,
            next_id: Arc::new(AtomicU64::new(1)),
        })
    }

    pub(crate) async fn call<T: DeserializeOwned>(&self, method: &str, params: Value) -> Result<T> {
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        let mut response = self
            .http
            .post(self.url.clone())
            .json(&json!({"jsonrpc":"2.0","id":id,"method":method,"params":params}))
            .send()
            .await
            .map_err(|_| unavailable())?;
        if !response.status().is_success()
            || response.content_length().is_some_and(|v| v > 512 * 1024)
        {
            return Err(unavailable());
        }
        let mut body = Vec::new();
        while let Some(chunk) = response.chunk().await.map_err(|_| unavailable())? {
            if body.len() + chunk.len() > 512 * 1024 {
                return Err(unavailable());
            }
            body.extend_from_slice(&chunk);
        }
        let result: Value = serde_json::from_slice(&body).map_err(|_| unavailable())?;
        if result.get("jsonrpc") != Some(&json!("2.0"))
            || result.get("id") != Some(&json!(id))
            || result.get("error").is_some()
        {
            return Err(unavailable());
        }
        serde_json::from_value(result.get("result").cloned().ok_or_else(unavailable)?)
            .map_err(|_| unavailable())
    }

    pub(crate) async fn chain(&self) -> Result<u64> {
        word(&self.call::<String>("eth_chainId", json!([])).await?)
    }
    pub(crate) async fn block(&self, tag: &str) -> Result<Block> {
        self.call("eth_getBlockByNumber", json!([tag, false])).await
    }
    pub(crate) async fn code(&self, address: Address, block: u64) -> Result<Vec<u8>> {
        bytes(
            &self
                .call::<String>("eth_getCode", json!([address, format!("0x{block:x}")]))
                .await?,
        )
    }
    pub(crate) async fn eth_call(
        &self,
        address: Address,
        input: &[u8],
        block: u64,
    ) -> Result<Vec<u8>> {
        bytes(&self.call::<String>("eth_call",json!([{"to":address,"data":format!("0x{}",hex::encode(input))},format!("0x{block:x}")])).await?)
    }
    pub(crate) async fn balance(&self, address: Address, block: u64) -> Result<Amount> {
        Ok(Amount(quantity(
            &self
                .call::<String>("eth_getBalance", json!([address, format!("0x{block:x}")]))
                .await?,
        )?))
    }
    pub(crate) async fn nonce(&self, address: Address, tag: &str) -> Result<u64> {
        word(
            &self
                .call::<String>("eth_getTransactionCount", json!([address, tag]))
                .await?,
        )
    }
    pub(crate) async fn receipt(&self, hash: Hash32) -> Result<Option<Receipt>> {
        self.call("eth_getTransactionReceipt", json!([hash])).await
    }
    pub(crate) async fn broadcast(&self, raw: &[u8]) -> Result<Hash32> {
        self.call(
            "eth_sendRawTransaction",
            json!([format!("0x{}", hex::encode(raw))]),
        )
        .await
    }
}

#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Block {
    pub number: String,
    pub hash: Hash32,
    pub timestamp: String,
    pub base_fee_per_gas: Option<String>,
}

#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Receipt {
    pub transaction_hash: Hash32,
    pub block_hash: Hash32,
    pub block_number: String,
    pub from: Address,
    pub to: Option<Address>,
    pub status: String,
    pub gas_used: String,
    pub effective_gas_price: String,
    pub l1_fee: Option<String>,
    pub logs: Vec<Log>,
}

#[derive(Clone, Deserialize)]
pub(crate) struct Log {
    pub address: Address,
    pub topics: Vec<Hash32>,
    pub data: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Transaction {
    pub hash: Hash32,
    pub from: Address,
    pub to: Option<Address>,
    pub value: String,
    pub nonce: String,
    pub input: String,
    pub block_hash: Option<Hash32>,
}
