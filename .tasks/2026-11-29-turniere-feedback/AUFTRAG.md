# Tournament feedback

Goal: prevent expired-login retry loops and renew active Discord sessions; publish the Discord-maintained rules on the site; improve group standings and the admin tournament selector.

Acceptance: 401 clears the authenticated header and protected views, stops authenticated polling, and offers Discord login. Valid non-guest sessions renew below half their configured lifetime, with matching cookie expiry; expired sessions never renew. Rules are fetched from the configured channel, cached with last-good fallback, rendered on the website and linked from help. Group tables identify the engine's qualifying places, show match results by group and preserve league mode. Admin selector shows next scheduled step and pending reports without per-tournament HTTP calls. Frontend builds, lints and typechecks; touched Rust crates format, lint and test; desktop/mobile Moli evidence inspected. No deployment, push, merge, production DB or sibling modifications.

## Cause: expired login
- Mechanism: user-reported live 401s after session expiry at 15:04 CET, reproduced by the source path: session.rs resolve_session rejects expires_at; Admin.tsx displays a network error; useTournament.ts polls every five seconds.
- Possible: main.tsx retries all errors by default; useAuth.ts caches me for five minutes independently of client.ts authenticated failures; session expiry is fixed at creation.
- Unnoticed: the UI labels 401 as connectivity failure, and the session expiry path lacks an explicit diagnostic. Existing session_db tests check expiration but not renewal or the browser's stale authentication state.
- Twins: client.ts avatar upload has another 401 branch; profile, consent, my tournament status, invitations, observer and admin queries share authentication; free draft lobby uses a separate request path whose 401 can mean an invalid lobby token and must not log out the site user.

## Additional acceptance
- Item 5: enqueue, read and filter Steam tasks in central Postgres `steam.steam_tasks` (primary account); consume the worker's JSONB result. Tests must use the actual central test schema, not SQLite substitutes. No migration, no old-task replay, no production writes.
- Item 6: repair the Discord mutation payload contract across tournament notifications and preserve broker error details; verify against the real local broker router with a fake Discord port.

## Cause: auto-lobby
- Mechanism: journal deadlock-turniere.service, 2026-11-29 16:01:54 CET: tournament 17, match 51, Steam task 918696 timed out after 45 seconds. steam_bridge.rs creates tasks in SQLite with last_insert_rowid, while Deadlock-Steam-Bot's steam-core claims rows from steam.steam_tasks in Postgres by bot_account_id. Central migrations 0003_steam.sql and 2026071130_steam_tasks_bot_account.sql define JSONB, timestamptz, identity and primary account default 1.
- Possible: the old Python bridge was ported without moving the producer to the central queue; AppState::build still opens the legacy SQLite path.
- Unnoticed: bridge and route tests instantiate a private SQLite steam_tasks table and simulate a consumer there; the real producer/consumer schema is never exercised. Production logs report only an eventual timeout rather than the queue mismatch.
- Twins: all MatchManager::run_steam_task calls (create, start, leave, controls, result, scrim result), invite_players_to_lobby and auto-lobby duplicate detection share SteamBridge. turnier-steam's rank reader is a separate read-only SQLite path, not a queue producer; not changed in this package.

## Cause: broker HTTP 400
- Mechanism: journal deadlock-turniere.service, 2026-11-29 16:01:54 CET, 27 POST /internal/master/v1/discord/send-message HTTP 400 responses. notifier.rs send_dm_inner sends only user_id and content; dl-broker handlers.rs begin_action calls payload.rs idempotency_key, which rejects missing header/body key before sending anything.
- Possible: notifier payloads still use the legacy contract; the broker requires explicit per-effect idempotency. Its response now wraps data in result and errors in error.message.
- Unnoticed: broker.rs detail_from_body only accepts error/detail strings, so error.message is lost; mocks accepting arbitrary payloads do not enforce the actual router.
- Twins: create_match_channel, send_match_lobby_info, delete_match_channel, caster DM and caster channel embed omit keys. create_channel_inner and members_list expect flat response fields. Existing routine announcements, lobby announcements, stats, voice moves and scrim outbox effects already carry keys.

## Item 7: roster tooltip clipping
- Mechanism: TeamRosterTooltip renders an absolutely positioned child in a match card with overflow-hidden; BracketColumns also introduces a horizontal scroll clipping ancestor and motion transforms. A tooltip cannot escape this through z-index alone.
- Possible: the shared tooltip was implemented as an in-tree overlay rather than a portal; the original match card styling assumed no overlay would extend outside it.
- Unnoticed: earlier browser checks covered static group and bracket screens, not hover interactions or every populated team slot.
- Twins: BracketMatch (both slots), GroupStandings, MiniGroupPanel (standings plus match cards), and the BracketView mini-group node (previously lacked a roster tooltip). The public team-list cards render full rosters directly and do not consume TeamRosterTooltip.
- Acceptance: body portal, fixed placement, edge clamping, upward flip, keyboard dismissal and cleanup; Moli hover screenshots for every populated live WB/LB/GF slot, plus group and mini-group consumers. No production changes.

