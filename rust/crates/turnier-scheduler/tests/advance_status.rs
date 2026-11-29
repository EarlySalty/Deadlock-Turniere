//! Integrationstests für [`advance_tournament_status`] mit zentraler
//! Wegwerf-PG-DB.
//!
//! Getestet werden die Übergänge über die geteilte Orchestrierung. Den
//! Check-in verlässt ein Turnier nur über `finalize_checkin`; die Tests dafür
//! laufen über diesen echten Ausgang. Discord/Match sind No-op-Fakes.

mod common;

use std::sync::Arc;

use chrono::{DateTime, Duration, Utc};
use common::{
    audit_count, fake_match_manager, fake_notifier, finalize_checkin_and_advance, insert_signup,
    insert_team, insert_team_member, insert_tournament, temp_db, test_config, tournament_status,
};
use serde_json::Value;
use tokio::sync::Barrier;
use turnier_core::{now_utc, TournamentStatus};
use turnier_discord::DiscordNotifier;
use turnier_match::MatchManager;
use turnier_scheduler::{
    advance_tournament_status, SchedulerError, SchedulerResult, CHECKIN_EXIT_MESSAGE,
};

struct ConcurrentAdvance {
    pool: turnier_db::Pool,
    matchmgr: Arc<MatchManager>,
    notifier: DiscordNotifier,
    barrier: Arc<Barrier>,
    tournament_id: i64,
    current_status: TournamentStatus,
    next_status: TournamentStatus,
    source: &'static str,
    actor_id: Option<&'static str>,
}

#[tokio::test]
async fn checkin_endet_nur_ueber_finalize() {
    let db = temp_db().await;
    let pool = db.pool().clone();
    let config = test_config();
    let notifier = fake_notifier(pool.clone(), &config);
    let matchmgr = fake_match_manager(pool.clone(), &config);
    let id = insert_tournament(&pool, "T", "checkin", false).await;
    insert_team(&pool, id, "Team A", TEST_CAPTAIN_A).await;
    insert_team(&pool, id, "Team B", TEST_CAPTAIN_B).await;

    for (mode, next) in [
        ("bracket_only", TournamentStatus::Bracket),
        ("group_stage", TournamentStatus::GroupPhase),
    ] {
        sqlx::query("UPDATE turnier.tournaments SET tournament_mode = $1 WHERE id = $2")
            .bind(mode)
            .bind(id)
            .execute(&pool)
            .await
            .unwrap();
        let err = advance_tournament_status(
            &pool,
            &matchmgr,
            &notifier,
            id,
            TournamentStatus::Checkin,
            next,
            "scheduler",
            None,
        )
        .await
        .expect_err("Check-in endet nur über finalize-checkin");
        assert!(
            matches!(&err, SchedulerError::InvalidTransition(msg) if msg == CHECKIN_EXIT_MESSAGE)
        );
        assert_eq!(tournament_status(&pool, id).await, "checkin");
    }
    assert_eq!(audit_count(&pool, "tournament_auto_advance").await, 0);
}

const TEST_CAPTAIN_A: i64 = 123_456_789_012_345_710;
const TEST_CAPTAIN_B: i64 = 123_456_789_012_345_711;

#[tokio::test]
async fn gruppenturnier_darf_die_gruppenphase_nicht_ueberspringen() {
    let db = temp_db().await;
    let pool = db.pool().clone();
    let config = test_config();
    let notifier = fake_notifier(pool.clone(), &config);
    let matchmgr = fake_match_manager(pool.clone(), &config);
    let id = insert_tournament(&pool, "T", "checkin", false).await;
    sqlx::query("UPDATE turnier.tournaments SET tournament_mode = 'group_stage' WHERE id = $1")
        .bind(id)
        .execute(&pool)
        .await
        .unwrap();

    let err = advance_tournament_status(
        &pool,
        &matchmgr,
        &notifier,
        id,
        TournamentStatus::Checkin,
        TournamentStatus::Bracket,
        "scheduler",
        None,
    )
    .await
    .expect_err("Gruppenphase darf nicht übersprungen werden");
    assert!(matches!(err, SchedulerError::InvalidTransition(_)));
    assert_eq!(tournament_status(&pool, id).await, "checkin");
    assert_eq!(audit_count(&pool, "tournament_auto_advance").await, 0);
}

