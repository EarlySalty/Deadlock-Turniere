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
