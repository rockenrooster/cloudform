#!/usr/bin/env bash
# Puts ffmpeg.exe, ffprobe.exe, their DLLs and the license into <out-dir>, from the newest LGPL
# "shared" Windows build of BtbN/FFmpeg-Builds, after checking its published SHA-256.
#   scripts/fetch-ffmpeg.sh <out-dir>        (needs gh with GH_TOKEN, curl, unzip, sha256sum)
# The release workflow ships the folder inside the server zip as ffmpeg\.
set -euo pipefail
OUT="$1"
REPO=BtbN/FFmpeg-Builds
TMP="$(mktemp -d)"
trap 'rm -rf "$TMP"' EXIT

# Release builds only (n<version>-…), not master (N-…): ffmpeg-n9.1-7-gb19b76de55-win64-lgpl-shared-9.1.zip,
# formerly ffmpeg-n7.1-latest-win64-lgpl-shared-7.1.zip.
NAME=$(gh api "repos/$REPO/releases/latest" --jq '.assets[].name' \
  | { grep -E '^ffmpeg-n[0-9.]+-.+-win64-lgpl-shared-[0-9.]+\.zip$' || true; } | sort -V | tail -1)
[[ -n "$NAME" ]] || { echo "no LGPL shared win64 build in $REPO (did its file names change?)" >&2; exit 1; }
BASE="https://github.com/$REPO/releases/download/latest"
curl -fsSL -o "$TMP/$NAME" "$BASE/$NAME"
curl -fsSL -o "$TMP/checksums.sha256" "$BASE/checksums.sha256"
(cd "$TMP" && grep -E "  $NAME\$" checksums.sha256 | sha256sum -c -)

unzip -q "$TMP/$NAME" -d "$TMP/x"
SRC=$(find "$TMP/x" -mindepth 1 -maxdepth 1 -type d | head -1)
mkdir -p "$OUT"
cp "$SRC"/bin/ffmpeg.exe "$SRC"/bin/ffprobe.exe "$SRC"/bin/*.dll "$OUT"/
cp "$SRC"/LICENSE.txt "$OUT"/
cat >"$OUT/README.txt" <<EOF
FFmpeg (${NAME%.zip}), an LGPL build from https://github.com/$REPO.
Cloudform runs it as a separate program for video posters, video details and HEIC photos.
FFmpeg's source code: https://ffmpeg.org/download.html. License: LICENSE.txt.
EOF
ls -la "$OUT"
