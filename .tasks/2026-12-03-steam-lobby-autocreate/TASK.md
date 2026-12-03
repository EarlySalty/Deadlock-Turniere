# Automatic lobby creation: backoff, timeout and organizer notice

Branch `fix/auto-lobby-backoff-20261203`, worktree pair `~/.worktrees/turniere-lobby-backoff-20261203`.

## Goal

Automatic lobby creation (league tick, status transition, next bracket round, mini-group completion, admin "Auto-Lobby" trigger) must never send repeated `GC_CREATE_CUSTOM_LOBBY` requests for a match whose create just failed, a slow create must not leave a duplicate lobby, and the organizer must see a failed automatic lobby in the admin UI.

## Acceptance

- Every create that reached the Steam queue and did not end in a stored lobby leaves one ledger row: rejected, timed out, poll error, reply without party or codes, storage error, match changed (discarded).
- Per match, failures in a row (automatic and manual alike) give: first failure waits 5 minutes, second 15 minutes, third stops automatic creation until a lobby for that match is created or adopted. The stop does not expire with age.
- One-shot triggers try each ready match at most once per trigger. The periodic league tick stops at the first Steam-side failure, so one tick sends at most one failing request.
- Creates for the same match are serialized by a Postgres advisory lock; a second concurrent create is refused before anything is sent to Steam.
- A timed-out create is checked on the next create for that match: still running blocks, a successful DONE within 30 minutes is adopted, a rejected or older one is left via `GC_LOBBY_LEAVE` and recorded as discarded.
- The admin match card shows the German notice; it promises an automatic retry only for running leagues with Auto-Lobby, otherwise it asks for a manual create.
- The admin trigger reports created, failed and skipped matches honestly.

## Cause, four layers

1. Mechanism. `turnier-scheduler` calls the auto-lobby run for every running league every 60 s tick. Every pending match without `steam_party_id` got a fresh `GC_CREATE_CUSTOM_LOBBY` task on every tick, whatever happened on the previous tick. A rejected create (`result=5`, seen twice on 2026-11-29 in `steam.steam_tasks`) was therefore resent every minute for every due match. Separately, Turniere waited a flat `create_timeout_seconds = 45` while steam-core can take 12 s create, 20 s join-code wait and 12 s per convar; with two or more convars Turniere gave up, the party was still created and the next tick created a second one.
2. Why it was possible. No attempt memory existed: `steam.steam_tasks` drops the payload on finalize, so a finished task cannot be tied to a match, and Turniere kept no ledger of its own. The create timeout was a flat value, not derived from the work steam-core does.
3. Why nobody noticed. Failures went to `tracing::error!` only; the admin panel showed nothing, so organizers saw "no lobby" without a reason, and the community bot account carried the ban risk silently.
4. Where else. All automatic entry points go through `auto_create_lobby`: league tick (`loop_runner.rs`, periodic), status transition (`transition.rs`), next round and mini-group completion after a result (`result.rs`), admin trigger (`tournaments.rs`). Manual "Lobby erstellen" is not throttled, but it takes the same lock, records its attempts and adopts late lobbies. Twin outside this repo: steam-core returns an error after the party exists on join-code timeout or convar failure without leaving the party; tracked in `claude-config/orchestrierung/OFFENE-URSACHEN.md`.

## Design

- Attempt ledger in `turnier.audit_log` (`action = 'lobby_create_attempt'`, details carry tournament, match kind, match id, outcome, task id, error, source). No migration. Reads take the newest 20 rows per match and 500 per tournament, without an age window.
- `turnier-match/src/lobby_attempts.rs`: `auto_decision`, `retry_mode` and the admin notice, all based on the failure streak.
- `turnier-match/src/lobby_lock.rs`: per-match `pg_try_advisory_lock` held on one connection for the whole create.
- `lobby.rs`: create timeout = `create_timeout_seconds + create_convar_timeout_seconds * convars`, capped at `stale_task_milliseconds`. New config field `create_convar_timeout_seconds`, default 12, range 1..=120.
- `auto_lobby.rs`: `schedule_auto_lobbies_for_tournament` (one-shot) and `schedule_due_league_lobbies` (periodic, halts on the first Steam-side failure).
- Admin `TournamentDetail.auto_lobby_notices`, rendered by `AutoLobbyNotice.tsx` on bracket and group match cards; `AutoLobbyButton.tsx` reads `deferred` and `halted`.

## Known limits

- A late party from a timed-out create is only checked when another create for that match happens. After a stop, or in a one-shot tournament, it is left on the organizer's next manual create. steam-core leaving its own party on failure is the real fix (OFFENE-URSACHEN row).
- `GC_LOBBY_APPLY_CONVARS` still uses the flat `convars_timeout_seconds`; its per-convar cost in steam-core was not measured.

## Proof

- Tests: `turnier-match` unit tests for the decision and notice rules; `tests/series_and_lobby.rs` drives the real bridge against a fake GC on the throwaway test DB (one-shot run, periodic halt, rejected reply with party, reply without codes, concurrent create).
- Gate, merge, deploy and live proof: recorded in the final report of thread 312a58d1.
- The user's manual test: one-shot tournament with "test" on, two teams without linked Steam IDs, bracket phase, "Lobby erstellen" once, expect an xxx-xxx-xxx code and `GC_CREATE_CUSTOM_LOBBY` DONE, then "Lobby verlassen".
