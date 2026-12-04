#![cfg(feature = "testing")]

#[path = "../../turnier-match/tests/common/mod.rs"]
mod common;

use std::sync::Arc;

use axum::body::{to_bytes, Body};
use axum::http::header::{CONTENT_TYPE, HOST};
use axum::http::{Method, Request, StatusCode};
use axum::Router;
use serde_json::{json, Value};
use tower::ServiceExt;

use common::{insert_bracket_match, insert_team, insert_tournament};
use turnier_api::{build_router, AppState};
use turnier_config::Config;
use turnier_db::{test_pool, Pool, TestDb};

const ROUTE: &str = "/internal/turnier/v1/matches/lobby";
const INTERNAL_TOKEN: &str = "internal-token";

async fn setup() -> (Router, TestDb, Pool) {
    let db = test_pool().await.expect("central test pool");
    let pool = db.pool().clone();
    let config = Config {
        discord_admin_role_ids: "admin-role".to_string(),
        discord_tournament_admin_role_ids: String::new(),
        discord_mod_role_ids: "mod-role".to_string(),
        discord_bot_token: String::new(),
        steam_bridge_db_path: String::new(),
        backend_allowed_hosts: "localhost".to_string(),
        discord_oauth_internal_api_token: INTERNAL_TOKEN.to_string(),
        ..Config::default()
    };
    let state = AppState::build(pool.clone(), Arc::new(config))
        .await
        .expect("state build");
    (build_router(state), db, pool)
}

async fn click(app: &Router, token: Option<&str>, body: Value) -> (StatusCode, Value) {
    let mut request = Request::builder()
        .method(Method::POST)
        .uri(ROUTE)
        .header(HOST, "localhost")
        .header(CONTENT_TYPE, "application/json");
    if let Some(token) = token {
        request = request.header("X-Internal-Token", token);
    }
    let response = app
        .clone()
        .oneshot(request.body(Body::from(body.to_string())).expect("request"))
        .await
        .expect("response");
    let status = response.status();
    let bytes = to_bytes(response.into_body(), 1024 * 1024)
        .await
        .expect("body");
    let body = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
    (status, body)
}

fn body(tid: i64, mid: i64, roles: &[&str]) -> Value {
    json!({
        "match_kind": "bracket",
        "tournament_id": tid,
        "match_id": mid,
        "actor_id": "910000000000000001",
        "role_ids": roles,
    })
}

async fn create_tasks(pool: &Pool) -> i64 {
    sqlx::query_scalar(
        "SELECT count(*) FROM steam.steam_tasks WHERE type = 'GC_CREATE_CUSTOM_LOBBY'",
    )
    .fetch_one(pool)
    .await
    .expect("task count")
}

struct FakeGc(tokio::task::JoinHandle<()>);

impl Drop for FakeGc {
    fn drop(&mut self) {
        self.0.abort();
    }
}

fn fake_gc(pool: &Pool) -> FakeGc {
    let pool = pool.clone();
    FakeGc(tokio::spawn(async move {
        loop {
            let _ = sqlx::query(
                "UPDATE steam.steam_tasks SET status = 'DONE', result = $1, \
                 updated_at = now(), finished_at = now() \
                 WHERE status = 'PENDING' AND type = 'GC_CREATE_CUSTOM_LOBBY'",
            )
            .bind(json!({ "success": true, "party_id": "4711", "party_code": "abc-def-ghi" }))
            .execute(&pool)
            .await;
            let _ = sqlx::query(
                "UPDATE steam.steam_tasks SET status = 'DONE', updated_at = now(), finished_at = now() \
                 WHERE status = 'PENDING' AND type <> 'GC_CREATE_CUSTOM_LOBBY'",
            )
            .execute(&pool)
            .await;
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        }
    }))
}

async fn ready_match(pool: &Pool) -> (i64, i64) {
    let tid = insert_tournament(pool, "Discord-Klick", false, true).await;
    let team1 = insert_team(pool, tid, "Alpha").await;
    let team2 = insert_team(pool, tid, "Beta").await;
    let mid = insert_bracket_match(pool, tid, 1, 0, Some(team1), Some(team2), "pending").await;
    (tid, mid)
}

#[tokio::test]
async fn discord_click_needs_internal_token_and_mod_role_before_steam() {
    let (app, _db, pool) = setup().await;
    let (tid, mid) = ready_match(&pool).await;

    let (status, _) = click(&app, None, body(tid, mid, &["mod-role"])).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    let (status, _) = click(&app, Some("falsch"), body(tid, mid, &["mod-role"])).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    let (status, _) = click(&app, Some(INTERNAL_TOKEN), body(tid, mid, &["captain"])).await;
    assert_eq!(status, StatusCode::FORBIDDEN);

    assert_eq!(create_tasks(&pool).await, 0);
}

#[tokio::test]
async fn discord_click_creates_one_lobby_and_a_second_click_returns_it() {
    let (app, _db, pool) = setup().await;
    let (tid, mid) = ready_match(&pool).await;
    let _gc = fake_gc(&pool);

    let (status, first) = click(&app, Some(INTERNAL_TOKEN), body(tid, mid, &["admin-role"])).await;
    assert_eq!(status, StatusCode::OK, "{first}");
    assert_eq!(first["created"], json!(true));
    assert_eq!(create_tasks(&pool).await, 1);

    let (status, second) = click(&app, Some(INTERNAL_TOKEN), body(tid, mid, &["mod-role"])).await;
    assert_eq!(status, StatusCode::OK, "{second}");
    assert_eq!(second["created"], json!(false));
    assert_eq!(second["party_code"], first["party_code"]);
    assert_eq!(create_tasks(&pool).await, 1);
}
