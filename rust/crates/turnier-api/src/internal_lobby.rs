use axum::extract::State;
use axum::http::HeaderMap;
use axum::routing::post;
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::{json, Value};
use turnier_auth::roles::RoleSets;
use turnier_match::MatchKind;

use crate::admin::steam_ops;
use crate::error::{WebError, WebResult};
use crate::internal_automatik::require_internal;
use crate::state::AppState;

pub const ROUTE: &str = "/internal/turnier/v1/matches/lobby";

pub fn router() -> Router<AppState> {
    Router::new().route(ROUTE, post(create_lobby))
}

#[derive(Debug, Deserialize)]
struct LobbyBody {
    match_kind: String,
    tournament_id: i64,
    match_id: i64,
    actor_id: String,
    role_ids: Vec<String>,
}

async fn create_lobby(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<LobbyBody>,
) -> WebResult<Json<Value>> {
    require_internal(&headers, &state)?;
    if !RoleSets::from_config(&state.config).is_mod(&body.role_ids) {
        return Err(WebError::forbidden(
            "Nur Mods können eine Turnier-Lobby erstellen.",
        ));
    }
    let kind = parse_kind(&body.match_kind)?;
    let existing =
        turnier_match::repo::get_match(&state.pool, kind, body.tournament_id, body.match_id)
            .await?;
    if let Some(code) = existing.party_code.filter(|code| !code.trim().is_empty()) {
        return Ok(Json(json!({ "created": false, "party_code": code })));
    }
    let Json(result) = steam_ops::create_lobby(
        &state,
        kind,
        body.tournament_id,
        body.match_id,
        &body.actor_id,
    )
    .await?;
    Ok(Json(json!({
        "created": true,
        "party_code": result.get("party_code"),
    })))
}

fn parse_kind(raw: &str) -> WebResult<MatchKind> {
    match raw {
        "bracket" => Ok(MatchKind::Bracket),
        "group" => Ok(MatchKind::Group),
        _ => Err(WebError::bad_request("Unbekannte Match-Art.")),
    }
}
