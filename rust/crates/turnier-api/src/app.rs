//! Zusammenbau des HTTP-Routers: alle Router-Module mergen, die Querschnitt-
//! Middleware (CORS, TrustedHost) anlegen und den `AppState` anhängen.

use std::time::Instant;

use axum::extract::{DefaultBodyLimit, MatchedPath, Request, State};
use axum::http::header::{HOST, SET_COOKIE};
use axum::http::HeaderValue;
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Json, Router};
use serde_json::json;
use tower_http::cors::{AllowHeaders, AllowMethods, AllowOrigin, CorsLayer};

use turnier_core::UserSession;

use crate::error::WebError;
use crate::extract::{AuthUser, SessionRefresh};
use crate::state::AppState;
use crate::{
    account, admin, auth, consent, draft, internal_automatik, internal_lobby, internal_scrims,
    leaderboard, mcp,
    observer, operations, public, test_mode,
};

/// Baut den vollständigen axum-Router inkl. State und Middleware.
pub fn build_router(state: AppState) -> Router {
    let cors = build_cors(&state);

    Router::new()
        .route("/api/me", get(me))
        .route("/api/health", get(health))
        .route("/api/rules", get(rules))
        .merge(auth::router())
        .merge(account::router())
        .merge(public::router())
        .merge(admin::router())
        .merge(operations::router())
        .merge(consent::router())
        .merge(leaderboard::router())
        .merge(draft::router())
        .merge(crate::comp::router(&state.config))
        .merge(observer::router())
        .merge(internal_automatik::router())
        .merge(internal_lobby::router())
        .merge(crate::internal_pug::router())
        .merge(internal_scrims::router())
        .merge(mcp::router())
        .merge(crate::hud::router())
        .merge(test_mode::router(&state.config))
        .layer(axum::middleware::from_fn_with_state(
            state.clone(),
            server_timing,
        ))
        .layer(axum::middleware::from_fn_with_state(
            state.clone(),
            host_guard,
        ))
        .layer(cors)
        .layer(DefaultBodyLimit::max(
            state.config.limits.request_body_bytes,
        ))
        .with_state(state)
}

/// `GET /api/me`: die aktuelle Nutzer-Session.
async fn me(AuthUser(user): AuthUser) -> Json<UserSession> {
    Json(user)
}

async fn rules(State(state): State<AppState>) -> Json<turnier_discord::rules::RulesResponse> {
    Json(state.rules.get().await)
}

/// `GET /api/health`: Health-Check.
async fn health(State(state): State<AppState>) -> Json<serde_json::Value> {
    Json(json!({ "status": "ok", "service": "deadlock-turniere",
        "config_schema": state.config.schema_version,
        "config_anchor": turnier_config::CONFIG_ANCHOR,
        "config_fingerprint": state.config.fingerprint().ok(),
        "config_reload": "restart_required"
    }))
}

/// Baut den CORS-Layer aus den konfigurierten Origins. Mit `allow_credentials`
/// werden Methoden/Header gespiegelt (Äquivalent zu Pythons `["*"]`).
fn build_cors(state: &AppState) -> CorsLayer {
    let origins: Vec<HeaderValue> = state
        .config
        .cors_allowed_origins()
        .into_iter()
        .filter_map(|o| o.parse::<HeaderValue>().ok())
        .collect();

    CorsLayer::new()
        .allow_origin(AllowOrigin::list(origins))
        .allow_methods(AllowMethods::mirror_request())
        .allow_headers(AllowHeaders::mirror_request())
        .allow_credentials(true)
}

const SLOW_REQUEST_MS: f64 = 300.0;
const PREFERRED_REQUEST_MS: f64 = 100.0;

async fn server_timing(State(state): State<AppState>, request: Request, next: Next) -> Response {
    let method = request.method().clone();
    let route = request
        .extensions()
        .get::<MatchedPath>()
        .map(MatchedPath::as_str)
        .unwrap_or("unmatched")
        .to_owned();
    let started = Instant::now();
    let mut response = next.run(request).await;
    let duration_ms = started.elapsed().as_secs_f64() * 1_000.0;

    if duration_ms > SLOW_REQUEST_MS {
        tracing::warn!(
            method = %method,
            route = %route,
            status = %response.status(),
            duration_ms,
            pool_size = state.pool.size(),
            pool_idle = state.pool.num_idle(),
            "slow turnier request"
        );
    } else if duration_ms > PREFERRED_REQUEST_MS {
        tracing::debug!(
            method = %method,
            route = %route,
            duration_ms,
            pool_size = state.pool.size(),
            pool_idle = state.pool.num_idle(),
            "turnier request above preferred budget"
        );
    }

    if let Ok(header) = HeaderValue::from_str(&format!("rust;dur={duration_ms:.1}")) {
        response.headers_mut().insert("server-timing", header);
    }
    response
}

/// TrustedHost-Äquivalent: lässt nur Requests mit erlaubtem `Host`-Header durch
/// (`config.allowed_hosts()`), sonst 400, wie Starlettes `TrustedHostMiddleware`.
async fn host_guard(State(state): State<AppState>, mut req: Request, next: Next) -> Response {
    let allowed = state.config.allowed_hosts();
    let host = req
        .headers()
        .get(HOST)
        .and_then(|h| h.to_str().ok())
        .map(host_only);

    match host {
        Some(h) if allowed.iter().any(|a| a == &h) => {
            let refresh = SessionRefresh::default();
            req.extensions_mut().insert(refresh.clone());
            let mut response = next.run(req).await;
            if !response.headers().contains_key(SET_COOKIE) {
                if let Ok(mut slot) = refresh.0.lock() {
                    if let Some(cookie) = slot.take() {
                        response.headers_mut().insert(SET_COOKIE, cookie);
                    }
                }
            }
            response
        }
        _ => WebError::bad_request("Invalid host header").into_response(),
    }
}

/// Extrahiert den reinen Hostnamen (ohne Port) aus einem `Host`-Header.
fn host_only(raw: &str) -> String {
    let raw = raw.trim();
    if let Some(rest) = raw.strip_prefix('[') {
        // IPv6 in Klammern: bis zur schließenden Klammer.
        if let Some(end) = rest.find(']') {
            return rest[..end].to_lowercase();
        }
    }
    raw.split(':').next().unwrap_or(raw).to_lowercase()
}
