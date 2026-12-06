//! Buildless explanation page and canonical machine-readable resources, embedded with the service.
use axum::{
    Router,
    http::{HeaderValue, header},
    response::IntoResponse,
    routing::get,
};

async fn resource(content: &'static str, kind: &'static str) -> impl IntoResponse {
    let mut response = content.into_response();
    let headers = response.headers_mut();
    headers.insert(header::CONTENT_TYPE, HeaderValue::from_static(kind));
    headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-cache"));
    headers.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    headers.insert(
        header::REFERRER_POLICY,
        HeaderValue::from_static("no-referrer"),
    );
    headers.insert(header::CONTENT_SECURITY_POLICY,HeaderValue::from_static("default-src 'none'; script-src 'self'; style-src 'self'; connect-src 'self'; base-uri 'none'; form-action 'none'; frame-ancestors 'none'"));
    response
}

pub fn router() -> Router {
    Router::new()
        .route(
            "/",
            get(|| {
                resource(
                    include_str!("../../../web/index.html"),
                    "text/html; charset=utf-8",
                )
            }),
        )
        .route(
            "/assets/style.css",
            get(|| {
                resource(
                    include_str!("../../../web/style.css"),
                    "text/css; charset=utf-8",
                )
            }),
        )
        .route(
            "/assets/app.mjs",
            get(|| {
                resource(
                    include_str!("../../../web/app.mjs"),
                    "text/javascript; charset=utf-8",
                )
            }),
        )
        .route(
            "/skill.md",
            get(|| {
                resource(
                    include_str!("../../../skills/eqty-faucet/SKILL.md"),
                    "text/markdown; charset=utf-8",
                )
            }),
        )
        .route(
            "/openapi.json",
            get(|| {
                resource(
                    include_str!("../../../docs/openapi.json"),
                    "application/json",
                )
            }),
        )
        .route(
            "/openapi-native.json",
            get(|| {
                resource(
                    include_str!("../../../docs/openapi-native.json"),
                    "application/json",
                )
            }),
        )
        .route(
            "/openapi-joint.json",
            get(|| {
                resource(
                    include_str!("../../../docs/openapi-joint.json"),
                    "application/json",
                )
            }),
        )
        .route(
            "/robots.txt",
            get(|| resource("User-agent: *\nAllow: /\n", "text/plain; charset=utf-8")),
        )
}
