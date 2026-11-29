#!/usr/bin/env bash
# End-to-end smoke test against a local dev server (Git Bash on Windows, or any bash).
#   scripts/e2e-smoke.sh [work-dir] [port]
# Builds nothing: run `cargo build -p cf-server -p cf-cli` first. Needs curl, python and ffmpeg.
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
WORK="${1:-$ROOT/dev-data/e2e}"
PORT="${2:-8431}"
S="http://127.0.0.1:$PORT"
BIN="$ROOT/target/debug"
EXE=""; [[ -f "$BIN/cloudform.exe" ]] && EXE=".exe"
J() { python -c "import sys,json; d=json.load(sys.stdin); $1"; }
pass() { echo "  ok  $*"; }
fail() { echo "FAIL  $*"; exit 1; }

rm -rf "$WORK"; mkdir -p "$WORK/lib/Media/2025"
python "$ROOT/scripts/make-test-media.py" "$WORK/phone" 12 >/dev/null 2>&1
cp "$WORK/phone/DCIM/Camera/IMG_20250608_110100.jpg" "$WORK/lib/Media/2025/"   # "already synced" file
"$BIN/cloudform$EXE" serve --data-dir "$WORK/data" --listen "127.0.0.1:$PORT" >"$WORK/server.log" 2>&1 &
SERVER=$!
trap 'kill $SERVER 2>/dev/null || true' EXIT
for _ in $(seq 1 30); do curl -sf "$S/health" >/dev/null && break; sleep 0.5; done
curl -sf "$S/health" >/dev/null || fail "server didn't start"; pass "server up"

C=(-b "$WORK/cookies.txt" -c "$WORK/cookies.txt" -H "x-cloudform: 1")
JSON=(-H "content-type: application/json")
LIBPATH=$(python -c "import os,sys; print(os.path.abspath(sys.argv[1]).replace('\\\\','/'))" "$WORK/lib/Media")
curl -sf "${C[@]}" "${JSON[@]}" -X POST "$S/api/v1/setup" \
  -d "{\"username\":\"owner\",\"display_name\":\"Owner\",\"password\":\"correct horse battery\",\"libraries\":[{\"name\":\"Media\",\"path\":\"$LIBPATH\",\"writable\":true}]}" >/dev/null
pass "first-run setup"

LINK=$(curl -sf "${C[@]}" -X POST "$S/api/v1/devices/pair-code" | J "print(d['pair_url'])")
"$BIN/cf-cli$EXE" --profile "$WORK/cli" pair "$LINK" --name "Test Phone" >/dev/null
pass "pair cf-cli"

OUT=$("$BIN/cf-cli$EXE" --profile "$WORK/cli" backup "$WORK/phone" 2>/dev/null)
echo "$OUT" | grep -q "Uploaded 14, already there 1, failed 0" || fail "backup: $OUT"
pass "backup: 14 uploaded, pre-existing file matched by hash"
[[ -f "$WORK/lib/Media/2023/IMG_20240101_100000.jpg" ]] || fail "EXIF date should beat the file name"
[[ -f "$WORK/lib/Media/2024/IMG_20240422_130300.jpg" ]] || fail "file-name date"
[[ -f "$WORK/lib/Media/2026/Screenshot_20261231-235900.png.jpg" ]] || fail "New Year's Eve shot must stay in 2026"
pass "year folders from EXIF, then file name"
OUT=$("$BIN/cf-cli$EXE" --profile "$WORK/cli" backup "$WORK/phone" 2>/dev/null)
echo "$OUT" | grep -q "0 new or changed" || fail "second run should send nothing: $OUT"
pass "second run sends nothing"

sleep 3
N=$(curl -sf "${C[@]}" "$S/api/v1/timeline/buckets" | J "print(sum(b['count'] for b in d['buckets']))")
[[ "$N" == "15" ]] || fail "timeline count $N"
pass "timeline lists 15 items"

