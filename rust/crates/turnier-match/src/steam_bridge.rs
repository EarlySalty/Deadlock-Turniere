use std::time::{Duration, Instant};

use serde_json::Value;
use sqlx::FromRow;
use sqlx::PgPool;
use thiserror::Error;

const PRIMARY_STEAM_ACCOUNT: i16 = 1;

/// Task-Typ für Spieler-Einladungen (`GC_LOBBY_INVITE_PLAYER`).
pub const GC_LOBBY_INVITE_PLAYER: &str = "GC_LOBBY_INVITE_PLAYER";

const ALLOWED_TASK_TYPES: &[&str] = &[
    "GC_CREATE_CUSTOM_LOBBY",
    GC_LOBBY_INVITE_PLAYER,
    "GC_LOBBY_SET_SPECTATOR",
    "GC_LOBBY_READY",
    "GC_LOBBY_START_MATCH",
    "GC_LOBBY_LEAVE",
    "GC_LOBBY_SET_CONVAR",
    "GC_LOBBY_APPLY_CONVARS",
    "GC_GET_MATCH_RESULT",
    #[cfg(test)]
    "GC_TEST",
];

fn validate_task_type(task_type: &str) -> Result<(), BridgeError> {
    if ALLOWED_TASK_TYPES.contains(&task_type) {
        Ok(())
    } else {
        Err(BridgeError::InvalidArg(format!(
            "Nicht erlaubter Steam-Task-Typ: {task_type}"
        )))
    }
}

/// Fehler beim Zugriff auf die Steam-Bridge-DB.
#[derive(Debug, Error)]
pub enum BridgeError {
    /// Ungültiges Argument (z. B. leere `party_id`). Im Original ein `ValueError`
    /// in `invite_players_to_lobby`; in der Praxis unerreichbar, da der Lobby-Flow
    /// nur mit validierter `party_id` aufruft.
    #[error("{0}")]
    InvalidArg(String),

    /// Ein Task wurde nicht gefunden (`RuntimeError(f"Steam task {id} nicht gefunden")`).
    #[error("Steam task {0} nicht gefunden")]
    TaskNotFound(i64),

    /// Persistenz-Fehler auf der Bridge-DB.
    #[error(transparent)]
    Db(#[from] sqlx::Error),
}

/// Ergebnis von [`SteamBridge::poll_task_result`]. Modelliert die zwei
/// Erfolgs-/Fehler-Konventionen des Originals EINHEITLICH als Enum: ein DONE-Task
/// liefert [`TaskOutcome::Done`] (dekodiertes Result-JSON), ein FAILED-Task
/// [`TaskOutcome::Failed`] (kein Fehler!), ein Timeout [`TaskOutcome::TimedOut`].
#[derive(Debug, Clone)]
pub enum TaskOutcome {
    /// Task DONE: das dekodierte Result als JSON-Objekt (leeres Result → `{}`
    /// mit implizitem `success:true` durch den Aufrufer).
    Done(Value),
    /// Task FAILED: Fehlertext (im Original `{success:false, error, task_id}`).
    Failed { task_id: i64, error: String },
    /// Timeout: der Task hat innerhalb des Limits nicht geantwortet.
    TimedOut { task_id: i64, timeout_s: f64 },
}

/// Read+Write-Handle auf die `steam_tasks`-Queue.
pub struct SteamBridge {
    pool: PgPool,
    settings: turnier_config::BridgeConfig,
}

impl SteamBridge {
    pub fn with_settings(pool: PgPool, settings: &turnier_config::BridgeConfig) -> Self {
        Self {
            pool,
            settings: settings.clone(),
        }
    }

    pub fn from_pool(pool: PgPool) -> Self {
        Self::with_settings(pool, &turnier_config::BridgeConfig::default())
    }

