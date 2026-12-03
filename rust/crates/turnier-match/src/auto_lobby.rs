//! Auto-Lobby-Planung: erstellt automatisch Lobbys für spielbereite Matches.
//!
//! Einmalige Auslöser (Phasenwechsel, Folge-Match, Mini-Group-Abschluss,
//! Admin-Knopf) gehen alle Matches durch. Der periodische Liga-Lauf des
//! Schedulers bricht nach der ersten Steam-Ablehnung ab. Jedes Match hat einen
//! eigenen Rückzug aus [`crate::lobby_attempts`]: nach einem Fehlschlag wartet
//! es, nach drei Fehlschlägen in Folge bleibt es aus, bis eine Lobby gelingt.
//! Gated über `tournaments.auto_lobby_enabled` und `is_test`.

use serde::Serialize;
use sqlx::Row;

use crate::error::{MatchResult, SteamTaskError};
use crate::kind::MatchKind;
use crate::lobby::AUTO_SOURCE;
use crate::lobby_attempts::{self, AutoDecision};
use crate::MatchManager;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
pub struct AutoLobbyRun {
    pub active: bool,
    pub created: usize,
    pub failed: usize,
    pub deferred: usize,
    pub halted: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum AutoTrigger {
    OneShot,
    Periodic,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum AutoStep {
    Created,
    Deferred,
    Failed,
    Halted,
}

impl AutoLobbyRun {
    fn absorb(&mut self, step: AutoStep) {
        match step {
            AutoStep::Created => self.created += 1,
            AutoStep::Deferred => self.deferred += 1,
            AutoStep::Failed => self.failed += 1,
            AutoStep::Halted => {
                self.failed += 1;
                self.halted = true;
            }
        }
    }
}

fn halts_batch(err: &SteamTaskError) -> bool {
    matches!(
        err,
        SteamTaskError::Timeout { .. } | SteamTaskError::Failed(_) | SteamTaskError::Bridge(_)
    )
}

impl MatchManager {
    /// Einmaliger Lauf über alle spielbereiten Bracket- und Group-Matches eines
    /// Turniers. Ein Fehler pro Match wird geloggt und gezählt, der Lauf geht
    /// weiter.
    pub async fn schedule_auto_lobbies_for_tournament(
        &self,
        tournament_id: i64,
    ) -> MatchResult<AutoLobbyRun> {
        self.schedule_tournament(tournament_id, AutoTrigger::OneShot)
            .await
    }

    /// Periodischer Lauf des Liga-Schedulers. Stoppt nach der ersten
    /// Steam-Ablehnung, damit ein Tick höchstens eine abgelehnte Anfrage sendet.
    pub async fn schedule_due_league_lobbies(
        &self,
        tournament_id: i64,
    ) -> MatchResult<AutoLobbyRun> {
        self.schedule_tournament(tournament_id, AutoTrigger::Periodic)
            .await
    }

    async fn schedule_tournament(
        &self,
        tournament_id: i64,
        trigger: AutoTrigger,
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
            run.absorb(
                self.auto_create_lobby(tournament_id, kind, match_id, trigger)
                    .await?,
            );
            if run.halted {
                break;
            }
        }
        Ok(run)
    }

    async fn auto_create_lobby(
        &self,
        tournament_id: i64,
        kind: MatchKind,
        match_id: i64,
        trigger: AutoTrigger,
    ) -> MatchResult<AutoStep> {
        let now = turnier_core::now_utc();
        let history = lobby_attempts::recent_for_match(&self.pool, kind, match_id).await?;
        let decision = lobby_attempts::auto_decision(&history, now);
        if decision != AutoDecision::Allowed {
            tracing::info!(
                tournament_id,
                match_id,
                match_kind = kind.as_str(),
                decision = ?decision,
                "Auto-Lobby zurückgestellt"
            );
            return Ok(AutoStep::Deferred);
        }
        match self
            .create_lobby_for_match(kind, tournament_id, match_id, AUTO_SOURCE)
            .await
        {
            Ok(_) => Ok(AutoStep::Created),
            Err(err) => {
                tracing::error!(
                    tournament_id,
                    match_id,
                    match_kind = kind.as_str(),
                    error = %err,
                    "Auto-Lobby fehlgeschlagen"
                );
                if trigger == AutoTrigger::Periodic && halts_batch(&err) {
                    Ok(AutoStep::Halted)
                } else {
                    Ok(AutoStep::Failed)
                }
            }
        }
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

    /// Einmaliger Lauf für die Folge-Matches eines abgeschlossenen
    /// Bracket-Matches. Gated wie oben.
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
            self.auto_create_lobby(
                tournament_id,
                MatchKind::Bracket,
                match_id,
                AutoTrigger::OneShot,
            )
            .await?;
        }
        Ok(())
    }

    /// `true`, wenn das Turnier existiert, kein Test ist und `auto_lobby_enabled`
    /// gesetzt hat. Entspricht dem gemeinsamen Gate beider Funktionen.
    async fn auto_lobby_active(&self, tournament_id: i64) -> MatchResult<bool> {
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
