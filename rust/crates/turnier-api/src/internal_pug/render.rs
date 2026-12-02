use chrono::{DateTime, Utc};
use serde::Serialize;
use turnier_core::{
    InviteMode, MatchFormat, MatchStatus, TeamFormation, TournamentMode, TournamentStatus,
};
use turnier_engine::{CaptainPickView, PickSessionState};

use crate::public::helpers::sanitize_discord_name;
use crate::state::AppState;

use super::error::PugResult;
use super::wire::{id_text, Hashed};

#[derive(Debug, Clone, sqlx::FromRow)]
pub struct RequestRow {
    pub id: i64,
    pub preset_id: i64,
    pub preset_name: String,
    pub requested_by: i64,
    pub requested_name: Option<String>,
    pub start_at: DateTime<Utc>,
    pub state: String,
    pub decided_by: Option<i64>,
    pub decided_at: Option<DateTime<Utc>>,
    pub decline_reason: Option<String>,
    pub tournament_id: Option<i64>,
}

pub const REQUEST_COLUMNS: &str = "r.id, r.preset_id, p.name AS preset_name, r.requested_by, \
     r.requested_name, r.start_at, r.state, r.decided_by, r.decided_at, r.decline_reason, \
     r.tournament_id FROM turnier.pug_requests r \
     JOIN turnier.tournament_presets p ON p.id = r.preset_id";

#[derive(Debug, Clone, Serialize)]
pub struct RequestView {
    pub id: i64,
    pub preset_id: i64,
    pub preset_name: String,
    pub requested_by: String,
    pub requested_name: Option<String>,
    pub start_at: DateTime<Utc>,
    pub state: String,
    pub decided_by: Option<String>,
    pub decided_at: Option<DateTime<Utc>>,
    pub decline_reason: Option<String>,
    pub tournament_id: Option<i64>,
}

pub fn request_view(row: RequestRow) -> PugResult<Hashed<RequestView>> {
    Hashed::new(RequestView {
        id: row.id,
        preset_id: row.preset_id,
        preset_name: row.preset_name,
        requested_by: id_text(row.requested_by),
        requested_name: row.requested_name,
        start_at: row.start_at,
        state: row.state,
        decided_by: row.decided_by.map(id_text),
        decided_at: row.decided_at,
        decline_reason: row.decline_reason,
        tournament_id: row.tournament_id,
    })
}

#[derive(Debug, Clone, sqlx::FromRow)]
struct TournamentRow {
    id: i64,
    name: String,
    status: TournamentStatus,
    team_formation: TeamFormation,
    match_format: MatchFormat,
    tournament_mode: TournamentMode,
    group_phase_start: Option<DateTime<Utc>>,
    bracket_start: Option<DateTime<Utc>>,
    registration_end: Option<DateTime<Utc>>,
    checkin_start: Option<DateTime<Utc>>,
    team_size: i64,
    invite_mode: Option<InviteMode>,
}