    pub async fn create_task(&self, task_type: &str, payload: &Value) -> Result<i64, BridgeError> {
        validate_task_type(task_type)?;

        let task_id = sqlx::query_scalar(
            "INSERT INTO steam.steam_tasks(type, payload, status, bot_account_id)
             VALUES ($1, $2, 'PENDING', $3) RETURNING id",
        )
        .bind(task_type)
        .bind(payload)
        .bind(PRIMARY_STEAM_ACCOUNT)
        .fetch_one(&self.pool)
        .await?;
        tracing::debug!(
            task_id,
            task_type,
            queue = "steam.steam_tasks",
            "Steam task enqueued"
        );
        Ok(task_id)
    }

    pub async fn get_task(&self, task_id: i64) -> Result<Option<TaskRecord>, BridgeError> {
        Ok(sqlx::query_as(
            "SELECT status, result, error FROM steam.steam_tasks
             WHERE id = $1 AND bot_account_id = $2 AND type = ANY($3)",
        )
        .bind(task_id)
        .bind(PRIMARY_STEAM_ACCOUNT)
        .bind(ALLOWED_TASK_TYPES)
        .fetch_optional(&self.pool)
        .await?)
    }

    /// Pollt bis DONE/FAILED oder Timeout. `poll_interval_s` wie im Original 0.5s.
    /// Task verschwindet → [`BridgeError::TaskNotFound`] (im Original `RuntimeError`).
    pub async fn poll_task_result(
        &self,
        task_id: i64,
        timeout_s: f64,
    ) -> Result<TaskOutcome, BridgeError> {
        let invalid_timeout =
            || BridgeError::InvalidArg("Ungültiges Steam-Task-Zeitlimit".to_owned());
        if !timeout_s.is_finite() {
            return Err(invalid_timeout());
        }
        let duration =
            Duration::try_from_secs_f64(timeout_s.max(0.0)).map_err(|_| invalid_timeout())?;
        let deadline = Instant::now()
            .checked_add(duration)
            .ok_or_else(invalid_timeout)?;
        let poll_interval = Duration::from_millis(self.settings.poll_milliseconds);
        loop {
            if Instant::now() >= deadline {
                let cancelled = sqlx::query(
                    "UPDATE steam.steam_tasks SET status = 'FAILED', error = 'Task timed out before claim',
                     updated_at = now(), finished_at = now()
                     WHERE id = $1 AND bot_account_id = $2 AND status = 'PENDING'
                     AND type = ANY($3)",
                )
                .bind(task_id)
                .bind(PRIMARY_STEAM_ACCOUNT)
                .bind(ALLOWED_TASK_TYPES)
                .execute(&self.pool)
                .await?
                .rows_affected() == 1;
                if !cancelled {
                    let task = self
                        .get_task(task_id)
                        .await?
                        .ok_or(BridgeError::TaskNotFound(task_id))?;
                    if let Some(outcome) = task.terminal_outcome(task_id) {
                        return Ok(outcome);
                    }
                }
                tracing::warn!(
                    task_id,
                    timeout_s,
                    cancelled,
                    queue = "steam.steam_tasks",
                    "Steam task timed out"
                );
                return Ok(TaskOutcome::TimedOut { task_id, timeout_s });
            }
            let task = self
                .get_task(task_id)
                .await?
                .ok_or(BridgeError::TaskNotFound(task_id))?;
            if let Some(outcome) = task.terminal_outcome(task_id) {
                return Ok(outcome);
            }
            tokio::time::sleep(
                poll_interval.min(deadline.saturating_duration_since(Instant::now())),
            )
            .await;
        }
    }

