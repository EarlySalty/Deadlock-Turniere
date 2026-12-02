# Tournament signup guards and admin cleanup

Goal: enforce optional verified Steam linkage and minimum tier 1–11 at every public signup/team entry; expose settings and badges; remove duplicate admin lists while retaining actions.

Boundaries: P10 and P12 unchanged; no migration in this repository; no production DB access, deploy or merge. Admin overrides remain. Single agent.

Acceptance: migration prerequisite EarlySalty/Deadlock-Bots#482; validated create/update DTOs with nullable Patch semantics; all direct and deferred public entry points share a guard; admin create/assign/move overrides work; team builder remains the participant view and retains actions.

## Final gate corrections

Goal: distinguish self-service and captain-target errors, enforce the configured cache TTL, and give locked tournament/team eligibility checks precedence over signup requirements. Acceptance: all seven guard calls specify actor and TTL; expired rank rows cannot authorize entry; the four remaining transaction order defects and both rank-only messages are corrected. No merge or deployment.

Cause evidence: the guard used only the participant ID, so captain responses reused self-service wording; guest rejection combined two independent flags into one message; the fallback SQL omitted cached_at despite the existing RankCache TTL; four callers evaluated requirements before locked status checks. Previous tests expected the same wording for both actors, used only fresh cache rows, and tested the earlier invitation/application authorization races rather than all remaining callers. All seven callers and the frontend guest form are in scope.

## Final gate verification

- All seven callers use the configured TTL and the correct actor; all four remaining locked eligibility sequences precede the guard, including direct-join seat and captain checks. Regression fixtures cover distinct target messages, rank-only guest wording and expired persisted rank rows.
- Turniere-only formatting and git diff whitespace checks pass. The exact recursive cargo fmt check reports existing formatting differences in the linked Deadlock-Bots worktree; no foreign files modified.
- Requested Clippy with warnings denied passes (existing Cargo manifest warnings only); core unit tests: 32 passed. Frontend lint, TypeScript build, Vite build and all 86 tests pass.
- The additional headless Chrome check against isolated local fixtures timed out; no live frontend or production API used. Gitleaks is unavailable; changed lines were inspected manually. Single-agent self-review only.

## Review round 2 scope

Goal: restore the bench badge and prefixed rank field IDs, and prevent signup-guard errors before transactional authorization and status checks. No unrelated changes, merge or deployment.

Evidence: the checked-in JSX contains literal `|` and `-min-rank` values after template interpolation was lost during shell expansion. Earlier frontend checks did not cover those actual expressions. Application acceptance checks the applicant before rechecking captain rights under the tournament lock; the initial precheck masks the race in ordinary unauthorized requests. Invitation acceptance has the same transactional ordering defect. Auto-accept already checks captain and tournament status first. Acceptance: exact JSX key/ID regression tests, an HTTP test with a captain change while the request waits for the tournament lock, and the requested deterministic checks.

## Review round 2 validation

- All Turniere workspace formatting checks without dependency recursion pass; the requested `cargo fmt --all -- --check` still reports unrelated formatting differences in the sibling Deadlock-Bots migration worktree. No external files were modified.
- Requested Clippy with warnings denied passes; existing Cargo manifest warnings remain. Core unit tests: 32 passed.
- Frontend lint, TypeScript build and Vite production build pass; frontend tests: 86 passed. New source-contract tests guard the exact interpolated bench key and both rank field IDs.
- Headless Chrome against an isolated Vite fixture using the actual components: the saved bench player alone has the Ersatz badge; create and edit rank fields have distinct matching label/select IDs. No live API or browser profile used.
- Self-review of all three invitation/application paths: auto-accept authorization was already correct; both acceptance routes now check current authorization, tournament and pending status before checking signup requirements. No new production comments or unwrap calls.
- Feature-gated HTTP integration: all 4 signup_guards tests pass (including both new race regressions) on a disposable private PostgreSQL 16/TimescaleDB instance with the central signup-guard migration. Initial setup needed a persistent foreground server and local deadlock role; no production DB access.
- Git diff whitespace check passes. Gitleaks is unavailable; changed lines manually inspected for secrets.

