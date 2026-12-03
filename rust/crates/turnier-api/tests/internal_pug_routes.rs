#![cfg(feature = "testing")]

use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::sync::Arc;

use axum::body::{to_bytes, Body};
use axum::extract::ConnectInfo;
use axum::http::{Method, Request, StatusCode};
use axum::Router;
use chrono::{Duration, Utc};
use serde_json::{json, Value};
use tower::ServiceExt;
use turnier_api::{build_router, AppState};
use turnier_config::Config;
use turnier_db::{test_pool, Pool, TestDb};

const INTERNAL: &str = "/internal/turnier/v1/pug";
const TOKEN: &str = "fixture-pug-internal";
const ORGA: &str = "123456789012345001";
const ADMIN_ROLE: &str = "123456789012345010";
const ORGA_ROLE: &str = "123456789012345020";
const PLAYER: &str = "123456789012346001";

struct Fixture {
    _db: TestDb,
    pool: Pool,
    app: Router,
}

async fn fixture() -> Fixture {
    let db = test_pool().await.unwrap();
    let pool = db.pool().clone();
    let config = Config {
        discord_oauth_internal_api_token: TOKEN.into(),
        turnier_internal_api_token: TOKEN.into(),
        discord_admin_role_ids: ADMIN_ROLE.into(),
        discord_tournament_admin_role_ids: ORGA_ROLE.into(),
        discord_bot_token: String::new(),
        steam_bridge_db_path: String::new(),
        backend_allowed_hosts: "localhost".into(),
        ..Config::default()
    };
    let app = build_router(
        AppState::build(pool.clone(), Arc::new(config))
            .await
            .unwrap(),
    );
    Fixture { _db: db, pool, app }
}

async fn call(
    app: &Router,
    bearer: Option<&str>,
    bot: bool,
    method: Method,
    path: &str,
    body: Value,
) -> (StatusCode, Value) {
    let mut request = Request::builder()
        .method(method)
        .uri(path)
        .header("host", "localhost")
        .header("content-type", "application/json")
        .extension(ConnectInfo(SocketAddr::new(
            IpAddr::V4(Ipv4Addr::LOCALHOST),
            41000,
        )));
    if bot {
        request = request.header("X-Internal-Token", TOKEN);
    }
    if let Some(token) = bearer {
        request = request.header("authorization", format!("Bearer {token}"));
    }
    let body = if body.is_null() {
        Body::empty()
    } else {
        Body::from(body.to_string())
    };
    let response = app
        .clone()
        .oneshot(request.body(body).unwrap())
        .await
        .unwrap();
    let status = response.status();
    let bytes = to_bytes(response.into_body(), 2_000_000).await.unwrap();
    let value =
        serde_json::from_slice(&bytes).unwrap_or_else(|_| json!(String::from_utf8_lossy(&bytes)));
    (status, value)
}

async fn bot(app: &Router, method: Method, path: &str, body: Value) -> (StatusCode, Value) {
    call(app, None, true, method, path, body).await
}

