use axum::body::Bytes;
use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode};
use axum::Json;
use chrono::{DateTime, Duration, DurationRound, Utc};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use turnier_automatik::quick::{self, QuickPreset};
use turnier_core::{BracketFormat, MatchFormat, TournamentMode};

use crate::public::helpers::audit;
use crate::state::AppState;

use super::error::{PugError, PugResult};
use super::render::{self, RequestRow, REQUEST_COLUMNS};
use super::require_internal;
use super::wire::{id_text, parse_body, parse_path_id, snowflake, snowflake_list, truncate_chars};

const NAME_MAX: usize = 100;
const REASON_MAX: usize = 500;

#[derive(Debug, Serialize)]
struct PresetView {
    id: i64,
    preset_key: Option<String>,
    name: String,
    category: turnier_automatik::presets::Category,
    team_size: i64,
    team_formation: turnier_core::TeamFormation,
    match_format: MatchFormat,
    require_steam_link: bool,
    min_rank: Option<i32>,
    min_rank_label: Option<&'static str>,
    captain_pick_seconds: i32,
    checkin_lead_minutes: i32,
    description: Option<String>,
    sort_order: i32,
}

fn preset_view(preset: QuickPreset) -> PresetView {
    PresetView {
        id: preset.id,
        preset_key: preset.preset_key,
        name: preset.name,
        category: preset.category,
        team_size: preset.team_size,
        team_formation: preset.team_formation.effective(preset.invite_mode),
        match_format: preset.match_format,
        require_steam_link: preset.require_steam_link,
        min_rank: preset.min_rank,
        min_rank_label: preset
            .min_rank
            .and_then(|tier| turnier_steam::rank_name_for_tier(i64::from(tier))),
        captain_pick_seconds: preset.captain_pick_seconds,
        checkin_lead_minutes: preset.checkin_lead_minutes,
        description: preset.description_template,
        sort_order: preset.sort_order,
    }
}

pub async fn presets(State(state): State<AppState>, headers: HeaderMap) -> PugResult<Json<Value>> {
    require_internal(&headers, &state)?;
    let presets: Vec<PresetView> = quick::list_quick(&state.pool, true)
        .await?
        .into_iter()
        .map(preset_view)
        .collect();
    Ok(Json(json!({ "presets": presets })))
}

#[derive(Debug, Deserialize)]
struct CreateBody {
    #[serde(deserialize_with = "snowflake")]
    actor_id: i64,
    actor_name: Option<String>,
    preset_id: i64,
    start_at: String,
}

fn parse_start(raw: &str) -> PugResult<DateTime<Utc>> {
    DateTime::parse_from_rfc3339(raw.trim())
        .ok()
        .and_then(|time| {
            time.with_timezone(&Utc)
                .duration_trunc(Duration::minutes(1))
                .ok()
        })
        .ok_or_else(|| PugError::invalid("Die Startzeit konnte nicht gelesen werden."))
}

fn earliest_start(preset: &QuickPreset, now: DateTime<Utc>) -> DateTime<Utc> {
    now + Duration::minutes(i64::from(preset.checkin_lead_minutes.max(0)))
}

fn too_early_message(preset: &QuickPreset) -> String {
    format!(
        "Der Start muss mindestens {} Minuten in der Zukunft liegen, damit der Check-in rechtzeitig öffnen kann.",
        preset.checkin_lead_minutes.max(0)
    )
}

fn clean_name(name: Option<&str>) -> Option<String> {
    name.map(str::trim)
        .filter(|name| !name.is_empty())
        .map(|name| truncate_chars(name, NAME_MAX))
}

pub async fn create(
    State(state): State<AppState>,
    headers: HeaderMap,
    body: Bytes,
) -> PugResult<(StatusCode, Json<Value>)> {
    require_internal(&headers, &state)?;
    let body: CreateBody = parse_body(&body)?;
    let start_at = parse_start(&body.start_at)?;
    let mut conn = state.pool.acquire().await?;
    let preset = quick::get_quick(&mut conn, body.preset_id)
        .await?
        .filter(|preset| preset.active && preset.requestable)
        .ok_or_else(|| PugError::not_found("Diese Vorlage gibt es nicht."))?;
    if start_at < earliest_start(&preset, Utc::now()) {
        return Err(PugError::invalid(too_early_message(&preset)));
    }
    let inserted: Option<i64> = sqlx::query_scalar(
        "INSERT INTO turnier.pug_requests (preset_id, requested_by, requested_name, start_at) \
         VALUES ($1, $2, $3, $4) \
         ON CONFLICT (requested_by, start_at) WHERE state = 'pending' DO NOTHING \
         RETURNING id",
    )
    .bind(preset.id)
    .bind(body.actor_id)
    .bind(clean_name(body.actor_name.as_deref()))
    .bind(start_at)
    .fetch_optional(&mut *conn)
    .await?;
    let row = match inserted {
        Some(id) => load_request(&mut conn, id).await?,
        None => load_open_request(&mut conn, body.actor_id, start_at).await?,
    };
    let status = if inserted.is_some() {
        StatusCode::CREATED
    } else {
        StatusCode::OK
    };
    Ok((
        status,
        Json(json!({ "request": render::request_view(row)?, "created": inserted.is_some() })),
    ))
}

