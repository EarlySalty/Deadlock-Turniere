# Tournament signup guards and admin cleanup

## Goal & Boundaries
- **Goal:** Enforce optional verified Steam linkage (`require_steam_link`) and optional minimum Deadlock rank tier (`min_rank` 1..=11) at all seven public signup/team entry paths while preserving admin overrides and unguarded withdrawal/leave; expose settings and public badges; consolidate admin participant management onto the Team Builder for all team sizes without duplicate legacy lists.
- **Boundaries:** P10 and P12 unchanged; no SQL migration in this repository (depends on `EarlySalty/Deadlock-Bots#482`, migration version `20261202160000`, enforced at startup in `turnier-bot/src/main.rs`); no production DB writes, merge, or deployment.
- **Acceptance:** Startup refuses to boot without central migration `20261202160000`; create/update DTOs validate `min_rank` 1..=11 with nullable `Patch` semantics; all seven public entry paths enforce `require_steam_link` and `min_rank` inside locked transactions using `RankResolver::fresh_rank_profile` (authoritative L2 freshness, never authorizing from expired L2 rows even when L1 is warm) while keeping verified Steam rank ahead of fallback rank; admin create/assign/move overrides and unguarded withdrawal/leave continue to work; Team Builder serves all team sizes (including `team_size = 1`) and retains all admin actions.

## Key Implementation Decisions (HEAD)
- **Guard contract & transaction order:** All seven public entry routes pre-resolve the fallback rank tier outside the transaction via `resolve_fallback_rank_tier` (uses `fetch_optional` so missing tournaments still return 404 from the locked path, calls `RankResolver::fresh_rank_profile`, and logs `tracing::warn!` before failing closed on resolver errors). Inside the transaction, the tournament row is locked (`FOR UPDATE`), locked eligibility checks run first, and `check_signup_requirements` takes `(tx, tournament_id, participant_id, actor, fallback_tier)` so self-service and captain-target messages stay distinct and verified Steam rank takes precedence over fallback rank.
- **Authoritative L2 freshness & required trait contract:** `RankResolver::fresh_rank_profile` is a required trait method (no default delegation to stale-tolerant `rank_profile`), implemented explicitly on `SteamRankResolver`, `NullResolver`, and `DiscordDownResolver`. `SteamRankResolver::fresh_rank_profile` reads authoritative L2 `cached_at` freshness via `RankCache::lookup_many_l2` with `allow_stale = false`, triggering Discord/bridge refresh when expired and never authorizing entry from expired L2 rows even with a warm L1 cache. Both L2->L1 refill paths (`RankCache::get` and `RankCache::lookup_many`) cap L1 TTL via `clamp_remaining_ttl(remaining_secs, self.ttl)` and evict expired entries.
- **Primary Steam selection:** Verified links order by `primary_account DESC`, newest known update (`NULLS LAST`), and deterministic `steam_id` tie-break. Invalid tier data falls back to the fresh rank resolver or fails closed.
- **Admin & public UI:** Team Builder is used for all team sizes with embedded action selectors; conflicting mutations are blocked while a draft is pending; guest/duplicate/rank/bench indicators and legal captain promotion are preserved; frontend tolerates older payloads omitting optional fields.

## Verification (HEAD)
- **Formatting (Turniere crates):** `cargo fmt -p turnier-core -p turnier-steam -p turnier-api -p turnier-bot -p turnier-engine -- --check` passed (exit 0). Recursive `cargo fmt --all -- --check` still reports unrelated formatting diffs in the external `Deadlock-Bots` path dependency (`rust/Cargo.toml`), which is outside this repository and untouched.
- **Clippy (touched crates + all targets):** `SQLX_OFFLINE=true cargo clippy -p turnier-core -p turnier-steam -p turnier-api -p turnier-bot -p turnier-engine --all-targets -- -D warnings` passed (exit 0).
- **Clippy (feature-gated integration tests):** `SQLX_OFFLINE=true cargo clippy -p turnier-api --features testing --all-targets -- -D warnings` passed (exit 0).
- **Rust unit tests executed on HEAD:**
  - `cargo test -p turnier-core`: 32 passed, 0 failed.
  - `cargo test -p turnier-steam --lib`: 14 passed, 0 failed (including `cache::tests::clamp_remaining_ttl_caps_and_rejects_expired_values`).
  - `cargo test -p turnier-api --lib`: 17 passed, 0 failed.
- **Feature-gated Postgres HTTP integration tests (`central_routes.rs`, `--features testing`) — NOT YET EXECUTED AT HEAD:**
  - HEAD contains **6 `signup_guards` tests** (`central_routes.rs:2752, 3053, 3124, 3188, 3336, 3372`).
  - Only the earlier 4/4 subset ran in a pre-round-3 disposable PostgreSQL 16 run (prior to `7bba3b7`, `2b2e2c4`, `ef385cd`, and `6b24e53`).
  - The expired-rank regression tests `signup_guards_refresh_expired_rank_on_all_entry_paths` (`3188`, added in `7bba3b7`) and `signup_guards_reject_expired_rank_cache_when_discord_returns_no_rank` (`3336`, added in `2b2e2c4`), as well as the updated warm-L1/expired-L2 `403` assertion (`2995`), have **never been executed against a live PostgreSQL database** in any round so far — they have only been compiled and clippy-checked at HEAD.
  - Before merge/deploy, run all 6 tests against a disposable Postgres database with `EarlySalty/Deadlock-Bots#482` applied: `SQLX_OFFLINE=true cargo test -p turnier-api --features testing --test central_routes signup_guards`.
- **Frontend (unchanged since round 3):** lint, 86 tests, TypeScript build, and Vite build passed; earlier headless Brave check was taken prior to the backend-only cache/trait fix commits.
- **Whitespace & secret check:** `git diff --check` exited 0. `gitleaks` is unavailable in this environment, so no automated secret scan ran; changed lines were inspected manually for secrets. No production DB access, merge, or deployment performed.

## Delivery
Branch `feat/turnier-signup-guards-and-admin-cleanup` (PR #36) on `origin/main`. Merge dependency: apply `EarlySalty/Deadlock-Bots#482` migration (`20261202160000`) before deploying this release.
