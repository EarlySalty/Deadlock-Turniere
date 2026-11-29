> **Historical.** This is a dated plan, snapshot or design note. It does not describe the current state. The code on `origin/main` and the root `README.md` are authoritative. It lists issues found while porting the Python backend.

# Known Issues: beim Port gefundene Alt-Bugs/Inkonsistenzen

Hier sammeln wir Probleme des Python-Stands, die beim Port auffallen. Grundsatz
der Neuentwicklung: **Funktionalität bleibt gleich, „dumme" Bugs werden sauber
gefixt**, aber rückwärtskompatibel zu vorhandenen Daten. Verhaltensändernde
oder entscheidungsbedürftige Befunde werden im Verhalten 1:1 erhalten und hier
als Opt-in-Folgefix dokumentiert (keine stille Semantik-Änderung).

Legende: **[erhalten]** = Verhalten bewusst 1:1 nachgebaut. **[gefixt]** = sicher
mitbereinigt (kein beobachtbarer Verhaltensunterschied).

---

## Steam / Ränge (`turnier-steam`)

### KI-S01 [erhalten]: Steam-Bridge maskiert Discord-Fallback bei rang-losem Link
`rank_reader.py:258-268`: Existiert in `steam_links` eine Zeile für den Spieler,
aber `rank`/`rank_tier` sind NULL (verlinkter Account ohne Rang), liefert die
Bridge-Stufe trotzdem ein (leeres) Profil zurück und cacht es 24 h. Damit kommt
der Discord-Rollen-Fallback einen Tag lang nicht zum Zug, obwohl er einen Rang
liefern könnte.
**Erhalten in** `resolver.rs::resolve_via_bridge` (Kommentar markiert die Stelle).
**Folgefix-Vorschlag:** rang-lose Bridge-Zeilen überspringen oder nicht cachen.

### KI-S02 [erhalten]: Haupt-Tier-Rollen-Fallback rät `subrank = 3`
`rank_reader.py:240-241`: Hat ein Spieler nur eine Haupt-Rang-Rolle (ohne
Subrang-Rolle), wird `subrank = 3` angenommen und daraus ein exakter
`rank_score` berechnet: wirkt präziser als belegt. `source` bleibt
`discord_role`.
**Erhalten in** `role_rank.rs` (`DEFAULT_SUBRANK = 3`).
**Folgefix-Vorschlag:** eigener Source-Wert/Unschärfe-Flag (Produktentscheidung).

### KI-S03 [gefixt]: `rank_score` bei `subrank = 0`
Pythons `int(subrank or 3)` nutzt Falsy-Semantik: sowohl `None` als auch `0`
ergeben 3. Eine erste Port-Fassung mappte nur `None` (→ `0` wäre fälschlich zu 1
geklemmt worden). Vor dem Commit korrigiert: `clamp_subrank` behandelt `None` und
`Some(0)` identisch als 3 (`rank.rs`, Test `subrank_clamping_and_default`). Kein
Verhaltensunterschied zum Original mehr.

---

## Discord-Notifier (`turnier-discord`)

### KI-D01 [erhalten]: Event-Default überschreibt DM-Schalter bei Profil-losen Usern
`discord_notifier.py:283-284`: Fehlt einem Nutzer das `user_profiles`-Profil,
gilt für BEIDE Schalter (DM-Erlaubnis und Event-Flag) der Event-Default. Bei
einem Event mit Default `false` (z. B. `tournament_news`) werden profil-lose User
damit auch per DM nicht erreicht.
**Erhalten in** `notifier.rs::notify_users` (`None => (event.default, event.default)`).
**Folgefix-Vorschlag:** für profil-lose User die eigene DM-Default-Konstante nutzen.

### KI-D02 [erhalten]: Ungültige Snowflake-ID = stiller Nicht-Versand
`discord_notifier.py:208/225/456/499/505`: Eine nicht-numerische `channel_id`/
`discord_id` warf im Original ein unbehandeltes `int()`-`ValueError`. Im Port
löst sie **keine Panic** mehr aus, aber das beobachtbare Verhalten (kein Versand)
bleibt: die ID landet in der `failed`-Bucket (`require_snowflake` → `BrokerError`),
genau dort, wo der Original-Loop pro ID fing.

