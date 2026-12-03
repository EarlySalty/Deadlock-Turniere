use chrono::{DateTime, Duration, Utc};
use serde::Serialize;
use serde_json::{json, Value};
use sqlx::Row;

use turnier_db::Pool;

use crate::kind::MatchKind;
use turnier_core::AutoLobbyNotice;

pub const AUDIT_ACTION: &str = "lobby_create_attempt";
pub const AUTO_MAX_FAILURES: usize = 3;
pub const AUTO_RETRY_DELAY_MINUTES: [i64; AUTO_MAX_FAILURES - 1] = [5, 15];
pub const ATTEMPT_WINDOW_HOURS: i64 = 24;
pub const LATE_LOBBY_MAX_AGE_MINUTES: i64 = 30;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum AttemptOutcome {
    Created,
    Adopted,
    Failed,
    TimedOut,
    Discarded,
}

impl AttemptOutcome {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Created => "created",
            Self::Adopted => "adopted",
            Self::Failed => "failed",
            Self::TimedOut => "timed_out",
            Self::Discarded => "discarded",
        }
    }

    fn parse(value: &str) -> Option<Self> {
        match value {
            "created" => Some(Self::Created),
            "adopted" => Some(Self::Adopted),
            "failed" => Some(Self::Failed),
            "timed_out" => Some(Self::TimedOut),
            "discarded" => Some(Self::Discarded),
            _ => None,
        }
    }

    fn is_failure(self) -> bool {
        matches!(self, Self::Failed | Self::TimedOut)
    }

    fn resets_failures(self) -> bool {
        matches!(self, Self::Created | Self::Adopted)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Attempt {
    pub kind: MatchKind,
    pub match_id: i64,
    pub outcome: AttemptOutcome,
    pub task_id: Option<i64>,
    pub at: DateTime<Utc>,
}

pub struct AttemptRecord<'a> {
    pub tournament_id: i64,
    pub kind: MatchKind,
    pub match_id: i64,
    pub outcome: AttemptOutcome,
    pub task_id: Option<i64>,
    pub error: Option<&'a str>,
    pub source: &'a str,
}

pub async fn record(pool: &Pool, entry: AttemptRecord<'_>) -> sqlx::Result<()> {
    sqlx::query(
        "INSERT INTO turnier.audit_log (action, user_id, details, created_at) \
         VALUES ($1, NULL, $2, now())",
    )
    .bind(AUDIT_ACTION)
    .bind(json!({
        "tournament_id": entry.tournament_id,
        "match_kind": entry.kind.as_str(),
        "match_id": entry.match_id,
        "outcome": entry.outcome.as_str(),
        "task_id": entry.task_id,
        "error": entry.error,
        "source": entry.source,
    }))
    .execute(pool)
    .await?;
    Ok(())
}

pub async fn recent_for_match(
    pool: &Pool,
    kind: MatchKind,
    match_id: i64,
    now: DateTime<Utc>,
) -> sqlx::Result<Vec<Attempt>> {
    load(
        pool,
        json!({ "match_kind": kind.as_str(), "match_id": match_id }),
        now,
    )
    .await
}

pub async fn recent_for_tournament(
    pool: &Pool,
    tournament_id: i64,
    now: DateTime<Utc>,
) -> sqlx::Result<Vec<Attempt>> {
    load(pool, json!({ "tournament_id": tournament_id }), now).await
}

async fn load(pool: &Pool, filter: Value, now: DateTime<Utc>) -> sqlx::Result<Vec<Attempt>> {
    let rows = sqlx::query(
        "SELECT details, created_at FROM turnier.audit_log \
         WHERE action = $1 AND created_at > $2 AND details @> $3 \
         ORDER BY created_at DESC, id DESC",
    )
    .bind(AUDIT_ACTION)
    .bind(now - Duration::hours(ATTEMPT_WINDOW_HOURS))
    .bind(filter)
    .fetch_all(pool)
    .await?;
    Ok(rows
        .into_iter()
        .filter_map(|row| {
            let details: Value = row.try_get("details").ok()?;
            let at: DateTime<Utc> = row.try_get("created_at").ok()?;
            parse_attempt(&details, at)
        })
        .collect())
}

