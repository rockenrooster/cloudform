#!/usr/bin/env bash
# End-to-end smoke test against a local dev server (Git Bash on Windows, or any bash).
#   scripts/e2e-smoke.sh [work-dir] [port]
# Builds nothing: run `cargo build -p cf-server -p cf-cli` first. Needs curl, python and ffmpeg.
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
WORK="${1:-$ROOT/dev-data/e2e}"
PORT="${2:-8431}"
S="http://127.0.0.1:$PORT"
BIN="${BIN:-$ROOT/target/debug}"
EXE=""; [[ -f "$BIN/cloudform.exe" ]] && EXE=".exe"
J() { python -c "import sys,json; d=json.load(sys.stdin); $1"; }
pass() { echo "  ok  $*"; }
fail() { echo "FAIL  $*"; exit 1; }
# `grep -q` on all of the input: on its own it stops at the first match, and a program still writing then
# fails on a closed pipe (and with pipefail, the test does).
has() { local all; all=$(cat); grep -q "$@" <<<"$all"; }
# Waits until a check holds, for 30 seconds at most. The line after it looks once more, and says what's wrong.
until_ok() { for _ in $(seq 1 150); do "$@" >/dev/null 2>&1 && return 0; sleep 0.2; done; return 0; }

DATED() { # a zip, and the folder its files came from: each has its file's date (a zip knows every other second)
  python - "$1" "$2" <<'EOF' || fail "files in a zip must keep their dates"
import os, sys, time, zipfile
for i in zipfile.ZipFile(sys.argv[1]).infolist():
    here, there = time.mktime(i.date_time + (0, 0, -1)), os.path.getmtime(os.path.join(sys.argv[2], i.filename))
    assert abs(here - there) <= 2, (i.filename, i.date_time, time.localtime(there))
EOF
}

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
COUNT() { curl -sf "${C[@]}" "$S/api/v1/timeline/buckets" | J "print(sum(b['count'] for b in d['buckets']))" | tr -d '\r'; }
FINDS() { curl -sf "${C[@]}" "$S/api/v1/search?q=$1" | J "assert len(d['items'])==${2:-1}, d"; } # a name | how many have it
LIBPATH=$(python -c "import os,sys; print(os.path.abspath(sys.argv[1]).replace('\\\\','/'))" "$WORK/lib/Media")
curl -sf "${C[@]}" "${JSON[@]}" -X POST "$S/api/v1/setup" \
  -d "{\"username\":\"owner\",\"display_name\":\"Owner\",\"password\":\"correct horse battery\",\"libraries\":[{\"name\":\"Media\",\"path\":\"$LIBPATH\",\"writable\":true}]}" >/dev/null
# Every account needs an authenticator app: until it's set up, the session can do nothing else.
[[ $(curl -s -o "$WORK/out.json" -w "%{http_code}" "${C[@]}" "$S/api/v1/libraries") == 403 ]] && grep -q mfa_setup_required "$WORK/out.json" \
  || fail "a new account must set up its authenticator app first"
SECRET=$(curl -sf "${C[@]}" "${JSON[@]}" -X POST "$S/api/v1/account/totp/begin" -d '{}' | J "print(d['secret'])" | tr -d '\r')
LAST=-1
next_code() { read -r LAST CODE < <(python "$ROOT/scripts/totp.py" "$SECRET" "$LAST" | tr -d '\r'); }
next_code
curl -sf "${C[@]}" "${JSON[@]}" -X POST "$S/api/v1/account/totp/confirm" -d "{\"code\":\"$CODE\"}" >/dev/null || fail "authenticator setup"
[[ $(curl -s -o /dev/null -w "%{http_code}" "${C[@]}" "$S/api/v1/libraries") == 200 ]] || fail "account unlocked after authenticator setup"
pass "first-run setup, with the required authenticator app"

LINK=$(curl -sf "${C[@]}" -X POST "$S/api/v1/devices/pair-code" | J "print(d['web_url'])" | tr -d '\r')
[[ "$LINK" == "$S/pair/"* ]] || fail "the pairing link is the server's /pair page: $LINK"
curl -sf -A "Mozilla/5.0 (Linux; Android 15)" "$LINK" | has 'href="intent:' || fail "the pairing page has a button that opens the app"
"$BIN/cf-cli$EXE" --profile "$WORK/cli" pair "$LINK" --name "Test Phone" >/dev/null
pass "pair cf-cli with the web app's pairing link (its page opens the app)"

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

LISTED() { [[ $(COUNT) == 15 ]]; }
until_ok LISTED
N=$(COUNT)
[[ "$N" == "15" ]] || fail "timeline count $N"
pass "timeline lists 15 items"

# A date finds what was taken then, whatever the names say (these photos' names are a year off).
FOUND() { # the photos a search finds | its folders
  curl -sf -G "${C[@]}" "$S/api/v1/search" --data-urlencode "q=$1" \
    | J "print(' '.join(sorted(i['path'] for i in d['items'])) + ' | ' + ' '.join(x['dir'] for x in d['dirs']))" | tr -d '\r'
}
for _ in $(seq 1 20); do [[ $(FOUND 2023-07) == " | " ]] || break; sleep 0.5; done
for q in 2023-07 2023-07-16 "July 2023" "2023 jul" "July 16, 2023" "img 2023-07"; do
  [[ $(FOUND "$q") == "2023/IMG_20240716_160600.jpg | " ]] || fail "searching for \"$q\": $(FOUND "$q")"
done
[[ $(FOUND "2023-07-15") == " | " && $(FOUND july) == " | " ]] || fail "another day, and a month's name without a year, find nothing"

UIDS=$(curl -sf "${C[@]}" "$S/api/v1/folders?library_id=1&dir=2026" | J "print(json.dumps([i['uid'] for i in d['items'] if i['kind']=='image'][:2]))")
V=$(curl -sf "${C[@]}" "$S/api/v1/folders?library_id=1&dir=2026" | J "print([i['uid'] for i in d['items'] if i['kind']=='video'][0])")
[[ $(curl -s "${C[@]}" -o /dev/null -w "%{http_code}" "$S/api/v1/media/$V/thumb") == 200 ]] || fail "video poster"
[[ $(curl -s "${C[@]}" -o /dev/null -w "%{http_code}" -H "Range: bytes=0-9" "$S/api/v1/media/$V/original") == 206 ]] || fail "range"
pass "thumbnails, video poster, range requests"

# Several photos download as one zip: a ticket, then the zip, for the account that asked.
ZIPTICKET() { curl -sf "${C[@]}" "${JSON[@]}" -X POST "$S/api/v1/media/zip" -d "{\"uids\":$UIDS}" | J "print(d['ticket'])" | tr -d '\r'; }
ZT=$(ZIPTICKET)
curl -sf "${C[@]}" -D "$WORK/pick.h" "$S/api/v1/media/zip/$ZT" -o "$WORK/pick.zip" || fail "download picked photos"
grep -qi '^content-disposition: attachment.*2 photos.zip' "$WORK/pick.h" || fail "a zip of picked photos says what it holds: $(cat "$WORK/pick.h")"
python -c "
import os,sys,zipfile
z=zipfile.ZipFile(sys.argv[1]); assert len(z.namelist())==2, z.namelist()
for n in z.namelist(): assert z.read(n)==open(os.path.join(sys.argv[2],n),'rb').read(), n" "$WORK/pick.zip" "$WORK/lib/Media/2026" || fail "the zip holds the picked photos as they are"
DATED "$WORK/pick.zip" "$WORK/lib/Media/2026"
[[ $(curl -s -o /dev/null -w "%{http_code}" "$S/api/v1/media/zip/$ZT") == 401 ]] || fail "a zip's ticket is no way in"
pass "picked photos download as one zip"

curl -sf "${C[@]}" "${JSON[@]}" -X POST "$S/api/v1/albums" -d "{\"name\":\"Picks\",\"items\":$UIDS}" >/dev/null
FA=$(curl -sf "${C[@]}" "${JSON[@]}" -X POST "$S/api/v1/albums" -d "{\"name\":\"Ski Trip\",\"items\":$UIDS,\"move_into_folder\":true}" | J "print(d['id'])")
[[ -d "$WORK/lib/Media/2026/Ski Trip" ]] || fail "folder album folder"
sleep 2
CNT=$(curl -sf "${C[@]}" "$S/api/v1/albums" | J "print([a['count'] for a in d if a['name']=='Picks'][0])")
[[ "$CNT" == "2" ]] || fail "curated album lost items after the move ($CNT)"
for q in "Ski Trip 2026" "trip 2026 SKI"; do
  [[ $(FOUND "$q") == "2026/Ski Trip/"*" 2026/Ski Trip/"*" | 2026/Ski Trip" ]] || fail "searching for \"$q\": $(FOUND "$q")"
done
[[ $(FOUND "Ski Trip 2025") == " | " ]] || fail "every word of a search has to fit: $(FOUND "Ski Trip 2025")"
pass "search: dates, and words in any order"
pass "folder album moved files; curated album kept them"
ENC=$(python -c "import urllib.parse,sys; print(urllib.parse.quote(sys.argv[1], safe=''))" "$FA")
curl -sf "${C[@]}" -X DELETE "$S/api/v1/albums/$ENC" >/dev/null
[[ ! -d "$WORK/lib/Media/2026/Ski Trip" ]] || fail "deleting the folder album should move photos back"
pass "deleting a folder album moves photos back"

# Immich's albums come over. The fake Immich sees the library under its own mount point; one photo is
# archived, one sits in Immich's upload folder under another name, and one isn't in the library.
python - "$WORK/lib/Media" "$WORK/immich.json" <<'EOF'
import json, os, sys
root, out = sys.argv[1], sys.argv[2]
def a(i, folder, name, path=None, **kw):
    return dict(id=i, originalPath=path or f"/mnt/photos/Media/{folder}/{name}", originalFileName=name,
                size=os.path.getsize(os.path.join(root, folder, name)), **kw)
y24, y23 = sorted(os.listdir(os.path.join(root, "2024")))[:3], sorted(os.listdir(os.path.join(root, "2023")))
assets = [a("x0", "2024", y24[0]), a("x1", "2024", y24[1]), a("x2", "2024", y24[2], visibility="archive"),
          a("up", "2023", y23[0], path="/data/upload/u1/ab/cd/0f1e2d3c.jpg"),
          dict(id="gone", originalPath="/mnt/photos/Media/2019/IMG_19990101_000000.jpg",
               originalFileName="IMG_19990101_000000.jpg", size=5)]
json.dump({"key": "immich-test-key", "albums": [{"id": "al1", "albumName": "Holiday", "thumb": "x1", "assets": assets}]},
          open(out, "w"))
EOF
IPORT=$((PORT + 7))
python "$ROOT/scripts/fake-immich.py" "$IPORT" "$WORK/immich.json" &
IMMICH=$!
trap 'kill $SERVER $IMMICH 2>/dev/null || true' EXIT
for _ in $(seq 1 20); do curl -s -o /dev/null "http://127.0.0.1:$IPORT/api/albums" && break; sleep 0.3; done
IMP() { curl -s -o "$WORK/import.json" -w "%{http_code}" "${C[@]}" "${JSON[@]}" -X POST "$S/api/v1/admin/import/immich" \
  -d "{\"url\":\"127.0.0.1:$IPORT/api/\",\"api_key\":\"$1\",\"dry_run\":$2}"; }
[[ $(IMP wrong-key false) == 400 ]] && grep -q "API key" "$WORK/import.json" || fail "a wrong Immich key must be refused clearly"
[[ $(IMP immich-test-key true) == 200 ]] || fail "immich dry run: $(cat "$WORK/import.json")"
J "a=d['albums'][0]; assert (a['name'],a['total'],a['matched'],a['missing'],a['album_id'])==('Holiday',5,4,['IMG_19990101_000000.jpg'],None), a" \
  <"$WORK/import.json" || fail "immich dry run result"
curl -sf "${C[@]}" "$S/api/v1/albums" | J "assert not [a for a in d if a['name']=='Holiday']" || fail "a dry run must not create albums"
[[ $(IMP immich-test-key false) == 200 ]] || fail "immich import: $(cat "$WORK/import.json")"
IA=$(J "a=d['albums'][0]; assert a['matched']==4 and not a['existing'], a; print(a['album_id'])" <"$WORK/import.json" | tr -d '\r')
CNAME=$(J "print([x['originalFileName'] for x in d['albums'][0]['assets'] if x['id']=='x1'][0])" <"$WORK/immich.json" | tr -d '\r')
COVER=$(curl -sf "${C[@]}" "$S/api/v1/folders?library_id=1&dir=2024" | J "print([i['uid'] for i in d['items'] if i['path'].endswith('/$CNAME')][0])" | tr -d '\r')
curl -sf "${C[@]}" "$S/api/v1/albums/$IA" | J "assert d['album']['count']==4 and d['album']['cover']=='$COVER', d['album']" \
  || fail "imported album: 4 photos, Immich's cover"
[[ $(IMP immich-test-key false) == 200 ]] || fail "second immich import"
J "a=d['albums'][0]; assert a['existing'] and a['album_id']=='$IA', a" <"$WORK/import.json" || fail "importing again must reuse the album"
curl -sf "${C[@]}" "$S/api/v1/albums" | J "assert len([a for a in d if a['name']=='Holiday'])==1 and [a['count'] for a in d if a['name']=='Holiday']==[4]" \
  || fail "importing again duplicated the album or its photos"
kill $IMMICH 2>/dev/null || true
pass "Immich albums imported: found by path, name and size; archived and uploaded photos too; again adds nothing"

TOKEN=$(curl -sf "${C[@]}" "${JSON[@]}" -X POST "$S/api/v1/shares" -d "{\"target\":{\"type\":\"folder\",\"library_id\":1,\"dir\":\"2025\"},\"title\":\"Summer\"}" | J "print(d['token'])")
PAGE=$(curl -sf "$S/s/$TOKEN")
echo "$PAGE" | grep -q 'og:title' || fail "share page OG tags"
curl -sf "$S/s/$TOKEN/zip" -o "$WORK/share.zip"
python -c "import zipfile,sys; z=zipfile.ZipFile(sys.argv[1]); assert len(z.namelist())>=4, z.namelist()" "$WORK/share.zip" || fail "zip"
DATED "$WORK/share.zip" "$WORK/lib/Media/2025"
pass "share link page + streamed zip"
PTOK=$(curl -sf "${C[@]}" "${JSON[@]}" -X POST "$S/api/v1/shares" -d "{\"target\":{\"type\":\"folder\",\"library_id\":1,\"dir\":\"2024\"},\"password\":\"open sesame\"}" | J "print(d['token'])")
curl -sf "$S/s/$PTOK" | has 'type="password"' || fail "password page"
[[ $(curl -s -o /dev/null -w "%{http_code}" "$S/s/$PTOK/zip") == 404 ]] || fail "locked zip must not download"
curl -s -c "$WORK/share-cookie.txt" -o /dev/null --data-urlencode "password=open sesame" "$S/s/$PTOK/unlock"
[[ $(curl -s -b "$WORK/share-cookie.txt" -o /dev/null -w "%{http_code}" "$S/s/$PTOK/zip") == 200 ]] || fail "unlocked zip"
PSID=$(curl -sf "${C[@]}" "$S/api/v1/shares" | J "print([s['id'] for s in d if s['token']=='$PTOK'][0])" | tr -d '\r')
curl -sf "${C[@]}" "${JSON[@]}" -X PATCH "$S/api/v1/shares/$PSID" -d '{"password":"open says me"}' >/dev/null || fail "change a link's password"
curl -s -b "$WORK/share-cookie.txt" "$S/s/$PTOK" | has 'type="password"' || fail "a link's new password must lock out whoever had the old one"
[[ $(curl -s -b "$WORK/share-cookie.txt" -o /dev/null -w "%{http_code}" "$S/s/$PTOK/zip") == 404 ]] || fail "nor download with the old one"
curl -s -c "$WORK/share-cookie.txt" -o /dev/null --data-urlencode "password=open says me" "$S/s/$PTOK/unlock"
[[ $(curl -s -b "$WORK/share-cookie.txt" -o /dev/null -w "%{http_code}" "$S/s/$PTOK/zip") == 200 ]] || fail "the new password opens it"
pass "password-protected share; a new password locks out whoever had the old one"

curl -sf "${C[@]}" "${JSON[@]}" -X POST "$S/api/v1/files/delete" -d '{"library_id":1,"paths":["2025/IMG_20250608_110100.jpg"]}' >/dev/null
[[ ! -f "$WORK/lib/Media/2025/IMG_20250608_110100.jpg" ]] || fail "delete"
TID=$(curl -sf "${C[@]}" "$S/api/v1/trash" | J "print(d[0]['id'])")
curl -sf "${C[@]}" -X POST "$S/api/v1/trash/$TID/restore" >/dev/null
[[ -f "$WORK/lib/Media/2025/IMG_20250608_110100.jpg" ]] || fail "restore"
pass "delete to trash and restore"
# A link follows what it shares into the Trash and back out: a new folder at the old path isn't
# what was shared.
UPLOAD() { # folder, name, local file: into library 1 from the browser
  local up
  up=$(curl -sf "${C[@]}" "${JSON[@]}" -X POST "$S/api/v1/files/uploads" -d "{\"library_id\":1,\"dir\":\"$1\",\"name\":\"$2\",\"size\":$(stat -c %s "$3")}" | J "print(d['upload_id'])" | tr -d '\r')
  curl -sf "${C[@]}" -H "content-type: application/octet-stream" -X PUT --data-binary @"$3" "$S/api/v1/files/uploads/$up?offset=0" >/dev/null
  curl -sf "${C[@]}" -X POST "$S/api/v1/files/uploads/$up/commit" >/dev/null
}
ZIPPED() { # what a link's "Download all" holds
  if [[ $(curl -s -o "$WORK/z.zip" -w "%{http_code}" "$S/s/$1/zip") == 200 ]]; then
    python -c "import zipfile,sys; print(' '.join(sorted(zipfile.ZipFile(sys.argv[1]).namelist())))" "$WORK/z.zip" | tr -d '\r'
  fi
}
for n in 1 2; do
  python -c "import sys; open(sys.argv[2],'wb').write(open(sys.argv[1],'rb').read()+sys.argv[3].encode())" \
    "$WORK/phone/DCIM/Camera/IMG_20240422_130300.jpg" "$WORK/gone$n.jpg" "gone$n"
