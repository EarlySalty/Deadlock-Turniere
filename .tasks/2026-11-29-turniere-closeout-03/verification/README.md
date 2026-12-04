# Browser proof for package 03

Moli only. Needs `moli` on PATH and a `playwright-core` the scripts can load: either installed where Node resolves it, or its path in `PLAYWRIGHT_CORE`. Run from the repository root:

1. `python3 .tasks/2026-11-29-turniere-closeout-03/verification/fixture.py 8955` serves tournaments 17 (group phase, Teams tab, own team 1) and 18 (bracket) with 40-character names without spaces.
2. `cd frontend && VITE_DRAFT_MOCK=1 npx vite --config ../.tasks/2026-11-29-turniere-closeout-03/verification/vite.fixture.config.ts` serves the app on 5180 and proxies the API to the fixture.
3. `moli serve --host 127.0.0.1 --port 9334 --layout --image --font`
4. `node .tasks/2026-11-29-turniere-closeout-03/verification/capture.cjs 9334 5180 .tasks/2026-11-29-turniere-closeout-03/verification/shots`

`capture.cjs` takes screenshots at 1440 and 390 px of overview, Teams tab, groups, bracket, admin, home, draft lobby, waiting room and draft board, and writes `shots/report.json`.

`probe.js` reports per page:

- `scroll` vs `width`: horizontal page overflow.
- `overflow`: text elements whose content is wider or taller than their box.
- `overridden`: every declaration from `@layer components` (draft.css, draft-pulp.css, roster-pulp.css, index.css components) that does not reach the computed style, with `by` naming the winning rule. `same-layer` means a later or more specific rule in the same layer (state and media variants). Any other value is a utility or unlayered rule beating the layered style.
- `own`: computed border and shadow of the own team card.

Result on this branch: no horizontal overflow at either width except `/admin` at 390 px; no cross-layer override except `.panel-card` padding, where each page sets its own padding on purpose (component default on `main`); the own team card keeps its gold border and ring.

`overridden` only compares layered declarations with the computed style of the same property. A layered `letter-spacing` on `h1` to `h4` loses to the unlayered heading rule in index.css; heading tracking is changed by setting `--tracking-snug` on the element, which the heading rule reads.

`/admin` at 390 px reports a document scroll width of 407. No element, text node or pseudo-element reaches past 390, and the value stays after removing `#root` and every stylesheet, so it is a state of the browser page, not of the layout. `main` reports 484 under the same harness.