async fn concurrent_advance(call: ConcurrentAdvance) -> SchedulerResult<Value> {
    let ConcurrentAdvance {
        pool,
        matchmgr,
        notifier,
        barrier,
        tournament_id,
        current_status,
        next_status,
        source,
        actor_id,
    } = call;
    barrier.wait().await;
    advance_tournament_status(
        &pool,
        matchmgr.as_ref(),
        &notifier,
        tournament_id,
        current_status,
        next_status,
        source,
        actor_id,
    )
    .await
}

#[tokio::test]
async fn scheduler_quelle_advanciert_und_auditet_auto_advance() {
    let db = temp_db().await;
    let pool = db.pool().clone();
    let config = test_config();
    let notifier = fake_notifier(pool.clone(), &config);
    let matchmgr = fake_match_manager(pool.clone(), &config);
    let id = insert_tournament(&pool, "T", "registration", false).await;
    insert_team(&pool, id, "Team A", TEST_CAPTAIN_A).await;

    let meta = advance_tournament_status(
        &pool,
        &matchmgr,
        &notifier,
        id,
        TournamentStatus::Registration,
        TournamentStatus::Checkin,
        "scheduler",
        None,
    )
    .await
    .expect("advance ok");

    assert_eq!(tournament_status(&pool, id).await, "checkin");
    assert_eq!(meta["from"], "registration");
    assert_eq!(meta["to"], "checkin");
    assert_eq!(meta["source"], "scheduler");
    assert_eq!(meta["tournament_id"], id);
    // scheduler-Quelle → tournament_auto_advance.
    assert_eq!(audit_count(&pool, "tournament_auto_advance").await, 1);
    assert_eq!(audit_count(&pool, "tournament_advance").await, 0);
}

#[tokio::test]
async fn admin_quelle_auditet_tournament_advance_mit_actor() {
    let db = temp_db().await;
    let pool = db.pool().clone();
    let config = test_config();
    let notifier = fake_notifier(pool.clone(), &config);
    let matchmgr = fake_match_manager(pool.clone(), &config);
    let id = insert_tournament(&pool, "T", "registration", false).await;
    insert_team(&pool, id, "Team A", TEST_CAPTAIN_A).await;

    advance_tournament_status(
        &pool,
        &matchmgr,
        &notifier,
        id,
        TournamentStatus::Registration,
        TournamentStatus::Checkin,
        "admin",
        Some("123456789012345710"),
    )
    .await
    .expect("advance ok");

    assert_eq!(audit_count(&pool, "tournament_advance").await, 1);
    assert_eq!(audit_count(&pool, "tournament_auto_advance").await, 0);
    let (user_id,): (Option<i64>,) =
        sqlx::query_as("SELECT user_id FROM turnier.audit_log WHERE action = 'tournament_advance'")
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(user_id, Some(123456789012345710));
}

#[tokio::test]
async fn ungueltiger_uebergang_wirft_und_aendert_nichts() {
    let db = temp_db().await;
    let pool = db.pool().clone();
    let config = test_config();
    let notifier = fake_notifier(pool.clone(), &config);
    let matchmgr = fake_match_manager(pool.clone(), &config);
    let id = insert_tournament(&pool, "T", "registration", false).await;
    insert_team(&pool, id, "Team A", TEST_CAPTAIN_A).await;

    // registration → bracket ist nicht erlaubt (nur registration → checkin).
    let err = advance_tournament_status(
        &pool,
        &matchmgr,
        &notifier,
        id,
        TournamentStatus::Registration,
        TournamentStatus::Bracket,
        "scheduler",
        None,
    )
    .await
    .expect_err("muss fehlschlagen");

    assert!(matches!(err, SchedulerError::InvalidTransition(_)));
    assert!(err.to_string().contains("Ungültiger Status-Übergang"));
    // Status unverändert, kein Audit.
    assert_eq!(tournament_status(&pool, id).await, "registration");
    assert_eq!(audit_count(&pool, "tournament_auto_advance").await, 0);
}

