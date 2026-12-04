#![cfg(feature = "testing")]

//! Integrationstests für die Serien-Logik (`match_games`) und die Lobby-/
//! Result-Status-Guards.

mod common;

use common::*;
use serde_json::{json, Value};
use turnier_config::Config;
use turnier_match::lobby_attempts::{self, AttemptOutcome};
use turnier_match::{
    repo, ApplyBracketParams, CardTrigger, GameStats, MatchKind, MatchManager, SteamBridge,
    SteamTaskError,
};

#[tokio::test]
async fn serie_bo3_entscheidet_nach_zwei_siegen() {
    let db = temp_db().await;
    let pool = db.pool().clone();
    let tid = insert_tournament_with_series(&pool, "Bo3", false, false, 3).await;
    let team1 = insert_team(&pool, tid, "Alpha").await;
    let team2 = insert_team(&pool, tid, "Beta").await;
    let mid = insert_bracket_match(&pool, tid, 1, 0, Some(team1), Some(team2), "in_progress").await;
    let mgr = manager_without_services(pool.clone());

    // Spiel 1: Team 1 gewinnt.
    let out1 = mgr
        .record_game_result(mid, 1, 1, &GameStats::default())
        .await
        .unwrap();
    assert!(!out1.series_done);
    assert_eq!(out1.wins_team1, 1);
    assert_eq!(out1.next_game_number, Some(2));

    // Spiel 2: Team 1 gewinnt erneut → Serie entschieden (Bo3 → 2 Siege).
    let out2 = mgr
        .record_game_result(mid, 2, 1, &GameStats::default())
        .await
        .unwrap();
    assert!(out2.series_done);
    assert_eq!(out2.series_winner_team, Some(1));
    assert_eq!(out2.wins_team1, 2);
    assert_eq!(out2.next_game_number, None);
}

#[tokio::test]
async fn serie_bo1_entscheidet_sofort() {
    let db = temp_db().await;
    let pool = db.pool().clone();
    let tid = insert_tournament(&pool, "Bo1", false, false).await; // series_format=1
    let team1 = insert_team(&pool, tid, "Alpha").await;
    let team2 = insert_team(&pool, tid, "Beta").await;
    let mid = insert_bracket_match(&pool, tid, 1, 0, Some(team1), Some(team2), "in_progress").await;
    let mgr = manager_without_services(pool.clone());

    let out = mgr
        .record_game_result(mid, 1, 2, &GameStats::default())
        .await
        .unwrap();
    assert!(out.series_done);
    assert_eq!(out.series_winner_team, Some(2));
}

#[tokio::test]
async fn ensure_game_exists_idempotent() {
    let db = temp_db().await;
    let pool = db.pool().clone();
    let tid = insert_tournament(&pool, "T", false, false).await;
    let team1 = insert_team(&pool, tid, "Alpha").await;
    let team2 = insert_team(&pool, tid, "Beta").await;
    let mid = insert_bracket_match(&pool, tid, 1, 0, Some(team1), Some(team2), "in_progress").await;
    let mgr = manager_without_services(pool.clone());

    let id1 = mgr.ensure_game_exists(mid, 1).await.unwrap();
    let id2 = mgr.ensure_game_exists(mid, 1).await.unwrap();
    assert_eq!(id1, id2);
    let games = mgr.get_series_games(mid).await.unwrap();
    assert_eq!(games.len(), 1);
}

#[tokio::test]
async fn record_game_result_ungueltiges_team_fehler() {
    let db = temp_db().await;
    let pool = db.pool().clone();
    let tid = insert_tournament(&pool, "T", false, false).await;
    let team1 = insert_team(&pool, tid, "Alpha").await;
    let team2 = insert_team(&pool, tid, "Beta").await;
    let mid = insert_bracket_match(&pool, tid, 1, 0, Some(team1), Some(team2), "in_progress").await;
    let mgr = manager_without_services(pool.clone());

    let err = mgr
        .record_game_result(mid, 1, 3, &GameStats::default())
        .await
        .unwrap_err();
    assert!(matches!(err, turnier_match::MatchError::Invalid(_)));
}

#[tokio::test]
async fn create_lobby_lehnt_falschen_status_ab() {
    let db = temp_db().await;
    let pool = db.pool().clone();
    let tid = insert_tournament(&pool, "T", false, false).await;
    let team1 = insert_team(&pool, tid, "Alpha").await;
    let team2 = insert_team(&pool, tid, "Beta").await;
    // Status 'completed' → keine Lobby möglich (Guard greift VOR der Bridge).
    let mid = insert_bracket_match(&pool, tid, 1, 0, Some(team1), Some(team2), "completed").await;
    let mgr = manager_without_services(pool.clone());

    let err = mgr.create_lobby(tid, mid).await.unwrap_err();
    assert!(matches!(err, SteamTaskError::State(_)));
}

#[tokio::test]
async fn create_lobby_lehnt_fehlende_teams_ab() {
    let db = temp_db().await;
    let pool = db.pool().clone();
    let tid = insert_tournament(&pool, "T", false, false).await;
    let team1 = insert_team(&pool, tid, "Alpha").await;
    // team2 fehlt.
    let mid = insert_bracket_match(&pool, tid, 1, 0, Some(team1), None, "pending").await;
    let mgr = manager_without_services(pool.clone());

    let err = mgr.create_lobby(tid, mid).await.unwrap_err();
    assert!(matches!(err, SteamTaskError::State(_)));
}

