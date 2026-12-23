#!/usr/bin/env bash
# Update drill (plan: "ship a deliberately broken build to prove the rollback works").
# Runs the real supervisor against a local signed release feed:
#   1. 0.1.0 installed  ->  signed 0.1.1 offered  ->  swap, health check, "installed"; older versions are removed
#   2. signed but broken 0.1.2  ->  health check fails  ->  rollback to 0.1.1, state restored, 0.1.2 marked bad
#   3. re-check offers nothing (bad versions are never retried)
# Needs: cargo, python, the release signing key (default ~/.cloudform/release-signing.key).
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
WORK="${1:-$ROOT/dev-data/drill}"
KEY="${CLOUDFORM_KEY_FILE:-$HOME/.cloudform/release-signing.key}"
PORT=8451; FEED_PORT=9481; S="http://127.0.0.1:$PORT"
J() { python -c "import sys,json; d=json.load(sys.stdin); $1"; }
fail() { echo "FAIL  $*"; exit 1; }
cd "$ROOT"
BIN="${CARGO_TARGET_DIR:-target}/debug"
rm -rf "$WORK"; mkdir -p "$WORK"/{install/versions/0.1.0,build/0.1.1,build/0.1.2,feed,lib}

env -u CLOUDFORM_VERSION cargo build -q -p cf-server -p cf-cli
cp "$BIN/cloudform.exe" "$WORK/install/versions/0.1.0/"; cp "$BIN/cloudform.exe" "$WORK/install/"
printf 0.1.0 > "$WORK/install/current"
printf tray-0.1.0 > "$WORK/install/cloudform-tray.exe"   # stand-ins: nothing here runs the tray icon
for v in 0.0.9 0.0.10; do                                # what updates before 0.1.0 left
  mkdir -p "$WORK/install/versions/$v/ffmpeg"; printf old >"$WORK/install/versions/$v/cloudform.exe"
  printf old >"$WORK/install/versions/$v/ffmpeg/ffmpeg.exe"
done
for f in ffmpeg ffprobe; do printf spare >"$WORK/install/$f.exe"; done   # as setups up to 0.1.82 copied them
CLOUDFORM_VERSION=0.1.1 cargo build -q -p cf-server
cp "$BIN/cloudform.exe" "$WORK/build/0.1.1/"
printf tray-0.1.1 > "$WORK/build/0.1.1/cloudform-tray.exe"   # cf-cli release packs it with the exe
cp "$BIN/cf-cli.exe" "$WORK/build/0.1.2/cloudform.exe"   # signed, but not a server: must roll back
env -u CLOUDFORM_VERSION cargo build -q -p cf-server           # leave the dev build at its normal version

# 0.1.1 ships its own ffmpeg folder (stand-in files: nothing here runs them).
mkdir -p "$WORK/build/ffmpeg"; printf stub >"$WORK/build/ffmpeg/ffmpeg.exe"; printf stub >"$WORK/build/ffmpeg/ffprobe.exe"
"$BIN/cf-cli" release --version 0.1.1 --exe "$WORK/build/0.1.1/cloudform.exe" --key "$KEY" \
  --extra-dir "$WORK/build/ffmpeg" --out "$WORK/feed/0.1.1" --feed-base "http://127.0.0.1:$FEED_PORT" >/dev/null
(cd "$WORK/feed" && exec python -m http.server $FEED_PORT --bind 127.0.0.1) >/dev/null 2>&1 &
FEED=$!
"$WORK/install/cloudform.exe" supervise --install-dir "$WORK/install" --data-dir "$WORK/data" --listen "127.0.0.1:$PORT" >"$WORK/supervisor.log" 2>&1 &
SUP=$!
# Killing the supervisor closes the server's stdin pipe, which makes the server stop cleanly too.
trap 'kill $SUP $FEED 2>/dev/null || true' EXIT
for _ in $(seq 1 30); do curl -sf "$S/health" >/dev/null && curl -sf "http://127.0.0.1:$FEED_PORT/releases.json" >/dev/null && break; sleep 1; done

C=(-b "$WORK/cookies.txt" -c "$WORK/cookies.txt" -H "x-cloudform: 1")
LIB=$(python -c "import os,sys; print(os.path.abspath(sys.argv[1]).replace('\\\\','/'))" "$WORK/lib")
curl -sf "${C[@]}" -H "content-type: application/json" -X POST "$S/api/v1/setup" \
  -d "{\"username\":\"owner\",\"display_name\":\"Owner\",\"password\":\"correct horse battery\",\"libraries\":[{\"name\":\"Lib\",\"path\":\"$LIB\",\"writable\":true}]}" >/dev/null