    pub async fn has_active_task(
        &self,
        filter: &ActiveTaskFilter<'_>,
    ) -> Result<bool, BridgeError> {
        validate_task_type(filter.task_type)?;
        let mut payload = serde_json::Map::new();
        if let Some(match_id) = filter.match_id {
            payload.insert("match_id".to_string(), Value::from(match_id));
        }
        for (key, value) in [
            ("match_type", filter.match_type),
            ("party_id", filter.party_id),
            ("steam_id", filter.steam_id),
        ] {
            if let Some(value) = value {
                payload.insert(key.to_string(), Value::from(value));
            }
        }
        Ok(sqlx::query_scalar(
            "SELECT EXISTS (SELECT 1 FROM steam.steam_tasks
             WHERE type = $1 AND bot_account_id = $2 AND status IN ('PENDING', 'RUNNING')
             AND ($3 = '{}'::jsonb OR payload @> $3))",
        )
        .bind(filter.task_type)
        .bind(PRIMARY_STEAM_ACCOUNT)
        .bind(Value::Object(payload))
        .fetch_one(&self.pool)
        .await?)
    }

    /// Lädt mehrere Spieler in eine Lobby ein (eindeutige, getrimmte Steam-IDs).
    /// Pro ID: vorhandener aktiver Invite → skipped; sonst Task anlegen + pollen.
    /// Timeout/FAILED → failed-Bucket. Portiert `invite_players_to_lobby`.
    pub async fn invite_players_to_lobby(
        &self,
        party_id: &str,
        steam_ids: &[String],
    ) -> Result<InviteResult, BridgeError> {
        let normalized_party_id = party_id.trim().to_string();
        if normalized_party_id.is_empty() {
            return Err(BridgeError::InvalidArg(
                "party_id ist erforderlich".to_string(),
            ));
        }

        let mut unique_steam_ids: Vec<String> = Vec::new();
        let mut seen = std::collections::HashSet::new();
        for steam_id in steam_ids {
            let normalized = steam_id.trim().to_string();
            if normalized.is_empty() || !seen.insert(normalized.clone()) {
                continue;
            }
            unique_steam_ids.push(normalized);
        }

        let mut result = InviteResult {
            party_id: normalized_party_id.clone(),
            invited: Vec::new(),
            failed: Vec::new(),
            skipped: Vec::new(),
        };

        for steam_id in &unique_steam_ids {
            let active = self
                .has_active_task(&ActiveTaskFilter {
                    task_type: GC_LOBBY_INVITE_PLAYER,
                    party_id: Some(&normalized_party_id),
                    steam_id: Some(steam_id),
                    ..ActiveTaskFilter::new(GC_LOBBY_INVITE_PLAYER)
                })
                .await?;
            if active {
                result.skipped.push(InviteSkipped {
                    steam_id: steam_id.clone(),
                    party_id: normalized_party_id.clone(),
                    reason: "already_active".to_string(),
                });
                continue;
            }

            let payload = serde_json::json!({
                "steam_id": steam_id,
                "party_id": normalized_party_id,
            });
            let task_id = self.create_task(GC_LOBBY_INVITE_PLAYER, &payload).await?;
            match self
                .poll_task_result(task_id, self.settings.invite_timeout_seconds as f64)
                .await?
            {
                TaskOutcome::TimedOut { timeout_s, .. } => {
                    result.failed.push(InviteFailed {
                        steam_id: steam_id.clone(),
                        party_id: normalized_party_id.clone(),
                        task_id,
                        error: format!(
                            "Steam task {task_id} hat innerhalb von {timeout_s}s nicht geantwortet"
                        ),
                    });
                }
                TaskOutcome::Failed { error, .. } => {
                    let err = if error.is_empty() {
                        "Steam invite failed".to_string()
                    } else {
                        error
                    };
                    result.failed.push(InviteFailed {
                        steam_id: steam_id.clone(),
                        party_id: normalized_party_id.clone(),
                        task_id,
                        error: err,
                    });
                }
                TaskOutcome::Done(value) => {
                    result.invited.push(InviteInvited {
                        steam_id: steam_id.clone(),
                        party_id: normalized_party_id.clone(),
                        task_id,
                        result: value,
                    });
                }
            }
        }

        Ok(result)
    }
}

