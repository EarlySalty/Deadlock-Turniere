# Tournament feedback: verification report

All six requested fixes are implemented on the assigned branch.

1. The shared authenticated API path treats 401 as expired authentication rather than connectivity failure. Protected admin routes unmount and display Discord login. Active Discord sessions renew centrally below half their configured lifetime; the cookie is renewed with the database expiry. Guest sessions retain fixed expiry.
2. The public rules endpoint uses the configured Discord rules channel, a five-minute cache, one-minute failure backoff and last-good fallback. The website renders Markdown with a contents list and separate tournament additions, and help links to the on-site rulebook. Existing configs use the supplied channel as a compatible default.
3. Public group standings display the engine-provided qualifying count, standings and match outcomes grouped together. League mode keeps its own schedule.
4. The admin tournament selector is sticky on desktop, collapsible on mobile and shows state, next scheduled step or match, and pending result reports from the existing list endpoint without N+1 HTTP requests.
5. All Steam task creation, polling and active-task filtering use the central Postgres steam.steam_tasks queue, including JSONB payload/results and primary account 1. Timeout cancels only the producer's own unclaimed task; the Steam worker owns running-task recovery. Legacy rank reads are unchanged. Old SQLite jobs are not replayed.
6. The 27 broker HTTP 400 responses at 16:01:54 CET were on the send-message path; the old notifier omitted the required idempotency key. All affected Discord mutation callers now provide keys and the broker client preserves structured error details. Channel creation and member-list parsing accept the result envelope.

Four-layer root causes and evidence for the three defects are in AUFTRAG.md.

## Verification

- cargo fmt --all -- --check: PASS.
- cargo-slot check --locked (seven touched packages): PASS.
- cargo-slot clippy --locked --all-targets --features testing (seven touched packages) -- -D warnings: PASS after correction.
- test-db-run dlcentral_test_turniere_feedback -- cargo-slot test --locked --features testing (seven touched packages) --no-fail-fast: 399 passed, 1 failed (config omission matrix expected the new backwards-compatible setting to be mandatory). Corrected the matrix and added explicit coverage for default, override and invalid IDs; cargo-slot test --locked -p turnier-config: 35 passed, 0 failed. All other targets passed, including session cookie renewal, real broker router mutations with a fake Discord port, and central Postgres queue tests.
- npm run build, npm run lint, npx tsc -b, npm test: PASS, 62 frontend tests.
- Moli served the built frontend against a local mock API; rules, groups and admin at 1440 and 390 CSS px had no document horizontal overflow. The session expiry scenario rendered the correct message and login button; admin request count stayed 9 to 9 over six seconds.
- Screenshot evidence: verification/rules-{1440,390}.png, rules-detail-{1440,390}.png, groups-{1440,390}.png, groups-detail-{1440,390}.png, admin-{1440,390}.png, expired-390.png. The images were opened and inspected; no blocking layout issue was identified.
- Reproducible local mock/visual scripts: verification/fixture.py and verification/capture.cjs (Moli only).
- git diff --check: PASS.

SICHTPRUEFUNG[SP-1]: 11 Aufnahmen | 0 mit Befund | Bilder unter .tasks/2026-11-29-turniere-feedback/verification | angesehen: rules-1440, rules-390, rules-detail-1440, rules-detail-390, groups-1440, groups-390, groups-detail-1440, groups-detail-390, admin-1440, admin-390, expired-390

## Integration follow-up

No live Discord content or Steam lobby was exercised; external side effects were mocked and database tests used a throwaway database. Verify production bot read access to the rules channel and the turnier database role's permissions on the shared Steam queue at deployment. The configured channel ID and account 1 are based on the supplied channel and existing primary-account worker contract. No migration or historical task replay is included. No push, merge, deploy, restart, production database writes, or sibling edits.
