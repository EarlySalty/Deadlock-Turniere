use serde::Serialize;
use serde_json::Value;
use sqlx::PgConnection;
use turnier_core::{
    BracketFormat, InviteMode, LobbySettingsPreset, MatchFormat, TeamFormation, TournamentGameMode,
    TournamentMode,
};
use turnier_db::Pool;

use crate::error::AutomatikResult;
use crate::presets::Category;

#[derive(Debug, Clone, PartialEq, Serialize, sqlx::FromRow)]
pub struct QuickPreset {
    pub id: i64,
    pub preset_key: Option<String>,
    pub name: String,
    pub category: Category,
    pub description_template: Option<String>,
    pub team_size: i64,
    pub bracket_format: BracketFormat,
    pub series_format: i64,
    pub final_series_format: Option<i64>,
    pub tournament_mode: TournamentMode,
    pub tournament_game_mode: TournamentGameMode,
    pub match_objective: String,
    pub invite_mode: InviteMode,
    pub reminder_offsets: Option<Value>,
    pub start_reminder_offsets: Option<Value>,
    pub rules: Option<String>,
    pub team_formation: TeamFormation,
    pub match_format: MatchFormat,
    pub require_steam_link: bool,
    pub min_rank: Option<i32>,
    pub bench_slots: i64,
    pub checkin_lead_minutes: i32,
    pub lobby_settings_preset: LobbySettingsPreset,
    pub exclude_from_leaderboard: bool,
    pub auto_lobby_enabled: bool,
    pub captain_pick_seconds: i32,
    pub requestable: bool,
    pub sort_order: i32,
    pub active: bool,
}

const QUICK_COLUMNS: &str = "id, preset_key, name, category, description_template, team_size, \
     bracket_format, series_format, final_series_format, tournament_mode, tournament_game_mode, \
     match_objective, invite_mode, reminder_offsets, start_reminder_offsets, rules, \
     team_formation, match_format, require_steam_link, min_rank, bench_slots, \
     checkin_lead_minutes, lobby_settings_preset, exclude_from_leaderboard, auto_lobby_enabled, \
     captain_pick_seconds, requestable, sort_order, active";

pub async fn list_quick(pool: &Pool, requestable_only: bool) -> AutomatikResult<Vec<QuickPreset>> {
    let rows = sqlx::query_as::<_, QuickPreset>(&format!(
        "SELECT {QUICK_COLUMNS} FROM turnier.tournament_presets \
         WHERE purpose = 'quick' AND active = true AND ($1 = false OR requestable = true) \
         ORDER BY sort_order, id"
    ))
    .bind(requestable_only)
    .fetch_all(pool)
    .await?;
    Ok(rows)
}

pub async fn get_quick(
    conn: &mut PgConnection,
    preset_id: i64,
) -> AutomatikResult<Option<QuickPreset>> {
    let row = sqlx::query_as::<_, QuickPreset>(&format!(
        "SELECT {QUICK_COLUMNS} FROM turnier.tournament_presets \
         WHERE id = $1 AND purpose = 'quick'"
    ))
    .bind(preset_id)
    .fetch_optional(conn)
    .await?;
    Ok(row)
}
