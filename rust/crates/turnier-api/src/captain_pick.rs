use std::collections::{HashMap, HashSet};
use std::time::Duration;

use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::{json, Value};
use turnier_engine::{
    captain_pick_view, completed_pick_sessions_in_checkin, finalize_checkin, overdue_pick_sessions,
    resolve_overdue_pick, submit_captain_pick, CaptainPickView, FinalizeCheckinParams,
    FinalizeCheckinResult, PickError, PickOutcome, PickRequest, PickSessionState,
};

use crate::error::{WebError, WebResult};
use crate::extract::{AuthUser, OptionalUser};
use crate::state::AppState;

pub fn router() -> Router<AppState> {
    Router::new()
        .route(
            "/api/tournaments/{tournament_id}/captain-pick",
            get(captain_pick_route),
        )
        .route(
            "/api/tournaments/{tournament_id}/captain-pick/picks",
            post(submit_pick_route),
        )
}

pub(crate) async fn submit_pick(
    state: &AppState,
    request: PickRequest,
) -> Result<PickOutcome, PickError> {
    let outcome = submit_captain_pick(&state.pool, request).await?;
    if let PickOutcome::Completed(_) = outcome {
        if let Err(error) = complete_captain_pick(state, request.tournament_id).await {
            tracing::warn!(
                tournament_id = request.tournament_id,
                detail = %error.detail,
                "Abschluss nach Captain-Wahl fehlgeschlagen, der Ticker versucht es erneut"
            );
        }
    }
    Ok(outcome)
}

pub(crate) async fn complete_captain_pick(
    state: &AppState,
    tournament_id: i64,
) -> WebResult<FinalizeCheckinResult> {
    let result = finalize_checkin(
        &state.pool,
        tournament_id,
        FinalizeCheckinParams {
            confirm: true,
            advance_to_group_phase: true,
            ..Default::default()
        },
    )
    .await?;
    if let Some(entered) = result.entered_status {
        let match_manager = state.match_manager.clone();
        tokio::spawn(async move {
            turnier_scheduler::schedule_lobbies_best_effort(&match_manager, tournament_id, entered)
                .await;
        });
    }
    Ok(result)
}

pub(crate) fn pick_error(error: PickError) -> WebError {
    match error {
        PickError::Tournament(inner) => inner.into(),
        other => {
            let status =
                StatusCode::from_u16(other.status()).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR);
            WebError::new(status, other.message())
        }
    }
}

pub fn spawn_captain_pick_worker(state: AppState) {
    tokio::spawn(async move {
        let mut interval = tokio::time::interval(Duration::from_secs(
            state.config.scheduler.lobby_tick_seconds.max(1),
        ));
        interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        let mut failing = HashSet::new();
        loop {
            interval.tick().await;
            process_captain_pick_tick(&state, &mut failing).await;
        }
    });
}

pub async fn process_captain_pick_once(state: &AppState) -> usize {
    process_captain_pick_tick(state, &mut HashSet::new()).await
}

async fn process_captain_pick_tick(state: &AppState, failing: &mut HashSet<i64>) -> usize {
    let mut handled = 0;
    match overdue_pick_sessions(&state.pool).await {
        Ok(ids) => {
            for tournament_id in ids {
                match resolve_overdue_pick(&state.pool, tournament_id).await {
                    Ok(Some(_)) => handled += 1,
                    Ok(None) => {}
                    Err(error) => {
                        if failing.insert(-tournament_id) {
                            tracing::warn!(tournament_id, %error, "Captain-Pick-Zeitablauf fehlgeschlagen");
                        }
                        continue;
                    }
                }
                failing.remove(&-tournament_id);
            }
        }
        Err(error) => tracing::warn!(%error, "Captain-Pick-Ticker konnte nicht lesen"),
    }
    match completed_pick_sessions_in_checkin(&state.pool).await {
        Ok(ids) => {
            for tournament_id in ids {
                match complete_captain_pick(state, tournament_id).await {
                    Ok(_) => {
                        failing.remove(&tournament_id);
                        handled += 1;
                    }
                    Err(error) => {
                        if failing.insert(tournament_id) {
                            tracing::warn!(
                                tournament_id,
                                detail = %error.detail,
                                "Abschluss nach Captain-Wahl fehlgeschlagen"
                            );
                        }
                    }
                }
            }
        }
        Err(error) => tracing::warn!(%error, "Captain-Pick-Ticker konnte nicht lesen"),
    }
    handled
}

fn viewer_json(view: &CaptainPickView, viewer: Option<&str>) -> Value {
    let Some(viewer) = viewer else {
        return Value::Null;
    };
    let captain_team = view
        .teams
        .iter()
        .find(|team| team.captain_id == viewer)
        .map(|team| team.team_id);
    let member_team = view
        .teams
        .iter()
        .find(|team| team.members.iter().any(|member| member == viewer))
        .map(|team| team.team_id);
    let team_id = captain_team.or(member_team);
    let my_turn = view.state == PickSessionState::Active
        && captain_team.is_some()
        && captain_team == view.team_on_turn;
    json!({
        "is_captain": captain_team.is_some(),
        "team_id": team_id,
        "my_turn": my_turn,
    })
}

