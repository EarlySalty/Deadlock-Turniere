//! Solo-Anmeldung, Abmeldung und Spieler-Check-in.

use axum::extract::{Path, State};
use axum::routing::post;
use axum::{Json, Router};
use serde_json::{json, Value};

use crate::db;
use crate::error::{WebError, WebResult};
use crate::extract::AuthUser;
use crate::state::AppState;

use super::helpers;

/// Router der Solo-Signup-/Check-in-Routen.
pub fn router() -> Router<AppState> {
    Router::new()
        .route(
            "/api/tournaments/{tournament_id}/signup",
            post(solo_signup).delete(cancel_solo_signup),
        )
        .route(
            "/api/tournaments/{tournament_id}/checkin",
            post(checkin_player),
        )
}

pub struct Member {
    pub discord_id: i64,
    pub name: Option<String>,
}

impl Member {
    fn id_text(&self) -> String {
        db::discord_id_to_string(self.discord_id)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SignupOutcome {
    Created,
    AlreadySignedUp,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WithdrawOutcome {
    Withdrawn,
    NotSignedUp,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CheckinOutcome {
    CheckedIn { already_checked_in: bool },
    NotSignedUp,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refusal {
    Consent,
    SteamLink,
    Rank,
    Closed,
    Other,
}

#[derive(Debug, Clone)]
pub struct MutationError {
    pub refusal: Refusal,
    pub error: WebError,
}

impl MutationError {
    fn new(refusal: Refusal, error: WebError) -> Self {
        Self { refusal, error }
    }
}

impl From<WebError> for MutationError {
    fn from(error: WebError) -> Self {
        Self::new(Refusal::Other, error)
    }
}

impl From<sqlx::Error> for MutationError {
    fn from(error: sqlx::Error) -> Self {
        Self::new(Refusal::Other, error.into())
    }
}

impl From<MutationError> for WebError {
    fn from(error: MutationError) -> Self {
        error.error
    }
}

type MutationResult<T> = Result<T, MutationError>;

fn closed(error: WebError) -> MutationError {
    MutationError::new(Refusal::Closed, error)
}

async fn ensure_no_pick_session(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    tournament_id: i64,
) -> MutationResult<()> {
    turnier_engine::ensure_no_pick_session(tx, tournament_id)
        .await
        .map_err(|error| closed(error.into()))
}

pub async fn signup_member(
    state: &AppState,
    tournament_id: i64,
    member: &Member,
) -> MutationResult<SignupOutcome> {
    let pool = &state.pool;
    let id_text = member.id_text();
    helpers::ensure_consent(pool, &id_text)
        .await
        .map_err(|error| MutationError::new(Refusal::Consent, error))?;
    let precheck = helpers::load_tournament_or_404(pool, tournament_id).await?;
    helpers::ensure_registration_open(precheck.status).map_err(closed)?;
    let rank = helpers::load_rank_input(state, &id_text).await;
    let fallback_tier =
        helpers::resolve_fallback_rank_tier(state, tournament_id, member.discord_id).await?;

    let mut tx = pool.begin().await?;
    let t = helpers::lock_tournament_or_404(&mut tx, tournament_id).await?;
    helpers::ensure_registration_open(t.status).map_err(closed)?;
    ensure_no_pick_session(&mut tx, tournament_id).await?;

    let signup_exists: Option<(i64,)> = sqlx::query_as(
        r#"SELECT id FROM turnier."tournament_signups" WHERE tournament_id = $1 AND discord_id = $2"#,
    )
    .bind(tournament_id)
    .bind(member.discord_id)
    .fetch_optional(&mut *tx)
    .await?;
    if signup_exists.is_some() {
        return Ok(SignupOutcome::AlreadySignedUp);
    }

    let in_team: Option<(i64,)> = sqlx::query_as(
        r#"SELECT tm.id FROM turnier."team_members" tm JOIN turnier."teams" t ON tm.team_id = t.id
         WHERE t.tournament_id = $1 AND tm.discord_id = $2"#,
    )
    .bind(tournament_id)
    .bind(member.discord_id)
    .fetch_optional(&mut *tx)
    .await?;
    if in_team.is_some() {
        return Err(WebError::conflict("Du bist bereits in einem Team dieses Turniers").into());
    }

    let creates_solo_team =
        t.team_size == 1 && t.invite_mode != Some(turnier_core::InviteMode::SoloOnly);

    helpers::ensure_guest_name_free(
        &mut tx,
        tournament_id,
        member.discord_id,
        member.name.as_deref(),
    )
    .await?;

    if let Err(error) = helpers::check_signup_requirements(
        &mut tx,
        tournament_id,
        member.discord_id,
        helpers::GuardActor::SelfUser,
        fallback_tier,
    )
    .await
    {
        let refusal =
            requirement_refusal(&mut tx, tournament_id, member.discord_id, &error).await?;
        return Err(MutationError::new(refusal, error));
    }

    helpers::insert_signup(
        &mut tx,
        tournament_id,
        member.discord_id,
        member.name.as_deref(),
        &rank,
        None,
    )
    .await?;

    if creates_solo_team {
        create_solo_team(&mut tx, tournament_id, member, &id_text, &rank).await?;
    }

    tx.commit().await?;
    Ok(SignupOutcome::Created)
}

async fn requirement_refusal(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    tournament_id: i64,
    discord_id: i64,
    error: &WebError,
) -> MutationResult<Refusal> {
    if error.status != axum::http::StatusCode::FORBIDDEN {
        return Ok(Refusal::Other);
    }
    let missing_link: bool = sqlx::query_scalar(
        r#"SELECT t.require_steam_link AND NOT EXISTS(
               SELECT 1 FROM core.steam_links WHERE discord_id = $2 AND verified = true)
           FROM turnier."tournaments" t WHERE t.id = $1"#,
    )
    .bind(tournament_id)
    .bind(discord_id)
    .fetch_one(&mut **tx)
    .await?;
    Ok(if missing_link {
        Refusal::SteamLink
    } else {
        Refusal::Rank
    })
}

async fn create_solo_team(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    tournament_id: i64,
    member: &Member,
    id_text: &str,
    rank: &helpers::RankInput,
) -> MutationResult<()> {
    let resolved_name = helpers::sanitize_discord_name(member.name.as_deref(), Some(id_text))
        .unwrap_or_else(|| id_text.to_string());
    let existing_keys: Vec<String> =
        sqlx::query_scalar(r#"SELECT name_key FROM turnier."teams" WHERE tournament_id = $1"#)
            .bind(tournament_id)
            .fetch_all(&mut **tx)
            .await?;
    let team_name = turnier_engine::TeamNamePool::new(existing_keys).reserve(&resolved_name);
    let team_id = helpers::insert_team(
        tx,
        tournament_id,
        &team_name,
        member.discord_id,
        turnier_core::RecruitmentStatus::Open,
    )
    .await?;
    helpers::insert_team_member(
        tx,
        team_id,
        member.discord_id,
        Some(&resolved_name),
        rank,
        turnier_core::TeamRole::Captain,
        false,
    )
    .await?;
    sqlx::query(
        r#"UPDATE turnier."tournament_signups" SET team_id = $1
         WHERE tournament_id = $2 AND discord_id = $3"#,
    )
    .bind(team_id)
    .bind(tournament_id)
    .bind(member.discord_id)
    .execute(&mut **tx)
    .await?;
    Ok(())
}

pub async fn withdraw_member(
    state: &AppState,
    tournament_id: i64,
    member: &Member,
) -> MutationResult<WithdrawOutcome> {
    let mut tx = state.pool.begin().await?;
    let tournament = helpers::lock_tournament_or_404(&mut tx, tournament_id).await?;
    let status = tournament.status;
    if !status.registration_window_open() {
        return Err(closed(WebError::bad_request(
            "Austragen ist nur bis zum Ende des Check-ins möglich",
        )));
    }
    ensure_no_pick_session(&mut tx, tournament_id).await?;
    let signup: Option<(Option<i64>,)> = sqlx::query_as(
        r#"SELECT team_id FROM turnier."tournament_signups"
         WHERE tournament_id = $1 AND discord_id = $2 FOR UPDATE"#,
    )
    .bind(tournament_id)
    .bind(member.discord_id)
    .fetch_optional(&mut *tx)
    .await?;
    let Some((team_id,)) = signup else {
        return Ok(WithdrawOutcome::NotSignedUp);
    };
    if team_id.is_some() {
        return Err(closed(WebError::bad_request(
            if tournament.invite_mode == Some(turnier_core::InviteMode::SoloOnly) {
                "Zum Austragen wende dich bitte an das Orga-Team."
            } else {
                "Du bist bereits in einem Team. Verlasse zuerst das Team"
            },
        )));
    }

    let id_text = member.id_text();
    helpers::remove_signup_and_checkin(&mut tx, tournament_id, member.discord_id).await?;
    helpers::audit(
        &mut *tx,
        "signup_withdraw",
        Some(&id_text),
        &json!({ "tournament_id": tournament_id, "discord_id": id_text, "status": status }),
    )
    .await?;
    tx.commit().await?;
    Ok(WithdrawOutcome::Withdrawn)
}

pub async fn checkin_member(
    state: &AppState,
    tournament_id: i64,
    member: &Member,
) -> MutationResult<CheckinOutcome> {
    let mut tx = state.pool.begin().await?;
    let status = helpers::lock_tournament_status(&mut tx, tournament_id).await?;
    helpers::ensure_checkin_open(status).map_err(closed)?;
    ensure_no_pick_session(&mut tx, tournament_id).await?;

    if !helpers::ensure_checkin_signup(
        &mut tx,
        tournament_id,
        member.discord_id,
        member.name.as_deref(),
    )
    .await?
    {
        return Ok(CheckinOutcome::NotSignedUp);
    }
    let already_checked_in =
        !helpers::insert_checkin(&mut tx, tournament_id, member.discord_id).await?;

    let id_text = member.id_text();
    helpers::audit(
        &mut *tx,
        "tournament_checkin",
        Some(&id_text),
        &json!({
            "tournament_id": tournament_id,
            "discord_id": id_text,
            "already_checked_in": already_checked_in,
        }),
    )
    .await?;

    tx.commit().await?;
    Ok(CheckinOutcome::CheckedIn { already_checked_in })
}

pub const NOT_SIGNED_UP: &str = "Du bist für dieses Turnier nicht angemeldet";

fn web_member(discord_id: &str, name: Option<String>) -> WebResult<Member> {
    Ok(Member {
        discord_id: db::parse_participant_id(discord_id)?,
        name,
    })
}

/// `POST /api/tournaments/{tournament_id}/signup`: Solo-Anmeldung (201).
/// Bei `team_size == 1` wird automatisch ein 1-Mann-Team angelegt, außer im
/// Modus `solo_only`, in dem das Orga-Team die Teams bildet.
async fn solo_signup(
    State(state): State<AppState>,
    AuthUser(user): AuthUser,
    Path(tournament_id): Path<i64>,
) -> WebResult<(axum::http::StatusCode, Json<Value>)> {
    let member = web_member(&user.discord_id, user.discord_name.clone())?;
    match signup_member(&state, tournament_id, &member).await? {
        SignupOutcome::Created => Ok((
            axum::http::StatusCode::CREATED,
            Json(json!({ "status": "angemeldet", "tournament_id": tournament_id })),
        )),
        SignupOutcome::AlreadySignedUp => Err(WebError::conflict(
            "Du bist bereits für dieses Turnier angemeldet",
        )),
    }
}

/// `DELETE /api/tournaments/{tournament_id}/signup`: Solo-Anmeldung zurückziehen.
async fn cancel_solo_signup(
    State(state): State<AppState>,
    AuthUser(user): AuthUser,
    Path(tournament_id): Path<i64>,
) -> WebResult<Json<Value>> {
    let member = web_member(&user.discord_id, user.discord_name.clone())?;
    match withdraw_member(&state, tournament_id, &member).await? {
        WithdrawOutcome::Withdrawn => Ok(Json(
            json!({ "status": "abgemeldet", "tournament_id": tournament_id }),
        )),
        WithdrawOutcome::NotSignedUp => Err(WebError::not_found("Keine Anmeldung gefunden")),
    }
}

/// `POST /api/tournaments/{tournament_id}/checkin`: Spieler-Check-in.
/// Nur bei `status = 'checkin'`. Erzeugt fehlenden Signup für Team-Mitglieder.
async fn checkin_player(
    State(state): State<AppState>,
    AuthUser(user): AuthUser,
    Path(tournament_id): Path<i64>,
) -> WebResult<Json<Value>> {
    let member = web_member(&user.discord_id, user.discord_name.clone())?;
    match checkin_member(&state, tournament_id, &member).await? {
        CheckinOutcome::CheckedIn { already_checked_in } => Ok(Json(
            json!({ "checked_in": true, "already_checked_in": already_checked_in }),
        )),
        CheckinOutcome::NotSignedUp => Err(WebError::forbidden(NOT_SIGNED_UP)),
    }
}