/// Die für den Match-Flow relevanten Felder einer Task-Zeile.
#[derive(Debug, Clone, FromRow)]
pub struct TaskRecord {
    pub status: String,
    pub result: Option<Value>,
    pub error: Option<String>,
}

impl TaskRecord {
    pub(crate) fn terminal_outcome(self, task_id: i64) -> Option<TaskOutcome> {
        if self.status.eq_ignore_ascii_case("DONE") {
            Some(TaskOutcome::Done(
                self.result
                    .unwrap_or_else(|| serde_json::json!({ "success": true })),
            ))
        } else if self.status.eq_ignore_ascii_case("FAILED") {
            Some(TaskOutcome::Failed {
                task_id,
                error: self
                    .error
                    .filter(|error| !error.is_empty())
                    .unwrap_or_else(|| "Steam-Task fehlgeschlagen".to_string()),
            })
        } else {
            None
        }
    }
}

/// Filter für [`SteamBridge::has_active_task`].
#[derive(Debug, Clone)]
pub struct ActiveTaskFilter<'a> {
    pub task_type: &'a str,
    pub match_id: Option<i64>,
    pub match_type: Option<&'a str>,
    pub party_id: Option<&'a str>,
    pub steam_id: Option<&'a str>,
}

impl<'a> ActiveTaskFilter<'a> {
    /// Filter nur nach Typ (alle optionalen Felder leer).
    pub fn new(task_type: &'a str) -> Self {
        Self {
            task_type,
            match_id: None,
            match_type: None,
            party_id: None,
            steam_id: None,
        }
    }
}

/// Ergebnis von [`SteamBridge::invite_players_to_lobby`]. `success` entspricht
/// `not failed` (kein Eintrag in `failed`).
#[derive(Debug, Clone)]
pub struct InviteResult {
    pub party_id: String,
    pub invited: Vec<InviteInvited>,
    pub failed: Vec<InviteFailed>,
    pub skipped: Vec<InviteSkipped>,
}

impl InviteResult {
    /// `true`, solange kein Invite fehlgeschlagen ist (Original-`success`-Feld).
    pub fn success(&self) -> bool {
        self.failed.is_empty()
    }

    /// Wire-Form (`{success, party_id, invited, failed, skipped}`) als JSON.
    pub fn to_value(&self) -> Value {
        serde_json::json!({
            "success": self.success(),
            "party_id": self.party_id,
            "invited": self.invited.iter().map(InviteInvited::to_value).collect::<Vec<_>>(),
            "failed": self.failed.iter().map(InviteFailed::to_value).collect::<Vec<_>>(),
            "skipped": self.skipped.iter().map(InviteSkipped::to_value).collect::<Vec<_>>(),
        })
    }
}

/// Ein erfolgreicher Invite.
#[derive(Debug, Clone)]
pub struct InviteInvited {
    pub steam_id: String,
    pub party_id: String,
    pub task_id: i64,
    pub result: Value,
}

impl InviteInvited {
    fn to_value(&self) -> Value {
        serde_json::json!({
            "steam_id": self.steam_id,
            "party_id": self.party_id,
            "task_id": self.task_id,
            "result": self.result,
        })
    }
}

/// Ein fehlgeschlagener Invite.
#[derive(Debug, Clone)]
pub struct InviteFailed {
    pub steam_id: String,
    pub party_id: String,
    pub task_id: i64,
    pub error: String,
}

impl InviteFailed {
    fn to_value(&self) -> Value {
        serde_json::json!({
            "steam_id": self.steam_id,
            "party_id": self.party_id,
            "task_id": self.task_id,
            "error": self.error,
        })
    }
}

/// Ein übersprungener Invite (bereits aktiver Task).
#[derive(Debug, Clone)]
pub struct InviteSkipped {
    pub steam_id: String,
    pub party_id: String,
    pub reason: String,
}

impl InviteSkipped {
    fn to_value(&self) -> Value {
        serde_json::json!({
            "steam_id": self.steam_id,
            "party_id": self.party_id,
            "reason": self.reason,
        })
    }
}

