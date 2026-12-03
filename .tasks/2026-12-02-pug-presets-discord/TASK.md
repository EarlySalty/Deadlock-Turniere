# PUG presets and Discord sync

Implement the accepted decisions in [PLAN.md](PLAN.md) across Deadlock-Turniere and Deadlock-Bots. The website owns tournament setup and state. Discord mirrors that state and submits the same player and organizer actions through the internal API.

The changes build on the signup guards in Turniere PR #36 and the central migration in Deadlock-Bots PR #482. Production rollout follows those prerequisites and the maintainers' merge process. Existing tournaments retain their team formation behavior. New tournaments default to Auto. Keep overflow on the waitlist and use the existing lobby and hero draft flows.

Acceptance: In an isolated environment, create a quick PUG from a preset and approve a member request using the tournament admin roles. Sign up and check in across the website and Discord, then verify both surfaces converge on the same roster. Verify Auto and captain pick produce two full teams, keep overflow on the waitlist, and create one match without a bracket. Verify a captain can pick on either surface and a timed-out turn selects the available player who leaves the smallest rank-sum gap.

## Root cause record, gate round fixes 2026-12-03

### 1v1 Auto waitlist never ran

- Mechanism: `prepare_checkin_in_tx` and admin `open_checkin` turned every solo signup of a one-player `solo_only` tournament into its own team when check-in opened. Auto and captain pick finalize only balances unassigned signups, so the waitlist path saw zero players and never ran. Reproduced by `auto_single_match_waitlists_overflow_in_one_player_teams`, which now opens check-in through `POST /api/admin/tournaments/{id}/open-checkin` and fails on the old code with 13 teams instead of 0.
- Why possible: the 1v1 pre-assignment predated team formation and keyed only on invite mode and team size. The new formation setting was added beside it without one shared predicate.
- Why unnoticed: the earlier waitlist test seeded signups directly in check-in state and skipped the real open path, so it never met the pre-assigned teams.
- Twins: the scheduler transition (`turnier-scheduler/src/transition.rs`) and admin `open_checkin` both used the old condition; both now call `turnier_engine::pre_assigns_one_player_teams`. `signups.rs` team creation and `solo_balance.rs` manual balance were checked and do not pre-assign. Orga formation keeps pre-assignment (`opening_checkin_leaves_one_player_solos_unassigned_for_ranked_formations`). The moderator copy that promised every 1v1 player a team at check-in (`TournamentManager.tsx` setup hint, `adminWorkflow.ts` registration and check-in steps) now keys on `preAssignsOnePlayerTeams` in `pugSettings.ts`, the frontend mirror of the same predicate, and the PUG workflow steps name the Auto and captain pick finalize instead of the Team-Builder.

### Guest players could not be picked

- Mechanism: `internal_pug/actions.rs` parsed `player_id` with the snowflake deserializer, which rejects ids `<= 0`. Guest players have negative ids, so Discord picks of guests returned `invalid_request`. The Discord pick menu also dropped guests because it only offered values that parsed as mentions.
- Why possible: one id parser served both Discord snowflakes and tournament player ids.
- Why unnoticed: captain pick tests used only Discord members.
- Twins: the Discord menu filter and the pick reply in Deadlock-Bots `pugglue/render.rs` and `handler.rs` (fixed in the same pair). Anchor ids in `anchors.rs` stay snowflakes on purpose.

### Required migration list missed the PUG migration

- Mechanism: `REQUIRED_CENTRAL_DRAFT_MIGRATIONS` listed the draft migration and the first PUG migration only, so the service could start against a database without `20261202170000_turnier_pug_presets`.
- Why possible: the list is maintained by hand when a Turniere change needs a central migration.
- Why unnoticed: test databases always run every central migration.
- Twins: none in this repo; the list is the only startup schema guard.

### Check-in rank refresh failure returned 500

- Mechanism: `checkin_rank_scores` used the live resolver (`rank_profiles`, Discord role lookup included) and mapped any failure to 500, so a Discord outage blocked preview and confirm of Auto and captain pick finalize.
- Why possible: the live refresh was copied from the solo balance route, which had the same mapping.
- Why unnoticed: tests use the default resolver without Discord access, which never errors.
- Fix rule, consistent with the signup guard (which degrades a failed live lookup instead of blocking): on live failure use `cached_rank_profiles` (cache plus Steam bridge, stale entries allowed). Only a failed cache or bridge read still returns 500. Proven by `auto_finalize_uses_cached_ranks_when_live_rank_refresh_fails`, whose resolver fails live and serves distinct cached scores; the test asserts every team member carries its cached score, so a fallback that returns no ranks fails it.
- Twins: `admin/solo_balance.rs` `refreshed_profiles` (preview and apply) now shares `profiles_with_cache_fallback`. The admin random assignment route (`POST /api/admin/tournaments/{id}/assign-random`) now resolves ranks through `profiles_with_cache_fallback` and calls `assign_random_teams_with_profiles`, proven by `assign_random_uses_cached_ranks_when_live_rank_refresh_fails`. The engine helper `assign_random_teams` keeps the live call for engine tests only; no service path reaches it.
