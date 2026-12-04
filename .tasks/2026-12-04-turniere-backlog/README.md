# Turniere backlog 2026-12-04

Goal: every open Turniere branch is either live or cleaned up.

## Task 1: draft arena, performance, MCP

Sources: PR #34 (feat/draft-arena-ux-20261123), feat/turniere-closeout-03-draft-r2, feat/turniere-closeout-11-mcp.

- r2 supersedes PR #34: range-diff maps all eight PR commits onto r2. The PR's preview-only deploy path was dropped on purpose in r2.
- None of the pulp draft, performance or MCP work was in main (patch-id and range-diff check).
- Branch feat/turniere-backlog-20261204 merges r2 and the MCP branch onto main 895d4c6.

Left out:
- r2's admin roster workspace in ParticipantManager. Main replaced the parallel admin rosters with the Team Builder; the workspace would bring the replaced surface back. Needs a product decision if wanted.

Conflict resolutions:
- Member queries keep main's bench ordering (`is_bench` last) inside the r2 batch query.
- Group matches keep main's `scheduled_at NULLS LAST, id` order; bracket keeps main's explicit columns.
- MCP serves `PublicGroup` and `PublicBracketMatch` so the lobby-access generics from main never leak lobby data.

Checks:
- clippy `--workspace --all-targets -D warnings`: clean.
- Rust tests on the test host: 626 passed, 1 failed. The failure is `turnier-config secrets::tests::child_fifo_contract`, which needs an Infisical snapshot on the host; the crate is unchanged against main.
- Frontend: lint 0, 113/113 tests, build 0.
- Moli at 1440 and 390 px (harness in `.tasks/2026-11-29-turniere-closeout-03/verification/`): no horizontal overflow except the admin page at 390 px, which shows a scroll width of 407 that stays even with the app root removed. Main shows 484 under the same harness, so the branch reduces a pre-existing condition.

## Result

Merged to main:
- cec3ed5 backlog merge (draft arena, performance, MCP adapter). Gate: BLOCK, ALLOW, BLOCK on the hook run, ALLOW.
- 10e056d Dependabot #30 to #33 applied (frontend deps). Gate ALLOW round 1.

Live (deadlock-turniere.service, release 10e056d, preflight pinned to that sha):
- /turnier/, /turnier/17, /turnier/rangliste, /turnier/draft: 200, no JS errors, screenshots checked in Moli at 1366 px.
- /turnier/api/tournaments: 200. Served bundle matches frontend/dist.
- MCP /internal/turnier/v1/mcp: public 404/405, local 401 without internal auth.

PRs: #28 and #29 closed as major bumps; #30 to #33 closed as applied in 10e056d; #34 closed as superseded by cec3ed5.

Kept remote branches (unique work, not patch-equivalent to main): feat/draft-arena-ux-20261123, ci/required-pr-gate-20260924, feat/leo-scrim-orga-algorithm-20260914, feat/turniere-closeout-03-draft, wip/turnier-ui-pug-todo and the sicherung/* backups.

Open gate NITs (not blocking): bracket N+1 queries and blanket 413 on body-read errors in mcp.rs, masked "Team <id>" name collision, duplicate 300 ms constant, admin 407 px scroll width at 390 px.

## Task 4: dl-bot slash command registration (Deadlock-Bots)

- 76aefe6e: missing commands register add-only on every start, drift is logged.
- fd5c946d: drift compares descriptions without line breaks (Discord strips them; false drift on changelog).
- Live release fd5c946d: `created=[] failed=0 drifted=0`. OFFENE-URSACHEN row updated (claude-config 0624461); applying drifted definitions still needs `!master sync`.
