//! Turnier-CRUD + Status-Maschine (portiert die Tournament-Endpunkte aus
//! `admin_routes.py`). Statuswechsel laufen über
//! [`turnier_scheduler::advance_tournament_status`] mit `source="manual"`.

use std::collections::BTreeMap;

use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::routing::{get, post};
use axum::{Json, Router};
use serde_json::{json, Value};
use sqlx::{Postgres, QueryBuilder, Row};

use turnier_core::{
    AdminTournamentSummary, BracketFormat, InviteMode, LobbySettingsPreset, MatchFormat, Patch,
    TeamFormation, Tournament, TournamentCreate, TournamentDetail, TournamentMode,
    TournamentStatus, TournamentUpdate,
};
use turnier_engine::league::DEFAULT_SLOT_MINUTES;
use turnier_engine::{
    assign_random_teams_with_profiles, generate_bracket_in_tx, initial_tournament_mode,
    league_slot_minutes_in_tx, reschedule_league_plan_in_tx, unassigned_signup_discord_ids,
    valid_next_statuses, valid_next_statuses_for_mode, NoShuffle, PROVISIONAL_AUTO_MODE,
};

use crate::db;
use crate::error::{WebError, WebResult};
use crate::extract::{AdminUser, ModUser};
use crate::state::AppState;

use super::helpers::{
    audit, delete_group_phase_tree, delete_tournament_tree, group_phase_has_played_matches,
    load_tournament_or_404, serialize_lobby_settings, serialize_reminder_offsets,
};
use super::loaders::{
    load_bracket_matches, load_groups_for_tournament, load_mini_groups_for_tournament,
    load_signups_for_tournament, load_teams_for_tournament,
};
use super::tournament_row::{load_admin_tournament_summaries, load_tournament_dto};

/// Router der Turnier-CRUD- und Status-Endpunkte.
pub fn router() -> Router<AppState> {
    Router::new()
        .route(
            "/api/admin/tournaments",
            get(list_tournaments).post(create_tournament),
        )
        .route(
            "/api/admin/tournaments/{tournament_id}",
            get(get_tournament)
                .put(update_tournament)
                .delete(delete_tournament),
        )
        .route(
            "/api/admin/tournaments/{tournament_id}/mini-groups",
            get(get_mini_groups),
        )
        .route(
            "/api/admin/tournaments/{tournament_id}/auto-lobby/run",
            post(run_auto_lobby),
        )
        .route(
            "/api/admin/tournaments/{tournament_id}/open-checkin",
            post(open_checkin),
        )
        .route(
            "/api/admin/tournaments/{tournament_id}/revert-checkin",
            post(revert_checkin),
        )
        .route(
            "/api/admin/tournaments/{tournament_id}/advance",
            post(advance_tournament),
        )
}

async fn list_tournaments(
    State(state): State<AppState>,
    _mod: ModUser,
) -> WebResult<Json<Vec<AdminTournamentSummary>>> {
    Ok(Json(load_admin_tournament_summaries(&state.pool).await?))
}

async fn get_tournament(
    State(state): State<AppState>,
    _mod: ModUser,
    Path(tournament_id): Path<i64>,
) -> WebResult<Json<TournamentDetail>> {
    let tournament = load_tournament_dto(&state.pool, tournament_id).await?;
    let teams = load_teams_for_tournament(&state, tournament_id).await?;
    let groups = load_groups_for_tournament(&state.pool, tournament_id).await?;
    let bracket_matches = load_bracket_matches(&state.pool, tournament_id).await?;
    let mini_groups = load_mini_groups_for_tournament(&state.pool, tournament_id).await?;
    let signups = load_signups_for_tournament(&state, tournament_id).await?;
    let names = crate::public::helpers::participant_names(&state.pool, tournament_id).await?;
    let guest_ids = guest_participant_ids(&teams, &signups);
    let checked_in_ids = load_checked_in_ids(&state.pool, tournament_id).await?;
    let attempts =
        turnier_match::lobby_attempts::recent_for_tournament(&state.pool, tournament_id).await?;
    let retry = turnier_match::lobby_attempts::retry_mode(
        tournament.auto_lobby_enabled,
        tournament.is_test,
        tournament.tournament_mode == TournamentMode::League
            && tournament.status == TournamentStatus::GroupPhase,
    );
    let auto_lobby_notices =
        turnier_match::lobby_attempts::notices(&attempts, retry, turnier_core::now_utc());
    Ok(Json(TournamentDetail {
        qualifiers_per_group: crate::public::helpers::qualifiers_per_group(
            tournament.tournament_mode,
        ),
        tournament,
        teams,
        groups,
        bracket_matches,
        mini_groups,
        signups,
        guest_ids,
        duplicate_name_ids: crate::public::helpers::duplicate_name_ids(&names),
        checked_in_ids,
        auto_lobby_notices,
    }))
}

async fn load_checked_in_ids(pool: &sqlx::PgPool, tournament_id: i64) -> WebResult<Vec<String>> {
    let ids: Vec<i64> = sqlx::query_scalar(
        r#"SELECT discord_id FROM turnier."tournament_checkins" WHERE tournament_id = $1 ORDER BY discord_id"#,
    )
    .bind(tournament_id)
    .fetch_all(pool)
    .await?;
    Ok(ids.into_iter().map(db::discord_id_to_string).collect())
}

