//! Einladungs- und Bewerbungs-Flow: Captain lädt per signup_id ein, User
//! akzeptiert/lehnt ab; Bewerbung (apply/list/accept/reject).

use axum::body::Bytes;
use axum::extract::{Path, State};
use axum::routing::{get, post};
use axum::{Json, Router};
use chrono::{DateTime, Utc};
use serde_json::{json, Value};

use turnier_core::bench::{SeatError, SeatRequest};
use turnier_core::{TeamApplication, TeamInvitation};
use turnier_discord::NotificationEvent;

use crate::db;
use crate::error::{map_unique_conflict, WebError, WebResult};
use crate::extract::AuthUser;
use crate::state::AppState;

use super::helpers::{self, RankInput};

/// Router der Einladungs-/Bewerbungs-Routen.
pub fn router() -> Router<AppState> {
    Router::new()
        .route(
            "/api/tournaments/{tournament_id}/teams/{team_id}/invite-by-signup/{signup_id}",
            post(invite_to_team_by_signup),
        )
        .route(
            "/api/tournaments/{tournament_id}/my-invitations",
            get(get_my_invitations),
        )
        .route(
            "/api/tournaments/{tournament_id}/invitations/{invite_id}/accept",
            post(accept_team_invitation),
        )
        .route(
            "/api/tournaments/{tournament_id}/invitations/{invite_id}/reject",
            post(reject_team_invitation),
        )
        .route(
            "/api/tournaments/{tournament_id}/teams/{team_id}/apply",
            post(apply_to_team),
        )
        .route(
            "/api/tournaments/{tournament_id}/teams/{team_id}/applications",
            get(get_team_applications),
        )
        .route(
            "/api/tournaments/{tournament_id}/teams/{team_id}/applications/{app_id}/accept",
            post(accept_team_application),
        )
        .route(
            "/api/tournaments/{tournament_id}/teams/{team_id}/applications/{app_id}/reject",
            post(reject_team_application),
        )
}

/// Eine `tournament_signups`-Zeile, die für eine Einladung gebraucht wird.
#[derive(sqlx::FromRow)]
struct SignupRow {
    discord_id: i64,
    discord_name: Option<String>,
    steam_id: Option<String>,
    rank: Option<String>,
    rank_score: Option<i64>,
    team_id: Option<i64>,
}