UIDS=$(curl -sf "${C[@]}" "$S/api/v1/folders?library_id=1&dir=2026" | J "print(json.dumps([i['uid'] for i in d['items'] if i['kind']=='image'][:2]))")
V=$(curl -sf "${C[@]}" "$S/api/v1/folders?library_id=1&dir=2026" | J "print([i['uid'] for i in d['items'] if i['kind']=='video'][0])")
[[ $(curl -s "${C[@]}" -o /dev/null -w "%{http_code}" "$S/api/v1/media/$V/thumb") == 200 ]] || fail "video poster"
[[ $(curl -s "${C[@]}" -o /dev/null -w "%{http_code}" -H "Range: bytes=0-9" "$S/api/v1/media/$V/original") == 206 ]] || fail "range"
pass "thumbnails, video poster, range requests"

curl -sf "${C[@]}" "${JSON[@]}" -X POST "$S/api/v1/albums" -d "{\"name\":\"Picks\",\"items\":$UIDS}" >/dev/null
FA=$(curl -sf "${C[@]}" "${JSON[@]}" -X POST "$S/api/v1/albums" -d "{\"name\":\"Ski Trip\",\"items\":$UIDS,\"move_into_folder\":true}" | J "print(d['id'])")
[[ -d "$WORK/lib/Media/2026/Ski Trip" ]] || fail "folder album folder"
sleep 2
CNT=$(curl -sf "${C[@]}" "$S/api/v1/albums" | J "print([a['count'] for a in d if a['name']=='Picks'][0])")
[[ "$CNT" == "2" ]] || fail "curated album lost items after the move ($CNT)"
pass "folder album moved files; curated album kept them"
ENC=$(python -c "import urllib.parse,sys; print(urllib.parse.quote(sys.argv[1], safe=''))" "$FA")
curl -sf "${C[@]}" -X DELETE "$S/api/v1/albums/$ENC" >/dev/null
[[ ! -d "$WORK/lib/Media/2026/Ski Trip" ]] || fail "deleting the folder album should move photos back"
pass "deleting a folder album moves photos back"

TOKEN=$(curl -sf "${C[@]}" "${JSON[@]}" -X POST "$S/api/v1/shares" -d "{\"target\":{\"type\":\"folder\",\"library_id\":1,\"dir\":\"2025\"},\"title\":\"Summer\"}" | J "print(d['token'])")
PAGE=$(curl -sf "$S/s/$TOKEN")
echo "$PAGE" | grep -q 'og:title' || fail "share page OG tags"
curl -sf "$S/s/$TOKEN/zip" -o "$WORK/share.zip"
python -c "import zipfile,sys; z=zipfile.ZipFile(sys.argv[1]); assert len(z.namelist())>=4, z.namelist()" "$WORK/share.zip" || fail "zip"
pass "share link page + streamed zip"
PTOK=$(curl -sf "${C[@]}" "${JSON[@]}" -X POST "$S/api/v1/shares" -d "{\"target\":{\"type\":\"folder\",\"library_id\":1,\"dir\":\"2024\"},\"password\":\"open sesame\"}" | J "print(d['token'])")
curl -sf "$S/s/$PTOK" | grep -q 'type="password"' || fail "password page"
[[ $(curl -s -o /dev/null -w "%{http_code}" "$S/s/$PTOK/zip") == 404 ]] || fail "locked zip must not download"
curl -s -c "$WORK/share-cookie.txt" -o /dev/null --data-urlencode "password=open sesame" "$S/s/$PTOK/unlock"
[[ $(curl -s -b "$WORK/share-cookie.txt" -o /dev/null -w "%{http_code}" "$S/s/$PTOK/zip") == 200 ]] || fail "unlocked zip"
pass "password-protected share"

curl -sf "${C[@]}" "${JSON[@]}" -X POST "$S/api/v1/files/delete" -d '{"library_id":1,"paths":["2025/IMG_20250608_110100.jpg"]}' >/dev/null
[[ ! -f "$WORK/lib/Media/2025/IMG_20250608_110100.jpg" ]] || fail "delete"
TID=$(curl -sf "${C[@]}" "$S/api/v1/trash" | J "print(d[0]['id'])")
curl -sf "${C[@]}" -X POST "$S/api/v1/trash/$TID/restore" >/dev/null
[[ -f "$WORK/lib/Media/2025/IMG_20250608_110100.jpg" ]] || fail "restore"
pass "delete to trash and restore"

