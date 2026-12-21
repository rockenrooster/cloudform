#!/usr/bin/env bash
# Music sync for TrueForm, end to end against a local dev server (Git Bash on Windows, or any bash).
#   scripts/e2e-music.sh [work-dir] [port]
# Builds nothing: run `cargo build -p cf-server` first. Needs curl and python.
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
WORK="${1:-$ROOT/dev-data/e2e-music}"
PORT="${2:-8433}"
S="http://127.0.0.1:$PORT"
BIN="${BIN:-$ROOT/target/debug}"
EXE=""; [[ -f "$BIN/cloudform.exe" ]] && EXE=".exe"
J() { python -c "import sys,json; d=json.load(sys.stdin); $1"; }
pass() { echo "  ok  $*"; }
fail() { echo "FAIL  $*"; exit 1; }
rnd() { mkdir -p "$(dirname "$1")"; python -c "import os,sys; open(sys.argv[1],'wb').write(os.urandom(int(sys.argv[2])))" "$1" "$2"; }
sha() { python -c "import hashlib,sys; print(hashlib.sha256(open(sys.argv[1],'rb').read()).hexdigest())" "$1" | tr -d '\r'; }
abs() { python -c "import os,sys; print(os.path.abspath(sys.argv[1]).replace('\\\\','/'))" "$1" | tr -d '\r'; }

rm -rf "$WORK"; mkdir -p "$WORK/lib/Photos" "$WORK/lib/HiRes"
M="$WORK/lib/Music"
rnd "$M/Rock/Album/01 First.flac" 300000
rnd "$M/Rock/Album/02 Second.mp3" 200000
rnd "$M/Rock/Album/cover.jpg" 5000
rnd "$M/Rock/Album/Scans/booklet.png" 7000     # artwork without music beside it: not synced
rnd "$M/Rock/Album/notes.txt" 100              # not music: not synced
rnd "$M/Loose.MP3" 1000
rnd "$M/.stfolder/x.flac" 10                   # hidden folders never sync
rnd "$WORK/lib/HiRes/Classical/a.flac" 4000

"$BIN/cloudform$EXE" serve --data-dir "$WORK/data" --listen "127.0.0.1:$PORT" >"$WORK/server.log" 2>&1 &
SERVER=$!
trap 'kill $SERVER 2>/dev/null || true' EXIT
for _ in $(seq 1 30); do curl -sf "$S/health" >/dev/null && break; sleep 0.5; done
curl -sf "$S/health" >/dev/null || fail "server didn't start"; pass "server up"

C=(-b "$WORK/cookies.txt" -c "$WORK/cookies.txt" -H "x-cloudform: 1")
JSON=(-H "content-type: application/json")
curl -sf "${C[@]}" "${JSON[@]}" -X POST "$S/api/v1/setup" \
  -d "{\"username\":\"owner\",\"display_name\":\"Owner\",\"password\":\"correct horse battery\",\"libraries\":[{\"name\":\"Photos\",\"path\":\"$(abs "$WORK/lib/Photos")\",\"writable\":true}]}" >/dev/null
SECRET=$(curl -sf "${C[@]}" "${JSON[@]}" -X POST "$S/api/v1/account/totp/begin" -d '{}' | J "print(d['secret'])" | tr -d '\r')
LAST=-1
next_code() { read -r LAST CODE < <(python "$ROOT/scripts/totp.py" "$SECRET" "$LAST" | tr -d '\r'); }
next_code
curl -sf "${C[@]}" "${JSON[@]}" -X POST "$S/api/v1/account/totp/confirm" -d "{\"code\":\"$CODE\"}" >/dev/null || fail "authenticator setup"
pass "owner signed in"

# Off by default: no TrueForm pairing, no music routes.
[[ $(curl -s -o "$WORK/out.json" -w "%{http_code}" "${C[@]}" -X POST "$S/api/v1/devices/pair-code?app=trueform") == 400 ]] || fail "pairing TrueForm while sync is off"
curl -sf "$S/api/v1/info" | J "assert d['music_sync'] is False" || fail "info says off"
curl -sf "${C[@]}" "$S/api/v1/admin/settings" | J "d['music_sync']=True; print(json.dumps(d))" >"$WORK/settings.json"
curl -sf "${C[@]}" "${JSON[@]}" -X PUT "$S/api/v1/admin/settings" --data-binary "@$WORK/settings.json" >/dev/null
curl -sf "$S/api/v1/info" | J "assert d['music_sync'] is True" || fail "info says on"
pass "music sync turned on"

