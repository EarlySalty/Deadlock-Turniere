//! `turnier-engine`: die Turnier-Engine, das Herz des Backends.
//!
//! Strikte Trennung in zwei Schichten:
//!
//! - **Reine Algorithmen** (DB-frei, voll unit-testbar): [`engine`] (Slots,
//!   Seed-Reihenfolge, Slot-Verteilung, Snake-Draft, Double-Elim-Mathematik,
//!   Team-Namensvergabe), [`status`] (Modus/Status-Übergänge), [`points`]
//!   (Platzierungs-/Punkte-Logik), [`mini_groups`] (Tiebreaker-Kette,
//!   Punkt-Differenz).
//! - **Persistenz** ([`persist`], sqlx): `generate_bracket`, `generate_groups`,
//!   `generate_group_matches`, `finalize_checkin`, `assign_random_teams`,
//!   `advance_bracket_winner`, `complete_mini_group_round_robin`,
//!   `recalculate_player_points`. Jede öffentliche Operation läuft in EINER
//!   Transaktion; der Audit-Log committet NICHT mehr selbst.
//!
//! Funktional 1:1 zum Python-Original (`backend/tournament/*.py`); bewiesen durch
//! die portierten Paritätstests unter `tests/`. Determinismus über einen
//! injizierbaren [`rand::rngs::StdRng`]; das Python-Modulo `-1 % n` ist überall
//! als `rem_euclid` umgesetzt.

pub mod balance;
pub mod engine;
pub mod error;
pub mod league;
pub mod mini_groups;
pub mod points;
pub mod standings;
pub mod status;

#[cfg(feature = "persist")]
mod persist;
#[cfg(feature = "persist")]
pub use persist::PLAYED_BRACKET_FORMAT_SQL;

pub use error::{TournamentError, TournamentResult};

// Reine API (DB-frei).
pub use engine::groups::auto_num_groups;
pub use engine::naming::{check_team_name, name_key, TeamNamePool, TEAM_NAME_MAX_CHARS};
pub use engine::slots::BracketSlot;
pub use status::{
    determine_tournament_mode, initial_tournament_mode, is_valid_transition,
    is_valid_transition_for_mode, resolve_tournament_mode, valid_next_statuses,
    valid_next_statuses_for_mode, AUTO_GROUP_STAGE_THRESHOLD, PROVISIONAL_AUTO_MODE,
};

// Persistenz-API.
#[cfg(feature = "persist")]
pub use persist::{
    acquire_tournament_schedule_lock, candidate_starts, effective_start, ensure_start_gap,
    mode_undecided, start_gap_message, starts_too_close, MIN_START_GAP_HOURS,
    TOURNAMENT_SCHEDULE_ADVISORY_LOCK_KEY,
};
#[cfg(feature = "persist")]
pub use persist::{
    advance_bracket_winner, assign_random_teams, assign_random_teams_with_profiles,
    build_checkin_snapshot_token, complete_mini_group_round_robin, finalize_checkin,
    generate_bracket, generate_bracket_in_tx, generate_group_matches, generate_group_matches_in_tx,
    generate_groups, generate_groups_in_tx, generate_league_plan_in_tx, league_slot_minutes_in_tx,
    player_standings, pre_assigns_one_player_teams, prepare_checkin_in_tx, previous_waitlist_priority, recalculate_player_points,
    recalculate_player_points_in_tx, reschedule_league_plan_in_tx, unassigned_signup_discord_ids,
    AddedPlayer, CreatedTeam, FinalizeCheckinParams, FinalizeCheckinResult, LeaguePlanSummary,
    NoShuffle, PlayerAggregate, RemovedPlayer, RngShuffler, RosterChange, RosterEntry, SoloOutcome,
    SoloPlan, SoloPlayer, SoloShuffler, TeamOutcome, TeamPlan, TeamWarning,
};
#[cfg(feature = "persist")]
pub use persist::{
    captain_pick_view, completed_pick_sessions_in_checkin, ensure_no_pick_session,
    overdue_pick_sessions, pick_session_state, players_in_view, resolve_overdue_pick,
    submit_captain_pick, CaptainPickView, PickError, PickOutcome, PickPlayerName, PickPoolEntry,
    PickRecord, PickRequest, PickSessionState, PickSource, PickTeamView,
};
#[cfg(feature = "persist")]
pub use persist::{
    insert_signup, insert_team, insert_team_member, lock_tournament_row, NewSignup, NewTeamMember,
};