done
curl -sf "${C[@]}" "${JSON[@]}" -X POST "$S/api/v1/files/mkdir" -d '{"library_id":1,"path":"","name":"Gone"}' >/dev/null || fail "mkdir Gone"
UPLOAD Gone shared.jpg "$WORK/gone1.jpg"
GTOK=$(curl -sf "${C[@]}" "${JSON[@]}" -X POST "$S/api/v1/shares" -d '{"target":{"type":"folder","library_id":1,"dir":"Gone"},"allow_download":true}' | J "print(d['token'])" | tr -d '\r')
for _ in $(seq 1 20); do [[ $(ZIPPED "$GTOK") == *shared.jpg* ]] && break; sleep 0.5; done
[[ $(ZIPPED "$GTOK") == *shared.jpg* ]] || fail "a folder's link holds its photo: $(ZIPPED "$GTOK")"
GID=$(curl -sf "${C[@]}" "${JSON[@]}" -X POST "$S/api/v1/files/delete" -d '{"library_id":1,"paths":["Gone"]}' | J "print(d['trash_ids'][0])" | tr -d '\r')
curl -sf "${C[@]}" "${JSON[@]}" -X POST "$S/api/v1/files/mkdir" -d '{"library_id":1,"path":"","name":"Gone"}' >/dev/null || fail "a new folder with the old name"
UPLOAD Gone private.jpg "$WORK/gone2.jpg"
sleep 2
[[ $(ZIPPED "$GTOK") != *private.jpg* ]] || fail "a deleted folder's link must not show a new folder at its path"
curl -sf "${C[@]}" -X POST "$S/api/v1/trash/$GID/restore" >/dev/null || fail "restore the shared folder"
for _ in $(seq 1 20); do [[ $(ZIPPED "$GTOK") == shared.jpg ]] && break; sleep 0.5; done
[[ $(ZIPPED "$GTOK") == shared.jpg ]] || fail "the link holds its own folder again once it's back: $(ZIPPED "$GTOK")"
pass "a link follows what it shares into the Trash and back, never onto something new at that path"
R=$(curl -sf "${C[@]}" "${JSON[@]}" -X POST "$S/api/v1/files/delete" -d '{"library_id":1,"paths":["2025/IMG_20250608_110100.jpg","2025/not-there.jpg"]}')
UNDO=$(echo "$R" | J "assert len(d['trash_ids'])==1, d; print(d['trash_ids'][0])" | tr -d '\r') || fail "delete should answer with its Trash entries: $R"
curl -sf "${C[@]}" -X POST "$S/api/v1/trash/$UNDO/restore" >/dev/null
[[ -f "$WORK/lib/Media/2025/IMG_20250608_110100.jpg" ]] || fail "undo"
pass "delete answers with its Trash entries, for undo"

[[ $(curl -s -o /dev/null -w "%{http_code}" -X POST "$S/api/v1/files/delete" -H "content-type: application/json" -b "$WORK/cookies.txt" -d '{}') == 403 ]] || fail "CSRF guard"
pass "CSRF header required"

# Backup self-check: edits made on the PC are fine; content that changed with its date untouched is damage.
R=$(curl -sf "${C[@]}" -X POST "$S/api/v1/admin/self-check")
echo "$R" | J "assert d['checked']>=10 and not d['damaged'], d" || fail "self-check on a clean library: $R"
python -c "
import os,sys
p=sys.argv[1]; st=os.stat(p); b=bytearray(open(p,'rb').read()); b[-3]^=0xFF
open(p,'wb').write(b); os.utime(p,ns=(st.st_atime_ns,st.st_mtime_ns))
open(sys.argv[2],'ab').write(b'edited')" "$WORK/lib/Media/2024/IMG_20241010_190900.jpg" "$WORK/lib/Media/2023/IMG_20240716_160600.jpg"
R=$(curl -sf "${C[@]}" -X POST "$S/api/v1/admin/self-check")
echo "$R" | J "assert len(d['damaged'])==1 and 'IMG_20241010_190900' in d['damaged'][0] and d['edited']==1, d" || fail "self-check missed damage: $R"
curl -sf "${C[@]}" "$S/api/v1/alerts" | J "assert any(a['title']=='Backed-up files changed on disk' for a in d), d" || fail "no damage alert"
pass "self-check: damage raises an alert, PC edits don't"

# A rename in Explorer (outside CloudForm) keeps the photo's albums and identity.
OLD=IMG_20260824_211100.jpg   # one of the two photos in the curated album "Picks"
UIDBEFORE=$(curl -sf "${C[@]}" "$S/api/v1/folders?library_id=1&dir=2026" | J "print([i['uid'] for i in d['items'] if i['path'].endswith('/$OLD')][0])")
mv "$WORK/lib/Media/2026/$OLD" "$WORK/lib/Media/2026/renamed-$OLD"
until_ok FINDS "renamed-$OLD"
UIDAFTER=$(curl -sf "${C[@]}" "$S/api/v1/folders?library_id=1&dir=2026" | J "print([i['uid'] for i in d['items'] if i['path'].endswith('/renamed-$OLD')][0])")
[[ "$UIDBEFORE" == "$UIDAFTER" ]] || fail "rename changed the item id ($UIDBEFORE -> $UIDAFTER)"
CNT=$(curl -sf "${C[@]}" "$S/api/v1/albums" | J "print([a['count'] for a in d if a['name']=='Picks'][0])")
[[ "$CNT" == "2" ]] || fail "album lost a renamed photo ($CNT)"
pass "rename outside CloudForm keeps identity and albums"

# A request through a proxy that isn't trusted yet shows on the health page; trusting it clears that.
curl -s -o /dev/null -H "x-forwarded-for: 203.0.113.7" "$S/api/v1/info"
curl -sf "${C[@]}" "$S/api/v1/admin/health" | J "assert any(c['id']=='proxy' for c in d['checks']), d['checks']" || fail "an untrusted proxy should show on the health page"
# Behind a trusted proxy, an internet client needs MFA and never reaches admin pages.
curl -sf "${C[@]}" "$S/api/v1/admin/settings" | J "d['trusted_proxies']=['127.0.0.1']; print(json.dumps(d))" >"$WORK/settings.json"
curl -sf "${C[@]}" -H "content-type: application/json" -X PUT "$S/api/v1/admin/settings" --data @"$WORK/settings.json" >/dev/null
curl -sf "${C[@]}" "$S/api/v1/admin/health" | J "assert not any(c['id']=='proxy' for c in d['checks']), d['checks']"   || fail "the proxy warning should go as soon as the proxy is trusted"
OUTSIDE=(-H "x-forwarded-for: 203.0.113.9" -H "x-forwarded-proto: https" -H "x-cloudform: 1")
HOME_IP=(-H "x-forwarded-for: 192.168.1.20" -H "x-cloudform: 1")
# Every sign-in asks for the code, at home too.
curl -sf "${HOME_IP[@]}" "${JSON[@]}" -X POST "$S/api/v1/auth/login" -d '{"username":"owner","password":"correct horse battery"}' \
  | J "assert d['status']=='mfa_required' and 'totp' in d['methods'], d" || fail "home sign-in must ask for the code"
# From outside: password, then the code; admin pages stay home-only.
MT=$(curl -sf "${OUTSIDE[@]}" "${JSON[@]}" -X POST "$S/api/v1/auth/login" -d '{"username":"owner","password":"correct horse battery"}' | J "print(d['mfa_token'])" | tr -d '\r')
[[ $(curl -s -o /dev/null -w "%{http_code}" "${OUTSIDE[@]}" "${JSON[@]}" -X POST "$S/api/v1/auth/mfa" -d "{\"mfa_token\":\"$MT\",\"method\":\"totp\",\"code\":\"000000\"}") == 401 ]] \
  || fail "a wrong code must be refused"
next_code
curl -sf -c "$WORK/outside.txt" "${OUTSIDE[@]}" "${JSON[@]}" -X POST "$S/api/v1/auth/mfa" -d "{\"mfa_token\":\"$MT\",\"method\":\"totp\",\"code\":\"$CODE\"}" >/dev/null \
  || fail "outside sign-in with the code"
[[ $(curl -s -o /dev/null -w "%{http_code}" -b "$WORK/outside.txt" "${OUTSIDE[@]}" "$S/api/v1/libraries") == 200 ]] || fail "outside session"
[[ $(curl -s -o /dev/null -w "%{http_code}" -b "$WORK/outside.txt" "${OUTSIDE[@]}" "$S/api/v1/admin/settings") == 403 ]] || fail "admin page reachable from outside"
[[ $(curl -s -o /dev/null -w "%{http_code}" -b "$WORK/cookies.txt" "${HOME_IP[@]}" "$S/api/v1/admin/settings") == 200 ]] || fail "admin page blocked at home"
# A phone's server proves itself (before the phone sends its token over plain HTTP) only to
# requests straight from home: never through a proxy, even one that says the caller is at home.
PROOF='{"handle":"00","nonce":"0000000000000000000000000000000000000000000000000000000000000000"}'
[[ $(curl -s -o /dev/null -w "%{http_code}" "${OUTSIDE[@]}" "${JSON[@]}" -X POST "$S/api/v1/device/home-proof" -d "$PROOF") == 403 ]] \
  || fail "no home proof for a request from outside"
[[ $(curl -s -o /dev/null -w "%{http_code}" "${HOME_IP[@]}" "${JSON[@]}" -X POST "$S/api/v1/device/home-proof" -d "$PROOF") == 403 ]] \
  || fail "no home proof through a proxy, whatever it says"
[[ $(curl -s -o /dev/null -w "%{http_code}" "${JSON[@]}" -H "x-cloudform: 1" -X POST "$S/api/v1/device/home-proof" -d "$PROOF") == 404 ]] \
  || fail "no home proof for a phone this server doesn't know"
# A family account without its authenticator app yet: not from outside, and at home only to set it up.
KID=$(curl -sf "${C[@]}" "${JSON[@]}" -X POST "$S/api/v1/admin/users" -d '{"username":"kid","display_name":"Kid","password":"kid password 1","is_admin":false,"library_ids":[1]}' | J "print(d['user']['id'])" | tr -d '\r')
[[ $(curl -s -o "$WORK/out.json" -w "%{http_code}" "${OUTSIDE[@]}" "${JSON[@]}" -X POST "$S/api/v1/auth/login" -d '{"username":"kid","password":"kid password 1"}') == 403 ]] \
  && grep -q mfa_setup_required "$WORK/out.json" || fail "outside sign-in without an authenticator app must be refused"
curl -sf -c "$WORK/kid.txt" "${HOME_IP[@]}" "${JSON[@]}" -X POST "$S/api/v1/auth/login" -d '{"username":"kid","password":"kid password 1"}' >/dev/null || fail "kid at home"
[[ $(curl -s -o /dev/null -w "%{http_code}" -b "$WORK/kid.txt" "${HOME_IP[@]}" "$S/api/v1/timeline/buckets") == 403 ]] || fail "kid must set up the app before anything else"
[[ $(curl -s -o /dev/null -w "%{http_code}" -b "$WORK/kid.txt" "${HOME_IP[@]}" "${JSON[@]}" -X POST "$S/api/v1/account/totp/begin" -d '{}') == 200 ]] || fail "kid can start the setup"
# Away from home, a setup link (and the password) gives the first sign-in, once, only to set up the app.
LT=$(curl -sf "${C[@]}" -X POST "$S/api/v1/admin/users/$KID/setup-link" | J "print(d['url'].split('/welcome/')[1])" | tr -d '\r')
curl -sf "${OUTSIDE[@]}" "$S/api/v1/auth/setup-link/$LT" | J "assert d['username']=='kid', d" || fail "setup link: who it's for"
[[ $(curl -s -o /dev/null -w "%{http_code}" "${OUTSIDE[@]}" "${JSON[@]}" -X POST "$S/api/v1/auth/setup-link" -d "{\"token\":\"$LT\",\"password\":\"not the password\"}") == 401 ]]   || fail "setup link with a wrong password must be refused"
[[ $(curl -s -o /dev/null -w "%{http_code}" -H "x-forwarded-for: 203.0.113.9" -H "x-cloudform: 1" "${JSON[@]}" -X POST "$S/api/v1/auth/setup-link" -d "{\"token\":\"$LT\",\"password\":\"kid password 1\"}") == 403 ]]   || fail "setup link over plain HTTP from outside must be refused"
curl -sf -c "$WORK/kid-away.txt" "${OUTSIDE[@]}" "${JSON[@]}" -X POST "$S/api/v1/auth/setup-link" -d "{\"token\":\"$LT\",\"password\":\"kid password 1\"}" >/dev/null   || fail "setup link sign-in from outside"
[[ $(curl -s -o /dev/null -w "%{http_code}" -b "$WORK/kid-away.txt" "${OUTSIDE[@]}" "$S/api/v1/timeline/buckets") == 403 ]] || fail "a setup-link session may only set up the app"
[[ $(curl -s -o /dev/null -w "%{http_code}" -b "$WORK/kid-away.txt" "${OUTSIDE[@]}" "${JSON[@]}" -X POST "$S/api/v1/account/totp/begin" -d '{}') == 200 ]] || fail "a setup-link session can set up the app"
[[ $(curl -s -o /dev/null -w "%{http_code}" "${OUTSIDE[@]}" "${JSON[@]}" -X POST "$S/api/v1/auth/setup-link" -d "{\"token\":\"$LT\",\"password\":\"kid password 1\"}") == 401 ]]   || fail "a setup link works once"
# From outside, no password goes over plain HTTP.
[[ $(curl -s -o /dev/null -w "%{http_code}" -H "x-forwarded-for: 203.0.113.9" -H "x-cloudform: 1" "${JSON[@]}" -X POST "$S/api/v1/auth/login" -d '{"username":"owner","password":"correct horse battery"}') == 403 ]]   || fail "outside sign-in over plain HTTP must be refused"
# Guesses spread over many addresses meet the account's own limit; at home the owner still gets in.
for i in 1 2 3 4 5; do
  curl -s -o /dev/null -H "x-forwarded-for: 198.51.100.$i" -H "x-forwarded-proto: https" -H "x-cloudform: 1" "${JSON[@]}" -X POST "$S/api/v1/auth/login" -d '{"username":"owner","password":"wrong password here"}'
done
[[ $(curl -s -o /dev/null -w "%{http_code}" -H "x-forwarded-for: 198.51.100.77" -H "x-forwarded-proto: https" -H "x-cloudform: 1" "${JSON[@]}" -X POST "$S/api/v1/auth/login" -d '{"username":"owner","password":"correct horse battery"}') == 429 ]]   || fail "guesses from many addresses must lock the account from outside"
curl -sf "${HOME_IP[@]}" "${JSON[@]}" -X POST "$S/api/v1/auth/login" -d '{"username":"owner","password":"correct horse battery"}'   | J "assert d['status']=='mfa_required', d" || fail "the owner at home must still get in while the account is locked outside"
pass "two-step sign-in for every account and every sign-in; admin pages home-only; setup links for a first sign-in away from home; outside needs HTTPS, and spread-out guesses lock the account there but never at home"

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
# CloudForm's own copies never go where Files would show them: state snapshots (account secrets,
# link addresses) and the cache are refused inside a library, and a library around them too.
curl -sf "${C[@]}" "$S/api/v1/admin/settings" >"$WORK/settings-before.json"
PUTSET() { curl -s -o "$WORK/set.json" -w "%{http_code}" "${C[@]}" "${JSON[@]}" -X PUT "$S/api/v1/admin/settings" --data @"$WORK/settings2.json"; }
MEDIA=$(python -c "import os,sys; print(os.path.abspath(sys.argv[1]).replace(os.sep,'/'))" "$WORK/lib/Media" | tr -d '\r')
J "d['snapshots']['dir']='$MEDIA/Backups'; print(json.dumps(d))" <"$WORK/settings-before.json" >"$WORK/settings2.json"
[[ $(PUTSET) == 400 ]] && grep -q 'library' "$WORK/set.json" || fail "snapshots inside a library must be refused: $(cat "$WORK/set.json")"
J "d['thumbs']['cache_dir']='$MEDIA/Cache'; print(json.dumps(d))" <"$WORK/settings-before.json" >"$WORK/settings2.json"
[[ $(PUTSET) == 400 ]] || fail "a cache inside a library must be refused: $(cat "$WORK/set.json")"
OUTER=$(python -c "import os,sys; print(os.path.abspath(sys.argv[1]).replace(os.sep,'/'))" "$WORK/outer" | tr -d '\r'); mkdir -p "$WORK/outer"
J "d['snapshots']['dir']='$OUTER/snaps'; print(json.dumps(d))" <"$WORK/settings-before.json" >"$WORK/settings2.json"
[[ $(PUTSET) == 200 ]] || fail "snapshots outside every library are fine: $(cat "$WORK/set.json")"
[[ $(curl -s -o "$WORK/lib.json" -w "%{http_code}" "${C[@]}" "${JSON[@]}" -X POST "$S/api/v1/admin/libraries" -d "{\"name\":\"Outer\",\"path\":\"$OUTER\",\"writable\":false}") == 400 ]] \
  || fail "a library around the snapshots must be refused: $(cat "$WORK/lib.json")"
cp "$WORK/settings-before.json" "$WORK/settings2.json"; [[ $(PUTSET) == 200 ]] || fail "put the settings back"
pass "state snapshots and the cache stay out of libraries, and libraries out of them"

