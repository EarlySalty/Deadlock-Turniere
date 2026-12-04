use chrono::SubsecRound;
use serde::Serialize;
use serde_json::json;
use sqlx::Row;

use crate::error::MatchResult;
use crate::kind::MatchKind;
use crate::repo;
use crate::MatchManager;

pub const LOBBY_CARD_AUDIT_ACTION: &str = "lobby_ready_card";
pub const LOBBY_CARD_FAILED_AUDIT_ACTION: &str = "lobby_ready_card_failed";

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
pub struct AutoLobbyRun {
    pub active: bool,
    pub created: usize,
    pub failed: usize,
    pub deferred: usize,
    pub skipped: usize,
    pub halted: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CardTrigger {
    SchedulerTick,
    Event,
    AdminRetry,
}

impl CardTrigger {
    fn halts_on_failure(self) -> bool {
        matches!(self, CardTrigger::SchedulerTick)
    }

    fn respects_backoff(self) -> bool {
        !matches!(self, CardTrigger::AdminRetry)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CardStep {
    Posted,
    AlreadyPosted,
    Skipped,
    Failed,
}

impl AutoLobbyRun {
    fn absorb(&mut self, step: CardStep, trigger: CardTrigger) {
        match step {
            CardStep::Posted => self.created += 1,
            CardStep::AlreadyPosted => self.deferred += 1,
            CardStep::Skipped => self.skipped += 1,
            CardStep::Failed => {
                self.failed += 1;
                self.halted = trigger.halts_on_failure();
            }
        }
    }
}

impl MatchManager {
    pub async fn schedule_auto_lobbies_for_tournament(
        &self,
        tournament_id: i64,
        trigger: CardTrigger,
    ) -> MatchResult<AutoLobbyRun> {
        self.schedule_tournament(tournament_id, trigger).await
    }

    pub async fn schedule_due_league_lobbies(
        &self,
        tournament_id: i64,
    ) -> MatchResult<AutoLobbyRun> {
        self.schedule_tournament(tournament_id, CardTrigger::SchedulerTick)
            .await
    }

    async fn schedule_tournament(
        &self,
        tournament_id: i64,
        trigger: CardTrigger,
    ) -> MatchResult<AutoLobbyRun> {
        let mut run = AutoLobbyRun::default();
        if !self.auto_lobby_active(tournament_id).await? {
            return Ok(run);
        }
        run.active = true;

        let bracket_ids: Vec<i64> = sqlx::query(
            "SELECT id FROM turnier.bracket_matches \
             WHERE tournament_id = $1 \
               AND team1_id IS NOT NULL AND team2_id IS NOT NULL \
               AND status IN ('pending', 'checkin') AND steam_party_id IS NULL \
             ORDER BY round, position, id",
        )
        .bind(tournament_id)
        .fetch_all(&self.pool)
        .await?
        .into_iter()
        .map(|r| r.get::<i64, _>("id"))
        .collect();

        let group_ids = self.auto_lobby_group_match_ids(tournament_id).await?;

        let candidates = bracket_ids
            .into_iter()
            .map(|id| (MatchKind::Bracket, id))
            .chain(group_ids.into_iter().map(|id| (MatchKind::Group, id)));
        for (kind, match_id) in candidates {
            let step = self
                .post_lobby_card(tournament_id, kind, match_id, trigger)
                .await?;
            run.absorb(step, trigger);
            if run.halted {
                break;
            }
        }
        Ok(run)
    }

    async fn post_lobby_card(
        &self,
        tournament_id: i64,
        kind: MatchKind,
        match_id: i64,
        trigger: CardTrigger,
    ) -> MatchResult<CardStep> {
        let (Some(notifier), Some(since)) = (self.notifier.as_ref(), self.lobby_cards_since) else {
            return Ok(CardStep::Skipped);
        };
        if lobby_card_posted(&self.pool, kind, match_id).await? {
            return Ok(CardStep::AlreadyPosted);
        }
        let ready_at = match_ready_at(&self.pool, kind, match_id).await?;
        if !ready_at.is_some_and(|ready| ready >= since.trunc_subsecs(6)) {
            return Ok(CardStep::Skipped);
        }
        if trigger.respects_backoff()
            && lobby_card_backing_off(&self.pool, kind, match_id, self.lobby_card_retry_seconds)
                .await?
        {
            return Ok(CardStep::Skipped);
        }
        let m = repo::get_match(&self.pool, kind, tournament_id, match_id).await?;
        let sent = notifier
            .send_lobby_ready_card(
                kind.as_str(),
                tournament_id,
                match_id,
                &m.team1_label(),
                &m.team2_label(),
            )
            .await;
        if let Err(err) = sent {
            tracing::error!(
                tournament_id,
                match_id,
                match_kind = kind.as_str(),
                error = %err,
                "Lobby-Karte nicht gepostet"
            );
            record_lobby_card(
                &self.pool,
                LOBBY_CARD_FAILED_AUDIT_ACTION,
                tournament_id,
                kind,
                match_id,
            )
            .await?;
            return Ok(CardStep::Failed);
        }
        record_lobby_card(
            &self.pool,
            LOBBY_CARD_AUDIT_ACTION,
            tournament_id,
            kind,
            match_id,
        )
        .await?;
        Ok(CardStep::Posted)
    }

    async fn auto_lobby_group_match_ids(&self, tournament_id: i64) -> MatchResult<Vec<i64>> {
        if crate::league::tournament_is_league(&self.pool, tournament_id).await? {
            let now = turnier_core::now_utc();
            let ids = crate::league::due_lobby_match_ids(&self.pool, tournament_id, now).await?;
            return Ok(ids);
        }
        let ids = sqlx::query(
            "SELECT gm.id FROM turnier.group_matches gm \
             JOIN turnier.groups g ON g.id = gm.group_id \
             WHERE g.tournament_id = $1 \
               AND gm.team1_id IS NOT NULL AND gm.team2_id IS NOT NULL \
               AND gm.status IN ('pending', 'checkin') AND gm.steam_party_id IS NULL \
             ORDER BY gm.id",
        )
        .bind(tournament_id)
        .fetch_all(&self.pool)
        .await?
        .into_iter()
        .map(|r| r.get::<i64, _>("id"))
        .collect();
        Ok(ids)
    }

    pub async fn schedule_auto_lobby_for_next_round(
        &self,
        tournament_id: i64,
        completed_match_id: i64,
    ) -> MatchResult<()> {
        if !self.auto_lobby_active(tournament_id).await? {
            return Ok(());
        }

        let next_ids: Vec<i64> = sqlx::query(
            "SELECT id FROM turnier.bracket_matches \
             WHERE tournament_id = $1 \
               AND (source_match1_id = $2 OR source_match2_id = $3) \
               AND team1_id IS NOT NULL AND team2_id IS NOT NULL \
               AND status IN ('pending', 'checkin') AND steam_party_id IS NULL \
             ORDER BY round, position, id",
        )
        .bind(tournament_id)
        .bind(completed_match_id)
        .bind(completed_match_id)
        .fetch_all(&self.pool)
        .await?
        .into_iter()
        .map(|r| r.get::<i64, _>("id"))
        .collect();

        for match_id in next_ids {
            self.post_lobby_card(
                tournament_id,
                MatchKind::Bracket,
                match_id,
                CardTrigger::Event,
            )
            .await?;
        }
        Ok(())
    }

    async fn auto_lobby_active(&self, tournament_id: i64) -> MatchResult<bool> {
        if self.lobby_cards_since.is_none() {
            return Ok(false);
        }
        let row = sqlx::query(
            "SELECT auto_lobby_enabled, is_test FROM turnier.tournaments WHERE id = $1",
        )
        .bind(tournament_id)
        .fetch_optional(&self.pool)
        .await?;
        let Some(row) = row else {
            return Ok(false);
        };
        let is_test = row.get::<bool, _>("is_test");
        let enabled = row.get::<bool, _>("auto_lobby_enabled");
        Ok(!is_test && enabled)
    }
}

async fn lobby_card_posted(
    pool: &turnier_db::Pool,
    kind: MatchKind,
    match_id: i64,
) -> MatchResult<bool> {
    let posted: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM turnier.audit_log WHERE action = $1 AND details @> $2)",
    )
    .bind(LOBBY_CARD_AUDIT_ACTION)
    .bind(json!({"match_kind": kind.as_str(), "match_id": match_id}))
    .fetch_one(pool)
    .await?;
    Ok(posted)
}

async fn match_ready_at(
    pool: &turnier_db::Pool,
    kind: MatchKind,
    match_id: i64,
) -> MatchResult<Option<chrono::DateTime<chrono::Utc>>> {
    let sql = match kind {
        MatchKind::Bracket => {
            "SELECT COALESCE(GREATEST(bm.scheduled_at, s1.played_at, s2.played_at), t.created_at) \
             FROM turnier.bracket_matches bm \
             JOIN turnier.tournaments t ON t.id = bm.tournament_id \
             LEFT JOIN turnier.bracket_matches s1 ON s1.id = bm.source_match1_id \
             LEFT JOIN turnier.bracket_matches s2 ON s2.id = bm.source_match2_id \
             WHERE bm.id = $1"
        }
        MatchKind::Group => {
            "SELECT COALESCE(gm.scheduled_at, t.created_at) \
             FROM turnier.group_matches gm \
             JOIN turnier.groups g ON g.id = gm.group_id \
             JOIN turnier.tournaments t ON t.id = g.tournament_id \
             WHERE gm.id = $1"
        }
    };
    let ready_at: Option<Option<chrono::DateTime<chrono::Utc>>> = sqlx::query_scalar(sql)
        .bind(match_id)
        .fetch_optional(pool)
        .await?;
    Ok(ready_at.flatten())
}

async fn lobby_card_backing_off(
    pool: &turnier_db::Pool,
    kind: MatchKind,
    match_id: i64,
    retry_seconds: u64,
) -> MatchResult<bool> {
    let retry_seconds = i64::try_from(retry_seconds).unwrap_or(i64::MAX);
    let backing_off: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM turnier.audit_log \
         WHERE action = $1 AND details @> $2 \
           AND created_at > now() - make_interval(secs => $3::double precision))",
    )
    .bind(LOBBY_CARD_FAILED_AUDIT_ACTION)
    .bind(json!({"match_kind": kind.as_str(), "match_id": match_id}))
    .bind(retry_seconds)
    .fetch_one(pool)
    .await?;
    Ok(backing_off)
}

async fn record_lobby_card(
    pool: &turnier_db::Pool,
    action: &str,
    tournament_id: i64,
    kind: MatchKind,
    match_id: i64,
) -> MatchResult<()> {
    sqlx::query(
        "INSERT INTO turnier.audit_log (action, user_id, details, created_at) \
         VALUES ($1, NULL, $2, now())",
    )
    .bind(action)
    .bind(json!({
        "tournament_id": tournament_id,
        "match_kind": kind.as_str(),
        "match_id": match_id,
    }))
    .execute(pool)
    .await?;
    Ok(())
}
