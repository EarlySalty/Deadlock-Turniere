# Tournament signup guards and admin cleanup

## Goal & Scope
- Enforce optional verified Steam linkage (`require_steam_link`) and optional minimum Deadlock rank tier (`min_rank` 1..=11) at all seven public signup/team entry paths while preserving admin create/assign/move overrides and keeping withdrawal/leave unguarded.
- Expose guard settings in admin create/edit flows and public guard badges (hiding guest login when a guard is active; server remains authoritative).
- Consolidate admin participant management onto the Team Builder for all team sizes (including `team_size = 1`), removing duplicate legacy lists while retaining all admin actions.
- Boundaries: P10 and P12 unchanged; no SQL migration in this repository (depends on `EarlySalty/Deadlock-Bots#482`, migration version `20261202160000`, enforced at startup in `turnier-bot/src/main.rs`); no production DB writes, merge, or deployment.

## Key Implementation Decisions (HEAD)
- **Guard contract & transaction order:** All seven public entry routes pre-resolve the fallback rank tier outside the transaction via `resolve_fallback_rank_tier` (which uses `fetch_optional` so missing tournaments still yield 404 inside the locked path, calls `RankResolver::fresh_rank_profile`, and logs `tracing::warn!` before failing closed on resolver errors). Inside the transaction, the tournament row is locked (`FOR UPDATE`), locked eligibility checks run first, and `check_signup_requirements` takes `(tx, tournament_id, participant_id, actor, fallback_tier)` (replacing the earlier per-call TTL parameter design) so self-service and captain-target messages stay distinct and verified Steam rank takes precedence over fallback rank.
- **Authoritative L2 freshness & required trait contract:** `RankResolver::fresh_rank_profile` is a required trait method (no default delegation to stale-tolerant `rank_profile`), implemented on `SteamRankResolver`, `NullResolver`, and `DiscordDownResolver`. `SteamRankResolver::fresh_rank_profile` reads authoritative L2 `cached_at` freshness via `RankCache::lookup_many_l2` with `allow_stale = false`, triggering Discord/bridge refresh when expired and never authorizing entry from expired L2 rows even with a warm L1 cache. Both L2->L1 refill paths (`RankCache::get` and `RankCache::lookup_many`) cap L1 TTL to `clamp_remaining_ttl(remaining_secs, self.ttl)` and evict expired entries.
- **Primary Steam selection:** Verified links order by `primary_account DESC`, newest known update (`NULLS LAST`), and deterministic `steam_id` tie-break. Invalid tier data falls back to the fresh rank resolver or fails closed.
- **Admin & public UI:** Team Builder is used for all team sizes with embedded action selectors; conflicting mutations are blocked while a draft is pending; guest/duplicate/rank/bench indicators and legal captain promotion are preserved; frontend tolerates older payloads omitting optional fields.

## Verification (HEAD)
- Turniere crate formatting: `cargo fmt -p turnier-core -p turnier-steam -p turnier-api -p turnier-bot -p turnier-engine -- --check` passed (exit 0). Note: recursive `cargo fmt --all -- --check` reports unrelated formatting differences in the external `Deadlock-Bots` path dependency (`rust/Cargo.toml`), which is outside this repository and untouched.
- Clippy (touched crates + all targets): `SQLX_OFFLINE=true cargo clippy -p turnier-core -p turnier-steam -p turnier-api -p turnier-bot -p turnier-engine --all-targets -- -D warnings` passed (exit 0).
- Clippy (feature-gated integration tests): `SQLX_OFFLINE=true cargo clippy -p turnier-api --features testing --all-targets -- -D warnings` passed (exit 0).
- Rust unit tests on HEAD:
  - `cargo test -p turnier-core`: 32 passed, 0 failed.
  - `cargo test -p turnier-steam --lib`: 14 passed, 0 failed (including `cache::tests::clamp_remaining_ttl_caps_and_rejects_expired_values`).
  - `cargo test -p turnier-api --lib`: 17 passed, 0 failed.
- Feature-gated Postgres HTTP integration tests (`central_routes.rs`, `--features testing`): compiled and clippy-checked at HEAD (`central_routes.rs` updated to assert `403` on expired L2 with warm L1 and explicit `DiscordDownResolver::fresh_rank_profile`), not re-executed against a live Postgres cluster after the latest cache/trait fix commits (earlier round passed 4/4 `signup_guards` tests against a disposable local PostgreSQL 16 instance with `Deadlock-Bots#482` applied).
- Frontend (unchanged since round 3): lint, 86 tests, TypeScript build, and Vite build passed; visual check in headless Brave was recorded on an earlier commit prior to the backend-only cache/trait fixes.
- `git diff --check`: exit 0. No secrets introduced; no production DB access, merge, or deployment performed.

## Delivery
Branch `feat/turnier-signup-guards-and-admin-cleanup` (PR #36) on `origin/main`. Merge dependency: apply `EarlySalty/Deadlock-Bots#482` migration (`20261202160000`) before deploying this release.