# A phone deletes a mistaken picture: only one it backed up itself in the last 30 days, into the Trash.
MIS=IMG_20240422_130300.jpg
MUID=$(curl -sf "${C[@]}" "$S/api/v1/folders?library_id=1&dir=2024" | J "print([i['uid'] for i in d['items'] if i['path'].endswith('/$MIS')][0])" | tr -d '\r')
[[ $(curl -s -o /dev/null -w "%{http_code}" "${C[@]}" "${JSON[@]}" -X POST "$S/api/v1/backup/trash" -d "{\"uids\":[\"$MUID\"]}") == 403 ]] || fail "a browser must not use the phone delete"
"$BIN/cf-cli$EXE" --profile "$WORK/cli2" trash "$MUID" >/dev/null 2>&1 && fail "a phone deleted another phone's photo"
AGE() { python -c "import sqlite3,sys; c=sqlite3.connect(sys.argv[1]); c.execute('UPDATE ledger SET received_at = received_at + ? WHERE rel_path = ?', (int(sys.argv[2]), sys.argv[3])); c.commit()" "$WORK/data/state/cloudform.db" "$1" "2024/$MIS"; }
AGE -2678400000   # received 31 days earlier
"$BIN/cf-cli$EXE" --profile "$WORK/cli" trash "$MUID" >/dev/null 2>&1 && fail "a phone deleted a photo it backed up over 30 days ago"
AGE 2678400000
[[ -f "$WORK/lib/Media/2024/$MIS" ]] || fail "a refused delete still moved the file"
OUT=$("$BIN/cf-cli$EXE" --profile "$WORK/cli" trash "$MUID" 2>&1) || fail "phone delete: $OUT"
echo "$OUT" | grep -q "trashed $MUID (local copy: .*$MIS)" || fail "phone delete should name the phone's own copy: $OUT"
[[ ! -f "$WORK/lib/Media/2024/$MIS" ]] || fail "phone delete left the file in place"
curl -sf "${C[@]}" "$S/api/v1/trash" | J "assert any(t['original_path']=='2024/$MIS' for t in d), d" || fail "phone delete must go to the Trash"
# A dry run tells the phone which of these it may delete (multi-select), and moves nothing.
TWO=$(curl -sf "${C[@]}" "$S/api/v1/folders?library_id=1&dir=2026" | J "print(' '.join(i['uid'] for i in d['items'] if i['kind']=='image')[:2*33-1])" | tr -d '\r')
OUT=$("$BIN/cf-cli$EXE" --profile "$WORK/cli" trash --check $TWO "$MUID" 2>&1) || fail "dry run: $OUT"
echo "$OUT" | grep -q "may not delete $MUID" || fail "a photo already in the Trash can't be deleted again: $OUT"
[[ $(echo "$OUT" | grep -c "may delete") -ge 1 ]] || fail "the phone's own recent backups may be deleted: $OUT"
TID2=$("$BIN/cf-cli$EXE" --profile "$WORK/cli" trash-list | awk '$2=="2024/'"$MIS"'" {print $1}' | tr -d '\r')
[[ -n "$TID2" ]] || fail "the phone should see what it deleted in its Trash"
"$BIN/cf-cli$EXE" --profile "$WORK/cli" restore "$TID2" >/dev/null || fail "restore from the phone"
[[ -f "$WORK/lib/Media/2024/$MIS" ]] || fail "restored from the phone, but the file isn't back"
"$BIN/cf-cli$EXE" --profile "$WORK/cli" trash "$MUID" >/dev/null 2>&1 || fail "delete it again from the phone"
[[ ! -f "$WORK/lib/Media/2024/$MIS" ]] || fail "deleted again, but the file is still there"
pass "a phone deletes only its own recent backups, into the Trash"

# Each account deletes only what it added (its phones' backups, its browser uploads); admins delete
# anything. A phone that only matched a photo the PC already had doesn't own it.
K=(-b "$WORK/kid.txt" -c "$WORK/kid.txt" -H "x-cloudform: 1")
KSECRET=$(curl -sf "${K[@]}" "${JSON[@]}" -X POST "$S/api/v1/account/totp/begin" -d '{}' | J "print(d['secret'])" | tr -d '\r')
read -r _ KCODE < <(python "$ROOT/scripts/totp.py" "$KSECRET" -1 | tr -d '\r')
curl -sf "${K[@]}" "${JSON[@]}" -X POST "$S/api/v1/account/totp/confirm" -d "{\"code\":\"$KCODE\"}" >/dev/null || fail "kid's authenticator setup"
KLINK=$(curl -sf "${K[@]}" -X POST "$S/api/v1/devices/pair-code" | J "print(d['pair_url'])" | tr -d '\r')
"$BIN/cf-cli$EXE" --profile "$WORK/kidcli" pair "$KLINK" --name "Kid Phone" >/dev/null || fail "pair kid's phone"
OREL=2023/IMG_20240101_100000.jpg   # the owner's photo; kid's phone has the same file
mkdir -p "$WORK/kidphone/DCIM"; cp "$WORK/phone/DCIM/Camera/IMG_20240101_100000.jpg" "$WORK/kidphone/DCIM/"
python -c "import os,sys; open(sys.argv[1],'wb').write(os.urandom(200000))" "$WORK/kidphone/DCIM/VID_20261104_100000.mp4"
OUT=$("$BIN/cf-cli$EXE" --profile "$WORK/kidcli" backup "$WORK/kidphone" 2>/dev/null)
echo "$OUT" | grep -q "Uploaded 1, already there 1," || fail "kid's backup: $OUT"
KREL=2026/VID_20261104_100000.mp4
[[ -f "$WORK/lib/Media/$KREL" ]] || fail "kid's backup should be at $KREL"
until_ok FINDS "$KREL"
KDEL() { curl -s -o "$WORK/kdel.json" -w "%{http_code}" "${K[@]}" "${JSON[@]}" -X POST "$S/api/v1/files/delete" -d "$1"; }
[[ $(KDEL "{\"library_id\":1,\"paths\":[\"$KREL\",\"$OREL\",\"2026\"],\"dry_run\":true}") == 200 ]] \
  && J "assert sorted(d['refused'])==sorted(['$OREL','2026']) and d['trash_ids']==[], d" <"$WORK/kdel.json" \
  || fail "kid may delete only what kid added: $(cat "$WORK/kdel.json")"
[[ $(KDEL "{\"library_id\":1,\"paths\":[\"$OREL\"]}") == 403 ]] || fail "kid deleted the owner's photo"
[[ -f "$WORK/lib/Media/$OREL" ]] || fail "a refused delete moved the owner's photo"
OUID=$(curl -sf "${C[@]}" "$S/api/v1/folders?library_id=1&dir=2023" | J "print([i['uid'] for i in d['items'] if i['path']=='$OREL'][0])" | tr -d '\r')
"$BIN/cf-cli$EXE" --profile "$WORK/kidcli" trash "$OUID" >/dev/null 2>&1 && fail "a phone that only matched a photo deleted it"
[[ -f "$WORK/lib/Media/$OREL" ]] || fail "the owner's photo is gone"
# The admin moves kid's video in CloudForm: it stays kid's.
curl -sf "${C[@]}" "${JSON[@]}" -X POST "$S/api/v1/files/mkdir" -d '{"library_id":1,"path":"2026","name":"Kids"}' >/dev/null || fail "mkdir"
curl -sf "${C[@]}" "${JSON[@]}" -X POST "$S/api/v1/files/move" -d "{\"library_id\":1,\"paths\":[\"$KREL\"],\"dest\":\"2026/Kids\"}" >/dev/null || fail "move"
KREL=2026/Kids/VID_20261104_100000.mp4
[[ -f "$WORK/lib/Media/$KREL" ]] || fail "move: $KREL"
[[ $(KDEL "{\"library_id\":1,\"paths\":[\"2026/Kids\"],\"dry_run\":true}") == 200 ]] && J "assert d['refused']==[], d" <"$WORK/kdel.json" \
  || fail "kid's own folder (moved by the admin) should be kid's to delete: $(cat "$WORK/kdel.json")"
[[ $(KDEL "{\"library_id\":1,\"paths\":[\"2026/Kids\"]}") == 200 ]] || fail "kid's delete: $(cat "$WORK/kdel.json")"
KTID=$(J "assert len(d['trash_ids'])==1, d; print(d['trash_ids'][0])" <"$WORK/kdel.json" | tr -d '\r')
curl -sf "${K[@]}" "$S/api/v1/trash" | J "assert [t['original_path'] for t in d]==['2026/Kids'], d" || fail "kid's Trash should show only what kid deleted"
OTID=$(curl -sf "${C[@]}" "$S/api/v1/trash" | J "print([t['id'] for t in d if t['original_path']=='2024/$MIS'][0])" | tr -d '\r')
[[ $(curl -s -o /dev/null -w "%{http_code}" "${K[@]}" -X POST "$S/api/v1/trash/$OTID/restore") == 404 ]] || fail "kid restored the owner's Trash entry"
# Each Trash entry shows its picture (on the phone too) and opens in full, only for whoever may restore it.
PTOKEN=$(python -c "import json,sys; print(json.load(open(sys.argv[1]))['token'])" "$WORK/cli/profile.json" | tr -d '\r')
CT=$(curl -s -H "Authorization: Bearer $PTOKEN" -o /dev/null -w "%{http_code} %{content_type}" "$S/api/v1/trash/$OTID/preview?size=360")
[[ $CT == "200 image/"* ]] || fail "the phone shows a deleted photo's picture ($CT)"
curl -sf "${C[@]}" "$S/api/v1/trash/$OTID/original" -o "$WORK/to.bin" && cmp -s "$WORK/to.bin" "$WORK/phone/DCIM/Camera/$MIS" || fail "a deleted photo opens in full"
[[ $(curl -s -o /dev/null -w "%{http_code}" "${K[@]}" "$S/api/v1/trash/$OTID/preview") == 404 ]] || fail "kid saw the owner's deleted photo"
# An admin's phone sees (and may update) CloudForm on the PC; a family member's phone may not.
KTOKEN=$(python -c "import json,sys; print(json.load(open(sys.argv[1]))['token'])" "$WORK/kidcli/profile.json" | tr -d '\r')
curl -sf -H "Authorization: Bearer $PTOKEN" "$S/api/v1/device/me" | J "assert d['admin'] is True, d['admin']" || fail "an admin's phone should know it's an admin's"
curl -sf -H "Authorization: Bearer $PTOKEN" "$S/api/v1/device/server-update" | J "assert d['current'] and 'state' in d, d" || fail "an admin's phone sees the PC's version"
[[ $(curl -s -o /dev/null -w "%{http_code}" -H "Authorization: Bearer $KTOKEN" -X POST "$S/api/v1/device/server-update/install") == 403 ]] || fail "a family member's phone must not update the PC"
# The phone app's Trash: a phone lists only its account's own deletes and can put them back.
"$BIN/cf-cli$EXE" --profile "$WORK/kidcli" trash-list | has " 2026/Kids$" || fail "kid's phone should list kid's Trash"
"$BIN/cf-cli$EXE" --profile "$WORK/kidcli" trash-list | has "2024/$MIS" && fail "kid's phone sees the owner's Trash"
curl -sf "${K[@]}" -X POST "$S/api/v1/trash/$KTID/restore" >/dev/null || fail "kid's undo"
[[ -f "$WORK/lib/Media/$KREL" ]] || fail "kid's undo didn't put the video back"
# A zip someone else asked for isn't kid's, though kid sees the same photos.
[[ $(curl -s -o /dev/null -w "%{http_code}" "${K[@]}" "$S/api/v1/media/zip/$(ZIPTICKET)") == 404 ]] || fail "kid fetched the owner's zip"
# A browser upload is its uploader's.
UP=$(curl -sf "${K[@]}" "${JSON[@]}" -X POST "$S/api/v1/files/uploads" -d '{"library_id":1,"dir":"2026","name":"kid-note.txt","size":5}' | J "print(d['upload_id'])" | tr -d '\r')
printf hello | curl -sf "${K[@]}" -H "content-type: application/octet-stream" -X PUT --data-binary @- "$S/api/v1/files/uploads/$UP?offset=0" >/dev/null || fail "kid's upload"
KNOTE=$(curl -sf "${K[@]}" -X POST "$S/api/v1/files/uploads/$UP/commit" | J "print(d['path'])" | tr -d '\r')
[[ $(KDEL "{\"library_id\":1,\"paths\":[\"$KNOTE\"],\"dry_run\":true}") == 200 ]] && J "assert d['refused']==[], d" <"$WORK/kdel.json" \
  || fail "kid's browser upload should be kid's to delete: $(cat "$WORK/kdel.json")"
# Who added a file goes into the Trash with it and comes back with it: a photo put at a deleted
# upload's old path isn't the uploader's to delete.
[[ $(KDEL "{\"library_id\":1,\"paths\":[\"$KNOTE\"]}") == 200 ]] || fail "kid deletes kid's upload: $(cat "$WORK/kdel.json")"
KNTID=$(J "print(d['trash_ids'][0])" <"$WORK/kdel.json" | tr -d '\r')
curl -sf "${K[@]}" "${JSON[@]}" -X POST "$S/api/v1/files/move" -d "{\"library_id\":1,\"paths\":[\"$OREL\"],\"dest\":\"2026\"}" >/dev/null || fail "kid moves the owner's photo"
curl -sf "${K[@]}" "${JSON[@]}" -X POST "$S/api/v1/files/rename" -d "{\"library_id\":1,\"path\":\"2026/${OREL##*/}\",\"new_name\":\"${KNOTE##*/}\"}" >/dev/null \
  || fail "kid renames it to the deleted upload's name"
[[ $(KDEL "{\"library_id\":1,\"paths\":[\"$KNOTE\"],\"dry_run\":true}") == 200 ]] && J "assert d['refused']==['$KNOTE'], d" <"$WORK/kdel.json" \
  || fail "a file put at a deleted upload's path isn't the uploader's: $(cat "$WORK/kdel.json")"
curl -sf "${C[@]}" "${JSON[@]}" -X POST "$S/api/v1/files/rename" -d "{\"library_id\":1,\"path\":\"$KNOTE\",\"new_name\":\"${OREL##*/}\"}" >/dev/null || fail "rename it back"
curl -sf "${C[@]}" "${JSON[@]}" -X POST "$S/api/v1/files/move" -d "{\"library_id\":1,\"paths\":[\"2026/${OREL##*/}\"],\"dest\":\"2023\"}" >/dev/null || fail "move it back"
[[ -f "$WORK/lib/Media/$OREL" ]] || fail "the owner's photo should be back in 2023"
curl -sf "${K[@]}" -X POST "$S/api/v1/trash/$KNTID/restore" >/dev/null || fail "kid puts the upload back"
[[ $(KDEL "{\"library_id\":1,\"paths\":[\"$KNOTE\"],\"dry_run\":true}") == 200 ]] && J "assert d['refused']==[], d" <"$WORK/kdel.json" \
  || fail "a restored upload is its uploader's again: $(cat "$WORK/kdel.json")"
# CloudForm's own folder can't be reached by another name for it (Windows drops a trailing dot).
for q in ".cloudform." ".cloudform./trash" ".CLOUDFORM ./tmp"; do
  [[ $(curl -s -o /dev/null -w "%{http_code}" -G "${K[@]}" "$S/api/v1/files" --data-urlencode "library_id=1" --data-urlencode "path=$q") == 400 ]] \
    || fail "listing \"$q\" must be refused"
done
[[ $(curl -s -o /dev/null -w "%{http_code}" -G "${K[@]}" "$S/api/v1/files/download" --data-urlencode "library_id=1" --data-urlencode "path=.cloudform./library.json") == 400 ]] \
  || fail "CloudForm's marker file must not download under another name"
[[ $(curl -s -o /dev/null -w "%{http_code}" "${K[@]}" "${JSON[@]}" -X POST "$S/api/v1/files/move" -d "{\"library_id\":1,\"paths\":[\"$KNOTE\"],\"dest\":\".cloudform./trash\"}") == 400 ]] \
  || fail "nothing moves into CloudForm's own folder under another name"
curl -sf "${C[@]}" "${JSON[@]}" -X POST "$S/api/v1/files/delete" -d "{\"library_id\":1,\"paths\":[\"$KREL\",\"$KNOTE\",\"$OREL\",\"2026\"],\"dry_run\":true}" \
  | J "assert d['refused']==[], d" || fail "an admin may delete anything"
pass "each account deletes only what it added, admins anything; family Trash shows only their own"
pass "who added a file follows it into the Trash and back; CloudForm's own folder has no other name"

# An admin points an account's phones (already paired ones too) at any folder: outside every library
# it becomes a library of its own that the account is given; inside one it's a folder in it.
KID=$(curl -sf "${C[@]}" "$S/api/v1/admin/users" | J "print([u['user']['id'] for u in d if u['user']['username']=='kid'][0])" | tr -d '\r')
SETDIR() { curl -s -o "$WORK/user.json" -w "%{http_code}" "${C[@]}" "${JSON[@]}" -X PATCH "$S/api/v1/admin/users/$KID" \
  -d "$(python -c "import json,os,sys; print(json.dumps({'backup_dir': os.path.abspath(sys.argv[1]) if sys.argv[1] else ''}))" "$1")"; }
KBACKUP() { mkdir -p "$WORK/$1/DCIM"; python -c "import os,sys; open(sys.argv[1],'wb').write(os.urandom(150000))" "$WORK/$1/DCIM/$2"
  "$BIN/cf-cli$EXE" --profile "$WORK/kidcli" backup "$WORK/$1" 2>/dev/null | has "Uploaded 1," || fail "kid's backup of $2"; }
[[ $(SETDIR "$WORK/lib") == 400 ]] || fail "a folder holding a library must be refused: $(cat "$WORK/user.json")"
mkdir -p "$WORK/inlaws"
[[ $(SETDIR "$WORK/inlaws") == 200 ]] || fail "set an outside folder: $(cat "$WORK/user.json")"
ILIB=$(curl -sf "${C[@]}" "$S/api/v1/libraries" | J "print([l['id'] for l in d if l['name']=='inlaws'][0])" | tr -d '\r') || fail "the outside folder should be a library now"
J "assert $ILIB in d['library_ids'] and d['backup_dir'] and d['backup_dir'].endswith('inlaws'), d" <"$WORK/user.json" || fail "kid should get the new library: $(cat "$WORK/user.json")"
KBACKUP kidphone2 VID_20261105_100000.mp4
[[ -f "$WORK/inlaws/2026/VID_20261105_100000.mp4" ]] || fail "kid's paired phone should back up into the new folder"
mkdir -p "$WORK/lib/Media/Family"
[[ $(SETDIR "$WORK/lib/Media/Family") == 200 ]] || fail "set a folder inside the library: $(cat "$WORK/user.json")"
KBACKUP kidphone3 VID_20261106_100000.mp4
[[ -f "$WORK/lib/Media/Family/2026/VID_20261106_100000.mp4" ]] || fail "kid's phone should back up into Media/Family"
[[ $(curl -s -o /dev/null -w "%{http_code}" "${K[@]}" -X POST "$S/api/v1/admin/users/1/pair-code") == 403 ]] || fail "only admins make codes for other accounts"
KLINK=$(curl -sf "${C[@]}" -X POST "$S/api/v1/admin/users/$KID/pair-code" | J "print(d['web_url'])" | tr -d '\r')
"$BIN/cf-cli$EXE" --profile "$WORK/kidcli2" pair "$KLINK" --name "Kid Tablet" >/dev/null || fail "pair kid's tablet with the code an admin made for kid"
curl -sf "${C[@]}" "$S/api/v1/devices" | J "assert [x['owner'] for x in d if x['name']=='Kid Tablet']==['Kid'], d" || fail "an admin's code pairs the phone as kid"
curl -sf "${C[@]}" "$S/api/v1/devices" | J "t=[x for x in d if x['name']=='Kid Tablet'][0]; assert t['dest_library_id']==1 and t['dest_template']=='Family/{year}', t" \
  || fail "a newly paired phone should start in kid's folder"