fn captain_pick_body(view: Option<&CaptainPickView>, viewer: Option<&str>) -> Value {
    let Some(view) = view else {
        return json!({ "captain_pick": Value::Null, "viewer": Value::Null, "players": [] });
    };
    let keys: HashMap<&str, String> = view
        .players
        .iter()
        .map(|player| (player.discord_id.as_str(), player.signup_id.to_string()))
        .collect();
    let public_name = |name: &str, discord_id: &str| {
        if name == discord_id {
            "Unbekannt".to_string()
        } else {
            name.to_string()
        }
    };
    let players: Vec<_> = view
        .players
        .iter()
        .map(|player| {
            json!({
                "player_key": player.signup_id.to_string(),
                "display_name": public_name(&player.display_name, &player.discord_id),
                "rank_label": player.rank_label,
            })
        })
        .collect();
    let teams: Vec<_> = view
        .teams
        .iter()
        .map(|team| {
            let members: Vec<_> = team
                .members
                .iter()
                .filter_map(|id| keys.get(id.as_str()))
                .collect();
            let name = team.name.replace(&team.captain_id, "Unbekannt");
            json!({
                "team_id": team.team_id,
                "name": name,
                "captain_key": keys.get(team.captain_id.as_str()),
                "members": members,
                "rank_sum": team.rank_sum,
            })
        })
        .collect();
    let pool: Vec<_> = view
        .pool
        .iter()
        .filter_map(|player| {
            let key = keys.get(player.discord_id.as_str())?;
            Some(json!({
                "player_key": key,
                "display_name": public_name(&player.display_name, &player.discord_id),
                "rank_label": player.rank_label,
                "score": player.score,
            }))
        })
        .collect();
    let picks: Vec<_> = view
        .picks
        .iter()
        .filter_map(|pick| {
            let key = keys.get(pick.discord_id.as_str())?;
            Some(json!({
                "turn_index": pick.turn_index,
                "team_id": pick.team_id,
                "player_key": key,
                "source": pick.source,
            }))
        })
        .collect();
    json!({
        "captain_pick": {
            "state": view.state,
            "turn_index": view.turn_index,
            "total_turns": view.total_turns,
            "deadline": view.deadline,
            "pick_seconds": view.pick_seconds,
            "team_on_turn": view.team_on_turn,
            "teams": teams,
            "pool": pool,
            "picks": picks,
        },
        "viewer": viewer_json(view, viewer),
        "players": players,
    })
}

async fn captain_pick_route(
    State(state): State<AppState>,
    OptionalUser(user): OptionalUser,
    Path(tournament_id): Path<i64>,
) -> WebResult<Json<Value>> {
    let view = captain_pick_view(&state.pool, tournament_id).await?;
    let viewer = user.as_ref().map(|user| user.discord_id.as_str());
    Ok(Json(captain_pick_body(view.as_ref(), viewer)))
}

#[derive(Deserialize)]
struct PickBody {
    player_key: String,
    turn_index: i64,
}

async fn submit_pick_route(
    State(state): State<AppState>,
    AuthUser(user): AuthUser,
    Path(tournament_id): Path<i64>,
    Json(body): Json<PickBody>,
) -> WebResult<Json<Value>> {
    let actor = user
        .discord_id
        .parse::<i64>()
        .map_err(|_| WebError::forbidden("Du bist gerade nicht am Zug."))?;
    let signup_id = body
        .player_key
        .parse::<i64>()
        .ok()
        .filter(|id| *id > 0)
        .ok_or_else(|| WebError::bad_request("Ungültige Spieler-ID"))?;
    let player = sqlx::query_scalar::<_, Option<i64>>(
        "SELECT p.discord_id FROM turnier.captain_pick_sessions d \
         LEFT JOIN turnier.captain_pick_pool p ON p.tournament_id = d.tournament_id AND p.signup_id = $2 \
         WHERE d.tournament_id = $1",
    )
    .bind(tournament_id)
    .bind(signup_id)
    .fetch_optional(&state.pool)
    .await?
    .ok_or_else(|| pick_error(PickError::NoSession))?
    .ok_or_else(|| pick_error(PickError::PlayerUnavailable))?;
    let outcome = submit_pick(
        &state,
        PickRequest {
            tournament_id,
            actor_discord_id: actor,
            player_discord_id: player,
            turn_index: body.turn_index,
        },
    )
    .await
    .map_err(pick_error)?;
    let view = match outcome {
        PickOutcome::Completed(_) => captain_pick_view(&state.pool, tournament_id)
            .await?
            .unwrap_or_else(|| outcome.into_view()),
        other => other.into_view(),
    };
    Ok(Json(captain_pick_body(
        Some(&view),
        Some(user.discord_id.as_str()),
    )))
}