# Every account needs its authenticator app before anything else.
SECRET=$(curl -sf "${C[@]}" -H "content-type: application/json" -X POST "$S/api/v1/account/totp/begin" -d '{}' | J "print(d['secret'])" | tr -d '\r')
CODE=$(python "$ROOT/scripts/totp.py" "$SECRET" | tr -d '\r' | cut -d' ' -f2)
curl -sf "${C[@]}" -H "content-type: application/json" -X POST "$S/api/v1/account/totp/confirm" -d "{\"code\":\"$CODE\"}" >/dev/null || { echo "FAIL  authenticator setup"; exit 1; }
curl -sf "${C[@]}" "$S/api/v1/admin/settings" | J "d['updates']['feed_url']='http://127.0.0.1:$FEED_PORT/releases.json'; print(json.dumps(d))" >"$WORK/settings.json"
curl -sf "${C[@]}" -H "content-type: application/json" -X PUT "$S/api/v1/admin/settings" --data @"$WORK/settings.json" >/dev/null

wait_version() { for _ in $(seq 1 90); do curl -s --max-time 2 "$S/health" | grep -q "\"$1\"" && return 0; sleep 1; done; return 1; }

[[ $(curl -sf "${C[@]}" -X POST "$S/api/v1/admin/updates/check" | J "print(d['state'])") == ready ]] || fail "0.1.1 not ready"
curl -sf "${C[@]}" -X POST "$S/api/v1/admin/updates/install" >/dev/null
wait_version 0.1.1 || fail "didn't swap to 0.1.1"
echo "  ok  0.1.0 -> 0.1.1 installed"
[[ -f "$WORK/install/versions/0.1.1/ffmpeg/ffprobe.exe" ]] || fail "the release's ffmpeg folder wasn't unpacked"
curl -sf "${C[@]}" "$S/api/v1/admin/health" | J "c=[c for c in d['checks'] if c['id']=='ffmpeg'][0]; assert '0.1.1' in c['detail'] and 'ffmpeg' in c['detail'], c" \
  || fail "0.1.1 should use the ffmpeg it shipped with"
echo "  ok  the new version uses the ffmpeg it shipped with"
# The supervisor replaces them once it has seen the new version healthy too.
for _ in $(seq 1 60); do [[ $(cat "$WORK/install/cloudform-tray.exe") == tray-0.1.1 ]] && break; sleep 0.5; done
[[ $(cat "$WORK/install/cloudform-tray.exe") == tray-0.1.1 ]] || fail "the tray icon program wasn't updated with the server"
cmp -s "$WORK/install/cloudform.exe" "$WORK/install/versions/0.1.1/cloudform.exe" \
  || fail "the program the service starts, which is running, wasn't replaced"
[[ -z $(ls "$WORK/install" | grep '\.new$') ]] || fail "a program that was being put in place was left behind"
echo "  ok  the tray icon program and the one the service starts were updated with it"
BEFORE=$(grep -c "restarting 0.1.1 as asked" "$WORK/supervisor.log" || true)
[[ $(curl -s -o /dev/null -w "%{http_code}" "${C[@]}" -X POST "$S/api/v1/admin/restart") == 202 ]] || fail "restart request"
for _ in $(seq 1 60); do [[ $(grep -c "restarting 0.1.1 as asked" "$WORK/supervisor.log" || true) -gt $BEFORE ]] && break; sleep 0.5; done
wait_version 0.1.1 || fail "not back after a restart"
grep -q "restarting 0.1.1 as asked" "$WORK/supervisor.log" || fail "supervisor didn't restart it"
echo "  ok  restart from the web app (settings that apply on restart)"
# A minute after it started, the new version removes the ones nothing goes back to any more.
for _ in $(seq 1 100); do [[ -d "$WORK/install/versions/0.0.9" || -d "$WORK/install/versions/0.0.10" ]] || break; sleep 1; done
LEFT=$(ls "$WORK/install/versions" | tr '\n' ' ')
[[ "$LEFT" == "0.1.0 0.1.1 " ]] || fail "older versions should go, and only those; left: $LEFT"
[[ -f "$WORK/install/ffmpeg.exe" && -f "$WORK/install/ffprobe.exe" ]] || fail "0.1.0 has no ffmpeg of its own: the spare one must stay"
echo "  ok  the running version and the one before it are kept (with the ffmpeg it needs), older ones removed"

"$BIN/cf-cli" release --version 0.1.2 --exe "$WORK/build/0.1.2/cloudform.exe" --key "$KEY" \
  --out "$WORK/feed/0.1.2" --feed-base "http://127.0.0.1:$FEED_PORT" >/dev/null