## Review and fixes

- Recheck invite auto-acceptance and pending application acceptance for the actual target participant, not the captain. Lock the tournament within the same transaction used for registration, so requirements cannot change between check and write.
- Primary verified Steam account wins; newest known update wins within that group, NULL timestamps last and steam_id tie-break deterministic. Invalid tier data falls back to the rank cache or fails closed.
- Do not gate withdrawal or already-enrolled team leave; no new entry occurs.
- Replace legacy team/solo lists with the Team Builder for all team sizes. Additional action selectors retain team deletion, recruiting, replacement, lineup, solo balance and removal without a parallel roster. Prevent conflicting mutations while a draft is pending; preserve guest/duplicate/rank/bench indicators and legal captain promotion.
- Public signup hides guest-login form when either guard is set; server remains authoritative.
- Frontend tolerates older read responses lacking optional fields.

## Validation

- cargo fmt --all -- --check: pass.
- SQLX_OFFLINE=true cargo clippy --workspace --all-targets -- -D warnings: pass.
- SQLX_OFFLINE=true cargo build --workspace: pass.
- cargo test -p turnier-core: 32 pass; cargo test -p turnier-api: 29 pass.
- Feature-gated HTTP integration: both signup_guards tests pass on a disposable PostgreSQL 16/TimescaleDB cluster, using the migration from PR #482. Tests cover guest/unverified/unlinked, missing/below/equal/above rank, primary priority/cache fallback, independent optional flags, invalid 0/12, valid create/update/public DTO, null clear, admin add/assign/move, invite auto-acceptance and pending application/invite recheck. Cluster stopped afterward.
- Feature-gated API Clippy: pass.
- Frontend lint, test (84 pass), build: pass.
- Headless Brave against local built frontend and mocked API: public guard badges, guest restriction, team builder, guest/duplicate/bench markers and absence of legacy lists passed. Extended interactive browser run hit a navigation timeout; no claim of full browser interaction coverage.
- git diff --check: pass; manually inspected changed lines; Gitleaks unavailable. Existing Cargo manifest warnings remain.
- Self-review only, per explicit single-agent task. No independent review claimed. Merge dependency: central migration must be applied before application rollout; do not merge/deploy as part of this task.

## Review round 3

Goal: require central signup-guard migration at startup and use the shared rank resolver before all seven guarded writes. Boundaries: no frontend changes, external migration edits, merge or deployment. Acceptance: startup reports the missing version; resolver results govern fallback on all seven paths, with verified Steam rank taking precedence.

Cause evidence: main.rs only required the older draft migration despite new columns being mandatory. helpers.rs queried persisted TTL independently of the resolver's L1 and refresh policy; four entry routes bypassed rank lookup for existing signups or applications. Earlier tests directly manipulated persisted cache timestamps instead of testing resolver refresh, masking L1/L2 divergence. All seven guard callers are in scope.

The guard uses `RankResolver::fresh_rank_profile`, which reads authoritative L2 `cached_at` freshness (`RankCache::lookup_many_l2`), refills L1 only with remaining TTL (`cached_at + ttl - now()`), triggers automatic Discord/bridge refresh on expiry, and never authorizes entry from an expired L2 row even when L1 was previously warmed. Existing signup/member metadata loading is unchanged. The auto-accept preflight checks captain authorization and only resolves for the auto-accept target; the locked write rechecks eligibility and never reuses a different participant's fallback.

Validation so far: requested Clippy with warnings denied passed; core library tests passed (32); frontend lint, 86 tests, TypeScript build and Vite build passed. Turniere-only formatting and diff whitespace checks passed. Recursive cargo fmt --all -- --check still reports unrelated formatting differences in the linked Deadlock-Bots worktree. No external files were modified. Gitleaks unavailable; changed lines manually inspected. Single-agent review only.
