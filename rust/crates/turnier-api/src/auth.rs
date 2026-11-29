//! Auth-Router: delegierter Discord-OAuth-Flow (portiert `auth/discord_oauth.py`).
//!
//! - `GET /auth/discord/login` → holt die Authorize-URL vom Broker und leitet
//!   den Browser dorthin (307).
//! - `GET /auth/discord/complete?state_id=…` → löst das Ergebnis beim Broker ein,
//!   legt eine Session an, setzt das `session_token`-Cookie und leitet auf das
//!   Frontend (302).
//! - `GET /auth/discord/logout` → löscht die Session und das Cookie, leitet aufs
//!   Frontend (302).
//! - `POST /api/auth/guest` → legt für einen Namen eine Gast-Session mit
//!   negativer Teilnehmer-ID an (201), begrenzt je Anschluss und Stunde.

use std::net::SocketAddr;

use axum::body::Body;
use axum::extract::{ConnectInfo, Query, State};
use axum::http::header::{LOCATION, SET_COOKIE};
use axum::http::HeaderMap;
use axum::http::StatusCode;
use axum::response::Response;
use axum::routing::{get, post};
use axum::{Json, Router};
use axum_extra::extract::cookie::CookieJar;
use serde::Deserialize;

use crate::error::{WebError, WebResult};
use crate::extract::OptionalUser;
use crate::state::AppState;

/// Name des Session-Cookies (identisch zum Original).
const SESSION_COOKIE: &str = "session_token";

/// Router der Auth-Endpunkte.
pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/auth/guest", post(guest_login))
        .route("/auth/discord/login", get(login))
        .route("/auth/discord/complete", get(complete))
        .route("/auth/discord/logout", get(logout))
}

/// `GET /auth/discord/login`: Redirect auf die Discord-Authorize-URL (307).
async fn login(State(state): State<AppState>) -> WebResult<Response> {
    let authorize_url = state.oauth.initiate_login().await?;
    Ok(redirect(
        StatusCode::TEMPORARY_REDIRECT,
        &authorize_url,
        None,
    ))
}

/// Query-Parameter von `/auth/discord/complete`.
#[derive(Debug, Deserialize)]
struct CompleteQuery {
    #[serde(default)]
    state_id: Option<String>,
}

/// `GET /auth/discord/complete`: Session anlegen, Cookie setzen, aufs Frontend (302).
async fn complete(
    State(state): State<AppState>,
    Query(query): Query<CompleteQuery>,
) -> WebResult<Response> {
    let state_id = query.state_id.unwrap_or_default();
    let identity = state.oauth.complete_login(&state_id).await?;

    let token = turnier_auth::create_session_with_lifetime(
        &state.pool,
        &identity.discord_id,
        &identity.discord_name,
        &identity.discord_avatar,
        &identity.roles,
        state.config.limits.session_lifetime_days,
    )
    .await?;

    Ok(redirect(
        StatusCode::FOUND,
        &state.config.frontend_url,
        Some(session_cookie(&token, &state.config.limits)),
    ))
}

/// `GET /auth/discord/logout`: Session + Cookie löschen, aufs Frontend (302).
async fn logout(State(state): State<AppState>, jar: CookieJar) -> WebResult<Response> {
    if let Some(token) = jar.get(SESSION_COOKIE).map(|c| c.value().to_string()) {
        if !token.is_empty() {
            // Fehler beim Löschen sind unkritisch (Cookie wird ohnehin entfernt).
            let _ = turnier_auth::delete_session(&state.pool, &token).await;
        }
    }
    let clear = cookie_header("", 0);
    Ok(redirect(
        StatusCode::FOUND,
        &state.config.frontend_url,
        Some(clear),
    ))
}

fn session_cookie(token: &str, limits: &turnier_config::LimitsConfig) -> String {
    cookie_header(token, limits.session_lifetime_days * 24 * 60 * 60)
}

pub(crate) fn cookie_header(value: &str, max_age_seconds: i64) -> String {
    format!(
        "{SESSION_COOKIE}={value}; HttpOnly; Secure; SameSite=Lax; Max-Age={max_age_seconds}; Path=/"
    )
}

/// Baut eine Redirect-Response mit optionalem `Set-Cookie`-Header.
fn redirect(status: StatusCode, location: &str, set_cookie: Option<String>) -> Response {
    let mut builder = Response::builder()
        .status(status)
        .header(LOCATION, location);
    if let Some(cookie) = set_cookie {
        builder = builder.header(SET_COOKIE, cookie);
    }
    builder
        .body(Body::empty())
        .expect("statische Redirect-Response ist immer gültig")
}

#[derive(Deserialize)]
struct GuestLogin {
    name: String,
}

async fn guest_login(
    State(state): State<AppState>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    OptionalUser(user): OptionalUser,
    Json(input): Json<GuestLogin>,
) -> WebResult<Response> {
    if user.is_some() {
        return Err(WebError::conflict("Du bist bereits angemeldet"));
    }
    let name = crate::public::helpers::participant_name(&input.name)?;
    crate::rate_limit::enforce_hourly_limit(
        &state.guest_logins,
        crate::draft::client_ip(&headers, peer.ip()),
        state.config.limits.guest_logins_per_hour,
        || {
            "Zu viele Gastanmeldungen von diesem Anschluss. Bitte versuche es in einer Stunde erneut."
                .to_string()
        },
    )?;
    let guest_id = crate::public::helpers::allocate_guest_participant_id(&state.pool).await?;
    let token = turnier_auth::create_guest_session(
        &state.pool,
        guest_id,
        name,
        state.config.limits.session_lifetime_days,
    )
    .await?;
    Response::builder()
        .status(StatusCode::CREATED)
        .header(SET_COOKIE, session_cookie(&token, &state.config.limits))
        .header(axum::http::header::CONTENT_TYPE, "application/json")
        .body(Body::from("{}"))
        .map_err(|_| WebError::internal("Gastanmeldung konnte nicht abgeschlossen werden"))
}