#[tokio::test]
async fn optimistic_lock_konflikt_bei_falschem_current_status() {
    let db = temp_db().await;
    let pool = db.pool().clone();
    let config = test_config();
    let notifier = fake_notifier(pool.clone(), &config);
    let matchmgr = fake_match_manager(pool.clone(), &config);
    // Turnier ist tatsächlich in 'checkin'.
    let id = insert_tournament(&pool, "T", "checkin", false).await;

    // Aufrufer glaubt, es sei noch 'registration' → der Übergang
    // registration→checkin ist gültig, aber das WHERE status='registration'
    // trifft keine Zeile → StatusConflict.
    let err = advance_tournament_status(
        &pool,
        &matchmgr,
        &notifier,
        id,
        TournamentStatus::Registration,
        TournamentStatus::Checkin,
        "scheduler",
        None,
    )
    .await
    .expect_err("muss konfligieren");

    assert!(matches!(err, SchedulerError::StatusConflict));
    // Status unverändert.
    assert_eq!(tournament_status(&pool, id).await, "checkin");
}

async fn insert_ranked_team(pool: &turnier_db::Pool, tournament_id: i64, team_number: i64) -> i64 {
    let team_id = insert_team(
        pool,
        tournament_id,
        &format!("Team {team_number}"),
        123456789012346000_i64 + team_number,
    )
    .await;
    insert_team_member(pool, team_id, 123456789012347000_i64 + team_number).await;
    sqlx::query("UPDATE turnier.team_members SET rank_score = $1 WHERE team_id = $2")
        .bind(100_i64 - team_number)
        .bind(team_id)
        .execute(pool)
        .await
        .expect("rank team member");
    team_id
}

#[tokio::test]
async fn paralleler_check_in_abschluss_erzeugt_gruppen_nur_einmal() {
    let db = temp_db().await;
    let pool = db.pool().clone();
    let id = insert_tournament(&pool, "T", "checkin", false).await;
    sqlx::query(
        "UPDATE turnier.tournaments SET tournament_mode = 'group_stage', team_size = 1 \
         WHERE id = $1",
    )
    .bind(id)
    .execute(&pool)
    .await
    .unwrap();
    for team_number in 1..=4 {
        insert_ranked_team(&pool, id, team_number).await;
    }

    let barrier = Arc::new(Barrier::new(2));
    let run = |barrier: Arc<Barrier>, pool: turnier_db::Pool| async move {
        barrier.wait().await;
        finalize_checkin_and_advance(&pool, id).await
    };
    let first = tokio::spawn(run(barrier.clone(), pool.clone()));
    let second = tokio::spawn(run(barrier, pool.clone()));
    let results = [
        first.await.expect("first task"),
        second.await.expect("second task"),
    ];
    assert_eq!(results.iter().filter(|result| result.is_ok()).count(), 1);

    assert_eq!(tournament_status(&pool, id).await, "group_phase");
    let (groups, group_teams, group_matches): (i64, i64, i64) = sqlx::query_as(
        "SELECT \
            (SELECT COUNT(*) FROM turnier.groups WHERE tournament_id = $1), \
            (SELECT COUNT(*) FROM turnier.group_teams gt \
                JOIN turnier.groups g ON g.id = gt.group_id WHERE g.tournament_id = $1), \
            (SELECT COUNT(*) FROM turnier.group_matches gm \
                JOIN turnier.groups g ON g.id = gm.group_id WHERE g.tournament_id = $1)",
    )
    .bind(id)
    .fetch_one(&pool)
    .await
    .expect("group counts");
    assert_eq!((groups, group_teams, group_matches), (2, 4, 2));
}

#[tokio::test]
async fn zu_naher_start_blockiert_beide_entwuerfe() {
    let db = temp_db().await;
    let pool = db.pool().clone();
    let base = now_utc() + Duration::days(3);
    let first_id = insert_tournament(&pool, "T1", "draft", false).await;
    let second_id = insert_tournament(&pool, "T2", "draft", false).await;
    set_bracket_start(&pool, first_id, base).await;
    set_bracket_start(&pool, second_id, base + Duration::hours(3)).await;

    let results = advance_both_to_registration(&pool, first_id, second_id).await;

    let conflicts: Vec<&String> = results
        .iter()
        .filter_map(|result| match result {
            Err(SchedulerError::StartGapConflict(msg)) => Some(msg),
            _ => None,
        })
        .collect();
    assert_eq!(conflicts.len(), 2);
    assert!(conflicts
        .iter()
        .all(|msg| msg.contains("mindestens 4 Stunden Abstand zwischen Turnierstarts")));
    assert_eq!(registration_count(&pool).await, 0);
}