[[ $(curl -sf "${C[@]}" -X POST "$S/api/v1/admin/updates/check" | J "print(d['latest']['version'])") == 0.1.2 ]] || fail "0.1.2 not offered"
curl -sf "${C[@]}" -X POST "$S/api/v1/admin/updates/install" >/dev/null
for _ in $(seq 1 90); do grep -q rolled_back "$WORK/data/updates.jsonl" 2>/dev/null && break; sleep 1; done
wait_version 0.1.1 || fail "not back on 0.1.1"
grep -qx 0.1.2 "$WORK/data/bad-versions.txt" || fail "0.1.2 not marked bad"
echo "  ok  broken 0.1.2 rolled back to 0.1.1"

[[ $(curl -sf "${C[@]}" -X POST "$S/api/v1/admin/updates/check" | J "print(d['latest'])") == None ]] || fail "bad version offered again"
echo "  ok  bad version not offered again"

# Power cut in the middle of an update: supervisor and server die together while the new version is
# being checked. The stand-in release (cmd.exe, which just waits) never gets healthy. On the next
# start the supervisor finishes the swap: rolls back, restores the data, marks the version bad.
mkdir -p "$WORK/build/0.1.3"; cp "$(cygpath -u "$COMSPEC")" "$WORK/build/0.1.3/cloudform.exe"
"$BIN/cf-cli" release --version 0.1.3 --exe "$WORK/build/0.1.3/cloudform.exe" --key "$KEY" \
  --out "$WORK/feed/0.1.3" --feed-base "http://127.0.0.1:$FEED_PORT" >/dev/null
[[ $(curl -sf "${C[@]}" -X POST "$S/api/v1/admin/updates/check" | J "print(d['latest']['version'])") == 0.1.3 ]] || fail "0.1.3 not offered"
curl -sf "${C[@]}" -X POST "$S/api/v1/admin/updates/install" >/dev/null
for _ in $(seq 1 400); do [[ "$(cat "$WORK/install/current" 2>/dev/null)" == 0.1.3 ]] && break; sleep 0.05; done
[[ "$(cat "$WORK/install/current")" == 0.1.3 && -f "$WORK/install/update-trial.json" ]] || fail "swap to 0.1.3 didn't start"
MSYS_NO_PATHCONV=1 taskkill /F /T /PID "$(cat /proc/$SUP/winpid)" >/dev/null 2>&1 || true
wait $SUP 2>/dev/null || true
"$WORK/install/cloudform.exe" supervise --install-dir "$WORK/install" --data-dir "$WORK/data" --listen "127.0.0.1:$PORT" >>"$WORK/supervisor.log" 2>&1 &
SUP=$!
for _ in $(seq 1 100); do grep -q '"to":"0.1.3","outcome":"rolled_back"' "$WORK/data/updates.jsonl" 2>/dev/null && break; sleep 1; done
wait_version 0.1.1 || fail "not back on 0.1.1 after the power cut"
grep -qx 0.1.3 "$WORK/data/bad-versions.txt" || fail "0.1.3 not marked bad"
[[ ! -f "$WORK/install/update-trial.json" ]] || fail "the interrupted swap wasn't finished"
[[ $(curl -s -o /dev/null -w "%{http_code}" "${C[@]}" "$S/api/v1/me") == 200 ]] || fail "accounts and sessions must survive"
echo "  ok  power cut mid-update: finished on the next start (rolled back, data intact)"
# A new version that can't even start (antivirus blocking it, a damaged file): the supervisor goes
# straight back to the old one, instead of leaving the PC without CloudForm until someone restarts it.
mkdir -p "$WORK/build/0.1.4"; printf 'not a program' >"$WORK/build/0.1.4/cloudform.exe"
"$BIN/cf-cli" release --version 0.1.4 --exe "$WORK/build/0.1.4/cloudform.exe" --key "$KEY" \
  --out "$WORK/feed/0.1.4" --feed-base "http://127.0.0.1:$FEED_PORT" >/dev/null
[[ $(curl -sf "${C[@]}" -X POST "$S/api/v1/admin/updates/check" | J "print(d['latest']['version'])") == 0.1.4 ]] || fail "0.1.4 not offered"
curl -sf "${C[@]}" -X POST "$S/api/v1/admin/updates/install" >/dev/null
for _ in $(seq 1 90); do grep -q '"to":"0.1.4","outcome":"rolled_back"' "$WORK/data/updates.jsonl" 2>/dev/null && break; sleep 1; done
wait_version 0.1.1 || fail "a version that can't start must leave the old one running"
grep -q "couldn't start" "$WORK/data/updates.jsonl" || fail "the history should say the new version couldn't start"
grep -qx 0.1.4 "$WORK/data/bad-versions.txt" || fail "0.1.4 not marked bad"
[[ "$(cat "$WORK/install/current")" == 0.1.1 ]] || fail "current must point back at 0.1.1, or the next boot tries 0.1.4 again"
echo "  ok  a version that can't start: back on 0.1.1 at once, marked bad"
echo "Update drill passed."
