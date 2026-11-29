import json, sys
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from urllib.parse import urlparse

port = int(sys.argv[1])
when = "2026-11-29T16:30:00+01:00"
long_names = [
    "Unzerbrechlichewintersturmlegendenmannsch",
    "Abendrotschattenjägerundnebelwandererbund",
    "Gipfelstürmerkollektivausdemhohennordenxx",
    "Morgengrauenvorhutderewigenflammenwächter",
    "Kurzname",
    "Team Nordlicht",
    "Sturmbrechergemeinschaftdertiefenwälderzz",
    "Himmelsblauekometenschweifexpeditionstrup",
]
tname = "Großesgemeinschaftswintertunierderdeadlock"
base = dict(id=17, name=tname, status="group_phase", registration_open=True, replacements_open=False,
    description="Gemeinsames Turnier der Community.", team_size=6, series_format=1, final_series_format=3,
    registration_start=when, registration_end=when, checkin_start=when, group_phase_start=when, bracket_start=when,
    bracket_format="single_elimination", played_bracket_format=None, tournament_mode="group_stage",
    tournament_mode_auto=False, tournament_game_mode="standard", auto_lobby_enabled=True, invite_mode="always",
    invite_window_start=None, invite_window_end=None, lobby_settings=None, exclude_from_leaderboard=False,
    reminder_offsets=[], start_reminder_offsets=[], match_objective="normal", no_show_grace_minutes=10,
    is_test=False, created_by="1", created_at=when, updated_at=when, rules="## Sonderregel\nBitte pünktlich sein.")

def member(team, i):
    nm = f"Spielermitsehrlangemnamenohneleerzeichen{i}" if i % 2 == 0 else f"Spieler{i}"
    return dict(id=team * 10 + i, team_id=team, discord_id=str(1000 + team * 10 + i), discord_name=nm,
        steam_id=None, rank="Oracle 3" if i else "Eternus 6", rank_score=40 + i, role="captain" if i == 0 else "member", joined_at=when)

teams = [dict(id=i + 1, tournament_id=17, name=n, name_key=n.lower(), captain_discord_id=str(1000 + (i + 1) * 10),
    members=[member(i + 1, j) for j in range(6 if i != 3 else 4)], created_at=when,
    recruitment_status="open" if i == 3 else "closed", has_pending_applications=False) for i, n in enumerate(long_names)]
groups = []
for g in range(2):
    ids = list(range(g * 4 + 1, g * 4 + 5))
    entries = [dict(team_id=t, team_name=long_names[t - 1], wins=3 - i, losses=i, points=9 - i * 3, seed_tiebreak=False) for i, t in enumerate(ids)]
    matches = [dict(id=g * 10 + i + 1, group_id=g + 1, team1_id=a, team2_id=b, winner_id=a if i < 2 else None,
        status="completed" if i < 2 else "pending", deadlock_match_id=None, match_duration_s=None, match_stats=None,
        hero_assignments=None, scheduled_at=when, played_at=when if i < 2 else None, round=i + 1)
        for i, (a, b) in enumerate([(ids[0], ids[1]), (ids[2], ids[3]), (ids[0], ids[2])])]
    groups.append(dict(id=g + 1, name=f"Gruppe {chr(65 + g)}", teams=entries, matches=matches))

def bm(mid, rnd, pos, t1, t2, win, status):
    return dict(id=mid, round=rnd, position=pos, bracket_type="winners", team1_id=t1, team2_id=t2, winner_id=win,
        status=status, deadlock_match_id=None, match_duration_s=None, match_stats=None, series_wins_team1=1 if win == t1 else 0,
        series_wins_team2=1 if win == t2 and win else 0, games=[], mini_group_id=None, hero_assignments=None,
        scheduled_at=when, on_stream=mid == 105, played_at=when if win else None)

bracket = [bm(101, 1, 1, 1, 2, 1, "completed"), bm(102, 1, 2, 3, 4, 4, "completed"), bm(103, 1, 3, 5, 6, None, "pending"),
    bm(104, 1, 4, 7, 8, None, "in_progress"), bm(105, 2, 1, 1, 4, None, "pending"), bm(106, 2, 2, None, None, None, "pending"),
    bm(107, 3, 1, None, None, None, "pending")]
public_teams = [{k: v for k, v in t.items() if k != "captain_discord_id"} for t in teams]
for t in public_teams:
    t["members"] = [{k: v for k, v in m.items() if k != "discord_id"} for m in t["members"]]
detail17 = dict(base, teams=public_teams, groups=groups, qualifiers_per_group=2, bracket_matches=[], mini_groups=[], signups=[])
base18 = dict(base, id=18, name="Winterpokalderunbesiegbarenlegendenimschn", status="bracket", tournament_mode="bracket_only", registration_open=False)
detail18 = dict(base18, teams=public_teams, groups=[], qualifiers_per_group=2, bracket_matches=bracket, mini_groups=[], signups=[])
user = dict(discord_id="1010", discord_name="Spielermitsehrlangemnamenohneleerzeichen0", discord_avatar=None, roles=["admin"], is_admin=True, is_mod=True)
admin_detail17 = dict(base, teams=teams, groups=groups, qualifiers_per_group=2, bracket_matches=[], mini_groups=[], signups=[], guest_ids=[], duplicate_name_ids=[])
summary = dict(base, team_count=8, player_count=46, signup_count=46, open_signup_count=0, pending_report_count=1, next_match_at=when)
lookup = {
    "/me": user, "/profile": {"avatar_filename": None}, "/tournaments": [base, base18],
    "/tournaments/17": detail17, "/tournaments/18": detail18,
    "/tournaments/17/me": {"team_id": 1, "signup_id": None, "is_captain": True, "is_checked_in": False},
    "/tournaments/18/me": {"team_id": 1, "signup_id": None, "is_captain": True, "is_checked_in": True},
    "/tournaments/17/checkin-status": {"total_registered": 46, "total_checked_in": 30, "checked_in_names": []},
    "/consent": {"has_consent": True}, "/admin/tournaments": [summary],
    "/admin/tournaments/17": admin_detail17,
    "/admin/tournaments/17/action-items": {"pending_reports": [], "no_show_grace_minutes": 10},
}

class Handler(BaseHTTPRequestHandler):
    def log_message(self, *args):
        pass
    def do_GET(self):
        path = urlparse(self.path).path
        key = path[len("/turnier/api"):] if path.startswith("/turnier/api") else path
        if key not in lookup:
            sys.stderr.write(f"miss {key}\n")
        data = json.dumps(lookup.get(key, []), ensure_ascii=False).encode()
        self.send_response(200)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(data)))
        self.end_headers()
        self.wfile.write(data)

ThreadingHTTPServer(("127.0.0.1", port), Handler).serve_forever()