#[derive(Debug, Clone, Copy, Serialize)]
pub struct Actions {
    pub signup: bool,
    pub withdraw: bool,
    pub checkin: bool,
    pub pick: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct SignupCounts {
    pub count: i64,
    pub checked_in: i64,
    pub capacity: Option<i64>,
    pub waitlist: i64,
    pub teams: i64,
}

#[derive(Debug, Clone, Serialize)]
pub struct PlayerEntry {
    pub discord_id: String,
    pub display_name: String,
    pub rank_label: Option<String>,
    pub checked_in: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct TeamEntry {
    pub team_id: i64,
    pub name: String,
    pub members: Vec<String>,
}

#[derive(Debug, Clone, Serialize, sqlx::FromRow)]
pub struct MatchEntry {
    pub id: i64,
    pub status: MatchStatus,
    #[sqlx(rename = "winner_id")]
    pub winner_team_id: Option<i64>,
}

#[derive(Debug, Clone, Serialize)]
pub struct TournamentState {
    pub id: i64,
    pub name: String,
    pub status: TournamentStatus,
    pub phase: &'static str,
    pub team_formation: TeamFormation,
    pub match_format: MatchFormat,
    pub start_at: Option<DateTime<Utc>>,
    pub checkin_opens_at: Option<DateTime<Utc>>,
    pub team_size: i64,
    pub invite_mode: Option<InviteMode>,
    pub signup_mode: &'static str,
    pub web_url: String,
    pub team_signup_url: Option<String>,
    pub actions: Actions,
    pub signups: SignupCounts,
    pub players: Vec<PlayerEntry>,
    pub captain_pick: Option<CaptainPickView>,
    pub teams: Vec<TeamEntry>,
    #[serde(rename = "match")]
    pub single_match: Option<MatchEntry>,
    pub terminal: bool,
}

pub fn web_url(state: &AppState, tournament_id: i64) -> String {
    format!(
        "{}/{}",
        state.config.turnier_public_url.trim_end_matches('/'),
        tournament_id
    )
}

pub async fn tournament_state(
    state: &AppState,
    tournament_id: i64,
) -> PugResult<Option<Hashed<TournamentState>>> {
    let Some(row) = load_row(state, tournament_id).await? else {
        return Ok(None);
    };
    let pick = turnier_engine::captain_pick_view(&state.pool, tournament_id).await?;
    let solo = row.invite_mode == Some(InviteMode::SoloOnly);
    let single = row.match_format == MatchFormat::SingleMatch;
    let started = row.status.is_match_phase() && any_match_started(state, tournament_id).await?;
    let phase = phase(row.status, pick.as_ref(), started);
    let url = web_url(state, tournament_id);
    let signups = SignupCounts {
        capacity: (single && solo).then_some(2 * row.team_size),
        ..counts(state, tournament_id).await?
    };
    let body = TournamentState {
        id: row.id,
        name: row.name,
        status: row.status,
        phase,
        team_formation: row
            .team_formation
            .effective(row.invite_mode.unwrap_or(InviteMode::Always)),
        match_format: row.match_format,
        start_at: turnier_engine::effective_start(
            row.tournament_mode,
            row.group_phase_start,
            row.bracket_start,
            row.registration_end,
        ),
        checkin_opens_at: row.checkin_start,
        team_size: row.team_size,
        invite_mode: row.invite_mode,
        signup_mode: if solo { "solo" } else { "team_web" },
        team_signup_url: (!solo).then(|| url.clone()),
        web_url: url,
        actions: actions(row.status, solo, pick.as_ref()),
        signups,
        players: players(state, tournament_id).await?,
        captain_pick: pick,
        teams: teams(state, tournament_id).await?,
        single_match: if single {
            single_match(state, tournament_id).await?
        } else {
            None
        },
        terminal: phase == "finished",
    };
    Ok(Some(Hashed::new(body)?))
}

async fn load_row(state: &AppState, tournament_id: i64) -> PugResult<Option<TournamentRow>> {
    Ok(sqlx::query_as::<_, TournamentRow>(
        "SELECT id, name, status, team_formation, match_format, tournament_mode, \
         group_phase_start, bracket_start, registration_end, checkin_start, team_size, invite_mode \
         FROM turnier.tournaments WHERE id = $1",
    )
    .bind(tournament_id)
    .fetch_optional(&state.pool)
    .await?)
}

fn phase(status: TournamentStatus, pick: Option<&CaptainPickView>, started: bool) -> &'static str {
    match status {
        TournamentStatus::Draft | TournamentStatus::Registration => "signup",
        TournamentStatus::Checkin if pick.is_some() => "captain_pick",
        TournamentStatus::Checkin => "checkin",
        TournamentStatus::GroupPhase | TournamentStatus::Bracket if started => "playing",
        TournamentStatus::GroupPhase | TournamentStatus::Bracket => "teams_ready",
        TournamentStatus::Completed | TournamentStatus::Archived => "finished",
    }
}

fn actions(status: TournamentStatus, solo: bool, pick: Option<&CaptainPickView>) -> Actions {
    let no_session = pick.is_none();
    let open = status.registration_window_open() && no_session;
    Actions {
        signup: solo && open,
        withdraw: solo && open,
        checkin: status == TournamentStatus::Checkin && no_session,
        pick: pick.is_some_and(|view| view.state == PickSessionState::Active),
    }
}

async fn any_match_started(state: &AppState, tournament_id: i64) -> PugResult<bool> {
    Ok(sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM turnier.bracket_matches WHERE tournament_id = $1 \
           AND status IN ('lobby_created', 'in_progress', 'completed', 'forfeit')) \
         OR EXISTS(SELECT 1 FROM turnier.group_matches gm JOIN turnier.groups g ON g.id = gm.group_id \
           WHERE g.tournament_id = $1 AND gm.status IN ('lobby_created', 'in_progress', 'completed', 'forfeit'))",
    )
    .bind(tournament_id)
    .fetch_one(&state.pool)
    .await?)
}

