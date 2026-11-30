#!/usr/bin/env bash
# Tiny helpers for driving the app on an emulator during manual and scripted tests.
#   source scripts/adb-ui.sh; tap_text "Continue"; shot dev-data/x.png
export MSYS_NO_PATHCONV=1

# Taps the first on-screen element whose text or content description contains $1.
tap_text() {
  local xml
  xml=$(adb exec-out uiautomator dump /dev/tty 2>/dev/null)
  local b
  b=$(python -c '
import re, sys
xml, want = sys.stdin.read(), sys.argv[1]
nodes = []
for m in re.finditer(r"<node [^>]*>", xml):
    n = m.group(0)
    t = re.search(r" text=\"([^\"]*)\"", n); d = re.search(r" content-desc=\"([^\"]*)\"", n)
    labels = [x.group(1) for x in (t, d) if x]
    b = re.search(r"bounds=\"\[(\d+),(\d+)\]\[(\d+),(\d+)\]\"", n)
    if b: nodes.append((labels, tuple(map(int, b.groups()))))
# Exact label first (a button named "Allow"), then any label containing the text.
hit = next((bb for ls, bb in nodes if want in [l.strip() for l in ls]), None) or next((bb for ls, bb in nodes if any(want in l for l in ls)), None)
if hit: print((hit[0] + hit[2]) // 2, (hit[1] + hit[3]) // 2)
' "$1" <<<"$xml")
  if [[ -z "$b" ]]; then echo "tap_text: \"$1\" not on screen" >&2; return 1; fi
  adb shell input tap $b
}

# Prints the visible texts (handy to see where the app is).
screen_text() {
  adb exec-out uiautomator dump /dev/tty 2>/dev/null | python -c '
import re, sys
for t in re.findall(r" text=\"([^\"]+)\"", sys.stdin.read()): print(t)'
}

shot() { adb exec-out screencap -p > "$1"; }