### KI-D03 [erhalten]: Verzögerte Channel-Löschung nur im Prozess
`discord_notifier.py:308-313`: `delete_match_channel_later` hält die Verzögerung
per `tokio::sleep` im Prozess. Bei Neustart/Crash geht die geplante Löschung
verloren (kein DB-gestützter `run_after`-Scheduler). Best-effort wie im Original.

### KI-D04 [erhalten]: Lückenhafte `discord_tasks`-Protokollierung
`discord_notifier.py:320 ff.`: Nur ein Teil der Aktionen schreibt einen
`discord_tasks`-Eintrag (Channel anlegen/löschen, Lobby-Info, `notify_users`).
Voice-Move, Lobby-Announcement, Stats, Caster-Embed sowie Rollen-/Voice-Reads
laufen ohne Task-Eintrag. 1:1 erhalten.

### KI-D05 [erhalten]: Channel-Slug bei exotischen Zeichen
Python nutzt `unicodedata` NFKD + ASCII-Ignore. Der Port transliteriert die
praktisch relevanten lateinischen Akzente/Umlaute deterministisch; `ß` wird (wie
im Original) verworfen. Bei exotischen Nicht-Latein-Zeichen kann der Slug minimal
abweichen, für Team-Namen unkritisch.

---

## Auth (`turnier-auth`)

### KI-A01 [begrenzt]: Rollen-Staleness bis zum absoluten Session-Ablauf
Die Discord-Rollen werden beim OAuth-Login in der Session eingefroren.
Admin- und Mod-Sessions werden nicht verlängert: Ihre Berechtigungen gelten
höchstens bis `created_at + limits.session_lifetime_days` (Standard 7 Tage,
konfigurierbar 1 bis 30 Tage). Gast-Sessions bleiben ebenfalls fest befristet.
Normale Discord-Sessions können bei weniger als der halben Laufzeit verlängert
werden, aber nie über `created_at + limits.session_absolute_lifetime_days`
(Standard 30 Tage, mindestens die normale Laufzeit, höchstens 90 Tage).
Fehlende oder zukünftige Erstellungszeitpunkte machen die Session ungültig.
Entzogene Discord-Rollen werden erst beim erneuten OAuth-Login wirksam;
für sofortigen Entzug müssen die betreffenden Sessions gelöscht werden.
`resolve_session_with_lifetime` berechnet die Flags aus der Rollen-CSV,
ohne Re-Validierung gegen Discord.

### KI-A02 [erhalten]: Rollen als komma-separierter String
`discord_roles` bleibt CSV (kein JSON-Array, keine Join-Tabelle). Ein Komma in
einer Rollen-ID würde das Splitting brechen; bei numerischen Snowflakes derzeit
kein Problem.

### KI-A03 [erhalten]: CSRF/Replay-Schutz liegt beim Broker
`discord_oauth.py:105-119`: Der Schutz hängt vollständig daran, dass der
Master-Broker `state_id` bei `consume-result` genau einmal einlöst (Single-Use +
Ablauf). Der Port erzwingt das nicht selbst; als externe Invariante im
`oauth.rs`-Modul-Doc dokumentiert.

---

## Turnier-Engine (`turnier-engine`)

### KI-T01 [gefixt]: Platzierung bei Double Elimination
Bisher galt `max(round)` als Finale. Bei 8 und 16 Teams teilt sich das
Losers-Finale die Rundennummer mit dem Grand Final, der Turniersieger bekam
keinen Platz 1. Jetzt entscheidet bei Double Elimination das
nicht abgesagte `grand_final` mit der höchsten Runde (der Reset, solange er
nicht abgesagt ist) über Platz 1 und 2; ist es noch offen, gibt es keinen Titel,
der Verlierer des Losers-Finales wird 3., der des Losers-Halbfinales 4. Single
Elimination ist unverändert. Der Recompute rechnet alle abgeschlossenen Turniere
neu, frühere Double-Elimination-Turniere ändern sich beim nächsten Abschluss.

### KI-T02 [erhalten]: Toter Platzierungs-Schlüssel + Halbfinal-Pauschale
Bei Single Elimination bekommen alle Halbfinal-Verlierer Platz 3, der Schlüssel
`PLACEMENT_POINTS[4]` wird dort nie getroffen. Double Elimination nutzt ihn seit
KI-T01 für den Verlierer des Losers-Halbfinales, der Eintrag (4, 3) darf nicht
entfernt werden. Single Elimination 1:1 erhalten. Weil derselbe Wert 3 bei
Single Elimination geteilt und bei Double Elimination und Liga exakt ist,
liefern Rangliste und Spielerprofil `best_placement_shared` bzw.
`placement_shared` mit; die Anzeige schreibt nur bei `true` „3./4. Platz“.

