//! Persistenz fuer automatisch wiederkehrende Turniere und ihre spaetere
//! Einladungs-Kohorte. Versand gehoert bewusst nicht in dieses Modul.

use chrono::{DateTime, Duration, Utc};
use serde_json::json;
use sqlx::PgConnection;
use turnier_core::{
    discord_id_to_string, json::wire_string_to_jsonb, parse_discord_id, TournamentStatus,
};
use turnier_db::Pool;

use crate::{presets::Preset, AutomatikResult};

const ROUTINE_CREATE_LOCK: i64 = i64::from_be_bytes(*b"trnrout1");

/// Vollstaendige Zeitplanung eines Routine-Turniers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RoutineTournamentPlan {
    pub registration_start: DateTime<Utc>,
    pub registration_end: DateTime<Utc>,
    pub checkin_start: DateTime<Utc>,
    pub event_start: DateTime<Utc>,
    pub bracket_start: DateTime<Utc>,
}

/// Ergebnis der idempotenten Turnier-Erzeugung.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EnsuredRoutineTournament {
    pub id: i64,
    pub status: TournamentStatus,
    pub created: bool,
}

/// Ergebnis der idempotenten Vorschlags-Erzeugung.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EnsuredRoutineProposal {
    pub id: i64,
    pub state: String,
    pub created: bool,
}

/// Legt fuer Preset und Startslot hoechstens einen offenen Vorschlag an.
/// Diese Funktion erzeugt ausdruecklich kein Turnier.
pub async fn ensure_routine_proposal(
    pool: &Pool,
    preset: &Preset,
    plan: &RoutineTournamentPlan,
) -> AutomatikResult<EnsuredRoutineProposal> {
    let mut tx = pool.begin().await?;
    sqlx::query("SELECT pg_advisory_xact_lock($1)")
        .bind(ROUTINE_CREATE_LOCK)
        .execute(&mut *tx)
        .await?;

    if let Some((id, state)) = sqlx::query_as::<_, (i64, String)>(
        "SELECT id, state::text FROM turnier.tournament_proposals \
         WHERE preset_id = $1 AND proposed_start = $2 \
           AND state IN ('draft', 'pending_approval', 'approved') \
         ORDER BY id DESC LIMIT 1",
    )
    .bind(preset.id)
    .bind(plan.event_start)
    .fetch_optional(&mut *tx)
    .await?
    {
        tx.commit().await?;
        return Ok(EnsuredRoutineProposal {
            id,
            state,
            created: false,
        });
    }

    let config = json!({
        "revision": 1,
        "name": &preset.name,
        "category": preset.category,
        "team_size": preset.team_size,
        "bracket_format": preset.bracket_format,
        "series_format": preset.series_format,
        "final_series_format": preset.final_series_format,
        "tournament_mode": preset.tournament_mode,
        "tournament_game_mode": preset.tournament_game_mode,
        "match_objective": &preset.match_objective,
        "invite_mode": preset.invite_mode,
        "reminder_offsets": &preset.reminder_offsets,
        "start_reminder_offsets": &preset.start_reminder_offsets,
        "rules": &preset.rules,
        "description": &preset.description_template,
        "registration_start": plan.registration_start,
        "registration_end": plan.registration_end,
        "checkin_start": plan.checkin_start,
        "event_start": plan.event_start,
        "bracket_start": plan.bracket_start,
    });
    let id = sqlx::query_scalar(
        "INSERT INTO turnier.tournament_proposals \
             (preset_id, source, proposed_start, config_json, state, created_at) \
         VALUES ($1, 'bot', $2, $3, 'pending_approval', now()) RETURNING id",
    )
    .bind(preset.id)
    .bind(plan.event_start)
    .bind(config)
    .fetch_one(&mut *tx)
    .await?;
    tx.commit().await?;

    Ok(EnsuredRoutineProposal {
        id,
        state: "pending_approval".to_string(),
        created: true,
    })
}