#[cfg(test)]
mod task_type_contract {
    use super::*;
    use std::future::Future;
    use std::task::{Context, Poll, Waker};

    const ALLOWED_TYPES: &[&str] = &[
        "GC_CREATE_CUSTOM_LOBBY",
        "GC_LOBBY_INVITE_PLAYER",
        "GC_LOBBY_SET_SPECTATOR",
        "GC_LOBBY_READY",
        "GC_LOBBY_START_MATCH",
        "GC_LOBBY_LEAVE",
        "GC_LOBBY_SET_CONVAR",
        "GC_LOBBY_APPLY_CONVARS",
        "GC_GET_MATCH_RESULT",
        "GC_TEST",
    ];

    async fn closed_bridge() -> SteamBridge {
        let pool = sqlx::postgres::PgPoolOptions::new().connect_lazy_with(
            sqlx::postgres::PgConnectOptions::new()
                .host("127.0.0.1")
                .port(1),
        );
        pool.close().await;
        SteamBridge::from_pool(pool)
    }

    #[tokio::test]
    async fn rejects_disallowed_types_before_database_access() {
        let bridge = closed_bridge().await;
        let payload = serde_json::json!({});
        for task_type in [
            "AUTH_SEND_FRIEND_REQUEST",
            "AUTH_REMOVE_FRIEND",
            "AUTH_SEND_PLAYTEST_INVITE",
            "GC_UNKNOWN",
            "gc_lobby_ready",
            "GC_LOBBY_READY ",
            "",
        ] {
            let mut future = std::pin::pin!(bridge.create_task(task_type, &payload));
            let result = future
                .as_mut()
                .poll(&mut Context::from_waker(Waker::noop()));
            assert!(
                matches!(result, Poll::Ready(Err(BridgeError::InvalidArg(_)))),
                "{task_type}: {result:?}"
            );
            let filter = ActiveTaskFilter::new(task_type);
            let mut future = std::pin::pin!(bridge.has_active_task(&filter));
            let result = future
                .as_mut()
                .poll(&mut Context::from_waker(Waker::noop()));
            assert!(
                matches!(result, Poll::Ready(Err(BridgeError::InvalidArg(_)))),
                "{task_type}: {result:?}"
            );
        }
    }

    #[tokio::test]
    async fn invalid_timeouts_are_rejected_without_database_access() {
        let bridge = closed_bridge().await;
        for timeout in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY, f64::MAX] {
            assert!(matches!(
                bridge.poll_task_result(1, timeout).await,
                Err(BridgeError::InvalidArg(_))
            ));
        }
    }

    #[tokio::test]
    async fn allowed_types_reach_database_operation() {
        let bridge = closed_bridge().await;
        let payload = serde_json::json!({});
        assert_eq!(ALLOWED_TASK_TYPES, ALLOWED_TYPES);
        for task_type in ALLOWED_TYPES {
            let result = bridge.create_task(task_type, &payload).await;
            assert!(
                matches!(result, Err(BridgeError::Db(sqlx::Error::PoolClosed))),
                "{task_type}: {result:?}"
            );
        }
    }
}

#[cfg(all(test, feature = "testing"))]
mod tests {
    use super::*;
    use turnier_db::test_pool;