### KI-T03 [erhalten]: `matches_played` zählt global statt teambezogen
Ein Spieler bekommt alle abgeschlossenen Bracket-Matches gezählt, nicht nur die
seines Teams. 1:1 erhalten.

### KI-T04 [erhalten]: Win-Punkte runden ab
`int(wins * 0.5)` ≡ Integer-Division `wins / 2`: bei ungerader Win-Zahl geht ein
halber Punkt verloren. 1:1 erhalten.

### KI-T05 [erhalten]: Doppeltes Gruppen-Clamping + fehlender Sekundär-Tiebreaker
Gruppenzahl wird an zwei Stellen geklemmt (`2..8` und nochmals `Teams/2`); die
Top-2-Standings haben keinen stabilen Sekundär-Tiebreaker
(`ORDER BY points DESC, wins DESC` ohne weitere Stufe). 1:1 erhalten.

### KI-T06 [erhalten]: `bracket_format`-Argument von `generate_bracket` ignoriert
Das Format wird aus der `tournaments`-Zeile gelesen, das Funktionsargument bleibt
wirkungslos (toter Legacy-Pfad). 1:1 erhalten.

> Beim Port mitbereinigt (safe, kein Verhaltensunterschied): toter Code nicht
> mitportiert (`calc_rank_score`-Import, `_highest_power_of_two_below`,
> `team_avg_score`); `recalculate_player_points` ist jetzt idempotent
> (Voll-Recompute statt additivem Doppelzählen); jede Operation läuft in EINER
> Transaktion; Audit committet nicht mehr selbst.

---

## Draft (`turnier-draft`)

### KI-DR01 [gefixt]: `taken_by` an die Auth-Identität gebunden
`POST /api/draft/sessions/{id}/action` nimmt `taken_by` nicht mehr aus dem Body,
sondern aus der Admin-Sitzung. Vorher schickte das Admin-Panel immer `"admin"`,
das `parse_discord_id` ablehnte, sodass jede Admin-Aktion scheiterte.

### KI-DR02 [erhalten]: Doppel-Pick nur applikativ geprüft (kein UNIQUE-Index)
`(session_id, hero_name)` hat keinen partiellen UNIQUE-Index; die Prüfung läuft
per SELECT, jetzt aber innerhalb `BEGIN IMMEDIATE` (nicht mehr race-anfällig).
Ein DB-Constraint wäre robuster, hätte aber eine Schema-Migration erfordert.

### KI-DR03 [erhalten]: Held nicht gegen erwarteten `action_type`/`team_slot` validiert
`engine.py:108-115`: Der Held wird blind an `current_action_index` geschrieben,
ohne zu prüfen, ob die Position einen Ban/Pick des jeweiligen Teams erwartet.
1:1 erhalten.

> Beim Port mitbereinigt (safe): die Race-Condition in `take_action`
> (Index-Lesen + Doppel-Pick-SELECT + zwei UPDATEs ohne Isolation, last-write-wins)
> ist durch eine Transaktion mit `BEGIN IMMEDIATE` + optimistischem
> Compare-and-Swap auf `current_action_index` serialisiert, belegt durch einen
> echten 2-Threads-Race-Test. Beobachtbar gültige Picks unverändert.

---

## Match-Lebenszyklus (`turnier-match`)

### KI-M01 [erhalten]: `match_results.winning_team` trägt zwei Wertfamilien
`result_processor.py:162` vs. `manager.py:955`: Der Bracket-Pfad schreibt die
**winner_id** (Team-PK) in die Spalte, der Group-Pfad einen **Slot** (1/2). 1:1
erhalten (beide Pfade per Integrationstest belegt).

### KI-M02 [erhalten]: Drei uneinheitliche `winning_team`-Konventionen
Bracket-Ergebnis 0-basiert (0=team1, 1=team2), Group 1-basiert (1/2), Serien-
`winner_team` 1/2. Alle drei Konventionen 1:1 erhalten (typisiert + getestet).