#[tokio::test]
async fn create_lobby_ohne_bridge_scheitert_an_steam_task() {
    let db = temp_db().await;
    let pool = db.pool().clone();
    let tid = insert_tournament(&pool, "T", false, false).await;
    let team1 = insert_team(&pool, tid, "Alpha").await;
    let team2 = insert_team(&pool, tid, "Beta").await;
    // Sauberer Status → Guards passieren, aber ohne Bridge scheitert der Task.
    let mid = insert_bracket_match(&pool, tid, 1, 0, Some(team1), Some(team2), "pending").await;
    let mgr = manager_without_services(pool.clone());

    let err = mgr.create_lobby(tid, mid).await.unwrap_err();
    assert!(matches!(err, SteamTaskError::Failed(_)));
}

#[tokio::test]
async fn start_match_lehnt_nicht_lobby_created_ab() {
    let db = temp_db().await;
    let pool = db.pool().clone();
    let tid = insert_tournament(&pool, "T", false, false).await;
    let team1 = insert_team(&pool, tid, "Alpha").await;
    let team2 = insert_team(&pool, tid, "Beta").await;
    let mid = insert_bracket_match(&pool, tid, 1, 0, Some(team1), Some(team2), "pending").await;
    let mgr = manager_without_services(pool.clone());

    let err = mgr.start_match(tid, mid).await.unwrap_err();
    assert!(matches!(err, SteamTaskError::State(_)));
}

#[tokio::test]
async fn fetch_result_lehnt_nicht_in_progress_ab() {
    let db = temp_db().await;
    let pool = db.pool().clone();
    let tid = insert_tournament(&pool, "T", false, false).await;
    let team1 = insert_team(&pool, tid, "Alpha").await;
    let team2 = insert_team(&pool, tid, "Beta").await;
    let mid =
        insert_bracket_match(&pool, tid, 1, 0, Some(team1), Some(team2), "lobby_created").await;
    let mgr = manager_without_services(pool.clone());

    let err = mgr.fetch_match_result(tid, mid).await.unwrap_err();
    assert!(matches!(err, SteamTaskError::State(_)));
}

struct FakeGc(tokio::task::JoinHandle<()>);

impl Drop for FakeGc {
    fn drop(&mut self) {
        self.0.abort();
    }
}

fn fake_gc(pool: &turnier_db::Pool, create_status: &'static str, create_result: Value) -> FakeGc {
    let pool = pool.clone();
    FakeGc(tokio::spawn(async move {
        loop {
            let _ = sqlx::query(
                "UPDATE steam.steam_tasks SET status = $1, result = $2, error = 'abgelehnt', \
                 updated_at = now(), finished_at = now() \
                 WHERE status = 'PENDING' AND type = 'GC_CREATE_CUSTOM_LOBBY'",
            )
            .bind(create_status)
            .bind(&create_result)
            .execute(&pool)
            .await;
            let _ = sqlx::query(
                "UPDATE steam.steam_tasks SET status = 'DONE', updated_at = now(), finished_at = now() \
                 WHERE status = 'PENDING' AND type = 'GC_LOBBY_LEAVE'",
            )
            .execute(&pool)
            .await;
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        }
    }))
}

fn manager_with_bridge(pool: &turnier_db::Pool) -> MatchManager {
    MatchManager::new(
        pool.clone(),
        None,
        Some(SteamBridge::from_pool(pool.clone())),
        &Config::default(),
    )
}

async fn task_count(pool: &turnier_db::Pool, task_type: &str) -> i64 {
    sqlx::query_scalar("SELECT count(*) FROM steam.steam_tasks WHERE type = $1")
        .bind(task_type)
        .fetch_one(pool)
        .await
        .expect("task count")
}

async fn two_ready_matches(pool: &turnier_db::Pool) -> (i64, i64, i64) {
    let tid = insert_tournament(pool, "T", false, true).await;
    let team1 = insert_team(pool, tid, "Alpha").await;
    let team2 = insert_team(pool, tid, "Beta").await;
    let team3 = insert_team(pool, tid, "Gamma").await;
    let team4 = insert_team(pool, tid, "Delta").await;
    let first = insert_bracket_match(pool, tid, 1, 0, Some(team1), Some(team2), "pending").await;
    let second = insert_bracket_match(pool, tid, 1, 1, Some(team3), Some(team4), "pending").await;
    (tid, first, second)
}

async fn fake_broker() -> (String, std::sync::Arc<std::sync::atomic::AtomicUsize>) {
    fake_broker_with_status("200 OK").await
}

async fn fake_broker_with_status(
    status: &'static str,
) -> (String, std::sync::Arc<std::sync::atomic::AtomicUsize>) {
    fake_broker_failing_on(status, "").await
}

async fn fake_broker_failing_on(
    status: &'static str,
    marker: &'static str,
) -> (String, std::sync::Arc<std::sync::atomic::AtomicUsize>) {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind");
    let addr = listener.local_addr().expect("addr");
    let posts = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let seen = posts.clone();
    tokio::spawn(async move {
        while let Ok((mut socket, _)) = listener.accept().await {
            let mut buf = vec![0u8; 65536];
            let read = socket.read(&mut buf).await.unwrap_or(0);
            seen.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            let request = String::from_utf8_lossy(&buf[..read]);
            let status = if request.contains(marker) {
                status
            } else {
                "200 OK"
            };
            let body = "{\"ok\":true}";
            let reply = format!(
                "HTTP/1.1 {status}\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
                body.len()
            );
            let _ = socket.write_all(reply.as_bytes()).await;
        }
    });
    (format!("http://{addr}"), posts)
}