async fn load_request(conn: &mut sqlx::PgConnection, id: i64) -> PugResult<RequestRow> {
    sqlx::query_as::<_, RequestRow>(&format!("SELECT {REQUEST_COLUMNS} WHERE r.id = $1"))
        .bind(id)
        .fetch_optional(conn)
        .await?
        .ok_or_else(|| PugError::not_found("Diese Anfrage gibt es nicht."))
}

async fn load_open_request(
    conn: &mut sqlx::PgConnection,
    requested_by: i64,
    start_at: DateTime<Utc>,
) -> PugResult<RequestRow> {
    sqlx::query_as::<_, RequestRow>(&format!(
        "SELECT {REQUEST_COLUMNS} WHERE r.requested_by = $1 AND r.start_at = $2 \
         ORDER BY (r.state = 'pending') DESC, r.id DESC LIMIT 1"
    ))
    .bind(requested_by)
    .bind(start_at)
    .fetch_optional(conn)
    .await?
    .ok_or_else(PugError::internal)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Decision {
    Approve,
    Decline,
}

impl Decision {
    fn state(self) -> &'static str {
        match self {
            Self::Approve => "approved",
            Self::Decline => "declined",
        }
    }
}

#[derive(Debug, Deserialize)]
struct DecisionBody {
    #[serde(deserialize_with = "snowflake")]
    actor_id: i64,
    #[serde(default, deserialize_with = "snowflake_list")]
    role_ids: Vec<String>,
    decision: Decision,
    reason: Option<String>,
}

fn ensure_admin(state: &AppState, role_ids: &[String]) -> PugResult<()> {
    let admins = state.config.admin_role_ids();
    if role_ids.iter().any(|role| admins.contains(role)) {
        return Ok(());
    }
    Err(PugError::forbidden(
        "Nur das Orga-Team kann PUG-Anfragen annehmen oder ablehnen.",
    ))
}

fn decline_reason(reason: Option<&str>) -> PugResult<Option<String>> {
    let reason = reason.map(str::trim).filter(|reason| !reason.is_empty());
    if reason.is_some_and(|reason| reason.chars().count() > REASON_MAX) {
        return Err(PugError::invalid(
            "Die Begründung darf höchstens 500 Zeichen lang sein.",
        ));
    }
    Ok(reason.map(str::to_string))
}

pub async fn decide(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(raw_id): Path<String>,
    body: Bytes,
) -> PugResult<Json<Value>> {
    require_internal(&headers, &state)?;
    let request_id = parse_path_id(&raw_id)?;
    let body: DecisionBody = parse_body(&body)?;
    ensure_admin(&state, &body.role_ids)?;
    let reason = match body.decision {
        Decision::Decline => decline_reason(body.reason.as_deref())?,
        Decision::Approve => None,
    };
    let mut tx = state.pool.begin().await?;
    let row = sqlx::query_as::<_, RequestRow>(&format!(
        "SELECT {REQUEST_COLUMNS} WHERE r.id = $1 FOR UPDATE OF r"
    ))
    .bind(request_id)
    .fetch_optional(&mut *tx)
    .await?
    .ok_or_else(|| PugError::not_found("Diese Anfrage gibt es nicht."))?;
    if row.state != "pending" {
        tx.rollback().await?;
        return decided_answer(&state, row, body.decision).await;
    }
    let actor = id_text(body.actor_id);
    let tournament_id = match body.decision {
        Decision::Approve => Some(open_tournament(&mut tx, &row, body.actor_id).await?),
        Decision::Decline => None,
    };
    sqlx::query(
        "UPDATE turnier.pug_requests SET state = $2, decided_by = $3, decided_at = now(), \
         decline_reason = $4, tournament_id = $5, updated_at = now() WHERE id = $1",
    )
    .bind(request_id)
    .bind(body.decision.state())
    .bind(body.actor_id)
    .bind(&reason)
    .bind(tournament_id)
    .execute(&mut *tx)
    .await?;
    audit(
        &mut *tx,
        "pug_request_decision",
        Some(&actor),
        &json!({
            "request_id": request_id,
            "decision": body.decision.state(),
            "tournament_id": tournament_id,
        }),
    )
    .await?;
    tx.commit().await?;
    let mut conn = state.pool.acquire().await?;
    let row = load_request(&mut conn, request_id).await?;
    drop(conn);
    answer(&state, row).await
}

async fn decided_answer(
    state: &AppState,
    row: RequestRow,
    decision: Decision,
) -> PugResult<Json<Value>> {
    if row.state == decision.state() {
        return answer(state, row).await;
    }
    let request = render::request_view(row)?;
    Err(PugError::new(
        StatusCode::CONFLICT,
        "already_decided",
        "Über diese Anfrage wurde bereits anders entschieden.",
    )
    .with("request", json!(request)))
}