fn guest_participant_ids(
    teams: &[turnier_core::Team],
    signups: &[turnier_core::TournamentSignup],
) -> Vec<String> {
    let mut ids: Vec<String> = teams
        .iter()
        .flat_map(|team| team.members.iter().map(|member| member.discord_id.clone()))
        .chain(signups.iter().map(|signup| signup.discord_id.clone()))
        .filter(|id| turnier_core::ids::is_guest_participant_id(id))
        .collect();
    ids.sort_unstable();
    ids.dedup();
    ids
}

async fn get_mini_groups(
    State(state): State<AppState>,
    _mod: ModUser,
    Path(tournament_id): Path<i64>,
) -> WebResult<Json<Vec<Value>>> {
    load_tournament_or_404(&state.pool, tournament_id).await?;
    let mini_groups = load_mini_groups_for_tournament(&state.pool, tournament_id).await?;
    let bracket_matches = load_bracket_matches(&state.pool, tournament_id).await?;

    // Bracket-Matches nach mini_group_id gruppieren.
    let mut by_group: BTreeMap<i64, Vec<Value>> = BTreeMap::new();
    for m in &bracket_matches {
        if let Some(gid) = m.mini_group_id {
            by_group
                .entry(gid)
                .or_default()
                .push(serde_json::to_value(m).unwrap_or_default());
        }
    }

    let out = mini_groups
        .into_iter()
        .map(|mg| {
            let matches = by_group.get(&mg.id).cloned().unwrap_or_default();
            let mut obj = serde_json::to_value(&mg).unwrap_or_default();
            if let Value::Object(map) = &mut obj {
                map.insert("matches".to_string(), Value::Array(matches));
            }
            obj
        })
        .collect();
    Ok(Json(out))
}

async fn run_auto_lobby(
    State(state): State<AppState>,
    _mod: ModUser,
    Path(tournament_id): Path<i64>,
) -> WebResult<Json<turnier_match::AutoLobbyRun>> {
    load_tournament_or_404(&state.pool, tournament_id).await?;
    let run = state
        .match_manager
        .schedule_auto_lobbies_for_tournament(tournament_id)
        .await?;
    Ok(Json(run))
}

async fn ensure_bench_fits(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    tournament_id: i64,
    bench_slots: i64,
) -> WebResult<()> {
    let largest: Option<i64> = sqlx::query_scalar(
        r#"SELECT MAX(bench) FROM (
             SELECT COUNT(*) AS bench FROM turnier."team_members" tm
             JOIN turnier."teams" t ON t.id = tm.team_id
             WHERE t.tournament_id = $1 AND tm.is_bench
             GROUP BY tm.team_id
         ) counts"#,
    )
    .bind(tournament_id)
    .fetch_one(&mut **tx)
    .await?;
    if largest.unwrap_or(0) > bench_slots {
        return Err(WebError::conflict(
            "Ein Team hat mehr Ersatzspieler als das neue Limit. Verschiebe oder entferne sie zuerst.",
        ));
    }
    Ok(())
}