    #[tokio::test]
    async fn central_queue_matches_worker_contract() {
        let db = test_pool().await.expect("central test pool");
        let bridge = SteamBridge::from_pool(db.pool().clone());
        let payload = serde_json::json!({"match_id": 7, "match_type": "bracket"});
        let id = bridge
            .create_task("GC_CREATE_CUSTOM_LOBBY", &payload)
            .await
            .unwrap();
        let row: (String, Value, String, i16) = sqlx::query_as(
            "SELECT type, payload, status, bot_account_id FROM steam.steam_tasks WHERE id=$1",
        )
        .bind(id)
        .fetch_one(db.pool())
        .await
        .unwrap();
        assert_eq!(
            row,
            (
                "GC_CREATE_CUSTOM_LOBBY".into(),
                payload,
                "PENDING".into(),
                1
            )
        );
        assert!(bridge
            .has_active_task(&ActiveTaskFilter {
                match_id: Some(7),
                match_type: Some("bracket"),
                ..ActiveTaskFilter::new("GC_CREATE_CUSTOM_LOBBY")
            })
            .await
            .unwrap());
        assert!(!bridge
            .has_active_task(&ActiveTaskFilter {
                match_id: Some(8),
                ..ActiveTaskFilter::new("GC_CREATE_CUSTOM_LOBBY")
            })
            .await
            .unwrap());
        sqlx::query("UPDATE steam.steam_tasks SET status='DONE', result=$2 WHERE id=$1")
            .bind(id)
            .bind(serde_json::json!({"party_id":"P1","success":true}))
            .execute(db.pool())
            .await
            .unwrap();
        match bridge.poll_task_result(id, 5.0).await.unwrap() {
            TaskOutcome::Done(value) => assert_eq!(value["party_id"], "P1"),
            other => panic!("expected Done, got {other:?}"),
        }
    }

    #[tokio::test]
    async fn all_allowed_types_are_inserted_and_readable() {
        let db = test_pool().await.expect("central test pool");
        let bridge = SteamBridge::from_pool(db.pool().clone());
        let payload = serde_json::json!({"contract": true});
        for task_type in ALLOWED_TASK_TYPES {
            let id = bridge
                .create_task(task_type, &payload)
                .await
                .expect("enqueue");
            let row: (String, Value, String, i16) = sqlx::query_as(
                "SELECT type, payload, status, bot_account_id FROM steam.steam_tasks WHERE id = $1",
            )
            .bind(id)
            .fetch_one(db.pool())
            .await
            .expect("queued row");
            assert_eq!(
                row,
                (
                    task_type.to_string(),
                    payload.clone(),
                    "PENDING".to_owned(),
                    PRIMARY_STEAM_ACCOUNT
                )
            );
            assert!(bridge.get_task(id).await.expect("lookup").is_some());
            assert!(bridge
                .has_active_task(&ActiveTaskFilter::new(task_type))
                .await
                .expect("active lookup"));
        }
    }

    #[tokio::test]
    async fn foreign_social_tasks_cannot_be_read_or_cancelled() {
        let db = test_pool().await.expect("central test pool");
        let bridge = SteamBridge::from_pool(db.pool().clone());
        let payload = serde_json::json!({});
        for task_type in [
            "AUTH_SEND_FRIEND_REQUEST",
            "AUTH_REMOVE_FRIEND",
            "AUTH_SEND_PLAYTEST_INVITE",
        ] {
            let id: i64 = sqlx::query_scalar(
                "INSERT INTO steam.steam_tasks(type, payload, status, bot_account_id)
                 VALUES ($1, $2, 'PENDING', $3) RETURNING id",
            )
            .bind(task_type)
            .bind(&payload)
            .bind(PRIMARY_STEAM_ACCOUNT)
            .fetch_one(db.pool())
            .await
            .expect("seed foreign task");
            assert!(matches!(
                bridge.create_task(task_type, &payload).await,
                Err(BridgeError::InvalidArg(_))
            ));
            assert!(bridge.get_task(id).await.expect("lookup").is_none());
            assert!(matches!(
                bridge.poll_task_result(id, 1.0).await,
                Err(BridgeError::TaskNotFound(missing)) if missing == id
            ));
            assert!(matches!(
                bridge.poll_task_result(id, 0.0).await,
                Err(BridgeError::TaskNotFound(missing)) if missing == id
            ));
            let rows: Vec<(i64, String, Option<String>)> = sqlx::query_as(
                "SELECT id, status, error FROM steam.steam_tasks
                 WHERE type = $1 AND bot_account_id = $2",
            )
            .bind(task_type)
            .bind(PRIMARY_STEAM_ACCOUNT)
            .fetch_all(db.pool())
            .await
            .expect("read unchanged foreign task");
            assert_eq!(rows, vec![(id, "PENDING".to_owned(), None)]);
        }
    }