### KI-M03 [erhalten]: Redundanter zweiter Status-Guard
`result_processor.py:73-81`: Die manuelle Status-Prüfung hat einen faktisch
redundanten zweiten `NOT IN`-Teil. Irreführend, aber 1:1 erhalten.

### KI-M04 [erhalten]: `reset_bracket_downstream` ohne Zyklus-/Tiefenschutz
`result_processor.py:252-283`: Bei fehlerhaften `source_match`-Verweisen droht
theoretisch Endlosrekursion. Bewusst KEIN `visited`-Set ergänzt (1:1 erhalten,
in Rust via `Box::pin`-Rekursion).

### KI-M05 [erhalten]: Stale-Task-Reaper inline statt entkoppelt
`steam_bridge.py:21-34`: `_fail_stale_running_tasks` läuft bei jedem
`create_task`/`get_task`/`has_active_task` (beim Pollen alle 0,5 s ein
Schreib-Commit). Nicht in einen eigenen Reaper-Task entkoppelt. 1:1 erhalten.

> Beim Port mitbereinigt (safe): stringly-typed `match_type` (`_match_table`/
> `_match_scope_column`-String-Hacks) durch das Enum `MatchKind` + eine
> Repository-Abstraktion mit festen Query-Zweigen ersetzt; Ergebnis-Persistenz in
> EINER Transaktion (DELETE+UPDATE+INSERT); `ensure_game_exists` wiederverwendet.

---

## Scheduler (`turnier-scheduler`)

### KI-SC01 [erhalten]: TZ-Fragilität bei Zeitvergleichen
`scheduler.py:29-47`: Zeitstempel werden in lokal-naive Zeit umgerechnet und
gegen `now()` (Server-Lokalzeit) verglichen. Stimmt die Server-TZ nicht mit den
DB-Zeitstempeln überein, verschieben sich alle Reminder/Phasenwechsel um den
Offset; über DST driftet es zusätzlich. Bewusst **nicht** auf UTC umgestellt, weil
das ändern würde, **wann** Auslösungen feuern (Parität).

### KI-SC02 [erhalten]: Generierung vor dem Optimistic-Lock
`scheduler.py:153-169`: Gruppen/Bracket werden VOR dem Status-`UPDATE … WHERE
status=current` erzeugt. Bei parallelem Statuswechsel (`rows_affected = 0`) sind
die Datensätze bereits angelegt → mögliche Waisen. 1:1 erhalten.

### KI-SC03 [gefixt]: Status+Punkte wieder atomar
Im Original liefen `completed`-`UPDATE` und `recalculate_player_points` in
derselben Transaktion. Der Port nutzt dafür jetzt
`rust/crates/turnier-engine/src/persist/points.rs`
(`recalculate_player_points_in_tx`) aus
`rust/crates/turnier-scheduler/src/transition.rs`; Status, Audit und
Punkte-Recompute committen wieder gemeinsam oder gar nicht.

### KI-SC04 [erhalten]: Reminder-Fenster ohne Catch-up
`is_within_window` prüft `reminder_at <= now <= reminder_at + 5min`. Nach einem
längeren Ausfall verpasste Fenster werden nicht nachgeholt. 1:1 erhalten.

### KI-SC05 [gefixt]: Check-in endet nur manuell
Der Scheduler beendet den Check-in in keinem Modus mehr (`get_due_next_status` in
`transition.rs`), und `advance_tournament_status` lehnt jeden Übergang aus
`checkin` ab. Das Orga-Team schließt den Check-in über `finalize-checkin` ab, das
danach die Lobby-Planung startet. Die frühere `bracket_only`-Logikfalle entfällt
damit.

### KI-SC06 [erhalten]: Dedupe-Insert nach dem Versand
Reminder werden versendet, dann erst per `INSERT OR IGNORE` markiert (Crash
dazwischen → erneuter Versand). Der frühere Single-Active-Check ist durch die
Startabstand-Regel ersetzt: echte Turniere von `draft` bis `bracket` brauchen
mindestens 4 Stunden Abstand zwischen ihren Starts (Gruppen- bzw. Bracket-Start,
sonst `registration_end`), geprüft unter einem Advisory-Lock in derselben
Transaktion wie der Schreibzugriff.