async fn create_tournament(
    State(state): State<AppState>,
    ModUser(user): ModUser,
    Json(body): Json<TournamentCreate>,
) -> WebResult<(StatusCode, Json<Tournament>)> {
    let body = body.validated().map_err(WebError::bad_request)?;

    let lobby_settings =
        serialize_lobby_settings(body.lobby_settings_preset, body.lobby_settings.as_ref())?;
    let lobby_settings = optional_jsonb(lobby_settings.as_deref())?;
    let reminder_offsets = jsonb(serialize_reminder_offsets(&body.reminder_offsets))?;
    let start_reminder_offsets = jsonb(serialize_reminder_offsets(&body.start_reminder_offsets))?;

    let (tournament_mode, tournament_mode_auto) =
        initial_tournament_mode(body.force_tournament_mode);

    let mut tx = state.pool.begin().await?;
    turnier_scheduler::acquire_tournament_schedule_lock(&mut tx).await?;
    if let Some(preset_id) = body.preset_id {
        ensure_quick_preset(&mut tx, preset_id).await?;
    }

    let tournament_id: i64 = sqlx::query_scalar(
        r#"INSERT INTO turnier."tournaments"
         (name, status, description, team_size, bracket_format, registration_start, registration_end,
          checkin_start, group_phase_start, bracket_start, created_by, created_at, updated_at,
          invite_mode, invite_window_start, invite_window_end, tournament_mode, tournament_game_mode,
          auto_lobby_enabled, exclude_from_leaderboard, is_test, reminder_offsets, rules,
          series_format, final_series_format, match_objective, no_show_grace_minutes,
          start_reminder_offsets, lobby_settings, source, tournament_mode_auto, bench_slots, require_steam_link, min_rank,
          team_formation, match_format, captain_pick_seconds, discord_mirror, preset_id)
         VALUES ($1, 'draft', $2, $3, $4, $5::timestamptz, $6::timestamptz, $7::timestamptz,
                 $8::timestamptz, $9::timestamptz, $10, now(), now(), $11,
                 $12::timestamptz, $13::timestamptz, $14, $15, $16, $17, $18,
                 $19, $20, $21, $22, $23, $24, $25, $26,
                 CASE WHEN $35::BIGINT IS NULL THEN 'manual' ELSE 'quick_preset' END,
                 $27, $28, $29, $30, $31, $32, $33, $34, $35)
         RETURNING id"#,
    )
    .bind(&body.name)
    .bind(&body.description)
    .bind(body.team_size)
    .bind(body.bracket_format)
    .bind(&body.registration_start)
    .bind(&body.registration_end)
    .bind(&body.checkin_start)
    .bind(&body.group_phase_start)
    .bind(&body.bracket_start)
    .bind(db::parse_actor_id(&user.discord_id)?)
    .bind(body.invite_mode)
    .bind(&body.invite_window_start)
    .bind(&body.invite_window_end)
    .bind(tournament_mode)
    .bind(body.tournament_game_mode)
    .bind(body.auto_lobby_enabled)
    .bind(body.exclude_from_leaderboard)
    .bind(body.is_test)
    .bind(reminder_offsets)
    .bind(&body.rules)
    .bind(body.series_format)
    .bind(body.final_series_format)
    .bind(&body.match_objective)
    .bind(body.no_show_grace_minutes)
    .bind(start_reminder_offsets)
    .bind(lobby_settings)
    .bind(tournament_mode_auto)
    .bind(body.bench_slots)
    .bind(body.require_steam_link)
    .bind(body.min_rank.map(|rank| rank as i32))
    .bind(
        body.team_formation
            .unwrap_or_else(|| turnier_core::tournament::default_team_formation(body.invite_mode)),
    )
    .bind(body.match_format)
    .bind(body.captain_pick_seconds as i32)
    .bind(body.discord_mirror)
    .bind(body.preset_id)
    .fetch_one(&mut *tx)
    .await?;
    ensure_registration_window(&mut tx, tournament_id).await?;
    turnier_scheduler::ensure_start_gap(&mut tx, tournament_id).await?;

    audit(
        &mut *tx,
        "tournament_create",
        &user.discord_id,
        json!({ "tournament_id": tournament_id, "name": body.name }),
    )
    .await?;
    tx.commit().await?;

    let dto = load_tournament_dto(&state.pool, tournament_id).await?;

    // Benachrichtigung aller Profile bei Nicht-Test (best-effort).
    if !body.is_test {
        let profile_ids: Vec<i64> =
            sqlx::query_scalar(r#"SELECT DISTINCT discord_id FROM turnier."user_profiles""#)
                .fetch_all(&state.pool)
                .await
                .unwrap_or_default();
        let profile_ids: Vec<String> = profile_ids
            .into_iter()
            .map(db::discord_id_to_string)
            .filter(|s| !s.is_empty())
            .collect();
        if let Err(err) = state
            .notifier
            .notify_users(
                &profile_ids,
                turnier_discord::NotificationEvent::TournamentNews,
                &format!("Ein neues Turnier wurde angelegt: `{}`.", body.name),
            )
            .await
        {
            tracing::error!(tournament_id, error = %err, "Tournament-News-Benachrichtigung fehlgeschlagen");
        }
    }

    Ok((StatusCode::CREATED, Json(dto)))
}

async fn ensure_quick_preset(conn: &mut sqlx::PgConnection, preset_id: i64) -> WebResult<()> {
    let preset = turnier_automatik::quick::get_quick(conn, preset_id).await?;
    if preset.is_some_and(|preset| preset.active) {
        return Ok(());
    }
    Err(WebError::bad_request(
        "Diese Vorlage gibt es nicht oder sie ist deaktiviert.",
    ))
}

struct PugSettingsPatch {
    invite_mode: InviteMode,
    team_formation: TeamFormation,
    match_format: MatchFormat,
    team_size: i64,
}

type PugUpdate = (&'static str, Value, PatchBind);

impl PugSettingsPatch {
    fn from_row(row: &sqlx::postgres::PgRow) -> WebResult<Self> {
        Ok(Self {
            invite_mode: row.try_get("invite_mode")?,
            team_formation: row.try_get("team_formation")?,
            match_format: row.try_get("match_format")?,
            team_size: row.try_get("team_size")?,
        })
    }

    fn updates(
        &self,
        body: &TournamentUpdate,
        status: TournamentStatus,
        pending: &[(&'static str, PatchBind)],
    ) -> WebResult<Vec<PugUpdate>> {
        let mut out: Vec<PugUpdate> = Vec::new();
        let invite_mode = body.invite_mode.unwrap_or(self.invite_mode);
        let formation = match body.team_formation {
            Some(value) => {
                value
                    .check_invite_mode(invite_mode)
                    .map_err(WebError::bad_request)?;
                Some(value)
            }
            None if invite_mode != self.invite_mode
                && self.team_formation.check_invite_mode(invite_mode).is_err() =>
            {
                Some(turnier_core::tournament::default_team_formation(
                    invite_mode,
                ))
            }
            None => None,
        };
        let formation_changes = formation.is_some_and(|value| value != self.team_formation);
        let format_changes = body
            .match_format
            .is_some_and(|value| value != self.match_format);
        if (formation_changes || format_changes)
            && !matches!(
                status,
                TournamentStatus::Draft | TournamentStatus::Registration
            )
        {
            return Err(WebError::bad_request(
                "Teambildung und Spielformat lassen sich nur vor dem Check-in ändern.",
            ));
        }
        turnier_core::tournament::check_captain_team_size(
            formation.unwrap_or(self.team_formation),
            body.team_size.unwrap_or(self.team_size),
        )
        .map_err(WebError::bad_request)?;
        if let Some(value) = formation {
            let text = serde_value_str(&value);
            out.push(("team_formation", json!(text), PatchBind::Text(Some(text))));
        }
        let match_format = body.match_format.unwrap_or(self.match_format);
        if let Some(value) = body.match_format {
            let text = serde_value_str(&value);
            out.push(("match_format", json!(text), PatchBind::Text(Some(text))));
        }
        if match_format == MatchFormat::SingleMatch {
            out.extend(single_match_layout(body, pending)?);
        }
        if let Some(value) = body.captain_pick_seconds {
            out.push((
                "captain_pick_seconds",
                json!(value),
                PatchBind::I64(Some(value)),
            ));
        }
        if let Some(value) = body.discord_mirror {
            out.push(("discord_mirror", json!(value), PatchBind::Bool(value)));
        }
        Ok(out)
    }
}

fn single_match_layout(
    body: &TournamentUpdate,
    pending: &[(&'static str, PatchBind)],
) -> WebResult<Vec<PugUpdate>> {
    let wrong_mode = matches!(body.force_tournament_mode, Patch::Null)
        || matches!(body.force_tournament_mode, Patch::Value(mode) if mode != TournamentMode::BracketOnly);
    let wrong_bracket = body
        .bracket_format
        .is_some_and(|format| format != BracketFormat::SingleElimination);
    if wrong_mode || wrong_bracket {
        return Err(WebError::bad_request(
            "Ein Einzelmatch läuft immer als K.-o.-Spiel zwischen zwei Teams.",
        ));
    }
    let already = |column: &str| pending.iter().any(|(name, _)| *name == column);
    let mut out: Vec<PugUpdate> = vec![("final_series_format", Value::Null, PatchBind::I64(None))];
    if !already("tournament_mode") {
        let mode = serde_value_str(&TournamentMode::BracketOnly);
        out.push(("tournament_mode", json!(mode), PatchBind::Text(Some(mode))));
        out.push(("tournament_mode_auto", json!(false), PatchBind::Bool(false)));
    }
    if !already("bracket_format") {
        let format = serde_value_str(&BracketFormat::SingleElimination);
        out.push((
            "bracket_format",
            json!(format),
            PatchBind::Text(Some(format)),
        ));
    }
    Ok(out)
}

/// serde-String eines String-Enums (z. B. `bracket_format` → `single_elimination`).
fn serde_value_str<T: serde::Serialize>(value: &T) -> String {
    serde_json::to_value(value)
        .ok()
        .and_then(|v| v.as_str().map(str::to_string))
        .unwrap_or_default()
}

async fn update_tournament(
    State(state): State<AppState>,
    ModUser(user): ModUser,
    Path(tournament_id): Path<i64>,
    Json(body): Json<TournamentUpdate>,
) -> WebResult<Json<Tournament>> {
    let body = body.validated().map_err(WebError::bad_request)?;

    let mut tx = state.pool.begin().await?;
    turnier_scheduler::acquire_tournament_schedule_lock(&mut tx).await?;
    let existing = crate::public::helpers::lock_tournament_row(&mut tx, tournament_id).await?;
    let pug_settings = PugSettingsPatch::from_row(&existing)?;
    let previous_bench_slots: i64 = existing.try_get("bench_slots")?;
    let bench_changes = body
        .bench_slots
        .is_some_and(|slots| slots != previous_bench_slots);
    if body
        .team_size
        .is_some_and(|size| size != pug_settings.team_size)
        || body
            .invite_mode
            .is_some_and(|mode| mode != pug_settings.invite_mode)
        || bench_changes
    {
        turnier_engine::ensure_no_pick_session(&mut tx, tournament_id).await?;
    }
    let current_status: TournamentStatus = existing.try_get("status")?;
    let existing_mode: TournamentMode = existing.try_get("tournament_mode")?;

    if body
        .status
        .is_some_and(|new_status| new_status != current_status)
    {
        return Err(WebError::bad_request(STATUS_PATCH_ERROR));
    }

    // Update-Felder einsammeln (nur gesetzte). Spaltennamen kommen
    // ausschliesslich aus dieser Whitelist; Werte werden gebunden.
    let mut updates: Vec<(&'static str, PatchBind)> = Vec::new();
    let mut changes = serde_json::Map::new();

    macro_rules! push_typed {
        ($col:literal, $change:expr, $bind:expr) => {{
            let change: Value = $change;
            changes.insert($col.to_string(), change);
            updates.push(($col, $bind));
        }};
    }

    if let Some(v) = &body.name {
        push_typed!("name", json!(v), PatchBind::Text(Some(v.clone())));
    }
    match &body.description {
        Patch::Missing => {}
        Patch::Null => push_typed!("description", Value::Null, PatchBind::Text(None)),
        Patch::Value(v) => push_typed!("description", json!(v), PatchBind::Text(Some(v.clone()))),
    }
    if let Some(v) = body.team_size {
        push_typed!("team_size", json!(v), PatchBind::I64(Some(v)));
    }
    if let Some(v) = body.bench_slots {
        if bench_changes {
            ensure_bench_fits(&mut tx, tournament_id, v).await?;
        }
        push_typed!("bench_slots", json!(v), PatchBind::I64(Some(v)));
    }
    if let Some(v) = body.bracket_format {
        let value = serde_value_str(&v);
        push_typed!("bracket_format", json!(value), PatchBind::Text(Some(value)));
    }
    if let Some(v) = body.series_format {
        push_typed!("series_format", json!(v), PatchBind::I64(Some(v)));
    }
    if body.match_format.unwrap_or(pug_settings.match_format) != MatchFormat::SingleMatch {
        match &body.final_series_format {
            Patch::Missing => {}
            Patch::Null => push_typed!("final_series_format", Value::Null, PatchBind::I64(None)),
            Patch::Value(v) => {
                push_typed!("final_series_format", json!(v), PatchBind::I64(Some(*v)))
            }
        }
    }
    match &body.registration_start {
        Patch::Missing => {}
        Patch::Null => push_typed!("registration_start", Value::Null, PatchBind::Time(None)),
        Patch::Value(v) => push_typed!(
            "registration_start",
            json!(v),
            PatchBind::Time(Some(v.clone()))
        ),
    }
    match &body.registration_end {
        Patch::Missing => {}
        Patch::Null => push_typed!("registration_end", Value::Null, PatchBind::Time(None)),
        Patch::Value(v) => push_typed!(
            "registration_end",
            json!(v),
            PatchBind::Time(Some(v.clone()))
        ),
    }
    match &body.checkin_start {
        Patch::Missing => {}
        Patch::Null => push_typed!("checkin_start", Value::Null, PatchBind::Time(None)),
        Patch::Value(v) => push_typed!("checkin_start", json!(v), PatchBind::Time(Some(v.clone()))),
    }
    match &body.group_phase_start {
        Patch::Missing => {}
        Patch::Null => push_typed!("group_phase_start", Value::Null, PatchBind::Time(None)),
        Patch::Value(v) => push_typed!(
            "group_phase_start",
            json!(v),
            PatchBind::Time(Some(v.clone()))
        ),
    }
    match &body.bracket_start {
        Patch::Missing => {}
        Patch::Null => push_typed!("bracket_start", Value::Null, PatchBind::Time(None)),
        Patch::Value(v) => push_typed!("bracket_start", json!(v), PatchBind::Time(Some(v.clone()))),
    }
    if let Some(v) = &body.match_objective {
        push_typed!(
            "match_objective",
            json!(v),
            PatchBind::Text(Some(v.clone()))
        );
    }
    if let Some(v) = body.no_show_grace_minutes {
        push_typed!("no_show_grace_minutes", json!(v), PatchBind::I64(Some(v)));
    }
    match &body.rules {
        Patch::Missing => {}
        Patch::Null => push_typed!("rules", Value::Null, PatchBind::Text(None)),
        Patch::Value(v) => push_typed!("rules", json!(v), PatchBind::Text(Some(v.clone()))),
    }

    let mode_auto: bool = existing.try_get("tournament_mode_auto")?;
    let mut mode_changed_to_bracket_only = false;
    match body.force_tournament_mode {
        Patch::Missing => {}
        Patch::Null if mode_auto => {}
        Patch::Value(mode) if mode == existing_mode && !mode_auto => {}
        Patch::Null => {
            if !matches!(
                current_status,
                TournamentStatus::Draft | TournamentStatus::Checkin
            ) {
                return Err(WebError::bad_request(
                    "Automatisch lässt sich nur im Entwurf oder im Check-in wählen, solange die Teams noch nicht feststehen",
                ));
            }
            let mode_s = serde_value_str(&PROVISIONAL_AUTO_MODE);
            push_typed!(
                "tournament_mode",
                json!(mode_s),
                PatchBind::Text(Some(mode_s))
            );
            push_typed!("tournament_mode_auto", json!(true), PatchBind::Bool(true));
        }
        Patch::Value(force_mode) => {
            if !matches!(
                current_status,
                TournamentStatus::Draft | TournamentStatus::Checkin | TournamentStatus::GroupPhase
            ) {
                return Err(WebError::bad_request(
                    "Turnier-Modus kann nur in Draft-, Check-in- oder ungespielter Gruppenphase geändert werden",
                ));
            }
            if current_status == TournamentStatus::GroupPhase
                && group_phase_has_played_matches(&mut *tx, tournament_id).await?
            {
                return Err(WebError::bad_request(
                    "Turnier-Modus kann nach Start der Gruppenmatches nicht mehr geändert werden",
                ));
            }
            let league_involved =
                force_mode == TournamentMode::League || existing_mode == TournamentMode::League;
            if current_status == TournamentStatus::GroupPhase
                && league_involved
                && force_mode != existing_mode
            {
                return Err(WebError::bad_request(
                    "Das Format Jeder gegen jeden lässt sich in der laufenden Phase nicht wechseln",
                ));
            }
            let mode_s = serde_value_str(&force_mode);
            push_typed!(
                "tournament_mode",
                json!(mode_s),
                PatchBind::Text(Some(mode_s))
            );
            push_typed!("tournament_mode_auto", json!(false), PatchBind::Bool(false));
            mode_changed_to_bracket_only = force_mode == TournamentMode::BracketOnly
                && existing_mode != TournamentMode::BracketOnly;
        }
    }

    // Bool-/Enum-Spezialfelder.
    if let Some(v) = body.invite_mode {
        let value = serde_value_str(&v);
        push_typed!("invite_mode", json!(value), PatchBind::Text(Some(value)));
    }
    if let Some(v) = body.require_steam_link {
        push_typed!("require_steam_link", json!(v), PatchBind::Bool(v));
    }
    match &body.min_rank {
        Patch::Missing => {}
        Patch::Null => push_typed!("min_rank", Value::Null, PatchBind::I64(None)),
        Patch::Value(v) => push_typed!("min_rank", json!(v), PatchBind::I64(Some(*v))),
    }
    if let Some(v) = body.exclude_from_leaderboard {
        push_typed!("exclude_from_leaderboard", json!(v), PatchBind::Bool(v));
    }
    if let Some(v) = body.auto_lobby_enabled {
        push_typed!("auto_lobby_enabled", json!(v), PatchBind::Bool(v));
    }
    if let Some(v) = body.is_test {
        push_typed!("is_test", json!(v), PatchBind::Bool(v));
    }
    if let Some(v) = body.tournament_game_mode {
        let value = serde_value_str(&v);
        push_typed!(
            "tournament_game_mode",
            json!(value),
            PatchBind::Text(Some(value))
        );
    }
    match &body.reminder_offsets {
        Patch::Missing => {}
        Patch::Null => push_typed!("reminder_offsets", Value::Null, PatchBind::Json(None)),
        Patch::Value(v) => {
            let value = jsonb(serialize_reminder_offsets(v))?;
            push_typed!(
                "reminder_offsets",
                value.clone(),
                PatchBind::Json(Some(value))
            );
        }
    }
    match &body.start_reminder_offsets {
        Patch::Missing => {}
        Patch::Null => push_typed!("start_reminder_offsets", Value::Null, PatchBind::Json(None)),
        Patch::Value(v) => {
            let value = jsonb(serialize_reminder_offsets(v))?;
            push_typed!(
                "start_reminder_offsets",
                value.clone(),
                PatchBind::Json(Some(value))
            );
        }
    }
    match &body.invite_window_start {
        Patch::Missing => {}
        Patch::Null => push_typed!("invite_window_start", Value::Null, PatchBind::Time(None)),
        Patch::Value(v) => push_typed!(
            "invite_window_start",
            json!(v),
            PatchBind::Time(Some(v.clone()))
        ),
    }
    match &body.invite_window_end {
        Patch::Missing => {}
        Patch::Null => push_typed!("invite_window_end", Value::Null, PatchBind::Time(None)),
        Patch::Value(v) => push_typed!(
            "invite_window_end",
            json!(v),
            PatchBind::Time(Some(v.clone()))
        ),
    }

    for (column, change, bind) in pug_settings.updates(&body, current_status, &updates)? {
        changes.insert(column.to_string(), change);
        updates.push((column, bind));
    }

    // Lobby-Settings: Preset oder Custom (Custom impliziert preset=custom).
    if body.lobby_settings_preset.is_some() || !matches!(body.lobby_settings, Patch::Missing) {
        let preset = match (body.lobby_settings_preset, &body.lobby_settings) {
            (Some(p), _) => Some(p),
            (None, Patch::Value(_)) => Some(LobbySettingsPreset::Custom),
            (None, Patch::Missing | Patch::Null) => None,
        };
        if let Some(p) = preset {
            let custom_settings = match &body.lobby_settings {
                Patch::Value(v) => Some(v),
                Patch::Missing | Patch::Null => None,
            };
            let serialized = serialize_lobby_settings(p, custom_settings)?;
            let value = optional_jsonb(serialized.as_deref())?;
            push_typed!(
                "lobby_settings",
                value.clone().unwrap_or(Value::Null),
                PatchBind::Json(value)
            );
        } else if matches!(body.lobby_settings, Patch::Null) {
            push_typed!("lobby_settings", Value::Null, PatchBind::Json(None));
        } else if matches!(body.lobby_settings, Patch::Value(_)) {
            return Err(WebError::bad_request(
                "lobby_settings_preset ist erforderlich, wenn lobby_settings gesetzt wird",
            ));
        }
    }

    if updates.is_empty() {
        return Err(WebError::bad_request("Keine Änderungen angegeben"));
    }

    let mut builder = QueryBuilder::<Postgres>::new(r#"UPDATE turnier."tournaments" SET "#);
    let mut first = true;
    for (column, bind) in updates {
        push_update_bind(&mut builder, &mut first, column, bind);
    }
    if !first {
        builder.push(", ");
    }
    builder.push("updated_at = now() WHERE id = ");
    builder.push_bind(tournament_id);
    builder.build().execute(&mut *tx).await?;
    if !matches!(body.registration_start, Patch::Missing)
        || !matches!(body.registration_end, Patch::Missing)
    {
        ensure_registration_window(&mut tx, tournament_id).await?;
    }

    let rebuild_bracket_only =
        current_status == TournamentStatus::GroupPhase && mode_changed_to_bracket_only;
    if rebuild_bracket_only {
        delete_group_phase_tree(&mut tx, tournament_id).await?;
        generate_bracket_in_tx(&mut tx, tournament_id).await?;
        sqlx::query(
            r#"UPDATE turnier."tournaments" SET status = $1, updated_at = now() WHERE id = $2"#,
        )
        .bind(TournamentStatus::Bracket)
        .bind(tournament_id)
        .execute(&mut *tx)
        .await?;
    }

    if existing_mode == TournamentMode::League && current_status == TournamentStatus::GroupPhase {
        shift_league_plan_to_stored_start(&mut tx, tournament_id).await?;
    }
    turnier_scheduler::ensure_start_gap(&mut tx, tournament_id).await?;
    if current_status == TournamentStatus::Completed {
        turnier_engine::recalculate_player_points_in_tx(&mut tx, tournament_id).await?;
    }

    audit(
        &mut *tx,
        "tournament_update",
        &user.discord_id,
        json!({ "tournament_id": tournament_id, "changes": Value::Object(changes) }),
    )
    .await?;
    tx.commit().await?;

    Ok(Json(load_tournament_dto(&state.pool, tournament_id).await?))
}

const STATUS_PATCH_ERROR: &str = "Die Phase lässt sich hier nicht ändern. Bitte die Phasen-Aktionen der Turnierverwaltung nutzen, damit Check-in, Gruppen, Bracket und Wertung korrekt entstehen.";

const REGISTRATION_WINDOW_ERROR: &str =
    "Der Turnier-Start (Anmeldeschluss) darf nicht vor dem Anmeldestart liegen.";

async fn ensure_registration_window(
    conn: &mut sqlx::PgConnection,
    tournament_id: i64,
) -> WebResult<()> {
    let inverted: bool = sqlx::query_scalar(
        r#"SELECT COALESCE(registration_end < registration_start, false)
           FROM turnier."tournaments" WHERE id = $1"#,
    )
    .bind(tournament_id)
    .fetch_one(&mut *conn)
    .await?;
    if inverted {
        return Err(WebError::bad_request(REGISTRATION_WINDOW_ERROR));
    }
    Ok(())
}

fn jsonb(value: String) -> WebResult<Value> {
    serde_json::from_str(&value)
        .map_err(|_| WebError::internal("JSONB-Serialisierung fehlgeschlagen"))
}

fn optional_jsonb(value: Option<&str>) -> WebResult<Option<Value>> {
    value
        .map(|value| {
            serde_json::from_str(value)
                .map_err(|_| WebError::internal("JSONB-Serialisierung fehlgeschlagen"))
        })
        .transpose()
}

enum PatchBind {
    Text(Option<String>),
    I64(Option<i64>),
    Bool(bool),
    Time(Option<String>),
    Json(Option<Value>),
}

fn push_update_bind(
    builder: &mut QueryBuilder<'_, Postgres>,
    first: &mut bool,
    column: &'static str,
    bind: PatchBind,
) {
    if !*first {
        builder.push(", ");
    }
    *first = false;
    builder.push(column);
    builder.push(" = ");
    match bind {
        PatchBind::Text(value) => {
            builder.push_bind(value);
        }
        PatchBind::I64(value) => {
            builder.push_bind(value);
        }
        PatchBind::Bool(value) => {
            builder.push_bind(value);
        }
        PatchBind::Time(value) => {
            builder.push_bind(value);
            builder.push("::timestamptz");
        }
        PatchBind::Json(value) => {
            builder.push_bind(value);
        }
    }
}

async fn delete_tournament(
    State(state): State<AppState>,
    AdminUser(user): AdminUser,
    Path(tournament_id): Path<i64>,
) -> WebResult<Json<Value>> {
    let mut tx = state.pool.begin().await?;
    let existing = crate::public::helpers::lock_tournament_row(&mut tx, tournament_id).await?;
    let name: String = existing.get("name");

    delete_tournament_tree(&mut tx, tournament_id).await?;
    audit(
        &mut *tx,
        "tournament_delete",
        &user.discord_id,
        json!({ "tournament_id": tournament_id, "name": name }),
    )
    .await?;
    tx.commit().await?;

    Ok(Json(
        json!({ "status": "gelöscht", "tournament_id": tournament_id }),
    ))
}

async fn open_checkin(
    State(state): State<AppState>,
    ModUser(user): ModUser,
    Path(tournament_id): Path<i64>,
) -> WebResult<Json<Tournament>> {
    {
        let existing = load_tournament_or_404(&state.pool, tournament_id).await?;
        let status: TournamentStatus = existing.try_get("status")?;
        if status != TournamentStatus::Registration {
            return Err(WebError::bad_request(
                "Check-in kann nur aus der Anmeldung geöffnet werden",
            ));
        }
        if turnier_engine::pre_assigns_one_player_teams(
            existing.try_get("invite_mode")?,
            existing.try_get("team_formation")?,
            existing.try_get("team_size")?,
        ) {
            let ids = unassigned_signup_discord_ids(&state.pool, tournament_id).await?;
            let profiles = crate::public::helpers::enrich_for_ids(&state, ids).await?;
            assign_random_teams_with_profiles(
                &state.pool,
                &profiles,
                tournament_id,
                &mut NoShuffle,
            )
            .await?;
        }
    }

    advance_status_shared(
        &state,
        tournament_id,
        TournamentStatus::Registration,
        TournamentStatus::Checkin,
        &user.discord_id,
    )
    .await?;
    Ok(Json(load_tournament_dto(&state.pool, tournament_id).await?))
}

async fn revert_checkin(
    State(state): State<AppState>,
    ModUser(user): ModUser,
    Path(tournament_id): Path<i64>,
) -> WebResult<Json<Tournament>> {
    let mut tx = state.pool.begin().await?;
    let existing = crate::public::helpers::lock_tournament_row(&mut tx, tournament_id).await?;
    turnier_engine::ensure_no_pick_session(&mut tx, tournament_id).await?;
    let status: TournamentStatus = existing.try_get("status")?;
    if status != TournamentStatus::Checkin {
        return Err(WebError::bad_request(
            "Check-in kann nur aus der Check-in-Phase zurückgesetzt werden",
        ));
    }

    sqlx::query(r#"DELETE FROM turnier."tournament_checkins" WHERE tournament_id = $1"#)
        .bind(tournament_id)
        .execute(&mut *tx)
        .await?;
    sqlx::query(
        r#"UPDATE turnier."tournaments" SET status = $1, registration_end = NULL, checkin_start = NULL,
         updated_at = now() WHERE id = $2"#,
    )
    .bind(TournamentStatus::Registration)
    .bind(tournament_id)
    .execute(&mut *tx)
    .await?;
    audit(
        &mut *tx,
        "tournament_revert_checkin",
        &user.discord_id,
        json!({
            "tournament_id": tournament_id,
            "from_status": TournamentStatus::Checkin,
            "to_status": TournamentStatus::Registration,
            "cleared_schedule_fields": ["registration_end", "checkin_start"],
        }),
    )
    .await?;
    tx.commit().await?;

    Ok(Json(load_tournament_dto(&state.pool, tournament_id).await?))
}

async fn shift_league_plan_to_stored_start(
    tx: &mut sqlx::Transaction<'_, Postgres>,
    tournament_id: i64,
) -> WebResult<()> {
    let start: Option<chrono::DateTime<chrono::Utc>> =
        sqlx::query_scalar(r#"SELECT group_phase_start FROM turnier."tournaments" WHERE id = $1"#)
            .bind(tournament_id)
            .fetch_one(&mut **tx)
            .await?;
    let Some(start) = start else {
        return Ok(());
    };
    let slot_minutes = league_slot_minutes_in_tx(tx, tournament_id)
        .await?
        .unwrap_or(DEFAULT_SLOT_MINUTES);
    reschedule_league_plan_in_tx(tx, tournament_id, start, slot_minutes).await?;
    Ok(())
}

fn next_statuses_for_stored_mode(
    status: TournamentStatus,
    stored_mode: TournamentMode,
) -> &'static [TournamentStatus] {
    if stored_mode == TournamentMode::League {
        valid_next_statuses_for_mode(status, TournamentMode::League)
    } else {
        valid_next_statuses(status)
    }
}

async fn advance_tournament(
    State(state): State<AppState>,
    ModUser(user): ModUser,
    Path(tournament_id): Path<i64>,
) -> WebResult<Json<Tournament>> {
    let (current_status, next_status) = {
        let mut tx = state.pool.begin().await?;
        let existing = sqlx::query(
            r#"SELECT status, tournament_mode FROM turnier."tournaments" WHERE id = $1"#,
        )
        .bind(tournament_id)
        .fetch_optional(&mut *tx)
        .await?
        .ok_or_else(|| WebError::not_found("Turnier nicht gefunden"))?;
        let current_status: TournamentStatus = existing.try_get("status")?;
        let stored_mode: TournamentMode = existing.try_get("tournament_mode")?;

        if current_status == TournamentStatus::Registration {
            return Err(WebError::bad_request(
                "Check-in bitte über open-checkin öffnen",
            ));
        }
        let Some(&next_status) = next_statuses_for_stored_mode(current_status, stored_mode).first()
        else {
            return Err(WebError::bad_request(format!(
                "Keine weitere Phase möglich (aktuell: {current_status})"
            )));
        };
        tx.commit().await?;
        (current_status, next_status)
    };

    advance_status_shared(
        &state,
        tournament_id,
        current_status,
        next_status,
        &user.discord_id,
    )
    .await?;
    Ok(Json(load_tournament_dto(&state.pool, tournament_id).await?))
}

/// Ruft `advance_tournament_status` mit `source="manual"` und mappt die
/// Scheduler-Fehler exakt wie das Original (ValueError→400, RuntimeError→409).
async fn advance_status_shared(
    state: &AppState,
    tournament_id: i64,
    current_status: TournamentStatus,
    next_status: TournamentStatus,
    actor_id: &str,
) -> WebResult<()> {
    turnier_scheduler::advance_tournament_status(
        &state.pool,
        &state.match_manager,
        &state.notifier,
        tournament_id,
        current_status,
        next_status,
        "manual",
        Some(actor_id),
    )
    .await
    .map(|_| ())
    .map_err(scheduler_error)
}

fn scheduler_error(err: turnier_scheduler::SchedulerError) -> WebError {
    match err {
        turnier_scheduler::SchedulerError::InvalidTransition(msg) => WebError::bad_request(msg),
        turnier_scheduler::SchedulerError::StatusConflict => {
            WebError::conflict("Turnierstatus wurde parallel geändert")
        }
        turnier_scheduler::SchedulerError::StartGapConflict(msg) => WebError::conflict(msg),
        other => other.into(),
    }
}
