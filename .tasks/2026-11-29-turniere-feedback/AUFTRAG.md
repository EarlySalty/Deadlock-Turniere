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