/// `POST .../invite-by-signup/{signup_id}`: Captain lädt einen Solo-Signup ein.
/// Respektiert invite_mode/-window und invite_auto_accept.
async fn invite_to_team_by_signup(
    State(state): State<AppState>,
    AuthUser(user): AuthUser,
    Path((tournament_id, team_id, signup_id)): Path<(i64, i64, i64)>,
) -> WebResult<Json<Value>> {
    let pool = &state.pool;
    let precheck = helpers::load_tournament_or_404(pool, tournament_id).await?;
    let precheck_team = helpers::load_team_or_404(pool, tournament_id, team_id).await?;
    helpers::ensure_captain(&user, &precheck_team.captain_discord_id)?;
    helpers::ensure_player_teams_allowed(&precheck)?;
    helpers::ensure_registration_open(precheck.status)?;
    let auto_accept_participant: Option<i64> = sqlx::query_scalar(
        "SELECT s.discord_id FROM turnier.tournament_signups s JOIN turnier.user_profiles p ON p.discord_id = s.discord_id WHERE s.id = $1 AND s.tournament_id = $2 AND p.invite_auto_accept",
    )
    .bind(signup_id)
    .bind(tournament_id)
    .fetch_optional(pool)
    .await?;
    let fallback_tier = match auto_accept_participant {
        Some(participant_id) => {
            helpers::resolve_fallback_rank_tier(&state, tournament_id, participant_id).await?
        }
        None => None,
    };

    let mut tx = pool.begin().await?;
    let t = helpers::lock_tournament_or_404(&mut tx, tournament_id).await?;
    turnier_engine::ensure_no_pick_session(&mut tx, tournament_id).await?;
    let team = helpers::load_team_or_404(&mut *tx, tournament_id, team_id).await?;
    helpers::ensure_captain(&user, &team.captain_discord_id)?;
    helpers::ensure_player_teams_allowed(&t)?;
    helpers::ensure_registration_open(t.status)?;
    let is_bench = helpers::reserve_seat(
        &mut *tx,
        team_id,
        t.team_size,
        t.bench_slots,
        SeatRequest::Auto,
    )
    .await?;

    let signup: Option<SignupRow> = sqlx::query_as(
        r#"SELECT discord_id, discord_name, steam_id, rank, rank_score, team_id
         FROM turnier."tournament_signups" WHERE id = $1 AND tournament_id = $2"#,
    )
    .bind(signup_id)
    .bind(tournament_id)
    .fetch_optional(&mut *tx)
    .await?;
    let Some(signup) = signup else {
        return Err(WebError::not_found("Signup nicht gefunden"));
    };
    if signup.team_id.is_some() {
        return Err(WebError::conflict(
            "Spieler ist bereits einem Team zugeordnet",
        ));
    }

    let signup_discord_id = db::discord_id_to_string(signup.discord_id);
    helpers::ensure_user_not_in_tournament_team(&mut *tx, tournament_id, &signup_discord_id)
        .await?;
    let expires_at = helpers::ensure_invites_enabled(&t)?;
    let expires_at_ts = helpers::parse_timestamp(expires_at.as_deref());

    let auto_accept: bool = {
        let profile: Option<(bool,)> = sqlx::query_as(
            r#"SELECT invite_auto_accept FROM turnier."user_profiles" WHERE discord_id = $1"#,
        )
        .bind(signup.discord_id)
        .fetch_optional(&mut *tx)
        .await?;
        matches!(profile, Some((true,)))
    };

    let existing: Option<(i64, String)> = sqlx::query_as(
        r#"SELECT id, status FROM turnier."team_invitations" WHERE team_id = $1 AND discord_id = $2"#,
    )
    .bind(team_id)
    .bind(signup.discord_id)
    .fetch_optional(&mut *tx)
    .await?;

    let target_status = if auto_accept { "accepted" } else { "pending" };

    if let Some((_, ref status)) = existing {
        if status == "pending" && !auto_accept {
            return Err(WebError::conflict(
                "Für diesen Spieler existiert bereits eine offene Einladung",
            ));
        }
    }

    let invite_id: i64 = if let Some((existing_id, _)) = existing {
        sqlx::query(
            r#"UPDATE turnier."team_invitations"
             SET tournament_id = $1, signup_id = $2, status = $3, created_at = now(), expires_at = $4
             WHERE id = $5"#,
        )
        .bind(tournament_id)
        .bind(signup_id)
        .bind(target_status)
        .bind(expires_at_ts)
        .bind(existing_id)
        .execute(&mut *tx)
        .await?;
        existing_id
    } else {
        sqlx::query_scalar(
            r#"INSERT INTO turnier."team_invitations"
             (tournament_id, team_id, discord_id, signup_id, status, created_at, expires_at)
             VALUES ($1, $2, $3, $4, $5, now(), $6) RETURNING id"#,
        )
        .bind(tournament_id)
        .bind(team_id)
        .bind(signup.discord_id)
        .bind(signup_id)
        .bind(target_status)
        .bind(expires_at_ts)
        .fetch_one(&mut *tx)
        .await
        .map_err(|err| {
            map_unique_conflict(err, "Für diesen Spieler existiert bereits eine Einladung")
        })?
    };

    if auto_accept {
        let fallback_tier =
            fallback_tier.filter(|_| auto_accept_participant == Some(signup.discord_id));
        helpers::check_signup_requirements(
            &mut tx,
            tournament_id,
            signup.discord_id,
            helpers::GuardActor::TargetPlayer,
            fallback_tier,
        )
        .await?;
        let rank = RankInput {
            steam_id: signup.steam_id.clone(),
            rank: signup.rank.clone(),
            rank_score: signup.rank_score.unwrap_or(0),
        };
        helpers::add_user_to_team(
            &mut tx,
            tournament_id,
            team_id,
            &signup_discord_id,
            signup.discord_name.as_deref(),
            &rank,
            is_bench,
        )
        .await?;
        sqlx::query(r#"UPDATE turnier."team_invitations" SET status = 'accepted' WHERE id = $1"#)
            .bind(invite_id)
            .execute(&mut *tx)
            .await?;
        tx.commit().await?;
        return Ok(Json(json!({ "status": "auto_accepted" })));
    }

    tx.commit().await?;

    // Notify als Side-Effect nach Commit; is_test unterdrückt.
    if !t.is_test {
        let message = format!(
            "Du wurdest von `{}` für `{}` eingeladen.",
            team.name, t.name
        );
        if let Err(err) = state
            .notifier
            .notify_users(
                std::slice::from_ref(&signup_discord_id),
                NotificationEvent::TeamInvite,
                &message,
            )
            .await
        {
            tracing::error!(
                tournament_id, team_id, signup_id, error = %err,
                "Signup-Invite-Benachrichtigung fehlgeschlagen"
            );
        }
    }

    Ok(Json(json!({ "status": "invited" })))
}

/// `GET /api/tournaments/{tournament_id}/my-invitations`: offene Einladungen.
async fn get_my_invitations(
    State(state): State<AppState>,
    AuthUser(user): AuthUser,
    Path(tournament_id): Path<i64>,
) -> WebResult<Json<Vec<TeamInvitation>>> {
    let pool = &state.pool;
    let user_discord_id = db::parse_participant_id(&user.discord_id)?;
    helpers::load_tournament_or_404(pool, tournament_id).await?;

    #[derive(sqlx::FromRow)]
    struct Row {
        id: i64,
        tournament_id: i64,
        team_id: i64,
        team_name: Option<String>,
        status: turnier_core::InvitationStatus,
        created_at: DateTime<Utc>,
        expires_at: Option<DateTime<Utc>>,
    }

    let rows: Vec<Row> = sqlx::query_as(
        r#"SELECT ti.id, ti.tournament_id, ti.team_id, t.name AS team_name,
                ti.status, ti.created_at, ti.expires_at
         FROM turnier."team_invitations" ti JOIN turnier."teams" t ON t.id = ti.team_id
         WHERE ti.tournament_id = $1 AND ti.discord_id = $2 AND ti.status = 'pending'
           AND (ti.expires_at IS NULL OR ti.expires_at > now())
         ORDER BY ti.created_at DESC"#,
    )
    .bind(tournament_id)
    .bind(user_discord_id)
    .fetch_all(pool)
    .await?;

    let invitations = rows
        .into_iter()
        .map(|r| TeamInvitation {
            id: r.id,
            tournament_id: r.tournament_id,
            team_id: r.team_id,
            team_name: r.team_name,
            status: r.status,
            created_at: db::ts_to_string(r.created_at),
            expires_at: r.expires_at.map(db::ts_to_string),
        })
        .collect();
    Ok(Json(invitations))
}

/// Eine `team_invitations`-Zeile für accept.
#[derive(sqlx::FromRow)]
struct InvitationRow {
    discord_id: i64,
    team_id: i64,
    status: String,
    expires_at: Option<DateTime<Utc>>,
}

fn ensure_invitation_open(
    invitation: Option<&InvitationRow>,
    user_discord_id: i64,
) -> WebResult<&InvitationRow> {
    let Some(invitation) = invitation else {
        return Err(WebError::not_found("Einladung nicht gefunden"));
    };
    if invitation.discord_id != user_discord_id {
        return Err(WebError::forbidden("Diese Einladung gehört nicht zu dir"));
    }
    if invitation.status != "pending" {
        return Err(WebError::bad_request("Einladung ist nicht mehr offen"));
    }
    if invitation
        .expires_at
        .is_some_and(|expires| expires <= chrono::Utc::now())
    {
        return Err(WebError::bad_request("Einladung ist abgelaufen"));
    }
    Ok(invitation)
}

/// `POST .../invitations/{invite_id}/accept`: Einladung annehmen.
async fn accept_team_invitation(
    State(state): State<AppState>,
    AuthUser(user): AuthUser,
    Path((tournament_id, invite_id)): Path<(i64, i64)>,
) -> WebResult<Json<Value>> {
    let pool = &state.pool;
    let user_discord_id = db::parse_participant_id(&user.discord_id)?;
    helpers::precheck_player_team_registration(pool, tournament_id).await?;
    let open_invitation: Option<InvitationRow> = sqlx::query_as(
        r#"SELECT discord_id, team_id, status, expires_at
         FROM turnier."team_invitations" WHERE id = $1 AND tournament_id = $2"#,
    )
    .bind(invite_id)
    .bind(tournament_id)
    .fetch_optional(pool)
    .await?;
    ensure_invitation_open(open_invitation.as_ref(), user_discord_id)?;
    let fallback_tier =
        helpers::resolve_fallback_rank_tier(&state, tournament_id, user_discord_id).await?;

    // Rangdaten aus vorhandenem Signup, sonst frisch vom Resolver.
    let signup: Option<SignupRow> = sqlx::query_as(
        r#"SELECT discord_id, discord_name, steam_id, rank, rank_score, team_id
         FROM turnier."tournament_signups" WHERE tournament_id = $1 AND discord_id = $2"#,
    )
    .bind(tournament_id)
    .bind(user_discord_id)
    .fetch_optional(pool)
    .await?;

    let (rank, discord_name) = if let Some(signup) = signup {
        let discord_name = user
            .discord_name
            .clone()
            .filter(|n| !n.is_empty())
            .or(signup.discord_name);
        (
            RankInput {
                steam_id: signup.steam_id,
                rank: signup.rank,
                rank_score: signup.rank_score.unwrap_or(0),
            },
            discord_name,
        )
    } else {
        (
            helpers::load_rank_input(&state, &user.discord_id).await,
            user.discord_name.clone(),
        )
    };

    let mut tx = pool.begin().await?;
    let t = helpers::lock_tournament_or_404(&mut tx, tournament_id).await?;
    turnier_engine::ensure_no_pick_session(&mut tx, tournament_id).await?;
    let invitation: Option<InvitationRow> = sqlx::query_as(
        r#"SELECT discord_id, team_id, status, expires_at
         FROM turnier."team_invitations" WHERE id = $1 AND tournament_id = $2 FOR UPDATE"#,
    )
    .bind(invite_id)
    .bind(tournament_id)
    .fetch_optional(&mut *tx)
    .await?;
    let invitation = ensure_invitation_open(invitation.as_ref(), user_discord_id)?;

    helpers::ensure_player_teams_allowed(&t)?;
    helpers::ensure_registration_open(t.status)?;
    helpers::load_team_or_404(&mut *tx, tournament_id, invitation.team_id).await?;
    let is_bench = helpers::reserve_seat(
        &mut *tx,
        invitation.team_id,
        t.team_size,
        t.bench_slots,
        SeatRequest::Auto,
    )
    .await?;
    helpers::ensure_user_not_in_tournament_team(&mut *tx, tournament_id, &user.discord_id).await?;
    helpers::check_signup_requirements(
        &mut tx,
        tournament_id,
        user_discord_id,
        helpers::GuardActor::SelfUser,
        fallback_tier,
    )
    .await?;

    helpers::add_user_to_team(
        &mut tx,
        tournament_id,
        invitation.team_id,
        &user.discord_id,
        discord_name.as_deref(),
        &rank,
        is_bench,
    )
    .await?;
    sqlx::query(r#"UPDATE turnier."team_invitations" SET status = 'accepted' WHERE id = $1"#)
        .bind(invite_id)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;

    Ok(Json(
        json!({ "status": "accepted", "invite_id": invite_id }),
    ))
}

/// `POST .../invitations/{invite_id}/reject`: Einladung ablehnen.
/// KEIN `_ensure_registration_open`-Gate (anders als accept, 1:1 erhalten).
async fn reject_team_invitation(
    State(state): State<AppState>,
    AuthUser(user): AuthUser,
    Path((tournament_id, invite_id)): Path<(i64, i64)>,
) -> WebResult<Json<Value>> {
    let pool = &state.pool;
    let user_discord_id = db::parse_participant_id(&user.discord_id)?;
    helpers::load_tournament_or_404(pool, tournament_id).await?;

    let invitation: Option<(i64, String)> = sqlx::query_as(
        r#"SELECT discord_id, status FROM turnier."team_invitations" WHERE id = $1 AND tournament_id = $2"#,
    )
    .bind(invite_id)
    .bind(tournament_id)
    .fetch_optional(pool)
    .await?;
    let Some((discord_id, status)) = invitation else {
        return Err(WebError::not_found("Einladung nicht gefunden"));
    };
    if discord_id != user_discord_id {
        return Err(WebError::forbidden("Diese Einladung gehört nicht zu dir"));
    }
    if status != "pending" {
        return Err(WebError::bad_request("Einladung ist nicht mehr offen"));
    }

    let rejected = sqlx::query(
        r#"UPDATE turnier."team_invitations" SET status = 'rejected'
         WHERE id = $1 AND status = 'pending'"#,
    )
    .bind(invite_id)
    .execute(pool)
    .await?;
    if rejected.rows_affected() == 0 {
        return Err(WebError::bad_request("Einladung ist nicht mehr offen"));
    }

    Ok(Json(
        json!({ "status": "rejected", "invite_id": invite_id }),
    ))
}

/// `POST /api/tournaments/{tournament_id}/teams/{team_id}/apply`: auf Team
/// bewerben (nur `recruitment_status = 'application'`).
async fn apply_to_team(
    State(state): State<AppState>,
    AuthUser(user): AuthUser,
    Path((tournament_id, team_id)): Path<(i64, i64)>,
    body: Bytes,
) -> WebResult<Json<Value>> {
    let as_bench = helpers::bench_wish(&body)?;
    let pool = &state.pool;
    helpers::ensure_consent(pool, &user.discord_id).await?;
    let user_discord_id = db::parse_participant_id(&user.discord_id)?;
    helpers::precheck_player_team_registration(pool, tournament_id).await?;
    let discord_name =
        helpers::resolve_discord_name(pool, &user.discord_id, user.discord_name.as_deref()).await?;
    let fallback_tier =
        helpers::resolve_fallback_rank_tier(&state, tournament_id, user_discord_id).await?;

    let mut tx = pool.begin().await?;
    let t = helpers::lock_tournament_or_404(&mut tx, tournament_id).await?;
    turnier_engine::ensure_no_pick_session(&mut tx, tournament_id).await?;
    helpers::ensure_player_teams_allowed(&t)?;
    helpers::ensure_registration_open(t.status)?;
    let team = helpers::load_team_or_404(&mut *tx, tournament_id, team_id).await?;
    if team.recruitment_status != turnier_core::RecruitmentStatus::Application {
        return Err(WebError::forbidden(
            "Dieses Team nimmt aktuell keine Bewerbungen an",
        ));
    }
    if as_bench && t.bench_slots <= 0 {
        return Err(WebError::bad_request(SeatError::BenchOff.message()));
    }

    helpers::ensure_user_not_in_tournament_team(&mut *tx, tournament_id, &user.discord_id).await?;

    let existing: Option<(i64, String)> = sqlx::query_as(
        r#"SELECT id, status FROM turnier."team_applications" WHERE team_id = $1 AND discord_id = $2"#,
    )
    .bind(team_id)
    .bind(user_discord_id)
    .fetch_optional(&mut *tx)
    .await?;

    if let Some((_, ref status)) = existing {
        if status == "pending" {
            return Err(WebError::conflict(
                "Für dieses Team existiert bereits eine offene Bewerbung",
            ));
        }
    }

    helpers::check_signup_requirements(
        &mut tx,
        tournament_id,
        user_discord_id,
        helpers::GuardActor::SelfUser,
        fallback_tier,
    )
    .await?;

    if let Some((id, _)) = existing {
        sqlx::query(
            r#"UPDATE turnier."team_applications"
             SET discord_name = $1, status = 'pending', as_bench = $2, created_at = now()
             WHERE id = $3"#,
        )
        .bind(&discord_name)
        .bind(as_bench)
        .bind(id)
        .execute(&mut *tx)
        .await?;
    } else {
        sqlx::query(
            r#"INSERT INTO turnier."team_applications"
             (team_id, discord_id, discord_name, status, as_bench, created_at)
             VALUES ($1, $2, $3, 'pending', $4, now())"#,
        )
        .bind(team_id)
        .bind(user_discord_id)
        .bind(&discord_name)
        .bind(as_bench)
        .execute(&mut *tx)
        .await
        .map_err(|err| {
            map_unique_conflict(err, "Für dieses Team existiert bereits eine Bewerbung")
        })?;
    }
    tx.commit().await?;

    Ok(Json(json!({ "status": "applied", "team_id": team_id })))
}

/// `GET .../teams/{team_id}/applications`: Bewerbungen eines Teams (Captain|Mod).
async fn get_team_applications(
    State(state): State<AppState>,
    AuthUser(user): AuthUser,
    Path((tournament_id, team_id)): Path<(i64, i64)>,
) -> WebResult<Json<Vec<TeamApplication>>> {
    let pool = &state.pool;
    helpers::load_tournament_or_404(pool, tournament_id).await?;
    let team = helpers::load_team_or_404(pool, tournament_id, team_id).await?;
    helpers::ensure_captain_or_mod(&user, &team.captain_discord_id)?;

    #[derive(sqlx::FromRow)]
    struct Row {
        id: i64,
        team_id: i64,
        discord_name: String,
        status: turnier_core::ApplicationStatus,
        as_bench: bool,
        created_at: DateTime<Utc>,
    }

    let rows: Vec<Row> = sqlx::query_as(
        r#"SELECT id, team_id, discord_name, status, as_bench, created_at
         FROM turnier."team_applications" WHERE team_id = $1 ORDER BY created_at DESC"#,
    )
    .bind(team_id)
    .fetch_all(pool)
    .await?;

    let applications = rows
        .into_iter()
        .map(|r| TeamApplication {
            id: r.id,
            team_id: r.team_id,
            discord_name: r.discord_name,
            status: r.status,
            as_bench: r.as_bench,
            created_at: db::ts_to_string(r.created_at),
        })
        .collect();
    Ok(Json(applications))
}

/// Eine `team_applications`-Zeile für accept/reject.
#[derive(sqlx::FromRow)]
struct ApplicationRow {
    discord_id: i64,
    discord_name: String,
}

/// `POST .../applications/{app_id}/accept`: Bewerbung annehmen (Captain|Mod).
async fn accept_team_application(
    State(state): State<AppState>,
    AuthUser(user): AuthUser,
    Path((tournament_id, team_id, app_id)): Path<(i64, i64, i64)>,
) -> WebResult<Json<Value>> {
    let pool = &state.pool;
    let precheck = helpers::load_tournament_or_404(pool, tournament_id).await?;
    let precheck_team = helpers::load_team_or_404(pool, tournament_id, team_id).await?;
    helpers::ensure_captain_or_mod(&user, &precheck_team.captain_discord_id)?;
    helpers::ensure_player_teams_allowed(&precheck)?;
    helpers::ensure_registration_open(precheck.status)?;
    let application: Option<ApplicationRow> = sqlx::query_as(
        r#"SELECT discord_id, discord_name FROM turnier."team_applications"
         WHERE id = $1 AND team_id = $2"#,
    )
    .bind(app_id)
    .bind(team_id)
    .fetch_optional(pool)
    .await?;
    let Some(application) = application else {
        return Err(WebError::not_found("Bewerbung nicht gefunden"));
    };
    let application_discord_id = db::discord_id_to_string(application.discord_id);
    let fallback_tier =
        helpers::resolve_fallback_rank_tier(&state, tournament_id, application.discord_id).await?;

    // Rangdaten aus vorhandenem Signup, sonst frisch vom Resolver.
    let signup: Option<SignupRow> = sqlx::query_as(
        r#"SELECT discord_id, discord_name, steam_id, rank, rank_score, team_id
         FROM turnier."tournament_signups" WHERE tournament_id = $1 AND discord_id = $2"#,
    )
    .bind(tournament_id)
    .bind(application.discord_id)
    .fetch_optional(pool)
    .await?;

    let (rank, discord_name) = if let Some(signup) = signup {
        let discord_name = signup
            .discord_name
            .filter(|n| !n.is_empty())
            .unwrap_or_else(|| application.discord_name.clone());
        (
            RankInput {
                steam_id: signup.steam_id,
                rank: signup.rank,
                rank_score: signup.rank_score.unwrap_or(0),
            },
            discord_name,
        )
    } else {
        (
            helpers::load_rank_input(&state, &application_discord_id).await,
            application.discord_name.clone(),
        )
    };

    let mut tx = pool.begin().await?;
    let t = helpers::lock_tournament_or_404(&mut tx, tournament_id).await?;
    turnier_engine::ensure_no_pick_session(&mut tx, tournament_id).await?;
    let team = helpers::load_team_or_404(&mut *tx, tournament_id, team_id).await?;
    helpers::ensure_captain_or_mod(&user, &team.captain_discord_id)?;
    helpers::ensure_player_teams_allowed(&t)?;
    helpers::ensure_registration_open(t.status)?;
    let locked: Option<(i64, String, bool)> = sqlx::query_as(
        r#"SELECT discord_id, status, as_bench FROM turnier."team_applications"
         WHERE id = $1 AND team_id = $2 FOR UPDATE"#,
    )
    .bind(app_id)
    .bind(team_id)
    .fetch_optional(&mut *tx)
    .await?;
    let as_bench = match locked {
        Some((discord_id, status, as_bench)) if discord_id == application.discord_id => {
            if status != "pending" {
                return Err(WebError::bad_request("Bewerbung ist nicht mehr offen"));
            }
            as_bench
        }
        _ => return Err(WebError::not_found("Bewerbung nicht gefunden")),
    };
    let request = if as_bench {
        SeatRequest::Bench
    } else {
        SeatRequest::Auto
    };
    let is_bench =
        helpers::reserve_seat(&mut *tx, team_id, t.team_size, t.bench_slots, request).await?;
    helpers::ensure_user_not_in_tournament_team(&mut *tx, tournament_id, &application_discord_id)
        .await?;
    helpers::check_signup_requirements(
        &mut tx,
        tournament_id,
        application.discord_id,
        helpers::GuardActor::TargetPlayer,
        fallback_tier,
    )
    .await?;

    helpers::add_user_to_team(
        &mut tx,
        tournament_id,
        team_id,
        &application_discord_id,
        Some(&discord_name),
        &rank,
        is_bench,
    )
    .await?;
    sqlx::query(r#"UPDATE turnier."team_applications" SET status = 'accepted' WHERE id = $1"#)
        .bind(app_id)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;

    Ok(Json(
        json!({ "status": "accepted", "application_id": app_id }),
    ))
}

/// `POST .../applications/{app_id}/reject`: Bewerbung ablehnen (Captain|Mod).
/// KEIN registration-Gate (anders als accept, 1:1 erhalten).
async fn reject_team_application(
    State(state): State<AppState>,
    AuthUser(user): AuthUser,
    Path((tournament_id, team_id, app_id)): Path<(i64, i64, i64)>,
) -> WebResult<Json<Value>> {
    let pool = &state.pool;
    helpers::load_tournament_or_404(pool, tournament_id).await?;
    let team = helpers::load_team_or_404(pool, tournament_id, team_id).await?;
    helpers::ensure_captain_or_mod(&user, &team.captain_discord_id)?;

    let application: Option<(String,)> = sqlx::query_as(
        r#"SELECT status FROM turnier."team_applications" WHERE id = $1 AND team_id = $2"#,
    )
    .bind(app_id)
    .bind(team_id)
    .fetch_optional(pool)
    .await?;
    let Some((status,)) = application else {
        return Err(WebError::not_found("Bewerbung nicht gefunden"));
    };
    if status != "pending" {
        return Err(WebError::bad_request("Bewerbung ist nicht mehr offen"));
    }

    let rejected = sqlx::query(
        r#"UPDATE turnier."team_applications" SET status = 'rejected'
         WHERE id = $1 AND status = 'pending'"#,
    )
    .bind(app_id)
    .execute(pool)
    .await?;
    if rejected.rows_affected() == 0 {
        return Err(WebError::bad_request("Bewerbung ist nicht mehr offen"));
    }

    Ok(Json(
        json!({ "status": "rejected", "application_id": app_id }),
    ))
}