async fn counts(state: &AppState, tournament_id: i64) -> PugResult<SignupCounts> {
    let (count, checked_in, waitlist, teams): (i64, i64, i64, i64) = sqlx::query_as(
        "SELECT \
           (SELECT count(*) FROM turnier.tournament_signups WHERE tournament_id = $1), \
           (SELECT count(*) FROM turnier.tournament_checkins WHERE tournament_id = $1), \
           (SELECT count(*) FROM turnier.solo_balance_waitlist WHERE tournament_id = $1), \
           (SELECT count(*) FROM turnier.teams WHERE tournament_id = $1)",
    )
    .bind(tournament_id)
    .fetch_one(&state.pool)
    .await?;
    Ok(SignupCounts {
        count,
        checked_in,
        capacity: None,
        waitlist,
        teams,
    })
}

async fn players(state: &AppState, tournament_id: i64) -> PugResult<Vec<PlayerEntry>> {
    let rows: Vec<(i64, Option<String>, Option<String>, bool)> = sqlx::query_as(
        "SELECT s.discord_id, s.discord_name, s.rank, c.discord_id IS NOT NULL \
         FROM turnier.tournament_signups s \
         LEFT JOIN turnier.tournament_checkins c \
           ON c.tournament_id = s.tournament_id AND c.discord_id = s.discord_id \
         WHERE s.tournament_id = $1 ORDER BY s.signed_up_at, s.id",
    )
    .bind(tournament_id)
    .fetch_all(&state.pool)
    .await?;
    Ok(rows
        .into_iter()
        .map(|(discord_id, name, rank, checked_in)| {
            let id = id_text(discord_id);
            PlayerEntry {
                display_name: sanitize_discord_name(name.as_deref(), Some(&id))
                    .unwrap_or_else(|| id.clone()),
                discord_id: id,
                rank_label: rank.filter(|rank| !rank.trim().is_empty()),
                checked_in,
            }
        })
        .collect())
}

async fn teams(state: &AppState, tournament_id: i64) -> PugResult<Vec<TeamEntry>> {
    let rows: Vec<(i64, String, Option<i64>)> = sqlx::query_as(
        "SELECT t.id, t.name, tm.discord_id FROM turnier.teams t \
         LEFT JOIN turnier.team_members tm ON tm.team_id = t.id \
         WHERE t.tournament_id = $1 \
         ORDER BY t.id, tm.is_bench, tm.joined_at, tm.discord_id",
    )
    .bind(tournament_id)
    .fetch_all(&state.pool)
    .await?;
    let mut out: Vec<TeamEntry> = Vec::new();
    for (team_id, name, member) in rows {
        if out.last().is_none_or(|team| team.team_id != team_id) {
            out.push(TeamEntry {
                team_id,
                name,
                members: Vec::new(),
            });
        }
        if let (Some(team), Some(member)) = (out.last_mut(), member) {
            team.members.push(id_text(member));
        }
    }
    Ok(out)
}

async fn single_match(state: &AppState, tournament_id: i64) -> PugResult<Option<MatchEntry>> {
    Ok(sqlx::query_as::<_, MatchEntry>(
        "SELECT id, status, winner_id FROM turnier.bracket_matches \
         WHERE tournament_id = $1 ORDER BY round, position, id LIMIT 1",
    )
    .bind(tournament_id)
    .fetch_optional(&state.pool)
    .await?)
}