#[tokio::test]
async fn zu_naher_start_neben_laufender_anmeldung_wird_abgelehnt() {
    let db = temp_db().await;
    let pool = db.pool().clone();
    let config = test_config();
    let notifier = fake_notifier(pool.clone(), &config);
    let matchmgr = fake_match_manager(pool.clone(), &config);
    let base = now_utc() + Duration::days(3);
    let running_id = insert_tournament(&pool, "Laufend", "registration", false).await;
    let draft_id = insert_tournament(&pool, "Entwurf", "draft", false).await;
    set_bracket_start(&pool, running_id, base).await;
    set_bracket_start(&pool, draft_id, base - Duration::minutes(239)).await;

    let result = advance_tournament_status(
        &pool,
        &matchmgr,
        &notifier,
        draft_id,
        TournamentStatus::Draft,
        TournamentStatus::Registration,
        "scheduler",
        None,
    )
    .await;

    let Err(SchedulerError::StartGapConflict(msg)) = result else {
        panic!("Abstandskonflikt erwartet");
    };
    assert_eq!(
        msg,
        format!("Zu nah an Turnier #{running_id} Laufend: mindestens 4 Stunden Abstand zwischen Turnierstarts.")
    );
    assert_eq!(tournament_status(&pool, draft_id).await, "draft");
}

#[tokio::test]
async fn zwei_turniere_mit_vier_stunden_abstand_laufen_parallel() {
    let db = temp_db().await;
    let pool = db.pool().clone();
    let base = now_utc() + Duration::days(3);
    let first_id = insert_tournament(&pool, "T1", "draft", false).await;
    let second_id = insert_tournament(&pool, "T2", "draft", false).await;
    set_bracket_start(&pool, first_id, base).await;
    set_bracket_start(&pool, second_id, base + Duration::hours(4)).await;

    let results = advance_both_to_registration(&pool, first_id, second_id).await;

    assert!(results.iter().all(|result| result.is_ok()));
    assert_eq!(registration_count(&pool).await, 2);
}

async fn advance_both_to_registration(
    pool: &turnier_db::Pool,
    first_id: i64,
    second_id: i64,
) -> [SchedulerResult<Value>; 2] {
    let config = test_config();
    let notifier = fake_notifier(pool.clone(), &config);
    let matchmgr = fake_match_manager(pool.clone(), &config);
    let barrier = Arc::new(Barrier::new(2));
    let first = tokio::spawn(concurrent_advance(ConcurrentAdvance {
        pool: pool.clone(),
        matchmgr: matchmgr.clone(),
        notifier: notifier.clone(),
        barrier: barrier.clone(),
        tournament_id: first_id,
        current_status: TournamentStatus::Draft,
        next_status: TournamentStatus::Registration,
        source: "scheduler",
        actor_id: None,
    }));
    let second = tokio::spawn(concurrent_advance(ConcurrentAdvance {
        pool: pool.clone(),
        matchmgr,
        notifier,
        barrier,
        tournament_id: second_id,
        current_status: TournamentStatus::Draft,
        next_status: TournamentStatus::Registration,
        source: "manual",
        actor_id: Some("123456789012345710"),
    }));
    [
        first.await.expect("first task"),
        second.await.expect("second task"),
    ]
}

async fn set_bracket_start(pool: &turnier_db::Pool, tournament_id: i64, start: DateTime<Utc>) {
    sqlx::query("UPDATE turnier.tournaments SET bracket_start = $1 WHERE id = $2")
        .bind(start)
        .bind(tournament_id)
        .execute(pool)
        .await
        .expect("set bracket start");
}

async fn registration_count(pool: &turnier_db::Pool) -> i64 {
    sqlx::query_scalar(
        "SELECT COUNT(*) FROM turnier.tournaments WHERE status = 'registration' AND is_test = false",
    )
    .fetch_one(pool)
    .await
    .expect("registration count")
}

async fn seed_two_team_completed_bracket(pool: &turnier_db::Pool, tournament_id: i64) {
    let mut team_ids = Vec::new();
    for team_number in 1..=2 {
        let team_id: i64 = sqlx::query_scalar(
            "INSERT INTO turnier.teams \
                 (tournament_id, name, name_key, captain_discord_id, created_at, recruitment_status) \
             VALUES ($1, $2, $3, $4, $5, 'open') RETURNING id",
        )
            .bind(tournament_id)
            .bind(format!("Team {team_number}"))
            .bind(format!("team-{team_number}"))
            .bind(123456789012345800_i64 + team_number)
            .bind(now_utc())
            .fetch_one(pool)
            .await
            .expect("insert team");
        team_ids.push(team_id);

        sqlx::query(
            "INSERT INTO turnier.team_members (team_id, discord_id, role, joined_at) \
             VALUES ($1, $2, 'member', $3)",
        )
        .bind(team_id)
        .bind(123456789012345900_i64 + team_number)
        .bind(now_utc())
        .execute(pool)
        .await
        .expect("insert member");
    }

    sqlx::query(
        "INSERT INTO turnier.bracket_matches \
         (tournament_id, round, position, bracket_type, team1_id, team2_id, winner_id, status, on_stream) \
         VALUES ($1, 1, 0, 'winners', $2, $3, $2, 'completed', false)",
    )
    .bind(tournament_id)
    .bind(team_ids[0])
    .bind(team_ids[1])
    .execute(pool)
    .await
    .expect("insert completed match");
}

