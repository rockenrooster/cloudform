#!/usr/bin/env bash
# The plan's "reboot the phone mid-backlog" and "dropped Wi-Fi" tests, on an emulator (or a phone
# over adb): three new videos start backing up on a slowed network, then in the middle of an upload
# the phone reboots (or loses Wi-Fi and mobile data for a minute), and, without anyone opening the
# app, every video must reach the PC byte for byte, once.
#   ANDROID_SERIAL=emulator-5554 scripts/phone-reboot-test.sh <library folder the phone backs up into> [reboot|network]
# Needs: the app installed and paired with a server writing into that folder, ffmpeg, adb.
set -euo pipefail
adb() { MSYS_NO_PATHCONV=1 command adb "$@"; }   # device paths must reach adb as written
W() { if command -v cygpath >/dev/null; then cygpath -w "$1"; else echo "$1"; fi; }   # local paths for adb
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
LIB="$1"; MODE="${2:-reboot}"
WORK="$ROOT/dev-data/reboot-test"; rm -rf "$WORK"; mkdir -p "$WORK"
net() { adb shell svc wifi "$1"; adb shell svc data "$1"; }
fail() { adb emu network speed full >/dev/null 2>&1 || true; net enable || true; echo "FAIL  $*"; exit 1; }
tmp_bytes() { find "$LIB/.cloudform/tmp" -type f -printf '%s\n' 2>/dev/null | awk '{s += $1} END {print s + 0}'; }
emu() { adb emu "$@" >/dev/null 2>&1 || true; }   # network shaping exists on emulators only
YEAR=$(date +%Y); STAMP=$(date +%Y%m%d_%H%M)

# A random tag in each file makes its content new, so nothing matches an earlier upload.
for i in 1 2 3; do
  ffmpeg -y -loglevel error -f lavfi -i "testsrc2=size=1920x1080:rate=30" -t 30 \
    -c:v libx264 -preset ultrafast -crf 16 -pix_fmt yuv420p -metadata "comment=$RANDOM$RANDOM$i" \
    "$WORK/VID_${STAMP}0${i}.mp4"
done
for f in "$WORK"/*.mp4; do
  n=$(basename "$f")
  adb push "$(W "$f")" "/sdcard/DCIM/Camera/$n" >/dev/null
  adb shell am broadcast -a android.intent.action.MEDIA_SCANNER_SCAN_FILE -d "file:///sdcard/DCIM/Camera/$n" >/dev/null
done
emu network speed hsdpa
touch "$WORK/start"   # only uploads written from now on count (not a part left by an earlier run)
adb shell monkey -p io.github.rockenrooster.cloudform -c android.intent.category.LAUNCHER 1 >/dev/null 2>&1
for _ in $(seq 1 300); do
  part=$(find "$LIB/.cloudform/tmp" -type f -size +20M -newer "$WORK/start" 2>/dev/null | head -1)
  [[ -n "$part" ]] && break; sleep 0.5
done
[[ -n "$part" ]] || fail "no upload started"
MB=$(( $(stat -c %s "$part") / 1048576 ))
if [[ "$MODE" == network ]]; then
  echo "  ..  Wi-Fi and mobile data off for a minute, with $MB MB of a video on the PC"
  net disable; sleep 5; before=$(tmp_bytes)
  sleep 55; after=$(tmp_bytes)
  (( after - before < 8 * 1048576 )) || fail "uploads went on with the network off: is it really off?"
  net enable
else
  echo "  ..  rebooting with $MB MB of a video on the PC"
  adb reboot
  sleep 15; adb wait-for-device
  for _ in $(seq 1 120); do [[ "$(adb shell getprop sys.boot_completed 2>/dev/null | tr -d '\r')" == 1 ]] && break; sleep 2; done
fi
emu network speed full
for _ in $(seq 1 120); do
  n=$(find "$LIB/$YEAR" -name "VID_${STAMP}0*.mp4" 2>/dev/null | wc -l)
  [[ "$n" == 3 ]] && break; sleep 5
done
[[ "$n" == 3 ]] || fail "only $n of 3 videos arrived afterwards"
for f in "$WORK"/*.mp4; do
  n=$(basename "$f")
  cmp -s "$f" "$LIB/$YEAR/$n" || fail "$n differs from the phone's copy"
done
[[ -z $(find "$LIB/$YEAR" -name "VID_${STAMP}0* (*" | head -1) ]] || fail "duplicate copies"
what="rebooted"; [[ "$MODE" == network ]] && what="network dropped"
echo "  ok  $what mid-upload: the backup carried on by itself; every video arrived intact, once"