[[ $(SETDIR "") == 200 ]] && J "assert d['backup_dir'] is None, d" <"$WORK/user.json" || fail "back to the default: $(cat "$WORK/user.json")"
curl -sf "${C[@]}" "$S/api/v1/devices" | J "ts=[x for x in d if x['name'] in ('Kid Phone','Kid Tablet')]; assert len(ts)==2 and all(x['dest_template']=='{year}' for x in ts), ts" \
  || fail "kid's phones should go back to the default folder"
curl -sf "${C[@]}" "$S/api/v1/me" | J "assert d['home_urls'] and d['home_urls'][-1].startswith('http://localhost:'), d['home_urls']" || fail "admins get the home addresses"
curl -sf "${K[@]}" "$S/api/v1/me" | J "assert d['home_urls']==[], d['home_urls']" || fail "family accounts don't need the home addresses"
pass "an admin picks any folder for an account's phones (a new library outside, a folder inside); home links for admins"

# "Show in Albums": any folder as it is, its subfolders as sub-albums; nothing on disk ever moves.
MP="$WORK/lib/Media/Mission pics"
mkdir -p "$MP/Trip A" "$MP/Trip B"
for f in "Trip A/MP_A.jpg" "Trip B/MP_B.jpg" "MP_top.jpg"; do
  python -c "import sys; open(sys.argv[2],'wb').write(open(sys.argv[1],'rb').read()+sys.argv[2].encode())" "$WORK/phone/DCIM/Camera/IMG_20240101_100000.jpg" "$MP/$f"
done
until_ok FINDS MP_ 3
LINKED() { curl -s -o "$WORK/link.json" -w "%{http_code}" "${C[@]}" "${JSON[@]}" -X POST "$S/api/v1/albums/folders" -d "$1"; }
[[ $(LINKED '{"library_id":1,"dir":""}') == 400 ]] || fail "the library itself can't be an album"
[[ $(LINKED '{"library_id":1,"dir":"Mission pics"}') == 200 ]] || fail "show in Albums: $(cat "$WORK/link.json")"
J "assert d['id']=='f1:Mission pics' and d['linked'] and d['count']==3 and d['name']=='Mission pics', d" <"$WORK/link.json" || fail "linked album: $(cat "$WORK/link.json")"
curl -sf "${C[@]}" "$S/api/v1/albums" | J "assert any(a['id']=='f1:Mission pics' and a['linked'] for a in d), [a['id'] for a in d]" || fail "Albums should list the folder"
curl -sf "${C[@]}" "$S/api/v1/albums/f1%3AMission%20pics" \
  | J "assert [s['name'] for s in d['subalbums']]==['Trip A','Trip B'] and len(d['items'])==1, (d['subalbums'], len(d['items']))" || fail "sub-albums and the folder's own photos"
curl -sf "${C[@]}" "$S/api/v1/albums/f1%3AMission%20pics%2FTrip%20A" | J "assert d['album']['count']==1 and not d['album']['editable'], d['album']" || fail "a sub-album opens as an album"
[[ $(curl -s -o /dev/null -w "%{http_code}" "${C[@]}" "${JSON[@]}" -X PATCH "$S/api/v1/albums/f1%3AMission%20pics%2FTrip%20A" -d '{"name":"X"}') == 400 ]] || fail "a sub-album must not be renamed"
[[ $(curl -s -o /dev/null -w "%{http_code}" "${C[@]}" -X DELETE "$S/api/v1/albums/f1%3AMission%20pics%2FTrip%20A") == 400 ]] || fail "a sub-album must not be dissolved"
[[ $(curl -s -o /dev/null -w "%{http_code}" "${C[@]}" "${JSON[@]}" -X POST "$S/api/v1/albums/f1%3AMission%20pics/convert" -d '{"to":"curated"}') == 400 ]] || fail "a linked folder must not be converted"
[[ $(curl -s -o /dev/null -w "%{http_code}" "${K[@]}" -X DELETE "$S/api/v1/albums/f1%3AMission%20pics") == 403 ]] || fail "only who added it (or an admin) takes it out of Albums"
[[ $(curl -s -o /dev/null -w "%{http_code}" "${C[@]}" -X DELETE "$S/api/v1/albums/f1%3AMission%20pics") == 204 ]] || fail "take it out of Albums"
curl -sf "${C[@]}" "$S/api/v1/albums" | J "assert not any(a['id']=='f1:Mission pics' for a in d)" || fail "it should be out of Albums"
[[ -f "$MP/Trip A/MP_A.jpg" && -f "$MP/Trip B/MP_B.jpg" && -f "$MP/MP_top.jpg" ]] || fail "taking it out of Albums must not touch the files"
pass "any folder in Albums as it is, subfolders as sub-albums; never renamed, moved or dissolved from there"

# Files libraries: any files, never scanned into Photos, never a backup destination. Pictures are
# drawn on request; risky types only ever download; zips and folder links take subfolders along,
# and links follow a folder that's renamed in CloudForm.
FL="$WORK/files"
mkdir -p "$FL/Docs/Taxes" "$FL/Trip"
cp "$WORK/phone/DCIM/Camera/IMG_20240101_100000.jpg" "$FL/Trip/FILES_ONLY_beach.jpg"
printf 'notes' >"$FL/Docs/notes.txt"
printf 'a,b' >"$FL/Docs/Taxes/2025.csv"
printf '<svg xmlns="http://www.w3.org/2000/svg"><script>alert(1)</script></svg>' >"$FL/Docs/evil.svg"
FLIB=$(curl -sf "${C[@]}" "${JSON[@]}" -X POST "$S/api/v1/admin/libraries" \
  -d "$(python -c "import json,os,sys; print(json.dumps({'name':'Family files','path':os.path.abspath(sys.argv[1]),'writable':True,'files':True}))" "$FL")" \
  | J "assert d['kind']=='files', d; print(d['id'])" | tr -d '\r') || fail "add a Files library"
sleep 3
curl -sf "${C[@]}" "$S/api/v1/search?q=FILES_ONLY" | J "assert d['items']==[], d['items']" || fail "a Files library's photos must stay out of Photos"
curl -sf "${C[@]}" "$S/api/v1/me" | J "assert any(l['id']==$FLIB and l['kind']=='files' for l in d['libraries'])" || fail "Files libraries are listed with their kind"
DEV=$(curl -sf "${C[@]}" "$S/api/v1/devices" | J "print(d[0]['id'])" | tr -d '\r')
[[ $(curl -s -o /dev/null -w "%{http_code}" "${C[@]}" "${JSON[@]}" -X PATCH "$S/api/v1/devices/$DEV" -d "{\"dest_library_id\":$FLIB}") == 400 ]] \
  || fail "a Files library must not be a backup destination"
[[ $(curl -s -o /dev/null -w "%{http_code} %{content_type}" "${C[@]}" "$S/api/v1/files/thumb?library_id=$FLIB&path=Trip/FILES_ONLY_beach.jpg") == "200 image/"* ]] \
  || fail "a Files library's photo gets a picture"
[[ $(curl -s -o /dev/null -w "%{http_code}" "${C[@]}" "$S/api/v1/files/thumb?library_id=$FLIB&path=Docs/notes.txt") == 404 ]] || fail "a document has no picture"
curl -s -D - -o /dev/null "${C[@]}" "$S/api/v1/files/download?library_id=$FLIB&path=Docs/evil.svg&inline=1" | has -i "content-disposition: attachment" \
  || fail "an SVG must only ever download"
H=$(curl -s -D - -o /dev/null "${C[@]}" "$S/api/v1/files/download?library_id=$FLIB&path=Docs/notes.txt&inline=1")
echo "$H" | grep -qi "content-type: text/plain" && echo "$H" | grep -qi "content-security-policy: sandbox" && echo "$H" | grep -qi "content-disposition: inline" \
  || fail "text opens in the tab as plain text, sandboxed: $H"
python -c "import os,sys,time; t=time.mktime((2019,7,4,12,34,56,0,0,-1)); os.utime(sys.argv[1],(t,t))" "$FL/Docs/notes.txt"
curl -sf "${C[@]}" -o "$WORK/files.zip" "$S/api/v1/files/zip?library_id=$FLIB&path=" || fail "zip the library"
DATED "$WORK/files.zip" "$FL"
python -c "import sys,zipfile; n=sorted(zipfile.ZipFile(sys.argv[1]).namelist()); assert n==['Docs/Taxes/2025.csv','Docs/evil.svg','Docs/notes.txt','Trip/FILES_ONLY_beach.jpg'], n" "$WORK/files.zip" \
  || fail "the zip holds every file and none of CloudForm's own"
curl -sf "${C[@]}" -o "$WORK/files2.zip" "$S/api/v1/files/zip?library_id=$FLIB&path=Docs&names=Taxes%0Anotes.txt" || fail "zip a pick"
python -c "import sys,zipfile; n=sorted(zipfile.ZipFile(sys.argv[1]).namelist()); assert n==['Taxes/2025.csv','notes.txt'], n" "$WORK/files2.zip" || fail "a picked zip"
# Phones use Files too. Even an admin's phone deletes only what that account added: a lost phone
# can't empty a shared folder.
P=(-H "Authorization: Bearer $PTOKEN")
curl -sf "${P[@]}" "$S/api/v1/files?library_id=$FLIB&path=Docs" | J "assert 'notes.txt' in [e['name'] for e in d['entries']], d" || fail "a phone lists a Files folder"
UP=$(curl -sf "${P[@]}" "${JSON[@]}" -X POST "$S/api/v1/files/uploads" -d "{\"library_id\":$FLIB,\"dir\":\"Docs\",\"name\":\"from-phone.txt\",\"size\":5}" | J "print(d['upload_id'])" | tr -d '\r') || fail "a phone starts an upload"
printf phone | curl -sf "${P[@]}" -H "content-type: application/octet-stream" -X PUT --data-binary @- "$S/api/v1/files/uploads/$UP?offset=0" >/dev/null || fail "a phone sends it"
curl -sf "${P[@]}" -X POST "$S/api/v1/files/uploads/$UP/commit" | J "assert d['path']=='Docs/from-phone.txt', d" || fail "a phone's upload lands"
# The same file sent again is already there (a phone folder's backup turned off and on): no copy.
# A different one by that name gets a copy's name, and that one sent again is already there too.
PUP() {
  local up
  up=$(curl -sf "${P[@]}" "${JSON[@]}" -X POST "$S/api/v1/files/uploads" -d "{\"library_id\":$FLIB,\"dir\":\"Docs\",\"name\":\"$1\",\"size\":${#2}}" | J "print(d['upload_id'])" | tr -d '\r') || return 1
  printf %s "$2" | curl -sf "${P[@]}" -H "content-type: application/octet-stream" -X PUT --data-binary @- "$S/api/v1/files/uploads/$up?offset=0" >/dev/null || return 1
  curl -sf "${P[@]}" -X POST "$S/api/v1/files/uploads/$up/commit" | J "print(d['path'])" | tr -d '\r'
}
[[ $(PUP from-phone.txt phone) == "Docs/from-phone.txt" && ! -e "$FL/Docs/from-phone (2).txt" ]] || fail "the same file sent again must not make a copy"
[[ $(PUP from-phone.txt phone2) == "Docs/from-phone (2).txt" ]] || fail "a different file by the same name gets a copy's name"
[[ $(PUP from-phone.txt phone2) == "Docs/from-phone (2).txt" && ! -e "$FL/Docs/from-phone (3).txt" ]] || fail "a copy sent again is already there too"
curl -sf "${P[@]}" "${JSON[@]}" -X POST "$S/api/v1/files/delete" -d "{\"library_id\":$FLIB,\"paths\":[\"Docs/from-phone (2).txt\"]}" >/dev/null \
  && [[ ! -e "$FL/Docs/from-phone (2).txt" ]] || fail "a phone deletes the copy it sent"
curl -sf "${P[@]}" "${JSON[@]}" -X POST "$S/api/v1/files/delete" -d "{\"library_id\":$FLIB,\"paths\":[\"Docs/from-phone.txt\",\"Docs/notes.txt\"],\"dry_run\":true}" \
  | J "assert d['refused']==['Docs/notes.txt'], d" || fail "an admin's phone deletes only what the account added"
# Renames and moves too: what the account added, yes; anything else waits for a browser.
PMV() { curl -s -o "$WORK/pmv.json" -w "%{http_code}" "${P[@]}" "${JSON[@]}" -X POST "$S/api/v1/files/$1" -d "$2"; }
[[ $(PMV rename "{\"library_id\":$FLIB,\"path\":\"Docs/notes.txt\",\"new_name\":\"mine.txt\"}") == 403 ]] || fail "a phone must not rename what the account didn't add"
[[ $(PMV move "{\"library_id\":$FLIB,\"paths\":[\"Docs/notes.txt\"],\"dest\":\"Docs/Taxes\"}") == 403 ]] || fail "a phone must not move what the account didn't add"
[[ $(PMV move "{\"library_id\":$FLIB,\"paths\":[\"Docs/from-phone.txt\",\"Docs/notes.txt\"],\"dest\":\"Docs/Taxes\"}") == 403 && -f "$FL/Docs/from-phone.txt" ]] \
  || fail "a mixed pick must move nothing"
[[ $(PMV rename "{\"library_id\":$FLIB,\"path\":\"Docs/from-phone.txt\",\"new_name\":\"phone-note.txt\"}") == 204 ]] || fail "a phone renames what it added"
[[ $(PMV move "{\"library_id\":$FLIB,\"paths\":[\"Docs/phone-note.txt\"],\"dest\":\"Docs/Taxes\"}") == 204 ]] || fail "a phone moves what it added"
[[ $(PMV move "{\"library_id\":$FLIB,\"paths\":[\"Docs/Taxes/phone-note.txt\"],\"dest\":\"Docs\"}") == 204 && -f "$FL/Docs/phone-note.txt" ]] || fail "and back"
[[ $(curl -s -o /dev/null -w "%{http_code}" "${C[@]}" "${JSON[@]}" -X POST "$S/api/v1/files/rename" -d "{\"library_id\":$FLIB,\"path\":\"Docs/notes.txt\",\"new_name\":\"notes2.txt\"}") == 204 ]] \
  && [[ $(curl -s -o /dev/null -w "%{http_code}" "${C[@]}" "${JSON[@]}" -X POST "$S/api/v1/files/rename" -d "{\"library_id\":$FLIB,\"path\":\"Docs/notes2.txt\",\"new_name\":\"notes.txt\"}") == 204 ]] \
  || fail "a browser renames anything"
curl -sf "${P[@]}" "${JSON[@]}" -X POST "$S/api/v1/shares" -d "{\"target\":{\"type\":\"file\",\"library_id\":$FLIB,\"path\":\"Docs/notes.txt\"}}" >/dev/null || fail "a phone shares a file"
FTOK=$(curl -sf "${C[@]}" "${JSON[@]}" -X POST "$S/api/v1/shares" -d "{\"target\":{\"type\":\"folder\",\"library_id\":$FLIB,\"dir\":\"Docs\"}}" | J "assert d['count']==4, d; print(d['token'])" | tr -d '\r') \
  || fail "share a Files folder"
curl -sf "$S/s/$FTOK" | has 'notes.txt' || fail "a shared Files folder lists its files"
curl -sf "$S/s/$FTOK?p=Taxes" | has '2025.csv' || fail "a shared Files folder opens its subfolders"
[[ $(curl -s "$S/s/$FTOK/f?p=notes.txt") == notes ]] || fail "a shared Files folder gives its files"
[[ $(curl -s -o /dev/null -w "%{http_code}" "$S/s/$FTOK/f?p=../Trip/FILES_ONLY_beach.jpg") == 400 ]] || fail "a shared folder must not give what's outside it"
# A junction inside the shared folder can't lead a visitor (or a zip) anywhere else on the PC.
powershell -NoProfile -Command "New-Item -ItemType Junction -Path '$(cygpath -w "$FL/Docs/escape")' -Target '$(cygpath -w "$WORK/lib/Media")' | Out-Null" \
  || fail "make a junction"
curl -sf "$S/s/$FTOK" | has '>escape<' && fail "a junction must not be listed on a shared page"
[[ $(curl -s -o /dev/null -w "%{http_code}" "$S/s/$FTOK/f?p=escape/2025/IMG_20250608_110100.jpg") == 404 ]] || fail "a junction must not lead outside the shared folder"
[[ $(curl -s -o /dev/null -w "%{http_code}" "$S/s/$FTOK?p=escape") == 404 ]] || fail "a junction must not open as a folder"
curl -sf -o "$WORK/escape.zip" "$S/s/$FTOK/zip" || fail "zip the shared folder"
python -c "import sys,zipfile; n=zipfile.ZipFile(sys.argv[1]).namelist(); assert not any(x.startswith('escape') for x in n), n" "$WORK/escape.zip" \
  || fail "a zip must not take what a junction points at"