#[tokio::test]
async fn completed_transition_setzt_status_und_rechnet_punkte() {
    let db = temp_db().await;
    let pool = db.pool().clone();
    let config = test_config();
    let notifier = fake_notifier(pool.clone(), &config);
    let matchmgr = fake_match_manager(pool.clone(), &config);
    let id = insert_tournament(&pool, "T", "bracket", false).await;
    seed_two_team_completed_bracket(&pool, id).await;

    advance_tournament_status(
        &pool,
        &matchmgr,
        &notifier,
        id,
        TournamentStatus::Bracket,
        TournamentStatus::Completed,
        "scheduler",
        None,
    )
    .await
    .expect("advance ok");

    assert_eq!(tournament_status(&pool, id).await, "completed");
    let points: Vec<(i64, i64, i64, i64, i64, Option<i64>)> = sqlx::query_as(
        "SELECT discord_id, total_points, tournaments_played, matches_played, matches_won, best_placement \
         FROM turnier.player_points ORDER BY discord_id",
    )
    .fetch_all(&pool)
    .await
    .expect("points");
    assert_eq!(
        points,
        vec![
            (123456789012345901, 11, 1, 1, 1, Some(1)),
            (123456789012345902, 7, 1, 1, 0, Some(2)),
        ]
    );
}

#[tokio::test]
async fn completed_transition_rollt_status_und_audit_bei_recompute_fehler_zurueck() {
    let db = temp_db().await;
    let pool = db.pool().clone();
    let config = test_config();
    let notifier = fake_notifier(pool.clone(), &config);
    let matchmgr = fake_match_manager(pool.clone(), &config);
    let id = insert_tournament(&pool, "T", "bracket", false).await;
    seed_two_team_completed_bracket(&pool, id).await;

    sqlx::query(
        "INSERT INTO turnier.player_points \
         (discord_id, total_points, tournaments_played, matches_played, matches_won, updated_at) \
         VALUES ($1, 1, 1, 1, 1, $2)",
    )
    .bind(123456789012345999_i64)
    .bind(now_utc())
    .execute(&pool)
    .await
    .expect("insert sentinel points");
    sqlx::query(
        "CREATE OR REPLACE FUNCTION turnier.fail_player_points_delete() RETURNS trigger \
         LANGUAGE plpgsql AS $$ BEGIN RAISE EXCEPTION 'forced recompute failure'; END; $$",
    )
    .execute(&pool)
    .await
    .expect("create failing function");
    sqlx::query(
        "CREATE TRIGGER fail_player_points_delete BEFORE DELETE ON turnier.player_points \
         FOR EACH STATEMENT EXECUTE FUNCTION turnier.fail_player_points_delete()",
    )
    .execute(&pool)
    .await
    .expect("create failing trigger");

    advance_tournament_status(
        &pool,
        &matchmgr,
        &notifier,
        id,
        TournamentStatus::Bracket,
        TournamentStatus::Completed,
        "scheduler",
        None,
    )
    .await
    .expect_err("recompute must fail");

    assert_eq!(tournament_status(&pool, id).await, "bracket");
    assert_eq!(audit_count(&pool, "tournament_auto_advance").await, 0);

    let sentinel = sqlx::query_as::<_, (i64, i64, i64, i64)>(
        "SELECT total_points, tournaments_played, matches_played, matches_won \
         FROM turnier.player_points WHERE discord_id = $1",
    )
    .bind(123456789012345999_i64)
    .fetch_one(&pool)
    .await
    .expect("sentinel points still exist after rollback");
    assert_eq!(sentinel, (1, 1, 1, 1));
}