fn card_manager(
    pool: &turnier_db::Pool,
    base_url: String,
    since: Option<chrono::DateTime<chrono::Utc>>,
) -> MatchManager {
    let config = Config {
        discord_master_broker_base_url: base_url,
        discord_master_broker_token: "t".to_string(),
        lobby_cards_since: since,
        ..Config::default()
    };
    let notifier = turnier_discord::DiscordNotifier::new(
        turnier_discord::BrokerClient::from_config(&config),
        pool.clone(),
        &config,
    );
    MatchManager::new(
        pool.clone(),
        Some(notifier),
        Some(SteamBridge::from_pool(pool.clone())),
        &config,
    )
}

fn hours_ago(hours: i64) -> chrono::DateTime<chrono::Utc> {
    chrono::Utc::now() - chrono::Duration::hours(hours)
}

async fn audit_rows(pool: &turnier_db::Pool, action: &str) -> i64 {
    sqlx::query_scalar("SELECT count(*) FROM turnier.audit_log WHERE action = $1")
        .bind(action)
        .fetch_one(pool)
        .await
        .expect("audit rows")
}

#[tokio::test]
async fn no_lobby_card_without_launch_anchor() {
    let db = temp_db().await;
    let pool = db.pool().clone();
    let (tid, _, _) = two_ready_matches(&pool).await;
    let (base_url, posts) = fake_broker().await;
    let mgr = card_manager(&pool, base_url, None);

    let run = mgr
        .schedule_auto_lobbies_for_tournament(tid, CardTrigger::Event)
        .await
        .expect("run");
    assert!(!run.active);
    let run = mgr.schedule_due_league_lobbies(tid).await.expect("league");
    assert!(!run.active);
    assert_eq!(posts.load(std::sync::atomic::Ordering::SeqCst), 0);
}

#[tokio::test]
async fn only_matches_ready_at_or_after_the_anchor_get_one_card() {
    let db = temp_db().await;
    let pool = db.pool().clone();
    let (tid, before, at_anchor) = two_ready_matches(&pool).await;
    let anchor = hours_ago(1);
    sqlx::query("UPDATE turnier.bracket_matches SET scheduled_at = $1 WHERE id = $2")
        .bind(anchor - chrono::Duration::minutes(1))
        .bind(before)
        .execute(&pool)
        .await
        .expect("pre-anchor schedule");
    sqlx::query("UPDATE turnier.bracket_matches SET scheduled_at = $1 WHERE id = $2")
        .bind(anchor)
        .bind(at_anchor)
        .execute(&pool)
        .await
        .expect("anchor schedule");
    let (base_url, posts) = fake_broker().await;
    let mgr = card_manager(&pool, base_url, Some(anchor));

    let run = mgr
        .schedule_auto_lobbies_for_tournament(tid, CardTrigger::Event)
        .await
        .expect("first run");
    assert_eq!((run.created, run.skipped, run.failed), (1, 1, 0));
    let run = mgr
        .schedule_due_league_lobbies(tid)
        .await
        .expect("second run");
    assert_eq!((run.created, run.deferred, run.skipped), (0, 1, 1));
    assert_eq!(posts.load(std::sync::atomic::Ordering::SeqCst), 1);
    assert_eq!(audit_rows(&pool, "lobby_ready_card").await, 1);
}

#[tokio::test]
async fn failing_card_post_halts_the_run_and_backs_off() {
    let db = temp_db().await;
    let pool = db.pool().clone();
    let (tid, _, _) = two_ready_matches(&pool).await;
    let (base_url, posts) = fake_broker_with_status("500 Internal Server Error").await;
    let mgr = card_manager(&pool, base_url, Some(hours_ago(1)));
    let attempts = || posts.load(std::sync::atomic::Ordering::SeqCst);

    let run = mgr.schedule_due_league_lobbies(tid).await.expect("run 1");
    assert!(run.halted);
    assert_eq!((run.created, run.failed), (0, 1));
    let after_first = attempts();
    assert!(after_first >= 1);
    assert_eq!(audit_rows(&pool, "lobby_ready_card_failed").await, 1);

    let run = mgr.schedule_due_league_lobbies(tid).await.expect("run 2");
    assert_eq!((run.failed, run.skipped), (1, 1));
    assert_eq!(audit_rows(&pool, "lobby_ready_card_failed").await, 2);
    let after_second = attempts();

    let run = mgr.schedule_due_league_lobbies(tid).await.expect("run 3");
    assert_eq!((run.failed, run.skipped, run.created), (0, 2, 0));
    assert_eq!(attempts(), after_second);

    sqlx::query(
        "UPDATE turnier.audit_log SET created_at = now() - interval '901 seconds' \
         WHERE action = 'lobby_ready_card_failed'",
    )
    .execute(&pool)
    .await
    .expect("age failures");
    let run = mgr.schedule_due_league_lobbies(tid).await.expect("run 4");
    assert!(run.halted);
    assert_eq!(run.failed, 1);
    assert!(attempts() > after_second);
}

async fn card_rows_for(pool: &turnier_db::Pool, action: &str, match_id: i64) -> i64 {
    sqlx::query_scalar("SELECT count(*) FROM turnier.audit_log WHERE action = $1 AND details @> $2")
        .bind(action)
        .bind(serde_json::json!({"match_id": match_id}))
        .fetch_one(pool)
        .await
        .expect("card rows")
}

