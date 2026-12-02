# PUG presets, team formation modes and Discord sync (plan, 2026-12-02)

Status: planning with the user, not started. Supersedes the 2026-11-02 decision "solo-only = manual teams only" (`.tasks/2026-11-02-turnier-ui-pug/GRILLME.md`, section B).

## Goal

The orga starts a PUG or a tournament from a preset in a few clicks, players sign up and get teams without the orga building everything by hand, and the website and Discord show the same state.

## Inventory (looked up on origin/main 68573fa)

- Rank balancer exists: `turnier-engine/src/balance.rs` (snake by rank, waitlist), admin routes `turnier-api/src/admin/solo_balance.rs` (preview/apply/waitlist/availability), button "Solo-Spieler zuweisen".
- Check-in close forms teams from solos automatically except for `InviteMode::SoloOnly` (`turnier-engine/src/persist/checkin.rs`, `fills_from_solos`).
- Presets exist as `tournament_presets` (`turnier-automatik/src/presets.rs`, `PresetForm.tsx`), categories fun/comp, only used by routine proposals (switched off since 2026-11-04). Not used by `CreateTournamentForm.tsx`.
- "Als Vorlage nutzen" exists for archived tournaments only (`ArchivedTournamentView.tsx`).
- No captain player-pick exists. Hero draft snake logic lives in `turnier-draft/src/sequence.rs`.
- Turniere has no Discord interactions; `turnier-discord` only posts outbound. Discord UI and interactions belong to Deadlock-Bots (master bot), see `notifier.rs`.
- Open PRs: #36 signup guards (min rank, Steam link, consolidated Team-Builder, preset fields; needs Deadlock-Bots #482 migration first), #35 Steam lobby-only contract, #34 draft arena/perf (draft, stale since 2026-11-23). Branch `feat/turniere-closeout-11-mcp` (Brain read-only MCP) unmerged.

## Decisions (user, 2026-12-02)

- Team formation is a per-tournament setting for the orga, default **Auto**:
  - Auto: bot balances by rank at check-in close, orga can adjust in the Team-Builder.
  - Captain pick: bot chooses the top-ranked players as captains, captains pick players in turns. Picking works on the website and in Discord, same state. Timeout: bot auto-picks the player that keeps team rank sums closest.
  - Players make teams: existing invite modes.
  - Orga builds: Team-Builder as today.
- Quick PUG = one match, 2 teams, one lobby, optional hero draft, no bracket.
- Starting a PUG: a member requests one (preset + start time only), the orga approves or declines with a button and can adjust afterwards.
- Setup happens on the website first; Discord mirrors it and stays in sync.
- Discord posts go to `#turnier-allgemein` (1565498999241445446) for now.
- Starter presets: Schnelles PUG 6v6, Wochenend-Cup 6v6 Teams, Fun Custom, Ranked PUG (rank gate, needs #36).

## Proposed slices (order)

1. Merge #36 (after Deadlock-Bots #482 is live).
2. Presets in the create form: reuse `tournament_presets`, add missing fields (team formation mode, solo-only, rank gate, Steam link, check-in times, lobby preset, leaderboard exclusion, single-match format). Preset tiles at the top of the create form, details collapsed below. Seed the four starter presets.
3. Team formation setting with Auto as default; Auto for solo-only reuses `balance_players` at check-in close.
4. Single-match PUG format (2 teams, one match) on the tournament engine.
5. Captain pick: backend state machine (captain selection by rank, snake order, timeout auto-pick for balance), website pick board.
6. Discord sync in Deadlock-Bots via the internal API: PUG request with approve/decline for orga, signup embed with Anmelden/Abmelden and live count, check-in, captain pick select menu, team announcement. Posts in `#turnier-allgemein`.

## Answered (user, 2026-12-02)

- Orga for approvals = the same people who can edit tournaments today: `admin_role_ids()` from `turnier-config` (`discord_admin_role_ids` + `discord_tournament_admin_role_ids`). No new role.
- A member may have several open PUG requests, as long as they are for different start times.
- Captain pick timeout: 120 s for now, configurable.
- Leftover players when signups are not divisible by 12: existing waitlist/bench for now; 5v5 fallback is not part of this build.
