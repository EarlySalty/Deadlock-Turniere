# Gate retro, package 03 (draft arena, perf, Teams tab)

Branch `feat/turniere-closeout-03-draft-r2`, base `origin/main`.

## Why four rounds

| Round | Head | Blocking | Kind |
|---|---|---|---|
| 1 | 6ee0cd8 | 14 | New findings: overlaps, sticky header, lazy routes, English poster copy |
| 2 | 34af04d | 4 | Incomplete fixes from round 1 (countdown colour, slogan overlap, admin columns) |
| 3 | ef6c502 | 15 | Stale perf doc counts plus long names without spaces overflowing; each name site had been fixed one by one |
| 4 | c39920e (reworded to 952c4de) | 7 | Regressions caused by the round-3 fix: moving the pulp CSS into `layer(components)` turned roster rules dead against Tailwind utilities, plus the commit had no `Ursache:` block |

Main driver: rounds 3 and 4 fixed symptoms per site (one name, one rule) instead of the class. The global wrap rule and the layer move were the class fix, but nobody checked which layered declarations the move silently disabled. `probe.js` now lists every layered declaration that does not reach the computed style and names the winning rule, so this class is checked mechanically.

## Triage of the round-4 findings

Blocking (hook):

- REAL, fixed in 952c4de: c39920e had no `Ursache:` block. The commit message was reworded (tree unchanged); `missing_ursache_layers` returns no gaps for every non-merge commit.
- REAL, fixed in 706c569: roster-pulp.css:76 member row rule lost to `rounded-md bg-white/5` (Tournament.tsx:905). The utilities are gone; computed radius 0 and the pulp background now apply.
- REAL, fixed in 706c569: roster-pulp.css:81 `.dl-roster__team button` lost to Button `rounded-lg` (Tournament.tsx:927, 931, ParticipantManager team cards). Dead rule removed; buttons keep the Button component style everywhere.
- REAL, fixed in 706c569 and this pass: loadtest doc root-cause twins (stale run statements). The doc carries a dated 29.11. block with the current counts; the 28.11. block stays as history with its own date and merge base.

Low weight and unit notes:

- REAL, fixed in this pass: double padding in team cards (outer `p-5` or `p-4 sm:p-5` plus inner `p-5`) at Tournament.tsx and ParticipantManager.tsx (solo pool and team cards). Inner padding removed.
- REAL, fixed in this pass: two reds on one draft screen. BanStempel, RotesX and LobbyBox used `#ef4444` while farben.ts and draft.css use `#c85e4d`. They now use `--draft-rot` or `ROT`; the framer keyframes use `mitAlpha(ROT, …)` from farben.ts. Gold literals in LobbyBox and DraftHintergrund use `--draft-gold`. A test walks every draft component plus DraftBoard and DraftLobbyNeu and forbids palette hex or rgba literals outside farben.ts.
- REAL, fixed in 706c569: `npm test 73/73` statement for HEAD. Current block states the counts of the merged state.
- REAL, fixed in 706c569: "1 Teams" in the admin roster header, now `pluralize`.
- REAL, fixed in 706c569: `aria-label` on a generic div in HeroLeiste, now `role="group"`.
- REAL, fixed in this pass: `.draft-waiting-screen button { border-radius: 0 }` overrode `.draft-knopf` only on the waiting screen. The screen rule now excludes `.draft-knopf`, so KopierKnopf looks the same on both screens.
- REAL, fixed in this pass: global `overflow-wrap:anywhere` could split short Leitstand labels ("Match N", "Runde N", "Stream"). They are `whitespace-nowrap`, the row wraps between labels instead. Standings, bracket, admin and draft pages were checked in Moli at 390 and 1440 px with 40-character names: no mid-word split of short labels, no horizontal overflow.
- REAL, fixed in this pass: bench script defaulted to `both` and so hit production without an explicit choice. Default is now `local`; production needs `public` or `both`.
- REAL, fixed in this pass: bench route hard-coded to tournament 17. The id is an optional third argument; without it the script takes the first tournament from `/api/tournaments` of the chosen target and stops with a clear message if there is none.
- REAL, fixed in this pass: garbled stop message. It now names target, route, error count, p95 and the 300 ms limit.
- REAL, fixed in this pass: test title claimed "ein Join statt sechs Queries"; renamed to what the handler does.
- REAL, fixed in this pass: Server-Timing privacy test only checked type names. It now also asserts that the logging part of `server_timing` logs `route = %route` and never the URI or path.
- REAL, fixed in this pass: draft lobby copy said the code comes from the organiser. Private scrims have no organiser; copy now says the other captain sends the room code, and "Einladungscode" is unified to "Raum-Code".
- REAL, fixed in this pass: platform audit said details poll every 5 s only while waiting. Doc now lists all open states (waiting, pairing, degraded, error).
- REAL (upgraded after the second opinion), fixed in this pass: slow-request thresholds 300/100 ms as bare literals in app.rs and the bench script. Now named constants `SLOW_REQUEST_MS`, `PREFERRED_REQUEST_MS` in app.rs and `P95_LIMIT_MS` in the bench; the contract test checks the constants. Moving them into turnier-config would be a feature and stays out of scope.
- TRIVIA, moot after merging main: `buffered(3)`, `buffered(2)`, `buffered(4)`, `buffer_unordered(4)` and the parallel Discord rank burst. main cd28f52 replaced these streams with batch loading; none of these calls exist at HEAD (`admin/loaders.rs` and `resolver.rs` are not in the branch diff any more).
- TRIVIA, out of branch scope: admin `load_teams_for_tournament` versus public one. The admin loader at HEAD is main's version, untouched by this branch. Goes to the repo-review backlog.
- TRIVIA: profile integration test does not assert `discord_avatar`. The LATERAL join runs in the existing profile test (a broken join fails the query); only the column value is unasserted. No test mandate, no observed defect.
- TRIVIA: "no Sichtprüfung project registered". Covered by the Moli harness in `verification/` (README lists commands and results).
- TRIVIA: unit notes `stale_state`, `empty`, `error_path` on files without a concrete failure named (draft-pulp.css, roster-pulp.css, farben.ts, HeroLeiste, handleAddReplacement, performance-contracts, bench). No reachable failure was described.