# Location hidden (the default) means hidden for every kind of link: a photo from a Files folder
# link, a file link or "Download all" comes without where it was taken; shown, it comes as it is.
mkdir -p "$FL/Located"
python - "$WORK/phone/DCIM/Camera/IMG_20240422_130300.jpg" "$FL/Located/home.jpg" <<'PY'
import struct, sys
b = open(sys.argv[1], 'rb').read()
# Little-endian TIFF: IFD0 holds only the GPS IFD's offset; the GPS IFD says 51°30' N.
ifd0 = struct.pack('<H', 1) + struct.pack('<HHII', 0x8825, 4, 1, 26) + struct.pack('<I', 0)
gps = struct.pack('<H', 2) + struct.pack('<HHI4s', 1, 2, 2, b'N\0\0\0') + struct.pack('<HHII', 2, 5, 3, 56) + struct.pack('<I', 0)
tiff = b'II*\0' + struct.pack('<I', 8) + ifd0 + gps + struct.pack('<6I', 51, 1, 30, 1, 0, 1)
app1 = b'Exif\0\0' + tiff
open(sys.argv[2], 'wb').write(b[:2] + b'\xff\xe1' + struct.pack('>H', len(app1) + 2) + app1 + b[2:])
PY
LOC() { curl -sf "${C[@]}" "${JSON[@]}" -X POST "$S/api/v1/shares" -d "$1" | J "print(d['token'])" | tr -d '\r'; }
LTOK=$(LOC "{\"target\":{\"type\":\"folder\",\"library_id\":$FLIB,\"dir\":\"Located\"}}")
curl -sf "$S/s/$LTOK/f?p=home.jpg" -o "$WORK/home-folder.jpg" || fail "a Files folder link gives its photo"
cmp -s "$WORK/home-folder.jpg" "$FL/Located/home.jpg" && fail "a Files folder link must not give a photo's location"
curl -sf "$S/s/$LTOK/zip" -o "$WORK/home.zip" || fail "a Files folder link's Download all"
python -c "import zipfile,sys; assert zipfile.ZipFile(sys.argv[1]).read('home.jpg') != open(sys.argv[2],'rb').read()" "$WORK/home.zip" "$FL/Located/home.jpg" \
  || fail "Download all must not give a photo's location"
HTOK=$(LOC "{\"target\":{\"type\":\"file\",\"library_id\":$FLIB,\"path\":\"Located/home.jpg\"}}")
curl -sf "$S/s/$HTOK/file" -o "$WORK/home-file.jpg" || fail "a file link gives its photo"
cmp -s "$WORK/home-file.jpg" "$FL/Located/home.jpg" && fail "a file link must not give a photo's location"
STOK=$(LOC "{\"target\":{\"type\":\"file\",\"library_id\":$FLIB,\"path\":\"Located/home.jpg\"},\"show_location\":true}")
curl -sf "$S/s/$STOK/file" -o "$WORK/home-shown.jpg" && cmp -s "$WORK/home-shown.jpg" "$FL/Located/home.jpg" \
  || fail "a link that shows locations gives the photo as it is"
pass "links give photos without their location unless told to: file links, Files folders and their zips too"
cmd //c rmdir "$(cygpath -w "$FL/Docs/escape")" || fail "remove the junction"
# A link never shows more than its owner can see: in a group the owner isn't in, the folder link stops.
KG=$(curl -sf "${C[@]}" "${JSON[@]}" -X POST "$S/api/v1/admin/groups" -d "{\"name\":\"Kid only\",\"member_ids\":[$KID],\"library_ids\":[$FLIB]}" | J "print(d['id'])" | tr -d '\r') \
  || fail "make a group without the owner"
[[ $(curl -s -o /dev/null -w "%{http_code}" "$S/s/$FTOK/f?p=notes.txt") == 404 ]] || fail "a folder link must stop once its owner can't see the folder"
curl -sf "${C[@]}" -X DELETE "$S/api/v1/admin/groups/$KG" >/dev/null || fail "remove the group"
[[ $(curl -s "$S/s/$FTOK/f?p=notes.txt") == notes ]] || fail "the folder link works again once its owner sees the folder"
curl -sf "${C[@]}" "${JSON[@]}" -X POST "$S/api/v1/files/rename" -d "{\"library_id\":$FLIB,\"path\":\"Docs\",\"new_name\":\"Papers\"}" >/dev/null || fail "rename the shared folder"
[[ $(curl -s "$S/s/$FTOK/f?p=notes.txt") == notes ]] || fail "the link should follow its renamed folder"
[[ $(curl -s -o /dev/null -w "%{http_code}" "${K[@]}" "$S/api/v1/files?library_id=$FLIB") == 404 ]] || fail "a Files library nobody gave kid must stay hidden"
[[ $(curl -s -o /dev/null -w "%{http_code}" "${C[@]}" -X DELETE "$S/api/v1/admin/libraries/$FLIB") == 204 ]] && [[ -f "$FL/Papers/notes.txt" ]]   || fail "removing a Files library leaves its files where they are"
pass "Files libraries: never in Photos or backups; pictures, safe opening, zips, folder links that follow renames"

# Albums from a phone: its own curated albums renamed, given a cover and deleted (only the list goes,
# never a photo); nobody else's, not even from an admin's phone; folder albums are folders on disk,
# so renaming or dissolving them waits for a browser.
PA=$(curl -sf "${P[@]}" "${JSON[@]}" -X POST "$S/api/v1/albums" -d "{\"name\":\"Phone picks\",\"items\":$UIDS}" | J "print(d['id'])" | tr -d '\r') || fail "a phone makes an album"
COV=$(echo "$UIDS" | J "print(d[1])" | tr -d '\r')
CODE=$(curl -s -o "$WORK/pa.json" -w "%{http_code}" "${P[@]}" "${JSON[@]}" -X PATCH "$S/api/v1/albums/$PA" -d "{\"name\":\"Phone best\",\"cover\":\"$COV\"}")
[[ $CODE == 200 ]] && J "assert d['name']=='Phone best' and d['cover']=='$COV', d" <"$WORK/pa.json" \
  || fail "a phone renames its own album and picks its cover ($CODE $(cat "$WORK/pa.json"))"
OA=$(curl -sf "${C[@]}" "${JSON[@]}" -X POST "$S/api/v1/albums" -d "{\"name\":\"Browser picks\",\"items\":$UIDS}" | J "print(d['id'])" | tr -d '\r')
KA=$(curl -sf "${K[@]}" "${JSON[@]}" -X POST "$S/api/v1/albums" -d '{"name":"Kid picks","items":[]}' | J "print(d['id'])" | tr -d '\r')
CODE=$(curl -s -o /dev/null -w "%{http_code}" "${P[@]}" "${JSON[@]}" -X PATCH "$S/api/v1/albums/$KA" -d '{"name":"X"}')
[[ $CODE == 403 || $CODE == 404 ]] || fail "an admin's phone must not rename someone else's album ($CODE)"
CODE=$(curl -s -o /dev/null -w "%{http_code}" "${P[@]}" -X DELETE "$S/api/v1/albums/$KA")
[[ $CODE == 403 || $CODE == 404 ]] || fail "an admin's phone must not delete someone else's album ($CODE)"
FB=$(curl -sf "${C[@]}" "${JSON[@]}" -X POST "$S/api/v1/albums" -d "{\"name\":\"Lake\",\"items\":$UIDS,\"move_into_folder\":true}" | J "print(d['id'])" | tr -d '\r')
FBE=$(python -c "import urllib.parse,sys; print(urllib.parse.quote(sys.argv[1], safe=''))" "$FB" | tr -d '\r')
[[ $(curl -s -o /dev/null -w "%{http_code}" "${P[@]}" "${JSON[@]}" -X PATCH "$S/api/v1/albums/$FBE" -d '{"name":"Y"}') == 403 ]] || fail "a phone must not rename a folder album"
[[ $(curl -s -o /dev/null -w "%{http_code}" "${P[@]}" -X DELETE "$S/api/v1/albums/$FBE") == 403 ]] || fail "a phone must not dissolve a folder album"
[[ -d "$WORK/lib/Media/2026/Lake" ]] || fail "the refused dissolve must leave the folder"
curl -sf "${C[@]}" -X DELETE "$S/api/v1/albums/$FBE" >/dev/null || fail "a browser dissolves the folder album"
[[ $(curl -s -o /dev/null -w "%{http_code}" "${P[@]}" -X DELETE "$S/api/v1/albums/$PA") == 204 ]] || fail "a phone deletes its own album"
curl -sf "${C[@]}" -o /dev/null "$S/api/v1/media/$COV/original" || fail "deleting an album must leave its photos"
curl -sf "${C[@]}" "$S/api/v1/albums/$OA" | J "assert d['album']['count']==2, d['album']" || fail "the owner's browser album must be untouched"
# Albums are their maker's until they share them: then everyone who sees their photos sees them,
# and with the second switch may change them (from a phone too), never delete them.
KSEES() { curl -sf "${K[@]}" "$S/api/v1/albums" | J "print(len([a for a in d if a['id']=='$OA']))" | tr -d '\r'; }
[[ $(KSEES) == 0 ]] || fail "an album isn't shared until its maker says so"
curl -sf "${C[@]}" "${JSON[@]}" -X PATCH "$S/api/v1/account" -d '{"share_albums":true}' | J "assert d['share_albums'] and not d['share_albums_edit'], d" \
  || fail "share my albums"
curl -sf "${K[@]}" "$S/api/v1/albums" | J "a=[a for a in d if a['id']=='$OA'][0]; assert a['count']==2 and not a['editable'] and not a['removable'], a" \
  || fail "a shared album shows to someone who sees its photos, to look at"
[[ $(curl -s -o /dev/null -w "%{http_code}" "${K[@]}" "${JSON[@]}" -X PATCH "$S/api/v1/albums/$OA" -d '{"name":"Mine now"}') == 403 ]] \
  || fail "a shared album isn't theirs to rename"
curl -sf "${C[@]}" "${JSON[@]}" -X PATCH "$S/api/v1/account" -d '{"share_albums_edit":true}' >/dev/null || fail "let them change my albums"
curl -sf "${K[@]}" "${JSON[@]}" -X PATCH "$S/api/v1/albums/$OA" -d '{"name":"Our picks"}' | J "assert d['name']=='Our picks' and d['editable'] and not d['removable'], d" \
  || fail "now they may rename it"
curl -sf -H "Authorization: Bearer $KTOKEN" "${JSON[@]}" -X PATCH "$S/api/v1/albums/$OA" -d '{"name":"Our best"}' | J "assert d['name']=='Our best', d" \
  || fail "from their phone too"
[[ $(curl -s -o /dev/null -w "%{http_code}" "${K[@]}" -X DELETE "$S/api/v1/albums/$OA") == 403 ]] || fail "but never delete it"
[[ $(curl -s -o /dev/null -w "%{http_code}" -H "Authorization: Bearer $KTOKEN" -X DELETE "$S/api/v1/albums/$OA") == 403 ]] || fail "not from their phone either"
curl -sf "${C[@]}" "${JSON[@]}" -X PATCH "$S/api/v1/account" -d '{"share_albums":false,"share_albums_edit":false}' >/dev/null || fail "stop sharing"
[[ $(KSEES) == 0 ]] || fail "an album stops showing once its maker stops sharing"
pass "albums are their maker's until shared: then seen, and changed if allowed, by whoever sees their photos, never deleted by them"
# A phone's copy follows what its account sees: a library taken away leaves it, one given comes in
# whole (the phone starts over instead of waiting for changes that never come).
KSYNC() { "$BIN/cf-cli$EXE" --profile "$WORK/kidcli" sync 2>/dev/null | python -c "import sys,re; print(re.search(r'listing has (\d+) items', sys.stdin.read()).group(1))" | tr -d '\r'; }
N1=$(KSYNC)
[[ ${N1:-0} -gt 0 ]] || fail "kid's phone lists kid's photos (${N1:-none})"
KLIBS=$(curl -sf "${C[@]}" "$S/api/v1/admin/users" | J "print(json.dumps([u['library_ids'] for u in d if u['user']['id']==$KID][0]))" | tr -d '\r')
curl -sf "${C[@]}" "${JSON[@]}" -X PATCH "$S/api/v1/admin/users/$KID" -d '{"library_ids":[]}' >/dev/null || fail "take kid's libraries away"
N2=$(KSYNC)
[[ ${N2:-0} -lt $N1 ]] || fail "a phone drops a library its account no longer sees ($N1 then ${N2:-none})"
curl -sf "${C[@]}" "${JSON[@]}" -X PATCH "$S/api/v1/admin/users/$KID" -d "{\"library_ids\":$KLIBS}" >/dev/null || fail "give them back"
[[ $(KSYNC) == "$N1" ]] || fail "a phone gets a library its account is given, whole"
pass "a phone's copy follows what its account sees: libraries taken away and given back"
curl -sf "${C[@]}" -X DELETE "$S/api/v1/albums/$OA" >/dev/null
curl -sf "${K[@]}" -X DELETE "$S/api/v1/albums/$KA" >/dev/null
pass "albums from a phone: its own renamed, given a cover and deleted, photos untouched; others' and folder albums wait for a browser"

# Casting: a TV reads a phone's photos and videos with a key in their URLs, never the phone's token.
# The key reads only media bytes, only what that phone's account sees, and stops when the phone stops.
CK=$(curl -sf "${P[@]}" -X POST "$S/api/v1/cast" | J "assert d['expires_at'] > 0, d; print(d['key'])" | tr -d '\r') || fail "a phone gets a cast key"
[[ $(curl -s -o /dev/null -w "%{http_code}" -H "Range: bytes=0-9" "$S/api/v1/media/$V/original?cast=$CK") == 206 ]] || fail "a TV plays a video with the key, seeking too"
[[ $(curl -s -o /dev/null -w "%{http_code}" "$S/api/v1/media/$COV/preview?size=2160&cast=$CK") == 200 ]] || fail "a TV shows a photo with the key"
[[ $(curl -s -o /dev/null -w "%{http_code}" "$S/api/v1/timeline/buckets?cast=$CK") == 401 ]] || fail "a cast key must read nothing but media bytes"
[[ $(curl -s -o /dev/null -w "%{http_code}" -H "x-cloudform: 1" -X POST "$S/api/v1/cast?cast=$CK") == 401 ]] || fail "a cast key must not make more keys"
[[ $(curl -s -o /dev/null -w "%{http_code}" "$S/api/v1/media/$V/original?cast=made-up") == 401 ]] || fail "a made-up key gets nothing"
KCK=$(curl -sf -H "Authorization: Bearer $KTOKEN" -X POST "$S/api/v1/cast" | J "print(d['key'])" | tr -d '\r') || fail "a family member's phone gets a key"
[[ $(curl -s -o /dev/null -w "%{http_code}" "$S/api/v1/media/$V/thumb?cast=$KCK") == $(curl -s -o /dev/null -w "%{http_code}" -H "Authorization: Bearer $KTOKEN" "$S/api/v1/media/$V/thumb") ]]   || fail "a key sees exactly what its phone's account sees"
[[ $(curl -s -o /dev/null -w "%{http_code}" "${C[@]}" -X POST "$S/api/v1/cast") == 403 ]] || fail "only phones make cast keys"
[[ $(curl -s -o /dev/null -w "%{http_code}" "${P[@]}" -X DELETE "$S/api/v1/cast") == 204 ]] || fail "a phone stops casting"
[[ $(curl -s -o /dev/null -w "%{http_code}" "$S/api/v1/media/$COV/preview?size=2160&cast=$CK") == 401 ]] || fail "a key stops when its phone stops casting"
pass "casting: a TV reads media with a key in the URL, nothing else, only what the phone's account sees, until the phone stops"

# Upload links: anyone with the link sends files into the folder, never seeing it. A name is asked;
# nothing is overwritten; the link's limit holds; from outside only over HTTPS; the owner gets the
# files (theirs to delete), a log and an alert; photos sent into a photo library show in Photos.
mkdir -p "$WORK/lib/Media/Wedding"
printf 'already here' >"$WORK/lib/Media/Wedding/IMG_DROP.txt"
DROP=$(curl -sf "${C[@]}" "${JSON[@]}" -X POST "$S/api/v1/shares" \
  -d '{"target":{"type":"drop","library_id":1,"dir":"Wedding"},"note":"Your photos, please","max_bytes":200000,"per_person":false}') || fail "make an upload link"
DTOK=$(echo "$DROP" | J "assert d['title']=='Files for Wedding' and d['max_bytes']==200000, d; print(d['token'])" | tr -d '\r')
DSID=$(echo "$DROP" | J "print(d['id'])" | tr -d '\r')
curl -sf "$S/s/$DTOK" | has 'Your photos, please' || fail "the upload page shows the note"
curl -sf "$S/s/$DTOK" | has 'IMG_DROP' && fail "the upload page must not show what's in the folder"
DSEND() { # name, file, sender
  local st id
  st=$(curl -s -H "x-cloudform: 1" "${JSON[@]}" -X POST "$S/s/$DTOK/u" -d "{\"name\":\"$1\",\"size\":$(stat -c %s "$2"),\"sender\":\"$3\"}")
  id=$(echo "$st" | J "print(d['upload_id'])" | tr -d '\r') || { echo "$st"; return 1; }
  curl -sf -H "x-cloudform: 1" -H "content-type: application/octet-stream" -X PUT --data-binary @"$2" "$S/s/$DTOK/u/$id?offset=0" >/dev/null || return 1
  curl -sf -H "x-cloudform: 1" -X POST "$S/s/$DTOK/u/$id/commit" | J "print(d['name'])" | tr -d '\r'
}
printf 'from anna' >"$WORK/drop-note.txt"
[[ $(DSEND IMG_DROP.txt "$WORK/drop-note.txt" "Anna") == "IMG_DROP (2).txt" ]] || fail "a sent file must never overwrite one that's there"
[[ $(cat "$WORK/lib/Media/Wedding/IMG_DROP.txt") == "already here" ]] || fail "the file that was there must be untouched"
cp "$WORK/phone/DCIM/Camera/IMG_20240716_160600.jpg" "$WORK/drop-photo.jpg"
python -c "import sys; d=open(sys.argv[1],'rb').read(); open(sys.argv[1],'wb').write(d+b'wedding')" "$WORK/drop-photo.jpg"
[[ $(DSEND DROP_wedding.jpg "$WORK/drop-photo.jpg" "Ben") == "DROP_wedding.jpg" ]] || fail "send a photo"
[[ $(curl -s -o /dev/null -w "%{http_code}" "${JSON[@]}" -X POST "$S/s/$DTOK/u" -d '{"name":"x.txt","size":3,"sender":"Eve"}') == 403 ]] \
  || fail "sending needs the page's header (no posts from other sites)"