[[ $(curl -s -o /dev/null -w "%{http_code}" -X POST "$S/api/v1/files/delete" -H "content-type: application/json" -b "$WORK/cookies.txt" -d '{}') == 403 ]] || fail "CSRF guard"
pass "CSRF header required"

# A rename in Explorer (outside Cloudform) keeps the photo's albums and identity.
OLD=IMG_20260824_211100.jpg   # one of the two photos in the curated album "Picks"
UIDBEFORE=$(curl -sf "${C[@]}" "$S/api/v1/folders?library_id=1&dir=2026" | J "print([i['uid'] for i in d['items'] if i['path'].endswith('/$OLD')][0])")
mv "$WORK/lib/Media/2026/$OLD" "$WORK/lib/Media/2026/renamed-$OLD"
sleep 4
UIDAFTER=$(curl -sf "${C[@]}" "$S/api/v1/folders?library_id=1&dir=2026" | J "print([i['uid'] for i in d['items'] if i['path'].endswith('/renamed-$OLD')][0])")
[[ "$UIDBEFORE" == "$UIDAFTER" ]] || fail "rename changed the item id ($UIDBEFORE -> $UIDAFTER)"
CNT=$(curl -sf "${C[@]}" "$S/api/v1/albums" | J "print([a['count'] for a in d if a['name']=='Picks'][0])")
[[ "$CNT" == "2" ]] || fail "album lost a renamed photo ($CNT)"
pass "rename outside Cloudform keeps identity and albums"

# Behind a trusted proxy, an internet client needs MFA and never reaches admin pages.
curl -sf "${C[@]}" "$S/api/v1/admin/settings" | J "d['trusted_proxies']=['127.0.0.1']; print(json.dumps(d))" >"$WORK/settings.json"
curl -sf "${C[@]}" -H "content-type: application/json" -X PUT "$S/api/v1/admin/settings" --data @"$WORK/settings.json" >/dev/null
OUTSIDE=(-H "x-forwarded-for: 203.0.113.9" -H "x-cloudform: 1")
CODE=$(curl -s -o "$WORK/out.json" -w "%{http_code}" "${OUTSIDE[@]}" -H "content-type: application/json" -X POST "$S/api/v1/auth/login" -d '{"username":"owner","password":"correct horse battery"}')
[[ "$CODE" == 403 ]] && grep -q mfa_setup_required "$WORK/out.json" || fail "outside login without MFA must be refused ($CODE)"
[[ $(curl -s -o /dev/null -w "%{http_code}" -b "$WORK/cookies.txt" "${OUTSIDE[@]}" "$S/api/v1/admin/settings") == 403 ]] || fail "admin page reachable from outside"
[[ $(curl -s -o /dev/null -w "%{http_code}" -H "x-forwarded-for: 192.168.1.20" -b "$WORK/cookies.txt" "$S/api/v1/admin/settings") == 200 ]] || fail "admin page blocked at home"
pass "outside: MFA required, admin pages home-only"

# Away from home: the paired (home) address is unreachable, the public address works.
curl -sf "${C[@]}" "$S/api/v1/admin/settings" | J "d['public_url']='$S'; d['trusted_proxies']=[]; print(json.dumps(d))" >"$WORK/settings.json"
curl -sf "${C[@]}" -H "content-type: application/json" -X PUT "$S/api/v1/admin/settings" --data @"$WORK/settings.json" >/dev/null
LINK=$(curl -sf "${C[@]}" -X POST "$S/api/v1/devices/pair-code" | J "print(d['pair_url'])")
"$BIN/cf-cli$EXE" --profile "$WORK/cli2" pair "$LINK" --name "Away Phone" >/dev/null
python -c "import json,sys; p=json.load(open(sys.argv[1])); assert sys.argv[2] in p['alt_urls'], p; p['server_url']='http://127.0.0.1:9'; json.dump(p,open(sys.argv[1],'w'))" "$WORK/cli2/profile.json" "$S"
mkdir -p "$WORK/away/DCIM"; python -c "import os,sys; open(sys.argv[1],'wb').write(os.urandom(300000))" "$WORK/away/DCIM/VID_20261103_090000.mp4"
OUT=$("$BIN/cf-cli$EXE" --profile "$WORK/cli2" backup "$WORK/away" 2>/dev/null)
echo "$OUT" | grep -q "Uploaded 1," || fail "failover to the public address: $OUT"
pass "home address unreachable: backup fails over to the public address"