> Beim Port mitbereinigt (safe): der Tot-Loop (eine Exception aus einem Check
> beendete im Original den ganzen Scheduler-Task) ist behoben; jeder der vier
> Checks ist einzeln fehlertolerant, der Loop endet nur über das Shutdown-Signal.
> `offset_label` ist Einzelquelle (statt Inline-Duplikat); `parse_reminder_offsets`
> ist müll-tolerant.

---

## Web / Routen (`turnier-api`)

### KI-W01 [erhalten]: `rank_score` im Spielerprofil zeigt `matches_won`
`leaderboard_routes.py:110`: `get_player_profile` setzt `rank_score =
points_row["matches_won"]`: der Rang-Score bekommt fälschlich die Anzahl
gewonnener Matches statt des echten Rang-Scores (Copy-Paste-Fehler). 1:1 erhalten
in `leaderboard.rs` (Kommentar markiert die Stelle).

### KI-W02 [erhalten]: `set_consent` bestätigt unbedingt
`consent_routes.py`: `POST /consent` gibt `has_consent=true` und die rohe
gepostete `consent_version` zurück, auch wenn diese unter der geforderten Version
liegt. 1:1 erhalten.

### KI-W03 [erhalten]: Asymmetrische Registration-Gates (public)
`accept`-Routen (Einladung/Bewerbung) prüfen `ensure_registration_open`, die
`reject`-Pendants und `get_team_applications` nicht; reject ändert nur noch
offene Einträge. create/join/solo/accept und das Austragen erlauben
`registration` und `checkin`, ebenso Einladungen über `invite-by-signup`
(`ensure_registration_open`); kick/leave (`ensure_team_roster_open`) nur
`registration`.

### KI-W04 [gefixt]: Direkt-Add ohne Zustimmung entfernt
`POST /api/tournaments/{tournament_id}/teams/{team_id}/invite/{target_discord_id}`
fügte den Spieler ohne Zustimmung, ohne `team_invitations`-Eintrag und ohne
`invite_mode`/-window ein. Kein Frontend und kein Bot rief die Route auf, sie ist
entfernt. Einladungen laufen nur noch über `invite-by-signup`.

### KI-W05 [gefixt]: Solo-Signup-Auto-Team
`solo_signup` (team_size==1) läuft unter der Turnier-Zeilensperre
(`lock_tournament_or_404`), parallele Anmeldungen desselben Turniers werden also
nacheinander ausgeführt. Der Auto-Team-Name nutzt `turnier_engine::name_key` und
kürzt den Basisnamen für das Suffix auf 32 Zeichen.

### KI-W06 [erhalten]: Group-Standings nicht idempotent
`admin_routes.py:2236`: Der Group-Ergebnis-Pfad inkrementiert wins/losses/points
blind (+3 Sieger), kein Unentschieden, bei Doppelaufruf doppelt; `force` wird für
Group ignoriert (Bracket delegiert, Group inline). 1:1 erhalten.

### KI-W07 [gefixt]: Auto-Modus aus `team_size` statt Teamanzahl
`admin_routes.py:835`: `create_tournament` rief `determine_tournament_mode` mit
`team_size` (Spieler/Team) als Teamanzahl; der ≥16-Schwellwert war faktisch
wirkungslos. Jetzt setzt das Anlegen `tournament_mode_auto` (vorläufig `bracket_only`), und der
Check-in-Abschluss entscheidet anhand der finalen Teamanzahl
(`resolve_tournament_mode`, Tests in `turnier-scheduler/tests/auto_mode.rs`).

### KI-W08 [erhalten]: Match-Caster-Routen sind 410-Gone-Stubs
`admin_routes.py:2982`: Die Match-Ebene-Caster-Routen (POST/DELETE) antworten
410 Gone; `list_match_casters` validiert die `match_id`, gibt aber Turnier-Caster
zurück. 1:1 erhalten.

### KI-W09 [erhalten]: Test-Modus immer gemountet + Orphan-Cleanup
`admin/test_mode.py`: Im Original ist der Router ungated. Der Port hängt ihn an
`TURNIER_ENABLE_TEST_MODE` (Default an = wie Python), gibt aber einen Prod-Kill-
Switch. Das Löschen von Test-Usern räumt nur einen Teil der Tabellen
(Orphan-Daten in applications/invitations/checkins), 1:1 erhalten.

> Die vollständigen Befund-Listen der parallel portierten Router (consent/public/
> admin/test_mode) liegen in den Agent-Reports der Welle 5b. Verifikation: gesamter
> Workspace kompiliert, `clippy -D warnings` sauber, 37 Test-Suites grün,
> `turnier-bot --check` bootet end-to-end.

