import json, mimetypes, os, socket, subprocess, threading, time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
from urllib.parse import urlparse

root = Path.cwd()
out = root / ".tasks/2026-11-29-turniere-feedback/verification"
dist = root / "frontend/dist"
when = "2026-11-29T16:30:00+01:00"
base = dict(id=17,name="Sonntags-Turnier",status="group_phase",registration_open=False,replacements_open=False,description="Gemeinsames Turnier der Community.",team_size=6,series_format=1,final_series_format=3,registration_start=when,registration_end=when,checkin_start=when,group_phase_start=when,bracket_start=when,bracket_format="single_elimination",played_bracket_format=None,tournament_mode="group_stage",tournament_mode_auto=False,tournament_game_mode="standard",auto_lobby_enabled=True,invite_mode="always",invite_window_start=None,invite_window_end=None,lobby_settings=None,exclude_from_leaderboard=False,reminder_offsets=[],start_reminder_offsets=[],match_objective="normal",no_show_grace_minutes=10,is_test=False,created_by="1",created_at=when,updated_at=when,rules="## Sonderregel\nBitte rechtzeitig zur Lobby erscheinen.")
names=["Team Nebel","Team Morgenrot","Team Sturm","Team Abendstern","Team Nordlicht","Team Wolke","Team Funken","Team Himmelsblau"]
teams=[dict(id=i+1,tournament_id=17,name=n,name_key=n.lower(),captain_discord_id="1",members=[],created_at=when,recruitment_status="closed",has_pending_applications=False) for i,n in enumerate(names)]
groups=[]
for g in range(2):
 ids=list(range(g*4+1,g*4+5))
 entries=[dict(team_id=t,team_name=names[t-1],wins=3-i,losses=i,points=9-i*3,seed_tiebreak=False) for i,t in enumerate(ids)]
 matches=[dict(id=g*10+i+1,group_id=g+1,team1_id=a,team2_id=b,winner_id=a if i<2 else None,status="completed" if i<2 else "pending",deadlock_match_id=None,match_duration_s=None,match_stats=None,hero_assignments=None,scheduled_at=when,played_at=when if i<2 else None,steam_party_id=None,party_code=None,discord_channel_id=None,round=i+1) for i,(a,b) in enumerate([(ids[0],ids[1]),(ids[2],ids[3]),(ids[0],ids[2])])]
 groups.append(dict(id=g+1,name=f"Gruppe {chr(65+g)}",teams=entries,matches=matches))
detail=dict(base,teams=teams,groups=groups,qualifiers_per_group=2,bracket_matches=[],mini_groups=[],signups=[],guest_ids=[],duplicate_name_ids=[])
summary=dict(base,team_count=8,player_count=48,signup_count=48,open_signup_count=0,pending_report_count=2,next_match_at=when)
summaries=[summary,dict(summary,id=18,name="Winter-Pokal",status="registration",pending_report_count=0),dict(summary,id=19,name="Testturnier",status="draft",pending_report_count=0,is_test=True)]
user=dict(discord_id="1",discord_name="Test-Admin",discord_avatar=None,roles=["admin"],is_admin=True,is_mod=True)
rules=dict(markdown="# Regeln\n\n## 1 Allgemeines\nAlle Teilnehmenden begegnen sich respektvoll.\n\n- Fairplay und Rücksichtnahme gelten jederzeit.\n- Bei Fragen hilft die Turnierleitung.\n\n## 2 Ablauf\nDer Check-in beginnt vor dem Start.\n\n## 3 Ergebnisse\nMeldet das Ergebnis nach jedem Spiel.",fetched_at=when,stale=False,discord_url="https://discord.com/channels/1/2")
state={"expired":False,"admin_calls":0}
class Handler(BaseHTTPRequestHandler):
 def log_message(self,*args): pass
 def do_GET(self):
  path=urlparse(self.path).path
  if path=="/fixture/expire":
   state["expired"]=True
   self.send_response(200);self.end_headers();return
  if path=="/fixture/calls":
   data=json.dumps(state).encode()
  elif path.startswith("/turnier/api/"):
   k=path[len("/turnier/api"):]
   if k.startswith("/admin/tournaments"): state["admin_calls"]+=1
   if state["expired"] and (k=="/me" or k=="/profile" or k.startswith("/admin/")):
    self.send_response(401);self.send_header("Content-Type","application/json");self.end_headers();self.wfile.write(b'{"detail":"expired"}');return
   lookup={"/me":user,"/profile":{"avatar_filename":None},"/tournaments":[base],"/tournaments/17":detail,"/tournaments/17/me":{"team_id":None,"signup_id":None,"is_captain":False,"is_checked_in":False},"/tournaments/17/checkin-status":{"total_registered":48,"total_checked_in":48,"checked_in_names":[]},"/consent":{"has_consent":True},"/rules":rules,"/admin/tournaments":summaries,"/admin/tournaments/17":detail,"/admin/tournaments/17/action-items":{"pending_reports":[],"no_show_grace_minutes":10}}
   data=json.dumps(lookup.get(k,[]),ensure_ascii=False).encode()
  else:
   rel=path.removeprefix("/turnier/").lstrip("/")
   file=dist/rel
   if not file.is_file(): file=dist/"index.html"
   data=file.read_bytes();self.send_response(200);self.send_header("Content-Type",mimetypes.guess_type(file)[0] or "application/octet-stream");self.send_header("Content-Length",str(len(data)));self.end_headers();self.wfile.write(data);return
  self.send_response(200);self.send_header("Content-Type","application/json");self.send_header("Content-Length",str(len(data)));self.end_headers();self.wfile.write(data)
server=ThreadingHTTPServer(("127.0.0.1",0),Handler)
threading.Thread(target=server.serve_forever,daemon=True).start()
with socket.socket() as s:
 s.bind(("127.0.0.1",0)); port=s.getsockname()[1]
with (out/"moli-server.log").open("w") as f:
 moli=subprocess.Popen(["moli","serve","--host","127.0.0.1","--port",str(port),"--layout","--image","--font"],stdout=f,stderr=subprocess.STDOUT)
 try:
  for _ in range(100):
   try:
    with socket.create_connection(("127.0.0.1",port),0.2):break
   except OSError:time.sleep(.1)
  rc=subprocess.run(["node",str(out/"capture.cjs"),str(port),str(server.server_port),str(out)],timeout=140).returncode
 finally:
  moli.terminate()
  try:moli.wait(timeout=5)
  except subprocess.TimeoutExpired:moli.kill()
  server.shutdown()
(out/"moli.exit").write_text(str(rc))