async fn three_ready_matches_first_fails(pool: &turnier_db::Pool) -> (i64, i64, i64, i64) {
    let (tid, first, second) = two_ready_matches(pool).await;
    let team5 = insert_team(pool, tid, "Epsilon").await;
    let team6 = insert_team(pool, tid, "Zeta").await;
    let third = insert_bracket_match(pool, tid, 1, 2, Some(team5), Some(team6), "pending").await;
    (tid, first, second, third)
}

#[tokio::test]
async fn one_shot_trigger_tries_every_match_after_a_failed_post() {
    let db = temp_db().await;
    let pool = db.pool().clone();
    let (tid, first, second, third) = three_ready_matches_first_fails(&pool).await;
    let (base_url, _) = fake_broker_failing_on("500 Internal Server Error", "Alpha").await;
    let mgr = card_manager(&pool, base_url, Some(hours_ago(1)));

    let run = mgr
        .schedule_auto_lobbies_for_tournament(tid, CardTrigger::Event)
        .await
        .expect("event run");
    assert!(!run.halted);
    assert_eq!((run.created, run.failed, run.skipped), (2, 1, 0));
    assert_eq!(
        card_rows_for(&pool, "lobby_ready_card_failed", first).await,
        1
    );
    assert_eq!(card_rows_for(&pool, "lobby_ready_card", first).await, 0);
    for ok in [second, third] {
        assert_eq!(card_rows_for(&pool, "lobby_ready_card", ok).await, 1);
    }

    let run = mgr
        .schedule_auto_lobbies_for_tournament(tid, CardTrigger::Event)
        .await
        .expect("event inside window");
    assert_eq!(
        (run.created, run.failed, run.skipped, run.deferred),
        (0, 0, 1, 2)
    );
    assert_eq!(
        card_rows_for(&pool, "lobby_ready_card_failed", first).await,
        1
    );
}

#[tokio::test]
async fn admin_retry_ignores_the_backoff_window() {
    let db = temp_db().await;
    let pool = db.pool().clone();
    let (tid, first, _, _) = three_ready_matches_first_fails(&pool).await;
    let (failing_url, _) = fake_broker_failing_on("500 Internal Server Error", "Alpha").await;
    let failing = card_manager(&pool, failing_url, Some(hours_ago(1)));
    failing
        .schedule_auto_lobbies_for_tournament(tid, CardTrigger::Event)
        .await
        .expect("event run");
    assert_eq!(
        card_rows_for(&pool, "lobby_ready_card_failed", first).await,
        1
    );

    let (base_url, posts) = fake_broker().await;
    let mgr = card_manager(&pool, base_url, Some(hours_ago(1)));
    let run = mgr
        .schedule_auto_lobbies_for_tournament(tid, CardTrigger::AdminRetry)
        .await
        .expect("admin retry");
    assert_eq!(
        (run.created, run.failed, run.skipped, run.deferred),
        (1, 0, 0, 2)
    );
    assert_eq!(card_rows_for(&pool, "lobby_ready_card", first).await, 1);
    assert_eq!(posts.load(std::sync::atomic::Ordering::SeqCst), 1);

    let run = mgr
        .schedule_auto_lobbies_for_tournament(tid, CardTrigger::AdminRetry)
        .await
        .expect("admin again");
    assert_eq!((run.created, run.deferred), (0, 3));
}

#[tokio::test]
async fn admin_retry_respects_anchor_and_flag() {
    let db = temp_db().await;
    let pool = db.pool().clone();
    let (tid, _, _) = two_ready_matches(&pool).await;
    let (base_url, posts) = fake_broker().await;
    let unanchored = card_manager(&pool, base_url.clone(), None);
    let run = unanchored
        .schedule_auto_lobbies_for_tournament(tid, CardTrigger::AdminRetry)
        .await
        .expect("no anchor");
    assert!(!run.active);
    sqlx::query("UPDATE turnier.tournaments SET auto_lobby_enabled = false WHERE id = $1")
        .bind(tid)
        .execute(&pool)
        .await
        .expect("flag off");
    let mgr = card_manager(&pool, base_url, Some(hours_ago(1)));
    let run = mgr
        .schedule_auto_lobbies_for_tournament(tid, CardTrigger::AdminRetry)
        .await
        .expect("flag off run");
    assert!(!run.active);
    assert_eq!(posts.load(std::sync::atomic::Ordering::SeqCst), 0);
}

#[tokio::test]
async fn automatic_triggers_post_one_lobby_card_per_match_and_never_enqueue_steam() {
    let db = temp_db().await;
    let pool = db.pool().clone();
    let (tid, _, _) = two_ready_matches(&pool).await;
    let (base_url, posts) = fake_broker().await;
    let mgr = card_manager(&pool, base_url, Some(hours_ago(1)));

    let run = mgr
        .schedule_auto_lobbies_for_tournament(tid, CardTrigger::Event)
        .await
        .expect("first run");
    assert_eq!((run.created, run.deferred, run.failed), (2, 0, 0));
    let run = mgr
        .schedule_due_league_lobbies(tid)
        .await
        .expect("second run");
    assert_eq!((run.created, run.deferred, run.failed), (0, 2, 0));
    assert_eq!(posts.load(std::sync::atomic::Ordering::SeqCst), 2);
    let tasks: i64 = sqlx::query_scalar("SELECT count(*) FROM steam.steam_tasks")
        .fetch_one(&pool)
        .await
        .expect("tasks");
    assert_eq!(tasks, 0);
}

