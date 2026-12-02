# P6 — Steam read-only contract

## Goal and boundaries

Tournament signup, rank resolution and match operations must not enqueue Steam friend requests, friend removals or playtest invites, or mutate Discord server roles. Preserve the explicitly allowed GC lobby/match operations. Scrims, observer, PR #34 and production deployment/data are out of scope.

Acceptance: the bridge rejects all non-allowlisted types before its first database operation; tests exercise the public method with no reachable database and verify all nine production types plus test-only GC_TEST pass the guard. Audit the external rank and Discord mutation paths.

## Baseline and cause

Base: origin/main at 68573fa2168ba5a54b28f1520928e417718dff72.

- Mechanism: turnier-match/src/steam_bridge.rs create_task directly binds any supplied string into INSERT INTO steam.steam_tasks. No validation precedes the query.
- Why possible: the generic bridge takes &str rather than constraining the queue operation; the shared queue supports other services.
- Why unnoticed: current lobby callers use fixed GC strings; existing feature-gated queue tests cover successful enqueue, polling and timeout, not rejected task types. This is a preventive boundary fix, not evidence that an unsolicited request actually occurred.
- Other paths: repository Rust search finds only this production INSERT INTO steam.steam_tasks outside excluded crates. Lobby callers in turnier-match/src/lobby.rs and invite_players_to_lobby use only permitted types.

## Audit

- turnier-steam/src/bridge.rs uses SQLite read_only(true) and SELECT from steam_links and deadlock_subrank_roles. No external writes or task enqueue.
- turnier-steam/src/discord.rs uses GET for guild member role IDs; role_rank.rs calculates rank locally. resolver.rs combines cached, bridge and Discord reads. cache.rs writes only the tournament-owned turnier.rank_cache; this local cache is intentionally preserved.
- turnier-api/src/public/signups.rs, teams.rs and invitations.rs use public/helpers.rs load_rank_input -> rank_resolver.rank_profile; signup/team changes are tournament-owned persistence. No Steam social action.
- turnier-discord/src/notifier.rs uses message, channel, voice movement, proposal and role-member lookup endpoints, not role assignment/removal. paths.rs exposes role create/add/remove constants used by turnier-api/src/internal_scrims.rs only in production; those scrim flows are expressly excluded and unchanged.
- Tournament match tasks flow through the bridge; allowed lobby invites are not Steam friendship or playtest invitations.

No offending external mutation call was found in the audited tournament flows. No live Steam/Discord operations or production database access are needed.

## Validation

- Implemented exact case-sensitive allowlist in create_task before the SQL query, preserving the async API. GC_TEST is compiled only under cfg(test).
- Unit contracts are available without the testing feature or a running database: a closed lazy pool makes all DB access impossible; prohibited types must return InvalidArg on their first future poll, and every permitted type must reach the database operation (PoolClosed). Unknown, empty, whitespace-suffixed and lowercase types are also rejected.
- cargo fmt --all -- --check: PASS after formatting.
- git diff --check: PASS.
- SQLX_OFFLINE=true cargo clippy --workspace --all-targets -- -D warnings: launched, job j-1796223590-5668; exit status unavailable.
- SQLX_OFFLINE=true cargo build --workspace: launched, job j-1796223671-5684; exit status unavailable.
- SQLX_OFFLINE=true cargo test -p turnier-match -p turnier-steam -p turnier-discord: launched, job j-1796223692-5686; exit status unavailable.
- The connector returned asynchronous job IDs but does not expose job_status. Build and tests initially waited for the Cargo build lock. No claim of passing compilation or tests is made.
- gitleaks is unavailable on the host. Manual inspection of the changed source and task notes found no credentials; the test uses only a dummy loopback DSN. Automated secret scan not completed.
- REVIEW_INCONCLUSIVE: no independent reviewer spawned because the maintainer explicitly required a single-agent task. No production runtime checks, production database or real Steam/Discord actions were performed.

## Follow-up review

Self-review requested by the maintainer; no independent agent. Findings and fixes:

- Shared queue isolation: get_task and timeout cancellation previously selected arbitrary task IDs belonging to the primary bot, regardless of type. A misdirected ID could read or cancel an AUTH task owned by another flow. The same allowlist now guards task creation and active-task queries, plus SQL type predicates on result reads and cancellation. An unknown or out-of-scope ID returns TaskNotFound even on immediate timeout. No change to allowed lobby task behavior.
- poll_task_result previously panicked for oversized or infinite durations. Reject non-finite/overflowing timeout values before any DB access. Finite negative timeouts still clamp to zero.
- Test-only GC_TEST is explicitly rejected by the normal library as tested from an integration target. Closed-pool tests check first-poll rejection without DB access, permitted types and invalid timeouts. Feature-gated DB contracts check actual inserts for all allowed types and no read/cancellation/duplicate insert of foreign AUTH tasks.
- Existing result_paths, series_and_lobby, notifier_optout and tasks_db integration targets imported feature-gated test_pool without enabling the testing feature. Their entry points now match the existing explicit testing feature convention; all test bodies are preserved and must be run separately with the feature and disposable Postgres.
- Twin audit: only one production steam_tasks INSERT; its read/timeout/active operations are now guarded. Discord task persistence uses the existing restricted TaskType enum. Generic broker transport is intentionally used by scrim routes and must not be restricted globally; no tournament role mutation callers found. Scrim/observer/PR #34 unchanged.