[[ $(curl -s -o /dev/null -w "%{http_code}" -H "x-cloudform: 1" "${JSON[@]}" -X POST "$S/s/$DTOK/u" -d '{"name":"x.txt","size":3,"sender":" "}') == 400 ]] \
  || fail "a sender must give a name"
[[ $(curl -s -o /dev/null -w "%{http_code}" -H "x-cloudform: 1" "${JSON[@]}" -X POST "$S/s/$DTOK/u" -d '{"name":"big.bin","size":900000,"sender":"Eve"}') == 413 ]] \
  || fail "the link's limit must hold"
# Behind a trusted proxy (an earlier check stopped trusting it), so the forwarded address counts.
TRUST() { curl -sf "${C[@]}" "$S/api/v1/admin/settings" | J "d['trusted_proxies']=$1; print(json.dumps(d))" >"$WORK/settings.json"
  curl -sf "${C[@]}" "${JSON[@]}" -X PUT "$S/api/v1/admin/settings" --data @"$WORK/settings.json" >/dev/null || fail "trust the proxy: $1"; }
TRUST "['127.0.0.1']"
[[ $(curl -s -o /dev/null -w "%{http_code}" -H "x-forwarded-for: 203.0.113.9" -H "x-cloudform: 1" "${JSON[@]}" -X POST "$S/s/$DTOK/u" -d '{"name":"x.txt","size":3,"sender":"Eve"}') == 403 ]] \
  || fail "from outside, files must only be sent over HTTPS"
[[ $(curl -s -o /dev/null -w "%{http_code}" "${OUTSIDE[@]}" "${JSON[@]}" -X POST "$S/s/$DTOK/u" -d '{"name":"x.txt","size":3,"sender":"Eve"}') == 200 ]] \
  || fail "from outside over HTTPS, files can be sent"
TRUST "[]"
curl -sf "${C[@]}" "$S/api/v1/shares/$DSID/uploads" | J "assert [(u['sender'], u['path']) for u in d]==[('Ben','Wedding/DROP_wedding.jpg'),('Anna','Wedding/IMG_DROP (2).txt')], d" \
  || fail "the owner sees who sent what"
curl -sf "${C[@]}" "$S/api/v1/shares" | J "s=[x for x in d if x['id']==$DSID][0]; assert s['received_files']==2 and s['count']==2, s" || fail "the link counts what came in"
curl -sf "${C[@]}" "$S/api/v1/alerts" | J "a=[x for x in d if x['key']=='drop:$DSID'][0]; assert 'Anna and Ben sent 2 files' in a['detail'], a" || fail "the owner gets one alert for the batch"
curl -sf "${C[@]}" "${JSON[@]}" -X POST "$S/api/v1/files/delete" -d '{"library_id":1,"paths":["Wedding/IMG_DROP (2).txt"],"dry_run":true}' \
  | J "assert d['refused']==[], d" || fail "what came in through a link is its owner's to delete"
until_ok FINDS DROP_wedding
FINDS DROP_wedding || fail "a photo sent into a photo library shows in Photos"
curl -sf "${C[@]}" "${JSON[@]}" -X PATCH "$S/api/v1/shares/$DSID" -d '{"per_person":true,"max_bytes":0}' | J "assert d['per_person'] and d['max_bytes'] is None, d" \
  || fail "change an upload link"
[[ $(DSEND notes.txt "$WORK/drop-note.txt" "Cara") == notes.txt && -f "$WORK/lib/Media/Wedding/Cara/notes.txt" ]] || fail "a folder per person"
curl -sf "${C[@]}" -X DELETE "$S/api/v1/shares/$DSID" >/dev/null || fail "stop the upload link"
[[ $(curl -s -o /dev/null -w "%{http_code}" -H "x-cloudform: 1" "${JSON[@]}" -X POST "$S/s/$DTOK/u" -d '{"name":"x.txt","size":3,"sender":"Eve"}') == 404 ]] \
  || fail "a stopped upload link takes nothing"
pass "upload links: a name, no overwrites, a limit, HTTPS from outside, a log and an alert for the owner"

# Groups: a group's folders are seen only by its members, admins included; members' phones back up
# into the group's folder. Admins still manage every library in Settings.
GROUP() { curl -s -o "$WORK/group.json" -w "%{http_code}" "${C[@]}" "${JSON[@]}" -X "$1" "$S/api/v1/admin/groups$2" -d "$3"; }
JPATH() { python -c "import json,os,sys; print(json.dumps(os.path.abspath(sys.argv[1])))" "$1"; }
DEST() { curl -sf "${C[@]}" "$S/api/v1/devices" | J "print(json.dumps(sorted([x['name'], x['dest_library_id'], x['dest_template']] for x in d if not x['revoked'])))"; }
OWNER=$(curl -sf "${C[@]}" "$S/api/v1/me" | J "print(d['user']['id'])" | tr -d '\r')
[[ $(GROUP POST "" "{\"name\":\"In-laws\",\"member_ids\":[$KID],\"library_ids\":[$ILIB],\"backup_dir\":$(JPATH "$WORK/lib/Media/Family")}") == 400 ]] \
  || fail "a backup folder outside the group's folders must be refused: $(cat "$WORK/group.json")"
[[ $(GROUP POST "" "{\"name\":\"In-laws\",\"member_ids\":[$KID],\"library_ids\":[$ILIB],\"backup_dir\":$(JPATH "$WORK/inlaws")}") == 200 ]] \
  || fail "add a group: $(cat "$WORK/group.json")"
GID=$(J "print(d['id'])" <"$WORK/group.json" | tr -d '\r')
J "assert d['member_ids']==[$KID] and d['library_ids']==[$ILIB] and d['backup_dir'].endswith('inlaws'), d" <"$WORK/group.json" || fail "group: $(cat "$WORK/group.json")"
[[ $(GROUP POST "" '{"name":"in-laws"}') == 409 ]] || fail "group names must be unique"
curl -sf "${C[@]}" "$S/api/v1/libraries" | J "assert $ILIB not in [l['id'] for l in d], d" || fail "an admin outside the group must not see its folder"
curl -sf "${C[@]}" "$S/api/v1/admin/libraries" | J "assert [l['group_ids'] for l in d if l['id']==$ILIB]==[[$GID]], d" || fail "Settings lists every library, with its groups"
[[ $(curl -s -o /dev/null -w "%{http_code}" "${C[@]}" "$S/api/v1/folders?library_id=$ILIB") == 404 ]] || fail "an admin outside the group browsed its folder"
curl -sf "${K[@]}" "$S/api/v1/libraries" | J "assert sorted(l['id'] for l in d)==sorted([1,$ILIB]), d" || fail "a member sees the group's folder"
GUID=$(curl -sf "${K[@]}" "$S/api/v1/folders?library_id=$ILIB&dir=2026" | J "print([i['uid'] for i in d['items'] if i['path'].endswith('VID_20261105_100000.mp4')][0])" | tr -d '\r') \
  || fail "a member browses the group's folder"
CODE=$(curl -s -o /dev/null -w "%{http_code}" "${C[@]}" "$S/api/v1/media/$GUID/thumb")
[[ $CODE == 404 || $CODE == 403 ]] || fail "an admin outside the group fetched its photo ($CODE)"
curl -sf "${K[@]}" "${JSON[@]}" -X POST "$S/api/v1/albums" -d "{\"name\":\"Family trip\",\"items\":[\"$GUID\"]}" >/dev/null || fail "a member's album"
curl -sf "${C[@]}" "$S/api/v1/albums" | J "assert 'Family trip' not in [a['name'] for a in d], [a['name'] for a in d]" || fail "an admin outside the group saw a member's album"
DEST | J "assert [x for x in d if x[0].startswith('Kid')]==[['Kid Phone',$ILIB,'{year}'],['Kid Tablet',$ILIB,'{year}']], d" || fail "members' phones should switch to the group's folder: $(DEST)"
KBACKUP kidphone4 VID_20261107_100000.mp4
[[ -f "$WORK/inlaws/2026/VID_20261107_100000.mp4" ]] || fail "a member's phone should back up into the group's folder"
TP=$(curl -sf "${C[@]}" "$S/api/v1/devices" | J "print([x['id'] for x in d if x['name']=='Test Phone'][0])" | tr -d '\r')
[[ $(curl -s -o "$WORK/out.json" -w "%{http_code}" "${C[@]}" "${JSON[@]}" -X PATCH "$S/api/v1/devices/$TP" -d "{\"dest_library_id\":$ILIB}") == 400 ]] \
  || fail "a phone outside the group must not back up into its folder: $(cat "$WORK/out.json")"
[[ $(GROUP PATCH "/$GID" '{"library_ids":[]}') == 400 ]] || fail "the group's backup folder must stay one of its folders: $(cat "$WORK/group.json")"
# Our own group keeps the main library from kid (an old tick doesn't count inside a group). The owner
# joins the in-laws too, to see their photos: in two groups, the owner's phone stays where it was.
[[ $(GROUP POST "" "{\"name\":\"Us\",\"member_ids\":[$OWNER],\"library_ids\":[1]}") == 200 ]] || fail "add our group: $(cat "$WORK/group.json")"
UGID=$(J "print(d['id'])" <"$WORK/group.json" | tr -d '\r')
curl -sf "${K[@]}" "$S/api/v1/libraries" | J "assert [l['id'] for l in d]==[$ILIB], d" || fail "kid must not see our group's folder"
[[ $(GROUP PATCH "/$GID" "{\"member_ids\":[$KID,$OWNER]}") == 200 ]] || fail "join the in-laws: $(cat "$WORK/group.json")"
curl -sf "${C[@]}" "$S/api/v1/libraries" | J "assert sorted(l['id'] for l in d)==sorted([1,$ILIB]), d" || fail "a member of both sees both"
DEST | J "assert ['Test Phone',1,'{year}'] in d, d" || fail "joining a second group must not move the owner's phone: $(DEST)"
# Without its group's folder, kid's phones fall back to the default, which is our group's now: backups pause.
[[ $(GROUP DELETE "/$GID" "") == 204 ]] || fail "delete the in-laws group"
mkdir -p "$WORK/kidphone5/DCIM"; python -c "import os,sys; open(sys.argv[1],'wb').write(os.urandom(150000))" "$WORK/kidphone5/DCIM/VID_20261108_100000.mp4"
"$BIN/cf-cli$EXE" --profile "$WORK/kidcli" backup "$WORK/kidphone5" 2>/dev/null | has "belongs to a group" || fail "kid's phone must not back up into another group's folder"
[[ ! -f "$WORK/lib/Media/2026/VID_20261108_100000.mp4" ]] || fail "kid's photo landed in our group's folder"
[[ $(GROUP DELETE "/$UGID" "") == 204 ]] || fail "delete our group"
curl -sf "${C[@]}" "$S/api/v1/libraries" | J "assert $ILIB in [l['id'] for l in d], d" || fail "without groups, admins see every folder again"
curl -sf "${K[@]}" "$S/api/v1/libraries" | J "assert sorted(l['id'] for l in d)==sorted([1,$ILIB]), d" || fail "kid's ticked folders count again"
DEST | J "assert ['Test Phone',1,'{year}'] in d and ['Kid Phone',1,'{year}'] in d, d" || fail "phones back to the default: $(DEST)"
"$BIN/cf-cli$EXE" --profile "$WORK/kidcli" backup "$WORK/kidphone5" 2>/dev/null | has "Uploaded 1," || fail "kid's paused backup should go through now"
pass "groups: only members see a group's folders (admins too); its phones back up there, never into another group's"

# Encrypted groups: the group's files are encrypted on the PC with a key that only its members'
# sign-ins (and the admin's recovery code) unlock; members see everything as usual. A restart locks
# it until a member shows up. Turning it off decrypts every file back to the original bytes.
SEALED() { python -c "import sys; sys.exit(0 if open(sys.argv[1],'rb').read(6)==b'CFENC1' else 1)" "$1"; }
ALL() { python -c "import os,sys; want=sys.argv[2]=='sealed'; bad=[os.path.join(d,f) for d,ds,fs in os.walk(sys.argv[1]) if '.cloudform' not in d for f in fs if (open(os.path.join(d,f),'rb').read(6)==b'CFENC1')!=want]; print('\n'.join(bad)); sys.exit(1 if bad else 0)" "$WORK/inlaws" "$1" >/dev/null; }
RESTART() {
  kill $SERVER 2>/dev/null || true; wait $SERVER 2>/dev/null || true
  "$BIN/cloudform$EXE" serve --data-dir "$WORK/data" --listen "127.0.0.1:$PORT" >>"$WORK/server.log" 2>&1 &
  SERVER=$!
  for _ in $(seq 1 30); do curl -sf "$S/health" >/dev/null && break; sleep 0.5; done
}
GSTATE() { curl -sf "${C[@]}" "$S/api/v1/admin/groups" | J "print(json.dumps([x for x in d if x['id']==$PGID][0]['crypt']))" | tr -d '\r'; }
PHOTO() { mkdir -p "$WORK/$1/DCIM"; python -c "import sys; open(sys.argv[2],'wb').write(open(sys.argv[1],'rb').read()+sys.argv[3].encode())" \
  "$WORK/phone/DCIM/Camera/IMG_20240101_100000.jpg" "$WORK/$1/DCIM/$2" "$1"; }