#[tokio::test]
async fn rejected_reply_with_party_leaves_the_party_and_counts_as_failure() {
    let db = temp_db().await;
    let pool = db.pool().clone();
    let (tid, first, _) = two_ready_matches(&pool).await;
    let _gc = fake_gc(
        &pool,
        "DONE",
        json!({ "success": false, "party_id": "4711", "error": "abgelehnt" }),
    );
    let mgr = manager_with_bridge(&pool);

    let err = mgr.create_lobby(tid, first).await.unwrap_err();
    assert!(matches!(err, SteamTaskError::Failed(_)));
    assert_eq!(task_count(&pool, "GC_LOBBY_LEAVE").await, 1);
    let attempts =
        turnier_match::lobby_attempts::recent_for_match(&pool, MatchKind::Bracket, first)
            .await
            .expect("attempts");
    assert_eq!(attempts.len(), 2);
    assert_eq!(attempts[0].outcome, AttemptOutcome::Failed);
    assert_eq!(attempts[1].outcome, AttemptOutcome::Pending);
}

#[tokio::test]
async fn reply_without_lobby_codes_leaves_the_party_and_counts_as_failure() {
    let db = temp_db().await;
    let pool = db.pool().clone();
    let (tid, first, _) = two_ready_matches(&pool).await;
    let _gc = fake_gc(
        &pool,
        "DONE",
        json!({ "success": true, "party_id": "4711" }),
    );
    let mgr = manager_with_bridge(&pool);

    assert!(mgr.create_lobby(tid, first).await.is_err());
    assert_eq!(task_count(&pool, "GC_LOBBY_LEAVE").await, 1);
    let attempts =
        turnier_match::lobby_attempts::recent_for_match(&pool, MatchKind::Bracket, first)
            .await
            .expect("attempts");
    assert_eq!(attempts.len(), 2);
    assert_eq!(attempts[0].outcome, AttemptOutcome::Failed);
    assert_eq!(attempts[1].outcome, AttemptOutcome::Pending);
    let stored = repo::get_match(&pool, MatchKind::Bracket, tid, first)
        .await
        .expect("match");
    assert!(stored.steam_party_id.is_none());
}

#[tokio::test]
async fn concurrent_create_for_the_same_match_is_refused_before_steam() {
    let db = temp_db().await;
    let pool = db.pool().clone();
    let (tid, first, _) = two_ready_matches(&pool).await;
    let mgr = manager_with_bridge(&pool);
    let mut holder = pool.acquire().await.expect("connection");
    let held: bool = sqlx::query_scalar("SELECT pg_try_advisory_lock(hashtextextended($1, 0))")
        .bind(format!("turnier-lobby:bracket:{first}"))
        .fetch_one(&mut *holder)
        .await
        .expect("lock");
    assert!(held);

    let err = mgr.create_lobby(tid, first).await.unwrap_err();
    assert!(matches!(err, SteamTaskError::State(_)));
    assert_eq!(task_count(&pool, "GC_CREATE_CUSTOM_LOBBY").await, 0);
}

async fn orphaned_create(
    pool: &turnier_db::Pool,
    tid: i64,
    match_id: i64,
    status: &str,
    result: Value,
) -> i64 {
    let task_id = SteamBridge::from_pool(pool.clone())
        .create_task(
            "GC_CREATE_CUSTOM_LOBBY",
            &json!({ "tournament_id": tid, "match_id": match_id, "match_type": "bracket" }),
        )
        .await
        .expect("task");
    sqlx::query(
        "UPDATE steam.steam_tasks SET status = $1, result = $2, error = 'abgelehnt', \
         updated_at = now(), finished_at = now() WHERE id = $3",
    )
    .bind(status)
    .bind(&result)
    .bind(task_id)
    .execute(pool)
    .await
    .expect("finish task");
    lobby_attempts::record(
        pool,
        lobby_attempts::AttemptRecord {
            tournament_id: tid,
            kind: MatchKind::Bracket,
            match_id,
            outcome: AttemptOutcome::Pending,
            task_id: Some(task_id),
            error: None,
            source: "auto",
        },
    )
    .await
    .expect("pending row");
    task_id
}

#[tokio::test]
async fn a_create_whose_caller_vanished_is_adopted_instead_of_sent_again() {
    let db = temp_db().await;
    let pool = db.pool().clone();
    let (tid, first, _) = two_ready_matches(&pool).await;
    let task_id = orphaned_create(
        &pool,
        tid,
        first,
        "DONE",
        json!({ "success": true, "party_id": "4711", "party_code": "abc-def-ghi" }),
    )
    .await;
    let mgr = manager_with_bridge(&pool);

    mgr.create_lobby(tid, first).await.expect("adopted lobby");

    assert_eq!(task_count(&pool, "GC_CREATE_CUSTOM_LOBBY").await, 1);
    let attempts = lobby_attempts::recent_for_match(&pool, MatchKind::Bracket, first)
        .await
        .expect("attempts");
    assert_eq!(attempts[0].outcome, AttemptOutcome::Adopted);
    assert_eq!(attempts[0].task_id, Some(task_id));
    let stored = repo::get_match(&pool, MatchKind::Bracket, tid, first)
        .await
        .expect("match");
    assert_eq!(stored.steam_party_id.as_deref(), Some("4711"));
}

