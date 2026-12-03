//! Team- und Teilnehmer-Verwaltung: Teams anlegen/umbenennen/löschen,
//! Recruiting-Status, Bewerbungen listen/annehmen/ablehnen, Captain wechseln,
//! Mitglieder entfernen/verschieben/direkt hinzufügen, Solo-Signups zuweisen/löschen.

use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::routing::{delete, get, patch, post, put};
use axum::{Json, Router};
use chrono::{DateTime, Utc};
use serde::Deserialize;
use serde_json::{json, Value};
use sqlx::{Postgres, Row, Transaction};

use turnier_core::bench::SeatRequest;
use turnier_core::{
    ApplicationStatus, RecruitmentStatus, Team, TeamApplication, TeamRole, TournamentSignup,
    TournamentStatus,
};

use crate::db;
use crate::error::{map_unique_conflict, WebError, WebResult};
use crate::extract::{AdminUser, ModUser};
use crate::state::AppState;

use super::helpers::{
    audit, count_team_members, ensure_participant_management_allowed, ensure_team_not_locked,
    load_team_application_or_404, load_team_or_404, load_tournament_or_404,
    reassign_or_clear_captain, upsert_signup_for_team, upsert_signup_from_member, MemberSnapshot,
};
use super::loaders::load_team_detail;

/// Router der Team-/Teilnehmer-Endpunkte.
pub fn router() -> Router<AppState> {
    Router::new()
        .route(
            "/api/admin/tournaments/{tournament_id}/teams",
            post(create_team),
        )
        .route(
            "/api/admin/tournaments/{tournament_id}/teams/{team_id}",
            put(rename_team).delete(delete_team),
        )
        .route(
            "/api/admin/tournaments/{tournament_id}/teams/{team_id}/recruiting",
            patch(update_recruiting),
        )
        .route(
            "/api/admin/tournaments/{tournament_id}/teams/{team_id}/applications",
            get(list_applications),
        )
        .route(
            "/api/admin/tournaments/{tournament_id}/teams/{team_id}/applications/{app_id}/accept",
            post(accept_application),
        )
        .route(
            "/api/admin/tournaments/{tournament_id}/teams/{team_id}/applications/{app_id}/reject",
            post(reject_application),
        )
        .route(
            "/api/admin/tournaments/{tournament_id}/teams/{team_id}/captain",
            put(change_captain),
        )
        .route(
            "/api/admin/tournaments/{tournament_id}/teams/{team_id}/members/{discord_id}",
            delete(remove_member),
        )
        .route(
            "/api/admin/tournaments/{tournament_id}/teams/{team_id}/members/{discord_id}/lineup",
            patch(update_member_lineup),
        )
        .route(
            "/api/admin/tournaments/{tournament_id}/teams/{team_id}/members/move",
            post(move_member),
        )
        .route(
            "/api/admin/tournaments/{tournament_id}/teams/{team_id}/signups/assign",
            post(assign_signup),
        )
        .route(
            "/api/admin/tournaments/{tournament_id}/teams/{team_id}/add-member",
            post(add_member),
        )
        .route(
            "/api/admin/tournaments/{tournament_id}/signups/{signup_id}",
            delete(delete_signup),
        )
        .route(
            "/api/admin/tournaments/{tournament_id}/signups",
            post(add_signup_by_name),
        )
}

/// Body mit einem `name`-Feld (create/rename).
#[derive(Debug, Deserialize)]
struct NameBody {
    #[serde(default)]
    name: Option<String>,
}

/// Validiert einen Team-Namen (2–32 Zeichen nach Trim).
fn validate_team_name(raw: Option<&str>) -> WebResult<String> {
    turnier_engine::check_team_name(raw.unwrap_or("")).map_err(WebError::bad_request)
}

fn member_role(member_count: i64, captain_discord_id: i64, is_bench: bool) -> TeamRole {
    if !is_bench && (member_count == 0 || captain_discord_id == 0) {
        TeamRole::Captain
    } else {
        TeamRole::Member
    }
}

/// `POST /api/admin/tournaments/{id}/teams`: leeres Team anlegen (201).
async fn create_team(
    State(state): State<AppState>,
    ModUser(user): ModUser,
    Path(tournament_id): Path<i64>,
    Json(body): Json<NameBody>,
) -> WebResult<(StatusCode, Json<Team>)> {
    let name = validate_team_name(body.name.as_deref())?;

    let mut tx = state.pool.begin().await?;
    let tournament = crate::public::helpers::lock_tournament_row(&mut tx, tournament_id).await?;
    turnier_engine::ensure_no_pick_session(&mut tx, tournament_id).await?;
    ensure_participant_management_allowed(tournament.try_get("status")?)?;
    let name_key = turnier_engine::name_key(&name);

    let exists: Option<i64> = sqlx::query_scalar(
        r#"SELECT id FROM turnier."teams" WHERE tournament_id = $1 AND name_key = $2"#,
    )
    .bind(tournament_id)
    .bind(&name_key)
    .fetch_optional(&mut *tx)
    .await?;
    if exists.is_some() {
        return Err(WebError::conflict(
            "Ein Team mit diesem Namen existiert bereits",
        ));
    }

    let team_id = crate::public::helpers::insert_team(
        &mut tx,
        tournament_id,
        &name,
        0,
        RecruitmentStatus::Open,
    )
    .await?;

    audit(
        &mut *tx,
        "team_create_admin",
        &user.discord_id,
        json!({ "tournament_id": tournament_id, "team_id": team_id, "name": name }),
    )
    .await?;
    tx.commit().await?;

    let team = load_team_detail(&state, team_id).await?;
    Ok((StatusCode::CREATED, Json(team)))
}

