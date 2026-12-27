#!/usr/bin/env bash
# Photo identity on the drive the work dir is on: albums, hearts and share links must keep their
# photos through Explorer renames and moves, server restarts, and a deleted (rebuilt) cache.
#   scripts/identity-check.sh [work-dir] [port]
# Run it once with the work dir on a normal NTFS drive and once on a drive pool.
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
WORK="${1:-$ROOT/dev-data/identity}"
PORT="${2:-8451}"
S="http://127.0.0.1:$PORT"
BIN="${BIN:-$ROOT/target/debug}"
EXE=""; [[ -f "$BIN/cloudform.exe" ]] && EXE=".exe"
J() { python -c "import sys,json; d=json.load(sys.stdin); $1"; }
pass() { echo "  ok  $*"; }
fail() { echo "FAIL  $*"; exit 1; }

rm -rf "$WORK"; mkdir -p "$WORK/lib/Media"
python "$ROOT/scripts/make-test-media.py" "$WORK/phone" 8 >/dev/null 2>&1
start() {
  "$BIN/cloudform$EXE" serve --data-dir "$WORK/data" --listen "127.0.0.1:$PORT" >>"$WORK/server.log" 2>&1 &
  SERVER=$!
  for _ in $(seq 1 40); do curl -sf "$S/health" >/dev/null && return 0; sleep 0.25; done
  fail "server didn't start"
}
# Waits until a check holds, for 30 seconds at most; what comes after it says what's wrong if it never does.
until_ok() { for _ in $(seq 1 150); do "$@" >/dev/null 2>&1 && return 0; sleep 0.2; done; return 0; }
stop() { kill $SERVER 2>/dev/null || true; wait $SERVER 2>/dev/null || true; }
trap 'kill $SERVER 2>/dev/null || true' EXIT
# Starts it again and waits until it has looked through the library once.
scans() { grep -c "scanned Media" "$WORK/server.log" || true; }
again() { local n; n=$(scans); start; scanned() { (( $(scans) > n )); }; until_ok scanned; }
start
C=(-b "$WORK/cookies.txt" -c "$WORK/cookies.txt" -H "x-cloudform: 1")
JSON=(-H "content-type: application/json")
LIBPATH=$(python -c "import os,sys; print(os.path.abspath(sys.argv[1]).replace('\\\\','/'))" "$WORK/lib/Media")
curl -sf "${C[@]}" "${JSON[@]}" -X POST "$S/api/v1/setup" \
  -d "{\"username\":\"owner\",\"display_name\":\"Owner\",\"password\":\"correct horse battery\",\"libraries\":[{\"name\":\"Media\",\"path\":\"$LIBPATH\",\"writable\":true}]}" >/dev/null
# Every account needs its authenticator app before anything else.
SECRET=$(curl -sf "${C[@]}" "${JSON[@]}" -X POST "$S/api/v1/account/totp/begin" -d '{}' | J "print(d['secret'])" | tr -d '\r')
CODE=$(python "$ROOT/scripts/totp.py" "$SECRET" | tr -d '\r' | cut -d' ' -f2)
curl -sf "${C[@]}" "${JSON[@]}" -X POST "$S/api/v1/account/totp/confirm" -d "{\"code\":\"$CODE\"}" >/dev/null || fail "authenticator setup"
LINK=$(curl -sf "${C[@]}" -X POST "$S/api/v1/devices/pair-code" | J "print(d['pair_url'])")
"$BIN/cf-cli$EXE" --profile "$WORK/cli" pair "$LINK" --name "Phone" >/dev/null
SENT=$("$BIN/cf-cli$EXE" --profile "$WORK/cli" backup "$WORK/phone" 2>/dev/null | sed -n 's/.*Uploaded \([0-9]*\),.*/\1/p')
listed() { [[ $(curl -sf "${C[@]}" "$S/api/v1/timeline/buckets" | J "print(sum(b['count'] for b in d['buckets']))" | tr -d '\r') == "$SENT" ]]; }
until_ok listed; listed || fail "the $SENT photos sent aren't all listed"
MODE=$(grep -q "tracking files by path" "$WORK/server.log" && echo "path (drive pool)" || echo "file ids (normal drive)")
echo "      identity mode: $MODE"

# Three photos: one goes in an album, one gets a heart, one is shared.
mapfile -t PICK < <(curl -sf "${C[@]}" "$S/api/v1/search?kind=image&limit=50" | J "[print(i['uid'], i['path']) for i in [x for x in d['items'] if '/' in x['path']][:3]]" | tr -d '\r')
(( ${#PICK[@]} == 3 )) || fail "need three photos in year folders"
read -r A PA <<<"${PICK[0]}"; read -r B PB <<<"${PICK[1]}"; read -r CC PC <<<"${PICK[2]}"
L="$WORK/lib/Media"
ALBUM=$(curl -sf "${C[@]}" "${JSON[@]}" -X POST "$S/api/v1/albums" -d "{\"name\":\"Keep\",\"items\":[\"$A\"]}" | J "print(d['id'])")
curl -sf "${C[@]}" -X PUT "$S/api/v1/favorites/$B" >/dev/null
TOKEN=$(curl -sf "${C[@]}" "${JSON[@]}" -X POST "$S/api/v1/shares" -d "{\"target\":{\"type\":\"items\",\"uids\":[\"$CC\"]},\"title\":\"One\"}" | J "print(d['token'])")

check() {
  local what=$1
  local in_album hearts shared
  in_album=$(curl -sf "${C[@]}" "$S/api/v1/albums" | J "print([a['count'] for a in d if a['name']=='Keep'][0])")
  hearts=$(curl -sf "${C[@]}" "$S/api/v1/favorites" | J "print(len(d['items']))")
  shared=$(curl -sf "$S/s/$TOKEN" | python -c "import sys; print(sys.stdin.read().count('$CC'))") # the very photo
  [[ "$in_album" == 1 && "$hearts" == 1 && "$shared" -ge 1 ]] || fail "$what: album $in_album, hearts $hearts, shared $shared"
  pass "$what: album, heart and share link keep their photos"
}
check "at first"

# Explorer: rename the album photo, move the hearted one into a new folder, rename the shared one.
mv "$L/$PA" "$L/$(dirname "$PA")/renamed-$(basename "$PA")"
mkdir -p "$L/$(dirname "$PB")/Trip"
mv "$L/$PB" "$L/$(dirname "$PB")/Trip/$(basename "$PB")"
mv "$L/$PC" "$L/$(dirname "$PC")/x-$(basename "$PC")"
finds() { curl -sf "${C[@]}" "$S/api/v1/search?q=$1" | J "assert len(d['items'])==1, d"; }
seen() { finds "renamed-$(basename "$PA")" && finds "Trip/$(basename "$PB")" && finds "x-$(basename "$PC")"; }
until_ok seen; seen || fail "the server never saw the renames and the move"
check "after renames and a move in Explorer"

stop; again
check "after a restart"

# Renamed while the server was off.
stop
mv "$L/$(dirname "$PA")/renamed-$(basename "$PA")" "$L/$(dirname "$PA")/again-$(basename "$PA")"
again; finds "again-$(basename "$PA")" || fail "the server never saw the rename"
check "after a rename while stopped"

# The cache is disposable: delete it and everything must still line up.
stop
rm -rf "$WORK/data/cache"
again
check "after deleting the cache"
echo "Identity checks passed ($MODE)."