## Fix plan

All REAL findings above are fixed in 706c569 and the round-four fix commit. Verification: `npm test`, `npm run lint`, `npm run build`, `cargo-slot check -p turnier-api -p turnier-steam`, Moli capture at 390 and 1440 px (`verification/shots/report.json`). Then exactly one final gate round.

## Second opinion

Fable (ask_for_help, medium effort) reviewed the triage and the uncommitted fix diff. Verdict: the diff holds; three gaps to close before the final round.

- Thresholds were not "defined once": 300 also sat in the bench script. Upgraded to REAL and fixed with named constants.
- The red fix was incomplete: the framer keyframes held a third copy of the red, the test checked only four files, and gold literals remained in LobbyBox and DraftHintergrund. Fixed with `mitAlpha(ROT, …)`, `--draft-gold` and a directory-wide test.
- Bench usage line did not name the defaults. Fixed.
- Confirmed: double padding gone, `.draft-knopf` radius correct, bench defaults and tournament id resolution correct, Server-Timing assertion covers both log blocks, lobby copy consistent, avatar assertion TRIVIA holds (the profile query is unchanged in shape from main).
- `#450a0a` and `#160404` in BanStempel are dark backgrounds, not the palette red; left as they are.
- The fix commit must carry an `Ursache:` block. Done.

Checks after these fixes: `npm test` 88/88, `npm run lint` clean, `npm run build` ok, `cargo-slot check -p turnier-api -p turnier-steam` exit 0, rustfmt check on app.rs clean, Moli capture at 390 and 1440 px without horizontal overflow and without new cross-layer overrides.

## Corrections after merging onto main (backlog branch, 2026-12-04)

The merged gate run found three claims above that did not hold at HEAD:

- Tracking: the waiting screen heading and the roster team name set `letter-spacing` inside `@layer components`, which loses to the unlayered `h1, h2, h3, h4` rule in index.css. Both now set `--tracking-snug: 0`, the variable that rule reads. `probe.js` does not see this case; its README says so.
- Palette: the test forbade only five exact values, so near-copies (#d5b573, #f1d6a1, #181c24, #17140c, #f1e9da, #15120e, #253044, #160404, #450a0a, #be9054, #386d73 and white rgba literals) passed. Every one is now a `--draft-*` variable in draft.css or `NEUTRAL` with `mitAlpha` from farben.ts, and the test rejects any hex or numeric rgb/rgba literal in the draft components, DraftBoard and DraftLobbyNeu.
- Bench default: `local` is `127.0.0.1:8900`, which on the DDC host is the production backend, so no default target is safe there. The script now has no default target and stops with its usage line; the docs name `local` as production on the DDC host.
- Heading tracking, second pass: every `tracking-*` utility on `h1` to `h4` or `.font-display` is dead against the unlayered heading rule, on main since July. They are removed in all of `src/` (the rendered look stays as it was), and `heading-tracking.test.mjs` rejects new ones.
- Palette, second pass: `draft-pulp.css` copied `#f1e9da` and used `#79aaa9` beside the team colour; both use the draft variables now and a test rejects any `--draft-*` value as a literal in `draft-pulp.css`.
- Profile avatar: the profile query took any session avatar; it now takes the newest non-empty one, like the avatar route.
