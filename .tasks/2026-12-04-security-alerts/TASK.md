# Security alerts on main (2026-12-04)

Goal: close the 13 open Dependabot alerts on main with dependency updates inside the existing toolchain (no plugin-react 6, no TypeScript 7).

## Alerts and fix

| Alert | Package | Was | Now |
|---|---|---|---|
| 64 critical, 66 high | cross-spawn (eslint dev dep) | 7.0.6 | 7.1.2 |
| 62, 63 high | react-router (via react-router-dom) | 7.18.4 | 7.18.7 |
| 60, 65 medium | minimatch (eslint, typescript-eslint) | 10.2.6 | 11.0.10 |
| 55 medium | postcss-selector-parser (exact pin 6.0.10 in @tailwindcss/typography 0.5.20, the latest release) | 6.0.10 | 6.1.6 via npm `overrides` scoped to typography |
| 61 medium | cookie (axum-extra) | 0.18.1 | 0.18.3 |
| 48, 57, 58, 59 | rustls | 0.23.40 | 0.23.48 |
| 29 high | quinn-proto (reqwest http3 path, not in the normal build graph) | 0.11.14 | 0.11.19 |

Also lifted by `npm audit fix`: zod 4.3.6 to 4.6.7 (high advisory, no GitHub alert yet), eslint 10.16.0, typescript-eslint 8.74.0.
`npm audit` after the change: 0 vulnerabilities.

## Checks

- Frontend: `npm run build` ok, `npm run lint` ok, `npm test` 115 passed, 0 failed.
- Built CSS is byte-identical to an origin/main build and to the live `index-pIECJODb.css`.
- Moli: `vite preview` of the new build against the live backend (prefix-stripping proxy). /turnier/, /turnier/17 (bracket tab) and /turnier/rangliste render with live data. The /turnier/17 screenshot is pixel-identical to an origin/main build under the same Moli flags.
- Rust: workspace clippy with `-D warnings` clean; test counts in EVIDENCE.md.
