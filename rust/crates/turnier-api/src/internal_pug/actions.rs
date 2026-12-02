use axum::body::Bytes;
use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode};
use axum::Json;
use serde::Deserialize;
use serde_json::{json, Value};
use turnier_engine::{PickError, PickRequest};

use crate::public::signups::{self, CheckinOutcome, Member, MutationError, Refusal, NOT_SIGNED_UP};
use crate::state::AppState;

use super::error::{PugError, PugResult};
use super::render;
use super::require_internal;
use super::wire::{optional_snowflake, parse_body, parse_path_id, snowflake};

#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Action {
    Signup,
    Withdraw,
    Checkin,
    Pick,
}

#[derive(Debug, Deserialize)]
struct ActionBody {
    #[serde(deserialize_with = "snowflake")]
    actor_id: i64,
    actor_name: Option<String>,
    action: Action,
    #[serde(default, deserialize_with = "optional_snowflake")]
    player_id: Option<i64>,
    turn_index: Option<i64>,
}

struct Mirror {
    solo: bool,
    web_url: String,
}

async fn mirror(state: &AppState, tournament_id: i64) -> PugResult<Mirror> {
    let solo: Option<bool> = sqlx::query_scalar(
        "SELECT invite_mode IS NOT DISTINCT FROM 'solo_only' FROM turnier.tournaments \
         WHERE id = $1 AND discord_mirror AND status <> 'archived'",
    )
    .bind(tournament_id)
    .fetch_optional(&state.pool)
    .await?;
    let solo = solo.ok_or_else(|| PugError::not_found("Dieses Turnier gibt es nicht."))?;
    Ok(Mirror {
        solo,
        web_url: render::web_url(state, tournament_id),
    })
}

fn refusal(error: MutationError, web_url: &str) -> PugError {
    let status = error.error.status;
    let detail = error.error.detail;
    match error.refusal {
        Refusal::Consent => PugError::new(
            StatusCode::FORBIDDEN,
            "consent_required",
            format!("Bitte bestätige zuerst auf der Website die Turnierbedingungen: {web_url}"),
        ),
        Refusal::SteamLink => PugError::new(StatusCode::FORBIDDEN, "steam_link_required", detail),
        Refusal::Rank => PugError::new(StatusCode::FORBIDDEN, "rank_too_low", detail),
        Refusal::Closed => PugError::closed(detail),
        Refusal::Other => crate::error::WebError { status, detail }.into(),
    }
}

fn website_only(web_url: &str) -> PugError {
    PugError::new(
        StatusCode::CONFLICT,
        "website_only",
        format!("Die Team-Anmeldung läuft über die Website: {web_url}"),
    )
    .with("web_url", json!(web_url))
}

fn pick_error(error: PickError) -> PugError {
    if let PickError::Tournament(inner) = error {
        return inner.into();
    }
    let status = StatusCode::from_u16(error.status()).unwrap_or(StatusCode::CONFLICT);
    PugError::new(status, error.code(), error.message())
}

pub async fn act(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(raw_id): Path<String>,
    body: Bytes,
) -> PugResult<Json<Value>> {
    require_internal(&headers, &state)?;
    let tournament_id = parse_path_id(&raw_id)?;
    let body: ActionBody = parse_body(&body)?;
    let mirror = mirror(&state, tournament_id).await?;
    let member = Member {
        discord_id: body.actor_id,
        name: body.actor_name.clone(),
    };
    match body.action {
        Action::Signup | Action::Withdraw if !mirror.solo => {
            return Err(website_only(&mirror.web_url));
        }
        Action::Signup => {
            signups::signup_member(&state, tournament_id, &member)
                .await
                .map_err(|error| refusal(error, &mirror.web_url))?;
        }
        Action::Withdraw => {
            signups::withdraw_member(&state, tournament_id, &member)
                .await
                .map_err(|error| refusal(error, &mirror.web_url))?;
        }
        Action::Checkin => {
            let outcome = signups::checkin_member(&state, tournament_id, &member)
                .await
                .map_err(|error| refusal(error, &mirror.web_url))?;
            if outcome == CheckinOutcome::NotSignedUp {
                return Err(PugError::forbidden(NOT_SIGNED_UP));
            }
        }
        Action::Pick => pick(&state, tournament_id, &body).await?,
    }
    let tournament = render::tournament_state(&state, tournament_id)
        .await?
        .ok_or_else(|| PugError::not_found("Dieses Turnier gibt es nicht."))?;
    Ok(Json(json!({ "ok": true, "tournament": tournament })))
}

async fn pick(state: &AppState, tournament_id: i64, body: &ActionBody) -> PugResult<()> {
    let (Some(player_id), Some(turn_index)) = (body.player_id, body.turn_index) else {
        return Err(PugError::invalid(
            "Für eine Wahl werden player_id und turn_index gebraucht.",
        ));
    };
    crate::captain_pick::submit_pick(
        state,
        PickRequest {
            tournament_id,
            actor_discord_id: body.actor_id,
            player_discord_id: player_id,
            turn_index,
        },
    )
    .await
    .map_err(pick_error)?;
    Ok(())
}
