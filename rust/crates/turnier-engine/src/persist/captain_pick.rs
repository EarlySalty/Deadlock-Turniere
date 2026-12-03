use std::collections::HashMap;

use chrono::{DateTime, Utc};
use serde::Serialize;
use sqlx::{PgConnection, Postgres, Transaction};
use turnier_core::{discord_id_to_string, TeamRole};

use crate::engine::seeding::snake_draft_group_index;
use crate::error::{TournamentError, TournamentResult};

use super::{insert_team_member, lock_tournament_row, NewTeamMember};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum PickSessionState {
    Active,
    Completed,
}

impl PickSessionState {
    fn parse(raw: &str) -> Self {
        if raw == "active" {
            Self::Active
        } else {
            Self::Completed
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum PickSource {
    Captain,
    Timeout,
}

impl PickSource {
    fn as_str(self) -> &'static str {
        match self {
            Self::Captain => "captain",
            Self::Timeout => "timeout",
        }
    }

    fn parse(raw: &str) -> Self {
        if raw == "timeout" {
            Self::Timeout
        } else {
            Self::Captain
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct PickTeamView {
    pub team_id: i64,
    pub name: String,
    pub captain_id: String,
    pub members: Vec<String>,
    pub rank_sum: f64,
}

#[derive(Debug, Clone, Serialize)]
pub struct PickPoolEntry {
    pub discord_id: String,
    pub display_name: String,
    pub rank_label: Option<String>,
    pub score: f64,
}

#[derive(Debug, Clone, Serialize)]
pub struct PickRecord {
    pub turn_index: i64,
    pub team_id: i64,
    pub discord_id: String,
    pub source: PickSource,
}

#[derive(Debug, Clone, Serialize)]
pub struct PickPlayerName {
    #[serde(skip)]
    pub signup_id: i64,
    pub discord_id: String,
    pub display_name: String,
    pub rank_label: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct CaptainPickView {
    pub state: PickSessionState,
    pub turn_index: i64,
    pub total_turns: i64,
    pub deadline: Option<DateTime<Utc>>,
    pub pick_seconds: i64,
    pub team_on_turn: Option<i64>,
    pub teams: Vec<PickTeamView>,
    pub pool: Vec<PickPoolEntry>,
    pub picks: Vec<PickRecord>,
    #[serde(skip)]
    pub players: Vec<PickPlayerName>,
}

impl CaptainPickView {
    pub fn captain_team(&self, discord_id: i64) -> Option<i64> {
        let id = discord_id_to_string(discord_id);
        self.teams
            .iter()
            .find(|team| team.captain_id == id)
            .map(|team| team.team_id)
    }
}

pub fn players_in_view(view: &CaptainPickView) -> Vec<String> {
    view.players
        .iter()
        .map(|player| player.discord_id.clone())
        .collect()
}

#[derive(Debug, Clone, Copy)]
pub struct PickRequest {
    pub tournament_id: i64,
    pub actor_discord_id: i64,
    pub player_discord_id: i64,
    pub turn_index: i64,
}

#[derive(Debug, Clone)]
pub enum PickOutcome {
    Applied(CaptainPickView),
    Replayed(CaptainPickView),
    Completed(CaptainPickView),
}

impl PickOutcome {
    pub fn view(&self) -> &CaptainPickView {
        match self {
            Self::Applied(view) | Self::Replayed(view) | Self::Completed(view) => view,
        }
    }

    pub fn into_view(self) -> CaptainPickView {
        match self {
            Self::Applied(view) | Self::Replayed(view) | Self::Completed(view) => view,
        }
    }
}

#[derive(Debug, thiserror::Error)]
pub enum PickError {
    #[error("Für dieses Turnier läuft keine Captain-Wahl.")]
    NoSession,
    #[error("Die Captain-Wahl ist bereits abgeschlossen.")]
    Closed,
    #[error("Du bist gerade nicht am Zug.")]
    NotYourTurn,
    #[error("Dieser Zug ist schon vorbei. Bitte lade den aktuellen Stand neu.")]
    StaleTurn,
    #[error("Dieser Spieler ist nicht mehr verfügbar.")]
    PlayerUnavailable,
    #[error(transparent)]
    Tournament(#[from] TournamentError),
}

impl From<sqlx::Error> for PickError {
    fn from(err: sqlx::Error) -> Self {
        Self::Tournament(TournamentError::from(err))
    }
}

impl PickError {
    pub fn code(&self) -> &'static str {
        match self {
            Self::NoSession => "not_found",
            Self::Closed => "closed",
            Self::NotYourTurn => "not_your_turn",
            Self::StaleTurn => "stale_turn",
            Self::PlayerUnavailable => "player_unavailable",
            Self::Tournament(_) => "internal",
        }
    }

    pub fn message(&self) -> String {
        self.to_string()
    }

    pub fn status(&self) -> u16 {
        match self {
            Self::NoSession => 404,
            Self::NotYourTurn => 403,
            Self::Closed | Self::StaleTurn | Self::PlayerUnavailable => 409,
            Self::Tournament(_) => 500,
        }
    }
}

pub(crate) struct PickSeat {
    pub signup_id: i64,
    pub discord_id: i64,
    pub score: f64,
    pub signup_order: i32,
}

#[derive(sqlx::FromRow)]
struct SessionRow {
    state: String,
    team_order: Vec<i64>,
    turn_index: i32,
    total_turns: i32,
    pick_seconds: i32,
    turn_deadline: Option<DateTime<Utc>>,
    overdue: bool,
}

impl SessionRow {
    fn state(&self) -> PickSessionState {
        PickSessionState::parse(&self.state)
    }

    fn team_for_turn(&self, turn: i64) -> Option<i64> {
        let turn = usize::try_from(turn).ok()?;
        let count = self.team_order.len();
        if count == 0 {
            return None;
        }
        self.team_order
            .get(snake_draft_group_index(turn, count))
            .copied()
    }
}

#[derive(sqlx::FromRow, Clone)]
struct PoolRow {
    discord_id: i64,
    score: f64,
    signup_order: i32,
    picked_turn: Option<i32>,
    picked_team_id: Option<i64>,
    pick_source: Option<String>,
}

const SESSION_COLUMNS: &str = "state, team_order, turn_index, total_turns, pick_seconds, \
     turn_deadline, (state = 'active' AND turn_deadline <= now()) AS overdue \
     FROM turnier.captain_pick_sessions WHERE tournament_id = $1";

async fn load_session(
    conn: &mut PgConnection,
    tournament_id: i64,
    lock: bool,
) -> sqlx::Result<Option<SessionRow>> {
    let suffix = if lock { " FOR UPDATE" } else { "" };
    sqlx::query_as::<_, SessionRow>(&format!("SELECT {SESSION_COLUMNS}{suffix}"))
        .bind(tournament_id)
        .fetch_optional(conn)
        .await
}

async fn load_pool(conn: &mut PgConnection, tournament_id: i64) -> sqlx::Result<Vec<PoolRow>> {
    sqlx::query_as::<_, PoolRow>(
        "SELECT discord_id, score, signup_order, picked_turn, picked_team_id, pick_source \
         FROM turnier.captain_pick_pool WHERE tournament_id = $1 \
         ORDER BY signup_order, discord_id",
    )
    .bind(tournament_id)
    .fetch_all(conn)
    .await
}

pub async fn pick_session_state(
    conn: &mut PgConnection,
    tournament_id: i64,
) -> TournamentResult<Option<PickSessionState>> {
    let state: Option<String> = sqlx::query_scalar(
        "SELECT state FROM turnier.captain_pick_sessions WHERE tournament_id = $1",
    )
    .bind(tournament_id)
    .fetch_optional(conn)
    .await?;
    Ok(state.as_deref().map(PickSessionState::parse))
}

pub async fn ensure_no_pick_session(
    conn: &mut PgConnection,
    tournament_id: i64,
) -> TournamentResult<()> {
    let blocked: Option<bool> = sqlx::query_scalar(
        "SELECT s.state = 'active' OR (s.state = 'completed' AND t.status = 'checkin') \
         FROM turnier.captain_pick_sessions s \
         JOIN turnier.tournaments t ON t.id = s.tournament_id \
         WHERE s.tournament_id = $1 FOR SHARE OF s",
    )
    .bind(tournament_id)
    .fetch_optional(conn)
    .await?;
    if blocked.unwrap_or(false) {
        return Err(TournamentError::Conflict(
            "Die Captain-Wahl läuft. An- und Abmeldung sowie Check-in sind gesperrt.".into(),
        ));
    }
    Ok(())
}

pub async fn captain_pick_view(
    pool: &sqlx::PgPool,
    tournament_id: i64,
) -> TournamentResult<Option<CaptainPickView>> {
    let mut conn = pool.acquire().await?;
    view_in_conn(&mut conn, tournament_id).await
}

async fn view_in_conn(
    conn: &mut PgConnection,
    tournament_id: i64,
) -> TournamentResult<Option<CaptainPickView>> {
    let Some(session) = load_session(conn, tournament_id, false).await? else {
        return Ok(None);
    };
    let rows = load_pool(conn, tournament_id).await?;
    let teams: Vec<(i64, String, i64)> =
        sqlx::query_as("SELECT id, name, captain_discord_id FROM turnier.teams WHERE id = ANY($1)")
            .bind(&session.team_order)
            .fetch_all(&mut *conn)
            .await?;
    let names: Vec<PickNameRow> = sqlx::query_as(
        "SELECT p.signup_id, p.discord_id, s.discord_name, s.rank FROM turnier.captain_pick_pool p \
         JOIN turnier.tournament_signups s ON s.id = p.signup_id \
         WHERE p.tournament_id = $1 ORDER BY p.signup_order, p.discord_id",
    )
    .bind(tournament_id)
    .fetch_all(&mut *conn)
    .await?;
    Ok(Some(build_view(&session, &rows, &teams, &names)))
}

type PickNameRow = (i64, i64, Option<String>, Option<String>);

fn build_view(
    session: &SessionRow,
    rows: &[PoolRow],
    teams: &[(i64, String, i64)],
    names: &[PickNameRow],
) -> CaptainPickView {
    let players: Vec<PickPlayerName> = names
        .iter()
        .map(|(signup_id, id, name, rank)| PickPlayerName {
            signup_id: *signup_id,
            discord_id: discord_id_to_string(*id),
            display_name: display_name(*id, name.as_deref()),
            rank_label: rank.clone(),
        })
        .collect();
    let by_id: HashMap<String, &PickPlayerName> = players
        .iter()
        .map(|player| (player.discord_id.clone(), player))
        .collect();
    let mut ordered = rows.to_vec();
    ordered.sort_by_key(|row| (row.picked_turn.unwrap_or(i32::MAX), row.signup_order));
    let team_by_id: HashMap<i64, &(i64, String, i64)> =
        teams.iter().map(|team| (team.0, team)).collect();
    let team_views = session
        .team_order
        .iter()
        .rev()
        .filter_map(|team_id| team_by_id.get(team_id))
        .map(|(team_id, name, captain)| {
            let members: Vec<&PoolRow> = ordered
                .iter()
                .filter(|row| row.picked_team_id == Some(*team_id))
                .collect();
            PickTeamView {
                team_id: *team_id,
                name: name.clone(),
                captain_id: discord_id_to_string(*captain),
                members: members
                    .iter()
                    .map(|row| discord_id_to_string(row.discord_id))
                    .collect(),
                rank_sum: members.iter().map(|row| row.score).sum(),
            }
        })
        .collect();
    let pool = ordered
        .iter()
        .filter(|row| row.picked_turn.is_none())
        .map(|row| {
            let id = discord_id_to_string(row.discord_id);
            let named = by_id.get(&id);
            PickPoolEntry {
                display_name: named
                    .map(|player| player.display_name.clone())
                    .unwrap_or_else(|| id.clone()),
                rank_label: named.and_then(|player| player.rank_label.clone()),
                discord_id: id,
                score: row.score,
            }
        })
        .collect();
    let picks = ordered
        .iter()
        .filter_map(|row| {
            let turn = row.picked_turn.filter(|turn| *turn >= 0)?;
            Some(PickRecord {
                turn_index: i64::from(turn),
                team_id: row.picked_team_id?,
                discord_id: discord_id_to_string(row.discord_id),
                source: PickSource::parse(row.pick_source.as_deref().unwrap_or("captain")),
            })
        })
        .collect();
    let state = session.state();
    let active = state == PickSessionState::Active;
    CaptainPickView {
        state,
        turn_index: i64::from(session.turn_index),
        total_turns: i64::from(session.total_turns),
        deadline: session.turn_deadline.filter(|_| active),
        pick_seconds: i64::from(session.pick_seconds),
        team_on_turn: if active {
            session.team_for_turn(i64::from(session.turn_index))
        } else {
            None
        },
        teams: team_views,
        pool,
        picks,
        players,
    }
}

fn display_name(discord_id: i64, name: Option<&str>) -> String {
    name.map(str::trim)
        .filter(|name| !name.is_empty())
        .map(str::to_string)
        .unwrap_or_else(|| discord_id_to_string(discord_id))
}

pub(crate) fn timeout_choice(
    team_sums: &[f64],
    picking: usize,
    candidates: &[(i64, f64, i32)],
) -> Option<i64> {
    let picking_sum = *team_sums.get(picking)?;
    let others: Vec<f64> = team_sums
        .iter()
        .enumerate()
        .filter(|(index, _)| *index != picking)
        .map(|(_, sum)| *sum)
        .collect();
    let target = if others.is_empty() {
        picking_sum
    } else {
        others.iter().sum::<f64>() / others.len() as f64
    };
    candidates
        .iter()
        .min_by(|left, right| {
            let left_gap = (picking_sum + left.1 - target).abs();
            let right_gap = (picking_sum + right.1 - target).abs();
            left_gap
                .total_cmp(&right_gap)
                .then_with(|| right.1.total_cmp(&left.1))
                .then_with(|| left.2.cmp(&right.2))
        })
        .map(|candidate| candidate.0)
}

pub(crate) async fn start_session_in_tx(
    tx: &mut Transaction<'_, Postgres>,
    tournament_id: i64,
    captains_lowest_first: &[(i64, PickSeat)],
    pool: &[PickSeat],
) -> TournamentResult<()> {
    let team_order: Vec<i64> = captains_lowest_first
        .iter()
        .map(|(team_id, _)| *team_id)
        .collect();
    let total_turns = i32::try_from(pool.len())
        .map_err(|_| TournamentError::validation("Zu viele Spieler für die Captain-Wahl"))?;
    sqlx::query(
        "INSERT INTO turnier.captain_pick_sessions \
         (tournament_id, state, team_order, turn_index, total_turns, pick_seconds, turn_deadline, started_at) \
         SELECT id, 'active', $2, 0, $3, captain_pick_seconds, \
                now() + captain_pick_seconds * interval '1 second', now() \
         FROM turnier.tournaments WHERE id = $1",
    )
    .bind(tournament_id)
    .bind(&team_order)
    .bind(total_turns)
    .execute(&mut **tx)
    .await?;
    for (index, (team_id, seat)) in captains_lowest_first.iter().enumerate() {
        let turn = -i32::try_from(index + 1)
            .map_err(|_| TournamentError::validation("Zu viele Teams für die Captain-Wahl"))?;
        sqlx::query(
            "INSERT INTO turnier.captain_pick_pool \
             (tournament_id, discord_id, signup_id, score, signup_order, picked_turn, picked_team_id, \
              pick_source, picked_by, picked_at) \
             VALUES ($1, $2, $3, $4, $5, $6, $7, 'captain', $2, now())",
        )
        .bind(tournament_id)
        .bind(seat.discord_id)
        .bind(seat.signup_id)
        .bind(seat.score)
        .bind(seat.signup_order)
        .bind(turn)
        .bind(team_id)
        .execute(&mut **tx)
        .await?;
    }
    for seat in pool {
        sqlx::query(
            "INSERT INTO turnier.captain_pick_pool \
             (tournament_id, discord_id, signup_id, score, signup_order) VALUES ($1, $2, $3, $4, $5)",
        )
        .bind(tournament_id)
        .bind(seat.discord_id)
        .bind(seat.signup_id)
        .bind(seat.score)
        .bind(seat.signup_order)
        .execute(&mut **tx)
        .await?;
    }
    Ok(())
}

#[derive(sqlx::FromRow)]
struct SignupMemberRow {
    discord_name: Option<String>,
    steam_id: Option<String>,
    rank: Option<String>,
    rank_score: Option<i64>,
}

async fn apply_pick(
    tx: &mut Transaction<'_, Postgres>,
    tournament_id: i64,
    session: &SessionRow,
    team_id: i64,
    discord_id: i64,
    source: PickSource,
    picked_by: Option<i64>,
) -> TournamentResult<bool> {
    let signup_id: Option<i64> = sqlx::query_scalar(
        "UPDATE turnier.captain_pick_pool \
         SET picked_turn = $3, picked_team_id = $4, pick_source = $5, picked_by = $6, picked_at = now() \
         WHERE tournament_id = $1 AND discord_id = $2 AND picked_turn IS NULL RETURNING signup_id",
    )
    .bind(tournament_id)
    .bind(discord_id)
    .bind(session.turn_index)
    .bind(team_id)
    .bind(source.as_str())
    .bind(picked_by)
    .fetch_optional(&mut **tx)
    .await?;
    let Some(signup_id) = signup_id else {
        return Err(TournamentError::Conflict(
            "Dieser Spieler ist nicht mehr verfügbar.".into(),
        ));
    };
    let signup = sqlx::query_as::<_, SignupMemberRow>(
        "SELECT discord_name, steam_id, rank, rank_score FROM turnier.tournament_signups WHERE id = $1",
    )
    .bind(signup_id)
    .fetch_one(&mut **tx)
    .await?;
    insert_team_member(
        tx,
        &NewTeamMember {
            team_id,
            discord_id,
            discord_name: signup.discord_name.as_deref(),
            steam_id: signup.steam_id.as_deref(),
            rank: signup.rank.as_deref(),
            rank_score: signup.rank_score.unwrap_or(0),
            role: TeamRole::Member,
            is_bench: false,
        },
    )
    .await?;
    sqlx::query("UPDATE turnier.tournament_signups SET team_id = $1 WHERE id = $2")
        .bind(team_id)
        .bind(signup_id)
        .execute(&mut **tx)
        .await?;
    let completed = session.turn_index + 1 >= session.total_turns;
    if completed {
        sqlx::query(
            "UPDATE turnier.captain_pick_sessions SET turn_index = turn_index + 1, \
             state = 'completed', completed_at = now(), turn_deadline = NULL \
             WHERE tournament_id = $1",
        )
        .bind(tournament_id)
        .execute(&mut **tx)
        .await?;
    } else {
        sqlx::query(
            "UPDATE turnier.captain_pick_sessions SET turn_index = turn_index + 1, \
             turn_deadline = now() + pick_seconds * interval '1 second' \
             WHERE tournament_id = $1",
        )
        .bind(tournament_id)
        .execute(&mut **tx)
        .await?;
    }
    Ok(completed)
}

async fn resolve_overdue_in_tx(
    tx: &mut Transaction<'_, Postgres>,
    tournament_id: i64,
    session: &SessionRow,
) -> TournamentResult<bool> {
    if !session.overdue || session.state() != PickSessionState::Active {
        return Ok(false);
    }
    let Some(team_id) = session.team_for_turn(i64::from(session.turn_index)) else {
        return Ok(false);
    };
    let rows = load_pool(tx, tournament_id).await?;
    let team_sums: Vec<f64> = session
        .team_order
        .iter()
        .map(|team| {
            rows.iter()
                .filter(|row| row.picked_team_id == Some(*team))
                .map(|row| row.score)
                .sum()
        })
        .collect();
    let picking = session
        .team_order
        .iter()
        .position(|team| *team == team_id)
        .unwrap_or_default();
    let candidates: Vec<(i64, f64, i32)> = rows
        .iter()
        .filter(|row| row.picked_turn.is_none())
        .map(|row| (row.discord_id, row.score, row.signup_order))
        .collect();
    let Some(choice) = timeout_choice(&team_sums, picking, &candidates) else {
        return Ok(false);
    };
    apply_pick(
        tx,
        tournament_id,
        session,
        team_id,
        choice,
        PickSource::Timeout,
        None,
    )
    .await?;
    Ok(true)
}

pub async fn submit_captain_pick(
    pool: &sqlx::PgPool,
    request: PickRequest,
) -> Result<PickOutcome, PickError> {
    let mut tx = pool.begin().await?;
    let outcome = submit_in_tx(&mut tx, request).await;
    if let Err(PickError::Tournament(_)) = outcome {
        return outcome;
    }
    tx.commit().await?;
    outcome
}

async fn submit_in_tx(
    tx: &mut Transaction<'_, Postgres>,
    request: PickRequest,
) -> Result<PickOutcome, PickError> {
    let tournament_id = request.tournament_id;
    if lock_tournament_row(tx, tournament_id).await?.is_none() {
        return Err(PickError::NoSession);
    }
    let Some(mut session) = load_session(tx, tournament_id, true).await? else {
        return Err(PickError::NoSession);
    };
    if resolve_overdue_in_tx(tx, tournament_id, &session).await? {
        session = load_session(tx, tournament_id, true)
            .await?
            .ok_or(PickError::NoSession)?;
    }
    if request.turn_index < 0 {
        return Err(PickError::StaleTurn);
    }
    let earlier: Option<(i64, Option<i64>)> = sqlx::query_as(
        "SELECT discord_id, picked_team_id FROM turnier.captain_pick_pool \
         WHERE tournament_id = $1 AND picked_turn = $2",
    )
    .bind(tournament_id)
    .bind(i32::try_from(request.turn_index).map_err(|_| PickError::StaleTurn)?)
    .fetch_optional(&mut **tx)
    .await?;
    if let Some((player, team)) = earlier {
        let same_team = team.is_some() && team == session.team_for_turn(request.turn_index);
        if player == request.player_discord_id && same_team {
            return Ok(PickOutcome::Replayed(
                current_view(tx, tournament_id).await?,
            ));
        }
        return Err(PickError::StaleTurn);
    }
    if session.state() == PickSessionState::Completed {
        return Err(PickError::Closed);
    }
    if request.turn_index != i64::from(session.turn_index) {
        return Err(PickError::StaleTurn);
    }
    let team_id = session
        .team_for_turn(request.turn_index)
        .ok_or(PickError::StaleTurn)?;
    let captain: Option<i64> =
        sqlx::query_scalar("SELECT captain_discord_id FROM turnier.teams WHERE id = $1")
            .bind(team_id)
            .fetch_optional(&mut **tx)
            .await?;
    if captain != Some(request.actor_discord_id) {
        return Err(PickError::NotYourTurn);
    }
    let available: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM turnier.captain_pick_pool \
         WHERE tournament_id = $1 AND discord_id = $2 AND picked_turn IS NULL)",
    )
    .bind(tournament_id)
    .bind(request.player_discord_id)
    .fetch_one(&mut **tx)
    .await?;
    if !available {
        return Err(PickError::PlayerUnavailable);
    }
    let completed = apply_pick(
        tx,
        tournament_id,
        &session,
        team_id,
        request.player_discord_id,
        PickSource::Captain,
        Some(request.actor_discord_id),
    )
    .await?;
    let view = current_view(tx, tournament_id).await?;
    Ok(if completed {
        PickOutcome::Completed(view)
    } else {
        PickOutcome::Applied(view)
    })
}

async fn current_view(
    tx: &mut Transaction<'_, Postgres>,
    tournament_id: i64,
) -> Result<CaptainPickView, PickError> {
    view_in_conn(tx, tournament_id)
        .await?
        .ok_or(PickError::NoSession)
}

pub async fn overdue_pick_sessions(pool: &sqlx::PgPool) -> TournamentResult<Vec<i64>> {
    Ok(sqlx::query_scalar(
        "SELECT tournament_id FROM turnier.captain_pick_sessions \
         WHERE state = 'active' AND turn_deadline <= now() ORDER BY turn_deadline",
    )
    .fetch_all(pool)
    .await?)
}

pub async fn completed_pick_sessions_in_checkin(pool: &sqlx::PgPool) -> TournamentResult<Vec<i64>> {
    Ok(sqlx::query_scalar(
        "SELECT s.tournament_id FROM turnier.captain_pick_sessions s \
         JOIN turnier.tournaments t ON t.id = s.tournament_id \
         WHERE s.state = 'completed' AND t.status = 'checkin' ORDER BY s.completed_at",
    )
    .fetch_all(pool)
    .await?)
}

pub async fn resolve_overdue_pick(
    pool: &sqlx::PgPool,
    tournament_id: i64,
) -> TournamentResult<Option<PickSessionState>> {
    let mut tx = pool.begin().await?;
    if lock_tournament_row(&mut tx, tournament_id).await?.is_none() {
        return Ok(None);
    }
    let Some(session) = load_session(&mut tx, tournament_id, true).await? else {
        return Ok(None);
    };
    if !resolve_overdue_in_tx(&mut tx, tournament_id, &session).await? {
        return Ok(None);
    }
    let state = pick_session_state(&mut tx, tournament_id).await?;
    tx.commit().await?;
    Ok(state)
}

#[cfg(test)]
mod tests {
    use super::timeout_choice;

    #[test]
    fn timeout_pick_moves_team_sum_towards_the_others() {
        let sums = [20.0, 30.0];
        let candidates = [(1, 4.0, 0), (2, 10.0, 1), (3, 14.0, 2)];
        assert_eq!(timeout_choice(&sums, 0, &candidates), Some(2));
    }

    #[test]
    fn timeout_pick_ties_prefer_higher_score_then_signup() {
        let sums = [20.0, 30.0];
        let candidates = [(1, 8.0, 0), (2, 12.0, 1), (3, 12.0, 0)];
        assert_eq!(timeout_choice(&sums, 0, &candidates), Some(3));
    }
}