#[tokio::test]
async fn a_failed_create_whose_caller_vanished_counts_toward_the_backoff() {
    let db = temp_db().await;
    let pool = db.pool().clone();
    let (tid, first, _) = two_ready_matches(&pool).await;
    orphaned_create(&pool, tid, first, "FAILED", Value::Null).await;
    let _gc = fake_gc(&pool, "FAILED", Value::Null);
    let mgr = manager_with_bridge(&pool);

    assert!(mgr.create_lobby(tid, first).await.is_err());

    let attempts = lobby_attempts::recent_for_match(&pool, MatchKind::Bracket, first)
        .await
        .expect("attempts");
    assert_eq!(lobby_attempts::consecutive_failures(&attempts), 2);
    assert_eq!(task_count(&pool, "GC_CREATE_CUSTOM_LOBBY").await, 2);
}

#[tokio::test]
async fn a_create_completes_on_a_pool_with_a_single_connection() {
    let db = temp_db().await;
    let pool = db.pool().clone();
    let (tid, first, _) = two_ready_matches(&pool).await;
    let _gc = fake_gc(
        &pool,
        "DONE",
        json!({ "success": true, "party_id": "4711", "party_code": "abc-def-ghi" }),
    );
    let single = sqlx::postgres::PgPoolOptions::new()
        .max_connections(1)
        .acquire_timeout(std::time::Duration::from_secs(3))
        .connect_with((*pool.connect_options()).clone())
        .await
        .expect("single connection pool");
    let mgr = manager_with_bridge(&single);

    mgr.create_lobby(tid, first).await.expect("lobby");

    let stored = repo::get_match(&pool, MatchKind::Bracket, tid, first)
        .await
        .expect("match");
    assert_eq!(stored.steam_party_id.as_deref(), Some("4711"));
}

#[tokio::test]
async fn auto_lobby_gated_durch_test_turnier() {
    let db = temp_db().await;
    let pool = db.pool().clone();
    // is_test=true → Auto-Lobby tut nichts (kein Fehler).
    let tid = insert_tournament(&pool, "T", true, true).await;
    let team1 = insert_team(&pool, tid, "Alpha").await;
    let team2 = insert_team(&pool, tid, "Beta").await;
    let _ = insert_bracket_match(&pool, tid, 1, 0, Some(team1), Some(team2), "pending").await;
    let mgr = manager_without_services(pool.clone());

    // Darf NICHT scheitern, obwohl keine Bridge da ist (Gate greift vorher).
    mgr.schedule_auto_lobbies_for_tournament(tid, CardTrigger::Event)
        .await
        .expect("gated no-op");
}

#[tokio::test]
async fn force_reset_setzt_downstream_zurueck() {
    let db = temp_db().await;
    let pool = db.pool().clone();
    let tid = insert_tournament(&pool, "T", false, false).await;
    let team1 = insert_team(&pool, tid, "Alpha").await;
    let team2 = insert_team(&pool, tid, "Beta").await;
    let team3 = insert_team(&pool, tid, "Gamma").await;
    let semi = insert_bracket_match(&pool, tid, 1, 0, Some(team1), Some(team2), "completed").await;
    // Sieger team1 ist bereits im Finale (Slot team1) und Finale ist gespielt.
    let finale =
        insert_bracket_match(&pool, tid, 2, 0, Some(team1), Some(team3), "completed").await;
    sqlx::query(
        "UPDATE turnier.bracket_matches SET source_match1_id = $1, winner_id = $2 WHERE id = $3",
    )
    .bind(semi)
    .bind(team1)
    .bind(finale)
    .execute(&pool)
    .await
    .unwrap();
    // Semi hat aktuell Sieger team1.
    sqlx::query("UPDATE turnier.bracket_matches SET winner_id = $1 WHERE id = $2")
        .bind(team1)
        .bind(semi)
        .execute(&pool)
        .await
        .unwrap();
    let mgr = manager_without_services(pool.clone());

    // Force-Reset mit neuem Sieger team2 → Downstream (Finale) wird zurückgesetzt.
    let params = ApplyBracketParams {
        winner_id: Some(team2),
        force: true,
        ..ApplyBracketParams::automatic()
    };
    mgr.apply_bracket_match_result(tid, semi, params)
        .await
        .expect("force apply");

    use sqlx::Row;
    let finale_row = sqlx::query(
        "SELECT team1_id, status, winner_id FROM turnier.bracket_matches WHERE id = $1",
    )
    .bind(finale)
    .fetch_one(&pool)
    .await
    .unwrap();
    // Slot team1 zurückgesetzt (NULL), dann durch advance neu mit team2 befüllt.
    assert_eq!(finale_row.get::<String, _>("status"), "pending");
    assert!(finale_row.get::<Option<i64>, _>("winner_id").is_none());
    // advance_bracket_winner schreibt den neuen Sieger team2 in den Slot.
    assert_eq!(finale_row.get::<Option<i64>, _>("team1_id"), Some(team2));
}

async fn exec(pool: &turnier_db::Pool, sql: &str, binds: &[i64]) {
    let mut query = sqlx::query(sql);
    for value in binds {
        query = query.bind(*value);
    }
    query.execute(pool).await.expect("fixture update");
}