/// `PUT /api/admin/tournaments/{id}/teams/{team_id}`: Team umbenennen.
async fn rename_team(
    State(state): State<AppState>,
    ModUser(user): ModUser,
    Path((tournament_id, team_id)): Path<(i64, i64)>,
    Json(body): Json<NameBody>,
) -> WebResult<Json<Team>> {
    let name = validate_team_name(body.name.as_deref())?;

    let mut tx = state.pool.begin().await?;
    let tournament = crate::public::helpers::lock_tournament_row(&mut tx, tournament_id).await?;
    ensure_participant_management_allowed(tournament.try_get("status")?)?;
    load_team_or_404(&mut *tx, tournament_id, team_id).await?;
    let name_key = turnier_engine::name_key(&name);

    let exists: Option<i64> = sqlx::query_scalar(
        r#"SELECT id FROM turnier."teams" WHERE tournament_id = $1 AND name_key = $2 AND id != $3"#,
    )
    .bind(tournament_id)
    .bind(&name_key)
    .bind(team_id)
    .fetch_optional(&mut *tx)
    .await?;
    if exists.is_some() {
        return Err(WebError::conflict(
            "Ein Team mit diesem Namen existiert bereits",
        ));
    }

    sqlx::query(r#"UPDATE turnier."teams" SET name = $1, name_key = $2 WHERE id = $3"#)
        .bind(&name)
        .bind(&name_key)
        .bind(team_id)
        .execute(&mut *tx)
        .await
        .map_err(|err| map_unique_conflict(err, "Ein Team mit diesem Namen existiert bereits"))?;
    audit(
        &mut *tx,
        "team_rename_admin",
        &user.discord_id,
        json!({ "tournament_id": tournament_id, "team_id": team_id, "name": name }),
    )
    .await?;
    tx.commit().await?;

    Ok(Json(load_team_detail(&state, team_id).await?))
}

/// Body von `recruiting` (`recruitment_status` Pflicht).
#[derive(Debug, Deserialize)]
struct RecruitingBody {
    #[serde(default)]
    recruitment_status: Option<String>,
}

/// `PATCH .../teams/{team_id}/recruiting`: Recruiting-Status setzen.
async fn update_recruiting(
    State(state): State<AppState>,
    ModUser(user): ModUser,
    Path((tournament_id, team_id)): Path<(i64, i64)>,
    Json(body): Json<RecruitingBody>,
) -> WebResult<Json<Value>> {
    let raw = body
        .recruitment_status
        .as_deref()
        .ok_or_else(|| WebError::bad_request("recruitment_status ist erforderlich"))?;
    let status = crate::public::helpers::parse_recruitment_status(raw)?;

    let mut tx = state.pool.begin().await?;
    let tournament = crate::public::helpers::lock_tournament_row(&mut tx, tournament_id).await?;
    ensure_participant_management_allowed(tournament.try_get("status")?)?;
    load_team_or_404(&mut *tx, tournament_id, team_id).await?;

    sqlx::query(r#"UPDATE turnier."teams" SET recruitment_status = $1 WHERE id = $2"#)
        .bind(status)
        .bind(team_id)
        .execute(&mut *tx)
        .await?;
    audit(
        &mut *tx,
        "team_recruitment_status_admin",
        &user.discord_id,
        json!({ "tournament_id": tournament_id, "team_id": team_id, "recruitment_status": status }),
    )
    .await?;
    tx.commit().await?;

    Ok(Json(
        json!({ "status": "ok", "team_id": team_id, "recruitment_status": status }),
    ))
}

/// `GET .../teams/{team_id}/applications`: Bewerbungen eines Teams listen.
async fn list_applications(
    State(state): State<AppState>,
    _mod: ModUser,
    Path((tournament_id, team_id)): Path<(i64, i64)>,
) -> WebResult<Json<Vec<TeamApplication>>> {
    let tournament = load_tournament_or_404(&state.pool, tournament_id).await?;
    ensure_participant_management_allowed(tournament.try_get("status")?)?;
    load_team_or_404(&state.pool, tournament_id, team_id).await?;

    #[derive(sqlx::FromRow)]
    struct AppRow {
        id: i64,
        team_id: i64,
        discord_name: String,
        status: String,
        as_bench: bool,
        created_at: DateTime<Utc>,
    }
    let rows: Vec<AppRow> = sqlx::query_as(
        r#"SELECT id, team_id, discord_name, status, as_bench, created_at FROM turnier."team_applications"
         WHERE team_id = $1 ORDER BY created_at DESC, id DESC"#,
    )
    .bind(team_id)
    .fetch_all(&state.pool)
    .await?;
    let mut apps = Vec::with_capacity(rows.len());
    for r in rows {
        let status: ApplicationStatus = serde_json::from_value(json!(r.status))
            .map_err(|_| WebError::internal("Ungültiger Bewerbungsstatus in der DB"))?;
        apps.push(TeamApplication {
            id: r.id,
            team_id: r.team_id,
            discord_name: r.discord_name,
            status,
            as_bench: r.as_bench,
            created_at: db::ts_to_string(r.created_at),
        });
    }
    Ok(Json(apps))
}

/// `POST .../applications/{app_id}/accept`: Bewerbung annehmen, Spieler ins Team.
async fn accept_application(
    State(state): State<AppState>,
    ModUser(user): ModUser,
    Path((tournament_id, team_id, app_id)): Path<(i64, i64, i64)>,
) -> WebResult<Json<Value>> {
    let mut tx = state.pool.begin().await?;
    let tournament = crate::public::helpers::lock_tournament_row(&mut tx, tournament_id).await?;
    turnier_engine::ensure_no_pick_session(&mut tx, tournament_id).await?;
    ensure_participant_management_allowed(tournament.try_get("status")?)?;
    let team_size: i64 = tournament.get("team_size");
    let target_team = load_team_or_404(&mut *tx, tournament_id, team_id).await?;
    let captain: i64 = target_team.get("captain_discord_id");
    let application = load_team_application_or_404(&mut *tx, team_id, app_id).await?;

    let app_status: String = application.get("status");
    if app_status != "pending" {
        return Err(WebError::bad_request(
            "Nur ausstehende Bewerbungen können angenommen werden",
        ));
    }
    let app_discord_id_i64: i64 = application.get("discord_id");
    let app_discord_id = db::discord_id_to_string(app_discord_id_i64);
    let app_discord_name: Option<String> = application.get("discord_name");
    let app_as_bench: bool = application.try_get("as_bench")?;
    let bench_slots: i64 = tournament.try_get("bench_slots")?;
    let is_bench = crate::public::helpers::reserve_seat(
        &mut *tx,
        team_id,
        team_size,
        bench_slots,
        if app_as_bench {
            SeatRequest::Bench
        } else {
            SeatRequest::Auto
        },
    )
    .await?;

    // Bereits in einem Team dieses Turniers?
    let already: Option<i64> = sqlx::query_scalar(
        r#"SELECT 1::BIGINT FROM turnier."team_members" tm JOIN turnier."teams" t ON tm.team_id = t.id
         WHERE t.tournament_id = $1 AND tm.discord_id = $2"#,
    )
    .bind(tournament_id)
    .bind(app_discord_id_i64)
    .fetch_optional(&mut *tx)
    .await?;
    if already.is_some() {
        return Err(WebError::conflict(
            "Spieler ist bereits Mitglied in einem Team dieses Turniers",
        ));
    }

    // Signup-Daten (falls vorhanden) übernehmen.
    let signup = sqlx::query(
        r#"SELECT discord_name, steam_id, rank, rank_score, team_id
         FROM turnier."tournament_signups" WHERE tournament_id = $1 AND discord_id = $2"#,
    )
    .bind(tournament_id)
    .bind(app_discord_id_i64)
    .fetch_optional(&mut *tx)
    .await?;

    let mut effective_name = app_discord_name.clone();
    let mut steam_id: Option<String> = None;
    let mut rank: Option<String> = None;
    let mut rank_score: i64 = 0;
    if let Some(s) = &signup {
        let s_team_id: Option<i64> = s.get("team_id");
        // Bereits einem ANDEREN Team zugeordnet (None oder eigenes Team sind ok).
        if s_team_id.is_some() && s_team_id != Some(team_id) {
            return Err(WebError::conflict(
                "Spieler ist bereits einem anderen Team zugeordnet",
            ));
        }
        let s_name: Option<String> = s.get("discord_name");
        if let Some(n) = s_name {
            if !n.is_empty() {
                effective_name = Some(n);
            }
        }
        steam_id = s.get("steam_id");
        rank = s.get("rank");
        rank_score = s.get::<Option<i64>, _>("rank_score").unwrap_or(0);
    }

    let count = count_team_members(&mut *tx, team_id).await?;
    let role = member_role(count, captain, is_bench);

    insert_member(
        &mut tx,
        team_id,
        &app_discord_id,
        effective_name.as_deref(),
        steam_id.as_deref(),
        rank.as_deref(),
        rank_score,
        role,
        is_bench,
    )
    .await?;
    upsert_signup_for_team(
        &mut tx,
        tournament_id,
        &app_discord_id,
        effective_name.as_deref(),
        steam_id.as_deref(),
        rank.as_deref(),
        rank_score,
        team_id,
    )
    .await?;
    if role == TeamRole::Captain {
        set_captain(&mut tx, team_id, &app_discord_id).await?;
    }
    sqlx::query(r#"UPDATE turnier."team_applications" SET status = $1 WHERE id = $2"#)
        .bind("accepted")
        .bind(app_id)
        .execute(&mut *tx)
        .await?;

    audit(
        &mut *tx,
        "team_application_accept_admin",
        &user.discord_id,
        json!({
            "tournament_id": tournament_id,
            "team_id": team_id,
            "application_id": app_id,
            "discord_id": app_discord_id,
        }),
    )
    .await?;
    tx.commit().await?;

    Ok(Json(json!({
        "status": ApplicationStatus::Accepted,
        "application_id": app_id,
        "team_id": team_id,
    })))
}

/// `POST .../applications/{app_id}/reject`: Bewerbung ablehnen.
async fn reject_application(
    State(state): State<AppState>,
    ModUser(user): ModUser,
    Path((tournament_id, team_id, app_id)): Path<(i64, i64, i64)>,
) -> WebResult<Json<Value>> {
    let mut tx = state.pool.begin().await?;
    let tournament = crate::public::helpers::lock_tournament_row(&mut tx, tournament_id).await?;
    ensure_participant_management_allowed(tournament.try_get("status")?)?;
    load_team_or_404(&mut *tx, tournament_id, team_id).await?;
    let application = load_team_application_or_404(&mut *tx, team_id, app_id).await?;
    let app_status: String = application.get("status");
    if app_status != "pending" {
        return Err(WebError::bad_request(
            "Nur ausstehende Bewerbungen können abgelehnt werden",
        ));
    }
    let app_discord_id = db::discord_id_to_string(application.get("discord_id"));

    sqlx::query(r#"UPDATE turnier."team_applications" SET status = $1 WHERE id = $2"#)
        .bind("rejected")
        .bind(app_id)
        .execute(&mut *tx)
        .await?;
    audit(
        &mut *tx,
        "team_application_reject_admin",
        &user.discord_id,
        json!({
            "tournament_id": tournament_id,
            "team_id": team_id,
            "application_id": app_id,
            "discord_id": app_discord_id,
        }),
    )
    .await?;
    tx.commit().await?;

    Ok(Json(json!({
        "status": ApplicationStatus::Rejected,
        "application_id": app_id,
        "team_id": team_id,
    })))
}

/// `DELETE .../teams/{team_id}`: Team löschen (nur ohne Turnier-Historie).
async fn delete_team(
    State(state): State<AppState>,
    ModUser(user): ModUser,
    Path((tournament_id, team_id)): Path<(i64, i64)>,
) -> WebResult<Json<Value>> {
    let mut tx = state.pool.begin().await?;
    let tournament = crate::public::helpers::lock_tournament_row(&mut tx, tournament_id).await?;
    turnier_engine::ensure_no_pick_session(&mut tx, tournament_id).await?;
    ensure_participant_management_allowed(tournament.try_get("status")?)?;
    let team = load_team_or_404(&mut *tx, tournament_id, team_id).await?;
    let team_name: String = team.get("name");
    ensure_team_not_locked(&mut tx, team_id).await?;

    // Mitglieder als Solo-Signups zurücklegen.
    let members = sqlx::query(
        r#"SELECT discord_id, discord_name, steam_id, rank, rank_score FROM turnier."team_members"
         WHERE team_id = $1 ORDER BY joined_at"#,
    )
    .bind(team_id)
    .fetch_all(&mut *tx)
    .await?;
    for m in &members {
        let snap = MemberSnapshot {
            discord_id: db::discord_id_to_string(m.get("discord_id")),
            discord_name: m.get("discord_name"),
            steam_id: m.get("steam_id"),
            rank: m.get("rank"),
            rank_score: m.get::<Option<i64>, _>("rank_score").unwrap_or(0),
        };
        upsert_signup_from_member(&mut tx, tournament_id, &snap).await?;
    }

    sqlx::query(r#"UPDATE turnier."tournament_signups" SET team_id = NULL WHERE tournament_id = $1 AND team_id = $2"#)
        .bind(tournament_id)
        .bind(team_id)
        .execute(&mut *tx)
        .await?;
    sqlx::query(r#"DELETE FROM turnier."team_members" WHERE team_id = $1"#)
        .bind(team_id)
        .execute(&mut *tx)
        .await?;
    sqlx::query(r#"DELETE FROM turnier."team_applications" WHERE team_id = $1"#)
        .bind(team_id)
        .execute(&mut *tx)
        .await?;
    sqlx::query(r#"DELETE FROM turnier."team_invitations" WHERE team_id = $1"#)
        .bind(team_id)
        .execute(&mut *tx)
        .await?;
    sqlx::query(r#"DELETE FROM turnier."teams" WHERE id = $1"#)
        .bind(team_id)
        .execute(&mut *tx)
        .await?;

    audit(
        &mut *tx,
        "team_delete_admin",
        &user.discord_id,
        json!({ "tournament_id": tournament_id, "team_id": team_id, "name": team_name }),
    )
    .await?;
    tx.commit().await?;

    Ok(Json(json!({ "status": "gelöscht", "team_id": team_id })))
}

/// Body mit `discord_id` (captain wechseln).
#[derive(Debug, Deserialize)]
struct DiscordIdBody {
    #[serde(default)]
    discord_id: Option<String>,
}

/// `PUT .../teams/{team_id}/captain`: Captain innerhalb des Teams wechseln.
async fn change_captain(
    State(state): State<AppState>,
    ModUser(user): ModUser,
    Path((tournament_id, team_id)): Path<(i64, i64)>,
    Json(body): Json<DiscordIdBody>,
) -> WebResult<Json<Team>> {
    let discord_id = body.discord_id.unwrap_or_default().trim().to_string();
    if discord_id.is_empty() {
        return Err(WebError::bad_request("discord_id ist erforderlich"));
    }
    let discord_id_i64 = db::parse_participant_id(&discord_id)?;

    let mut tx = state.pool.begin().await?;
    let tournament = crate::public::helpers::lock_tournament_row(&mut tx, tournament_id).await?;
    turnier_engine::ensure_no_pick_session(&mut tx, tournament_id).await?;
    ensure_participant_management_allowed(tournament.try_get("status")?)?;
    let team_size: i64 = tournament.try_get("team_size")?;
    let team = load_team_or_404(&mut *tx, tournament_id, team_id).await?;
    let old_captain: i64 = team.try_get("captain_discord_id")?;

    let is_member: Option<bool> = sqlx::query_scalar(
        r#"SELECT is_bench FROM turnier."team_members" WHERE team_id = $1 AND discord_id = $2"#,
    )
    .bind(team_id)
    .bind(discord_id_i64)
    .fetch_optional(&mut *tx)
    .await?;
    match is_member {
        None => return Err(WebError::not_found("Mitglied nicht im Team gefunden")),
        Some(true) => {
            promote_bench_captain(&mut tx, team_id, discord_id_i64, old_captain, team_size).await?
        }
        Some(false) => {}
    }

    sqlx::query(r#"UPDATE turnier."team_members" SET role = 'member' WHERE team_id = $1"#)
        .bind(team_id)
        .execute(&mut *tx)
        .await?;
    sqlx::query(r#"UPDATE turnier."team_members" SET role = 'captain' WHERE team_id = $1 AND discord_id = $2"#)
        .bind(team_id)
        .bind(discord_id_i64)
        .execute(&mut *tx)
        .await?;
    set_captain(&mut tx, team_id, &discord_id).await?;
    audit(
        &mut *tx,
        "team_change_captain_admin",
        &user.discord_id,
        json!({ "tournament_id": tournament_id, "team_id": team_id, "discord_id": discord_id }),
    )
    .await?;
    tx.commit().await?;

    Ok(Json(load_team_detail(&state, team_id).await?))
}

async fn promote_bench_captain(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    team_id: i64,
    new_captain: i64,
    old_captain: i64,
    team_size: i64,
) -> WebResult<()> {
    let lineup = crate::public::helpers::team_lineup(&mut **tx, team_id).await?;
    if lineup.starter_free(team_size) {
        sqlx::query(
            r#"UPDATE turnier."team_members" SET is_bench = false WHERE team_id = $1 AND discord_id = $2"#,
        )
        .bind(team_id)
        .bind(new_captain)
        .execute(&mut **tx)
        .await?;
        return Ok(());
    }
    let partner = bench_swap_partner(tx, team_id, new_captain, old_captain).await?;
    let swapped = sqlx::query(
        r#"UPDATE turnier."team_members" SET is_bench = (discord_id = $3)
         WHERE team_id = $1 AND discord_id IN ($2, $3)"#,
    )
    .bind(team_id)
    .bind(new_captain)
    .bind(partner)
    .execute(&mut **tx)
    .await?;
    if swapped.rows_affected() != 2 {
        return Err(WebError::bad_request(
            turnier_core::bench::SeatError::StartersFull.message(),
        ));
    }
    Ok(())
}

async fn bench_swap_partner(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    team_id: i64,
    new_captain: i64,
    old_captain: i64,
) -> WebResult<i64> {
    let partner: Option<i64> = sqlx::query_scalar(
        r#"SELECT tm.discord_id FROM turnier."team_members" tm
         JOIN turnier."teams" t ON t.id = tm.team_id
         WHERE tm.team_id = $1 AND NOT tm.is_bench AND tm.discord_id <> $2
         ORDER BY tm.discord_id = $3 DESC,
                  EXISTS (SELECT 1 FROM turnier."tournament_checkins" c
                          WHERE c.tournament_id = t.tournament_id AND c.discord_id = tm.discord_id),
                  tm.joined_at DESC, tm.id DESC
         LIMIT 1"#,
    )
    .bind(team_id)
    .bind(new_captain)
    .bind(old_captain)
    .fetch_optional(&mut **tx)
    .await?;
    partner.ok_or_else(|| {
        WebError::bad_request(turnier_core::bench::SeatError::StartersFull.message())
    })
}

/// `DELETE .../teams/{team_id}/members/{discord_id}`: Mitglied entfernen.
async fn remove_member(
    State(state): State<AppState>,
    ModUser(user): ModUser,
    Path((tournament_id, team_id, discord_id)): Path<(i64, i64, String)>,
) -> WebResult<Json<Team>> {
    let mut tx = state.pool.begin().await?;
    let tournament = crate::public::helpers::lock_tournament_row(&mut tx, tournament_id).await?;
    turnier_engine::ensure_no_pick_session(&mut tx, tournament_id).await?;
    ensure_participant_management_allowed(tournament.try_get("status")?)?;
    let team_size: i64 = tournament.try_get("team_size")?;
    let team = load_team_or_404(&mut *tx, tournament_id, team_id).await?;
    let captain: i64 = team.get("captain_discord_id");
    let discord_id_i64 = db::parse_participant_id(&discord_id)?;

    let member = sqlx::query(
        r#"SELECT * FROM turnier."team_members" WHERE team_id = $1 AND discord_id = $2"#,
    )
    .bind(team_id)
    .bind(discord_id_i64)
    .fetch_optional(&mut *tx)
    .await?
    .ok_or_else(|| WebError::not_found("Mitglied nicht gefunden"))?;

    let snap = MemberSnapshot {
        discord_id: db::discord_id_to_string(member.get("discord_id")),
        discord_name: member.get("discord_name"),
        steam_id: member.get("steam_id"),
        rank: member.get("rank"),
        rank_score: member.get::<Option<i64>, _>("rank_score").unwrap_or(0),
    };
    upsert_signup_from_member(&mut tx, tournament_id, &snap).await?;
    sqlx::query(r#"DELETE FROM turnier."team_members" WHERE team_id = $1 AND discord_id = $2"#)
        .bind(team_id)
        .bind(discord_id_i64)
        .execute(&mut *tx)
        .await?;
    if captain == discord_id_i64 {
        reassign_or_clear_captain(&mut tx, team_id, team_size).await?;
    }

    audit(
        &mut *tx,
        "team_remove_member_admin",
        &user.discord_id,
        json!({ "tournament_id": tournament_id, "team_id": team_id, "discord_id": discord_id }),
    )
    .await?;
    tx.commit().await?;

    Ok(Json(load_team_detail(&state, team_id).await?))
}

#[derive(Debug, Deserialize)]
struct LineupBody {
    is_bench: bool,
    #[serde(default)]
    swap_discord_id: Option<String>,
}

async fn update_member_lineup(
    State(state): State<AppState>,
    ModUser(user): ModUser,
    Path((tournament_id, team_id, discord_id)): Path<(i64, i64, String)>,
    Json(body): Json<LineupBody>,
) -> WebResult<Json<Team>> {
    let discord_id_i64 = db::parse_participant_id(&discord_id)?;
    let mut tx = state.pool.begin().await?;
    let tournament = crate::public::helpers::lock_tournament_row(&mut tx, tournament_id).await?;
    turnier_engine::ensure_no_pick_session(&mut tx, tournament_id).await?;
    ensure_participant_management_allowed(tournament.try_get("status")?)?;
    let team_size: i64 = tournament.try_get("team_size")?;
    let bench_slots: i64 = tournament.try_get("bench_slots")?;
    load_team_or_404(&mut *tx, tournament_id, team_id).await?;
    let swap_discord_id = body
        .swap_discord_id
        .as_deref()
        .map(db::parse_participant_id)
        .transpose()?;
    match swap_discord_id {
        Some(partner) => {
            crate::public::helpers::swap_member_lineup(
                &mut tx,
                team_id,
                discord_id_i64,
                partner,
                bench_slots,
            )
            .await?;
        }
        None => {
            crate::public::helpers::set_member_lineup(
                &mut tx,
                team_id,
                discord_id_i64,
                team_size,
                bench_slots,
                body.is_bench,
            )
            .await?;
        }
    }
    audit(
        &mut *tx,
        "team_member_lineup_admin",
        &user.discord_id,
        json!({
            "tournament_id": tournament_id,
            "team_id": team_id,
            "discord_id": db::discord_id_to_string(discord_id_i64),
            "is_bench": body.is_bench,
            "swap_discord_id": swap_discord_id.map(db::discord_id_to_string),
        }),
    )
    .await?;
    tx.commit().await?;

    Ok(Json(load_team_detail(&state, team_id).await?))
}

/// Body von `members/move` (`from_team_id` + `discord_id`).
#[derive(Debug, Deserialize)]
struct MoveBody {
    #[serde(default)]
    from_team_id: Option<i64>,
    #[serde(default)]
    discord_id: Option<String>,
}

/// `POST .../teams/{team_id}/members/move`: Mitglied zwischen Teams verschieben.
async fn move_member(
    State(state): State<AppState>,
    ModUser(user): ModUser,
    Path((tournament_id, team_id)): Path<(i64, i64)>,
    Json(body): Json<MoveBody>,
) -> WebResult<Json<Team>> {
    let discord_id = body.discord_id.unwrap_or_default().trim().to_string();
    let Some(from_team_id) = body.from_team_id else {
        return Err(WebError::bad_request(
            "from_team_id und discord_id sind erforderlich",
        ));
    };
    if discord_id.is_empty() {
        return Err(WebError::bad_request(
            "from_team_id und discord_id sind erforderlich",
        ));
    }
    let discord_id_i64 = db::parse_participant_id(&discord_id)?;
    if from_team_id == team_id {
        return Err(WebError::bad_request(
            "Quelle und Ziel dürfen nicht identisch sein",
        ));
    }

    let mut tx = state.pool.begin().await?;
    let tournament = crate::public::helpers::lock_tournament_row(&mut tx, tournament_id).await?;
    turnier_engine::ensure_no_pick_session(&mut tx, tournament_id).await?;
    ensure_participant_management_allowed(tournament.try_get("status")?)?;
    let team_size: i64 = tournament.get("team_size");
    let bench_slots: i64 = tournament.try_get("bench_slots")?;
    let source_team = load_team_or_404(&mut *tx, tournament_id, from_team_id).await?;
    let target_team = load_team_or_404(&mut *tx, tournament_id, team_id).await?;
    let is_bench = crate::public::helpers::reserve_seat(
        &mut *tx,
        team_id,
        team_size,
        bench_slots,
        SeatRequest::Auto,
    )
    .await?;

    let in_source: Option<i64> = sqlx::query_scalar(
        r#"SELECT 1::BIGINT FROM turnier."team_members" WHERE team_id = $1 AND discord_id = $2"#,
    )
    .bind(from_team_id)
    .bind(discord_id_i64)
    .fetch_optional(&mut *tx)
    .await?;
    if in_source.is_none() {
        return Err(WebError::not_found("Mitglied nicht im Quell-Team gefunden"));
    }

    let in_target: Option<i64> = sqlx::query_scalar(
        r#"SELECT 1::BIGINT FROM turnier."team_members" WHERE team_id = $1 AND discord_id = $2"#,
    )
    .bind(team_id)
    .bind(discord_id_i64)
    .fetch_optional(&mut *tx)
    .await?;
    if in_target.is_some() {
        return Err(WebError::conflict("Spieler ist bereits im Ziel-Team"));
    }

    let count = count_team_members(&mut *tx, team_id).await?;
    let target_captain: i64 = target_team.get("captain_discord_id");
    let new_role = member_role(count, target_captain, is_bench);

    sqlx::query(r#"UPDATE turnier."team_members" SET team_id = $1, role = $2, is_bench = $3 WHERE team_id = $4 AND discord_id = $5"#)
        .bind(team_id)
        .bind(new_role)
        .bind(is_bench)
        .bind(from_team_id)
        .bind(discord_id_i64)
        .execute(&mut *tx)
        .await
        .map_err(|err| map_unique_conflict(err, "Spieler ist bereits im Ziel-Team"))?;
    sqlx::query(r#"UPDATE turnier."tournament_signups" SET team_id = $1 WHERE tournament_id = $2 AND discord_id = $3"#)
        .bind(team_id)
        .bind(tournament_id)
        .bind(discord_id_i64)
        .execute(&mut *tx)
        .await?;
    if new_role == TeamRole::Captain {
        set_captain(&mut tx, team_id, &discord_id).await?;
    }
    let source_captain: i64 = source_team.get("captain_discord_id");
    if source_captain == discord_id_i64 {
        reassign_or_clear_captain(&mut tx, from_team_id, team_size).await?;
    }

    audit(
        &mut *tx,
        "team_move_member_admin",
        &user.discord_id,
        json!({
            "tournament_id": tournament_id,
            "discord_id": discord_id,
            "from_team_id": from_team_id,
            "to_team_id": team_id,
        }),
    )
    .await?;
    tx.commit().await?;

    Ok(Json(load_team_detail(&state, team_id).await?))
}

/// Body von `signups/assign` (`signup_id`).
#[derive(Debug, Deserialize)]
struct AssignBody {
    #[serde(default)]
    signup_id: Option<i64>,
}

/// `POST .../teams/{team_id}/signups/assign`: Solo-Signup einem Team zuweisen.
async fn assign_signup(
    State(state): State<AppState>,
    ModUser(user): ModUser,
    Path((tournament_id, team_id)): Path<(i64, i64)>,
    Json(body): Json<AssignBody>,
) -> WebResult<Json<Team>> {
    let Some(signup_id) = body.signup_id else {
        return Err(WebError::bad_request("signup_id ist erforderlich"));
    };

    let mut tx = state.pool.begin().await?;
    let tournament = crate::public::helpers::lock_tournament_row(&mut tx, tournament_id).await?;
    turnier_engine::ensure_no_pick_session(&mut tx, tournament_id).await?;
    ensure_participant_management_allowed(tournament.try_get("status")?)?;
    let team_size: i64 = tournament.get("team_size");
    let bench_slots: i64 = tournament.try_get("bench_slots")?;
    let target_team = load_team_or_404(&mut *tx, tournament_id, team_id).await?;
    let captain: i64 = target_team.get("captain_discord_id");
    let is_bench = crate::public::helpers::reserve_seat(
        &mut *tx,
        team_id,
        team_size,
        bench_slots,
        SeatRequest::Auto,
    )
    .await?;

    let signup = sqlx::query(
        r#"SELECT * FROM turnier."tournament_signups" WHERE id = $1 AND tournament_id = $2"#,
    )
    .bind(signup_id)
    .bind(tournament_id)
    .fetch_optional(&mut *tx)
    .await?
    .ok_or_else(|| WebError::not_found("Signup nicht gefunden"))?;
    let s_team_id: Option<i64> = signup.get("team_id");
    if s_team_id.is_some() {
        return Err(WebError::bad_request(
            "Signup ist bereits einem Team zugewiesen",
        ));
    }
    let s_discord_id_i64: i64 = signup.get("discord_id");
    let s_discord_id = db::discord_id_to_string(s_discord_id_i64);

    let already: Option<i64> = sqlx::query_scalar(
        r#"SELECT 1::BIGINT FROM turnier."team_members" tm JOIN turnier."teams" t ON tm.team_id = t.id
         WHERE t.tournament_id = $1 AND tm.discord_id = $2"#,
    )
    .bind(tournament_id)
    .bind(s_discord_id_i64)
    .fetch_optional(&mut *tx)
    .await?;
    if already.is_some() {
        return Err(WebError::conflict(
            "Spieler ist bereits Mitglied in einem Team dieses Turniers",
        ));
    }

    let count = count_team_members(&mut *tx, team_id).await?;
    let role = member_role(count, captain, is_bench);
    let s_name: Option<String> = signup.get("discord_name");
    let s_steam: Option<String> = signup.get("steam_id");
    let s_rank: Option<String> = signup.get("rank");
    let s_score: i64 = signup.get::<Option<i64>, _>("rank_score").unwrap_or(0);

    insert_member(
        &mut tx,
        team_id,
        &s_discord_id,
        s_name.as_deref(),
        s_steam.as_deref(),
        s_rank.as_deref(),
        s_score,
        role,
        is_bench,
    )
    .await?;
    sqlx::query(r#"UPDATE turnier."tournament_signups" SET team_id = $1 WHERE id = $2"#)
        .bind(team_id)
        .bind(signup_id)
        .execute(&mut *tx)
        .await?;
    if role == TeamRole::Captain {
        set_captain(&mut tx, team_id, &s_discord_id).await?;
    }

    audit(
        &mut *tx,
        "team_assign_signup_admin",
        &user.discord_id,
        json!({ "tournament_id": tournament_id, "team_id": team_id, "signup_id": signup_id }),
    )
    .await?;
    tx.commit().await?;

    Ok(Json(load_team_detail(&state, team_id).await?))
}

/// Body von `add-member` (`discord_id` + `discord_name`).
#[derive(Debug, Deserialize)]
struct AddMemberBody {
    #[serde(default)]
    discord_id: Option<String>,
    #[serde(default)]
    discord_name: Option<String>,
}

const GUEST_SUBSTITUTE_NEEDS_SIGNUP: &str =
    "Gäste ohne Discord-Login können nur aus ihrer Anmeldung in diesem Turnier nachrücken";

/// `POST .../teams/{team_id}/add-member`: Ersatzspieler direkt hinzufügen (Admin,
/// nur ab group_phase/bracket).
async fn add_member(
    State(state): State<AppState>,
    AdminUser(user): AdminUser,
    Path((tournament_id, team_id)): Path<(i64, i64)>,
    Json(body): Json<AddMemberBody>,
) -> WebResult<Json<Team>> {
    let discord_id = body.discord_id.unwrap_or_default().trim().to_string();
    let discord_name = body.discord_name.unwrap_or_default().trim().to_string();
    if discord_id.is_empty() || discord_name.is_empty() {
        return Err(WebError::bad_request(
            "discord_id und discord_name sind erforderlich",
        ));
    }
    let discord_id_i64 = db::parse_participant_id(&discord_id)?;
    let guest = turnier_core::is_guest_participant(discord_id_i64);
    if !guest {
        db::parse_discord_user_id(&discord_id)?;
    }
    let discord_name = crate::public::helpers::participant_name(&discord_name)?.to_string();

    let mut tx = state.pool.begin().await?;
    let tournament = crate::public::helpers::lock_tournament_row(&mut tx, tournament_id).await?;
    turnier_engine::ensure_no_pick_session(&mut tx, tournament_id).await?;
    let status: TournamentStatus = tournament.try_get("status")?;
    if !status.is_match_phase() {
        return Err(WebError::bad_request(
            "Ersatzspieler können erst ab der Gruppenphase hinzugefügt werden",
        ));
    }
    let team_size: i64 = tournament.get("team_size");
    let bench_slots: i64 = tournament.try_get("bench_slots")?;
    let target_team = load_team_or_404(&mut *tx, tournament_id, team_id).await?;
    let captain: i64 = target_team.get("captain_discord_id");
    let is_bench = crate::public::helpers::reserve_seat(
        &mut *tx,
        team_id,
        team_size,
        bench_slots,
        SeatRequest::Auto,
    )
    .await?;

    let already: Option<i64> = sqlx::query_scalar(
        r#"SELECT 1::BIGINT FROM turnier."team_members" tm JOIN turnier."teams" t ON tm.team_id = t.id
         WHERE t.tournament_id = $1 AND tm.discord_id = $2"#,
    )
    .bind(tournament_id)
    .bind(discord_id_i64)
    .fetch_optional(&mut *tx)
    .await?;
    if already.is_some() {
        return Err(WebError::conflict(
            "Spieler ist bereits Mitglied in einem Team dieses Turniers",
        ));
    }

    let existing_signup = sqlx::query(
        r#"SELECT discord_name, steam_id, rank, rank_score, team_id
         FROM turnier."tournament_signups" WHERE tournament_id = $1 AND discord_id = $2"#,
    )
    .bind(tournament_id)
    .bind(discord_id_i64)
    .fetch_optional(&mut *tx)
    .await?;

    let mut steam_id: Option<String> = None;
    let mut rank: Option<String> = None;
    let mut rank_score: i64 = 0;
    let mut signup_name: Option<String> = None;
    if let Some(s) = &existing_signup {
        let s_team_id: Option<i64> = s.get("team_id");
        if s_team_id.is_some() && s_team_id != Some(team_id) {
            return Err(WebError::conflict(
                "Spieler ist bereits einem anderen Team zugeordnet",
            ));
        }
        steam_id = s.get("steam_id");
        rank = s.get("rank");
        rank_score = s.get::<Option<i64>, _>("rank_score").unwrap_or(0);
        signup_name = s.get("discord_name");
    } else if guest {
        return Err(WebError::bad_request(GUEST_SUBSTITUTE_NEEDS_SIGNUP));
    }

    let effective_name = if guest {
        signup_name
    } else {
        Some(discord_name.clone())
    };

    let count = count_team_members(&mut *tx, team_id).await?;
    let role = member_role(count, captain, is_bench);

    insert_member(
        &mut tx,
        team_id,
        &discord_id,
        effective_name.as_deref(),
        steam_id.as_deref(),
        rank.as_deref(),
        rank_score,
        role,
        is_bench,
    )
    .await?;
    upsert_signup_for_team(
        &mut tx,
        tournament_id,
        &discord_id,
        effective_name.as_deref(),
        steam_id.as_deref(),
        rank.as_deref(),
        rank_score,
        team_id,
    )
    .await?;
    if role == TeamRole::Captain {
        set_captain(&mut tx, team_id, &discord_id).await?;
    }

    audit(
        &mut *tx,
        "team_add_member_admin",
        &user.discord_id,
        json!({ "tournament_id": tournament_id, "team_id": team_id, "discord_id": discord_id }),
    )
    .await?;
    tx.commit().await?;

    Ok(Json(load_team_detail(&state, team_id).await?))
}

/// `DELETE .../signups/{signup_id}`: nicht zugewiesenes Solo-Signup löschen.
///
/// Gibt das gelöschte Signup zurück (Befund admin_routes.py:2096, 1:1 erhalten,
/// behavior-change: ein nicht mehr existierendes Objekt mit ID).
async fn delete_signup(
    State(state): State<AppState>,
    ModUser(user): ModUser,
    Path((tournament_id, signup_id)): Path<(i64, i64)>,
) -> WebResult<Json<TournamentSignup>> {
    let mut tx = state.pool.begin().await?;
    let status = crate::public::helpers::lock_tournament_status(&mut tx, tournament_id).await?;
    turnier_engine::ensure_no_pick_session(&mut tx, tournament_id).await?;
    ensure_participant_management_allowed(status)?;

    let signup = sqlx::query(
        r#"SELECT id, tournament_id, discord_id, discord_name, steam_id, rank, rank_score, team_id, signed_up_at
         FROM turnier."tournament_signups" WHERE id = $1 AND tournament_id = $2"#,
    )
    .bind(signup_id)
    .bind(tournament_id)
    .fetch_optional(&mut *tx)
    .await?
    .ok_or_else(|| WebError::not_found("Signup nicht gefunden"))?;

    let s_team_id: Option<i64> = signup.get("team_id");
    if s_team_id.is_some() {
        return Err(WebError::bad_request(
            "Nur nicht zugewiesene Solo-Signups können gelöscht werden",
        ));
    }
    let s_discord_id = db::discord_id_to_string(signup.get("discord_id"));

    let dto = TournamentSignup {
        id: signup.get("id"),
        tournament_id: signup.get("tournament_id"),
        discord_id: s_discord_id.clone(),
        discord_name: signup.get("discord_name"),
        steam_id: signup.get("steam_id"),
        rank: signup.get("rank"),
        rank_score: signup.get::<Option<i64>, _>("rank_score").unwrap_or(0),
        team_id: s_team_id,
        signed_up_at: db::ts_to_string(signup.get::<DateTime<Utc>, _>("signed_up_at")),
    };

    crate::public::helpers::remove_signup_and_checkin(
        &mut tx,
        tournament_id,
        signup.get::<i64, _>("discord_id"),
    )
    .await?;
    audit(
        &mut *tx,
        "signup_delete_admin",
        &user.discord_id,
        json!({ "tournament_id": tournament_id, "signup_id": signup_id, "discord_id": s_discord_id }),
    )
    .await?;
    tx.commit().await?;

    Ok(Json(dto))
}

#[derive(Debug, Deserialize)]
struct AddSignupBody {
    #[serde(default)]
    name: Option<String>,
}

async fn add_signup_by_name(
    State(state): State<AppState>,
    ModUser(user): ModUser,
    Path(tournament_id): Path<i64>,
    Json(body): Json<AddSignupBody>,
) -> WebResult<(StatusCode, Json<TournamentSignup>)> {
    let name =
        crate::public::helpers::participant_name(body.name.as_deref().unwrap_or(""))?.to_string();
    let mut tx = state.pool.begin().await?;
    let status = crate::public::helpers::lock_tournament_status(&mut tx, tournament_id).await?;
    turnier_engine::ensure_no_pick_session(&mut tx, tournament_id).await?;
    if !status.registration_window_open() {
        return Err(WebError::bad_request(
            "Spieler können nur während Anmeldung und Check-in hinzugefügt werden",
        ));
    }
    crate::public::helpers::ensure_participant_name_free(
        &mut tx,
        tournament_id,
        &name,
        0,
        "Ein Spieler mit diesem Namen ist bereits angemeldet",
    )
    .await?;
    let participant_id = crate::public::helpers::allocate_guest_participant_id(&mut *tx).await?;
    let (signup_id, signed_up_at) = crate::public::helpers::insert_signup(
        &mut tx,
        tournament_id,
        participant_id,
        Some(&name),
        &crate::public::helpers::RankInput::default(),
        None,
    )
    .await?;
    let checked_in = status == turnier_core::TournamentStatus::Checkin;
    if checked_in {
        crate::public::helpers::insert_checkin(&mut tx, tournament_id, participant_id).await?;
    }
    let discord_id = participant_id.to_string();
    audit(
        &mut *tx,
        "signup_add_admin",
        &user.discord_id,
        json!({
            "tournament_id": tournament_id,
            "signup_id": signup_id,
            "discord_id": discord_id,
            "name": name,
            "checked_in": checked_in,
        }),
    )
    .await?;
    tx.commit().await?;

    Ok((
        StatusCode::CREATED,
        Json(TournamentSignup {
            id: signup_id,
            tournament_id,
            discord_id,
            discord_name: Some(name),
            steam_id: None,
            rank: None,
            rank_score: 0,
            team_id: None,
            signed_up_at: db::ts_to_string(signed_up_at),
        }),
    ))
}

// --- gemeinsame Mutations-Helfer (innerhalb der Transaktion) ----------------

/// Fügt ein Mitglied mit gegebener Rolle ein.
#[allow(clippy::too_many_arguments)]
pub(super) async fn insert_member(
    tx: &mut Transaction<'_, Postgres>,
    team_id: i64,
    discord_id: &str,
    discord_name: Option<&str>,
    steam_id: Option<&str>,
    rank: Option<&str>,
    rank_score: i64,
    role: TeamRole,
    is_bench: bool,
) -> WebResult<()> {
    let rank = crate::public::helpers::RankInput {
        steam_id: steam_id.map(str::to_string),
        rank: rank.map(str::to_string),
        rank_score,
    };
    crate::public::helpers::insert_team_member(
        tx,
        team_id,
        db::parse_participant_id(discord_id)?,
        discord_name,
        &rank,
        role,
        is_bench,
    )
    .await?;
    Ok(())
}

/// Setzt den Captain eines Teams.
pub(super) async fn set_captain(
    tx: &mut Transaction<'_, Postgres>,
    team_id: i64,
    discord_id: &str,
) -> WebResult<()> {
    sqlx::query(r#"UPDATE turnier."teams" SET captain_discord_id = $1 WHERE id = $2"#)
        .bind(db::parse_captain_id(discord_id)?)
        .bind(team_id)
        .execute(&mut **tx)
        .await?;
    Ok(())
}