### Item 7 verification
- Frontend production build, ESLint and all 66 tests (including four new placement tests): exit 0 on the final opaque-background version.
- Moli against the patched local build with freshly retrieved public tournament data: 1440x900 and 390x900, 60 populated-slot hover checks. Tournament #17: six WB and two LB slots per viewport; both GF slots unpopulated, so the two populated GF slots of completed tournament #11 were tested per viewport. Six group standings and 14 bracket/mini-group tooltip instances per viewport were also checked (#17 and #16 respectively).
- All 60 geometry checks passed: fixed body portal, complete roster, viewport containment, unobstructed hit testing, non-overlap with the trigger. Four placements flipped above.
- Inspected all 60 slot captures using 15 contact sheets of four screenshots; the two initial desktop GF captures were blank despite valid geometry. Both were recaptured separately and their full screenshots opened and inspected successfully. The background is opaque and no roster clipping was visible.
- Evidence: verification/tooltip-final (60 PNGs, evidence.json and contact-00 through contact-14); replacement desktop GF screenshots and geometry in verification/tooltip-gf. Reproducible scripts in verification/. The keyboard-focus probe in Moli returned no linked tooltip; Escape cleared the state but keyboard opening was not independently verified. This does not affect the requested hover acceptance.
- No production write, push, merge or deploy. Integrator owns gate-review and deployment.

SICHTPRUEFUNG[SP-1]: 62 Aufnahmen | 2 mit Befund (durch Neuaufnahme behoben) | Bilder unter verification/tooltip-final und verification/tooltip-gf | angesehen: alle 60 Tooltip-Ausschnitte in contact-00 bis contact-14 sowie 11-GF-1440-01.png und 11-GF-1440-02.png in tooltip-gf.

## Gate R1 correction plan
- Session policy (spec): bounded sliding lifetime for ordinary Discord users; fixed original lifetime for admin/mod and guests, reject missing/future creation timestamps, enforce cap even for rows already extended. Missing new config uses default 30; zero/negative, above 90, cap below idle lifetime reject.
- Documentation (instance): state both privilege and ordinary bounds in KI-A01 and related auth architecture docs.
- Cache (spec, three duplicate findings): single-flight refresh without holding state lock across I/O; cached readers never wait; cold readers share initial result; timeout/failure preserve last good and retry backoff.
- Commit hooks (spec, two findings): four named Ursache layers in each message; reword only and prove trees equal.
- NIT scope: remove sqlite feature, proposal publish key, stable group match ordering; leave remaining NITs as directed.
- Reword proof: 30c58dfbe4923f52540f898db965018b653b74fc -> 27148364e8cf6be9d9c85867ff72a247ee9dd1c9; both tree d4a873ad5bb0337e5d640df89b064e10927fdffe.
- Reword proof: 2e1898e719b827a9ab024f2f00ddfa90a4fb84ef -> 1999f95c1dff12c2113c62d7e1c48a0ee1d9fcac; both tree 56e40dc4d197b1c633c8c7ee8f99b897b457c2da.

### Gate R1 correction evidence
- Session: ordinary Discord users renew below half idle lifetime, capped at created_at plus the validated configurable absolute lifetime; admin/mod and guests never renew. The resolver rejects old/missing/future creation times and guards concurrent expiry writes. Config default 30 days, allowed idle lifetime through 90 days. KI-A01 and architecture updated; docs grep found no other obsolete seven-day session guarantee.
- Cache: state lock is released before awaiting Discord; one detached refresh per window, immediate last-good return, shared cold initialization, retained last-good on failure and retry backoff. Concurrent slow refresh and cold reads covered.
- NITs: removed sqlite feature from turnier-match; stable proposal/channel effect key sent (the sibling route currently ignores extra fields and does not call begin_action, so this is a compatible sender contract, not a claim of server-side key deduplication); both group loaders order scheduled time NULLS LAST then ID, tested in public and admin details. Other NITs intentionally unchanged.
- Verification: full seven-package Rust suite 405 passed; additional focused league_routes, pug_broker_contract and session_db suite 23 passed including the two new NIT regression tests. Final cargo fmt --check and cargo-slot clippy --locked --all-targets --features testing -- -D warnings passed. Two local Clippy attempts reported stale DTO artifacts, despite the fields existing in source and remote tests passing. Refreshing only the unchanged core source mtime forced recompilation; final strict Clippy exit 0. Frontend build, lint, 66 tests passed. git diff --check passed.
- Self-review: checked all shared resolver callers, expiry/cap/role edges, missing timestamp schema and defensive helper, cache state/notification race and failure path, group loader twins and proposal receiver contract. Seven blocking findings logged to the gate-learning ledger (spec 6, instance 1). No production DB, push, merge or deploy.
