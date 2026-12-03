#![cfg(feature = "testing")]

use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::sync::Arc;
use std::time::Duration;

use axum::body::{to_bytes, Body};
use axum::extract::ConnectInfo;
use axum::http::header::{AUTHORIZATION, CONTENT_TYPE, HOST};
use axum::http::{Method, Request, StatusCode};
use axum::Router;
use serde_json::{json, Value};
use tower::ServiceExt;

use turnier_api::public::helpers::{self as public_helpers, RankInput};
use turnier_api::{build_router, AppState};
use turnier_config::Config;
use turnier_db::{test_pool, Pool, TestDb};

const ADMIN_ID: &str = "910000000000010001";
const CAPTAIN_ID: &str = "910000000000010002";
const PLAYER_ID: &str = "910000000000010003";
const INVITED_ID: &str = "910000000000010004";
const LEADER_ID: &str = "910000000000010005";
const APPLICANT_ID: &str = "910000000000010006";
const HELPER_ID: &str = "910000000000010007";

#[tokio::test]
async fn guest_signup_preserves_consent_and_identity_isolation() {
    let ctx = setup().await;
    for name in ["", "a\nb", "a\u{200B}b", "\u{202E}gnuj", &"ü".repeat(33)] {
        assert_eq!(
            send_json(
                &ctx.app,
                None,
                Method::POST,
                "/api/auth/guest",
                Some(json!({"name": name}))
            )
            .await
            .0,
            StatusCode::BAD_REQUEST
        );
    }
    let tournament_id = seed_tournament(&ctx.pool, "Guests", "registration", 2).await;
    let mut tokens = Vec::new();
    let mut identities = Vec::new();
    for _ in 0..2 {
        let response = ctx
            .app
            .clone()
            .oneshot(
                Request::builder()
                    .method(Method::POST)
                    .uri("/api/auth/guest")
                    .extension(peer())
                    .header(HOST, "localhost")
                    .header(CONTENT_TYPE, "application/json")
                    .body(Body::from(
                        json!({"name": "  Jörg  ", "roles": ["admin-role"]}).to_string(),
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::CREATED);
        let cookie = response
            .headers()
            .get("set-cookie")
            .unwrap()
            .to_str()
            .unwrap();
        assert!(cookie.contains("HttpOnly; Secure; SameSite=Lax"));
        let token = cookie
            .split(';')
            .next()
            .unwrap()
            .strip_prefix("session_token=")
            .unwrap()
            .to_string();
        let (status, me) = send_json(&ctx.app, Some(&token), Method::GET, "/api/me", None).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(me["discord_name"], "Jörg");
        assert_eq!(me["is_admin"], false);
        assert_eq!(me["is_mod"], false);
        assert!(me["discord_id"].as_str().unwrap().starts_with('-'));
        identities.push(me["discord_id"].clone());
        tokens.push(token);
    }
    assert_ne!(identities[0], identities[1]);
    let token = &tokens[0];
    assert_eq!(
        send_json(
            &ctx.app,
            Some(token),
            Method::POST,
            "/api/auth/guest",
            Some(json!({"name": "Other"}))
        )
        .await
        .0,
        StatusCode::CONFLICT
    );
    let signup = format!("/api/tournaments/{tournament_id}/signup");
    assert_eq!(
        send_json(&ctx.app, Some(token), Method::POST, &signup, None)
            .await
            .0,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        send_json(
            &ctx.app,
            Some(token),
            Method::POST,
            "/api/consent",
            Some(json!({"consent_version": 2}))
        )
        .await
        .0,
        StatusCode::CREATED
    );
    assert_eq!(
        send_json(&ctx.app, Some(token), Method::POST, &signup, None)
            .await
            .0,
        StatusCode::CREATED
    );
    assert_eq!(
        send_json(&ctx.app, Some(token), Method::POST, &signup, None)
            .await
            .0,
        StatusCode::CONFLICT
    );
    assert_eq!(
        send_json(&ctx.app, Some(token), Method::DELETE, &signup, None)
            .await
            .0,
        StatusCode::OK
    );
    assert_eq!(
        send_json(&ctx.app, Some(token), Method::POST, &signup, None)
            .await
            .0,
        StatusCode::CREATED
    );
    let captain_token = session(&ctx.pool, CAPTAIN_ID, "Captain", &[]).await;
    let team_id = seed_team(&ctx.pool, tournament_id, "Guest team", CAPTAIN_ID).await;
    let guest_id = identities[0].as_str().unwrap();
    let guest_signup_id: i64 = sqlx::query_scalar(
        r#"SELECT id FROM turnier."tournament_signups" WHERE tournament_id = $1 AND discord_id = $2"#,
    )
    .bind(tournament_id)
    .bind(id(guest_id))
    .fetch_one(&ctx.pool)
    .await
    .unwrap();
    let (status, invited) = send_json(
        &ctx.app,
        Some(&captain_token),
        Method::POST,
        &format!(
            "/api/tournaments/{tournament_id}/teams/{team_id}/invite-by-signup/{guest_signup_id}"
        ),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(invited["status"], "invited");
    let invite_id: i64 = sqlx::query_scalar(
        r#"SELECT id FROM turnier."team_invitations"
         WHERE team_id = $1 AND discord_id = $2 AND status = 'pending'"#,
    )
    .bind(team_id)
    .bind(id(guest_id))
    .fetch_one(&ctx.pool)
    .await
    .unwrap();
    assert_eq!(
        send_json(
            &ctx.app,
            Some(token),
            Method::POST,
            &format!("/api/tournaments/{tournament_id}/invitations/{invite_id}/accept"),
            None
        )
        .await
        .0,
        StatusCode::OK
    );
    let member_name: String = sqlx::query_scalar(
        r#"SELECT discord_name FROM turnier."team_members" WHERE team_id = $1 AND discord_id = $2"#,
    )
    .bind(team_id)
    .bind(id(guest_id))
    .fetch_one(&ctx.pool)
    .await
    .unwrap();
    assert_eq!(member_name, "Jörg");
    assert_eq!(
        send_json(
            &ctx.app,
            Some(&captain_token),
            Method::DELETE,
            &format!("/api/tournaments/{tournament_id}/teams/{team_id}/members/{guest_id}"),
            None
        )
        .await
        .0,
        StatusCode::OK
    );
    sqlx::query("UPDATE turnier.tournaments SET status = 'checkin' WHERE id = $1")
        .bind(tournament_id)
        .execute(&ctx.pool)
        .await
        .unwrap();
    assert_eq!(
        send_json(
            &ctx.app,
            Some(token),
            Method::POST,
            &format!("/api/tournaments/{tournament_id}/checkin"),
            None
        )
        .await
        .0,
        StatusCode::OK
    );
    let (_, other) = send_json(
        &ctx.app,
        Some(&tokens[1]),
        Method::GET,
        &format!("/api/tournaments/{tournament_id}/me"),
        None,
    )
    .await;
    assert!(other["signup_id"].is_null());
    let solo = seed_tournament(&ctx.pool, "Solo guest", "registration", 1).await;
    assert_eq!(
        send_json(
            &ctx.app,
            Some(token),
            Method::POST,
            &format!("/api/tournaments/{solo}/signup"),
            None
        )
        .await
        .0,
        StatusCode::CREATED
    );
    let (_, me) = send_json(
        &ctx.app,
        Some(token),
        Method::GET,
        &format!("/api/tournaments/{solo}/me"),
        None,
    )
    .await;
    assert!(me["team_id"].is_number());
}

struct TestApp {
    app: Router,
    _db: TestDb,
    pool: Pool,
}

async fn setup() -> TestApp {
    let db = test_pool().await.expect("central test pool");
    let pool = db.pool().clone();
    TestApp {
        app: build_test_router(&pool).await,
        _db: db,
        pool,
    }
}

async fn build_test_router(pool: &Pool) -> Router {
    build_router(build_test_state(pool).await)
}

async fn build_test_state(pool: &Pool) -> AppState {
    let config = Config {
        discord_admin_role_ids: "admin-role".to_string(),
        discord_tournament_admin_role_ids: String::new(),
        discord_mod_role_ids: "mod-role".to_string(),
        discord_bot_token: String::new(),
        steam_bridge_db_path: String::new(),
        backend_allowed_hosts: "localhost".to_string(),
        ..Config::default()
    };

    AppState::build(pool.clone(), Arc::new(config))
        .await
        .expect("state build")
}

async fn session(pool: &Pool, discord_id: &str, name: &str, roles: &[&str]) -> String {
    turnier_auth::create_session(
        pool,
        discord_id,
        name,
        "",
        &roles
            .iter()
            .map(|role| role.to_string())
            .collect::<Vec<_>>(),
    )
    .await
    .expect("session")
}

fn peer() -> ConnectInfo<SocketAddr> {
    ConnectInfo(SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 40_000))
}

async fn send_json(
    app: &Router,
    token: Option<&str>,
    method: Method,
    uri: &str,
    body: Option<Value>,
) -> (StatusCode, Value) {
    let body = body
        .map(|value| Body::from(value.to_string()))
        .unwrap_or_else(Body::empty);
    let mut builder = Request::builder()
        .method(method)
        .uri(uri)
        .extension(peer())
        .header(HOST, "localhost")
        .header(CONTENT_TYPE, "application/json");
    if let Some(token) = token {
        builder = builder.header(AUTHORIZATION, format!("Bearer {token}"));
    }
    let response = app
        .clone()
        .oneshot(builder.body(body).expect("request"))
        .await
        .expect("response");
    let status = response.status();
    let bytes = to_bytes(response.into_body(), 1024 * 1024)
        .await
        .expect("body");
    if bytes.is_empty() {
        return (status, Value::Null);
    }
    (status, serde_json::from_slice(&bytes).expect("json body"))
}

fn id(value: &str) -> i64 {
    value.parse::<i64>().expect("numeric snowflake")
}

async fn seed_profile(pool: &Pool, discord_id: &str, auto_accept: bool) {
    sqlx::query(
        r#"INSERT INTO turnier."user_profiles"
         (discord_id, bio, invite_auto_accept, notify_discord_dm, notify_browser, updated_at,
          display_name, avatar_filename, notify_match_start, notify_checkin, notify_team_invite,
          notify_tournament_news, notify_registration_reminder)
         VALUES ($1, NULL, $2, true, true, now(), NULL, NULL, true, true, true, true, true)
         ON CONFLICT (discord_id) DO UPDATE
         SET invite_auto_accept = EXCLUDED.invite_auto_accept, updated_at = now()"#,
    )
    .bind(id(discord_id))
    .bind(auto_accept)
    .execute(pool)
    .await
    .expect("seed profile");
}

async fn seed_consent(pool: &Pool, discord_id: &str) {
    sqlx::query(
        r#"INSERT INTO turnier."user_consents" (discord_id, consented_at, consent_version)
         VALUES ($1, now(), 2)
         ON CONFLICT (discord_id) DO UPDATE
         SET consented_at = now(), consent_version = 2"#,
    )
    .bind(id(discord_id))
    .execute(pool)
    .await
    .expect("seed consent");
}

async fn seed_tournament(pool: &Pool, name: &str, status: &str, team_size: i64) -> i64 {
    sqlx::query_scalar(
        r#"INSERT INTO turnier."tournaments"
         (name, status, description, team_size, registration_start, registration_end,
          group_phase_start, bracket_start, bracket_format, created_by, created_at, updated_at,
          invite_mode, invite_window_start, invite_window_end, lobby_settings, checkin_start,
          tournament_mode, series_format, exclude_from_leaderboard, reminder_offsets,
          tournament_game_mode, auto_lobby_enabled, is_test, rules, final_series_format,
          match_objective, no_show_grace_minutes, start_reminder_offsets, source)
         VALUES ($1, $2, NULL, $3, now(), now() + interval '1 hour', NULL, NULL,
                 'single_elimination', $4, now(), now(), 'always', NULL, NULL, NULL, now(),
                 'bracket_only', 1, false, $5, 'standard', false, true, NULL, 1,
                 'match_win', 10, $6, 'test_seed')
         RETURNING id"#,
    )
    .bind(name)
    .bind(status)
    .bind(team_size)
    .bind(id(ADMIN_ID))
    .bind(json!([1440, 120, 15]))
    .bind(json!([120, 15]))
    .fetch_one(pool)
    .await
    .expect("seed tournament")
}

async fn seed_team(pool: &Pool, tournament_id: i64, name: &str, captain: &str) -> i64 {
    let team_id: i64 = sqlx::query_scalar(
        r#"INSERT INTO turnier."teams"
         (tournament_id, name, name_key, captain_discord_id, created_at, recruitment_status)
         VALUES ($1, $2, $3, $4, now(), 'open') RETURNING id"#,
    )
    .bind(tournament_id)
    .bind(name)
    .bind(name.to_ascii_lowercase())
    .bind(id(captain))
    .fetch_one(pool)
    .await
    .expect("seed team");
    sqlx::query(
        r#"INSERT INTO turnier."team_members"
         (team_id, discord_id, discord_name, steam_id, rank, rank_score, role, joined_at)
         VALUES ($1, $2, $3, NULL, NULL, 0, 'captain', now())"#,
    )
    .bind(team_id)
    .bind(id(captain))
    .bind(name)
    .execute(pool)
    .await
    .expect("seed captain");
    team_id
}

async fn seed_bracket_match(pool: &Pool, tournament_id: i64, team1: i64, team2: i64) -> i64 {
    sqlx::query_scalar(
        r#"INSERT INTO turnier."bracket_matches"
         (tournament_id, round, position, bracket_type, team1_id, team2_id, status, on_stream)
         VALUES ($1, 1, 1, 'winner', $2, $3, 'pending', false) RETURNING id"#,
    )
    .bind(tournament_id)
    .bind(team1)
    .bind(team2)
    .fetch_one(pool)
    .await
    .expect("seed bracket match")
}

async fn seed_report(pool: &Pool, tournament_id: i64, match_id: i64, winner_team_id: i64) -> i64 {
    sqlx::query_scalar(
        r#"INSERT INTO turnier."match_result_reports"
         (match_type, match_id, tournament_id, reported_by, winner_team_id, deadlock_match_id,
          is_no_show, no_show_team_id, status, created_at)
         VALUES ('bracket', $1, $2, $3, $4, 'dl-test-match', false, NULL, 'pending', now())
         RETURNING id"#,
    )
    .bind(match_id)
    .bind(tournament_id)
    .bind(id(CAPTAIN_ID))
    .bind(winner_team_id)
    .fetch_one(pool)
    .await
    .expect("seed report")
}

async fn seed_signup(pool: &Pool, tournament_id: i64, discord_id: &str, name: &str) -> i64 {
    sqlx::query_scalar(
        r#"INSERT INTO turnier."tournament_signups"
         (tournament_id, discord_id, discord_name, rank_score, signed_up_at)
         VALUES ($1, $2, $3, 0, now()) RETURNING id"#,
    )
    .bind(tournament_id)
    .bind(id(discord_id))
    .bind(name)
    .fetch_one(pool)
    .await
    .expect("seed signup")
}

async fn seed_team_edges(pool: &Pool, tournament_id: i64, team_id: i64) {
    sqlx::query(
        r#"INSERT INTO turnier."team_applications"
         (team_id, discord_id, discord_name, status, created_at)
         VALUES ($1, $2, 'Applicant', 'pending', now())"#,
    )
    .bind(team_id)
    .bind(id(APPLICANT_ID))
    .execute(pool)
    .await
    .expect("seed team application");
    sqlx::query(
        r#"INSERT INTO turnier."team_invitations"
         (tournament_id, team_id, discord_id, signup_id, status, created_at, expires_at)
         VALUES ($1, $2, $3, NULL, 'pending', now(), NULL)"#,
    )
    .bind(tournament_id)
    .bind(team_id)
    .bind(id(INVITED_ID))
    .execute(pool)
    .await
    .expect("seed team invitation");
}

async fn assert_no_team_edges(pool: &Pool, team_id: i64) {
    let applications: i64 = sqlx::query_scalar(
        r#"SELECT COUNT(*) FROM turnier."team_applications" WHERE team_id = $1"#,
    )
    .bind(team_id)
    .fetch_one(pool)
    .await
    .expect("count applications");
    let invitations: i64 =
        sqlx::query_scalar(r#"SELECT COUNT(*) FROM turnier."team_invitations" WHERE team_id = $1"#)
            .bind(team_id)
            .fetch_one(pool)
            .await
            .expect("count invitations");
    assert_eq!(applications, 0);
    assert_eq!(invitations, 0);
}

async fn wait_for_unique_lock(pool: &Pool, table_name: &str) {
    let pattern = format!("%{table_name}%");
    for _ in 0..100 {
        let waiting: i64 = sqlx::query_scalar(
            r#"SELECT COUNT(*)::BIGINT
             FROM pg_stat_activity
             WHERE datname = current_database()
               AND wait_event_type = 'Lock'
               AND query LIKE $1"#,
        )
        .bind(&pattern)
        .fetch_one(pool)
        .await
        .expect("pg_stat_activity");
        if waiting > 0 {
            return;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    panic!("expected unique-conflict lock wait on {table_name}");
}

#[tokio::test]
async fn consent_profile_and_delete_guard_use_pg_types() {
    let ctx = setup().await;
    let token = session(&ctx.pool, PLAYER_ID, "Player", &[]).await;

    let (status, body) = send_json(&ctx.app, Some(&token), Method::GET, "/api/consent", None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["has_consent"], false);

    let (status, body) = send_json(
        &ctx.app,
        Some(&token),
        Method::POST,
        "/api/consent",
        Some(json!({ "consent_version": 2 })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    assert_eq!(body["has_consent"], true);

    let (status, body) = send_json(
        &ctx.app,
        Some(&token),
        Method::PUT,
        "/api/profile",
        Some(json!({ "display_name": "PG Player", "invite_auto_accept": true })),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["discord_id"], PLAYER_ID);
    assert_eq!(body["invite_auto_accept"], true);

    let tournament_id = seed_tournament(&ctx.pool, "Consent Guard", "registration", 2).await;
    sqlx::query(
        r#"INSERT INTO turnier."tournament_signups"
         (tournament_id, discord_id, discord_name, rank_score, signed_up_at)
         VALUES ($1, $2, 'Player', 0, now())"#,
    )
    .bind(tournament_id)
    .bind(id(PLAYER_ID))
    .execute(&ctx.pool)
    .await
    .expect("seed active signup");

    let (status, _body) =
        send_json(&ctx.app, Some(&token), Method::DELETE, "/api/consent", None).await;
    assert_eq!(status, StatusCode::CONFLICT);

    sqlx::query(r#"DELETE FROM turnier."tournament_signups" WHERE tournament_id = $1"#)
        .bind(tournament_id)
        .execute(&ctx.pool)
        .await
        .expect("remove signup");
    let (status, body) =
        send_json(&ctx.app, Some(&token), Method::DELETE, "/api/consent", None).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    assert_eq!(body, Value::Null);
}

#[tokio::test]
async fn signup_team_join_leave_and_invitation_autoaccept() {
    let ctx = setup().await;
    let captain_token = session(&ctx.pool, CAPTAIN_ID, "Captain", &[]).await;
    let player_token = session(&ctx.pool, PLAYER_ID, "Player", &[]).await;
    let invited_token = session(&ctx.pool, INVITED_ID, "Invited", &[]).await;
    for discord_id in [CAPTAIN_ID, PLAYER_ID, INVITED_ID] {
        seed_consent(&ctx.pool, discord_id).await;
        seed_profile(&ctx.pool, discord_id, discord_id == INVITED_ID).await;
    }
    let tournament_id = seed_tournament(&ctx.pool, "Public Flow", "registration", 3).await;

    let signup_uri = format!("/api/tournaments/{tournament_id}/signup");
    let (status, _body) = send_json(
        &ctx.app,
        Some(&player_token),
        Method::POST,
        &signup_uri,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    let (status, _body) = send_json(
        &ctx.app,
        Some(&player_token),
        Method::DELETE,
        &signup_uri,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);

    let (status, team) = send_json(
        &ctx.app,
        Some(&captain_token),
        Method::POST,
        &format!("/api/tournaments/{tournament_id}/teams"),
        Some(json!({ "name": "Captain Team" })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    let team_id = team["id"].as_i64().unwrap();
    assert_eq!(team["captain_discord_id"], CAPTAIN_ID);

    let (status, member) = send_json(
        &ctx.app,
        Some(&player_token),
        Method::POST,
        &format!("/api/tournaments/{tournament_id}/teams/{team_id}/join"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(member["discord_id"], PLAYER_ID);

    let (status, _body) = send_json(
        &ctx.app,
        Some(&player_token),
        Method::DELETE,
        &format!("/api/tournaments/{tournament_id}/teams/{team_id}/leave"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);

    let (status, _body) = send_json(
        &ctx.app,
        Some(&invited_token),
        Method::POST,
        &signup_uri,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    let signup_id: i64 = sqlx::query_scalar(
        r#"SELECT id FROM turnier."tournament_signups"
         WHERE tournament_id = $1 AND discord_id = $2"#,
    )
    .bind(tournament_id)
    .bind(id(INVITED_ID))
    .fetch_one(&ctx.pool)
    .await
    .expect("invited signup");

    let (status, body) = send_json(
        &ctx.app,
        Some(&captain_token),
        Method::POST,
        &format!("/api/tournaments/{tournament_id}/teams/{team_id}/invite-by-signup/{signup_id}"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["status"], "auto_accepted");

    let member_count: i64 = sqlx::query_scalar(
        r#"SELECT COUNT(*) FROM turnier."team_members" WHERE team_id = $1 AND discord_id = $2"#,
    )
    .bind(team_id)
    .bind(id(INVITED_ID))
    .fetch_one(&ctx.pool)
    .await
    .expect("autoaccept membership");
    assert_eq!(member_count, 1);
}

#[tokio::test]
async fn public_signup_unique_violation_returns_conflict() {
    let ctx = setup().await;
    let token = session(&ctx.pool, PLAYER_ID, "Player", &[]).await;
    seed_consent(&ctx.pool, PLAYER_ID).await;
    let tournament_id = seed_tournament(&ctx.pool, "Signup Unique", "registration", 2).await;

    let mut held = ctx.pool.begin().await.expect("held tx");
    sqlx::query(
        r#"INSERT INTO turnier."tournament_signups"
         (tournament_id, discord_id, discord_name, rank_score, signed_up_at)
         VALUES ($1, $2, 'Player', 0, now())"#,
    )
    .bind(tournament_id)
    .bind(id(PLAYER_ID))
    .execute(&mut *held)
    .await
    .expect("held signup");

    let app = ctx.app.clone();
    let token = token.clone();
    let uri = format!("/api/tournaments/{tournament_id}/signup");
    let request =
        tokio::spawn(async move { send_json(&app, Some(&token), Method::POST, &uri, None).await });
    wait_for_unique_lock(&ctx.pool, r#"turnier."tournament_signups""#).await;
    held.commit().await.expect("commit held signup");

    let (status, body) = request.await.expect("signup request");
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(
        body["detail"],
        "Du bist bereits für dieses Turnier angemeldet"
    );
}

#[tokio::test]
async fn public_team_create_unique_violation_returns_conflict() {
    let ctx = setup().await;
    let token = session(&ctx.pool, CAPTAIN_ID, "Captain", &[]).await;
    seed_consent(&ctx.pool, CAPTAIN_ID).await;
    let tournament_id = seed_tournament(&ctx.pool, "Team Unique", "registration", 3).await;
    let team_name = "Race Team";

    let mut held = ctx.pool.begin().await.expect("held tx");
    sqlx::query(
        r#"INSERT INTO turnier."teams"
         (tournament_id, name, name_key, captain_discord_id, created_at, recruitment_status)
         VALUES ($1, $2, $3, $4, now(), 'open')"#,
    )
    .bind(tournament_id)
    .bind(team_name)
    .bind(turnier_engine::name_key(team_name))
    .bind(id(INVITED_ID))
    .execute(&mut *held)
    .await
    .expect("held team");

    let app = ctx.app.clone();
    let token = token.clone();
    let uri = format!("/api/tournaments/{tournament_id}/teams");
    let request = tokio::spawn(async move {
        send_json(
            &app,
            Some(&token),
            Method::POST,
            &uri,
            Some(json!({ "name": team_name })),
        )
        .await
    });
    wait_for_unique_lock(&ctx.pool, r#"turnier."teams""#).await;
    held.commit().await.expect("commit held team");

    let (status, body) = request.await.expect("team create request");
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(
        body["detail"],
        "Ein Team mit diesem Namen existiert bereits"
    );
}

#[tokio::test]
async fn public_helpers_unique_violations_return_conflict() {
    let ctx = setup().await;
    let tournament_id = seed_tournament(&ctx.pool, "Helper Signup Unique", "registration", 3).await;

    let mut held_signup = ctx.pool.begin().await.expect("held signup tx");
    sqlx::query(
        r#"INSERT INTO turnier."tournament_signups"
         (tournament_id, discord_id, discord_name, rank_score, signed_up_at)
         VALUES ($1, $2, 'Helper', 0, now())"#,
    )
    .bind(tournament_id)
    .bind(id(HELPER_ID))
    .execute(&mut *held_signup)
    .await
    .expect("held helper signup");

    let pool = ctx.pool.clone();
    let signup_task = tokio::spawn(async move {
        let mut tx = pool.begin().await.expect("helper signup tx");
        let rank = RankInput {
            steam_id: None,
            rank: None,
            rank_score: 0,
        };
        public_helpers::upsert_signup(
            &mut tx,
            tournament_id,
            HELPER_ID,
            Some("Helper"),
            &rank,
            None,
        )
        .await
    });
    wait_for_unique_lock(&ctx.pool, r#"turnier."tournament_signups""#).await;
    held_signup
        .commit()
        .await
        .expect("commit held helper signup");
    let err = signup_task
        .await
        .expect("helper signup task")
        .expect_err("signup helper must conflict");
    assert_eq!(err.status, StatusCode::CONFLICT);
    assert_eq!(err.detail, "Du bist bereits für dieses Turnier angemeldet");

    let team_id = seed_team(&ctx.pool, tournament_id, "Helper Team", CAPTAIN_ID).await;
    let mut held_member = ctx.pool.begin().await.expect("held member tx");
    sqlx::query(
        r#"INSERT INTO turnier."team_members"
         (team_id, discord_id, discord_name, steam_id, rank, rank_score, role, joined_at)
         VALUES ($1, $2, 'Helper', NULL, NULL, 0, 'member', now())"#,
    )
    .bind(team_id)
    .bind(id(INVITED_ID))
    .execute(&mut *held_member)
    .await
    .expect("held team member");

    let pool = ctx.pool.clone();
    let member_task = tokio::spawn(async move {
        let mut tx = pool.begin().await.expect("helper member tx");
        let rank = RankInput {
            steam_id: None,
            rank: None,
            rank_score: 0,
        };
        public_helpers::add_user_to_team(
            &mut tx,
            tournament_id,
            team_id,
            INVITED_ID,
            Some("Helper"),
            &rank,
            false,
        )
        .await
    });
    wait_for_unique_lock(&ctx.pool, r#"turnier."team_members""#).await;
    held_member.commit().await.expect("commit held team member");
    let err = member_task
        .await
        .expect("helper member task")
        .expect_err("member helper must conflict");
    assert_eq!(err.status, StatusCode::CONFLICT);
    assert_eq!(err.detail, "Spieler ist bereits Mitglied in diesem Team");
}

#[tokio::test]
async fn public_invitations_unique_violations_return_conflict() {
    let ctx = setup().await;
    let captain_token = session(&ctx.pool, CAPTAIN_ID, "Captain", &[]).await;
    let applicant_token = session(&ctx.pool, APPLICANT_ID, "Applicant", &[]).await;
    let tournament_id = seed_tournament(&ctx.pool, "Invitation Unique", "registration", 3).await;
    let team_id = seed_team(&ctx.pool, tournament_id, "Invite Team", CAPTAIN_ID).await;
    let signup_id = seed_signup(&ctx.pool, tournament_id, INVITED_ID, "Invited").await;

    let mut held_invite = ctx.pool.begin().await.expect("held invite tx");
    sqlx::query(
        r#"INSERT INTO turnier."team_invitations"
         (tournament_id, team_id, discord_id, signup_id, status, created_at, expires_at)
         VALUES ($1, $2, $3, $4, 'pending', now(), NULL)"#,
    )
    .bind(tournament_id)
    .bind(team_id)
    .bind(id(INVITED_ID))
    .bind(signup_id)
    .execute(&mut *held_invite)
    .await
    .expect("held invitation");

    let app = ctx.app.clone();
    let captain_token = captain_token.clone();
    let invite_uri =
        format!("/api/tournaments/{tournament_id}/teams/{team_id}/invite-by-signup/{signup_id}");
    let invite_request = tokio::spawn(async move {
        send_json(&app, Some(&captain_token), Method::POST, &invite_uri, None).await
    });
    wait_for_unique_lock(&ctx.pool, r#"turnier."team_invitations""#).await;
    held_invite.commit().await.expect("commit held invitation");
    let (status, body) = invite_request.await.expect("invite request");
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(
        body["detail"],
        "Für diesen Spieler existiert bereits eine Einladung"
    );

    sqlx::query(r#"UPDATE turnier."teams" SET recruitment_status = 'application' WHERE id = $1"#)
        .bind(team_id)
        .execute(&ctx.pool)
        .await
        .expect("enable applications");
    seed_consent(&ctx.pool, APPLICANT_ID).await;
    let mut held_application = ctx.pool.begin().await.expect("held application tx");
    sqlx::query(
        r#"INSERT INTO turnier."team_applications"
         (team_id, discord_id, discord_name, status, created_at)
         VALUES ($1, $2, 'Applicant', 'pending', now())"#,
    )
    .bind(team_id)
    .bind(id(APPLICANT_ID))
    .execute(&mut *held_application)
    .await
    .expect("held application");

    let app = ctx.app.clone();
    let applicant_token = applicant_token.clone();
    let apply_uri = format!("/api/tournaments/{tournament_id}/teams/{team_id}/apply");
    let apply_request = tokio::spawn(async move {
        send_json(&app, Some(&applicant_token), Method::POST, &apply_uri, None).await
    });
    wait_for_unique_lock(&ctx.pool, r#"turnier."team_applications""#).await;
    held_application
        .commit()
        .await
        .expect("commit held application");
    let (status, body) = apply_request.await.expect("application request");
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(
        body["detail"],
        "Für dieses Team existiert bereits eine Bewerbung"
    );
}

#[tokio::test]
async fn admin_tournament_delete_removes_team_application_and_invitation_rows() {
    let ctx = setup().await;
    let admin_token = session(&ctx.pool, ADMIN_ID, "Admin", &["admin-role", "mod-role"]).await;
    let tournament_id =
        seed_tournament(&ctx.pool, "Admin Tournament Delete", "registration", 3).await;
    let team_id = seed_team(&ctx.pool, tournament_id, "Delete Team", CAPTAIN_ID).await;
    seed_team_edges(&ctx.pool, tournament_id, team_id).await;

    let (status, _body) = send_json(
        &ctx.app,
        Some(&admin_token),
        Method::DELETE,
        &format!("/api/admin/tournaments/{tournament_id}"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_no_team_edges(&ctx.pool, team_id).await;
}

#[tokio::test]
async fn admin_tournament_list_carries_team_and_signup_counts() {
    let ctx = setup().await;
    let admin_token = session(&ctx.pool, ADMIN_ID, "Admin", &["admin-role", "mod-role"]).await;
    let tournament_id = seed_tournament(&ctx.pool, "Admin Count Cup", "registration", 3).await;
    let team_id = seed_team(&ctx.pool, tournament_id, "Count Team", CAPTAIN_ID).await;
    seed_signup(&ctx.pool, tournament_id, PLAYER_ID, "Solo Offen").await;
    let assigned = seed_signup(&ctx.pool, tournament_id, INVITED_ID, "Solo Zugeteilt").await;
    sqlx::query(r#"UPDATE turnier."tournament_signups" SET team_id = $1 WHERE id = $2"#)
        .bind(team_id)
        .bind(assigned)
        .execute(&ctx.pool)
        .await
        .expect("assign signup");

    let (status, body) = send_json(
        &ctx.app,
        Some(&admin_token),
        Method::GET,
        "/api/admin/tournaments",
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let entry = body
        .as_array()
        .and_then(|list| list.iter().find(|t| t["id"] == tournament_id))
        .expect("tournament in admin list");
    assert_eq!(entry["name"], "Admin Count Cup");
    assert_eq!(entry["team_count"], 1);
    assert_eq!(entry["player_count"], 1);
    assert_eq!(entry["signup_count"], 2);
    assert_eq!(entry["open_signup_count"], 1);
}

#[tokio::test]
async fn admin_team_delete_removes_team_application_and_invitation_rows() {
    let ctx = setup().await;
    let mod_token = session(&ctx.pool, ADMIN_ID, "Mod", &["admin-role", "mod-role"]).await;
    let tournament_id = seed_tournament(&ctx.pool, "Admin Team Delete", "registration", 3).await;
    let team_id = seed_team(&ctx.pool, tournament_id, "Admin Delete Team", CAPTAIN_ID).await;
    seed_team_edges(&ctx.pool, tournament_id, team_id).await;

    let (status, _body) = send_json(
        &ctx.app,
        Some(&mod_token),
        Method::DELETE,
        &format!("/api/admin/tournaments/{tournament_id}/teams/{team_id}"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_no_team_edges(&ctx.pool, team_id).await;
}

#[tokio::test]
async fn public_team_disband_removes_team_application_and_invitation_rows() {
    let ctx = setup().await;
    let captain_token = session(&ctx.pool, CAPTAIN_ID, "Captain", &[]).await;
    let tournament_id = seed_tournament(&ctx.pool, "Public Team Delete", "registration", 3).await;
    let team_id = seed_team(&ctx.pool, tournament_id, "Public Delete Team", CAPTAIN_ID).await;
    seed_team_edges(&ctx.pool, tournament_id, team_id).await;

    let (status, body) = send_json(
        &ctx.app,
        Some(&captain_token),
        Method::DELETE,
        &format!("/api/tournaments/{tournament_id}/teams/{team_id}/leave"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["status"], "team_aufgeloest");
    assert_no_team_edges(&ctx.pool, team_id).await;
}

#[tokio::test]
async fn leaderboard_profile_reads_points_rank_and_history() {
    let ctx = setup().await;
    let _token = session(&ctx.pool, LEADER_ID, "LeaderName", &[]).await;
    seed_profile(&ctx.pool, LEADER_ID, false).await;
    let tournament_id = seed_tournament(&ctx.pool, "Leaderboard Cup", "completed", 1).await;
    let team_id = seed_team(&ctx.pool, tournament_id, "Leader Team", LEADER_ID).await;

    sqlx::query(
        r#"INSERT INTO turnier."rank_cache"
         (discord_id, source, steam_id, rank, rank_tier, subrank, rank_score, cached_at)
         VALUES ($1, 'test', 'steam-leader', 'Oracle', 5, 1, 501, now())"#,
    )
    .bind(id(LEADER_ID))
    .execute(&ctx.pool)
    .await
    .expect("rank cache");
    let (status, profile) =
        send_json(&ctx.app, None, Method::GET, "/api/players/LeaderName", None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(profile["rank"], "Oracle");
    let (status, board) = send_json(&ctx.app, None, Method::GET, "/api/leaderboard", None).await;
    assert_eq!(status, StatusCode::OK);
    let row = board
        .as_array()
        .expect("leaderboard array")
        .iter()
        .find(|row| row["discord_name"] == "LeaderName")
        .expect("leader row");
    assert_eq!(row["rank"], "Oracle");
    assert_eq!(profile["tournaments_played"], 1);
    assert_eq!(profile["total_points"], row["total_points"]);
    assert_eq!(profile["best_placement"], row["best_placement"]);
    assert_eq!(
        profile["tournament_history"][0]["tournament_name"],
        "Leaderboard Cup"
    );
    assert_eq!(profile["tournament_history"][0]["team_name"], "Leader Team");

    let linked_team: i64 =
        sqlx::query_scalar(r#"SELECT team_id FROM turnier."team_members" WHERE discord_id = $1"#)
            .bind(id(LEADER_ID))
            .fetch_one(&ctx.pool)
            .await
            .expect("history team");
    assert_eq!(linked_team, team_id);

    let _empty_token = session(&ctx.pool, PLAYER_ID, "UnrankedName", &[]).await;
    let (status, empty) = send_json(
        &ctx.app,
        None,
        Method::GET,
        "/api/players/UnrankedName",
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(empty["display_name"], "UnrankedName");
    assert_eq!(empty["total_points"], 0);
    assert_eq!(empty["matches_won"], 0);
    assert!(empty["rank"].is_null());
    assert_eq!(empty["tournament_history"].as_array().unwrap().len(), 0);

    let (status, _) = send_json(
        &ctx.app,
        None,
        Method::GET,
        "/api/players/UnknownProfile",
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn admin_tournament_create_update_jsonb_and_bools() {
    let ctx = setup().await;
    let admin_token = session(&ctx.pool, ADMIN_ID, "Admin", &["admin-role"]).await;

    let (status, created) = send_json(
        &ctx.app,
        Some(&admin_token),
        Method::POST,
        "/api/admin/tournaments",
        Some(json!({
            "name": "Admin PG Cup",
            "team_size": 4,
            "bracket_format": "single_elimination",
            "series_format": 1,
            "final_series_format": 3,
            "invite_mode": "always",
            "lobby_settings_preset": "custom",
            "lobby_settings": { "citadel_player_starting_gold": 1000 },
            "force_tournament_mode": "bracket_only",
            "tournament_game_mode": "standard",
            "auto_lobby_enabled": false,
            "exclude_from_leaderboard": true,
            "reminder_offsets": [1440, 30],
            "start_reminder_offsets": [120, 15],
            "match_objective": "match_win",
            "is_test": true
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    let tournament_id = created["id"].as_i64().unwrap();
    assert_eq!(created["auto_lobby_enabled"], false);
    assert_eq!(created["exclude_from_leaderboard"], true);

    let (status, updated) = send_json(
        &ctx.app,
        Some(&admin_token),
        Method::PUT,
        &format!("/api/admin/tournaments/{tournament_id}"),
        Some(json!({
            "name": "Admin PG Cup Updated",
            "description": "updated",
            "auto_lobby_enabled": true,
            "lobby_settings_preset": "standard"
        })),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(updated["name"], "Admin PG Cup Updated");
    assert_eq!(updated["auto_lobby_enabled"], true);

    let row: (Value, bool) = sqlx::query_as(
        r#"SELECT reminder_offsets, auto_lobby_enabled FROM turnier."tournaments" WHERE id = $1"#,
    )
    .bind(tournament_id)
    .fetch_one(&ctx.pool)
    .await
    .expect("tournament row");
    assert_eq!(row.0, json!([1440, 30]));
    assert!(row.1);
}

#[tokio::test]
async fn operations_confirm_and_reject_result_reports() {
    let ctx = setup().await;
    let mod_token = session(&ctx.pool, ADMIN_ID, "Mod", &["mod-role"]).await;
    let tournament_id = seed_tournament(&ctx.pool, "Ops Cup", "bracket", 1).await;
    let team1 = seed_team(&ctx.pool, tournament_id, "Alpha", CAPTAIN_ID).await;
    let team2 = seed_team(&ctx.pool, tournament_id, "Beta", PLAYER_ID).await;

    let reject_match = seed_bracket_match(&ctx.pool, tournament_id, team1, team2).await;
    let reject_report = seed_report(&ctx.pool, tournament_id, reject_match, team1).await;
    let (status, body) = send_json(
        &ctx.app,
        Some(&mod_token),
        Method::POST,
        &format!("/api/admin/result-reports/{reject_report}/reject"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["status"], "ok");

    let confirm_match = seed_bracket_match(&ctx.pool, tournament_id, team1, team2).await;
    let confirm_report = seed_report(&ctx.pool, tournament_id, confirm_match, team2).await;
    let (status, body) = send_json(
        &ctx.app,
        Some(&mod_token),
        Method::POST,
        &format!("/api/admin/result-reports/{confirm_report}/confirm"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["winner_id"], team2);

    let match_winner: i64 =
        sqlx::query_scalar(r#"SELECT winner_id FROM turnier."bracket_matches" WHERE id = $1"#)
            .bind(confirm_match)
            .fetch_one(&ctx.pool)
            .await
            .expect("confirmed match");
    assert_eq!(match_winner, team2);
}

async fn seed_balance_signups(pool: &Pool, tournament_id: i64) {
    for index in 0..13_i64 {
        let discord_id = 910000000000020000 + index;
        let score = if index < 11 { index + 7 } else { 3 };
        let tier = if index < 11 { (score - 1) / 6 } else { 0 };
        let subrank = if tier > 0 { score - tier * 6 } else { 3 };
        sqlx::query("INSERT INTO turnier.rank_cache (discord_id, source, rank, rank_tier, subrank, rank_score, cached_at) VALUES ($1, 'test', $2, $3, $4, $5, now()) ON CONFLICT (discord_id) DO UPDATE SET rank = EXCLUDED.rank, rank_tier = EXCLUDED.rank_tier, subrank = EXCLUDED.subrank, rank_score = EXCLUDED.rank_score, cached_at = now()")
            .bind(discord_id).bind(turnier_steam::rank_name_for_tier(tier)).bind(tier).bind(subrank).bind(score).execute(pool).await.expect("rank");
        sqlx::query("INSERT INTO turnier.tournament_signups (tournament_id, discord_id, discord_name, rank_score, signed_up_at) VALUES ($1, $2, $3, 0, now() + ($4 * interval '1 second'))")
            .bind(tournament_id).bind(discord_id).bind(format!("Testspieler {:02}", index + 1)).bind(index as f64).execute(pool).await.expect("signup");
    }
}

async fn balance_preview(
    ctx: &TestApp,
    token: &str,
    tournament_id: i64,
    count: Option<usize>,
) -> Value {
    let (status, body) = send_json(
        &ctx.app,
        Some(token),
        Method::POST,
        &format!("/api/admin/tournaments/{tournament_id}/solo-balance/preview"),
        Some(json!({"team_count": count})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    body
}

async fn apply_balance(
    ctx: &TestApp,
    token: &str,
    tournament_id: i64,
    preview: &Value,
) -> (StatusCode, Value) {
    send_json(
        &ctx.app,
        Some(token),
        Method::POST,
        &format!("/api/admin/tournaments/{tournament_id}/solo-balance/apply"),
        Some(
            json!({"team_count": preview["team_count"], "preview_token": preview["preview_token"]}),
        ),
    )
    .await
}

async fn serve_balance_fixture(ctx: &TestApp, token: String, tournament_id: i64, port: u16) {
    sqlx::query("UPDATE turnier.tournaments SET is_test = false WHERE id = $1")
        .bind(tournament_id)
        .execute(&ctx.pool)
        .await
        .expect("fixture visibility");
    let login = axum::routing::get(move || {
        let token = token.clone();
        async move {
            (
                [(
                    axum::http::header::SET_COOKIE,
                    format!("session_token={token}; HttpOnly; SameSite=Lax; Path=/"),
                )],
                "Testanmeldung bereit",
            )
        }
    });
    let router = Router::new()
        .nest("/turnier", ctx.app.clone())
        .route("/turnier/auth/test-login", login);
    let listener = tokio::net::TcpListener::bind(("127.0.0.1", port))
        .await
        .expect("fixture listener");
    println!("Synthetic solo balance fixture ready on port {port}");
    axum::serve(listener, router)
        .with_graceful_shutdown(async {
            tokio::signal::ctrl_c().await.expect("shutdown");
        })
        .await
        .expect("fixture server");
}

#[tokio::test]
async fn solo_balance_preview_apply_rollback_and_next_tournament_priority() {
    let mut ctx = setup().await;
    let token = session(&ctx.pool, ADMIN_ID, "Admin", &["admin-role", "mod-role"]).await;
    let tournament_id = seed_tournament(&ctx.pool, "Solo-Ausgleich Test", "checkin", 6).await;
    seed_balance_signups(&ctx.pool, tournament_id).await;
    if let Ok(port) = std::env::var("SOLO_BALANCE_BROWSER_PORT") {
        serve_balance_fixture(
            &ctx,
            token,
            tournament_id,
            port.parse().expect("fixture port"),
        )
        .await;
        return;
    }
    let preview = balance_preview(&ctx, &token, tournament_id, None).await;
    assert_eq!(preview["team_count"], 2);
    assert_eq!(preview["waitlist"].as_array().expect("waitlist").len(), 1);
    assert_eq!(preview["gap"], 0.0);
    assert_eq!(preview["median_score"], 12.0);
    assert!(preview["teams"]
        .as_array()
        .expect("teams")
        .iter()
        .all(|team| team["players"].as_array().expect("players").len() == 6));
    assert!(preview["teams"]
        .as_array()
        .expect("teams")
        .iter()
        .flat_map(|team| team["players"].as_array().expect("players"))
        .any(|player| player["used_median"] == true && player["score"] == 12.0));
    let before: (i64, i64, i64) = sqlx::query_as("SELECT (SELECT count(*) FROM turnier.teams), (SELECT count(*) FROM turnier.solo_balance_runs), (SELECT count(*) FROM turnier.solo_balance_waitlist)").fetch_one(&ctx.pool).await.expect("counts");
    assert_eq!(before, (0, 0, 0));
    let (_, cached_score): (i64, i64) = sqlx::query_as("SELECT discord_id, rank_score FROM turnier.tournament_signups WHERE tournament_id = $1 ORDER BY id LIMIT 1").bind(tournament_id).fetch_one(&ctx.pool).await.expect("stale signup");
    assert_eq!(cached_score, 0);
    sqlx::query("UPDATE turnier.rank_cache SET subrank = 2, rank_score = 8 WHERE discord_id = 910000000000020000").execute(&ctx.pool).await.expect("rank change");
    ctx.app = build_test_router(&ctx.pool).await;
    assert_eq!(
        apply_balance(&ctx, &token, tournament_id, &preview).await.0,
        StatusCode::CONFLICT
    );
    sqlx::query("UPDATE turnier.rank_cache SET subrank = 1, rank_score = 7 WHERE discord_id = 910000000000020000").execute(&ctx.pool).await.expect("restore rank");
    ctx.app = build_test_router(&ctx.pool).await;
    sqlx::raw_sql("CREATE FUNCTION turnier.fail_balance_audit() RETURNS trigger LANGUAGE plpgsql AS $$ BEGIN IF NEW.action = 'solo_balance_apply' THEN RAISE EXCEPTION 'synthetic rollback'; END IF; RETURN NEW; END $$; CREATE TRIGGER fail_balance_audit BEFORE INSERT ON turnier.audit_log FOR EACH ROW EXECUTE FUNCTION turnier.fail_balance_audit();").execute(&ctx.pool).await.expect("rollback trigger");
    assert_eq!(
        apply_balance(&ctx, &token, tournament_id, &preview).await.0,
        StatusCode::INTERNAL_SERVER_ERROR
    );
    let after: (i64, i64, i64) = sqlx::query_as("SELECT (SELECT count(*) FROM turnier.teams), (SELECT count(*) FROM turnier.solo_balance_runs), (SELECT count(*) FROM turnier.solo_balance_waitlist)").fetch_one(&ctx.pool).await.expect("rollback counts");
    assert_eq!(after, before);
    sqlx::query("DROP TRIGGER fail_balance_audit ON turnier.audit_log")
        .execute(&ctx.pool)
        .await
        .expect("remove trigger");
    let (status, applied) = apply_balance(&ctx, &token, tournament_id, &preview).await;
    assert_eq!(status, StatusCode::OK, "{applied}");
    let counts: (i64, i64, i64, i64) = sqlx::query_as("SELECT (SELECT count(*) FROM turnier.teams), (SELECT count(*) FROM turnier.team_members), (SELECT count(*) FROM turnier.tournament_signups WHERE team_id IS NOT NULL), (SELECT count(*) FROM turnier.team_members WHERE role = 'captain')").fetch_one(&ctx.pool).await.expect("applied counts");
    assert_eq!(counts, (2, 12, 12, 2));
    assert_eq!(
        apply_balance(&ctx, &token, tournament_id, &preview).await.0,
        StatusCode::CONFLICT
    );
    sqlx::query("UPDATE turnier.tournaments SET status = 'registration' WHERE id = $1")
        .bind(tournament_id)
        .execute(&ctx.pool)
        .await
        .expect("reopen registration");
    let (status, random_result) = send_json(
        &ctx.app,
        Some(&token),
        Method::POST,
        &format!("/api/admin/tournaments/{tournament_id}/assign-random"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(random_result["teams_created"], 0);
    sqlx::query("UPDATE turnier.tournaments SET status = 'checkin' WHERE id = $1")
        .bind(tournament_id)
        .execute(&ctx.pool)
        .await
        .expect("restore checkin");
    let waiter_team: Option<i64> = sqlx::query_scalar("SELECT team_id FROM turnier.tournament_signups WHERE tournament_id = $1 AND discord_id = 910000000000020012").bind(tournament_id).fetch_one(&ctx.pool).await.expect("waiter");
    assert!(waiter_team.is_none());
    sqlx::query("INSERT INTO turnier.tournament_checkins (tournament_id, discord_id, checked_in_at) SELECT tournament_id, discord_id, now() FROM turnier.tournament_signups WHERE tournament_id = $1").bind(tournament_id).execute(&ctx.pool).await.expect("checkins");
    let result = turnier_engine::finalize_checkin(
        &ctx.pool,
        tournament_id,
        turnier_engine::FinalizeCheckinParams::default(),
    )
    .await
    .expect("checkin preview");
    assert!(result.added_players.is_empty());
    assert!(result.created_teams.is_empty());
    assert!(result.remaining_solo_players.is_empty());
    let next = seed_tournament(&ctx.pool, "Solo-Ausgleich Folge", "checkin", 6).await;
    seed_balance_signups(&ctx.pool, next).await;
    let next_preview = balance_preview(&ctx, &token, next, Some(1)).await;
    let selected = next_preview["teams"][0]["players"]
        .as_array()
        .expect("selected");
    assert!(selected
        .iter()
        .any(|player| player["discord_id"] == "910000000000020012" && player["priority"] == true));
    assert_eq!(
        next_preview["waitlist"][0]["discord_id"],
        "910000000000020005"
    );
    assert_eq!(
        apply_balance(&ctx, &token, next, &next_preview).await.0,
        StatusCode::OK
    );
    let outsider = session(&ctx.pool, PLAYER_ID, "Player", &[]).await;
    let (status, _) = send_json(
        &ctx.app,
        Some(&outsider),
        Method::POST,
        &format!("/api/admin/tournaments/{next}/solo-balance/preview"),
        Some(json!({})),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    let wrong_status = seed_tournament(&ctx.pool, "Anmeldung offen", "registration", 6).await;
    seed_balance_signups(&ctx.pool, wrong_status).await;
    let (status, _) = send_json(
        &ctx.app,
        Some(&token),
        Method::POST,
        &format!("/api/admin/tournaments/{wrong_status}/solo-balance/preview"),
        Some(json!({})),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let singleton_tournament = seed_tournament(&ctx.pool, "Solo-Einzelteams", "checkin", 6).await;
    seed_balance_signups(&ctx.pool, singleton_tournament).await;
    let singleton = seed_team(
        &ctx.pool,
        singleton_tournament,
        "Einzelteam",
        "910000000000020000",
    )
    .await;
    sqlx::query("UPDATE turnier.tournament_signups SET team_id = $1 WHERE tournament_id = $2 AND discord_id = 910000000000020000")
        .bind(singleton).bind(singleton_tournament).execute(&ctx.pool).await.expect("singleton signup");
    sqlx::query("INSERT INTO turnier.team_members (team_id, discord_id, rank_score, role, joined_at) VALUES ($1, 910000000000020001, 0, 'member', now())")
        .bind(singleton).execute(&ctx.pool).await.expect("existing teammate");
    let (status, _) = send_json(
        &ctx.app,
        Some(&token),
        Method::POST,
        &format!("/api/admin/tournaments/{singleton_tournament}/solo-balance/preview"),
        Some(json!({})),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT);
    sqlx::query(
        "DELETE FROM turnier.team_members WHERE team_id = $1 AND discord_id = 910000000000020001",
    )
    .bind(singleton)
    .execute(&ctx.pool)
    .await
    .expect("restore singleton");
    let singleton_preview = balance_preview(&ctx, &token, singleton_tournament, None).await;
    assert_eq!(
        apply_balance(&ctx, &token, singleton_tournament, &singleton_preview)
            .await
            .0,
        StatusCode::OK
    );
    let replaced: bool =
        sqlx::query_scalar("SELECT NOT EXISTS (SELECT 1 FROM turnier.teams WHERE id = $1)")
            .bind(singleton)
            .fetch_one(&ctx.pool)
            .await
            .expect("singleton replaced");
    assert!(replaced);
    let replacement_counts: (i64, i64) = sqlx::query_as("SELECT (SELECT count(*) FROM turnier.teams WHERE tournament_id = $1), (SELECT count(*) FROM turnier.tournament_signups WHERE tournament_id = $1 AND team_id IS NOT NULL)")
        .bind(singleton_tournament).fetch_one(&ctx.pool).await.expect("replacement counts");
    assert_eq!(replacement_counts, (2, 12));
}

#[tokio::test]
async fn test_mode_seed_simulate_and_wipe_only_touch_test_data() {
    let ctx = setup().await;
    let mod_token = session(&ctx.pool, ADMIN_ID, "Mod", &["mod-role"]).await;
    let real_tournament = seed_tournament(&ctx.pool, "Real Cup", "registration", 1).await;
    sqlx::query(r#"UPDATE turnier."tournaments" SET is_test = false WHERE id = $1"#)
        .bind(real_tournament)
        .execute(&ctx.pool)
        .await
        .expect("mark real tournament");

    let (status, users) = send_json(
        &ctx.app,
        Some(&mod_token),
        Method::POST,
        "/api/admin/test/users",
        Some(json!({ "count": 2 })),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(users["created"].as_array().unwrap().len(), 2);

    let (status, tournament) = send_json(
        &ctx.app,
        Some(&mod_token),
        Method::POST,
        "/api/admin/test/tournaments",
        Some(json!({
            "name": "Generated Test Cup",
            "team_size": 1,
            "num_teams": 2,
            "mode": "bracket_only",
            "advance_to": "bracket"
        })),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let tournament_id = tournament["tournament_id"].as_i64().unwrap();

    let (status, simulate) = send_json(
        &ctx.app,
        Some(&mod_token),
        Method::POST,
        &format!("/api/admin/test/tournaments/{tournament_id}/simulate-round"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert!(simulate["simulated_matches"].as_i64().unwrap() >= 0);

    let (status, wiped) = send_json(
        &ctx.app,
        Some(&mod_token),
        Method::DELETE,
        "/api/admin/test/wipe",
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert!(wiped["deleted_tournaments"].as_i64().unwrap() >= 1);

    let remaining: i64 = sqlx::query_scalar(
        r#"SELECT COUNT(*) FROM turnier."tournaments" WHERE name = 'Generated Test Cup'"#,
    )
    .fetch_one(&ctx.pool)
    .await
    .expect("remaining tournaments");
    assert_eq!(remaining, 0);

    let real_remaining: i64 =
        sqlx::query_scalar(r#"SELECT COUNT(*) FROM turnier."tournaments" WHERE id = $1"#)
            .bind(real_tournament)
            .fetch_one(&ctx.pool)
            .await
            .expect("real tournament");
    assert_eq!(real_remaining, 1);
}

async fn checkin_all(pool: &Pool, tournament_id: i64) {
    sqlx::query("INSERT INTO turnier.tournament_checkins (tournament_id, discord_id, checked_in_at) SELECT tournament_id, discord_id, now() FROM turnier.tournament_signups WHERE tournament_id = $1 ON CONFLICT DO NOTHING")
        .bind(tournament_id)
        .execute(pool)
        .await
        .expect("checkins");
}

async fn signup_rows(pool: &Pool, tournament_id: i64, discord_id: i64) -> (i64, i64) {
    sqlx::query_as("SELECT (SELECT count(*) FROM turnier.tournament_signups WHERE tournament_id = $1 AND discord_id = $2), (SELECT count(*) FROM turnier.tournament_checkins WHERE tournament_id = $1 AND discord_id = $2)")
        .bind(tournament_id)
        .bind(discord_id)
        .fetch_one(pool)
        .await
        .expect("signup rows")
}

#[tokio::test]
async fn assigned_signup_withdraw_matches_invite_mode() {
    let ctx = setup().await;
    let admin = session(&ctx.pool, ADMIN_ID, "Admin", &["admin-role", "mod-role"]).await;
    let player = session(&ctx.pool, PLAYER_ID, "Player", &[]).await;

    for (mode, expected) in [
        (
            "solo_only",
            "Zum Austragen wende dich bitte an das Orga-Team.",
        ),
        (
            "always",
            "Du bist bereits in einem Team. Verlasse zuerst das Team",
        ),
    ] {
        let tournament = seed_tournament(&ctx.pool, mode, "registration", 6).await;
        sqlx::query("UPDATE turnier.tournaments SET invite_mode = $1 WHERE id = $2")
            .bind(mode)
            .bind(tournament)
            .execute(&ctx.pool)
            .await
            .unwrap();
        let team = seed_team(&ctx.pool, tournament, "Orga Team", CAPTAIN_ID).await;
        let signup = seed_signup(&ctx.pool, tournament, PLAYER_ID, "Player").await;
        let (status, body) = send_json(
            &ctx.app,
            Some(&admin),
            Method::POST,
            &format!("/api/admin/tournaments/{tournament}/teams/{team}/signups/assign"),
            Some(json!({"signup_id": signup})),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{body}");

        for phase in ["registration", "checkin"] {
            sqlx::query("UPDATE turnier.tournaments SET status = $1 WHERE id = $2")
                .bind(phase)
                .bind(tournament)
                .execute(&ctx.pool)
                .await
                .unwrap();
            if phase == "checkin" {
                checkin_all(&ctx.pool, tournament).await;
            }
            let (status, body) = send_json(
                &ctx.app,
                Some(&player),
                Method::DELETE,
                &format!("/api/tournaments/{tournament}/signup"),
                None,
            )
            .await;
            assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
            assert_eq!(body["detail"], json!(expected));
            assert_eq!(
                signup_rows(&ctx.pool, tournament, id(PLAYER_ID)).await,
                (1, i64::from(phase == "checkin"))
            );
            let assigned: Option<i64> =
                sqlx::query_scalar("SELECT team_id FROM turnier.tournament_signups WHERE id = $1")
                    .bind(signup)
                    .fetch_one(&ctx.pool)
                    .await
                    .unwrap();
            assert_eq!(assigned, Some(team));
            let members: i64 = sqlx::query_scalar(
                "SELECT count(*) FROM turnier.team_members WHERE team_id = $1 AND discord_id = $2",
            )
            .bind(team)
            .bind(id(PLAYER_ID))
            .fetch_one(&ctx.pool)
            .await
            .unwrap();
            assert_eq!(members, 1);
        }
    }
}

#[tokio::test]
async fn auto_formation_balances_checked_in_players_and_waitlists_overflow() {
    let ctx = setup().await;
    let admin = session(&ctx.pool, ADMIN_ID, "Admin", &["admin-role", "mod-role"]).await;
    let tournament = seed_tournament(&ctx.pool, "PUG Auto", "checkin", 6).await;
    sqlx::query(
        "UPDATE turnier.tournaments SET invite_mode = 'solo_only', team_formation = 'auto' WHERE id = $1",
    )
    .bind(tournament)
    .execute(&ctx.pool)
    .await
    .expect("auto pug");
    seed_balance_signups(&ctx.pool, tournament).await;
    checkin_all(&ctx.pool, tournament).await;
    let path = format!("/api/admin/tournaments/{tournament}/finalize-checkin");

    let (status, preview) =
        send_json(&ctx.app, Some(&admin), Method::POST, &path, Some(json!({}))).await;
    assert_eq!(status, StatusCode::OK, "{preview}");
    assert_eq!(preview["team_formation"], json!("auto"));
    assert_eq!(preview["final_team_count"], json!(2));
    let teams = preview["created_teams"].as_array().expect("created teams");
    assert_eq!(teams.len(), 2);
    let sums: Vec<i64> = teams
        .iter()
        .map(|team| {
            let members = team["members"].as_array().expect("members");
            assert_eq!(members.len(), 6);
            members
                .iter()
                .map(|m| {
                    let index = m["discord_id"]
                        .as_str()
                        .and_then(|id| id.parse::<i64>().ok())
                        .expect("member id")
                        - 910000000000020000;
                    if index < 11 {
                        index + 7
                    } else {
                        12
                    }
                })
                .sum()
        })
        .collect();
    assert!((sums[0] - sums[1]).abs() <= 1, "{sums:?}");
    assert_eq!(preview["waitlist"].as_array().map(Vec::len), Some(1));
    let waiting = preview["waitlist"][0]["discord_id"].clone();
    let waitlisted_before: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM turnier.solo_balance_waitlist WHERE tournament_id = $1",
    )
    .bind(tournament)
    .fetch_one(&ctx.pool)
    .await
    .expect("waitlist before");
    assert_eq!(waitlisted_before, 0);

    let (status, again) =
        send_json(&ctx.app, Some(&admin), Method::POST, &path, Some(json!({}))).await;
    assert_eq!(status, StatusCode::OK, "{again}");
    assert_eq!(again["snapshot_token"], preview["snapshot_token"]);

    let (status, confirmed) = send_json(
        &ctx.app,
        Some(&admin),
        Method::POST,
        &format!("{path}?confirm=true"),
        Some(json!({"snapshot_token": preview["snapshot_token"]})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{confirmed}");
    let team_rows: i64 =
        sqlx::query_scalar("SELECT count(*) FROM turnier.teams WHERE tournament_id = $1")
            .bind(tournament)
            .fetch_one(&ctx.pool)
            .await
            .expect("teams");
    assert_eq!(team_rows, 2);
    let waitlisted: Vec<String> = sqlx::query_scalar(
        "SELECT discord_id::TEXT FROM turnier.solo_balance_waitlist WHERE tournament_id = $1",
    )
    .bind(tournament)
    .fetch_all(&ctx.pool)
    .await
    .expect("waitlist");
    assert_eq!(waitlisted.len(), 1);
    assert_eq!(json!(waitlisted[0]), waiting);

    for formation in ["auto", "captain_pick"] {
        let next = seed_pug(&ctx.pool, formation, 6, formation).await;
        let (status, preview) = send_json(
            &ctx.app,
            Some(&admin),
            Method::POST,
            &format!("/api/admin/tournaments/{next}/finalize-checkin"),
            Some(json!({})),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{preview}");
        let waitlist = preview["waitlist"].as_array().expect("next waitlist");
        assert_eq!(waitlist.len(), 1);
        assert_ne!(waitlist[0]["discord_id"], waiting);
    }

    let short = seed_tournament(&ctx.pool, "PUG Zu klein", "checkin", 6).await;
    sqlx::query(
        "UPDATE turnier.tournaments SET invite_mode = 'solo_only', team_formation = 'auto' WHERE id = $1",
    )
    .bind(short)
    .execute(&ctx.pool)
    .await
    .expect("short pug");
    seed_balance_signups(&ctx.pool, short).await;
    sqlx::query(
        "DELETE FROM turnier.tournament_signups WHERE tournament_id = $1 AND discord_id >= 910000000000020011",
    )
    .bind(short)
    .execute(&ctx.pool)
    .await
    .expect("trim");
    checkin_all(&ctx.pool, short).await;
    let (status, body) = send_json(
        &ctx.app,
        Some(&admin),
        Method::POST,
        &format!("/api/admin/tournaments/{short}/finalize-checkin"),
        Some(json!({})),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT, "{body}");
    assert_eq!(tournament_status_of(&ctx.pool, short).await, "checkin");
}

#[tokio::test]
async fn pug_finalize_formation_withdraw_and_admin_signup_contract() {
    let ctx = setup().await;
    let admin = session(&ctx.pool, ADMIN_ID, "Admin", &["admin-role", "mod-role"]).await;

    let always = seed_tournament(&ctx.pool, "PUG Immer", "checkin", 6).await;
    seed_balance_signups(&ctx.pool, always).await;
    checkin_all(&ctx.pool, always).await;
    let preview = turnier_engine::finalize_checkin(
        &ctx.pool,
        always,
        turnier_engine::FinalizeCheckinParams {
            fill_from_solos: true,
            ..Default::default()
        },
    )
    .await
    .expect("always preview");
    assert!(preview.auto_team_formation);
    assert_eq!(preview.created_teams.len(), 2);
    assert!(preview
        .created_teams
        .iter()
        .all(|team| team.members.len() == 6));

    sqlx::query(
        "UPDATE turnier.tournaments SET bracket_format = 'double_elimination', is_test = false WHERE id = $1",
    )
    .bind(always)
    .execute(&ctx.pool)
    .await
    .expect("double elimination with two teams");
    let stale = turnier_engine::finalize_checkin(
        &ctx.pool,
        always,
        turnier_engine::FinalizeCheckinParams {
            confirm: true,
            expected_snapshot_token: Some(&preview.snapshot_token),
            fill_from_solos: true,
            ..Default::default()
        },
    )
    .await;
    assert!(
        stale.is_err(),
        "token from before the format change must be refused"
    );
    let fresh = turnier_engine::finalize_checkin(
        &ctx.pool,
        always,
        turnier_engine::FinalizeCheckinParams {
            fill_from_solos: true,
            ..Default::default()
        },
    )
    .await
    .expect("fresh preview");
    turnier_engine::finalize_checkin(
        &ctx.pool,
        always,
        turnier_engine::FinalizeCheckinParams {
            confirm: true,
            expected_snapshot_token: Some(&fresh.snapshot_token),
            advance_to_group_phase: true,
            fill_from_solos: true,
            ..Default::default()
        },
    )
    .await
    .expect("confirm with fresh token");
    let stored: String =
        sqlx::query_scalar("SELECT bracket_format FROM turnier.tournaments WHERE id = $1")
            .bind(always)
            .fetch_one(&ctx.pool)
            .await
            .expect("stored format");
    assert_eq!(stored, "double_elimination");
    let (status, body) = send_json(
        &ctx.app,
        None,
        Method::GET,
        &format!("/api/tournaments/{always}"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(
        body["bracket_format"],
        json!("double_elimination"),
        "{body}"
    );
    assert_eq!(
        body["played_bracket_format"],
        json!("single_elimination"),
        "{body}"
    );

    let fill = seed_tournament(&ctx.pool, "PUG Auffüllen", "checkin", 6).await;
    seed_team(&ctx.pool, fill, "Orga Team", CAPTAIN_ID).await;
    seed_balance_signups(&ctx.pool, fill).await;
    checkin_all(&ctx.pool, fill).await;
    let fill_preview = turnier_engine::finalize_checkin(
        &ctx.pool,
        fill,
        turnier_engine::FinalizeCheckinParams {
            fill_from_solos: true,
            ..Default::default()
        },
    )
    .await
    .expect("fill preview");
    assert!(fill_preview
        .added_players
        .iter()
        .any(|player| player.source == "solo_pool"));

    let solo = seed_tournament(&ctx.pool, "PUG Solo", "checkin", 6).await;
    sqlx::query("UPDATE turnier.tournaments SET invite_mode = 'solo_only', team_formation = 'orga' WHERE id = $1")
        .bind(solo)
        .execute(&ctx.pool)
        .await
        .expect("solo only");
    let solo_team = seed_team(&ctx.pool, solo, "Orga Team", CAPTAIN_ID).await;
    seed_balance_signups(&ctx.pool, solo).await;
    checkin_all(&ctx.pool, solo).await;
    for fill_from_solos in [false, true] {
        let solo_preview = turnier_engine::finalize_checkin(
            &ctx.pool,
            solo,
            turnier_engine::FinalizeCheckinParams {
                fill_from_solos,
                ..Default::default()
            },
        )
        .await
        .expect("solo preview");
        assert!(!solo_preview.auto_team_formation);
        assert!(!solo_preview.can_fill_from_solos);
        assert!(solo_preview.created_teams.is_empty());
        assert!(solo_preview.added_players.is_empty());
        assert_eq!(solo_preview.deleted_team_ids, vec![solo_team]);
        assert_eq!(solo_preview.removed_players.len(), 1);
        assert_eq!(solo_preview.remaining_solo_players.len(), 13);
    }

    seed_consent(&ctx.pool, PLAYER_ID).await;
    let player = session(&ctx.pool, PLAYER_ID, "Player", &[]).await;
    seed_signup(&ctx.pool, solo, PLAYER_ID, "Player").await;
    checkin_all(&ctx.pool, solo).await;
    assert_eq!(signup_rows(&ctx.pool, solo, id(PLAYER_ID)).await, (1, 1));
    let (status, body) = send_json(
        &ctx.app,
        Some(&player),
        Method::DELETE,
        &format!("/api/tournaments/{solo}/signup"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(signup_rows(&ctx.pool, solo, id(PLAYER_ID)).await, (0, 0));
    let withdraw_audits: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM turnier.audit_log WHERE action = 'signup_withdraw'",
    )
    .fetch_one(&ctx.pool)
    .await
    .expect("withdraw audit");
    assert_eq!(withdraw_audits, 1);

    let open = seed_tournament(&ctx.pool, "PUG Anmeldung", "registration", 6).await;
    sqlx::query("UPDATE turnier.tournaments SET invite_mode = 'solo_only' WHERE id = $1")
        .bind(open)
        .execute(&ctx.pool)
        .await
        .expect("solo only open");
    let (status, body) = send_json(
        &ctx.app,
        Some(&player),
        Method::POST,
        &format!("/api/tournaments/{open}/teams"),
        Some(json!({"name": "Eigenes Team"})),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{body}");
    assert!(body.to_string().contains("Orga-Team"), "{body}");

    let (status, early) = send_json(
        &ctx.app,
        Some(&admin),
        Method::POST,
        &format!("/api/admin/tournaments/{open}/signups"),
        Some(json!({"name": "Voice Captain"})),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{early}");
    let early_id: i64 = early["discord_id"]
        .as_str()
        .map(|value| value.parse().expect("early id"))
        .or_else(|| early["discord_id"].as_i64())
        .expect("early discord id");
    assert_eq!(signup_rows(&ctx.pool, open, early_id).await, (1, 0));
    let checkin_path = format!("/api/admin/tournaments/{open}/checkins/{early_id}");
    let (status, body) = send_json(&ctx.app, Some(&admin), Method::POST, &checkin_path, None).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    sqlx::query("UPDATE turnier.tournaments SET status = 'checkin' WHERE id = $1")
        .bind(open)
        .execute(&ctx.pool)
        .await
        .expect("open checkin");
    let (status, body) =
        send_json(&ctx.app, Some(&player), Method::POST, &checkin_path, None).await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{body}");
    let (status, body) = send_json(&ctx.app, Some(&admin), Method::POST, &checkin_path, None).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["already_checked_in"], json!(false));
    let (status, body) = send_json(&ctx.app, Some(&admin), Method::POST, &checkin_path, None).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["already_checked_in"], json!(true));
    assert_eq!(signup_rows(&ctx.pool, open, early_id).await, (1, 1));
    let (status, body) = send_json(
        &ctx.app,
        Some(&admin),
        Method::POST,
        &format!("/api/admin/tournaments/{open}/checkins/{}", PLAYER_ID),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{body}");
    let checkin_audits: i64 =
        sqlx::query_scalar("SELECT count(*) FROM turnier.audit_log WHERE action = 'checkin_admin'")
            .fetch_one(&ctx.pool)
            .await
            .expect("checkin audits");
    assert_eq!(checkin_audits, 2);

    let (status, added) = send_json(
        &ctx.app,
        Some(&admin),
        Method::POST,
        &format!("/api/admin/tournaments/{solo}/signups"),
        Some(json!({"name": "Captain Ohne Konto"})),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{added}");
    let guest_id: i64 = added["discord_id"]
        .as_str()
        .map(|value| value.parse().expect("guest id"))
        .or_else(|| added["discord_id"].as_i64())
        .expect("guest discord id");
    assert!(guest_id < 0);
    assert_eq!(signup_rows(&ctx.pool, solo, guest_id).await, (1, 1));
    let (status, body) = send_json(
        &ctx.app,
        Some(&admin),
        Method::POST,
        &format!("/api/admin/tournaments/{solo}/signups"),
        Some(json!({"name": " captain ohne konto "})),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT, "{body}");
    let signup_id = added["id"].as_i64().expect("signup id");
    let (status, body) = send_json(
        &ctx.app,
        Some(&admin),
        Method::DELETE,
        &format!("/api/admin/tournaments/{solo}/signups/{signup_id}"),
        None,
    )
    .await;
    assert!(status.is_success(), "{status} {body}");
    assert_eq!(signup_rows(&ctx.pool, solo, guest_id).await, (0, 0));
    let admin_audits: Vec<String> = sqlx::query_scalar("SELECT action FROM turnier.audit_log WHERE action IN ('signup_add_admin', 'signup_delete_admin') ORDER BY id")
        .fetch_all(&ctx.pool)
        .await
        .expect("admin audits");
    assert_eq!(
        admin_audits,
        vec![
            "signup_add_admin",
            "signup_add_admin",
            "signup_delete_admin"
        ]
    );
}

async fn seed_roster_member(pool: &Pool, tournament_id: i64, team_id: i64, discord_id: i64) {
    sqlx::query(
        r#"INSERT INTO turnier."team_members"
         (team_id, discord_id, discord_name, steam_id, rank, rank_score, role, joined_at)
         VALUES ($1, $2, $3, NULL, NULL, 0, 'member', now())"#,
    )
    .bind(team_id)
    .bind(discord_id)
    .bind(format!("Kader {discord_id}"))
    .execute(pool)
    .await
    .expect("roster member");
    sqlx::query(
        "INSERT INTO turnier.tournament_signups (tournament_id, discord_id, discord_name, rank_score, team_id, signed_up_at) VALUES ($1, $2, $3, 0, $4, now())",
    )
    .bind(tournament_id)
    .bind(discord_id)
    .bind(format!("Kader {discord_id}"))
    .bind(team_id)
    .execute(pool)
    .await
    .expect("roster signup");
}

async fn checkin_one(pool: &Pool, tournament_id: i64, discord_id: i64) {
    sqlx::query("INSERT INTO turnier.tournament_checkins (tournament_id, discord_id, checked_in_at) VALUES ($1, $2, now())")
        .bind(tournament_id)
        .bind(discord_id)
        .execute(pool)
        .await
        .expect("checkin");
}

async fn roster_size(pool: &Pool, team_id: i64) -> i64 {
    sqlx::query_scalar("SELECT count(*) FROM turnier.team_members WHERE team_id = $1")
        .bind(team_id)
        .fetch_one(pool)
        .await
        .expect("roster size")
}

#[tokio::test]
async fn team_tournament_start_keeps_rosters_unless_fill_is_chosen() {
    let ctx = setup().await;
    let admin = session(&ctx.pool, ADMIN_ID, "Admin", &["admin-role", "mod-role"]).await;
    let tournament = seed_tournament(&ctx.pool, "Team Cup", "checkin", 3).await;
    let base = 910000000000030000_i64;
    let mut teams = Vec::new();
    for (index, (roster, checked_in)) in [(3_i64, 2_i64), (2, 2), (1, 0)].into_iter().enumerate() {
        let team_id: i64 = sqlx::query_scalar(
            "INSERT INTO turnier.teams (tournament_id, name, name_key, captain_discord_id, created_at, recruitment_status) VALUES ($1, $2, $3, $4, now(), 'open') RETURNING id",
        )
        .bind(tournament)
        .bind(format!("Kader {index}"))
        .bind(format!("kader {index}"))
        .bind(base + index as i64 * 10)
        .fetch_one(&ctx.pool)
        .await
        .expect("team");
        for member in 0..roster {
            let discord_id = base + index as i64 * 10 + member;
            seed_roster_member(&ctx.pool, tournament, team_id, discord_id).await;
            if member < checked_in {
                checkin_one(&ctx.pool, tournament, discord_id).await;
            }
        }
        teams.push(team_id);
    }
    for solo in 0..5_i64 {
        let discord_id = base + 100 + solo;
        sqlx::query("INSERT INTO turnier.tournament_signups (tournament_id, discord_id, discord_name, rank_score, signed_up_at) VALUES ($1, $2, $3, 0, now())")
            .bind(tournament)
            .bind(discord_id)
            .bind(format!("Solo {solo}"))
            .execute(&ctx.pool)
            .await
            .expect("solo");
        if solo < 4 {
            checkin_one(&ctx.pool, tournament, discord_id).await;
        }
    }
    let path = format!("/api/admin/tournaments/{tournament}/finalize-checkin");

    let (status, preview) =
        send_json(&ctx.app, Some(&admin), Method::POST, &path, Some(json!({}))).await;
    assert_eq!(status, StatusCode::OK, "{preview}");
    assert_eq!(preview["auto_team_formation"], json!(false));
    assert_eq!(preview["can_fill_from_solos"], json!(true));
    assert_eq!(preview["added_players"], json!([]));
    assert_eq!(preview["created_teams"], json!([]));
    assert_eq!(preview["removed_players"], json!([]));
    assert_eq!(preview["deleted_team_ids"], json!([]));
    assert_eq!(preview["final_team_count"], json!(3));
    let warnings: Vec<(i64, i64)> = preview["warnings"]
        .as_array()
        .expect("warnings")
        .iter()
        .map(|w| {
            (
                w["team_id"].as_i64().unwrap_or(0),
                w["current"].as_i64().unwrap_or(-1),
            )
        })
        .collect();
    assert_eq!(warnings, vec![(teams[0], 2), (teams[1], 2), (teams[2], 0)]);
    let plans = preview["team_plans"].as_array().expect("team plans");
    assert_eq!(plans.len(), 3);
    assert!(plans.iter().all(|p| p["outcome"] == "incomplete"));
    assert_eq!(plans[0]["roster"].as_array().map(Vec::len), Some(3));
    assert!(plans[0]["roster"]
        .as_array()
        .expect("roster")
        .iter()
        .all(|m| m["change"] == "stays"));
    assert_eq!(plans[0]["roster"][2]["checked_in"], json!(false));
    let solos = preview["solo_plans"].as_array().expect("solo plans");
    assert_eq!(solos.len(), 5);
    assert!(solos.iter().all(|p| p["outcome"] == "stays_solo"));
    assert_eq!(solos.iter().filter(|p| p["checked_in"] == true).count(), 4);

    let (status, fill) = send_json(
        &ctx.app,
        Some(&admin),
        Method::POST,
        &path,
        Some(json!({"fill_from_solos": true})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{fill}");
    assert_eq!(fill["auto_team_formation"], json!(true));
    assert_ne!(fill["snapshot_token"], preview["snapshot_token"]);
    assert_eq!(fill["removed_players"].as_array().map(Vec::len), Some(2));
    assert!(fill["solo_plans"]
        .as_array()
        .expect("fill solo plans")
        .iter()
        .any(|p| p["outcome"] == "joins_team"));

    let (status, mismatch) = send_json(
        &ctx.app,
        Some(&admin),
        Method::POST,
        &format!("{path}?confirm=true"),
        Some(json!({
            "fill_from_solos": true,
            "snapshot_token": preview["snapshot_token"],
            "allowed_team_ids": teams,
        })),
    )
    .await;
    assert_ne!(status, StatusCode::OK, "{mismatch}");

    let (status, started) = send_json(
        &ctx.app,
        Some(&admin),
        Method::POST,
        &format!("{path}?confirm=true"),
        Some(json!({
            "snapshot_token": preview["snapshot_token"],
            "allowed_team_ids": teams,
        })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{started}");
    for (team_id, expected) in teams.iter().zip([3_i64, 2, 1]) {
        assert_eq!(roster_size(&ctx.pool, *team_id).await, expected);
    }
    let team_count: i64 =
        sqlx::query_scalar("SELECT count(*) FROM turnier.teams WHERE tournament_id = $1")
            .bind(tournament)
            .fetch_one(&ctx.pool)
            .await
            .expect("team count");
    assert_eq!(team_count, 3);
    let unassigned: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM turnier.tournament_signups WHERE tournament_id = $1 AND team_id IS NULL",
    )
    .bind(tournament)
    .fetch_one(&ctx.pool)
    .await
    .expect("unassigned");
    assert_eq!(unassigned, 5);
}

async fn seed_member(pool: &Pool, team_id: i64, discord_id: &str) {
    sqlx::query(
        r#"INSERT INTO turnier."team_members"
         (team_id, discord_id, discord_name, steam_id, rank, rank_score, role, joined_at)
         VALUES ($1, $2, $3, NULL, NULL, 0, 'member', now())"#,
    )
    .bind(team_id)
    .bind(id(discord_id))
    .bind(discord_id)
    .execute(pool)
    .await
    .expect("seed member");
}

async fn bench_ids(pool: &Pool, team_id: i64) -> Vec<String> {
    sqlx::query_scalar::<_, i64>(
        "SELECT discord_id FROM turnier.team_members WHERE team_id = $1 AND is_bench ORDER BY discord_id",
    )
    .bind(team_id)
    .fetch_all(pool)
    .await
    .expect("bench ids")
    .into_iter()
    .map(|value| value.to_string())
    .collect()
}

#[tokio::test]
async fn bench_conversion_swap_and_captain_change_on_a_full_team() {
    let ctx = setup().await;
    let admin_token = session(&ctx.pool, ADMIN_ID, "Admin", &["admin-role", "mod-role"]).await;
    let captain_token = session(&ctx.pool, CAPTAIN_ID, "Captain", &[]).await;
    let tournament_id = seed_tournament(&ctx.pool, "Bank", "registration", 3).await;
    let team_id = seed_team(&ctx.pool, tournament_id, "Bankteam", CAPTAIN_ID).await;
    seed_member(&ctx.pool, team_id, PLAYER_ID).await;
    seed_member(&ctx.pool, team_id, INVITED_ID).await;
    let admin_base = format!("/api/admin/tournaments/{tournament_id}");

    let (status, body) = send_json(
        &ctx.app,
        Some(&admin_token),
        Method::PUT,
        &admin_base,
        Some(json!({ "team_size": 2, "bench_slots": 1 })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");

    let lineup =
        |discord_id: &str| format!("{admin_base}/teams/{team_id}/members/{discord_id}/lineup");
    let (status, body) = send_json(
        &ctx.app,
        Some(&admin_token),
        Method::PATCH,
        &lineup(INVITED_ID),
        Some(json!({ "is_bench": true })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(
        bench_ids(&ctx.pool, team_id).await,
        vec![INVITED_ID.to_string()]
    );

    let (status, _) = send_json(
        &ctx.app,
        Some(&admin_token),
        Method::PATCH,
        &lineup(INVITED_ID),
        Some(json!({ "is_bench": false })),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    let (status, body) = send_json(
        &ctx.app,
        Some(&admin_token),
        Method::PATCH,
        &lineup(INVITED_ID),
        Some(json!({ "is_bench": false, "swap_discord_id": PLAYER_ID })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(
        bench_ids(&ctx.pool, team_id).await,
        vec![PLAYER_ID.to_string()]
    );

    let (status, _) = send_json(
        &ctx.app,
        Some(&admin_token),
        Method::PATCH,
        &lineup(PLAYER_ID),
        Some(json!({ "is_bench": false, "swap_discord_id": CAPTAIN_ID })),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    let member_row = |discord_id: &str| {
        let pool = ctx.pool.clone();
        let discord_id = id(discord_id);
        async move {
            sqlx::query_scalar::<_, i64>(
                "SELECT id FROM turnier.team_members WHERE team_id = $1 AND discord_id = $2",
            )
            .bind(team_id)
            .bind(discord_id)
            .fetch_one(&pool)
            .await
            .expect("member row")
        }
    };
    let (status, body) = send_json(
        &ctx.app,
        Some(&captain_token),
        Method::PATCH,
        &format!("/api/tournaments/{tournament_id}/teams/{team_id}/lineup"),
        Some(json!({
            "member_id": member_row(PLAYER_ID).await,
            "is_bench": false,
            "swap_member_id": member_row(INVITED_ID).await,
        })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(
        bench_ids(&ctx.pool, team_id).await,
        vec![INVITED_ID.to_string()]
    );

    let (status, body) = send_json(
        &ctx.app,
        Some(&admin_token),
        Method::PUT,
        &format!("{admin_base}/teams/{team_id}/captain"),
        Some(json!({ "discord_id": INVITED_ID })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(
        bench_ids(&ctx.pool, team_id).await,
        vec![CAPTAIN_ID.to_string()]
    );
    let captain: i64 =
        sqlx::query_scalar("SELECT captain_discord_id FROM turnier.teams WHERE id = $1")
            .bind(team_id)
            .fetch_one(&ctx.pool)
            .await
            .expect("captain");
    assert_eq!(captain, id(INVITED_ID));
}

#[tokio::test]
async fn bench_captain_is_installed_on_a_captainless_full_team() {
    let ctx = setup().await;
    let admin_token = session(&ctx.pool, ADMIN_ID, "Admin", &["admin-role", "mod-role"]).await;
    let tournament_id = seed_tournament(&ctx.pool, "Ohne Captain", "registration", 3).await;
    let team_id = seed_team(&ctx.pool, tournament_id, "Kopflos", CAPTAIN_ID).await;
    seed_member(&ctx.pool, team_id, PLAYER_ID).await;
    seed_member(&ctx.pool, team_id, INVITED_ID).await;
    let admin_base = format!("/api/admin/tournaments/{tournament_id}");

    let (status, body) = send_json(
        &ctx.app,
        Some(&admin_token),
        Method::PUT,
        &admin_base,
        Some(json!({ "team_size": 2, "bench_slots": 1 })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    sqlx::query("UPDATE turnier.teams SET captain_discord_id = 0 WHERE id = $1")
        .bind(team_id)
        .execute(&ctx.pool)
        .await
        .expect("clear captain");
    sqlx::query(
        "UPDATE turnier.team_members SET role = 'member', is_bench = (discord_id = $2) WHERE team_id = $1",
    )
    .bind(team_id)
    .bind(id(INVITED_ID))
    .execute(&ctx.pool)
    .await
    .expect("captainless lineup");
    sqlx::query(
        "INSERT INTO turnier.tournament_checkins (tournament_id, discord_id, checked_in_at) VALUES ($1, $2, now())",
    )
    .bind(tournament_id)
    .bind(id(INVITED_ID))
    .execute(&ctx.pool)
    .await
    .expect("bench check-in");

    let (status, body) = send_json(
        &ctx.app,
        Some(&admin_token),
        Method::PUT,
        &format!("{admin_base}/teams/{team_id}/captain"),
        Some(json!({ "discord_id": INVITED_ID })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(
        bench_ids(&ctx.pool, team_id).await,
        vec![PLAYER_ID.to_string()]
    );
    let captain: i64 =
        sqlx::query_scalar("SELECT captain_discord_id FROM turnier.teams WHERE id = $1")
            .bind(team_id)
            .fetch_one(&ctx.pool)
            .await
            .expect("captain");
    assert_eq!(captain, id(INVITED_ID));
}

#[tokio::test]
async fn open_checkin_needs_a_team_or_enough_solos_for_one() {
    let ctx = setup().await;
    let token = session(&ctx.pool, ADMIN_ID, "Admin", &["admin-role", "mod-role"]).await;
    let open = |tournament_id: i64| {
        let app = ctx.app.clone();
        let token = token.clone();
        async move {
            send_json(
                &app,
                Some(&token),
                Method::POST,
                &format!("/api/admin/tournaments/{tournament_id}/open-checkin"),
                None,
            )
            .await
        }
    };
    let empty_cup = seed_tournament(&ctx.pool, "Teamcup ohne Anmeldung", "registration", 6).await;
    assert_eq!(open(empty_cup).await.0, StatusCode::BAD_REQUEST);

    let short_cup =
        seed_tournament(&ctx.pool, "Teamcup mit zu wenig Solos", "registration", 6).await;
    for player in 0..5_i64 {
        sqlx::query(
            "INSERT INTO turnier.tournament_signups (tournament_id, discord_id, discord_name, rank_score, signed_up_at) \
             VALUES ($1, $2, 'Solo', 0, now())",
        )
        .bind(short_cup)
        .bind(910000000000030000 + player)
        .execute(&ctx.pool)
        .await
        .expect("solo signup");
    }
    assert_eq!(open(short_cup).await.0, StatusCode::BAD_REQUEST);

    let solo_cup = seed_tournament(&ctx.pool, "Teamcup nur mit Solos", "registration", 6).await;
    seed_balance_signups(&ctx.pool, solo_cup).await;
    let (opened, body) = open(solo_cup).await;
    assert_eq!(opened, StatusCode::OK, "{body}");

    let solo_empty = seed_tournament(&ctx.pool, "PUG ohne Anmeldung", "registration", 6).await;
    sqlx::query("UPDATE turnier.tournaments SET invite_mode = 'solo_only' WHERE id = $1")
        .bind(solo_empty)
        .execute(&ctx.pool)
        .await
        .expect("solo only");
    assert_eq!(open(solo_empty).await.0, StatusCode::BAD_REQUEST);

    let pug = seed_tournament(&ctx.pool, "PUG mit Anmeldungen", "registration", 6).await;
    sqlx::query("UPDATE turnier.tournaments SET invite_mode = 'solo_only' WHERE id = $1")
        .bind(pug)
        .execute(&ctx.pool)
        .await
        .expect("solo only");
    seed_balance_signups(&ctx.pool, pug).await;
    let (opened, body) = open(pug).await;
    assert_eq!(opened, StatusCode::OK, "{body}");
    let status: String = sqlx::query_scalar("SELECT status FROM turnier.tournaments WHERE id = $1")
        .bind(pug)
        .fetch_one(&ctx.pool)
        .await
        .expect("status");
    assert_eq!(status, "checkin");

    let duel = seed_tournament(&ctx.pool, "1v1 ohne Teams", "registration", 1).await;
    sqlx::query("UPDATE turnier.tournaments SET invite_mode = 'solo_only' WHERE id = $1")
        .bind(duel)
        .execute(&ctx.pool)
        .await
        .expect("solo only");
    seed_balance_signups(&ctx.pool, duel).await;
    let (opened, body) = open(duel).await;
    assert_eq!(opened, StatusCode::OK, "{body}");
    let unassigned: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM turnier.tournament_signups WHERE tournament_id = $1 AND team_id IS NULL",
    )
    .bind(duel)
    .fetch_one(&ctx.pool)
    .await
    .expect("unassigned");
    assert_eq!(unassigned, 0);
    let teams: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM turnier.teams WHERE tournament_id = $1")
            .bind(duel)
            .fetch_one(&ctx.pool)
            .await
            .expect("teams");
    let signups: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM turnier.tournament_signups WHERE tournament_id = $1",
    )
    .bind(duel)
    .fetch_one(&ctx.pool)
    .await
    .expect("signups");
    assert!(signups > 0);
    assert_eq!(teams, signups);
    let (member_scores, cached_scores): (i64, i64) = sqlx::query_as(
        "SELECT (SELECT COALESCE(SUM(tm.rank_score), 0)::bigint FROM turnier.team_members tm \
                 JOIN turnier.teams t ON t.id = tm.team_id WHERE t.tournament_id = $1), \
                (SELECT COALESCE(SUM(rc.rank_score), 0)::bigint FROM turnier.rank_cache rc \
                 JOIN turnier.tournament_signups s ON s.discord_id = rc.discord_id \
                 WHERE s.tournament_id = $1)",
    )
    .bind(duel)
    .fetch_one(&ctx.pool)
    .await
    .expect("rank scores");
    assert!(cached_scores > 0);
    assert_eq!(member_scores, cached_scores);

    let empty_duel = seed_tournament(&ctx.pool, "1v1 ohne Anmeldung", "registration", 1).await;
    sqlx::query("UPDATE turnier.tournaments SET invite_mode = 'solo_only' WHERE id = $1")
        .bind(empty_duel)
        .execute(&ctx.pool)
        .await
        .expect("solo only");
    assert_eq!(open(empty_duel).await.0, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn finish_waits_for_open_bracket_matches() {
    let ctx = setup().await;
    let token = session(&ctx.pool, ADMIN_ID, "Admin", &["admin-role", "mod-role"]).await;
    let tournament_id = seed_tournament(&ctx.pool, "Offenes Bracket", "bracket", 1).await;
    let left = seed_team(&ctx.pool, tournament_id, "Links", CAPTAIN_ID).await;
    let right = seed_team(&ctx.pool, tournament_id, "Rechts", PLAYER_ID).await;
    let match_id = seed_bracket_match(&ctx.pool, tournament_id, left, right).await;
    let uri = format!("/api/admin/tournaments/{tournament_id}");

    let (advance, body) = send_json(
        &ctx.app,
        Some(&token),
        Method::POST,
        &format!("{uri}/advance"),
        None,
    )
    .await;
    assert_eq!(advance, StatusCode::BAD_REQUEST, "{body}");
    assert!(body.to_string().contains("Offen: 1"), "{body}");
    let (patched, body) = send_json(
        &ctx.app,
        Some(&token),
        Method::PUT,
        &uri,
        Some(json!({ "status": "completed" })),
    )
    .await;
    assert_eq!(patched, StatusCode::BAD_REQUEST, "{body}");
    assert!(body.to_string().contains("Phasen-Aktionen"), "{body}");

    sqlx::query(
        "UPDATE turnier.bracket_matches SET status = 'completed', winner_id = $2 WHERE id = $1",
    )
    .bind(match_id)
    .bind(left)
    .execute(&ctx.pool)
    .await
    .expect("finish match");
    sqlx::query("UPDATE turnier.tournaments SET exclude_from_leaderboard = true WHERE id = $1")
        .bind(tournament_id)
        .execute(&ctx.pool)
        .await
        .expect("skip leaderboard");
    let (advance, body) = send_json(
        &ctx.app,
        Some(&token),
        Method::POST,
        &format!("{uri}/advance"),
        None,
    )
    .await;
    assert_eq!(advance, StatusCode::OK, "{body}");
    let status: String = sqlx::query_scalar("SELECT status FROM turnier.tournaments WHERE id = $1")
        .bind(tournament_id)
        .fetch_one(&ctx.pool)
        .await
        .expect("status");
    assert_eq!(status, "completed");
}

#[tokio::test]
async fn registration_end_before_start_is_rejected() {
    let ctx = setup().await;
    let token = session(&ctx.pool, ADMIN_ID, "Admin", &["admin-role", "mod-role"]).await;
    let tournament_id = seed_tournament(&ctx.pool, "Zeitfenster", "draft", 6).await;
    let uri = format!("/api/admin/tournaments/{tournament_id}");

    let (inverted, body) = send_json(
        &ctx.app,
        Some(&token),
        Method::PUT,
        &uri,
        Some(json!({ "registration_end": "2000-01-01T00:00:00Z" })),
    )
    .await;
    assert_eq!(inverted, StatusCode::BAD_REQUEST, "{body}");
    assert!(body.to_string().contains("Anmeldestart"), "{body}");

    let (valid, body) = send_json(
        &ctx.app,
        Some(&token),
        Method::PUT,
        &uri,
        Some(json!({
            "registration_start": "2030-01-01T10:00:00Z",
            "registration_end": "2030-01-02T10:00:00Z"
        })),
    )
    .await;
    assert_eq!(valid, StatusCode::OK, "{body}");

    let (created, body) = send_json(
        &ctx.app,
        Some(&token),
        Method::POST,
        "/api/admin/tournaments",
        Some(json!({
            "name": "Verdrehtes Fenster",
            "registration_start": "2030-01-02T10:00:00Z",
            "registration_end": "2030-01-01T10:00:00Z"
        })),
    )
    .await;
    assert_eq!(created, StatusCode::BAD_REQUEST, "{body}");
    assert!(body.to_string().contains("Anmeldestart"), "{body}");
}

#[tokio::test]
async fn generic_update_never_changes_the_phase() {
    let ctx = setup().await;
    let token = session(&ctx.pool, ADMIN_ID, "Admin", &["admin-role", "mod-role"]).await;
    let tournament_id = seed_tournament(&ctx.pool, "Gruppenphase", "group_phase", 1).await;
    seed_team(&ctx.pool, tournament_id, "Links", CAPTAIN_ID).await;
    seed_team(&ctx.pool, tournament_id, "Rechts", PLAYER_ID).await;
    let uri = format!("/api/admin/tournaments/{tournament_id}");

    for status in ["bracket", "completed", "archived", "draft"] {
        let (patched, body) = send_json(
            &ctx.app,
            Some(&token),
            Method::PUT,
            &uri,
            Some(json!({ "status": status })),
        )
        .await;
        assert_eq!(patched, StatusCode::BAD_REQUEST, "{status}: {body}");
        assert!(body.to_string().contains("Phasen-Aktionen"), "{body}");
    }
    let (same, body) = send_json(
        &ctx.app,
        Some(&token),
        Method::PUT,
        &uri,
        Some(json!({ "status": "group_phase", "description": "unverändert" })),
    )
    .await;
    assert_eq!(same, StatusCode::OK, "{body}");

    let (status, bracket_matches): (String, i64) = sqlx::query_as(
        "SELECT status, (SELECT COUNT(*) FROM turnier.bracket_matches WHERE tournament_id = $1) \
         FROM turnier.tournaments WHERE id = $1",
    )
    .bind(tournament_id)
    .fetch_one(&ctx.pool)
    .await
    .expect("state");
    assert_eq!((status.as_str(), bracket_matches), ("group_phase", 0));
}

struct DiscordDownResolver;

#[async_trait::async_trait]
impl turnier_steam::RankResolver for DiscordDownResolver {
    async fn rank_profile(
        &self,
        _discord_id: &str,
    ) -> turnier_steam::SteamResult<Option<turnier_core::RankProfile>> {
        Err(turnier_steam::SteamError::DiscordHttp("down".into()))
    }

    async fn fresh_rank_profile(
        &self,
        _discord_id: &str,
    ) -> turnier_steam::SteamResult<Option<turnier_core::RankProfile>> {
        Err(turnier_steam::SteamError::DiscordHttp("down".into()))
    }

    async fn rank_profiles(
        &self,
        _discord_ids: &[String],
    ) -> turnier_steam::SteamResult<std::collections::HashMap<String, turnier_core::RankProfile>>
    {
        Err(turnier_steam::SteamError::DiscordHttp("down".into()))
    }

    async fn cached_rank_profiles(
        &self,
        _discord_ids: &[String],
    ) -> turnier_steam::SteamResult<std::collections::HashMap<String, turnier_core::RankProfile>>
    {
        Err(turnier_steam::SteamError::DiscordHttp("down".into()))
    }
}

#[tokio::test]
async fn duel_checkin_opens_while_rank_lookup_is_down() {
    let ctx = setup().await;
    let mut state = AppState::build(
        ctx.pool.clone(),
        Arc::new(Config {
            discord_admin_role_ids: "admin-role".to_string(),
            discord_mod_role_ids: "mod-role".to_string(),
            backend_allowed_hosts: "localhost".to_string(),
            ..Config::default()
        }),
    )
    .await
    .expect("state build");
    state.rank_resolver = Arc::new(DiscordDownResolver);
    let app = build_router(state);
    let token = session(&ctx.pool, ADMIN_ID, "Admin", &["admin-role", "mod-role"]).await;
    let duel = seed_tournament(&ctx.pool, "1v1 bei Discord-Ausfall", "registration", 1).await;
    sqlx::query("UPDATE turnier.tournaments SET invite_mode = 'solo_only' WHERE id = $1")
        .bind(duel)
        .execute(&ctx.pool)
        .await
        .expect("solo only");
    seed_balance_signups(&ctx.pool, duel).await;

    let (opened, body) = send_json(
        &app,
        Some(&token),
        Method::POST,
        &format!("/api/admin/tournaments/{duel}/open-checkin"),
        None,
    )
    .await;
    assert_eq!(opened, StatusCode::OK, "{body}");
    let unassigned: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM turnier.tournament_signups WHERE tournament_id = $1 AND team_id IS NULL",
    )
    .bind(duel)
    .fetch_one(&ctx.pool)
    .await
    .expect("unassigned");
    assert_eq!(unassigned, 0);
}

#[tokio::test]
async fn discord_session_renews_cookie_but_guest_does_not() {
    let ctx = setup().await;
    let token = session(&ctx.pool, PLAYER_ID, "Player", &[]).await;
    let admin = session(&ctx.pool, ADMIN_ID, "Admin", &["admin-role"]).await;
    let guest = turnier_auth::create_guest_session(&ctx.pool, -9876, "Guest", 7)
        .await
        .unwrap();
    for (token, renewal) in [(&token, true), (&guest, false), (&admin, false)] {
        let before: chrono::DateTime<chrono::Utc> = sqlx::query_scalar(
            "UPDATE turnier.sessions SET expires_at = now() + interval '2 days' WHERE token = $1 RETURNING expires_at",
        ).bind(turnier_db::bearer::lookup(token)).fetch_one(&ctx.pool).await.unwrap();
        for expected_cookie in [renewal, false] {
            let response = ctx
                .app
                .clone()
                .oneshot(
                    Request::builder()
                        .uri("/api/me")
                        .header(HOST, "localhost")
                        .header("cookie", format!("session_token={token}"))
                        .extension(peer())
                        .body(Body::empty())
                        .unwrap(),
                )
                .await
                .unwrap();
            assert_eq!(response.status(), StatusCode::OK);
            let cookie = response.headers().get("set-cookie");
            assert_eq!(cookie.is_some(), expected_cookie);
            if let Some(cookie) = cookie {
                let cookie = cookie.to_str().unwrap();
                assert!(cookie.contains("HttpOnly"));
                let age: i64 = cookie
                    .split("Max-Age=")
                    .nth(1)
                    .unwrap()
                    .split(';')
                    .next()
                    .unwrap()
                    .parse()
                    .unwrap();
                assert!((604_790..=604_800).contains(&age));
            }
        }
        let after: chrono::DateTime<chrono::Utc> =
            sqlx::query_scalar("SELECT expires_at FROM turnier.sessions WHERE token = $1")
                .bind(turnier_db::bearer::lookup(token))
                .fetch_one(&ctx.pool)
                .await
                .unwrap();
        if renewal {
            assert!(after > before + chrono::Duration::days(4));
        } else {
            assert_eq!(before, after);
        }
    }
    sqlx::query(
        "UPDATE turnier.sessions SET expires_at = now() - interval '1 second' WHERE token = $1",
    )
    .bind(turnier_db::bearer::lookup(&token))
    .execute(&ctx.pool)
    .await
    .unwrap();
    assert_eq!(
        send_json(&ctx.app, Some(&token), Method::GET, "/api/me", None)
            .await
            .0,
        StatusCode::UNAUTHORIZED
    );
}

#[tokio::test]
async fn signup_guards_cover_rank_link_guest_and_admin_override() {
    let ctx = setup().await;
    let admin = session(&ctx.pool, ADMIN_ID, "Admin", &["admin-role"]).await;
    let player = session(&ctx.pool, PLAYER_ID, "Player", &[]).await;
    seed_consent(&ctx.pool, PLAYER_ID).await;
    let tournament = seed_tournament(&ctx.pool, "Guard Cup", "registration", 4).await;
    let team = seed_team(&ctx.pool, tournament, "Team", CAPTAIN_ID).await;
    let application_team = seed_team(&ctx.pool, tournament, "Application team", LEADER_ID).await;
    sqlx::query("UPDATE turnier.teams SET recruitment_status='application' WHERE id=$1")
        .bind(application_team)
        .execute(&ctx.pool)
        .await
        .expect("application recruitment");
    let signup = format!("/api/tournaments/{tournament}/signup");
    let edit = format!("/api/admin/tournaments/{tournament}");
    for rank in [0, 12] {
        let (status, response) = send_json(
            &ctx.app,
            Some(&admin),
            Method::PUT,
            &edit,
            Some(json!({"min_rank": rank})),
        )
        .await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
        assert_eq!(
            response["detail"],
            "Ungültiger Mindestrang (erlaubt: 1 bis 11)"
        );
        let (status, _) = send_json(
            &ctx.app,
            Some(&admin),
            Method::POST,
            "/api/admin/tournaments",
            Some(json!({"name":"Invalid", "min_rank": rank, "is_test": true})),
        )
        .await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
    }
    let (status, updated) = send_json(
        &ctx.app,
        Some(&admin),
        Method::PUT,
        &edit,
        Some(json!({"require_steam_link": true, "min_rank": 6})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{updated}");
    assert_eq!(updated["min_rank"], 6);
    assert_eq!(updated["require_steam_link"], true);
    sqlx::query("UPDATE turnier.tournaments SET is_test = false WHERE id = $1")
        .bind(tournament)
        .execute(&ctx.pool)
        .await
        .expect("public detail fixture");
    let (status, detail) = send_json(
        &ctx.app,
        None,
        Method::GET,
        &format!("/api/tournaments/{tournament}"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(detail["min_rank"], 6);
    assert_eq!(detail["require_steam_link"], true);

    sqlx::query("UPDATE turnier.tournaments SET is_test = true WHERE id = $1")
        .bind(tournament)
        .execute(&ctx.pool)
        .await
        .expect("restore test mode");
    let guest = turnier_auth::create_guest_session(&ctx.pool, -12345, "Guest", 1)
        .await
        .expect("guest session");
    seed_consent(&ctx.pool, "-12345").await;
    let (status, response) = send_json(&ctx.app, Some(&guest), Method::POST, &signup, None).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(
        response["detail"],
        "Für dieses Turnier ist ein Discord-Login mit verknüpftem Steam-Konto erforderlich."
    );

    for (uri, body) in [
        (signup.clone(), None),
        (
            format!("/api/tournaments/{tournament}/teams"),
            Some(json!({"name":"New team"})),
        ),
        (
            format!("/api/tournaments/{tournament}/teams/{team}/join"),
            None,
        ),
        (
            format!("/api/tournaments/{tournament}/teams/{application_team}/apply"),
            None,
        ),
    ] {
        let (status, response) = send_json(&ctx.app, Some(&player), Method::POST, &uri, body).await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{uri}: {response}");
        assert_eq!(
            response["detail"],
            "Für dieses Turnier muss dein Steam-Konto mit Discord verknüpft und bestätigt sein."
        );
    }
    sqlx::query("INSERT INTO core.users (discord_id) VALUES ($1) ON CONFLICT DO NOTHING")
        .bind(id(PLAYER_ID))
        .execute(&ctx.pool)
        .await
        .expect("core user fixture");
    sqlx::query("INSERT INTO core.steam_links (discord_id, steam_id, verified, primary_account, updated_at) VALUES ($1, '76561198000000001', false, true, now())")
        .bind(id(PLAYER_ID)).execute(&ctx.pool).await.expect("unverified link");
    assert_eq!(
        send_json(&ctx.app, Some(&player), Method::POST, &signup, None)
            .await
            .0,
        StatusCode::FORBIDDEN
    );
    sqlx::query("UPDATE core.steam_links SET verified = true WHERE discord_id = $1")
        .bind(id(PLAYER_ID))
        .execute(&ctx.pool)
        .await
        .expect("verify link");
    let (status, response) = send_json(&ctx.app, Some(&player), Method::POST, &signup, None).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(response["detail"], "Dein Deadlock-Rang konnte nicht ermittelt werden. Für dieses Turnier ist mindestens der Rang Emissary erforderlich.");
    for (rank, expected) in [
        (5, StatusCode::FORBIDDEN),
        (6, StatusCode::CREATED),
        (7, StatusCode::CREATED),
    ] {
        sqlx::query("UPDATE core.steam_links SET deadlock_rank = $2 WHERE discord_id = $1")
            .bind(id(PLAYER_ID))
            .bind(rank)
            .execute(&ctx.pool)
            .await
            .expect("set tier");
        let (status, response) =
            send_json(&ctx.app, Some(&player), Method::POST, &signup, None).await;
        assert_eq!(status, expected, "{response}");
        if status == StatusCode::CREATED {
            assert_eq!(
                send_json(&ctx.app, Some(&player), Method::DELETE, &signup, None)
                    .await
                    .0,
                StatusCode::OK
            );
        } else {
            assert_eq!(response["detail"], "Dein aktueller Rang (Ritualist) liegt unter dem erforderlichen Mindestrang (Emissary).");
        }
    }
    sqlx::query("INSERT INTO core.steam_links (discord_id, steam_id, verified, primary_account, updated_at, deadlock_rank) VALUES ($1, '76561198000000002', true, false, now(), 11)")
        .bind(id(PLAYER_ID)).execute(&ctx.pool).await.expect("secondary link");
    sqlx::query(
        "UPDATE core.steam_links SET deadlock_rank = 5 WHERE discord_id = $1 AND primary_account",
    )
    .bind(id(PLAYER_ID))
    .execute(&ctx.pool)
    .await
    .expect("primary below threshold");
    assert_eq!(
        send_json(&ctx.app, Some(&player), Method::POST, &signup, None)
            .await
            .0,
        StatusCode::FORBIDDEN
    );
    sqlx::query("UPDATE core.steam_links SET deadlock_rank = NULL WHERE discord_id = $1 AND primary_account")
        .bind(id(PLAYER_ID)).execute(&ctx.pool).await.expect("missing primary tier");
    sqlx::query("INSERT INTO turnier.rank_cache (discord_id, source, rank, rank_tier, rank_score, cached_at) VALUES ($1, 'test', 'Emissary', 6, 39, now()) ON CONFLICT (discord_id) DO UPDATE SET rank_tier=6, cached_at=now()")
        .bind(id(PLAYER_ID)).execute(&ctx.pool).await.expect("cached rank");
    assert_eq!(
        send_json(&ctx.app, Some(&player), Method::POST, &signup, None)
            .await
            .0,
        StatusCode::CREATED
    );
    assert_eq!(
        send_json(&ctx.app, Some(&player), Method::DELETE, &signup, None)
            .await
            .0,
        StatusCode::OK
    );
    let (status, response) = send_json(
        &ctx.app,
        Some(&admin),
        Method::POST,
        &format!("/api/admin/tournaments/{tournament}/signups"),
        Some(json!({"name":"Admin guest"})),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{response}");
    let admin_signup = response["id"].as_i64().expect("admin signup id");
    let (status, assigned) = send_json(
        &ctx.app,
        Some(&admin),
        Method::POST,
        &format!("/api/admin/tournaments/{tournament}/teams/{team}/signups/assign"),
        Some(json!({"signup_id":admin_signup})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{assigned}");

    let other_team = seed_team(&ctx.pool, tournament, "Other team", HELPER_ID).await;
    let (status, moved) = send_json(
        &ctx.app,
        Some(&admin),
        Method::POST,
        &format!("/api/admin/tournaments/{tournament}/teams/{other_team}/members/move"),
        Some(json!({"from_team_id":team,"discord_id": response["discord_id"]})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{moved}");

    let (status, rank_only) = send_json(
        &ctx.app,
        Some(&admin),
        Method::PUT,
        &edit,
        Some(json!({"require_steam_link":false})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{rank_only}");
    assert_eq!(rank_only["min_rank"], 6);
    sqlx::query("DELETE FROM core.steam_links WHERE discord_id=$1")
        .bind(id(PLAYER_ID))
        .execute(&ctx.pool)
        .await
        .expect("remove link fixture");
    let (status, response) = send_json(&ctx.app, Some(&guest), Method::POST, &signup, None).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(response["detail"], "Für dieses Turnier ist ein Discord-Login erforderlich, damit dein Deadlock-Rang geprüft werden kann.");
    assert_eq!(
        send_json(&ctx.app, Some(&player), Method::POST, &signup, None)
            .await
            .0,
        StatusCode::CREATED
    );
    assert_eq!(
        send_json(&ctx.app, Some(&player), Method::DELETE, &signup, None)
            .await
            .0,
        StatusCode::OK
    );
    sqlx::query("UPDATE turnier.rank_cache SET cached_at = now() - ($2::bigint * interval '1 second') WHERE discord_id=$1")
        .bind(id(PLAYER_ID))
        .bind(Config::default().steam.rank_cache_seconds as i64 + 1)
        .execute(&ctx.pool)
        .await
        .expect("expire cached rank");
    let (status, response) = send_json(&ctx.app, Some(&player), Method::POST, &signup, None).await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{response}");

    let (status, link_only) = send_json(
        &ctx.app,
        Some(&admin),
        Method::PUT,
        &edit,
        Some(json!({"require_steam_link":true,"min_rank":null})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{link_only}");
    sqlx::query("DELETE FROM turnier.rank_cache WHERE discord_id=$1")
        .bind(id(PLAYER_ID))
        .execute(&ctx.pool)
        .await
        .expect("remove cached rank fixture");
    sqlx::query("INSERT INTO core.steam_links (discord_id, steam_id, verified, primary_account) VALUES ($1,'76561198000000003',true,true)")
        .bind(id(PLAYER_ID)).execute(&ctx.pool).await.expect("verified link without rank");
    assert_eq!(
        send_json(&ctx.app, Some(&player), Method::POST, &signup, None)
            .await
            .0,
        StatusCode::CREATED
    );
    assert_eq!(
        send_json(&ctx.app, Some(&player), Method::DELETE, &signup, None)
            .await
            .0,
        StatusCode::OK
    );
    let (status, updated) = send_json(
        &ctx.app,
        Some(&admin),
        Method::PUT,
        &edit,
        Some(json!({"min_rank":null,"require_steam_link":false})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{updated}");
    assert!(updated["min_rank"].is_null());
    assert_eq!(updated["require_steam_link"], false);
    let (status, created) = send_json(
        &ctx.app, Some(&admin), Method::POST, "/api/admin/tournaments",
        Some(json!({"name":"New guarded cup","require_steam_link":true,"min_rank":11,"is_test":true})),
    ).await;
    assert_eq!(status, StatusCode::CREATED, "{created}");
    assert_eq!(created["require_steam_link"], true);
    assert_eq!(created["min_rank"], 11);
}

#[tokio::test]
async fn signup_guards_do_not_disclose_applicant_requirements_after_captain_change() {
    let ctx = setup().await;
    let captain = session(&ctx.pool, CAPTAIN_ID, "Captain", &[]).await;
    let outsider = session(&ctx.pool, PLAYER_ID, "Player", &[]).await;
    let tournament = seed_tournament(&ctx.pool, "Guarded application", "registration", 4).await;
    let team = seed_team(&ctx.pool, tournament, "Team", CAPTAIN_ID).await;
    seed_member(&ctx.pool, team, PLAYER_ID).await;
    seed_signup(&ctx.pool, tournament, APPLICANT_ID, "Applicant").await;
    seed_team_edges(&ctx.pool, tournament, team).await;
    sqlx::query("UPDATE turnier.tournaments SET require_steam_link=true, min_rank=6 WHERE id=$1")
        .bind(tournament)
        .execute(&ctx.pool)
        .await
        .expect("activate guards");
    let application: i64 = sqlx::query_scalar(
        "SELECT id FROM turnier.team_applications WHERE team_id=$1 AND discord_id=$2",
    )
    .bind(team)
    .bind(id(APPLICANT_ID))
    .fetch_one(&ctx.pool)
    .await
    .expect("application");
    let uri =
        format!("/api/tournaments/{tournament}/teams/{team}/applications/{application}/accept");
    let (status, body) = send_json(&ctx.app, Some(&outsider), Method::POST, &uri, None).await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{body}");
    assert_eq!(
        body["detail"],
        "Nur Captain oder Mod dürfen diese Aktion ausführen"
    );

    let mut held = ctx.pool.begin().await.expect("held tournament transaction");
    public_helpers::lock_tournament_or_404(&mut held, tournament)
        .await
        .expect("lock tournament");
    let app = ctx.app.clone();
    let request =
        tokio::spawn(
            async move { send_json(&app, Some(&captain), Method::POST, &uri, None).await },
        );
    wait_for_unique_lock(&ctx.pool, r#"turnier."tournaments""#).await;
    sqlx::query("UPDATE turnier.teams SET captain_discord_id=$2 WHERE id=$1")
        .bind(team)
        .bind(id(PLAYER_ID))
        .execute(&mut *held)
        .await
        .expect("change captain");
    sqlx::query("UPDATE turnier.team_members SET role = CASE WHEN discord_id=$2 THEN 'captain' ELSE 'member' END WHERE team_id=$1")
        .bind(team)
        .bind(id(PLAYER_ID))
        .execute(&mut *held)
        .await
        .expect("change member roles");
    held.commit().await.expect("commit captain change");

    let (status, body) = request.await.expect("application request");
    assert_eq!(status, StatusCode::FORBIDDEN, "{body}");
    assert_eq!(
        body["detail"],
        "Nur Captain oder Mod dürfen diese Aktion ausführen"
    );
    let status: String =
        sqlx::query_scalar("SELECT status FROM turnier.team_applications WHERE id=$1")
            .bind(application)
            .fetch_one(&ctx.pool)
            .await
            .expect("application status");
    assert_eq!(status, "pending");
}

#[tokio::test]
async fn signup_guards_recheck_invitation_status_before_requirements() {
    let ctx = setup().await;
    let invited = session(&ctx.pool, INVITED_ID, "Invited", &[]).await;
    let tournament = seed_tournament(&ctx.pool, "Guarded invitation", "registration", 4).await;
    let team = seed_team(&ctx.pool, tournament, "Team", CAPTAIN_ID).await;
    seed_signup(&ctx.pool, tournament, INVITED_ID, "Invited").await;
    seed_team_edges(&ctx.pool, tournament, team).await;
    sqlx::query("UPDATE turnier.tournaments SET require_steam_link=true WHERE id=$1")
        .bind(tournament)
        .execute(&ctx.pool)
        .await
        .expect("activate guard");
    let invitation: i64 = sqlx::query_scalar(
        "SELECT id FROM turnier.team_invitations WHERE tournament_id=$1 AND discord_id=$2",
    )
    .bind(tournament)
    .bind(id(INVITED_ID))
    .fetch_one(&ctx.pool)
    .await
    .expect("invitation");
    let uri = format!("/api/tournaments/{tournament}/invitations/{invitation}/accept");
    let mut held = ctx.pool.begin().await.expect("held tournament transaction");
    public_helpers::lock_tournament_or_404(&mut held, tournament)
        .await
        .expect("lock tournament");
    let app = ctx.app.clone();
    let request =
        tokio::spawn(
            async move { send_json(&app, Some(&invited), Method::POST, &uri, None).await },
        );
    wait_for_unique_lock(&ctx.pool, r#"turnier."tournaments""#).await;
    sqlx::query("UPDATE turnier.team_invitations SET status='rejected' WHERE id=$1")
        .bind(invitation)
        .execute(&mut *held)
        .await
        .expect("reject invitation");
    held.commit().await.expect("commit invitation rejection");

    let (status, body) = request.await.expect("invitation request");
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    assert_eq!(body["detail"], "Einladung ist nicht mehr offen");
}

struct RefreshRankRoles {
    participant: String,
    role: String,
    calls: std::sync::atomic::AtomicUsize,
}

#[async_trait::async_trait]
impl turnier_steam::DiscordMemberClient for RefreshRankRoles {
    async fn member_role_ids(
        &self,
        discord_id: &str,
    ) -> turnier_steam::SteamResult<Option<Vec<String>>> {
        if discord_id != self.participant {
            return Ok(None);
        }
        self.calls.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        Ok(Some(vec![self.role.clone()]))
    }
}

#[tokio::test]
async fn signup_guards_refresh_expired_rank_on_all_entry_paths() {
    let ctx = setup().await;
    let captain = session(&ctx.pool, CAPTAIN_ID, "Captain", &[]).await;
    for path in [
        "signup",
        "create",
        "join",
        "apply",
        "accept_application",
        "accept_invitation",
        "auto_accept",
    ] {
        let participant = match path {
            "accept_application" => APPLICANT_ID,
            "accept_invitation" | "auto_accept" => INVITED_ID,
            _ => PLAYER_ID,
        };
        let player = session(&ctx.pool, participant, "Player", &[]).await;
        seed_consent(&ctx.pool, participant).await;
        let tournament = seed_tournament(&ctx.pool, path, "registration", 4).await;
        let team = seed_team(&ctx.pool, tournament, "Team", CAPTAIN_ID).await;
        sqlx::query("UPDATE turnier.tournaments SET min_rank=6 WHERE id=$1")
            .bind(tournament)
            .execute(&ctx.pool)
            .await
            .expect("rank guard");
        let signup_id = if matches!(
            path,
            "accept_application" | "accept_invitation" | "auto_accept"
        ) {
            Some(seed_signup(&ctx.pool, tournament, participant, "Player").await)
        } else {
            None
        };
        seed_team_edges(&ctx.pool, tournament, team).await;
        if path == "apply" {
            sqlx::query("UPDATE turnier.teams SET recruitment_status='application' WHERE id=$1")
                .bind(team)
                .execute(&ctx.pool)
                .await
                .expect("application recruitment");
        }
        seed_profile(&ctx.pool, participant, path == "auto_accept").await;
        let application: i64 = sqlx::query_scalar(
            "SELECT id FROM turnier.team_applications WHERE team_id=$1 AND discord_id=$2",
        )
        .bind(team)
        .bind(id(APPLICANT_ID))
        .fetch_one(&ctx.pool)
        .await
        .expect("application");
        let invitation: i64 = sqlx::query_scalar(
            "SELECT id FROM turnier.team_invitations WHERE tournament_id=$1 AND discord_id=$2",
        )
        .bind(tournament)
        .bind(id(INVITED_ID))
        .fetch_one(&ctx.pool)
        .await
        .expect("invitation");
        let mut state = build_test_state(&ctx.pool).await;
        let ttl = state.config.steam.rank_cache_seconds;
        sqlx::query("INSERT INTO turnier.rank_cache (discord_id, source, rank, rank_tier, rank_score, cached_at) VALUES ($1, 'test', 'Ritualist', 5, 32, now() - ($2::bigint * interval '1 second')) ON CONFLICT (discord_id) DO UPDATE SET rank='Ritualist', rank_tier=5, rank_score=32, cached_at=EXCLUDED.cached_at")
            .bind(id(participant))
            .bind(ttl as i64 + 1)
            .execute(&ctx.pool)
            .await
            .expect("expired rank");
        let roles = Arc::new(RefreshRankRoles {
            participant: participant.to_string(),
            role: state.config.steam.main_rank_role_ids[5].to_string(),
            calls: std::sync::atomic::AtomicUsize::new(0),
        });
        state.rank_resolver = Arc::new(
            turnier_steam::SteamRankResolver::new(
                turnier_steam::RankCache::with_ttl(ctx.pool.clone(), ttl),
                None,
                Some(roles.clone()),
            )
            .with_main_rank_roles(state.config.steam.main_rank_role_ids.clone()),
        );
        let app = build_router(state);
        let prefix = format!("/api/tournaments/{tournament}");
        let (uri, token, body, expected) = match path {
            "signup" => (
                format!("{prefix}/signup"),
                &player,
                None,
                StatusCode::CREATED,
            ),
            "create" => (
                format!("{prefix}/teams"),
                &player,
                Some(json!({"name":"New team"})),
                StatusCode::CREATED,
            ),
            "join" => (
                format!("{prefix}/teams/{team}/join"),
                &player,
                None,
                StatusCode::OK,
            ),
            "apply" => (
                format!("{prefix}/teams/{team}/apply"),
                &player,
                None,
                StatusCode::OK,
            ),
            "accept_application" => (
                format!("{prefix}/teams/{team}/applications/{application}/accept"),
                &captain,
                None,
                StatusCode::OK,
            ),
            "accept_invitation" => (
                format!("{prefix}/invitations/{invitation}/accept"),
                &player,
                None,
                StatusCode::OK,
            ),
            "auto_accept" => (
                format!(
                    "{prefix}/teams/{team}/invite-by-signup/{}",
                    signup_id.expect("signup")
                ),
                &captain,
                None,
                StatusCode::OK,
            ),
            _ => unreachable!(),
        };
        let (status, response) = send_json(&app, Some(token), Method::POST, &uri, body).await;
        assert_eq!(status, expected, "{path}: {response}");
        assert_eq!(
            roles.calls.load(std::sync::atomic::Ordering::SeqCst),
            1,
            "{path}"
        );
        let (tier, fresh): (Option<i64>, bool) = sqlx::query_as("SELECT rank_tier, cached_at > now() - ($2::bigint * interval '1 second') FROM turnier.rank_cache WHERE discord_id=$1")
            .bind(id(participant))
            .bind(ttl as i64)
            .fetch_one(&ctx.pool)
            .await
            .expect("refreshed rank");
        assert_eq!((tier, fresh), (Some(6), true), "{path}");
    }
}

#[tokio::test]
async fn signup_guards_reject_expired_rank_cache_when_discord_returns_no_rank() {
    let ctx = setup().await;
    let player = session(&ctx.pool, PLAYER_ID, "Player", &[]).await;
    seed_consent(&ctx.pool, PLAYER_ID).await;
    let tournament = seed_tournament(&ctx.pool, "Fresh rank only", "registration", 4).await;
    sqlx::query("UPDATE turnier.tournaments SET min_rank=6, require_steam_link=false WHERE id=$1")
        .bind(tournament)
        .execute(&ctx.pool)
        .await
        .expect("set min_rank");
    let mut state = build_test_state(&ctx.pool).await;
    let ttl = state.config.steam.rank_cache_seconds;
    sqlx::query("INSERT INTO turnier.rank_cache (discord_id, source, rank, rank_tier, rank_score, cached_at) VALUES ($1, 'discord_role', 'Archon', 7, 45, now() - ($2::bigint * interval '1 second')) ON CONFLICT (discord_id) DO UPDATE SET rank='Archon', rank_tier=7, rank_score=45, cached_at=EXCLUDED.cached_at")
        .bind(id(PLAYER_ID))
        .bind(ttl as i64 + 1)
        .execute(&ctx.pool)
        .await
        .expect("seed expired rank");
    state.rank_resolver = Arc::new(
        turnier_steam::SteamRankResolver::new(
            turnier_steam::RankCache::with_ttl(ctx.pool.clone(), ttl),
            None,
            None,
        )
        .with_main_rank_roles(state.config.steam.main_rank_role_ids.clone()),
    );
    let app = build_router(state);
    let uri = format!("/api/tournaments/{tournament}/signup");
    let (status, response) = send_json(&app, Some(&player), Method::POST, &uri, None).await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{response}");
    assert_eq!(
        response["detail"],
        "Dein Deadlock-Rang konnte nicht ermittelt werden. Für dieses Turnier ist mindestens der Rang Emissary erforderlich."
    );
}

#[tokio::test]
async fn signup_guards_recheck_pending_and_autoaccepted_team_entries() {
    let ctx = setup().await;
    let captain = session(&ctx.pool, CAPTAIN_ID, "Captain", &[]).await;
    let invited = session(&ctx.pool, INVITED_ID, "Invited", &[]).await;
    let tournament = seed_tournament(&ctx.pool, "Guarded invite", "registration", 4).await;
    let team = seed_team(&ctx.pool, tournament, "Team", CAPTAIN_ID).await;
    let signup = seed_signup(&ctx.pool, tournament, INVITED_ID, "Invited").await;
    seed_team_edges(&ctx.pool, tournament, team).await;
    seed_profile(&ctx.pool, INVITED_ID, true).await;
    sqlx::query("UPDATE turnier.tournaments SET require_steam_link=true WHERE id=$1")
        .bind(tournament)
        .execute(&ctx.pool)
        .await
        .expect("activate guard");
    let invitation: i64 = sqlx::query_scalar(
        "SELECT id FROM turnier.team_invitations WHERE tournament_id=$1 AND discord_id=$2",
    )
    .bind(tournament)
    .bind(id(INVITED_ID))
    .fetch_one(&ctx.pool)
    .await
    .expect("invitation");
    let application: i64 = sqlx::query_scalar(
        "SELECT id FROM turnier.team_applications WHERE team_id=$1 AND discord_id=$2",
    )
    .bind(team)
    .bind(id(APPLICANT_ID))
    .fetch_one(&ctx.pool)
    .await
    .expect("application");
    let captain_message = "Der ausgewählte Spieler erfüllt die Turnier-Anforderungen nicht: Sein Steam-Konto ist nicht mit Discord verknüpft und bestätigt.";
    let captain_uris = [
        format!("/api/tournaments/{tournament}/teams/{team}/applications/{application}/accept"),
        format!("/api/tournaments/{tournament}/teams/{team}/invite-by-signup/{signup}"),
    ];
    let (status, response) = send_json(
        &ctx.app,
        Some(&invited),
        Method::POST,
        &format!("/api/tournaments/{tournament}/invitations/{invitation}/accept"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{response}");
    assert_eq!(
        response["detail"],
        "Für dieses Turnier muss dein Steam-Konto mit Discord verknüpft und bestätigt sein."
    );
    for uri in &captain_uris {
        let (status, response) = send_json(&ctx.app, Some(&captain), Method::POST, uri, None).await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{uri}: {response}");
        assert_eq!(response["detail"], captain_message);
    }
    sqlx::query("UPDATE turnier.tournaments SET require_steam_link=false, min_rank=6 WHERE id=$1")
        .bind(tournament)
        .execute(&ctx.pool)
        .await
        .expect("rank-only guard");
    for uri in &captain_uris {
        let (status, response) = send_json(&ctx.app, Some(&captain), Method::POST, uri, None).await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{uri}: {response}");
        assert_eq!(response["detail"], "Der ausgewählte Spieler erfüllt die Turnier-Anforderungen nicht: Sein Deadlock-Rang konnte nicht ermittelt werden (erforderlich: mindestens Emissary).");
    }
    for participant in [INVITED_ID, APPLICANT_ID] {
        sqlx::query("INSERT INTO turnier.rank_cache (discord_id, source, rank, rank_tier, rank_score, cached_at) VALUES ($1, 'test', 'Ritualist', 5, 32, now()) ON CONFLICT (discord_id) DO UPDATE SET rank_tier=5, cached_at=now()")
            .bind(id(participant))
            .execute(&ctx.pool)
            .await
            .expect("below-threshold cached rank");
    }
    for uri in &captain_uris {
        let (status, response) = send_json(&ctx.app, Some(&captain), Method::POST, uri, None).await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{uri}: {response}");
        assert_eq!(response["detail"], "Der ausgewählte Spieler erfüllt die Turnier-Anforderungen nicht: Sein aktueller Rang (Ritualist) liegt unter dem erforderlichen Mindestrang (Emissary).");
    }
    let guest_signup = seed_signup(&ctx.pool, tournament, "-12345", "Guest").await;
    seed_profile(&ctx.pool, "-12345", true).await;
    let guest_application: i64 = sqlx::query_scalar(
        "INSERT INTO turnier.team_applications (team_id, discord_id, discord_name, status, created_at) VALUES ($1, -12345, 'Guest', 'pending', now()) RETURNING id",
    )
    .bind(team)
    .fetch_one(&ctx.pool)
    .await
    .expect("guest application");
    for uri in [
        format!(
            "/api/tournaments/{tournament}/teams/{team}/applications/{guest_application}/accept"
        ),
        format!("/api/tournaments/{tournament}/teams/{team}/invite-by-signup/{guest_signup}"),
    ] {
        let (status, response) =
            send_json(&ctx.app, Some(&captain), Method::POST, &uri, None).await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{uri}: {response}");
        assert_eq!(response["detail"], "Der ausgewählte Spieler kann nicht aufgenommen werden, da für dieses Turnier ein Discord-Login erforderlich ist.");
    }
    let members: i64 =
        sqlx::query_scalar("SELECT count(*) FROM turnier.team_members WHERE team_id=$1")
            .bind(team)
            .fetch_one(&ctx.pool)
            .await
            .expect("member count");
    assert_eq!(members, 1);
    let status: String =
        sqlx::query_scalar("SELECT status FROM turnier.team_invitations WHERE id=$1")
            .bind(invitation)
            .fetch_one(&ctx.pool)
            .await
            .expect("invite status");
    assert_eq!(status, "pending");
    let status: String =
        sqlx::query_scalar("SELECT status FROM turnier.team_applications WHERE id=$1")
            .bind(application)
            .fetch_one(&ctx.pool)
            .await
            .expect("application status");
    assert_eq!(status, "pending");
}

async fn tournament_status_of(pool: &Pool, tournament_id: i64) -> String {
    sqlx::query_scalar("SELECT status FROM turnier.tournaments WHERE id = $1")
        .bind(tournament_id)
        .fetch_one(pool)
        .await
        .expect("status")
}

async fn seed_pug(pool: &Pool, name: &str, team_size: i64, formation: &str) -> i64 {
    let tournament = seed_tournament(pool, name, "checkin", team_size).await;
    sqlx::query(
        "UPDATE turnier.tournaments SET invite_mode = 'solo_only', team_formation = $2, match_format = 'single_match' WHERE id = $1",
    )
    .bind(tournament)
    .bind(formation)
    .execute(pool)
    .await
    .expect("pug settings");
    seed_balance_signups(pool, tournament).await;
    checkin_all(pool, tournament).await;
    tournament
}

async fn bracket_match_count(pool: &Pool, tournament_id: i64) -> i64 {
    sqlx::query_scalar("SELECT count(*) FROM turnier.bracket_matches WHERE tournament_id = $1")
        .bind(tournament_id)
        .fetch_one(pool)
        .await
        .expect("bracket matches")
}

async fn confirm_finalize(ctx: &TestApp, admin: &str, tournament_id: i64) -> (StatusCode, Value) {
    let path = format!("/api/admin/tournaments/{tournament_id}/finalize-checkin");
    let (status, preview) =
        send_json(&ctx.app, Some(admin), Method::POST, &path, Some(json!({}))).await;
    assert_eq!(status, StatusCode::OK, "{preview}");
    send_json(
        &ctx.app,
        Some(admin),
        Method::POST,
        &format!("{path}?confirm=true"),
        Some(json!({"snapshot_token": preview["snapshot_token"]})),
    )
    .await
}

#[tokio::test]
async fn pug_settings_preserve_legacy_formation_and_clear_an_inactive_final_override() {
    let ctx = setup().await;
    let admin = session(&ctx.pool, ADMIN_ID, "Admin", &["admin-role", "mod-role"]).await;
    let tournament = seed_pug(&ctx.pool, "PUG Altbestand", 6, "players").await;
    sqlx::query("UPDATE turnier.tournaments SET final_series_format = 3 WHERE id = $1")
        .bind(tournament)
        .execute(&ctx.pool)
        .await
        .expect("legacy final-format override");
    let (status, edited) = send_json(
        &ctx.app,
        Some(&admin),
        Method::PUT,
        &format!("/api/admin/tournaments/{tournament}"),
        Some(json!({
            "name": "PUG mit neuem Namen",
            "invite_mode": "solo_only",
            "series_format": 1,
            "final_series_format": 3,
        })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{edited}");
    assert_eq!(edited["team_formation"], json!("players"));
    assert_eq!(edited["series_format"], json!(1));
    assert!(edited["final_series_format"].is_null(), "{edited}");
}

#[tokio::test]
async fn bracket_settings_accept_an_unchanged_explicit_mode() {
    let ctx = setup().await;
    let admin = session(&ctx.pool, ADMIN_ID, "Admin", &["admin-role", "mod-role"]).await;
    let tournament = seed_tournament(&ctx.pool, "Modus im Bracket", "bracket", 6).await;
    sqlx::query("UPDATE turnier.tournaments SET tournament_mode = 'bracket_only', tournament_mode_auto = false WHERE id = $1")
        .bind(tournament)
        .execute(&ctx.pool)
        .await
        .expect("explicit mode");
    let (status, edited) = send_json(
        &ctx.app,
        Some(&admin),
        Method::PUT,
        &format!("/api/admin/tournaments/{tournament}"),
        Some(json!({"description": "Neuer Text", "force_tournament_mode": "bracket_only"})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{edited}");
    assert_eq!(edited["description"], json!("Neuer Text"));
    assert_eq!(edited["tournament_mode"], json!("bracket_only"));
}

async fn team_count(pool: &Pool, tournament_id: i64) -> i64 {
    sqlx::query_scalar("SELECT count(*) FROM turnier.teams WHERE tournament_id = $1")
        .bind(tournament_id)
        .fetch_one(pool)
        .await
        .expect("team count")
}

#[tokio::test]
async fn opening_checkin_leaves_one_player_solos_unassigned_for_ranked_formations() {
    let ctx = setup().await;
    let admin = session(&ctx.pool, ADMIN_ID, "Admin", &["admin-role", "mod-role"]).await;
    for (formation, expected_teams) in [("captain_pick", 0), ("orga", 13)] {
        let tournament = seed_tournament(&ctx.pool, formation, "registration", 1).await;
        sqlx::query(
            "UPDATE turnier.tournaments SET invite_mode = 'solo_only', team_formation = $2, match_format = 'single_match' WHERE id = $1",
        )
        .bind(tournament)
        .bind(formation)
        .execute(&ctx.pool)
        .await
        .expect("pug settings");
        sqlx::query("DELETE FROM turnier.tournament_signups WHERE discord_id BETWEEN 910000000000020000 AND 910000000000020012")
            .execute(&ctx.pool)
            .await
            .expect("reset signups");
        seed_balance_signups(&ctx.pool, tournament).await;
        let (opened, body) = send_json(
            &ctx.app,
            Some(&admin),
            Method::POST,
            &format!("/api/admin/tournaments/{tournament}/open-checkin"),
            None,
        )
        .await;
        assert_eq!(opened, StatusCode::OK, "{formation}: {body}");
        assert_eq!(
            team_count(&ctx.pool, tournament).await,
            expected_teams,
            "{formation}"
        );
    }
}

#[tokio::test]
async fn auto_single_match_waitlists_overflow_in_one_player_teams() {
    let ctx = setup().await;
    let admin = session(&ctx.pool, ADMIN_ID, "Admin", &["admin-role", "mod-role"]).await;
    let tournament = seed_tournament(&ctx.pool, "PUG Duell", "registration", 1).await;
    sqlx::query(
        "UPDATE turnier.tournaments SET invite_mode = 'solo_only', team_formation = 'auto', match_format = 'single_match' WHERE id = $1",
    )
    .bind(tournament)
    .execute(&ctx.pool)
    .await
    .expect("pug settings");
    seed_balance_signups(&ctx.pool, tournament).await;
    let (opened, body) = send_json(
        &ctx.app,
        Some(&admin),
        Method::POST,
        &format!("/api/admin/tournaments/{tournament}/open-checkin"),
        None,
    )
    .await;
    assert_eq!(opened, StatusCode::OK, "{body}");
    assert_eq!(team_count(&ctx.pool, tournament).await, 0);
    checkin_all(&ctx.pool, tournament).await;
    let (status, finalized) = confirm_finalize(&ctx, &admin, tournament).await;
    assert_eq!(status, StatusCode::OK, "{finalized}");
    let waitlist = finalized["waitlist"].as_array().expect("waitlist");
    assert_eq!(waitlist.len(), 11);
    let (team_size, count): (i64, i64) = sqlx::query_as(
        "SELECT r.team_size, count(w.signup_id) FROM turnier.solo_balance_runs r
         LEFT JOIN turnier.solo_balance_waitlist w USING (tournament_id)
         WHERE r.tournament_id = $1 GROUP BY r.team_size",
    )
    .bind(tournament)
    .fetch_one(&ctx.pool)
    .await
    .expect("recorded balance run and waitlist");
    assert_eq!((team_size, count), (1, 11));
    assert_eq!(bracket_match_count(&ctx.pool, tournament).await, 1);
}

struct LiveRankDownResolver;

#[async_trait::async_trait]
impl turnier_steam::RankResolver for LiveRankDownResolver {
    async fn rank_profile(
        &self,
        _discord_id: &str,
    ) -> turnier_steam::SteamResult<Option<turnier_core::RankProfile>> {
        Err(turnier_steam::SteamError::DiscordHttp("down".into()))
    }

    async fn fresh_rank_profile(
        &self,
        _discord_id: &str,
    ) -> turnier_steam::SteamResult<Option<turnier_core::RankProfile>> {
        Err(turnier_steam::SteamError::DiscordHttp("down".into()))
    }

    async fn rank_profiles(
        &self,
        _discord_ids: &[String],
    ) -> turnier_steam::SteamResult<std::collections::HashMap<String, turnier_core::RankProfile>>
    {
        Err(turnier_steam::SteamError::DiscordHttp("down".into()))
    }

    async fn cached_rank_profiles(
        &self,
        discord_ids: &[String],
    ) -> turnier_steam::SteamResult<std::collections::HashMap<String, turnier_core::RankProfile>>
    {
        Ok(discord_ids
            .iter()
            .filter_map(|id| Some((id.clone(), cached_profile(id.parse().ok()?))))
            .collect())
    }
}

fn cached_tier(discord_id: i64) -> (i64, i64) {
    (2 + discord_id % 10, 1 + discord_id % 6)
}

fn cached_rank_score(discord_id: i64) -> i64 {
    let (tier, subrank) = cached_tier(discord_id);
    turnier_steam::rank_score(Some(tier), Some(subrank))
}

fn cached_profile(discord_id: i64) -> turnier_core::RankProfile {
    let (tier, subrank) = cached_tier(discord_id);
    turnier_core::RankProfile {
        steam_id: None,
        rank: None,
        rank_tier: Some(tier),
        subrank: Some(subrank),
        rank_score: cached_rank_score(discord_id),
        source: "cache".into(),
    }
}

async fn assert_members_carry_cached_scores(pool: &Pool, tournament_id: i64) {
    let members: Vec<(i64, i64)> = sqlx::query_as(
        "SELECT m.discord_id, m.rank_score FROM turnier.team_members m JOIN turnier.teams t ON t.id = m.team_id WHERE t.tournament_id = $1",
    )
    .bind(tournament_id)
    .fetch_all(pool)
    .await
    .expect("team members");
    assert!(!members.is_empty());
    for (discord_id, score) in members {
        assert_eq!(score, cached_rank_score(discord_id), "member {discord_id}");
    }
}

#[tokio::test]
async fn assign_random_uses_cached_ranks_when_live_rank_refresh_fails() {
    let ctx = setup().await;
    let mut state = build_test_state(&ctx.pool).await;
    state.rank_resolver = Arc::new(LiveRankDownResolver);
    let app = build_router(state);
    let admin = session(&ctx.pool, ADMIN_ID, "Admin", &["admin-role", "mod-role"]).await;
    let tournament = seed_tournament(&ctx.pool, "Zufall bei Rang-Ausfall", "registration", 6).await;
    seed_balance_signups(&ctx.pool, tournament).await;
    let (status, body) = send_json(
        &app,
        Some(&admin),
        Method::POST,
        &format!("/api/admin/tournaments/{tournament}/assign-random"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert!(
        body["teams_created"]
            .as_i64()
            .is_some_and(|count| count > 0),
        "{body}"
    );
    assert_members_carry_cached_scores(&ctx.pool, tournament).await;
}

#[tokio::test]
async fn auto_finalize_uses_cached_ranks_when_live_rank_refresh_fails() {
    let ctx = setup().await;
    let mut state = build_test_state(&ctx.pool).await;
    state.rank_resolver = Arc::new(LiveRankDownResolver);
    let app = build_router(state);
    let admin = session(&ctx.pool, ADMIN_ID, "Admin", &["admin-role", "mod-role"]).await;
    let tournament = seed_pug(&ctx.pool, "PUG bei Rang-Ausfall", 6, "auto").await;
    let path = format!("/api/admin/tournaments/{tournament}/finalize-checkin");
    let (status, preview) =
        send_json(&app, Some(&admin), Method::POST, &path, Some(json!({}))).await;
    assert_eq!(status, StatusCode::OK, "{preview}");
    let (status, body) = send_json(
        &app,
        Some(&admin),
        Method::POST,
        &format!("{path}?confirm=true"),
        Some(json!({"snapshot_token": preview["snapshot_token"]})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["final_team_count"], json!(2));
    assert_members_carry_cached_scores(&ctx.pool, tournament).await;
}

#[tokio::test]
async fn auto_single_match_confirm_creates_one_match() {
    let ctx = setup().await;
    let admin = session(&ctx.pool, ADMIN_ID, "Admin", &["admin-role", "mod-role"]).await;
    let tournament = seed_pug(&ctx.pool, "PUG Einzelspiel", 6, "auto").await;
    let (status, body) = confirm_finalize(&ctx, &admin, tournament).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["final_team_count"], json!(2));
    assert_eq!(body["captain_pick_started"], json!(false));
    assert_ne!(tournament_status_of(&ctx.pool, tournament).await, "checkin");
    assert_eq!(bracket_match_count(&ctx.pool, tournament).await, 1);
}

#[tokio::test]
async fn captain_pick_refuses_prebuilt_rosters_without_changing_them() {
    let ctx = setup().await;
    let admin = session(&ctx.pool, ADMIN_ID, "Admin", &["admin-role", "mod-role"]).await;
    let tournament = seed_pug(&ctx.pool, "PUG mit bestehendem Team", 2, "captain_pick").await;
    let team = seed_team(
        &ctx.pool,
        tournament,
        "Existing roster",
        "910000000000020000",
    )
    .await;
    let path = format!("/api/admin/tournaments/{tournament}/finalize-checkin");
    let (status, body) =
        send_json(&ctx.app, Some(&admin), Method::POST, &path, Some(json!({}))).await;
    assert_eq!(status, StatusCode::CONFLICT, "{body}");
    assert!(body["detail"]
        .as_str()
        .unwrap()
        .contains("bestehenden Teams"));
    assert_eq!(roster_size(&ctx.pool, team).await, 1);
    assert_eq!(tournament_status_of(&ctx.pool, tournament).await, "checkin");
    assert!(turnier_engine::captain_pick_view(&ctx.pool, tournament)
        .await
        .unwrap()
        .is_none());
}

#[tokio::test]
async fn captain_pick_runs_turns_guards_rosters_and_completes() {
    let ctx = setup().await;
    let state = build_test_state(&ctx.pool).await;
    let admin = session(&ctx.pool, ADMIN_ID, "Admin", &["admin-role", "mod-role"]).await;
    let tournament = seed_pug(&ctx.pool, "PUG Captains", 2, "captain_pick").await;
    let view_path = format!("/api/tournaments/{tournament}/captain-pick");
    let pick_path = format!("{view_path}/picks");
    let late_participant = 910000000000020012_i64;
    sqlx::query(
        "DELETE FROM turnier.tournament_checkins WHERE tournament_id = $1 AND discord_id = $2",
    )
    .bind(tournament)
    .bind(late_participant)
    .execute(&ctx.pool)
    .await
    .expect("keep one signup unchecked");
    let (status, empty) = send_json(
        &ctx.app,
        Some(&admin),
        Method::POST,
        &pick_path,
        Some(json!({"player_key": "1", "turn_index": 0})),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{empty}");

    let (status, empty) = send_json(&ctx.app, None, Method::GET, &view_path, None).await;
    assert_eq!(status, StatusCode::OK, "{empty}");
    assert!(empty["captain_pick"].is_null());

    let (status, started) = confirm_finalize(&ctx, &admin, tournament).await;
    assert_eq!(status, StatusCode::OK, "{started}");
    assert_eq!(started["captain_pick_started"], json!(true));
    assert_eq!(tournament_status_of(&ctx.pool, tournament).await, "checkin");
    assert_eq!(bracket_match_count(&ctx.pool, tournament).await, 0);

    let (status, view) = send_json(&ctx.app, None, Method::GET, &view_path, None).await;
    assert_eq!(status, StatusCode::OK, "{view}");
    let pick = &view["captain_pick"];
    assert_eq!(pick["state"], json!("active"));
    assert_eq!(pick["turn_index"], json!(0));
    assert_eq!(pick["total_turns"], json!(2));
    assert_eq!(pick["teams"].as_array().map(Vec::len), Some(2));
    assert_eq!(pick["pool"].as_array().map(Vec::len), Some(2));
    assert_eq!(pick["picks"].as_array().map(Vec::len), Some(0));
    let rank_sum = |index: usize| pick["teams"][index]["rank_sum"].as_f64().expect("rank sum");
    assert!(rank_sum(0) >= rank_sum(1), "{pick}");
    let private = turnier_engine::captain_pick_view(&ctx.pool, tournament)
        .await
        .expect("internal pick state")
        .expect("active draft");
    let public = view.to_string();
    for player in &private.players {
        assert!(!public.contains(&player.discord_id), "{public}");
    }
    assert!(!public.contains("discord_id"), "{public}");
    assert!(view["viewer"].is_null());
    let higher_id = &private.teams[0].captain_id;
    let lower_id = &private.teams[1].captain_id;
    let on_turn = pick["team_on_turn"].clone();
    assert_eq!(on_turn, pick["teams"][1]["team_id"]);
    let first = pick["pool"][0]["player_key"]
        .as_str()
        .expect("pool id")
        .to_string();
    let second = pick["pool"][1]["player_key"]
        .as_str()
        .expect("pool id")
        .to_string();

    let lower = session(&ctx.pool, lower_id, "Captain Unten", &[]).await;
    let higher = session(&ctx.pool, higher_id, "Captain Oben", &[]).await;

    let (status, body) = send_json(
        &ctx.app,
        Some(&admin),
        Method::POST,
        &format!("/api/admin/tournaments/{tournament}/finalize-checkin?confirm=true"),
        Some(json!({})),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT, "{body}");
    let settings_path = format!("/api/admin/tournaments/{tournament}");
    let (status, edited) = send_json(
        &ctx.app,
        Some(&admin),
        Method::PUT,
        &settings_path,
        Some(json!({
            "team_size": 2, "bench_slots": 0, "invite_mode": "solo_only",
            "description": "Aktualisierte Spielregeln",
        })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{edited}");
    assert_eq!(edited["description"], json!("Aktualisierte Spielregeln"));
    let (status, locked) = send_json(
        &ctx.app,
        Some(&admin),
        Method::PUT,
        &settings_path,
        Some(json!({"team_size": 3})),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT, "{locked}");
    let (status, locked) = send_json(
        &ctx.app,
        Some(&admin),
        Method::POST,
        &format!("/api/admin/tournaments/{tournament}/checkins/{late_participant}"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT, "{locked}");
    let late_checkin: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM turnier.tournament_checkins WHERE tournament_id = $1 AND discord_id = $2)",
    )
    .bind(tournament)
    .bind(late_participant)
    .fetch_one(&ctx.pool)
    .await
    .expect("read check-in state");
    assert!(!late_checkin);
    let team_id = on_turn.as_i64().expect("team id");
    let (status, body) = send_json(
        &ctx.app,
        Some(&admin),
        Method::DELETE,
        &format!("/api/admin/tournaments/{tournament}/teams/{team_id}"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT, "{body}");

    let (status, body) = send_json(
        &ctx.app,
        Some(&higher),
        Method::POST,
        &pick_path,
        Some(json!({"player_key": first, "turn_index": 0})),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{body}");

    let (status, body) = send_json(
        &ctx.app,
        Some(&lower),
        Method::POST,
        &pick_path,
        Some(json!({"player_key": first, "turn_index": 1})),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT, "{body}");

    let (status, picked) = send_json(
        &ctx.app,
        Some(&lower),
        Method::POST,
        &pick_path,
        Some(json!({"player_key": first, "turn_index": 0})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{picked}");
    assert_eq!(picked["captain_pick"]["turn_index"], json!(1));
    assert_eq!(picked["viewer"]["is_captain"], json!(true));
    assert_eq!(picked["viewer"]["my_turn"], json!(false));
    assert!(!picked.to_string().contains(lower_id), "{picked}");
    assert_eq!(
        picked["captain_pick"]["picks"][0]["player_key"],
        json!(first)
    );
    assert_eq!(
        picked["captain_pick"]["picks"][0]["source"],
        json!("captain")
    );

    let (status, replay) = send_json(
        &ctx.app,
        Some(&lower),
        Method::POST,
        &pick_path,
        Some(json!({"player_key": first, "turn_index": 0})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{replay}");
    assert_eq!(replay["captain_pick"]["turn_index"], json!(1));

    let (status, body) = send_json(
        &ctx.app,
        Some(&lower),
        Method::POST,
        &pick_path,
        Some(json!({"player_key": second, "turn_index": 0})),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT, "{body}");

    assert_eq!(
        turnier_api::captain_pick::process_captain_pick_once(&state).await,
        0
    );
    sqlx::query(
        "UPDATE turnier.captain_pick_sessions SET turn_deadline = now() - interval '1 second' WHERE tournament_id = $1",
    )
    .bind(tournament)
    .execute(&ctx.pool)
    .await
    .expect("expire turn");
    sqlx::query(
        "UPDATE turnier.tournaments SET is_test=false, auto_lobby_enabled=true WHERE id=$1",
    )
    .bind(tournament)
    .execute(&ctx.pool)
    .await
    .expect("enable lobby in disposable database");
    let processed = tokio::time::timeout(
        Duration::from_secs(8),
        turnier_api::captain_pick::process_captain_pick_once(&state),
    )
    .await
    .expect("captain completion must return without waiting for Steam");
    assert_eq!(processed, 2);
    tokio::time::timeout(Duration::from_secs(8), async {
        loop {
            let lobby_task: Option<i64> = sqlx::query_scalar(
                "SELECT id FROM steam.steam_tasks WHERE type='GC_CREATE_CUSTOM_LOBBY' AND payload->>'tournament_id'=$1",
            )
            .bind(tournament.to_string())
            .fetch_optional(&ctx.pool)
            .await
            .expect("find lobby task");
            if let Some(task_id) = lobby_task {
                sqlx::query("UPDATE steam.steam_tasks SET status='DONE', result=$1 WHERE id=$2")
                    .bind(json!({"party_id":"fixture-pug-party","party_code":"fixture-pug-code"}))
                    .bind(task_id)
                    .execute(&ctx.pool)
                    .await
                    .expect("finish lobby task");
                break;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        loop {
            let lobby_id: Option<String> = sqlx::query_scalar(
                "SELECT steam_party_id FROM turnier.bracket_matches WHERE tournament_id=$1",
            )
            .bind(tournament)
            .fetch_one(&ctx.pool)
            .await
            .expect("read lobby");
            if let Some(id) = lobby_id {
                assert_eq!(id, "fixture-pug-party");
                break;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    })
    .await
    .expect("lobby must be recorded after captain completion returns");

    let (status, done) = send_json(&ctx.app, None, Method::GET, &view_path, None).await;
    assert_eq!(status, StatusCode::OK, "{done}");
    let pick = &done["captain_pick"];
    assert_eq!(pick["state"], json!("completed"));
    assert!(pick["team_on_turn"].is_null());
    assert_eq!(pick["pool"].as_array().map(Vec::len), Some(0));
    assert_eq!(pick["picks"][1]["source"], json!("timeout"));
    assert_eq!(pick["picks"][1]["player_key"], json!(second));
    assert!(pick["teams"]
        .as_array()
        .expect("teams")
        .iter()
        .all(|team| team["members"].as_array().map(Vec::len) == Some(2)));
    assert_ne!(tournament_status_of(&ctx.pool, tournament).await, "checkin");
    assert_eq!(bracket_match_count(&ctx.pool, tournament).await, 1);

    let mut tx = ctx.pool.begin().await.expect("tx");
    turnier_engine::lock_tournament_row(&mut tx, tournament)
        .await
        .expect("lock");
    turnier_engine::ensure_no_pick_session(&mut tx, tournament)
        .await
        .expect("guard passes after advance");
    tx.rollback().await.expect("rollback");

    let (status, body) = send_json(
        &ctx.app,
        Some(&lower),
        Method::POST,
        &pick_path,
        Some(json!({"player_key": second, "turn_index": 1})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let (status, body) = send_json(
        &ctx.app,
        Some(&higher),
        Method::POST,
        &pick_path,
        Some(json!({"player_key": second, "turn_index": 2})),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT, "{body}");

    let (status, body) = send_json(
        &ctx.app,
        Some(&admin),
        Method::POST,
        "/api/admin/tournaments",
        Some(json!({
            "name": "Captain Solo",
            "team_size": 1,
            "bracket_format": "single_elimination",
            "series_format": 1,
            "invite_mode": "solo_only",
            "team_formation": "captain_pick",
        })),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
}
