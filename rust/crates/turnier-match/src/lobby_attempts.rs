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
pub const MATCH_HISTORY_LIMIT: i64 = 20;
pub const TOURNAMENT_HISTORY_LIMIT: i64 = 500;
pub const LATE_LOBBY_MAX_AGE_MINUTES: i64 = 30;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum AttemptOutcome {
    Pending,
    Created,
    Adopted,
    Failed,
    TimedOut,
    Discarded,
}

impl AttemptOutcome {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Pending => "pending",
            Self::Created => "created",
            Self::Adopted => "adopted",
            Self::Failed => "failed",
            Self::TimedOut => "timed_out",
            Self::Discarded => "discarded",
        }
    }

    fn parse(value: &str) -> Option<Self> {
        match value {
            "pending" => Some(Self::Pending),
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

    pub(crate) fn awaits_late_result(self) -> bool {
        matches!(self, Self::Pending | Self::TimedOut)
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
) -> sqlx::Result<Vec<Attempt>> {
    load(
        pool,
        json!({ "match_kind": kind.as_str(), "match_id": match_id }),
        MATCH_HISTORY_LIMIT,
    )
    .await
}

pub async fn recent_for_tournament(pool: &Pool, tournament_id: i64) -> sqlx::Result<Vec<Attempt>> {
    load(
        pool,
        json!({ "tournament_id": tournament_id }),
        TOURNAMENT_HISTORY_LIMIT,
    )
    .await
}

async fn load(pool: &Pool, filter: Value, limit: i64) -> sqlx::Result<Vec<Attempt>> {
    let rows = sqlx::query(
        "SELECT details, created_at FROM turnier.audit_log \
         WHERE action = $1 AND details @> $2 \
         ORDER BY created_at DESC, id DESC \
         LIMIT $3",
    )
    .bind(AUDIT_ACTION)
    .bind(filter)
    .bind(limit)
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
pub enum RetryMode {
    Off,
    OneShot,
    Periodic,
}

pub fn retry_mode(auto_enabled: bool, is_test: bool, running_league: bool) -> RetryMode {
    match (auto_enabled && !is_test, running_league) {
        (false, _) => RetryMode::Off,
        (true, false) => RetryMode::OneShot,
        (true, true) => RetryMode::Periodic,
    }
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
    retry: RetryMode,
    now: DateTime<Utc>,
) -> Option<AutoLobbyNotice> {
    let failures = consecutive_failures(newest_first);
    if failures == 0 {
        return None;
    }
    let latest_failure = newest_first
        .iter()
        .find(|attempt| attempt.outcome.is_failure())?;
    let reason = match latest_failure.outcome {
        AttemptOutcome::TimedOut => "timeout",
        _ => "rejected",
    };
    let (state, next_attempt_at) = match (retry, auto_decision(newest_first, now)) {
        (RetryMode::Off, _) => ("failed", None),
        (_, AutoDecision::Stopped) => ("stopped", None),
        (RetryMode::OneShot, _) => ("failed", None),
        (RetryMode::Periodic, AutoDecision::Wait { until }) => ("waiting", Some(until)),
        (RetryMode::Periodic, AutoDecision::Allowed) => ("waiting", None),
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
    retry: RetryMode,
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
            notice(kind, match_id, &history, retry, now)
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
        let notice = notice(MatchKind::Group, 7, &history, RetryMode::Periodic, at(11))
            .expect("open failure streak stays visible");
        assert_eq!(notice.reason, "timeout");
    }

    #[test]
    fn stop_does_not_expire_with_age() {
        let history = [
            attempt(AttemptOutcome::Failed, 30),
            attempt(AttemptOutcome::Failed, 20),
            attempt(AttemptOutcome::Failed, 0),
        ];
        assert_eq!(
            auto_decision(&history, at(60 * 24 * 30)),
            AutoDecision::Stopped
        );
    }

    #[test]
    fn one_shot_tournaments_never_promise_an_automatic_retry() {
        let history = [attempt(AttemptOutcome::Failed, 0)];
        let notice =
            notice(MatchKind::Bracket, 7, &history, RetryMode::OneShot, at(1)).expect("notice");
        assert_eq!(notice.state, "failed");
        assert_eq!(notice.next_attempt_at, None);
    }

    #[test]
    fn notice_reports_stop_and_wait_states() {
        let stopped = [
            attempt(AttemptOutcome::Failed, 30),
            attempt(AttemptOutcome::Failed, 20),
            attempt(AttemptOutcome::Failed, 0),
        ];
        let notice_stopped =
            notice(MatchKind::Group, 7, &stopped, RetryMode::Periodic, at(31)).expect("notice");
        assert_eq!(notice_stopped.state, "stopped");
        assert_eq!(notice_stopped.failures, 3);

        let waiting = [attempt(AttemptOutcome::TimedOut, 0)];
        let notice_waiting =
            notice(MatchKind::Group, 7, &waiting, RetryMode::Periodic, at(1)).expect("notice");
        assert_eq!(notice_waiting.state, "waiting");
        assert_eq!(notice_waiting.reason, "timeout");
        assert_eq!(notice_waiting.next_attempt_at, Some(at(5)));

        assert_eq!(
            notice(MatchKind::Group, 7, &waiting, RetryMode::Off, at(1))
                .expect("notice")
                .state,
            "failed"
        );
        assert!(notice(
            MatchKind::Group,
            7,
            &[attempt(AttemptOutcome::Created, 0)],
            RetryMode::Periodic,
            at(1)
        )
        .is_none());
    }
}