---

## Paritäts-Audit (endpunktgenau, 85 Endpunkte)

Adversarialer Endpunkt-Audit der grossen Router (admin/public/consent) gegen das
Python-Original: 92 Endpunkte als paritätsgleich bestätigt, 2 high + 7 medium +
9 low Divergenzen. Die nutzerwirksamen wurden **gefixt**:

- **[gefixt, high]** `apply-convars`/`apply-event-preset`: fehlendes Match lieferte
  502 statt 404 (`MatchError::NotFound` wurde in der `SteamTaskError`-Kette
  verschluckt) → `From<MatchError>` erhält `NotFound` jetzt → 404.
- **[gefixt, med]** Turnier-Response: `reminder_offsets`/`start_reminder_offsets`
  lieferten bei NULL/Müll `[]` statt der Feld-Defaults `[1440,120,15]`/`[1440,60]`
  → nutzt jetzt `turnier_core::json::parse_offsets`.
- **[gefixt, med]** Caster-Ausgabe: `display_name`/`assigned_at`/`assigned_by`
  wurden bei `null` weggelassen statt als `null` serialisiert (FastAPI-Default)
  → `skip_serializing_if` entfernt.
- **[gefixt, med]** Avatar-Upload: Multipart-Lesefehler gaben 400 statt 422 → auf
  `unprocessable` (422) angeglichen.
- **[gefixt, med]** Team-`name_key` nutzte `to_lowercase()` statt `casefold()`
  (`ß` blieb stehen) → eine geteilte `turnier_engine::name_key`-Funktion faltet
  `ß`→`ss`, konsistent zu den von Python erzeugten Schlüsseln.

### KI-AU01 [gefixt]: PUT-Update kann nullbare Felder gezielt leeren
`admin_routes.py` `update_tournament`: Python (`model_dump(exclude_unset=True)`)
unterscheidet „Feld fehlt" von „Feld = null"; ein explizites `null` leert die
Spalte. Der Port bildet diese Semantik jetzt für die nullable Turnierfelder über
`Patch<T>` in `rust/crates/turnier-core/src/tournament.rs` ab; die SQL-Feldsammlung
in `rust/crates/turnier-api/src/admin/tournaments.rs` schreibt bei `Null`
explizit SQL-`NULL`.

### KI-AU02 [Rust sauberer]: robustere Fehlerbehandlung statt Python-500
An mehreren Stellen ist der Port robuster als das Original und liefert klare
4xx/2xx, wo Python mit 500 abstürzen würde: `groups/generate` `num_groups=null`
→ Auto statt 500; finaler Serien-Game-Apply-Fehler → klares 4xx statt 500;
`resolve_discord_name` → definierter Name statt Query-Crash. Bewusst NICHT auf
das Python-Crash-Verhalten „zurückgebrochen".

### KI-AU03 [erhalten]: strengere Body-Typprüfung durch serde
Falsch typisierte JSON-Felder (z. B. `winner_id: "5"`, `5.5`, `true`) lehnt serde
schon beim Parsen mit 422 ab, wo Pythons `isinstance`-Checks teils 400 lieferten.
Statuscode-Nuance ohne Praxiswirkung (Frontend sendet korrekte Typen).

### KI-AU04 [zurückgestellt]: Avatar-Serving ohne ETag/Last-Modified/Range
`GET /api/avatars/*` liefert lokale Dateien in
`rust/crates/turnier-api/src/consent.rs:526-588` mit Content-Type
(+ Content-Length), aber ohne `ETag`, `Last-Modified` und `Accept-Ranges` wie
FastAPIs `FileResponse`. Bild lädt korrekt; nur Caching-/Range-Feinheiten fehlen.

### KI-AU05 [zurückgestellt]: Steam-Ops-Timeouttext generisch
`rust/crates/turnier-api/src/admin/steam_ops.rs:33-46` mappt
`SteamTaskError::Timeout` auf den generischen Task-Fehlertext. Das Python-Original
liefert je Aktion spezifische 504-Details (z. B. Lobby erstellen, Match starten,
Resultat holen). Statuscode und `{"detail": ...}`-Form bleiben gleich; nur die
aktionsspezifische Diagnose ist zurückgestellt.