    #[tokio::test]
    async fn completed_tasks_keep_their_outcome_at_the_deadline() {
        let db = test_pool().await.expect("central test pool");
        let bridge = SteamBridge::from_pool(db.pool().clone());
        let payload = serde_json::json!({});
        for status in ["DONE", "FAILED"] {
            let id = bridge
                .create_task("GC_TEST", &payload)
                .await
                .expect("enqueue");
            sqlx::query(
                "UPDATE steam.steam_tasks SET status = $2, result = $3, error = $4 WHERE id = $1",
            )
            .bind(id)
            .bind(status)
            .bind(serde_json::json!({"success": true}))
            .bind("worker failure")
            .execute(db.pool())
            .await
            .expect("complete task");
            match bridge.poll_task_result(id, 0.0).await.expect("poll result") {
                TaskOutcome::Done(value) if status == "DONE" => {
                    assert_eq!(value, serde_json::json!({"success": true}));
                }
                TaskOutcome::Failed { task_id, error } if status == "FAILED" => {
                    assert_eq!(task_id, id);
                    assert_eq!(error, "worker failure");
                }
                other => panic!("unexpected outcome for {status}: {other:?}"),
            }
            assert_eq!(
                bridge
                    .get_task(id)
                    .await
                    .expect("lookup")
                    .expect("task")
                    .status,
                status
            );
        }
    }

    #[tokio::test]
    async fn timeout_cancels_only_unclaimed_task() {
        let db = test_pool().await.expect("central test pool");
        let bridge = SteamBridge::from_pool(db.pool().clone());
        let id = bridge
            .create_task("GC_TEST", &serde_json::json!({}))
            .await
            .unwrap();
        assert!(
            matches!(bridge.poll_task_result(id, 0.0).await.unwrap(), TaskOutcome::TimedOut { task_id, .. } if task_id == id)
        );
        assert_eq!(bridge.get_task(id).await.unwrap().unwrap().status, "FAILED");
        let running = bridge
            .create_task("GC_TEST", &serde_json::json!({}))
            .await
            .unwrap();
        sqlx::query("UPDATE steam.steam_tasks SET status='RUNNING', started_at=now() WHERE id=$1")
            .bind(running)
            .execute(db.pool())
            .await
            .unwrap();
        assert!(matches!(
            bridge.poll_task_result(running, 0.0).await.unwrap(),
            TaskOutcome::TimedOut { .. }
        ));
        assert_eq!(
            bridge.get_task(running).await.unwrap().unwrap().status,
            "RUNNING"
        );
    }

    #[tokio::test]
    async fn failed_task_returns_failure_and_invites_skip_active_tasks() {
        let db = test_pool().await.expect("central test pool");
        let bridge = SteamBridge::from_pool(db.pool().clone());
        let id = bridge
            .create_task("GC_TEST", &serde_json::json!({}))
            .await
            .unwrap();
        sqlx::query("UPDATE steam.steam_tasks SET status='FAILED', error='failure' WHERE id=$1")
            .bind(id)
            .execute(db.pool())
            .await
            .unwrap();
        assert!(
            matches!(bridge.poll_task_result(id, 5.0).await.unwrap(), TaskOutcome::Failed { error, .. } if error == "failure")
        );
        bridge
            .create_task(
                GC_LOBBY_INVITE_PLAYER,
                &serde_json::json!({"party_id":"P","steam_id":"111"}),
            )
            .await
            .unwrap();
        let result = bridge
            .invite_players_to_lobby("P", &["111".into()])
            .await
            .unwrap();
        assert_eq!(result.skipped.len(), 1);
        assert!(result.success());
    }
}