PHOTO privphone IMG_20261109_100000.jpg
[[ $(GROUP POST "" "{\"name\":\"Family\",\"member_ids\":[$KID],\"library_ids\":[$ILIB],\"backup_dir\":$(JPATH "$WORK/inlaws")}") == 200 ]] || fail "add the group: $(cat "$WORK/group.json")"
PGID=$(J "print(d['id'])" <"$WORK/group.json" | tr -d '\r')
"$BIN/cf-cli$EXE" --profile "$WORK/kidcli" backup "$WORK/privphone" 2>/dev/null | has "Uploaded 1," || fail "kid's backup before encryption"
P1=$(find "$WORK/inlaws" -name "IMG_20261109_100000.jpg" | head -1); [[ -n "$P1" ]] || fail "kid's photo should be in the group's folder"
SEALED "$P1" && fail "nothing is encrypted yet"
KIDS() { curl -sf "${K[@]}" "$S/api/v1/search?q=IMG_20261109_100000" | J "assert d['items'], d"; }
until_ok KIDS
curl -sf "${C[@]}" -X POST "$S/api/v1/admin/groups/$PGID/encrypt" -o "$WORK/code.json" || fail "turn on encryption"
CODE=$(J "print(d['recovery_code'])" <"$WORK/code.json" | tr -d '\r')
[[ ${#CODE} == 29 ]] || fail "recovery code: $CODE"
for _ in $(seq 1 60); do ALL sealed && break; sleep 0.5; done
ALL sealed || fail "every file in the group's folder should be encrypted"
GSTATE | J "assert d and d['unlocked'] and not d['decrypting'], d" || fail "encrypted and unlocked: $(GSTATE)"
# An encrypted group's folders stay writable, and a read-only folder can't join the group: either
# would leave files as they are while the group says "Encrypted". Nothing is left over here.
[[ $(curl -s -o "$WORK/lib.json" -w "%{http_code}" "${C[@]}" "${JSON[@]}" -X PATCH "$S/api/v1/admin/libraries/$ILIB" -d '{"writable":false}') == 400 ]] \
  || fail "an encrypted group's folder must not be made read-only: $(cat "$WORK/lib.json")"
mkdir -p "$WORK/scans"
RO=$(curl -sf "${C[@]}" "${JSON[@]}" -X POST "$S/api/v1/admin/libraries" -d "{\"name\":\"Scans\",\"path\":$(JPATH "$WORK/scans"),\"writable\":false}" | J "print(d['id'])" | tr -d '\r') \
  || fail "add a read-only library"
[[ $(GROUP PATCH "/$PGID" "{\"library_ids\":[$ILIB,$RO]}") == 400 ]] && grep -q 'read-only' "$WORK/group.json" \
  || fail "a read-only folder must not join an encrypted group: $(cat "$WORK/group.json")"
curl -sf "${C[@]}" -X DELETE "$S/api/v1/admin/libraries/$RO" >/dev/null || fail "remove the read-only library"
GSTATE | J "assert d and not d.get('left'), d" || fail "nothing should be left unencrypted: $(GSTATE)"
PREL=$(python -c "import os,sys; print(os.path.relpath(sys.argv[1], sys.argv[2]).replace(os.sep,'/'))" "$P1" "$WORK/inlaws")
PUID=$(curl -sf "${K[@]}" "$S/api/v1/folders?library_id=$ILIB&dir=${PREL%/*}" | J "print([i['uid'] for i in d['items'] if i['path']=='$PREL'][0])" | tr -d '\r') || fail "a member lists the folder"
curl -sf "${K[@]}" "$S/api/v1/media/$PUID/original" -o "$WORK/priv-orig.jpg" || fail "a member opens the original"
cmp -s "$WORK/priv-orig.jpg" "$WORK/privphone/DCIM/IMG_20261109_100000.jpg" || fail "the original should come back byte for byte"
[[ $(curl -s "${K[@]}" -H "Range: bytes=100-70000" -o "$WORK/range.bin" -w "%{http_code}" "$S/api/v1/media/$PUID/original") == 206 ]] || fail "range request"
python -c "import sys; sys.exit(0 if open(sys.argv[1],'rb').read()[100:70001]==open(sys.argv[2],'rb').read() else 1)" "$WORK/privphone/DCIM/IMG_20261109_100000.jpg" "$WORK/range.bin" \
  || fail "a range across chunks should decrypt exactly"
curl -s "${K[@]}" -D "$WORK/th.h" -o /dev/null "$S/api/v1/media/$PUID/thumb"
grep -qi "^content-type: image/" "$WORK/th.h" && ! grep -qi "^x-cloudform-locked" "$WORK/th.h" || fail "a member's thumbnail: $(cat "$WORK/th.h")"
TH=$(find "$WORK/data/cache/thumbs" -name "$PUID.*" | head -1); [[ -n "$TH" ]] && SEALED "$TH" || fail "the thumbnail on disk should be encrypted too"
# Members share encrypted photos by link like any others: decrypted for the link (locations still
# stripped unless allowed), in "Download all" too.
SHARE() { curl -sf "${K[@]}" "${JSON[@]}" -X POST "$S/api/v1/shares" -d "{\"target\":{\"type\":\"items\",\"uids\":[\"$PUID\"]},\"show_location\":$1}" | J "print(d['token'])" | tr -d '\r'; }
SHT=$(SHARE true) && [[ -n "$SHT" ]] || fail "share an encrypted photo by link"
SHT2=$(SHARE false) && [[ -n "$SHT2" ]] || fail "share it without its location"
# Only a link's owner changes it or reads it back: an admin outside the group can't get a member's
# link by editing it, nor its uploads log, but may still revoke it.
SID3=$(curl -sf "${K[@]}" "${JSON[@]}" -X POST "$S/api/v1/shares" -d "{\"target\":{\"type\":\"items\",\"uids\":[\"$PUID\"]},\"password\":\"kid secret\"}" | J "print(d['id'])" | tr -d '\r')
[[ -n "$SID3" ]] || fail "a member's password-protected link"
[[ $(curl -s -o "$WORK/patch.json" -w "%{http_code}" "${C[@]}" "${JSON[@]}" -X PATCH "$S/api/v1/shares/$SID3" -d '{"password":""}') == 404 ]] \
  && ! grep -q '"token"' "$WORK/patch.json" || fail "an admin edited or read back a member's link: $(cat "$WORK/patch.json")"
[[ $(curl -s -o /dev/null -w "%{http_code}" "${C[@]}" "$S/api/v1/shares/$SID3/uploads") == 404 ]] || fail "an admin read a member's link log"
curl -sf "${K[@]}" "${JSON[@]}" -X PATCH "$S/api/v1/shares/$SID3" -d '{"title":"Mine"}' | J "assert d['title']=='Mine' and d['token'], d" \
  || fail "a link's owner edits it"
[[ $(curl -s -o /dev/null -w "%{http_code}" "${C[@]}" -X DELETE "$S/api/v1/shares/$SID3") == 204 ]] || fail "an admin may still revoke any link"
for t in "$SHT" "$SHT2"; do
  curl -sf "$S/s/$t/o/$PUID?download=1" -o "$WORK/shared.jpg" || fail "open the shared original"
  cmp -s "$WORK/shared.jpg" "$WORK/privphone/DCIM/IMG_20261109_100000.jpg" || fail "a link serves the decrypted original"
done
curl -sf "$S/s/$SHT2/zip" -o "$WORK/shared.zip" || fail "download all"
python -c "import zipfile,sys; z=zipfile.ZipFile(sys.argv[1]); n=z.namelist(); assert len(n)==1 and z.read(n[0])==open(sys.argv[2],'rb').read(), n" "$WORK/shared.zip" "$WORK/privphone/DCIM/IMG_20261109_100000.jpg" \
  || fail "download all should hold the decrypted photo"
curl -s -D "$WORK/sth.h" -o /dev/null "$S/s/$SHT/t/$PUID"
grep -qi "^content-type: image/" "$WORK/sth.h" && ! grep -qi "^x-cloudform-locked" "$WORK/sth.h" || fail "the link's thumbnail: $(cat "$WORK/sth.h")"
PHOTO privphone2 IMG_20261110_100000.jpg
"$BIN/cf-cli$EXE" --profile "$WORK/kidcli" backup "$WORK/privphone2" 2>/dev/null | has "Uploaded 1," || fail "kid's backup into the encrypted group"
P2=$(find "$WORK/inlaws" -name "IMG_20261110_100000.jpg" | head -1); [[ -n "$P2" ]] && SEALED "$P2" || fail "new backups should land encrypted"
"$BIN/cf-cli$EXE" --profile "$WORK/kidcli" backup "$WORK/privphone2" 2>/dev/null | has "0 new or changed" || fail "and count as backed up"
# Dragging a file out in Explorer doesn't open it: CloudForm decrypts only inside the group's folder.
cp "$P1" "$WORK/lib/Media/dragged.jpg"
for _ in $(seq 1 20); do DUID=$(curl -sf "${C[@]}" "$S/api/v1/folders?library_id=1&dir=" | J "print(([i['uid'] for i in d['items'] if i['path']=='dragged.jpg']+[''])[0])" | tr -d '\r'); [[ -n "$DUID" ]] && break; sleep 0.5; done
[[ -n "$DUID" ]] || fail "the dragged file should be indexed"
curl -s "${C[@]}" "$S/api/v1/media/$DUID/original" -o "$WORK/dragged.bin"; SEALED "$WORK/dragged.bin" || fail "a file dragged out of the group's folder must stay encrypted"
rm -f "$WORK/lib/Media/dragged.jpg"
[[ $(GROUP DELETE "/$PGID" "") == 400 ]] || fail "an encrypted group can't be deleted"
[[ $(GROUP PATCH "/$PGID" '{"library_ids":[]}') == 400 ]] || fail "an encrypted folder can't leave its group"
[[ $(curl -s -o /dev/null -w "%{http_code}" "${C[@]}" -X DELETE "$S/api/v1/admin/libraries/$ILIB") == 400 ]] || fail "an encrypted library can't be removed"
# A restart locks it. The recovery code unlocks it (and the group is told); so does a member's phone.
RESTART
GSTATE | J "assert d and not d['unlocked'], d" || fail "after a restart the group starts locked: $(GSTATE)"
curl -sf "$S/s/$SHT" | has "can't be shown right now" || fail "a locked group's link should say its photos can't be shown yet"
[[ $(curl -s -o /dev/null -w "%{http_code}" "$S/s/$SHT/o/$PUID") == 503 ]] || fail "a locked group's original waits"
curl -s -D "$WORK/lth.h" -o /dev/null "$S/s/$SHT/t/$PUID"; grep -qi "^x-cloudform-locked" "$WORK/lth.h" || fail "a locked thumbnail shows the padlock"
[[ $(curl -s -o "$WORK/out.json" -w "%{http_code}" "${C[@]}" "${JSON[@]}" -X POST "$S/api/v1/admin/groups/$PGID/unlock" -d '{"code":"AAAAA-BBBBB-CCCCC-DDDDD-EEEEE"}') == 400 ]] \
  || fail "a wrong recovery code must not unlock"
[[ $(curl -s -o "$WORK/out.json" -w "%{http_code}" "${C[@]}" "${JSON[@]}" -X POST "$S/api/v1/admin/groups/$PGID/unlock" -d "{\"code\":\"${CODE,,}\"}") == 204 ]] \
  || fail "unlock with the recovery code: $(cat "$WORK/out.json")"
GSTATE | J "assert d['unlocked'], d" || fail "unlocked by the recovery code"
curl -sf "$S/s/$SHT/o/$PUID" -o "$WORK/shared.jpg" && cmp -s "$WORK/shared.jpg" "$WORK/privphone/DCIM/IMG_20261109_100000.jpg" || fail "the link works again once unlocked"
curl -sf "${K[@]}" "$S/api/v1/alerts" | J "assert any('recovery code' in a['title'] for a in d), [a['title'] for a in d]" || fail "members are told the recovery code was used"
RESTART
PHOTO privphone3 IMG_20261111_100000.jpg
"$BIN/cf-cli$EXE" --profile "$WORK/kidcli" backup "$WORK/privphone3" 2>/dev/null | has "Uploaded 1," || fail "kid's phone should unlock the group by itself"
P3=$(find "$WORK/inlaws" -name "IMG_20261111_100000.jpg" | head -1); [[ -n "$P3" ]] && SEALED "$P3" || fail "and its backup lands encrypted"
GSTATE | J "assert d['unlocked'] and d['waiting']==[], d" || fail "a member's phone unlocks the group (and every member has a way in)"
# A member allowed to edit turns an encrypted photo: opened, turned and sealed again whole; it stays
# encrypted, keeps its date, opens turned, and counts as the photo the phone sent.
curl -sf "${C[@]}" "${JSON[@]}" -X PATCH "$S/api/v1/admin/users/$KID" -d '{"can_edit_photos":true}' >/dev/null || fail "let kid edit photos"
PHOTO privphone4 IMG_20261112_100000.jpg
"$BIN/cf-cli$EXE" --profile "$WORK/kidcli" backup "$WORK/privphone4" 2>/dev/null | has "Uploaded 1," || fail "kid's backup of a photo to turn"
P4=$(find "$WORK/inlaws" -name "IMG_20261112_100000.jpg" | head -1); [[ -n "$P4" ]] && SEALED "$P4" || fail "the photo to turn lands encrypted"
P4REL=$(python -c "import os,sys; print(os.path.relpath(sys.argv[1], sys.argv[2]).replace(os.sep,'/'))" "$P4" "$WORK/inlaws" | tr -d '\r')
P4UID=""
for _ in $(seq 1 20); do
  P4UID=$(curl -sf "${K[@]}" "$S/api/v1/folders?library_id=$ILIB&dir=${P4REL%/*}" | J "print(([i['uid'] for i in d['items'] if i['path']=='$P4REL']+[''])[0])" | tr -d '\r')
  [[ -n "$P4UID" ]] && break; sleep 0.5
done
MT4=$(python -c "import os,sys; print(os.stat(sys.argv[1]).st_mtime_ns)" "$P4" | tr -d '\r')
curl -sf "${K[@]}" "${JSON[@]}" -X POST "$S/api/v1/items/$P4UID/rotate" -d '{"degrees":90,"op":"e2e-turn-sealed"}' >/dev/null || fail "a member turns an encrypted photo"
SEALED "$P4" || fail "a turned encrypted photo stays encrypted"
curl -sf "${K[@]}" "$S/api/v1/media/$P4UID/original?v=2" -o "$WORK/turned-sealed.jpg" || fail "open the turned encrypted photo"
[[ $(python -c "import sys; from PIL import Image; print(Image.open(sys.argv[1]).getexif().get(0x0112, 1))" "$WORK/turned-sealed.jpg" | tr -d '\r') == 6 ]] \
  || fail "the encrypted photo opens turned"
python -c "import os,sys; m=os.stat(sys.argv[1]).st_mtime_ns; t=int(sys.argv[2]); assert m//10**9==t//10**9 and m!=t, (m,t)" "$P4" "$MT4" || fail "a turned encrypted photo keeps its date"
"$BIN/cf-cli$EXE" --profile "$WORK/kidcli" verify "$WORK/privphone4/DCIM/IMG_20261112_100000.jpg" | has "safe to delete" \
  || fail "Free up space counts the turned encrypted photo as the one the phone sent"
# Turning it off decrypts every file back to exactly what the phone sent.
[[ $(curl -s -o /dev/null -w "%{http_code}" "${C[@]}" -X POST "$S/api/v1/admin/groups/$PGID/decrypt") == 202 ]] || fail "turn off encryption"
for _ in $(seq 1 60); do ALL plain && break; sleep 0.5; done
ALL plain || fail "every file should be decrypted"
for _ in $(seq 1 20); do [[ $(GSTATE) == null ]] && break; sleep 0.5; done
[[ $(GSTATE) == null ]] || fail "the group should be plain again: $(GSTATE)"
for n in privphone/DCIM/IMG_20261109_100000.jpg:"$P1" privphone2/DCIM/IMG_20261110_100000.jpg:"$P2" privphone3/DCIM/IMG_20261111_100000.jpg:"$P3"; do
  cmp -s "$WORK/${n%%:*}" "${n#*:}" || fail "${n#*:} should be back to the phone's bytes"
done
curl -sf "${K[@]}" "$S/api/v1/alerts" | J "assert any('encryption turned off' in a['title'] for a in d), [a['title'] for a in d]" || fail "members are told encryption was turned off"
[[ $(GROUP DELETE "/$PGID" "") == 204 ]] || fail "delete the group"
pass "encrypted groups: files and thumbnails encrypted on the PC, members see and share them as usual, locked after a restart until a member or the recovery code; decrypted byte for byte"

# HTTPS handled by CloudForm instead of a reverse proxy. A certificate placed in the ACME cache
# stands in for Let's Encrypt (the directory points at a closed local port, so nothing leaves this
# PC); a second name with no certificate shows the failure path.
HTTPS_PORT=$((PORT + 2)); DOMAIN=photos.example.com; ACME="http://127.0.0.1:9/directory"
mkdir -p "$WORK/data/acme"
W() { if command -v cygpath >/dev/null; then cygpath -w "$1"; else echo "$1"; fi; }   # native path for openssl
MSYS_NO_PATHCONV=1 openssl req -x509 -newkey ec -pkeyopt ec_paramgen_curve:P-256 -nodes -days 90 -subj "/CN=$DOMAIN" \
  -addext "subjectAltName=DNS:$DOMAIN" -keyout "$(W "$WORK/tls.key")" -out "$(W "$WORK/tls.crt")" 2>/dev/null || fail "openssl"
CACHE=$(python -c "import hashlib,base64,sys; print('cached_cert_'+base64.urlsafe_b64encode(hashlib.sha256(sys.argv[1].encode()+b'\0'+sys.argv[2].encode()).digest()).decode().rstrip('='))" "$DOMAIN" "$ACME")
cat "$WORK/tls.key" "$WORK/tls.crt" >"$WORK/data/acme/$CACHE"
https_settings() {
  curl -sf "${C[@]}" "$S/api/v1/admin/settings" | J "d['https']={'provider':'$1','domain':'$2','email':'','port':$HTTPS_PORT,'acme_directory':'$ACME'}; print(json.dumps(d))" >"$WORK/settings.json"
  curl -sf "${C[@]}" "${JSON[@]}" -X PUT "$S/api/v1/admin/settings" --data @"$WORK/settings.json" >/dev/null || fail "save https settings"
}
https_settings cloudform "$DOMAIN"
TLS=(-sk --resolve "$DOMAIN:$HTTPS_PORT:127.0.0.1")
for _ in $(seq 1 40); do curl "${TLS[@]}" -o /dev/null "https://$DOMAIN:$HTTPS_PORT/health" && break; sleep 0.25; done
[[ $(curl "${TLS[@]}" -o /dev/null -w "%{http_code}" "https://$DOMAIN:$HTTPS_PORT/health") == 200 ]] || fail "HTTPS listener"
MT=$(curl "${TLS[@]}" -H "x-cloudform: 1" "${JSON[@]}" -X POST "https://$DOMAIN:$HTTPS_PORT/api/v1/auth/login" -d '{"username":"owner","password":"correct horse battery"}' | J "print(d['mfa_token'])" | tr -d '\r')
next_code
curl "${TLS[@]}" -D "$WORK/tls-headers.txt" -o /dev/null -H "x-cloudform: 1" "${JSON[@]}" -X POST "https://$DOMAIN:$HTTPS_PORT/api/v1/auth/mfa" -d "{\"mfa_token\":\"$MT\",\"method\":\"totp\",\"code\":\"$CODE\"}"
grep -qi "^set-cookie:.*; Secure" "$WORK/tls-headers.txt" || fail "session cookie over HTTPS must be Secure"
curl -sf "${C[@]}" "$S/api/v1/admin/health" | J "c=[c for c in d['checks'] if c['id']=='https'][0]; assert c['level']=='ok' and 'Serving' in c['detail'], c" || fail "health: https"
pass "HTTPS by CloudForm: serves the cached certificate, Secure cookies, health"
https_settings cloudform "nocert.example.com"
for _ in $(seq 1 40); do curl -sf "${C[@]}" "$S/api/v1/admin/health" | J "assert [c for c in d['checks'] if c['id']=='https'][0]['level']=='error'" 2>/dev/null && break; sleep 0.25; done
curl -sf "${C[@]}" "$S/api/v1/admin/health" | J "c=[c for c in d['checks'] if c['id']=='https'][0]; assert c['level']=='error' and 'listen' not in c['detail'], c" || fail "certificate failure not reported (or the listener didn't restart)"
curl -sf "${C[@]}" "$S/api/v1/alerts" | J "assert any(a['title']=='HTTPS certificate' for a in d), d" || fail "no certificate alert"
https_settings reverse_proxy "$DOMAIN"
STOPPED() { [[ $(curl "${TLS[@]}" -o /dev/null -w "%{http_code}" "https://$DOMAIN:$HTTPS_PORT/health") == 000 ]] &&
  curl -sf "${C[@]}" "$S/api/v1/alerts" | J "assert not any(a['title']=='HTTPS certificate' for a in d), d"; }
until_ok STOPPED
[[ $(curl "${TLS[@]}" -o /dev/null -w "%{http_code}" "https://$DOMAIN:$HTTPS_PORT/health") == 000 ]] || fail "CloudForm's HTTPS should stop when the proxy handles it"
curl -sf "${C[@]}" "$S/api/v1/alerts" | J "assert not any(a['title']=='HTTPS certificate' for a in d), d" || fail "certificate alert should clear"
pass "HTTPS by CloudForm: failures alert; switching back to the reverse proxy stops it"

# Data safety: a nearly full disk and an unplugged drive pause backups with a clear reason; nothing
# goes anywhere else, the gallery isn't emptied, and backups resume once it's fixed.
newfile() { mkdir -p "$(dirname "$1")"; python -c "import os,sys; open(sys.argv[1],'wb').write(os.urandom(150000))" "$1"; }
set_backup() { curl -sf "${C[@]}" "$S/api/v1/admin/settings" | J "d['backup'].update($1); print(json.dumps(d))" >"$WORK/settings.json"
  curl -sf "${C[@]}" "${JSON[@]}" -X PUT "$S/api/v1/admin/settings" --data @"$WORK/settings.json" >/dev/null || fail "save backup settings"; }
newfile "$WORK/full/DCIM/IMG_20261120_080000.jpg"
set_backup "{'free_space_floor_gb': 100000000}"
OUT=$("$BIN/cf-cli$EXE" --profile "$WORK/cli" backup "$WORK/full" 2>/dev/null || true)
echo "$OUT" | grep -q "Uploaded 0," && echo "$OUT" | grep -qi "stopped: .*nearly full" || fail "a full disk must pause backups: $OUT"
curl -sf "${C[@]}" "$S/api/v1/admin/health" | J "assert any(c['id'].startswith('library:') and c['level']=='error' and 'paused' in c['detail'] for c in d['checks']), d" || fail "health: disk full"
set_backup "{'free_space_floor_gb': 20}"
"$BIN/cf-cli$EXE" --profile "$WORK/cli" backup "$WORK/full" 2>/dev/null | has "Uploaded 1," || fail "backups resume after space is freed"
pass "disk nearly full: backups pause with the reason, then resume"

# An external drive as a second library. CloudForm knows its drive by the marker it wrote there
# (.cloudform\library.json); taking the marker away looks exactly like the drive being gone (or a
# different drive at that path).
mkdir -p "$WORK/xdrive/Photos"
XPATH=$(python -c "import os,sys; print(os.path.abspath(sys.argv[1]).replace('\\\\','/'))" "$WORK/xdrive/Photos")
MARKER="$WORK/xdrive/Photos/.cloudform/library.json"
unplug() { mv "$MARKER" "$WORK/library.json.away"; }
plug() { mv "$WORK/library.json.away" "$MARKER"; }
XLIB=$(curl -sf "${C[@]}" "${JSON[@]}" -X POST "$S/api/v1/admin/libraries" -d "{\"name\":\"USB\",\"path\":\"$XPATH\",\"writable\":true}" | J "print(d['id'])" | tr -d '\r')
PHONE=$(curl -sf "${C[@]}" "$S/api/v1/devices" | J "print([x['id'] for x in d if x['name']=='Test Phone'][0])" | tr -d '\r')
dest() { curl -sf "${C[@]}" "${JSON[@]}" -X PATCH "$S/api/v1/devices/$PHONE" -d "{\"dest_library_id\":$1}" >/dev/null || fail "set backup folder"; }
dest "$XLIB"
newfile "$WORK/usb1/DCIM/IMG_20261121_090000.jpg"
"$BIN/cf-cli$EXE" --profile "$WORK/cli" backup "$WORK/usb1" 2>/dev/null | has "Uploaded 1," || fail "backup to the external drive"
[[ -f "$WORK/xdrive/Photos/2026/IMG_20261121_090000.jpg" ]] || fail "file should be on the external drive"
until_ok FINDS IMG_20261121_090000
BEFORE=$(COUNT)
unplug
newfile "$WORK/usb2/DCIM/IMG_20261122_090000.jpg"
OUT=$("$BIN/cf-cli$EXE" --profile "$WORK/cli" backup "$WORK/usb2" 2>/dev/null || true)
echo "$OUT" | grep -q "Uploaded 0," && echo "$OUT" | grep -qi "stopped: .*isn't connected" || fail "an unplugged drive must pause backups: $OUT"
[[ -z $(find "$WORK/lib" -name "IMG_20261122_090000.jpg") ]] || fail "nothing may be written anywhere else"
curl -sf "${C[@]}" "$S/api/v1/admin/health" | J "assert any(c['id']=='library:$XLIB' and c['level']=='error' for c in d['checks']), d" || fail "health: drive missing"
curl -sf "${C[@]}" -X POST "$S/api/v1/admin/libraries/$XLIB/rescan" >/dev/null || true
sleep 2
AFTER=$(COUNT)
[[ "$AFTER" == "$BEFORE" ]] || fail "an unplugged drive must not empty the gallery ($BEFORE -> $AFTER)"
plug
"$BIN/cf-cli$EXE" --profile "$WORK/cli" backup "$WORK/usb2" 2>/dev/null | has "Uploaded 1," || fail "backups resume when the drive is back"
[[ -f "$WORK/xdrive/Photos/2026/IMG_20261122_090000.jpg" ]] || fail "file should land on the drive once it's back"
dest 1
pass "unplugged drive: backups pause, nothing written elsewhere, gallery kept, resumes when back"

# The cache folder is a setting: it applies after a restart, and the cache rebuilds there.
NEWCACHE=$(python -c "import os,sys; print(os.path.abspath(sys.argv[1]).replace('\\\\','/'))" "$WORK/cache2")
curl -sf "${C[@]}" "$S/api/v1/admin/settings" | J "d['thumbs']['cache_dir']='$NEWCACHE'; print(json.dumps(d))" >"$WORK/settings.json"
curl -sf "${C[@]}" "${JSON[@]}" -X PUT "$S/api/v1/admin/settings" --data @"$WORK/settings.json" >/dev/null || fail "save cache folder"
[[ $(curl -s -o /dev/null -w "%{http_code}" "${C[@]}" -X POST "$S/api/v1/admin/restart") == 409 ]] || fail "restart outside the service must say so"
kill $SERVER 2>/dev/null || true; wait $SERVER 2>/dev/null || true
"$BIN/cloudform$EXE" serve --data-dir "$WORK/data" --listen "127.0.0.1:$PORT" >>"$WORK/server.log" 2>&1 &
SERVER=$!
for _ in $(seq 1 40); do curl -sf "$S/health" >/dev/null && break; sleep 0.25; done
REBUILT() { (( $(COUNT) >= 15 )); }
until_ok REBUILT
[[ -f "$WORK/cache2/metadata.db" ]] || fail "the cache should be in the new folder"
N=$(COUNT)
(( N >= 15 )) || fail "timeline after moving the cache: $N"
pass "cache folder setting: rebuilt in the new folder after a restart ($N items)"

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
# Ends the server the moment it holds part of the file, as a crash would. All in one small program:
# the rest of the file is there within a second, and a plain `kill` would let the server finish it.
MB=$(python - "$WORK/lib/Media/.cloudform/tmp" "$(cat /proc/$SERVER/winpid 2>/dev/null || echo $SERVER)" <<'PY' | tr -d '\r'
import os, signal, sys, time
end = time.time() + 60
while time.time() < end:
    for f in os.scandir(sys.argv[1]):
        if f.name.endswith(".mp4") and os.stat(f.path).st_size > 16 << 20:
            os.kill(int(sys.argv[2]), getattr(signal, "SIGKILL", signal.SIGTERM))  # on Windows: at once
            time.sleep(0.5)
            print(os.stat(f.path).st_size >> 20)
            sys.exit()
    time.sleep(0.002)
sys.exit(1)
PY
) || fail "upload never started"
wait $SERVER 2>/dev/null || true; wait $CLI 2>/dev/null || true
echo "      server killed with ${MB} MB of 400 received"
"$BIN/cloudform$EXE" serve --data-dir "$WORK/data" --listen "127.0.0.1:$PORT" >>"$WORK/server.log" 2>&1 &
SERVER=$!
for _ in $(seq 1 30); do curl -sf "$S/health" >/dev/null && break; sleep 0.5; done
OUT=$("$BIN/cf-cli$EXE" --profile "$WORK/cli" backup "$WORK/big2" 2>/dev/null)
echo "$OUT" | grep -q "Uploaded 1," || fail "resume after server kill: $OUT"
[[ $(sha "$WORK/big2/DCIM/VID_20261002_101010.mp4") == $(sha "$WORK/lib/Media/2026/VID_20261002_101010.mp4") ]] || fail "file differs after server crash"
[[ -z $(find "$WORK/lib/Media/2026" -name "*.part" -o -name "*(2)*" | head -1) ]] || fail "stray partial or duplicate files"
pass "server killed mid-upload: resumed after restart, file identical, no duplicates"
# A photo with no date of its own (no camera date, none in its name) keeps its file's date on the
# PC, so it lands in that year and the timeline shows it on that day, not the day it came.
mkdir -p "$WORK/undated/DCIM"
python -c "import sys; open(sys.argv[2],'wb').write(open(sys.argv[1],'rb').read()+b'undated')"   "$WORK/phone/DCIM/Camera/IMG_20240422_130300.jpg" "$WORK/undated/DCIM/holiday.jpg"
touch -d '2019-06-15 12:00:00' "$WORK/undated/DCIM/holiday.jpg"
OUT=$("$BIN/cf-cli$EXE" --profile "$WORK/cli" backup "$WORK/undated" 2>/dev/null)
echo "$OUT" | grep -q "Uploaded 1," || fail "undated photo backup: $OUT"
UNDATED="$WORK/lib/Media/2019/holiday.jpg"
[[ -f "$UNDATED" ]] || fail "a photo with no date of its own goes to its file's year"
mt() { python -c "import os,sys; print(int(os.stat(sys.argv[1]).st_mtime))" "$1" | tr -d '\r'; }
[[ $(mt "$UNDATED") == $(mt "$WORK/undated/DCIM/holiday.jpg") ]] || fail "the copy on the PC keeps the file's own date"
in_june_2019() { curl -sf "${C[@]}" "$S/api/v1/timeline/buckets" | J "print(sum(b['count'] for b in d['buckets'] if b['key']=='2019-06'))" | tr -d '\r'; }
for _ in $(seq 1 20); do [[ $(in_june_2019) == 1 ]] && break; sleep 0.5; done
[[ $(in_june_2019) == 1 ]] || fail "the timeline shows a photo with no date of its own on its file's day"
pass "a photo with no date of its own keeps its file's date: its year's folder, that day on the timeline"
# One backed up before that kept the time it arrived; the server gives it the phone's date back.
touch "$UNDATED"
# The Trash can't hide a file: a slot no record knows (a crash between moving and recording) is
# listed again when the server starts, for admins, and restores to the library's top folder.
kill $SERVER 2>/dev/null || true; wait $SERVER 2>/dev/null || true
ORPHAN="$WORK/lib/Media/.cloudform/trash/0e2e0e2e0e2e0e2e"
mkdir -p "$ORPHAN" && printf 'orphan' >"$ORPHAN/orphan-e2e.txt" && touch -d '20 minutes ago' "$ORPHAN"
"$BIN/cloudform$EXE" serve --data-dir "$WORK/data" --listen "127.0.0.1:$PORT" >>"$WORK/server.log" 2>&1 &
SERVER=$!
for _ in $(seq 1 30); do curl -sf "$S/health" >/dev/null && break; sleep 0.5; done
OT=""
for _ in $(seq 1 20); do
  OT=$(curl -sf "${C[@]}" "$S/api/v1/trash" | J "print(([t['id'] for t in d if t['original_path']=='orphan-e2e.txt']+[''])[0])" | tr -d '\r')
  [[ -n "$OT" ]] && break; sleep 0.5
done
[[ -n "$OT" ]] || fail "a file in the Trash folder with no record must be listed again after a restart"
[[ $(curl -s -o /dev/null -w "%{http_code}" "${C[@]}" -X POST "$S/api/v1/trash/$OT/restore") == 204 ]] || fail "restore the file found in the Trash"
[[ $(cat "$WORK/lib/Media/orphan-e2e.txt" 2>/dev/null) == orphan ]] || fail "a found file restores to the library's top folder"
pass "the Trash can't hide a file: found again when the server starts, restored to the top folder"
for _ in $(seq 1 20); do [[ $(mt "$UNDATED") == $(mt "$WORK/undated/DCIM/holiday.jpg") ]] && break; sleep 0.5; done
[[ $(mt "$UNDATED") == $(mt "$WORK/undated/DCIM/holiday.jpg") ]] || fail "an undated photo backed up with its arrival time gets the phone's date back at start"
for _ in $(seq 1 20); do [[ $(in_june_2019) == 1 ]] && break; sleep 0.5; done
[[ $(in_june_2019) == 1 ]] || fail "the timeline moves a repaired photo back to its own day"
pass "photos backed up with their arrival time get the phone's date back when the server starts"
# Turning photos the right way up: admins, and accounts an admin lets, on anything they see. Nothing
# is re-encoded; the file keeps its id, its dates (to the second) and its place in backups, Free up
# space and the self-check.
item_of() { curl -sf "${C[@]}" "$S/api/v1/folders?library_id=1&dir=$(dirname "$1")" | J "print(json.dumps([i for i in d['items'] if i['path']=='$1'][0]))"; }
orientation() { python -c "import sys; from PIL import Image; print(Image.open(sys.argv[1]).getexif().get(0x0112, 1))" "$1" | tr -d '\r'; }
ROT=2025/IMG_20251223_170700.jpg   # no EXIF at all: it gets some
RPATH="$WORK/lib/Media/$ROT"
read -r RUID W0 H0 TV0 < <(item_of "$ROT" | J "print(d['uid'], d['width'], d['height'], d['thumb_v'])" | tr -d '\r')
MT0=$(python -c "import os,sys; print(os.stat(sys.argv[1]).st_mtime_ns)" "$RPATH" | tr -d '\r')
curl -sf "${C[@]}" "${JSON[@]}" -X PATCH "$S/api/v1/admin/users/$KID" -d '{"can_edit_photos":false}' | J "assert not d['user']['can_edit_photos'], d" || fail "stop kid editing photos"
[[ $(curl -s -o /dev/null -w "%{http_code}" "${K[@]}" "${JSON[@]}" -X POST "$S/api/v1/items/$RUID/rotate" -d '{"degrees":90}') == 403 ]] \
  || fail "an account without Can edit photos turned a photo"
R=$(curl -sf "${C[@]}" "${JSON[@]}" -X POST "$S/api/v1/items/$RUID/rotate" -d '{"degrees":90,"op":"e2e-turn-1"}') || fail "turn a photo"
echo "$R" | J "assert d['uid']=='$RUID' and (d['width'],d['height'])==($H0,$W0) and d['thumb_v']!=$TV0, d" || fail "a turned photo's shape and version: $R"
R=$(curl -sf "${C[@]}" "${JSON[@]}" -X POST "$S/api/v1/items/$RUID/rotate" -d '{"degrees":90,"op":"e2e-turn-1"}')
echo "$R" | J "assert (d['width'],d['height'])==($H0,$W0), d" || fail "the same turn sent again turned it twice: $R"
[[ $(orientation "$RPATH") == 6 ]] || fail "the turned file says it's turned right"
python -c "import os,sys; m=os.stat(sys.argv[1]).st_mtime_ns; t=int(sys.argv[2]); assert m//10**9==t//10**9 and m!=t, (m,t)" "$RPATH" "$MT0" \
  || fail "the turned file keeps its date to the second (its millisecond moves, for backup programs)"
TV1=$(echo "$R" | J "print(d['thumb_v'])" | tr -d '\r')
[[ $(curl -s -o /dev/null -w "%{http_code}" "${C[@]}" "$S/api/v1/media/$RUID/thumb?v=$TV1") == 200 ]] || fail "the turned photo's thumbnail"
[[ $(curl -s -o /dev/null -w "%{http_code}" "${C[@]}" "$S/api/v1/media/$RUID/preview?size=1080&v=$TV1") == 200 ]] || fail "the turned photo's preview"
R=$(curl -sf "${C[@]}" -X POST "$S/api/v1/admin/self-check")
echo "$R" | J "assert not any('IMG_20251223_170700' in x for x in d['damaged']), d" || fail "the self-check calls a turned photo damaged: $R"
"$BIN/cf-cli$EXE" --profile "$WORK/cli" verify "$WORK/phone/DCIM/Camera/IMG_20251223_170700.jpg" | has "safe to delete" \
  || fail "Free up space must count the turned photo as the one the phone sent"
mkdir -p "$WORK/kidphone2/DCIM"; cp "$WORK/phone/DCIM/Camera/IMG_20251223_170700.jpg" "$WORK/kidphone2/DCIM/"
OUT=$("$BIN/cf-cli$EXE" --profile "$WORK/kidcli" backup "$WORK/kidphone2" 2>/dev/null)
echo "$OUT" | grep -q "Uploaded 0, already there 1," || fail "another phone's copy of a turned photo must match it, not land beside it: $OUT"
pass "turning a photo: in place, its date kept, counted as the same photo by backups, Free up space and the self-check"
curl -sf "${C[@]}" "${JSON[@]}" -X PATCH "$S/api/v1/admin/users/$KID" -d '{"can_edit_photos":true}' | J "assert d['user']['can_edit_photos'], d" || fail "let kid edit photos"
R=$(curl -sf "${K[@]}" "${JSON[@]}" -X POST "$S/api/v1/items/$RUID/rotate" -d '{"degrees":-90,"op":"e2e-turn-2"}') || fail "kid turns the owner's photo back"
echo "$R" | J "assert (d['width'],d['height'])==($W0,$H0), d" || fail "turned back: $R"
[[ $(orientation "$RPATH") == 1 ]] || fail "turned back upright"
ROT2=2024/IMG_20250902_140400.jpg   # EXIF with a date but no Orientation: it gets one, the date stays
RUID2=$(item_of "$ROT2" | J "print(d['uid'])" | tr -d '\r')
curl -sf "${K[@]}" "${JSON[@]}" -X POST "$S/api/v1/items/$RUID2/rotate" -d '{"degrees":180,"op":"e2e-turn-3"}' >/dev/null || fail "turn a photo upside down"
python -c "import sys; from PIL import Image; e=Image.open(sys.argv[1]).getexif(); assert e.get(0x0112)==3 and e.get_ifd(0x8769).get(0x9003)=='2024:09:02 12:00:00', dict(e)" "$WORK/lib/Media/$ROT2" \
  || fail "a photo's EXIF keeps its date when it's turned"
VPATH=$(curl -sf "${C[@]}" "$S/api/v1/items/$V" | J "print(d['item']['path'])" | tr -d '\r')
R=$(curl -sf "${K[@]}" "${JSON[@]}" -X POST "$S/api/v1/items/$V/rotate" -d '{"degrees":90,"op":"e2e-turn-4"}') || fail "turn a video"
echo "$R" | J "assert d['width'] < d['height'], d" || fail "a turned video's shape: $R"
[[ $(ffprobe -v error -select_streams v:0 -show_entries stream_side_data=rotation -of csv=p=0 "$WORK/lib/Media/$VPATH" | tr -d '\r') == -90 ]] \
  || fail "the video's track turned a quarter clockwise"
python -c "from PIL import Image; import sys; Image.new('RGB',(40,30),'red').save(sys.argv[1])" "$WORK/lib/Media/2026/flag.png"
PUID=""
for _ in $(seq 1 20); do
  PUID=$(curl -sf "${C[@]}" "$S/api/v1/folders?library_id=1&dir=2026" | J "print(([i['uid'] for i in d['items'] if i['path']=='2026/flag.png']+[''])[0])" | tr -d '\r')
  [[ -n "$PUID" ]] && break; sleep 0.5
done
[[ $(curl -s -o "$WORK/out.json" -w "%{http_code}" "${K[@]}" "${JSON[@]}" -X POST "$S/api/v1/items/$PUID/rotate" -d '{"degrees":90}') == 422 ]] && grep -q unsupported "$WORK/out.json" \
  || fail "a PNG can't be turned without re-encoding it, and says so: $(cat "$WORK/out.json")"
pass "turning: accounts an admin lets, EXIF kept, videos' tracks, and kinds that would need re-encoding refused"
echo "All e2e checks passed."
