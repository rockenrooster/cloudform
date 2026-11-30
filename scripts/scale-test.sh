#!/usr/bin/env bash
# Scale check: N synthetic photos (default 10000) through pairing, backup, a re-run, the phone's
# listing sync, and a deleted cache rebuilt after a restart. Every file must arrive intact, once.
#   [SIZE=4000x3000] scripts/scale-test.sh [count] [work-dir] [port]
# Builds nothing: run `cargo build -p cf-server -p cf-cli` first. Needs curl, python and ffmpeg.
# SIZE sets the photos' pixel size (default 640x480); with BIN=<repo>/target/release and real-size
# photos it shows the real thumbnail cost.
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
N="${1:-10000}"
SIZE="${SIZE:-640x480}"
WORK="${2:-$ROOT/dev-data/scale}"
PORT="${3:-8451}"
S="http://127.0.0.1:$PORT"
BIN="${BIN:-$ROOT/target/debug}"   # BIN=target/release for real speed
EXE=""; [[ -f "$BIN/cloudform.exe" ]] && EXE=".exe"
J() { python -c "import sys,json; d=json.load(sys.stdin); $1"; }
pass() { echo "  ok  $*"; }
fail() { echo "FAIL  $*"; exit 1; }

rm -rf "$WORK"; mkdir -p "$WORK/lib/Media" "$WORK/phone/DCIM/Camera"
ffmpeg -loglevel error -y -f lavfi -i "testsrc=size=$SIZE" -frames:v 1 -q:v 5 "$WORK/base.jpg"
# One real JPEG, made unique per file by its EXIF date and a JPEG comment (ffmpeg per file is slow).
python - "$ROOT/scripts/make-test-media.py" "$WORK/base.jpg" "$WORK/phone/DCIM/Camera" "$N" <<'EOF'
import importlib.util, os, sys
spec = importlib.util.spec_from_file_location("media", sys.argv[1])
media = importlib.util.module_from_spec(spec)
spec.loader.exec_module(media)
base = open(sys.argv[2], "rb").read()
out, n = sys.argv[3], int(sys.argv[4])
for i in range(n):
    y, m, d = 2019 + i % 8, 1 + i % 12, 1 + i % 28
    hh, mm, ss = i // 3600 % 24, i // 60 % 60, i % 60
    tag = f"cloudform scale test {i}".encode()
    com = b"\xff\xfe" + (len(tag) + 2).to_bytes(2, "big") + tag
    exif = media.exif_app1(f"{y}:{m:02d}:{d:02d} {hh:02d}:{mm:02d}:{ss:02d}")
    with open(os.path.join(out, f"IMG_{y}{m:02d}{d:02d}_{hh:02d}{mm:02d}{ss:02d}_{i}.jpg"), "wb") as f:
        f.write(base[:2] + exif + com + base[2:])
EOF
pass "made $N photos ($(du -sm "$WORK/phone" | cut -f1) MB)"

start_server() {
  "$BIN/cloudform$EXE" serve --data-dir "$WORK/data" --listen "127.0.0.1:$PORT" >>"$WORK/server.log" 2>&1 &
  SERVER=$!
  for _ in $(seq 1 60); do curl -sf "$S/health" >/dev/null && return; sleep 0.5; done
  fail "server didn't start"
}
start_server
trap 'kill $SERVER 2>/dev/null || true' EXIT

C=(-b "$WORK/cookies.txt" -c "$WORK/cookies.txt" -H "x-cloudform: 1")
JSON=(-H "content-type: application/json")
LIBPATH=$(python -c "import os,sys; print(os.path.abspath(sys.argv[1]).replace(os.sep,'/'))" "$WORK/lib/Media")
curl -sf "${C[@]}" "${JSON[@]}" -X POST "$S/api/v1/setup" \
  -d "{\"username\":\"owner\",\"display_name\":\"Owner\",\"password\":\"correct horse battery\",\"libraries\":[{\"name\":\"Media\",\"path\":\"$LIBPATH\",\"writable\":true}]}" >/dev/null
SECRET=$(curl -sf "${C[@]}" "${JSON[@]}" -X POST "$S/api/v1/account/totp/begin" -d '{}' | J "print(d['secret'])" | tr -d '\r')
read -r _ CODE < <(python "$ROOT/scripts/totp.py" "$SECRET" -1 | tr -d '\r')
curl -sf "${C[@]}" "${JSON[@]}" -X POST "$S/api/v1/account/totp/confirm" -d "{\"code\":\"$CODE\"}" >/dev/null || fail "authenticator setup"
LINK=$(curl -sf "${C[@]}" -X POST "$S/api/v1/devices/pair-code" | J "print(d['pair_url'])")
"$BIN/cf-cli$EXE" --profile "$WORK/cli" pair "$LINK" --name "Scale Phone" >/dev/null
pass "server set up, cf-cli paired"

t=$SECONDS
OUT=$("$BIN/cf-cli$EXE" --profile "$WORK/cli" backup "$WORK/phone" 2>/dev/null)
echo "$OUT" | grep -q "Uploaded $N, already there 0, failed 0" || fail "backup: $OUT"
pass "backed up $N photos in $((SECONDS - t)) s"

hashes() { find "$1" -name .cloudform -prune -o -type f -name '*.jpg' -print0 | xargs -0 md5sum | cut -d' ' -f1 | sort; }
diff <(hashes "$WORK/phone") <(hashes "$WORK/lib/Media") >/dev/null || fail "library doesn't hold exactly the phone's photos"
pass "every photo on the PC, identical, none twice"

t=$SECONDS
OUT=$("$BIN/cf-cli$EXE" --profile "$WORK/cli" backup "$WORK/phone" 2>/dev/null)
echo "$OUT" | grep -q "Uploaded 0, already there 0, failed 0" || fail "second run: $OUT"
pass "second run uploads nothing, in $((SECONDS - t)) s"

t=$SECONDS
OUT=$("$BIN/cf-cli$EXE" --profile "$WORK/cli" sync 2>/dev/null)
echo "$OUT" | grep -q "listing has $N items" || fail "listing sync: $OUT"
pass "phone listing synced ($N items) in $((SECONDS - t)) s"

# A deleted cache rebuilds by itself: rescan, then thumbnails for everything.
kill $SERVER; wait $SERVER 2>/dev/null || true
rm -rf "$WORK/data/cache"
t=$SECONDS
start_server
cache_detail() { curl -sf "${C[@]}" "$S/api/v1/admin/health" | J "print([c['detail'] for c in d['checks'] if c['id']=='cache'][0])" | tr -d '\r'; }
for _ in $(seq 1 1800); do
  d=$(cache_detail || echo "?")
  [[ "$d" == *"to go"* || "$d" == *Scanning* || "$d" == "?" ]] || break
  sleep 1
done
grep -o "scanned Media: $N media files[^\"]*" "$WORK/server.log" | tail -1 | grep -q . || fail "rescan didn't find all $N files"
[[ $(find "$WORK/data/cache/thumbs" -type f | wc -l) -ge "$N" ]] || fail "thumbnails missing after rebuild: $d"
pass "deleted cache rebuilt in $((SECONDS - t)) s ($(grep -o "scanned Media: $N media files[^\"]*" "$WORK/server.log" | tail -1 | sed 's/.*in /scan /'); health: $d)"
echo "Scale check passed."