async fn solo_duel(pool: &turnier_db::Pool, players: i64) -> i64 {
    let id = insert_tournament(pool, "Duell", "registration", false).await;
    sqlx::query(
        "UPDATE turnier.tournaments SET invite_mode = 'solo_only', team_size = 1 WHERE id = $1",
    )
    .bind(id)
    .execute(pool)
    .await
    .expect("solo duel");
    for player in 0..players {
        insert_signup(pool, id, 123_456_789_012_346_000 + player).await;
    }
    id
}

#[tokio::test]
async fn scheduler_weist_1v1_solo_anmeldungen_vor_dem_checkin_zu() {
    let db = temp_db().await;
    let pool = db.pool().clone();
    let config = test_config();
    let notifier = fake_notifier(pool.clone(), &config);
    let matchmgr = fake_match_manager(pool.clone(), &config);
    let id = solo_duel(&pool, 3).await;

    advance_tournament_status(
        &pool,
        &matchmgr,
        &notifier,
        id,
        TournamentStatus::Registration,
        TournamentStatus::Checkin,
        "scheduler",
        None,
    )
    .await
    .expect("advance ok");

    assert_eq!(tournament_status(&pool, id).await, "checkin");
    let (teams, unassigned): (i64, i64) = sqlx::query_as(
        "SELECT (SELECT COUNT(*) FROM turnier.teams WHERE tournament_id = $1), \
                (SELECT COUNT(*) FROM turnier.tournament_signups \
                 WHERE tournament_id = $1 AND team_id IS NULL)",
    )
    .bind(id)
    .fetch_one(&pool)
    .await
    .expect("counts");
    assert_eq!((teams, unassigned), (3, 0));
}

#[tokio::test]
async fn scheduler_haelt_checkin_ohne_teilnehmer_an() {
    let db = temp_db().await;
    let pool = db.pool().clone();
    let config = test_config();
    let notifier = fake_notifier(pool.clone(), &config);
    let matchmgr = fake_match_manager(pool.clone(), &config);
    let duel = solo_duel(&pool, 0).await;
    let team_cup = insert_tournament(&pool, "Teamcup", "registration", false).await;

    for id in [duel, team_cup] {
        let err = advance_tournament_status(
            &pool,
            &matchmgr,
            &notifier,
            id,
            TournamentStatus::Registration,
            TournamentStatus::Checkin,
            "scheduler",
            None,
        )
        .await
        .expect_err("Check-in ohne Teilnehmer bleibt zu");
        assert!(matches!(err, SchedulerError::InvalidTransition(_)), "{err}");
        assert_eq!(tournament_status(&pool, id).await, "registration");
    }
}

#[tokio::test]
async fn scheduler_oeffnet_1v1_checkin_trotz_warteliste() {
    let db = temp_db().await;
    let pool = db.pool().clone();
    let config = test_config();
    let notifier = fake_notifier(pool.clone(), &config);
    let matchmgr = fake_match_manager(pool.clone(), &config);
    let id = solo_duel(&pool, 3).await;
    sqlx::query(
        "INSERT INTO turnier.solo_balance_runs (tournament_id, team_count, team_size) \
         VALUES ($1, 1, 2)",
    )
    .bind(id)
    .execute(&pool)
    .await
    .expect("balance run");
    sqlx::query(
        "INSERT INTO turnier.solo_balance_waitlist (tournament_id, signup_id, discord_id, position) \
         SELECT tournament_id, id, discord_id, 1 FROM turnier.tournament_signups \
         WHERE tournament_id = $1 ORDER BY id DESC LIMIT 1",
    )
    .bind(id)
    .execute(&pool)
    .await
    .expect("waitlist");

    advance_tournament_status(
        &pool,
        &matchmgr,
        &notifier,
        id,
        TournamentStatus::Registration,
        TournamentStatus::Checkin,
        "scheduler",
        None,
    )
    .await
    .expect("advance ok");

    assert_eq!(tournament_status(&pool, id).await, "checkin");
    let (teams, unassigned): (i64, i64) = sqlx::query_as(
        "SELECT (SELECT COUNT(*) FROM turnier.teams WHERE tournament_id = $1), \
                (SELECT COUNT(*) FROM turnier.tournament_signups \
                 WHERE tournament_id = $1 AND team_id IS NULL)",
    )
    .bind(id)
    .fetch_one(&pool)
    .await
    .expect("counts");
    assert_eq!((teams, unassigned), (2, 1));
}