fn parse_attempt(details: &Value, at: DateTime<Utc>) -> Option<Attempt> {
    let kind = match details.get("match_kind")?.as_str()? {
        "bracket" => MatchKind::Bracket,
        "group" => MatchKind::Group,
        _ => return None,
    };
    Some(Attempt {
        kind,
        match_id: details.get("match_id")?.as_i64()?,
        outcome: AttemptOutcome::parse(details.get("outcome")?.as_str()?)?,
        task_id: details.get("task_id").and_then(Value::as_i64),
        at,
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AutoDecision {
    Allowed,
    Wait { until: DateTime<Utc> },
    Stopped,
}

pub fn consecutive_failures(newest_first: &[Attempt]) -> usize {
    newest_first
        .iter()
        .take_while(|attempt| !attempt.outcome.resets_failures())
        .filter(|attempt| attempt.outcome.is_failure())
        .count()
}

pub fn auto_decision(newest_first: &[Attempt], now: DateTime<Utc>) -> AutoDecision {
    let failures = consecutive_failures(newest_first);
    if failures == 0 {
        return AutoDecision::Allowed;
    }
    if failures >= AUTO_MAX_FAILURES {
        return AutoDecision::Stopped;
    }
    let Some(last_failure) = newest_first
        .iter()
        .find(|attempt| attempt.outcome.is_failure())
    else {
        return AutoDecision::Allowed;
    };
    let until = last_failure.at + Duration::minutes(AUTO_RETRY_DELAY_MINUTES[failures - 1]);
    if now < until {
        AutoDecision::Wait { until }
    } else {
        AutoDecision::Allowed
    }
}

pub fn notice(
    kind: MatchKind,
    match_id: i64,
    newest_first: &[Attempt],
    auto_enabled: bool,
    now: DateTime<Utc>,
) -> Option<AutoLobbyNotice> {
    let latest = newest_first.first()?;
    if !latest.outcome.is_failure() {
        return None;
    }
    let reason = match latest.outcome {
        AttemptOutcome::TimedOut => "timeout",
        _ => "rejected",
    };
    let failures = consecutive_failures(newest_first);
    let (state, next_attempt_at) = if !auto_enabled {
        ("failed", None)
    } else {
        match auto_decision(newest_first, now) {
            AutoDecision::Stopped => ("stopped", None),
            AutoDecision::Wait { until } => ("waiting", Some(until)),
            AutoDecision::Allowed => ("waiting", Some(now)),
        }
    };
    Some(AutoLobbyNotice {
        match_kind: kind.as_str(),
        match_id,
        state,
        reason,
        failures,
        max_failures: AUTO_MAX_FAILURES,
        next_attempt_at,
    })
}

pub fn notices(
    newest_first: &[Attempt],
    auto_enabled: bool,
    now: DateTime<Utc>,
) -> Vec<AutoLobbyNotice> {
    let mut keys: Vec<(MatchKind, i64)> = Vec::new();
    for attempt in newest_first {
        let key = (attempt.kind, attempt.match_id);
        if !keys.contains(&key) {
            keys.push(key);
        }
    }
    keys.into_iter()
        .filter_map(|(kind, match_id)| {
            let history: Vec<Attempt> = newest_first
                .iter()
                .filter(|attempt| attempt.kind == kind && attempt.match_id == match_id)
                .cloned()
                .collect();
            notice(kind, match_id, &history, auto_enabled, now)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(minutes: i64) -> DateTime<Utc> {
        DateTime::<Utc>::from_timestamp(1_800_000_000, 0).expect("valid timestamp")
            + Duration::minutes(minutes)
    }

    fn attempt(outcome: AttemptOutcome, minutes: i64) -> Attempt {
        Attempt {
            kind: MatchKind::Group,
            match_id: 7,
            outcome,
            task_id: None,
            at: at(minutes),
        }
    }

    #[test]
    fn rejected_create_is_not_resent_on_the_next_tick() {
        let history = [attempt(AttemptOutcome::Failed, 0)];
        assert_eq!(
            auto_decision(&history, at(1)),
            AutoDecision::Wait { until: at(5) }
        );
        assert_eq!(auto_decision(&history, at(5)), AutoDecision::Allowed);
    }

    #[test]
    fn third_failure_stops_automatic_creation() {
        let history = [
            attempt(AttemptOutcome::TimedOut, 30),
            attempt(AttemptOutcome::Failed, 20),
            attempt(AttemptOutcome::Failed, 0),
        ];
        assert_eq!(auto_decision(&history, at(600)), AutoDecision::Stopped);
    }

    #[test]
    fn success_resets_the_failure_streak() {
        let history = [
            attempt(AttemptOutcome::Failed, 40),
            attempt(AttemptOutcome::Created, 30),
            attempt(AttemptOutcome::Failed, 20),
            attempt(AttemptOutcome::Failed, 0),
        ];
        assert_eq!(consecutive_failures(&history), 1);
        assert_eq!(
            auto_decision(&history, at(41)),
            AutoDecision::Wait { until: at(45) }
        );
    }

    #[test]
    fn discarded_late_lobby_does_not_count_as_failure() {
        let history = [
            attempt(AttemptOutcome::Discarded, 10),
            attempt(AttemptOutcome::TimedOut, 0),
        ];
        assert_eq!(consecutive_failures(&history), 1);
    }

    #[test]
    fn notice_reports_stop_and_wait_states() {
        let stopped = [
            attempt(AttemptOutcome::Failed, 30),
            attempt(AttemptOutcome::Failed, 20),
            attempt(AttemptOutcome::Failed, 0),
        ];
        let notice_stopped = notice(MatchKind::Group, 7, &stopped, true, at(31)).expect("notice");
        assert_eq!(notice_stopped.state, "stopped");
        assert_eq!(notice_stopped.failures, 3);

        let waiting = [attempt(AttemptOutcome::TimedOut, 0)];
        let notice_waiting = notice(MatchKind::Group, 7, &waiting, true, at(1)).expect("notice");
        assert_eq!(notice_waiting.state, "waiting");
        assert_eq!(notice_waiting.reason, "timeout");
        assert_eq!(notice_waiting.next_attempt_at, Some(at(5)));

        assert_eq!(
            notice(MatchKind::Group, 7, &waiting, false, at(1))
                .expect("notice")
                .state,
            "failed"
        );
        assert!(notice(
            MatchKind::Group,
            7,
            &[attempt(AttemptOutcome::Created, 0)],
            true,
            at(1)
        )
        .is_none());
    }
}