/// Legt fuer Preset und Startslot hoechstens einen Entwurf an. Der Aufrufer
/// oeffnet ihn anschliessend ueber die bestehende Statusmaschine.
pub async fn ensure_routine_tournament(
    conn: &mut PgConnection,
    preset: &Preset,
    plan: &RoutineTournamentPlan,
) -> AutomatikResult<EnsuredRoutineTournament> {
    let created_by = parse_discord_id(&preset.created_by)
        .map_err(|_| crate::AutomatikError::InvalidNumericId(preset.created_by.clone()))?;
    sqlx::query("SELECT pg_advisory_xact_lock($1)")
        .bind(ROUTINE_CREATE_LOCK)
        .execute(&mut *conn)
        .await?;

    if let Some((id, status)) = sqlx::query_as::<_, (i64, TournamentStatus)>(
        "SELECT id, status FROM turnier.tournaments \
         WHERE source = 'routine' AND preset_id = $1 AND group_phase_start = $2 \
         ORDER BY id LIMIT 1",
    )
    .bind(preset.id)
    .bind(plan.event_start)
    .fetch_optional(&mut *conn)
    .await?
    {
        if status == TournamentStatus::Draft {
            sqlx::query(
                "UPDATE turnier.tournaments SET \
                 name = $1, description = $2, team_size = $3, registration_start = $4, \
                 registration_end = $5, checkin_start = $6, group_phase_start = $7, \
                 bracket_start = $8, bracket_format = $9, invite_mode = $10, \
                 tournament_mode = $11, series_format = $12, reminder_offsets = $13, \
                 tournament_game_mode = $14, rules = $15, final_series_format = $16, \
                 match_objective = $17, start_reminder_offsets = $18, \
                 tournament_mode_auto = false, updated_at = now() \
                 WHERE id = $19 AND status = 'draft'",
            )
            .bind(&preset.name)
            .bind(&preset.description_template)
            .bind(preset.team_size)
            .bind(plan.registration_start)
            .bind(plan.registration_end)
            .bind(plan.checkin_start)
            .bind(plan.event_start)
            .bind(plan.bracket_start)
            .bind(preset.bracket_format)
            .bind(preset.invite_mode)
            .bind(preset.tournament_mode)
            .bind(preset.series_format)
            .bind(wire_string_to_jsonb(preset.reminder_offsets.as_deref()))
            .bind(preset.tournament_game_mode)
            .bind(&preset.rules)
            .bind(preset.final_series_format)
            .bind(&preset.match_objective)
            .bind(wire_string_to_jsonb(
                preset.start_reminder_offsets.as_deref(),
            ))
            .bind(id)
            .execute(&mut *conn)
            .await?;
        }
        return Ok(EnsuredRoutineTournament {
            id,
            status,
            created: false,
        });
    }

    let id = sqlx::query_scalar(
        "INSERT INTO turnier.tournaments \
         (name, status, description, team_size, registration_start, registration_end, \
          checkin_start, group_phase_start, bracket_start, bracket_format, created_by, \
          created_at, updated_at, invite_mode, tournament_mode, series_format, \
          exclude_from_leaderboard, reminder_offsets, tournament_game_mode, \
          auto_lobby_enabled, is_test, rules, final_series_format, match_objective, \
          no_show_grace_minutes, start_reminder_offsets, source, preset_id, team_formation) \
         VALUES ($1, 'draft', $2, $3, $4, $5, $6, $7, $8, $9, $10, now(), now(), \
                 $11, $12, $13, false, $14, $15, true, false, $16, $17, $18, 10, $19, \
                 'routine', $20, \
                 (SELECT p.team_formation FROM turnier.tournament_presets p WHERE p.id = $20)) \
         RETURNING id",
    )
    .bind(&preset.name)
    .bind(&preset.description_template)
    .bind(preset.team_size)
    .bind(plan.registration_start)
    .bind(plan.registration_end)
    .bind(plan.checkin_start)
    .bind(plan.event_start)
    .bind(plan.bracket_start)
    .bind(preset.bracket_format)
    .bind(created_by)
    .bind(preset.invite_mode)
    .bind(preset.tournament_mode)
    .bind(preset.series_format)
    .bind(wire_string_to_jsonb(preset.reminder_offsets.as_deref()))
    .bind(preset.tournament_game_mode)
    .bind(&preset.rules)
    .bind(preset.final_series_format)
    .bind(&preset.match_objective)
    .bind(wire_string_to_jsonb(
        preset.start_reminder_offsets.as_deref(),
    ))
    .bind(preset.id)
    .fetch_one(&mut *conn)
    .await?;
    Ok(EnsuredRoutineTournament {
        id,
        status: TournamentStatus::Draft,
        created: true,
    })
}

/// Liefert die spaetere Outbox-Kohorte: Teilnehmer abgeschlossener Turniere
/// oder Voice-Aktivitaet der letzten 14 Tage, ohne bereits Angemeldete des
/// Zielturniers. Kein Versand und kein Opt-out-Handling an dieser Stelle.
pub async fn load_invitation_candidate_ids(
    pool: &Pool,
    tournament_id: i64,
    guild_id: i64,
    now: DateTime<Utc>,
) -> AutomatikResult<Vec<String>> {
    let voice_since = now - Duration::days(14);
    let rows: Vec<(i64,)> = sqlx::query_as(
        "WITH candidates AS ( \
             SELECT s.discord_id FROM turnier.tournament_signups s \
             JOIN turnier.tournaments t ON t.id = s.tournament_id \
             WHERE t.status IN ('completed', 'archived') \
             UNION \
             SELECT tm.discord_id FROM turnier.team_members tm \
             JOIN turnier.teams team ON team.id = tm.team_id \
             JOIN turnier.tournaments t ON t.id = team.tournament_id \
             WHERE t.status IN ('completed', 'archived') \
             UNION \
             SELECT user_id FROM activity.voice_metadata_events \
             WHERE guild_id = $2 AND occurred_at >= $3 \
             UNION \
             SELECT user_id FROM activity.voice_open_sessions \
             WHERE guild_id = $2 AND (joined_at >= $3 OR updated_at >= $3) \
         ), current_participants AS ( \
             SELECT discord_id FROM turnier.tournament_signups WHERE tournament_id = $1 \
             UNION \
             SELECT tm.discord_id FROM turnier.team_members tm \
             JOIN turnier.teams team ON team.id = tm.team_id \
             WHERE team.tournament_id = $1 \
         ) \
         SELECT discord_id FROM candidates \
         WHERE discord_id NOT IN (SELECT discord_id FROM current_participants) \
         ORDER BY discord_id",
    )
    .bind(tournament_id)
    .bind(guild_id)
    .bind(voice_since)
    .fetch_all(pool)
    .await?;

    Ok(rows
        .into_iter()
        .map(|(id,)| discord_id_to_string(id))
        .collect())
}