Follow-up check evidence:

- PASS: cargo fmt --all -- --check; git diff --check.
- PASS: SQLX_OFFLINE=true cargo test -p turnier-match -p turnier-steam (50 passed, including production-library GC_TEST and immediate rejection tests).
- PASS: SQLX_OFFLINE=true cargo test -p turnier-discord --lib (29 passed).
- Original three-crate command revealed a pre-existing dependency mismatch: the local dirty, detached Deadlock-Bots checkout b933716f lacks DiscordPort::send_channel_reply and ChannelReply, both present in its origin/main c7877fc4. The broker contract must not be weakened to match the stale checkout. Verification against an isolated current dependency checkout is attempted separately.
- The provided disposable Timescale test harness requires Docker. Docker API access is denied to the connector. No production DSN was used, and the feature-gated DB tests were not run against production.
- GitGuardian on the first PR commit passed. Manual diff inspection found no credentials. gitleaks remains unavailable.

## Second follow-up review

- Deadline race: the previous timeout branch returned TimedOut even when the cancellation UPDATE affected zero rows because the worker had already completed. Both polling paths now use the same terminal outcome conversion; completion wins over timeout when the worker result is visible. A pending task is still cancelled, a running task is still left alone, and foreign tasks are still inaccessible. Poll sleep is capped to the remaining deadline.
- Discord member lookup interpolated unchecked guild/member IDs into a URL and enabled reqwest's default redirect policy, unlike the already restricted Discord broker. Normalize valid positive IDs with the existing core parser, reject invalid values without HTTP access, and disable redirects. A loopback HTTP contract test verifies the exact two GET member paths and no requests for malformed IDs or redirect destinations.
- Read-only audit repeated across signup, rank and notifier paths. The current sibling Steam worker's GC_LOBBY_INVITE_PLAYER handler uses the GC party invite request directly, without friend/playtest operations. The generic Discord broker is still shared with scrim routes; no in-scope role mutation was found. No changes to the sibling repository, scrims, observer or PR #34.
- PASS: formatting and diff checks; 37 match tests, 14 steam tests (including the HTTP contract), 29 Discord unit tests.
- Docker-independent database validation: initialized a new local PostgreSQL 16 cluster with TimescaleDB and pgvector installed, accessible exclusively via a private Unix socket, with synthetic test roles. No production connection. The first attempt failed during migration because the scratch cluster lacked the expected deadlock role; added a NOLOGIN fixture role in that cluster only.
- PASS: all six feature-gated Steam bridge tests individually on real disposable databases (foreign AUTH tasks cannot be read/cancelled, all allowed tasks are persisted, deadline terminal states, existing worker contract, pending-only timeout, failure/duplicate invite). All temporary databases were dropped by the test harness.
- A targeted library Clippy run was launched (j-1796226420-6114); final exit status must be checked. Workspace validation against the isolated current Deadlock-Bots dependency remains outstanding at this point.

## Final verification (supersedes earlier pending results)

Code commit: 6aaf2770fa63397474e088eeae79e11d98c36b4e. Isolated sibling dependency: Deadlock-Bots origin/main c7877fc4404b9eec64c1e3c08d2f7835dce44775.

| Check | Result |
| --- | --- |
| cargo fmt --all -- --check | PASS |
| SQLX_OFFLINE=true cargo clippy --workspace --all-targets -- -D warnings | PASS, exit 0 |
| SQLX_OFFLINE=true cargo build --workspace | PASS, exit 0 |
| SQLX_OFFLINE=true cargo test -p turnier-match -p turnier-steam -p turnier-discord | PASS, exit 0; 37 + 14 + 31 = 82 tests |
| Steam bridge feature-gated PostgreSQL contracts | PASS, six individual exit-0 runs on a private native PostgreSQL 16 / TimescaleDB cluster |
| git diff --check | PASS |
| GitGuardian secret scan | PASS on code commit 6aaf277 |

The earlier missing Docker permission and stale dependency checkout no longer block the requested checks. The disposable PostgreSQL cluster was stopped, after confirming the harness had dropped all generated test databases. The six Steam bridge database contracts were run with the original local central-db migration checkout; the default three-crate tests, workspace clippy and build were verified with the isolated current dependency. The entire optional testing-feature suite was not run. Existing Cargo manifest warnings (unused fields/dependencies and missing lint inheritance in dependencies) remain outside this task; both requested build and lint commands exited successfully. GitGuardian serves as the automated secret check because gitleaks is unavailable. Independent external review was not performed because of the explicit single-agent constraint; the requested self-review and twin audit were completed. No deployment, merge or production network/database interaction.