# --- Fault injection: kill the phone side, then the server, in the middle of an upload. ---
sha() { python -c "import hashlib,sys; print(hashlib.sha256(open(sys.argv[1],'rb').read()).hexdigest())" "$1"; }
mkdir -p "$WORK/big1/DCIM" "$WORK/big2/DCIM"
python -c "import os,sys; open(sys.argv[1],'wb').write(os.urandom(400*1024*1024))" "$WORK/big1/DCIM/VID_20261001_101010.mp4"
# Waits until the server holds part of an upload, then echoes its size in MB.
wait_partial() {
  for _ in $(seq 1 600); do
    local f; f=$(find "$WORK/lib/Media/.cloudform/tmp" -name "*.mp4" -size +16M 2>/dev/null | head -1)
    if [[ -n "$f" ]]; then echo $(($(stat -c %s "$f") / 1048576)); return 0; fi
    sleep 0.02
  done
  return 1
}
"$BIN/cf-cli$EXE" --profile "$WORK/cli" backup "$WORK/big1" >/dev/null 2>&1 &
CLI=$!
MB=$(wait_partial) || fail "upload never started"
kill $CLI 2>/dev/null || true; wait $CLI 2>/dev/null || true
echo "      client killed with ${MB} MB of 400 on the server"
OUT=$("$BIN/cf-cli$EXE" --profile "$WORK/cli" backup "$WORK/big1" 2>/dev/null)
echo "$OUT" | grep -q "Uploaded 1," || fail "resume after client kill: $OUT"
[[ $(sha "$WORK/big1/DCIM/VID_20261001_101010.mp4") == $(sha "$WORK/lib/Media/2026/VID_20261001_101010.mp4") ]] || fail "resumed file differs"
pass "client killed mid-upload: resumed, file identical"

python -c "import os,sys; open(sys.argv[1],'wb').write(os.urandom(400*1024*1024))" "$WORK/big2/DCIM/VID_20261002_101010.mp4"
"$BIN/cf-cli$EXE" --profile "$WORK/cli" backup "$WORK/big2" >"$WORK/cli-during-crash.log" 2>&1 &
CLI=$!
MB=$(wait_partial) || fail "upload never started"
kill $SERVER 2>/dev/null || true; wait $SERVER 2>/dev/null || true; wait $CLI 2>/dev/null || true
echo "      server killed with ${MB} MB of 400 received"
"$BIN/cloudform$EXE" serve --data-dir "$WORK/data" --listen "127.0.0.1:$PORT" >>"$WORK/server.log" 2>&1 &
SERVER=$!
for _ in $(seq 1 30); do curl -sf "$S/health" >/dev/null && break; sleep 0.5; done
OUT=$("$BIN/cf-cli$EXE" --profile "$WORK/cli" backup "$WORK/big2" 2>/dev/null)
echo "$OUT" | grep -q "Uploaded 1," || fail "resume after server kill: $OUT"
[[ $(sha "$WORK/big2/DCIM/VID_20261002_101010.mp4") == $(sha "$WORK/lib/Media/2026/VID_20261002_101010.mp4") ]] || fail "file differs after server crash"
[[ -z $(find "$WORK/lib/Media/2026" -name "*.part" -o -name "*(2)*" | head -1) ]] || fail "stray partial or duplicate files"
pass "server killed mid-upload: resumed after restart, file identical, no duplicates"
echo "All e2e checks passed."