async fn answer(state: &AppState, row: RequestRow) -> PugResult<Json<Value>> {
    let tournament = match row.tournament_id {
        Some(id) => render::tournament_state(state, id).await?,
        None => None,
    };
    Ok(Json(json!({
        "request": render::request_view(row)?,
        "tournament": tournament,
    })))
}

struct Layout {
    mode: TournamentMode,
    bracket_format: BracketFormat,
}

fn layout(preset: &QuickPreset) -> Layout {
    if preset.match_format == MatchFormat::SingleMatch {
        return Layout {
            mode: TournamentMode::BracketOnly,
            bracket_format: BracketFormat::SingleElimination,
        };
    }
    Layout {
        mode: preset.tournament_mode,
        bracket_format: preset.bracket_format,
    }
}

async fn approvable_preset(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    row: &RequestRow,
) -> PugResult<QuickPreset> {
    let preset = quick::get_quick(tx, row.preset_id)
        .await?
        .filter(|preset| preset.active)
        .ok_or_else(|| PugError::closed("Diese Vorlage ist nicht mehr verfügbar."))?;
    if row.start_at < earliest_start(&preset, Utc::now()) {
        return Err(PugError::closed(
            "Der gewünschte Start liegt zu nah oder schon in der Vergangenheit. Bitte lehne die Anfrage mit einem Hinweis ab.",
        ));
    }
    preset
        .team_formation
        .check_invite_mode(preset.invite_mode)
        .map_err(PugError::closed)?;
    Ok(preset)
}

fn lobby_settings(preset: &QuickPreset) -> PugResult<Option<Value>> {
    let raw = crate::admin::serialize_lobby_settings(preset.lobby_settings_preset, None)
        .map_err(|error| PugError::closed(error.detail))?;
    raw.map(|raw| serde_json::from_str(&raw).map_err(|_| PugError::internal()))
        .transpose()
}

async fn open_tournament(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    row: &RequestRow,
    actor_id: i64,
) -> PugResult<i64> {
    turnier_scheduler::acquire_tournament_schedule_lock(tx).await?;
    let preset = approvable_preset(tx, row).await?;
    let layout = layout(&preset);
    let start_at = row.start_at;
    let checkin_start = start_at - Duration::minutes(i64::from(preset.checkin_lead_minutes.max(0)));
    let bracket_start = (layout.mode == TournamentMode::BracketOnly).then_some(start_at);
    let tournament_id: i64 = sqlx::query_scalar(
        "INSERT INTO turnier.tournaments \
         (name, status, description, team_size, bracket_format, registration_start, \
          registration_end, checkin_start, group_phase_start, bracket_start, created_by, \
          created_at, updated_at, invite_mode, tournament_mode, tournament_game_mode, \
          auto_lobby_enabled, exclude_from_leaderboard, is_test, reminder_offsets, rules, \
          series_format, final_series_format, match_objective, no_show_grace_minutes, \
          start_reminder_offsets, lobby_settings, source, tournament_mode_auto, bench_slots, \
          require_steam_link, min_rank, team_formation, match_format, captain_pick_seconds, \
          discord_mirror, preset_id) \
         VALUES ($1, 'registration', $2, $3, $4, now(), $5, $6, $5, $7, $8, now(), now(), \
                 $9, $10, $11, $12, $13, false, $14, $15, $16, $17, $18, 10, $19, $20, \
                 'pug_request', false, $21, $22, $23, $24, $25, $26, true, $27) \
         RETURNING id",
    )
    .bind(&preset.name)
    .bind(&preset.description_template)
    .bind(preset.team_size)
    .bind(layout.bracket_format)
    .bind(start_at)
    .bind(checkin_start)
    .bind(bracket_start)
    .bind(actor_id)
    .bind(preset.invite_mode)
    .bind(layout.mode)
    .bind(preset.tournament_game_mode)
    .bind(preset.auto_lobby_enabled)
    .bind(preset.exclude_from_leaderboard)
    .bind(&preset.reminder_offsets)
    .bind(&preset.rules)
    .bind(preset.series_format)
    .bind(if preset.match_format == MatchFormat::SingleMatch {
        None
    } else {
        preset.final_series_format
    })
    .bind(&preset.match_objective)
    .bind(&preset.start_reminder_offsets)
    .bind(lobby_settings(&preset)?)
    .bind(preset.bench_slots)
    .bind(preset.require_steam_link)
    .bind(preset.min_rank)
    .bind(preset.team_formation)
    .bind(preset.match_format)
    .bind(preset.captain_pick_seconds)
    .bind(preset.id)
    .fetch_one(&mut **tx)
    .await?;
    turnier_scheduler::ensure_start_gap(tx, tournament_id).await?;
    audit(
        &mut **tx,
        "tournament_create",
        Some(&id_text(actor_id)),
        &json!({
            "tournament_id": tournament_id,
            "name": preset.name,
            "source": "pug_request",
            "request_id": row.id,
        }),
    )
    .await?;
    Ok(tournament_id)
}
