use crate::{Error, Result, Service};
use axum::{
    Router,
    body::Bytes,
    extract::{ConnectInfo, DefaultBodyLimit, State, rejection::BytesRejection},
    http::{HeaderMap, Method, StatusCode, Uri},
    middleware::{self, Next},
    response::{IntoResponse, Response},
};
use eqty_faucet_protocol::*;
use std::{
    collections::HashMap,
    net::{IpAddr, SocketAddr},
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
use tokio::sync::Semaphore;
use uuid::Uuid;

#[derive(Clone)]
struct StateData {
    service: Service,
    joint: Option<crate::joint::JointService>,
    requests: Arc<Semaphore>,
    sources: Arc<Mutex<HashMap<IpAddr, (Instant, u32)>>>,
}

pub fn router(service: Service) -> Router {
    build_router(service, None)
}
pub fn joint_router(joint: crate::joint::JointService) -> Router {
    build_router(joint.eqty.clone(), Some(joint))
}
fn build_router(service: Service, joint: Option<crate::joint::JointService>) -> Router {
    let state = StateData {
        service,
        joint,
        requests: Arc::new(Semaphore::new(128)),
        sources: Arc::default(),
    };
    Router::new()
        .fallback(handle)
        .layer(DefaultBodyLimit::max(8192))
        .layer(middleware::from_fn_with_state(state.clone(), admit))
        .with_state(state)
}

async fn admit(
    State(state): State<StateData>,
    request: axum::extract::Request,
    next: Next,
) -> Response {
    if request.uri().path()
        == if state.joint.is_some() {
            "/api/v3/health/live"
        } else if state.service.policy().asset.token.is_some() {
            "/api/v1/health/live"
        } else {
            "/api/v2/health/live"
        }
    {
        return axum::Json(Health {
            status: "live".into(),
        })
        .into_response();
    }
    let Ok(_permit) = state.requests.clone().try_acquire_owned() else {
        return Error::new(ErrorCode::Overloaded).into_response();
    };
    // Source heuristics are bounded and supplementary. Never trust forwarded IP headers.
    let peer = request
        .extensions()
        .get::<ConnectInfo<crate::listener::Peer>>()
        .map(|v| v.0.0)
        .or_else(|| {
            request
                .extensions()
                .get::<ConnectInfo<SocketAddr>>()
                .map(|v| v.0)
        });
    if let Some(peer) = peer {
        let now = Instant::now();
        let Ok(mut sources) = state.sources.lock() else {
            return Error::new(ErrorCode::Internal).into_response();
        };
        if sources.len() >= 4096 {
            sources.retain(|_, (start, _)| now.duration_since(*start) < Duration::from_secs(60));
            if sources.len() >= 4096 && !sources.contains_key(&peer.ip()) {
                return Error::new(ErrorCode::Overloaded).into_response();
            }
        }
        let entry = sources.entry(peer.ip()).or_insert((now, 0));
        if now.duration_since(entry.0) >= Duration::from_secs(60) {
            *entry = (now, 0);
        }
        if entry.1 >= 1200 {
            return Error::new(ErrorCode::Overloaded).into_response();
        }
        entry.1 += 1;
    }
    let mut response = match tokio::time::timeout(Duration::from_secs(15), next.run(request)).await
    {
        Ok(response) => response,
        Err(_) => Error::new(ErrorCode::Overloaded).into_response(),
    };
    response
        .headers_mut()
        .insert("Cache-Control", "no-store".parse().unwrap());
    response
}

fn json(value: impl serde::Serialize) -> Response {
    axum::Json(value).into_response()
}

fn parse<T: serde::de::DeserializeOwned>(body: &[u8]) -> Result<T> {
    serde_json::from_slice(body).map_err(|_| Error::new(ErrorCode::InvalidRequest))
}

fn token(headers: &HeaderMap) -> Result<&str> {
    headers
        .get("Authorization")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "))
        .ok_or_else(|| Error::new(ErrorCode::UnauthorizedSession))
}

async fn handle(
    State(state): State<StateData>,
    method: Method,
    uri: Uri,
    headers: HeaderMap,
    body: std::result::Result<Bytes, BytesRejection>,
) -> Response {
    let result = if let Some(joint) = state.joint {
        joint_dispatch(&joint, method, uri, headers, body).await
    } else {
        dispatch(&state.service, method, uri, headers, body).await
    };
    match result {
        Ok(response) => response,
        Err(error) => error.into_response(),
    }
}

async fn dispatch(
    service: &Service,
    method: Method,
    uri: Uri,
    headers: HeaderMap,
    body: std::result::Result<Bytes, BytesRejection>,
) -> Result<Response> {
    let bytes = body.map_err(|rejection| {
        let mut error = Error::new(ErrorCode::InvalidRequest);
        error.status = rejection.status();
        error
    })?;
    let version = if service.policy().asset.token.is_some() {
        API_VERSION
    } else {
        2
    };
    let prefix = format!("/api/v{version}/");
    let Some(path) = uri.path().strip_prefix(&prefix) else {
        return Err(Error::new(ErrorCode::UnsupportedVersion));
    };
    match (method.clone(), path) {
        (Method::GET, "health/live") => {
            return Ok(json(Health {
                status: "live".into(),
            }));
        }
        (Method::GET, "health/ready") => {
            service
                .ready()
                .await
                .map_err(|_| Error::new(ErrorCode::TreasuryUnavailable))?;
            return Ok(json(Health {
                status: "ready".into(),
            }));
        }
        (Method::GET, "build") => {
            return Ok(json(
                serde_json::json!({"version":env!("CARGO_PKG_VERSION"),"source_revision":option_env!("FAUCET_BUILD_REVISION").unwrap_or("unreleased"),"protocol_version":version}),
            ));
        }
        (Method::GET, "status") => {
            let available = service.asset().await?.available;
            return Ok(json(ServiceStatus {
                protocol_version: version,
                available,
                message: if available {
                    "test asset issuance available"
                } else {
                    "issuance paused or capacity/treasury unavailable; existing credit is preserved"
                }
                .into(),
            }));
        }
        (Method::GET, "assets") => return Ok(json(vec![service.asset().await?])),
        (Method::POST, "sessions") => {
            let created = service.create_session(parse(&bytes)?).await?;
            return Ok((StatusCode::CREATED, axum::Json(created)).into_response());
        }
        _ => {}
    }
    let parts: Vec<_> = path.split('/').collect();
    if parts.len() < 2 || parts[0] != "sessions" {
        return Err(Error::new(ErrorCode::InvalidRequest));
    }
    let id: Uuid = parts[1]
        .parse()
        .map_err(|_| Error::new(ErrorCode::InvalidRequest))?;
    let credential = token(&headers)?;
    if parts.len() == 2 && method == Method::GET {
        return Ok(json(service.session(id, credential).await?));
    }
    if parts.len() == 3 && method == Method::POST {
        match parts[2] {
            "challenges" => return Ok(json(service.challenge(id, credential).await?)),
            "proofs" => {
                let result = service.submit(id, credential, parse(&bytes)?).await?;
                if !result.duplicate {
                    eprintln!(
                        "{}",
                        serde_json::json!({"event":"proof_credited","credited":result.credited})
                    );
                }
                return Ok(json(result));
            }
            "payouts" => {
                let key = headers
                    .get("Idempotency-Key")
                    .and_then(|v| v.to_str().ok())
                    .and_then(|v| v.parse::<Uuid>().ok())
                    .ok_or_else(|| Error::new(ErrorCode::InvalidRequest))?;
                return Ok((
                    StatusCode::ACCEPTED,
                    axum::Json(
                        service
                            .create_payout(id, credential, key, parse(&bytes)?)
                            .await?,
                    ),
                )
                    .into_response());
            }
            _ => {}
        }
    }
    if parts.len() == 4 && parts[2] == "payouts" && method == Method::GET {
        let payout = parts[3]
            .parse::<Uuid>()
            .map_err(|_| Error::new(ErrorCode::InvalidRequest))?;
        return Ok(json(service.payout(id, credential, payout).await?));
    }
    Err(Error::new(ErrorCode::InvalidRequest))
}

async fn joint_dispatch(
    joint: &crate::joint::JointService,
    method: Method,
    uri: Uri,
    headers: HeaderMap,
    body: std::result::Result<Bytes, BytesRejection>,
) -> Result<Response> {
    let path = uri.path();
    if path.starts_with("/api/v1/") || path.starts_with("/api/v2/") {
        if method == Method::POST
            && (path.ends_with("/challenges")
                || path.ends_with("/proofs")
                || path.ends_with("/sessions"))
        {
            return Err(Error::new(ErrorCode::UnsupportedVersion));
        }
        return dispatch(
            if path.starts_with("/api/v1/") {
                &joint.eqty
            } else {
                &joint.eth
            },
            method,
            uri,
            headers,
            body,
        )
        .await;
    }
    let Some(path) = path.strip_prefix("/api/v3/") else {
        return Err(Error::new(ErrorCode::UnsupportedVersion));
    };
    match (method.clone(), path) {
        (Method::GET, "health/live") => {
            return Ok(json(Health {
                status: "live".into(),
            }));
        }
        (Method::GET, "health/ready") => {
            joint.eqty.ready().await?;
            joint.eth.ready().await?;
            return Ok(json(Health {
                status: "ready".into(),
            }));
        }
        (Method::GET, "build") => {
            return Ok(json(
                serde_json::json!({"version":env!("CARGO_PKG_VERSION"),"source_revision":option_env!("FAUCET_BUILD_REVISION").unwrap_or("unreleased"),"protocol_version":3}),
            ));
        }
        (Method::GET, "assets") => return Ok(json(joint.assets().await?)),
        (Method::GET, "status") => {
            let available = joint.assets().await?[0].available;
            return Ok(json(ServiceStatus {
                protocol_version: 3,
                available,
                message: if available {
                    "ETH and EQTY rewards available"
                } else {
                    "joint mining paused; existing credit is preserved"
                }
                .into(),
            }));
        }
        _ => {}
    }
    let bytes = body.map_err(|_| Error::new(ErrorCode::InvalidRequest))?;
    if method == Method::POST && path == "sessions" {
        return Ok((
            StatusCode::CREATED,
            axum::Json(joint.create_session(parse(&bytes)?).await?),
        )
            .into_response());
    }
    let parts: Vec<_> = path.split('/').collect();
    if parts.len() < 2 || parts[0] != "sessions" {
        return Err(Error::new(ErrorCode::InvalidRequest));
    }
    let id = parts[1]
        .parse()
        .map_err(|_| Error::new(ErrorCode::InvalidRequest))?;
    let credential = token(&headers)?;
    if method == Method::GET && parts.len() == 2 {
        return Ok(json(joint.session(id, credential).await?));
    }
    if method == Method::POST && parts.len() == 3 && parts[2] == "challenges" {
        return Ok((
            StatusCode::CREATED,
            axum::Json(joint.challenge(id, credential).await?),
        )
            .into_response());
    }
    if method == Method::POST && parts.len() == 3 && parts[2] == "proofs" {
        return Ok(json(joint.submit(id, credential, parse(&bytes)?).await?));
    }
    if parts.get(2) == Some(&"payouts") {
        joint.authenticate(id, credential).await?;
        let translated: Uri = format!("/api/v2/{path}")
            .parse()
            .map_err(|_| Error::new(ErrorCode::InvalidRequest))?;
        return dispatch(&joint.eth, method, translated, headers, Ok(bytes)).await;
    }
    Err(Error::new(ErrorCode::InvalidRequest))
}