MID=$(curl -sf "${C[@]}" "${JSON[@]}" -X POST "$S/api/v1/admin/libraries" \
  -d "{\"name\":\"Music\",\"path\":\"$(abs "$M")\",\"writable\":true,\"music\":true}" | J "print(d['id'])" | tr -d '\r')
HID=$(curl -sf "${C[@]}" "${JSON[@]}" -X POST "$S/api/v1/admin/libraries" \
  -d "{\"name\":\"HiRes\",\"path\":\"$(abs "$WORK/lib/HiRes")\",\"writable\":true,\"music\":true}" | J "print(d['id'])" | tr -d '\r')
curl -sf "${C[@]}" "$S/api/v1/libraries" | J "assert [l['name'] for l in d]==['Photos'], d" || fail "music libraries stay out of the photo lists"
curl -sf "${C[@]}" "$S/api/v1/admin/libraries" | J "assert [l['name'] for l in d]==['Photos'], d" || fail "admin photo libraries"
pass "two music libraries added, kept out of Photos"

LINK=$(curl -sf "${C[@]}" -X POST "$S/api/v1/devices/pair-code?app=trueform" | J "print(d['pair_url'])" | tr -d '\r')
[[ "$LINK" == trueform://pair* ]] || fail "TrueForm pairing link: $LINK"
CODE8=$(python -c "import sys,urllib.parse as u; print(u.parse_qs(u.urlparse(sys.argv[1]).query)['code'][0])" "$LINK" | tr -d '\r')
TOK=$(curl -sf "${JSON[@]}" -H "x-cloudform: 1" -X POST "$S/api/v1/pair" \
  -d "{\"code\":\"$CODE8\",\"device\":{\"name\":\"Test Phone\",\"platform\":\"android\",\"app_version\":\"t\",\"app_version_code\":1}}" | J "print(d['token'])" | tr -d '\r')
P=(-H "authorization: Bearer $TOK")
[[ $(curl -s -o /dev/null -w "%{http_code}" "${P[@]}" "$S/api/v1/libraries") == 403 ]] || fail "a TrueForm phone must not reach photos"
[[ $(curl -s -o /dev/null -w "%{http_code}" "${P[@]}" "$S/api/v1/timeline/buckets") == 403 ]] || fail "a TrueForm phone must not reach the timeline"
curl -sf "${C[@]}" "$S/api/v1/devices" | J "assert [x['app'] for x in d]==['trueform'], d" || fail "device app"
pass "TrueForm phone paired, music only"

for _ in $(seq 1 40); do
  READY=$(curl -sf "${P[@]}" "$S/api/v1/music/libraries" | J "l={x['name']:x for x in d['libraries']}; print(int(l['Music']['files']==4 and l['Music']['indexing']==0 and l['HiRes']['files']==1))" | tr -d '\r')
  [[ "$READY" == 1 ]] && break; sleep 0.5
done
[[ "$READY" == 1 ]] || fail "indexing: $(curl -sf "${P[@]}" "$S/api/v1/music/libraries")"
pass "indexed: audio and its artwork only"

curl -sf "${P[@]}" "$S/api/v1/music/folders?library=$MID" \
  | J "f={x['dir']:x['files'] for x in d}; assert f=={'':1,'Rock/Album':3}, f" || fail "folder sizes"
CH=$(curl -sf "${P[@]}" "$S/api/v1/music/changes?library=$MID&since=0")
CID=$(echo "$CH" | J "print(d['cache_id'])" | tr -d '\r')
CUR=$(echo "$CH" | J "print(d['cursor'])" | tr -d '\r')
echo "$CH" | J "assert d['reset'] and not d['more']; p=sorted(e['path'] for e in d['entries']); assert p==['Loose.MP3','Rock/Album/01 First.flac','Rock/Album/02 Second.mp3','Rock/Album/cover.jpg'], p" \
  || fail "change feed from scratch: $CH"
WANT=$(sha "$M/Rock/Album/01 First.flac")
echo "$CH" | J "assert [e['sha256'] for e in d['entries'] if e['path']=='Rock/Album/01 First.flac']==['$WANT']" || fail "checksums"
curl -sf "${P[@]}" "$S/api/v1/music/changes?library=$MID&cache_id=$CID&since=$CUR" | J "assert not d['reset'] and d['entries']==[]" || fail "nothing new"
pass "change feed: everything from scratch, then nothing"

F="$S/api/v1/music/file?library=$MID&path=Rock%2FAlbum%2F01%20First.flac"
[[ $(curl -s -o "$WORK/part" -w "%{http_code}" "${P[@]}" -H "Range: bytes=0-9" "$F") == 206 ]] || fail "range download"
[[ $(stat -c %s "$WORK/part") == 10 ]] || fail "range length"
curl -sf "${P[@]}" "$F" -o "$WORK/whole"
[[ $(sha "$WORK/whole") == "$WANT" ]] || fail "whole download"
[[ $(curl -s -o /dev/null -w "%{http_code}" "${P[@]}" "$S/api/v1/music/file?library=$MID&path=Rock%2FAlbum%2Fnotes.txt") == 404 ]] || fail "unlisted files stay unreachable"
pass "downloads: Range, whole file, nothing outside the index"

# Send to PC: 9 MiB in two chunks.
rnd "$WORK/new.flac" 9437184
NSHA=$(sha "$WORK/new.flac")
python -c "import sys; b=open(sys.argv[1],'rb').read(); open(sys.argv[2],'wb').write(b[:8388608]); open(sys.argv[3],'wb').write(b[8388608:])" "$WORK/new.flac" "$WORK/c1" "$WORK/c2"
UP=$(curl -sf "${P[@]}" "${JSON[@]}" -X POST "$S/api/v1/music/uploads" -d "{\"library\":$MID,\"path\":\"Rock/Album/03 Third.flac\",\"size\":9437184,\"sha256\":\"$NSHA\"}")
UID_=$(echo "$UP" | J "assert d['offset']==0; print(d['upload_id'])" | tr -d '\r')
curl -sf "${P[@]}" -X PUT --data-binary "@$WORK/c1" "$S/api/v1/music/uploads/$UID_?offset=0" | J "assert d['offset']==8388608" || fail "chunk 1"
# The same start again resumes where it stopped.
curl -sf "${P[@]}" "${JSON[@]}" -X POST "$S/api/v1/music/uploads" -d "{\"library\":$MID,\"path\":\"Rock/Album/03 Third.flac\",\"size\":9437184,\"sha256\":\"$NSHA\"}" \
  | J "assert d['upload_id']=='$UID_' and d['offset']==8388608, d" || fail "resume"
[[ $(curl -s -o "$WORK/out.json" -w "%{http_code}" "${P[@]}" -X PUT --data-binary "@$WORK/c2" "$S/api/v1/music/uploads/$UID_?offset=9000000") == 409 ]] || fail "a gap is refused"
curl -sf "${P[@]}" -X PUT --data-binary "@$WORK/c2" "$S/api/v1/music/uploads/$UID_?offset=8388608" >/dev/null
curl -sf "${P[@]}" -X POST "$S/api/v1/music/uploads/$UID_/commit" | J "assert d['sha256']=='$NSHA'" || fail "commit"
[[ $(sha "$M/Rock/Album/03 Third.flac") == "$NSHA" ]] || fail "sent file on the PC"
curl -sf "${P[@]}" "$S/api/v1/music/changes?library=$MID&cache_id=$CID&since=$CUR" \
  | J "assert [(e['path'],e['sha256']) for e in d['entries']]==[('Rock/Album/03 Third.flac','$NSHA')], d" || fail "a sent file is published at once"
pass "send to PC: chunked, resumable, gaps refused, published at once"

OTHER=$(python -c "print('ab'*32)")
[[ $(curl -s -o "$WORK/out.json" -w "%{http_code}" "${P[@]}" "${JSON[@]}" -X POST "$S/api/v1/music/uploads" \
  -d "{\"library\":$MID,\"path\":\"Rock/Album/01 First.flac\",\"size\":5,\"sha256\":\"$OTHER\"}") == 409 ]] || fail "overwrite must be refused"
J "assert d['error']=='exists' and d['detail']['sha256']=='$WANT', d" <"$WORK/out.json" || fail "409 names the PC's file"
[[ $(curl -s -o /dev/null -w "%{http_code}" "${P[@]}" "${JSON[@]}" -X POST "$S/api/v1/music/uploads" \
  -d "{\"library\":$MID,\"path\":\"Rock/a?b.flac\",\"size\":5,\"sha256\":\"$OTHER\"}") == 400 ]] || fail "names Windows can't hold"
[[ $(curl -s -o /dev/null -w "%{http_code}" "${P[@]}" "${JSON[@]}" -X POST "$S/api/v1/music/uploads" \
  -d "{\"library\":$MID,\"path\":\"Rock/notes.txt\",\"size\":5,\"sha256\":\"$OTHER\"}") == 400 ]] || fail "only music and artwork"
pass "uploads never overwrite, and only take music with names Windows can hold"

# Send to PC a changed copy: the PC's copy goes to the Trash first.
rnd "$WORK/v2.mp3" 210000
V2=$(sha "$WORK/v2.mp3"); OLD2=$(sha "$M/Rock/Album/02 Second.mp3")
U2=$(curl -sf "${P[@]}" "${JSON[@]}" -X POST "$S/api/v1/music/uploads" \
  -d "{\"library\":$MID,\"path\":\"Rock/Album/02 Second.mp3\",\"size\":210000,\"sha256\":\"$V2\",\"replaces\":\"$OLD2\"}" | J "print(d['upload_id'])" | tr -d '\r')
curl -sf "${P[@]}" -X PUT --data-binary "@$WORK/v2.mp3" "$S/api/v1/music/uploads/$U2?offset=0" >/dev/null
curl -sf "${P[@]}" -X POST "$S/api/v1/music/uploads/$U2/commit" | J "assert d['replaced_trash_id']" || fail "replace commit"
[[ $(sha "$M/Rock/Album/02 Second.mp3") == "$V2" ]] || fail "replaced on the PC"
curl -sf "${P[@]}" "$S/api/v1/trash" | J "assert any(t['original_path']=='Rock/Album/02 Second.mp3' for t in d), d" || fail "replaced copy in the Trash"
pass "a changed copy replaces the PC's, which waits in the Trash"

DEL="{\"library\":$MID,\"items\":[{\"path\":\"Rock/Album/01 First.flac\",\"sha256\":\"$WANT\"}]"
curl -sf "${P[@]}" "${JSON[@]}" -X POST "$S/api/v1/music/delete" -d "$DEL,\"dry_run\":true}" | J "assert [t['trash_id'] for t in d['trashed']]==[0], d" || fail "dry run"
[[ -f "$M/Rock/Album/01 First.flac" ]] || fail "a dry run deletes nothing"
curl -sf "${P[@]}" "${JSON[@]}" -X POST "$S/api/v1/music/delete" \
  -d "{\"library\":$MID,\"items\":[{\"path\":\"Rock/Album/01 First.flac\",\"sha256\":\"$OTHER\"}]}" \
  | J "assert d['refused']==[{'path':'Rock/Album/01 First.flac','reason':'changed'}], d" || fail "a file changed on the PC since is refused"
TID=$(curl -sf "${P[@]}" "${JSON[@]}" -X POST "$S/api/v1/music/delete" -d "$DEL}" | J "print(d['trashed'][0]['trash_id'])" | tr -d '\r')
[[ ! -f "$M/Rock/Album/01 First.flac" ]] || fail "deleted on the PC"
curl -sf "${C[@]}" "$S/api/v1/alerts" | J "assert any(a['title']=='Music moved to the Trash' and 'Test Phone' in a['detail'] for a in d), d" || fail "alert on the PC"
CUR2=$(curl -sf "${P[@]}" "$S/api/v1/music/changes?library=$MID&cache_id=$CID&since=$CUR" | J "e=[x for x in d['entries'] if x['path']=='Rock/Album/01 First.flac']; assert e and e[-1]['deleted'], d; print(d['cursor'])" | tr -d '\r') \
  || fail "the delete reaches phones as a tombstone"
pass "delete: dry run, changed files refused, Trash, alert, tombstone"

curl -sf "${P[@]}" -X POST "$S/api/v1/trash/$TID/restore" >/dev/null || fail "a phone undoes its delete"
[[ -f "$M/Rock/Album/01 First.flac" ]] || fail "restored on the PC"
for _ in $(seq 1 30); do
  BACK=$(curl -sf "${P[@]}" "$S/api/v1/music/changes?library=$MID&cache_id=$CID&since=$CUR2" | J "print(int(any(e['path']=='Rock/Album/01 First.flac' and not e['deleted'] and e['sha256']=='$WANT' for e in d['entries'])))" | tr -d '\r')
  [[ "$BACK" == 1 ]] && break; sleep 0.5
done
[[ "$BACK" == 1 ]] || fail "a restored file comes back to phones"
pass "undo: restored from the Trash, back in the feed"

# Explorer-style changes reach phones through the watcher.
mkdir -p "$M/Jazz"; mv "$M/Loose.MP3" "$M/Jazz/Loose.MP3"
for _ in $(seq 1 30); do
  MV=$(curl -sf "${P[@]}" "$S/api/v1/music/changes?library=$MID&cache_id=$CID&since=$CUR2" | J "e={x['path']:x['deleted'] for x in d['entries']}; print(int(e.get('Loose.MP3') is True and e.get('Jazz/Loose.MP3') is False))" | tr -d '\r')
  [[ "$MV" == 1 ]] && break; sleep 0.5
done
[[ "$MV" == 1 ]] || fail "a move in Explorer reaches phones"
pass "a move on the PC: a tombstone and the same checksum at the new path"

# Another account: sees only what it's ticked for, and deletes only what its phones sent.
curl -sf "${C[@]}" "${JSON[@]}" -X POST "$S/api/v1/admin/users" \
  -d '{"username":"kid","display_name":"Kid","password":"another long password","is_admin":false,"library_ids":[]}' >/dev/null
KID=$(curl -sf "${C[@]}" "$S/api/v1/admin/users" | J "print([u['user']['id'] for u in d if u['user']['username']=='kid'][0])" | tr -d '\r')
K=(-b "$WORK/kid.txt" -c "$WORK/kid.txt" -H "x-cloudform: 1")
curl -sf "${K[@]}" "${JSON[@]}" -X POST "$S/api/v1/auth/login" -d '{"username":"kid","password":"another long password"}' >/dev/null
SECRET=$(curl -sf "${K[@]}" "${JSON[@]}" -X POST "$S/api/v1/account/totp/begin" -d '{}' | J "print(d['secret'])" | tr -d '\r')
LAST=-1; next_code
curl -sf "${K[@]}" "${JSON[@]}" -X POST "$S/api/v1/account/totp/confirm" -d "{\"code\":\"$CODE\"}" >/dev/null || fail "kid's authenticator"
KLINK=$(curl -sf "${K[@]}" -X POST "$S/api/v1/devices/pair-code?app=trueform" | J "print(d['pair_url'])" | tr -d '\r')
KCODE=$(python -c "import sys,urllib.parse as u; print(u.parse_qs(u.urlparse(sys.argv[1]).query)['code'][0])" "$KLINK" | tr -d '\r')
KTOK=$(curl -sf "${JSON[@]}" -H "x-cloudform: 1" -X POST "$S/api/v1/pair" \
  -d "{\"code\":\"$KCODE\",\"device\":{\"name\":\"Kid Phone\",\"platform\":\"android\",\"app_version\":\"t\",\"app_version_code\":1}}" | J "print(d['token'])" | tr -d '\r')
KP=(-H "authorization: Bearer $KTOK")
curl -sf "${KP[@]}" "$S/api/v1/music/libraries" | J "assert d['libraries']==[], d" || fail "kid sees nothing until ticked"
curl -sf "${C[@]}" "${JSON[@]}" -X PUT "$S/api/v1/admin/music/libraries/$MID/accounts" -d "{\"account_ids\":[$KID]}" >/dev/null
curl -sf "${KP[@]}" "$S/api/v1/music/libraries" | J "assert [l['name'] for l in d['libraries']]==['Music'], d" || fail "kid ticked for Music"
curl -sf "${C[@]}" "$S/api/v1/admin/users" | J "assert [u['library_ids'] for u in d if u['user']['username']=='kid']==[[]], d" || fail "music grants stay off the Users page"
curl -sf "${KP[@]}" "${JSON[@]}" -X POST "$S/api/v1/music/delete" \
  -d "{\"library\":$MID,\"items\":[{\"path\":\"Rock/Album/03 Third.flac\",\"sha256\":\"$NSHA\"}]}" \
  | J "assert d['refused']==[{'path':'Rock/Album/03 Third.flac','reason':'not_yours'}], d" || fail "kid can't delete what others added"
curl -sf "${KP[@]}" "$S/api/v1/music/changes?library=$MID" | J "assert d['entries'] and not any(e['deletable'] for e in d['entries']), d" || fail "the feed tells kid's phone"
curl -sf "${P[@]}" "$S/api/v1/music/changes?library=$MID" | J "assert all(e['deletable'] for e in d['entries']), d" || fail "an admin may delete any file"
THIRD=$(curl -sf "${KP[@]}" "$S/api/v1/music/changes?library=$MID" | J "print([e['sha256'] for e in d['entries'] if e['path']=='Rock/Album/03 Third.flac'][0])" | tr -d '\r')
rnd "$WORK/kid2.flac" 2000
[[ $(curl -s -o "$WORK/out.json" -w "%{http_code}" "${KP[@]}" "${JSON[@]}" -X POST "$S/api/v1/music/uploads" \
  -d "{\"library\":$MID,\"path\":\"Rock/Album/03 Third.flac\",\"size\":2000,\"sha256\":\"$(sha "$WORK/kid2.flac")\",\"replaces\":\"$THIRD\"}") == 403 ]] \
  || fail "kid can't replace what others added: $(cat "$WORK/out.json")"
rnd "$WORK/kid.flac" 3000; KSHA=$(sha "$WORK/kid.flac")
KU=$(curl -sf "${KP[@]}" "${JSON[@]}" -X POST "$S/api/v1/music/uploads" -d "{\"library\":$MID,\"path\":\"Kid/mine.flac\",\"size\":3000,\"sha256\":\"$KSHA\"}" | J "print(d['upload_id'])" | tr -d '\r')
curl -sf "${KP[@]}" -X PUT --data-binary "@$WORK/kid.flac" "$S/api/v1/music/uploads/$KU?offset=0" >/dev/null
curl -sf "${KP[@]}" -X POST "$S/api/v1/music/uploads/$KU/commit" >/dev/null
curl -sf "${KP[@]}" "$S/api/v1/music/changes?library=$MID" | J "e={x['path']:x['deletable'] for x in d['entries']}; assert e['Kid/mine.flac'] and not e['Rock/Album/03 Third.flac'], e" \
  || fail "kid's phone may delete what it sent"
curl -sf "${KP[@]}" "${JSON[@]}" -X POST "$S/api/v1/music/delete" -d "{\"library\":$MID,\"items\":[{\"path\":\"Kid/mine.flac\",\"sha256\":\"$KSHA\"}]}" \
  | J "assert len(d['trashed'])==1 and not d['refused'], d" || fail "kid deletes what kid sent"
pass "another account: sees what it's ticked for, deletes only what its phones sent"

# A drive pulled: that library pauses, the other one keeps answering.
mv "$WORK/lib/HiRes/.cloudform/library.json" "$WORK/library.json.away"
[[ $(curl -s -o "$WORK/out.json" -w "%{http_code}" "${P[@]}" "$S/api/v1/music/file?library=$HID&path=Classical%2Fa.flac") == 503 ]] \
  && grep -q library_offline "$WORK/out.json" || fail "an offline library answers 503 library_offline"
curl -sf "${P[@]}" "$S/api/v1/music/libraries" | J "l={x['name']:x['online'] for x in d['libraries']}; assert l=={'Music':True,'HiRes':False}, l" || fail "online flags"
[[ $(curl -s -o /dev/null -w "%{http_code}" "${P[@]}" -H "Range: bytes=0-0" "$F") == 206 ]] || fail "the other library still answers"
mv "$WORK/library.json.away" "$WORK/lib/HiRes/.cloudform/library.json"
pass "one library offline, the other syncs"

curl -sf "${P[@]}" "${JSON[@]}" -X PUT "$S/api/v1/music/status" -d '{"files":5,"bytes":123,"waiting":0,"decisions":2,"last_sync":1}' >/dev/null
curl -sf "${C[@]}" "$S/api/v1/admin/music" | J "p=[x for x in d['phones'] if x['name']=='Test Phone'][0]; assert p['status']['decisions']==2 and d['enabled'], d" || fail "status on the PC"
curl -sf "${C[@]}" "$S/api/v1/timeline/buckets" | J "assert sum(b['count'] for b in d['buckets'])==0, d" || fail "covers must never show in Photos"
pass "phone status on the PC; music never in Photos"

curl -sf "${C[@]}" "$S/api/v1/admin/settings" | J "d['music_sync']=False; print(json.dumps(d))" >"$WORK/settings.json"
curl -sf "${C[@]}" "${JSON[@]}" -X PUT "$S/api/v1/admin/settings" --data-binary "@$WORK/settings.json" >/dev/null
[[ $(curl -s -o "$WORK/out.json" -w "%{http_code}" "${P[@]}" "$S/api/v1/music/libraries") == 404 ]] && grep -q music_sync_off "$WORK/out.json" \
  || fail "switched off: 404 music_sync_off"
pass "switched off: phones are told so"
echo "music sync e2e: all passed"
