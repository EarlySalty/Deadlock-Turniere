mod actions;
mod anchors;
mod error;
mod render;
mod requests;
mod sync;
mod wire;

use axum::http::HeaderMap;
use axum::routing::{get, post};
use axum::Router;

use crate::state::AppState;

use self::error::{PugError, PugResult};

const INTERNAL_TOKEN_HEADER: &str = "X-Internal-Token";

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/internal/turnier/v1/pug/presets", get(requests::presets))
        .route("/internal/turnier/v1/pug/requests", post(requests::create))
        .route(
            "/internal/turnier/v1/pug/requests/{request_id}/decision",
            post(requests::decide),
        )
        .route("/internal/turnier/v1/pug/sync", get(sync::sync))
        .route("/internal/turnier/v1/pug/anchors", post(anchors::upsert))
        .route(
            "/internal/turnier/v1/pug/tournaments/{tournament_id}/actions",
            post(actions::act),
        )
}

fn require_internal(headers: &HeaderMap, state: &AppState) -> PugResult<()> {
    let expected = state.config.discord_oauth_internal_api_token.trim();
    let supplied = headers
        .get(INTERNAL_TOKEN_HEADER)
        .and_then(|value| value.to_str().ok())
        .unwrap_or_default();
    if expected.is_empty() || supplied != expected {
        return Err(PugError::unauthorized());
    }
    Ok(())
}