async fn quick_preset(app: &Router) -> Value {
    let (status, presets) = bot(
        app,
        Method::GET,
        &format!("{INTERNAL}/presets"),
        Value::Null,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{presets}");
    presets["presets"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["name"] == "Schnelles PUG 6v6")
        .cloned()
        .unwrap()
}

async fn approved_tournament(app: &Router) -> i64 {
    let preset = quick_preset(app).await;
    let start_at = (Utc::now() + Duration::hours(3)).to_rfc3339();
    let (_, created) = bot(
        app,
        Method::POST,
        &format!("{INTERNAL}/requests"),
        json!({"actor_id": PLAYER, "preset_id": preset["id"], "start_at": start_at}),
    )
    .await;
    let id = created["request"]["id"].as_i64().unwrap();
    let (status, approved) = bot(
        app,
        Method::POST,
        &format!("{INTERNAL}/requests/{id}/decision"),
        json!({"actor_id": ORGA, "role_ids": [ORGA_ROLE], "decision": "approve"}),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{approved}");
    approved["request"]["tournament_id"].as_i64().unwrap()
}

async fn consent(pool: &Pool, actor_id: &str) {
    sqlx::query(
        "INSERT INTO turnier.user_consents (discord_id, consented_at, consent_version) \
         VALUES ($1, now(), 2)",
    )
    .bind(actor_id.parse::<i64>().unwrap())
    .execute(pool)
    .await
    .unwrap();
}

#[tokio::test]
async fn requests_dedupe_and_reject_bad_input() {
    let fx = fixture().await;
    let path = format!("{INTERNAL}/presets");
    let (status, body) = call(&fx.app, None, false, Method::GET, &path, Value::Null).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert_eq!(body["error"], "unauthorized");
    let preset = quick_preset(&fx.app).await;
    let requests = format!("{INTERNAL}/requests");
    let too_early = (Utc::now() + Duration::minutes(1)).to_rfc3339();
    let (status, body) = bot(
        &fx.app,
        Method::POST,
        &requests,
        json!({"actor_id": PLAYER, "preset_id": preset["id"], "start_at": too_early}),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    assert_eq!(body["error"], "invalid_request");
    let (status, body) = bot(&fx.app, Method::POST, &requests, json!({"nonsense": 1})).await;
    assert_eq!(
        (status, &body["error"]),
        (StatusCode::BAD_REQUEST, &json!("invalid_request"))
    );
    let start_at = (Utc::now() + Duration::hours(3)).to_rfc3339();
    let request = json!({"actor_id": PLAYER, "actor_name": "  Anna  ", "preset_id": preset["id"], "start_at": start_at});
    let (first_status, first) = bot(&fx.app, Method::POST, &requests, request.clone()).await;
    let (second_status, second) = bot(&fx.app, Method::POST, &requests, request).await;
    assert_eq!(first_status, StatusCode::CREATED, "{first}");
    assert_eq!(second_status, StatusCode::OK, "{second}");
    assert_eq!(first["created"], true);
    assert_eq!(second["created"], false);
    assert_eq!(first["request"]["id"], second["request"]["id"]);
    assert_eq!(
        first["request"]["render_hash"],
        second["request"]["render_hash"]
    );
    assert_eq!(first["request"]["requested_by"], PLAYER);
    assert_eq!(first["request"]["requested_name"], "Anna");
    assert_eq!(first["request"]["state"], "pending");
}

#[tokio::test]
async fn approval_is_atomic_idempotent_and_stale_starts_stay_pending() {
    let fx = fixture().await;
    let preset = quick_preset(&fx.app).await;
    let stale: i64 = sqlx::query_scalar(
        "INSERT INTO turnier.pug_requests (preset_id, requested_by, start_at) \
         VALUES ($1, $2, date_trunc('minute', now()) + interval '2 minutes') RETURNING id",
    )
    .bind(preset["id"].as_i64().unwrap())
    .bind(PLAYER.parse::<i64>().unwrap())
    .fetch_one(&fx.pool)
    .await
    .unwrap();
    let approve = json!({"actor_id": ORGA, "role_ids": [ORGA_ROLE], "decision": "approve"});
    let stale_path = format!("{INTERNAL}/requests/{stale}/decision");
    let (status, body) = bot(&fx.app, Method::POST, &stale_path, approve.clone()).await;
    assert_eq!(
        (status, &body["error"]),
        (StatusCode::CONFLICT, &json!("closed")),
        "{body}"
    );
    let state: String = sqlx::query_scalar("SELECT state FROM turnier.pug_requests WHERE id = $1")
        .bind(stale)
        .fetch_one(&fx.pool)
        .await
        .unwrap();
    assert_eq!(state, "pending");
    let created: i64 =
        sqlx::query_scalar("SELECT count(*) FROM turnier.tournaments WHERE source = 'pug_request'")
            .fetch_one(&fx.pool)
            .await
            .unwrap();
    assert_eq!(created, 0);

    let start_at = (Utc::now() + Duration::hours(3)).to_rfc3339();
    let (_, request) = bot(
        &fx.app,
        Method::POST,
        &format!("{INTERNAL}/requests"),
        json!({"actor_id": PLAYER, "preset_id": preset["id"], "start_at": start_at}),
    )
    .await;
    let id = request["request"]["id"].as_i64().unwrap();
    let path = format!("{INTERNAL}/requests/{id}/decision");
    let (status, body) = bot(
        &fx.app,
        Method::POST,
        &path,
        json!({"actor_id": ORGA, "role_ids": ["1"], "decision": "approve"}),
    )
    .await;
    assert_eq!(
        (status, &body["error"]),
        (StatusCode::FORBIDDEN, &json!("forbidden"))
    );
    let (left, right) = tokio::join!(
        bot(&fx.app, Method::POST, &path, approve.clone()),
        bot(&fx.app, Method::POST, &path, approve.clone()),
    );
    assert_eq!(left.0, StatusCode::OK, "{}", left.1);
    assert_eq!(right.0, StatusCode::OK, "{}", right.1);
    let tournament = left.1["request"]["tournament_id"].as_i64().unwrap();
    assert_eq!(right.1["request"]["tournament_id"], tournament);
    assert_eq!(left.1["tournament"]["id"], tournament);
    assert_eq!(left.1["tournament"]["status"], "registration");
    assert_eq!(left.1["tournament"]["phase"], "signup");
    let row: (String, bool, Option<i64>) = sqlx::query_as(
        "SELECT source, discord_mirror, preset_id FROM turnier.tournaments WHERE id = $1",
    )
    .bind(tournament)
    .fetch_one(&fx.pool)
    .await
    .unwrap();
    assert_eq!(
        row,
        ("pug_request".to_string(), true, preset["id"].as_i64())
    );
    let created: i64 =
        sqlx::query_scalar("SELECT count(*) FROM turnier.tournaments WHERE source = 'pug_request'")
            .fetch_one(&fx.pool)
            .await
            .unwrap();
    assert_eq!(created, 1);
    let (status, body) = bot(
        &fx.app,
        Method::POST,
        &path,
        json!({"actor_id": ORGA, "role_ids": [ORGA_ROLE], "decision": "decline", "reason": "zu spät"}),
    )
    .await;
    assert_eq!(
        (status, &body["error"]),
        (StatusCode::CONFLICT, &json!("already_decided"))
    );
    assert_eq!(body["request"]["state"], "approved");
}

#[tokio::test]
async fn quick_presets_are_hidden_from_routine_preset_endpoints() {
    let fx = fixture().await;
    let preset = quick_preset(&fx.app).await;
    let preset_id = preset["id"].as_i64().unwrap();
    approved_tournament(&fx.app).await;
    let session = turnier_auth::create_session(&fx.pool, ORGA, "Orga", "", &[ORGA_ROLE.into()])
        .await
        .unwrap();
    let routine = format!("/api/admin/presets/{preset_id}");
    for (method, path, body) in [
        (Method::GET, routine.clone(), Value::Null),
        (Method::DELETE, routine.clone(), Value::Null),
        (
            Method::PATCH,
            format!("{routine}/active"),
            json!({"active":false}),
        ),
        (
            Method::PUT,
            routine,
            json!({
                "name":"Edited quick preset",
                "category":"fun",
                "config":{
                    "team_size":6, "bracket_format":"single_elimination", "series_format":1,
                    "tournament_mode":"bracket_only", "tournament_game_mode":"standard",
                    "match_objective":"auto", "invite_mode":"solo_only"
                }
            }),
        ),
    ] {
        let (status, response) = call(&fx.app, Some(&session), false, method, &path, body).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{path}: {response}");
    }
    assert_eq!(quick_preset(&fx.app).await, preset);
}

#[tokio::test]
async fn discord_actions_share_the_website_signup_path() {
    let fx = fixture().await;
    let tournament = approved_tournament(&fx.app).await;
    let actions = format!("{INTERNAL}/tournaments/{tournament}/actions");
    let signup = json!({"actor_id": PLAYER, "actor_name": "Anna", "action": "signup"});
    let (status, body) = bot(&fx.app, Method::POST, &actions, signup.clone()).await;
    assert_eq!(
        (status, &body["error"]),
        (StatusCode::FORBIDDEN, &json!("consent_required")),
        "{body}"
    );
    assert!(body["message"]
        .as_str()
        .unwrap()
        .contains("https://deutsche-deadlock-community.de/turnier/"));
    consent(&fx.pool, PLAYER).await;
    let (status, first) = bot(&fx.app, Method::POST, &actions, signup.clone()).await;
    assert_eq!(status, StatusCode::OK, "{first}");
    let (status, repeat) = bot(&fx.app, Method::POST, &actions, signup).await;
    assert_eq!(status, StatusCode::OK, "{repeat}");
    assert_eq!(
        first["tournament"]["render_hash"],
        repeat["tournament"]["render_hash"]
    );
    assert_eq!(repeat["tournament"]["signups"]["count"], 1);
    assert_eq!(repeat["tournament"]["players"][0]["discord_id"], PLAYER);
    assert_eq!(repeat["tournament"]["actions"]["signup"], true);

    let session = turnier_auth::create_session(&fx.pool, PLAYER, "Anna", "", &[])
        .await
        .unwrap();
    let (status, body) = call(
        &fx.app,
        Some(&session),
        false,
        Method::POST,
        &format!("/api/tournaments/{tournament}/signup"),
        Value::Null,
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT, "{body}");

    let checkin = json!({"actor_id": PLAYER, "action": "checkin"});
    let (status, body) = bot(&fx.app, Method::POST, &actions, checkin).await;
    assert_eq!(
        (status, &body["error"]),
        (StatusCode::CONFLICT, &json!("closed")),
        "{body}"
    );

    let withdraw = json!({"actor_id": PLAYER, "action": "withdraw"});
    let (status, body) = bot(&fx.app, Method::POST, &actions, withdraw.clone()).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["tournament"]["signups"]["count"], 0);
    let (status, body) = bot(&fx.app, Method::POST, &actions, withdraw).await;
    assert_eq!(status, StatusCode::OK, "{body}");

    let (status, body) = bot(
        &fx.app,
        Method::POST,
        &actions,
        json!({"actor_id": PLAYER, "action": "pick"}),
    )
    .await;
    assert_eq!(
        (status, &body["error"]),
        (StatusCode::BAD_REQUEST, &json!("invalid_request"))
    );
    let (status, body) = bot(
        &fx.app,
        Method::POST,
        &actions,
        json!({"actor_id": PLAYER, "action": "pick", "player_id": "-9876", "turn_index": 0}),
    )
    .await;
    assert_ne!(body["error"], json!("invalid_request"), "{status} {body}");
    let (status, body) = bot(
        &fx.app,
        Method::POST,
        &actions,
        json!({"actor_id": PLAYER, "action": "pick", "player_id": "0", "turn_index": 0}),
    )
    .await;
    assert_eq!(
        (status, &body["error"]),
        (StatusCode::BAD_REQUEST, &json!("invalid_request"))
    );
    let (status, body) = bot(
        &fx.app,
        Method::POST,
        &actions,
        json!({"actor_id": PLAYER, "action": "dance"}),
    )
    .await;
    assert_eq!(
        (status, &body["error"]),
        (StatusCode::BAD_REQUEST, &json!("invalid_request"))
    );

    sqlx::query("UPDATE turnier.tournaments SET invite_mode = 'always', team_formation = 'players' WHERE id = $1")
        .bind(tournament)
        .execute(&fx.pool)
        .await
        .unwrap();
    let (status, body) = bot(
        &fx.app,
        Method::POST,
        &actions,
        json!({"actor_id": PLAYER, "action": "signup"}),
    )
    .await;
    assert_eq!(
        (status, &body["error"]),
        (StatusCode::CONFLICT, &json!("website_only"))
    );
    assert_eq!(
        body["web_url"],
        format!("https://deutsche-deadlock-community.de/turnier/{tournament}")
    );

    let (status, body) = bot(
        &fx.app,
        Method::POST,
        &format!("{INTERNAL}/tournaments/999999999/actions"),
        json!({"actor_id": PLAYER, "action": "signup"}),
    )
    .await;
    assert_eq!(
        (status, &body["error"]),
        (StatusCode::NOT_FOUND, &json!("not_found"))
    );
}

#[tokio::test]
async fn sync_reports_gone_anchors_and_hides_lobby_secrets() {
    let fx = fixture().await;
    let tournament = approved_tournament(&fx.app).await;
    sqlx::query(
        "INSERT INTO turnier.bracket_matches (tournament_id, bracket_type, round, position, status, on_stream, party_code) \
         VALUES ($1, 'winners', 1, 1, 'in_progress', false, 'SECRETCODE')",
    )
    .bind(tournament)
    .execute(&fx.pool)
    .await
    .unwrap();
    sqlx::query("UPDATE turnier.tournaments SET status = 'bracket' WHERE id = $1")
        .bind(tournament)
        .execute(&fx.pool)
        .await
        .unwrap();
    let anchors = format!("{INTERNAL}/anchors");
    let (status, body) = bot(
        &fx.app,
        Method::POST,
        &anchors,
        json!({"entity_kind": "tournament", "entity_id": tournament, "slot": "signup",
               "channel_id": "1565498999241445446", "message_id": 1565498999241445447_i64,
               "render_hash": "abc"}),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["anchor"]["message_id"], "1565498999241445447");
    assert_eq!(body["anchor"]["entity_id"], tournament);
    let (status, body) = bot(
        &fx.app,
        Method::POST,
        &anchors,
        json!({"entity_kind": "request", "entity_id": 987654, "slot": "request",
               "channel_id": "1", "message_id": "2", "render_hash": "def"}),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let (status, body) = bot(
        &fx.app,
        Method::POST,
        &anchors,
        json!({"entity_kind": "request", "entity_id": 1, "slot": "teams",
               "channel_id": "1", "message_id": "2", "render_hash": "x"}),
    )
    .await;
    assert_eq!(
        (status, &body["error"]),
        (StatusCode::BAD_REQUEST, &json!("invalid_request"))
    );

    let (status, sync) = bot(
        &fx.app,
        Method::GET,
        &format!("{INTERNAL}/sync"),
        Value::Null,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{sync}");
    let text = sync.to_string();
    assert!(!text.contains("SECRETCODE"));
    assert!(!text.contains("party_code"));
    assert_eq!(sync["tournaments"].as_array().unwrap().len(), 1);
    assert_eq!(sync["tournaments"][0]["match"]["status"], "in_progress");
    assert_eq!(sync["tournaments"][0]["phase"], "playing");
    assert_eq!(sync["anchors"].as_array().unwrap().len(), 2);
    assert_eq!(
        sync["gone"],
        json!([{"entity_kind": "request", "entity_id": 987654}])
    );
    let (_, again) = bot(
        &fx.app,
        Method::GET,
        &format!("{INTERNAL}/sync"),
        Value::Null,
    )
    .await;
    assert_eq!(
        sync["tournaments"][0]["render_hash"],
        again["tournaments"][0]["render_hash"]
    );

    sqlx::query("UPDATE turnier.tournaments SET status = 'archived' WHERE id = $1")
        .bind(tournament)
        .execute(&fx.pool)
        .await
        .unwrap();
    let (_, sync) = bot(
        &fx.app,
        Method::GET,
        &format!("{INTERNAL}/sync?tournament_id={tournament}"),
        Value::Null,
    )
    .await;
    assert_eq!(sync["tournaments"], json!([]));
    assert_eq!(
        sync["gone"],
        json!([{"entity_kind": "tournament", "entity_id": tournament}])
    );
    let (status, body) = bot(
        &fx.app,
        Method::POST,
        &anchors,
        json!({"entity_kind": "tournament", "entity_id": tournament, "slot": "signup", "delete": true}),
    )
    .await;
    assert_eq!((status, body), (StatusCode::OK, json!({"deleted": true})));
    let (_, sync) = bot(
        &fx.app,
        Method::GET,
        &format!("{INTERNAL}/sync?tournament_id={tournament}"),
        Value::Null,
    )
    .await;
    assert_eq!(sync["anchors"], json!([]));
    assert_eq!(sync["gone"], json!([]));
}
