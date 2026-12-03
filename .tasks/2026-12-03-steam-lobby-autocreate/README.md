# Automatic lobby creation: backoff, timeout and organizer notice

Branch `fix/auto-lobby-backoff-20261203`, worktree pair `~/.worktrees/turniere-lobby-backoff-20261203`.

## Goal

Automatic lobby creation (league tick, status transition, next bracket round, admin "Auto-Lobby" trigger) must never send repeated `GC_CREATE_CUSTOM_LOBBY` requests for a match that Steam just rejected, a slow create must not orphan a lobby, and the organizer must see a failed automatic lobby in the admin UI.

Acceptance: a failed create is followed by at most two delayed retries (5 and 15 minutes) and then a stop; one GC-side failure halts the rest of the batch and the remaining tournaments of that scheduler tick; a create that outlived its timeout is adopted (at most 30 minutes old) or left and discarded, never duplicated; the admin match card shows the German notice.

## Cause, four layers

1. Mechanism. `turnier-scheduler` calls `schedule_auto_lobbies_for_tournament` for every running league every 60 s tick. Every pending match without `steam_party_id` got a fresh `GC_CREATE_CUSTOM_LOBBY` task on every tick, whatever happened on the previous tick. A rejected create (`result=5`, seen twice on 2026-11-29 in `steam.steam_tasks`) was therefore resent every minute for every due match. Separately, Turniere waited `create_timeout_seconds = 45` while steam-core can take 12 s create, 20 s join-code wait and 12 s per convar; with two or more convars Turniere gave up, the party was still created and the next tick created a second one.
2. Why it was possible. No attempt memory existed: `steam.steam_tasks` drops the payload on finalize, so a finished task cannot be tied to a match, and Turniere kept no ledger of its own. The create timeout was a flat value, not derived from the work steam-core does.
3. Why nobody noticed. Failures went to `tracing::error!` only; the admin panel showed nothing, so organizers saw "no lobby" without a reason, and the community bot account carried the ban risk silently.
4. Where else. Every automatic entry point shares `auto_create_lobby` now: league tick, status transition (`transition.rs`), next round after a result (`result.rs`), admin auto trigger. Manual "Lobby erstellen" is unthrottled by design but records attempts and adopts late lobbies. Twin outside this repo: steam-core returns an error after the party exists on join-code timeout or convar failure without leaving the party; tracked in `claude-config/orchestrierung/OFFENE-URSACHEN.md`.

## Design

- Attempt ledger in `turnier.audit_log` (`action = 'lobby_create_attempt'`, details carry tournament, match kind, match id, outcome, task id, error, source). No migration.
- `turnier-match/src/lobby_attempts.rs`: `auto_decision` (failure streak 1 waits 5 min, 2 waits 15 min, 3 stops; a created or adopted lobby resets) and the admin notice.
- `lobby.rs`: create timeout = `create_timeout_seconds + create_convar_timeout_seconds * convars` (new config field, default 12, range 1..=120). A timed-out task is checked on the next attempt: still running blocks, DONE within 30 minutes is adopted, older is left via `GC_LOBBY_LEAVE` and recorded as discarded.
- `auto_lobby.rs`: shared `auto_create_lobby` for all automatic paths; Steam-side errors (timeout, rejection, bridge) halt the batch; the scheduler stops the tick.
- Admin `TournamentDetail.auto_lobby_notices`, rendered by `AutoLobbyNotice.tsx` on bracket and group match cards.

## Proof

See the final report in the orchestrator thread: tests on the ionos throwaway DB, gate verdict, deploy proof and the user's manual test.