async fn match_state(
    pool: &turnier_db::Pool,
    id: i64,
) -> (Option<i64>, Option<i64>, Option<i64>, String) {
    sqlx::query_as(
        "SELECT team1_id, team2_id, winner_id, status FROM turnier.bracket_matches WHERE id = $1",
    )
    .bind(id)
    .fetch_one(pool)
    .await
    .expect("match state")
}

const SET_WINNER: &str = "UPDATE turnier.bracket_matches SET winner_id = $1 WHERE id = $2";

#[tokio::test]
async fn reset_of_completed_semifinal_clears_played_final() {
    let db = temp_db().await;
    let pool = db.pool().clone();
    let tid = insert_tournament(&pool, "T", false, false).await;
    let team1 = insert_team(&pool, tid, "Alpha").await;
    let team2 = insert_team(&pool, tid, "Beta").await;
    let team3 = insert_team(&pool, tid, "Gamma").await;
    let semi = insert_bracket_match(&pool, tid, 1, 0, Some(team1), Some(team2), "completed").await;
    let finale =
        insert_bracket_match(&pool, tid, 2, 0, Some(team1), Some(team3), "completed").await;
    exec(&pool, SET_WINNER, &[team1, semi]).await;
    exec(&pool, SET_WINNER, &[team1, finale]).await;
    exec(
        &pool,
        "UPDATE turnier.bracket_matches SET source_match1_id = $1 WHERE id = $2",
        &[semi, finale],
    )
    .await;
    turnier_match::series::ensure_game_exists(&pool, semi, 1)
        .await
        .expect("semi game");
    turnier_match::series::ensure_game_exists(&pool, finale, 1)
        .await
        .expect("final game");
    let mgr = manager_without_services(pool.clone());

    mgr.reset_bracket_match_result(tid, semi)
        .await
        .expect("reset completed semi");

    let games: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM turnier.match_games WHERE bracket_match_id = ANY($1)",
    )
    .bind(vec![semi, finale])
    .fetch_one(&pool)
    .await
    .expect("count games");
    assert_eq!(games, 0);

    assert_eq!(
        match_state(&pool, semi).await,
        (Some(team1), Some(team2), None, "pending".to_string())
    );
    assert_eq!(
        match_state(&pool, finale).await,
        (None, Some(team3), None, "pending".to_string())
    );
    assert!(mgr.reset_bracket_match_result(tid, semi).await.is_err());
}

#[tokio::test]
async fn force_correction_moves_loser_in_losers_bracket() {
    let db = temp_db().await;
    let pool = db.pool().clone();
    let tid = insert_tournament(&pool, "T", false, false).await;
    let team1 = insert_team(&pool, tid, "Alpha").await;
    let team2 = insert_team(&pool, tid, "Beta").await;
    let team3 = insert_team(&pool, tid, "Gamma").await;
    let winners =
        insert_bracket_match(&pool, tid, 1, 0, Some(team1), Some(team2), "completed").await;
    let losers =
        insert_bracket_match(&pool, tid, 1, 0, Some(team3), Some(team2), "completed").await;
    let losers_next = insert_bracket_match(&pool, tid, 2, 0, Some(team3), None, "pending").await;
    let winners_next = insert_bracket_match(&pool, tid, 2, 0, Some(team1), None, "pending").await;
    exec(
        &pool,
        "UPDATE turnier.bracket_matches SET source_match1_id = $1 WHERE id = $2",
        &[winners, winners_next],
    )
    .await;
    exec(&pool, SET_WINNER, &[team1, winners]).await;
    exec(&pool, SET_WINNER, &[team3, losers]).await;
    exec(
        &pool,
        "UPDATE turnier.bracket_matches SET bracket_type = 'losers' WHERE id IN ($1, $2)",
        &[losers, losers_next],
    )
    .await;
    exec(
        &pool,
        "UPDATE turnier.bracket_matches SET loser_to_match_id = $1, loser_to_slot = 2 WHERE id = $2",
        &[losers, winners],
    )
    .await;
    exec(
        &pool,
        "UPDATE turnier.bracket_matches SET source_match1_id = $1 WHERE id = $2",
        &[losers, losers_next],
    )
    .await;
    let mgr = manager_without_services(pool.clone());

    let params = ApplyBracketParams {
        winner_id: Some(team2),
        force: true,
        ..ApplyBracketParams::automatic()
    };
    mgr.apply_bracket_match_result(tid, winners, params)
        .await
        .expect("force correction");

    assert_eq!(
        match_state(&pool, losers).await,
        (Some(team3), Some(team1), None, "pending".to_string())
    );
    assert_eq!(
        match_state(&pool, losers_next).await,
        (None, None, None, "pending".to_string())
    );
    assert_eq!(
        match_state(&pool, winners_next).await,
        (Some(team2), None, None, "pending".to_string())
    );
}

#[tokio::test]
async fn caster_laden_nutzt_match_fallback_wenn_turnier_liste_leer_ist() {
    let db = temp_db().await;
    let pool = db.pool().clone();
    let tid = insert_tournament(&pool, "T", false, false).await;
    let team1 = insert_team(&pool, tid, "Alpha").await;
    let team2 = insert_team(&pool, tid, "Beta").await;
    let mid = insert_bracket_match(&pool, tid, 1, 0, Some(team1), Some(team2), "pending").await;
    insert_match_caster(&pool, mid, "bracket", TEST_FALLBACK_CASTER_ID).await;

    let casters = repo::load_match_casters(&pool, MatchKind::Bracket, mid)
        .await
        .expect("load casters");
    assert_eq!(casters, vec![TEST_FALLBACK_CASTER_ID.to_string()]);

    insert_tournament_caster(&pool, tid, TEST_CASTER_ID).await;
    let casters = repo::load_match_casters(&pool, MatchKind::Bracket, mid)
        .await
        .expect("load tournament casters");
    assert_eq!(casters, vec![TEST_CASTER_ID.to_string()]);
}

