use crate::ClientError;
use eqty_faucet_protocol::*;
use reqwest::{
    Method, Url,
    header::{AUTHORIZATION, HeaderValue},
};
use serde::{Serialize, de::DeserializeOwned};
use std::{net::IpAddr, time::Duration};
use uuid::Uuid;

const MAX_BODY: usize = 256 * 1024;

#[derive(Clone)]
pub struct Api {
    http: reqwest::Client,
    base: Url,
}

impl Api {
    pub fn new(endpoint: &str) -> Result<Self, ClientError> {
        let mut base =
            Url::parse(endpoint).map_err(|_| ClientError::Configuration("invalid endpoint URL"))?;
        if !base.username().is_empty()
            || base.password().is_some()
            || base.query().is_some()
            || base.fragment().is_some()
        {
            return Err(ClientError::Configuration(
                "endpoint must not contain credentials, query or fragment",
            ));
        }
        let loopback = base.host_str().is_some_and(|host| {
            host.trim_matches(['[', ']'])
                .parse::<IpAddr>()
                .is_ok_and(|ip| ip.is_loopback())
        });
        if base.scheme() != "https" && !(base.scheme() == "http" && loopback) {
            return Err(ClientError::Configuration(
                "HTTPS is required except for an explicit loopback IP",
            ));
        }
        let path = format!("{}/", base.path().trim_end_matches('/'));
        base.set_path(&path);
        // Supported Rustls provider selection, avoiding platform OpenSSL/DLL dependencies.
        let _ = rustls::crypto::ring::default_provider().install_default();
        let http = reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .retry(reqwest::retry::never())
            .timeout(Duration::from_secs(15))
            .connect_timeout(Duration::from_secs(5))
            .user_agent(concat!("eqty-faucet/", env!("CARGO_PKG_VERSION")))
            .build()
            .map_err(ClientError::Network)?;
        Ok(Self { http, base })
    }

    pub fn endpoint(&self) -> &str {
        self.base.as_str().trim_end_matches('/')
    }

    pub(crate) async fn request<T: DeserializeOwned>(
        &self,
        method: Method,
        path: &str,
        token: Option<&str>,
        body: Option<&impl Serialize>,
        key: Option<Uuid>,
    ) -> Result<T, ClientError> {
        let url = self
            .base
            .join(path)
            .map_err(|_| ClientError::InvalidResponse)?;
        if url.origin() != self.base.origin() {
            return Err(ClientError::SessionMismatch);
        }
        let mut request = self.http.request(method, url);
        if let Some(token) = token {
            let mut header = HeaderValue::from_str(&format!("Bearer {token}"))
                .map_err(|_| ClientError::InvalidState)?;
            header.set_sensitive(true);
            request = request.header(AUTHORIZATION, header);
        }
        if let Some(body) = body {
            request = request.json(body);
        }
        if let Some(key) = key {
            request = request.header("Idempotency-Key", key.to_string());
        }
        let mut response = request.send().await.map_err(ClientError::Network)?;
        let status = response.status();
        if status.is_redirection() {
            return Err(ClientError::Http(status.as_u16()));
        }
        if response
            .content_length()
            .is_some_and(|length| length > MAX_BODY as u64)
        {
            return Err(ClientError::ResponseTooLarge);
        }
        let mut bytes = Vec::new();
        while let Some(chunk) = response.chunk().await.map_err(ClientError::Network)? {
            if bytes.len() + chunk.len() > MAX_BODY {
                return Err(ClientError::ResponseTooLarge);
            }
            bytes.extend_from_slice(&chunk);
        }
        if !status.is_success() {
            if let Ok(error) = serde_json::from_slice::<ApiError>(&bytes) {
                // Remote messages may contain reflected credentials or terminal controls.
                return Err(ClientError::Remote {
                    code: error.code,
                    status: status.as_u16(),
                    retry_after: error.retry_after_seconds,
                });
            }
            return Err(ClientError::Http(status.as_u16()));
        }
        serde_json::from_slice(&bytes).map_err(|_| ClientError::InvalidResponse)
    }

    pub async fn assets(&self) -> Result<Vec<Asset>, ClientError> {
        self.request(Method::GET, "assets", None, None::<&()>, None)
            .await
    }
    pub async fn create_session(
        &self,
        request: &SessionRequest,
    ) -> Result<SessionCreated, ClientError> {
        self.request(Method::POST, "sessions", None, Some(request), None)
            .await
    }
    pub async fn status(&self, session: &SessionCreated) -> Result<SessionStatus, ClientError> {
        self.request(
            Method::GET,
            &format!("sessions/{}", session.session_id),
            Some(&session.resume_token),
            None::<&()>,
            None,
        )
        .await
    }
    pub async fn challenge(
        &self,
        session: &SessionCreated,
    ) -> Result<ChallengeEnvelope, ClientError> {
        self.request(
            Method::POST,
            &format!("sessions/{}/challenges", session.session_id),
            Some(&session.resume_token),
            None::<&()>,
            None,
        )
        .await
    }
    pub async fn submit(
        &self,
        session: &SessionCreated,
        proof: &ProofRequest,
    ) -> Result<ProofAccepted, ClientError> {
        self.request(
            Method::POST,
            &format!("sessions/{}/proofs", session.session_id),
            Some(&session.resume_token),
            Some(proof),
            None,
        )
        .await
    }
    pub async fn payout(
        &self,
        session: &SessionCreated,
        amount: Amount,
        key: Uuid,
    ) -> Result<Payout, ClientError> {
        self.request(
            Method::POST,
            &format!("sessions/{}/payouts", session.session_id),
            Some(&session.resume_token),
            Some(&PayoutRequest { amount }),
            Some(key),
        )
        .await
    }
    pub async fn payout_status(
        &self,
        session: &SessionCreated,
        id: Uuid,
    ) -> Result<Payout, ClientError> {
        self.request(
            Method::GET,
            &format!("sessions/{}/payouts/{id}", session.session_id),
            Some(&session.resume_token),
            None::<&()>,
            None,
        )
        .await
    }
}