async fn insert_mini_group(pool: &turnier_db::Pool, tid: i64) -> i64 {
    sqlx::query_scalar(
        "INSERT INTO turnier.bracket_mini_groups (tournament_id, round, position, created_at) \
         VALUES ($1, 1, 2, now()) RETURNING id",
    )
    .bind(tid)
    .fetch_one(pool)
    .await
    .expect("insert mini group")
}

async fn insert_mini_match(
    pool: &turnier_db::Pool,
    tid: i64,
    mini_group_id: i64,
    position: i64,
    teams: (i64, i64),
    status: &str,
) -> i64 {
    sqlx::query_scalar(
        "INSERT INTO turnier.bracket_matches \
             (tournament_id, round, position, bracket_type, mini_group_id, team1_id, team2_id, status, on_stream) \
         VALUES ($1, 1, $2, 'winners', $3, $4, $5, $6, false) RETURNING id",
    )
    .bind(tid)
    .bind(position)
    .bind(mini_group_id)
    .bind(teams.0)
    .bind(teams.1)
    .bind(status)
    .fetch_one(pool)
    .await
    .expect("insert mini match")
}

#[tokio::test]
async fn mini_group_result_leaves_next_round_slot_alone() {
    let db = temp_db().await;
    let pool = db.pool().clone();
    let tid = insert_tournament(&pool, "T", false, false).await;
    let team1 = insert_team(&pool, tid, "Alpha").await;
    let team2 = insert_team(&pool, tid, "Beta").await;
    let team3 = insert_team(&pool, tid, "Gamma").await;
    let mini_group_id = insert_mini_group(&pool, tid).await;
    let mini = insert_mini_match(&pool, tid, mini_group_id, 2, (team2, team3), "in_progress").await;
    let next = insert_bracket_match(&pool, tid, 2, 1, Some(team1), None, "pending").await;
    let mgr = manager_without_services(pool.clone());

    let params = ApplyBracketParams {
        winner_id: Some(team2),
        ..ApplyBracketParams::automatic()
    };
    mgr.apply_bracket_match_result(tid, mini, params)
        .await
        .expect("mini result");

    assert_eq!(
        match_state(&pool, next).await,
        (Some(team1), None, None, "pending".to_string())
    );
}

#[tokio::test]
async fn reset_refuses_mini_group_paths_and_live_follow_ups() {
    let db = temp_db().await;
    let pool = db.pool().clone();
    let tid = insert_tournament(&pool, "T", false, false).await;
    let team1 = insert_team(&pool, tid, "Alpha").await;
    let team2 = insert_team(&pool, tid, "Beta").await;
    let team3 = insert_team(&pool, tid, "Gamma").await;
    let mini_group_id = insert_mini_group(&pool, tid).await;
    let mini = insert_mini_match(&pool, tid, mini_group_id, 2, (team2, team3), "completed").await;
    exec(&pool, SET_WINNER, &[team2, mini]).await;
    let feeder =
        insert_bracket_match(&pool, tid, 1, 0, Some(team1), Some(team2), "completed").await;
    exec(&pool, SET_WINNER, &[team1, feeder]).await;
    let fed_mini = insert_mini_match(&pool, tid, mini_group_id, 3, (team1, team3), "pending").await;
    exec(
        &pool,
        "UPDATE turnier.bracket_matches SET source_match1_id = $1 WHERE id = $2",
        &[feeder, fed_mini],
    )
    .await;
    let semi = insert_bracket_match(&pool, tid, 1, 1, Some(team1), Some(team3), "completed").await;
    exec(&pool, SET_WINNER, &[team3, semi]).await;
    let finale =
        insert_bracket_match(&pool, tid, 2, 0, Some(team3), Some(team2), "in_progress").await;
    exec(
        &pool,
        "UPDATE turnier.bracket_matches SET source_match1_id = $1 WHERE id = $2",
        &[semi, finale],
    )
    .await;
    let mgr = manager_without_services(pool.clone());

    for id in [mini, feeder, semi] {
        assert!(mgr.reset_bracket_match_result(tid, id).await.is_err());
        assert_eq!(match_state(&pool, id).await.3, "completed");
    }
    let correction = ApplyBracketParams {
        winner_id: Some(team1),
        force: true,
        ..ApplyBracketParams::automatic()
    };
    assert!(mgr
        .apply_bracket_match_result(tid, semi, correction)
        .await
        .is_err());
    assert_eq!(
        match_state(&pool, finale).await,
        (Some(team3), Some(team2), None, "in_progress".to_string())
    );

    exec(
        &pool,
        "UPDATE turnier.tournaments SET status = 'completed' WHERE id = $1",
        &[tid],
    )
    .await;
    exec(
        &pool,
        "UPDATE turnier.bracket_matches SET status = 'completed', winner_id = $1 WHERE id = $2",
        &[team3, finale],
    )
    .await;
    assert!(mgr.reset_bracket_match_result(tid, semi).await.is_err());
    assert_eq!(match_state(&pool, semi).await.3, "completed");
}
