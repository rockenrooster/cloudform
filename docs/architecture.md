# Cloudform architecture

One Rust service on a Windows PC serves phones (Android app), browsers (web app) and share links.
The library is plain NTFS folders; Cloudform keeps only a rebuildable cache and a small state database.

## Repository

| Path | What |
| --- | --- |
| `crates/cf-proto` | API types shared by server, phone core and CLI (`docs/api.md` has the routes) |
| `crates/cf-server` | `cloudform.exe`: API, ingest, scanner, auth, sharing, updates, Windows service; `cloudform-tray.exe`: tray icon (Win32, GUI subsystem: no console) |
| `crates/cf-media` | Media pipeline used inside the isolated worker process: decode, resize, encode, thumbhash, metadata, GPS stripping |
| `crates/cf-core` | Phone engine: API client, BLAKE3 hashing, resumable uploads, local listing copy (rusqlite) |
| `crates/cf-ffi` | UniFFI bindings over cf-core for Android |
| `crates/cf-cli` | Test client (pair, backup a folder), release signing |
| `web/` | SvelteKit static web app, embedded in `cloudform.exe` |
| `android/` | Kotlin + Jetpack Compose app |
| `design/` | Design tokens → `web/src/lib/styles/tokens.css` and the Compose `Tokens.kt` |
| `installer/` | `Cloudform.iss` (Inno Setup 6) → `Cloudform-Setup.exe`; `make-icon.py` draws `cloudform.ico` |

SQLite is rusqlite everywhere (server and phone) so the workspace links one SQLite.

## Data on the PC

```
<data dir>                       default C:\ProgramData\Cloudform
  state\cloudform.db             accounts, devices, ledger, albums, links, settings (snapshotted nightly)
  cache\metadata.db              disposable index of every media file (delete → rescan rebuilds)
  cache\thumbs\..                grid thumbnails     cache\previews\<size>\..  viewer previews (LRU capped)
  logs\                          rotating daily logs
  acme\                          Let's Encrypt account and certificate (when Cloudform handles HTTPS)
  snapshots\                     nightly state snapshots (point this at a folder your backups cover)
<install dir>                    default C:\Program Files\Cloudform (Cloudform-Setup.exe, Inno Setup)
  cloudform.exe                  supervisor (runs as the Windows service)
  cloudform-tray.exe             tray icon (a windowless program; starts at every sign-in)
  versions\<version>\cloudform.exe + cloudform-tray.exe + cloudform.apk + ffmpeg\ (LGPL ffmpeg/ffprobe and DLLs)
  current, previous              version pointers
<each library folder>\.cloudform\
  library.json                   marker: proves the drive is the right one and mounted
  tmp\                           in-flight uploads (same drive → atomic rename)
  trash\                         deleted files, kept 30 days
```

## Item identity

Favorites and curated albums store item `uid`s, so a uid must survive renames, moves and cache rebuilds.

- On drives with stable file IDs (real NTFS, ReFS), the uid is derived from the volume serial + file ID.
- Some drives present themselves as NTFS but hand out a new file ID on every rename (drive pools such as
  StableBit DrivePool). Each library is probed at startup (a rename test in `.cloudform\tmp` plus the
  volume's capability flags); on such drives the uid is derived from the path the file was first seen at,
  and renames carry it over: Cloudform's own moves rewrite rows in place, and renames done in Explorer are
  matched by size + modified time (preferring the same name) when the watcher or a rescan sees an old path
  vanish and a new one appear.
- Every carried-over uid (one that differs from what the path alone gives) is also recorded in the state
  database (`path_ids`), so deleting the cache still gives renamed photos their old uid.
- The mode is decided once per library and stored (`libraries.id_mode`). It can go from file IDs to paths
  (if a drive stops keeping file IDs; every current uid is recorded first) but never back, since that
  would give every photo a new uid. One server can mix both kinds of drive; the Libraries page shows
  which one each library uses. `scripts/identity-check.sh` checks both.

Thumbnails are keyed by uid + size/mtime + thumbnail settings.

## Backup rules

1. Phone hashes (BLAKE3), asks `/backup/check`, uploads only what is missing in ≤ 8 MiB chunks.
2. Server appends chunks to `<library>\.cloudform\tmp\<upload>.part`; the resume offset is the real
   file length.
3. Commit re-hashes the temp file; mismatch → discard. Match → compute the destination from the folder
   template (`{year}` from EXIF date, else a date in the file name, else the phone's date), flush, rename
   without replacing. Name clash → `name (Phone name).ext`, then `(2)`… Identical file already there →
   `duplicate`.
4. Only then a ledger row (device, hash) is written and the phone marks the item backed up.
5. Device tokens cannot delete, except a mistaken picture (see Deleting). Missing drive marker or
   free space below the floor → pause + alert.
6. Nightly (after the rescan) a self-check re-reads the newest backups and a random sample of older
   ones and compares them with the ledger. Content that changed while the file's date did not is
   damage → alert; edits, moves and deletes made in Explorer are not.

On the phone, runs come from a 2-hourly periodic job, a new-media trigger and "Back up now" (a
user-initiated transfer job on Android 14+). A run cut short (Wi-Fi dropped, PC unreachable, Android
stopped it, the phone restarted) queues a `backup-resume` job that runs as soon as the backup's
network and charging conditions allow, retrying with backoff while the PC stays unreachable.

Property tests cover the protocol (chunks resent, interrupted uploads resumed, gaps refused: the
committed file is always byte-for-byte what the phone sent), path safety, name clashes and
file-name dates; `fuzz/` fuzzes the metadata and GPS parsers in CI.

## Albums

Curated albums list photos by uid; the files stay where they are. Folder albums are real
subfolders of a year folder (`2026/Beach trip`), found by the scanner; deleting one moves its photos
back to the year folder. Any other folder can be shown in Albums as it is ("Show in Albums", long-
press in the phone's Folders; `linked_folders`): its subfolders open as sub-albums, and it is never
renamed, filled, converted or dissolved from there (the same holds for every sub-album), so
removing it only takes it out of Albums. Album ids are `c<id>` and `f<library>:<dir>`.

## Who sees what

A library in no group is seen by admins and by the accounts it's ticked for (Settings → Users). A
library in a group (Settings → Groups, like "Us" or "In-laws") is seen only by that group's members,
admins included, and an old tick for anyone else no longer counts. Admins still manage every library,
account and group in Settings (`GET /admin/libraries` lists them all), but browse only what they see,
so another family's photos never show in their timeline, folders, albums, search or Trash. Others'
albums show to admins only when they hold photos the admin can see. Files stay ordinary files on the
PC; groups keep Cloudform's views apart, they don't encrypt anything.

## Where phones back up

Each phone has a destination: a writable library plus a folder template (`{year}` by default).
Pairing takes the account's own folder if an admin chose one (Settings → Users, any folder on the
PC: inside a writable library it's that library with the folder in front of the template; outside
every library it becomes a writable library of its own, granted to the account), else its group's
folder (Settings → Groups; only for an account in just that one group, so an admin who joins another
family's group to see their photos keeps their own), else the server's default. A group's folder is
always one of the group's libraries; one outside every library becomes a library of the group's own.
Choosing or clearing a folder moves the phones whose destination changes; files already backed up
stay put. A phone whose library turned read-only pauses with that reason instead of spilling into
another library, and a phone never backs up into a library of a group its account isn't in: it
pauses and says so (an admin can't point it there either).

## Deleting

Deletes are rare and deliberate (normally done on the PC itself, or a mistaken picture on a phone),
so every path is guarded:

- Who: admins may delete anything in a writable library. Everyone else may delete only what they
  added: files one of their phones uploaded (the ledger's `added` flag; a phone that only matched a
  file the PC already had doesn't own it) and their browser uploads (`file_owners`). A folder is
  theirs when every file in it is. Cloudform's own moves and renames carry these records along. The
  Trash page shows family accounts only what they deleted, and only they or an admin restore it.
- Nothing in a library is deleted outright: files go to `.cloudform\trash` on their own drive and
  are removed for good only after the retention period (Settings → Backups, 30 days by default) or
  when an admin deletes one early from the Trash page.
- Every delete asks first. The confirmation shows what it affects (thumbnails for photos, names for
  files), focuses Cancel, and its red button works only after a second (a bar fills meanwhile), so
  Enter, a double click or a quick tap can't confirm it. Deleting an account, which can't be undone,
  also asks for the username to be typed.
- Moving to the Trash and taking photos out of an album offer Undo right after
  (`/files/delete` answers with the Trash entries to restore). Before asking, the web app does a
  dry run, so the confirmation lists only what this account may delete and says what stays.
- Delete buttons sit apart from the other actions, behind a divider.
- Phones: Delete is in the viewer (top bar, away from Share and Favorite; only on photos this
  phone backed up) and in the selection bar (after a divider). The server (`/backup/trash`)
  allows it only for files that phone uploaded itself in the last 30 days, so a lost phone can't
  empty the library; a dry run first tells the app which of the picked photos qualify, and the
  confirmation says how many others stay. The PC's copies go to its Trash; then Android asks
  before the phone's own copies go to the phone's trash. Settings → Trash on the phone lists what
  the account deleted and puts it back. Free up space removes only phone copies the PC has just
  re-verified.

## Immich albums

Settings → Immich albums (`immich.rs`) reads an Immich account's albums through Immich's API
(`/api/albums`, then `/api/search/metadata` filtered by album, archived photos too) with an API key
that is used once and not stored. Each photo is looked up among the caller's library files by file
name (or the name Immich was given, for files in its own upload folder): a file of the same size
wins, the one in the most similar trailing folders among several; without one, only a file that is
alone in the same folder. Anything else is reported as not found rather than guessed. Each album
becomes a curated album of the caller's; an album of the same name is filled in instead, so
importing again only adds what's missing.

## Updates

Releases on GitHub carry `manifest.json` + `manifest.json.sig` (Ed25519 over the manifest bytes) and
assets listed in the manifest with BLAKE3 hashes. The public key is compiled into `cloudform.exe`
(`crates/cf-server/release-key.pub`). The server zip holds `cloudform.exe`, `cloudform-tray.exe`, the
matching `cloudform.apk` and `ffmpeg\`. Every push to `main` publishes one: version
`major.minor.<build>` (one more than the latest release tag's), APK `versionCode` =
major·1000000 + minor·10000 + patch (Gradle and `cf-cli release` share the formula). A release stays a draft until all its assets are uploaded, and
servers skip drafts.

Install: `Cloudform-Setup.exe` is built from that zip. It closes a running tray icon, unpacks the zip's
files to a temporary folder and runs their `cloudform.exe install`. That stops a running service (so a
newer setup's version is the one that starts), lays out `versions\<version>\` and the root
`cloudform.exe` and `cloudform-tray.exe` (a running one is renamed aside), registers the service,
opens the firewall and adds the tray icon to every sign-in. Uninstall runs `cloudform.exe uninstall`
and deletes only these files.

Server: check daily → download + verify into `versions\<new>` → at the quiet hour (or "Update now")
exit with code 42 → supervisor snapshots the state DB, starts the new version, waits up to 60 s for a
healthy `/health` reporting the new version → keeps it (and copies its `cloudform.exe` and
`cloudform-tray.exe` to the install folder, used from their next start), or kills it, restores the
snapshot and restarts the previous version (and never retries that version).

Phone: `/api/v1/app/latest` → download on Wi-Fi → verify BLAKE3 → PackageInstaller session with
`USER_ACTION_NOT_REQUIRED` (silent when Android allows it, otherwise one tap on a notification).

## Network trust

Client IP = socket peer, or the X-Forwarded-For hop just before a trusted proxy. A request carrying
forwarding headers from an untrusted peer is treated as **not home** (fail closed) and raises a health
warning naming that address (gone as soon as it's trusted). Home = `home_networks` CIDRs. Admin routes are home-only. Admins get the server's direct
addresses (`Me.home_urls`: the home-network address, then `localhost`), so on the public address
the Settings page and a blocked admin page link straight to them.

Every account must use an authenticator app (TOTP), and every browser or phone sign-in asks for its
code (a passkey or a recovery code also works as the second step). An account without one yet can
sign in only from a browser at home, and that session can only set it up. It can be moved to a new
app (password needed) but not turned off; an admin can reset it for a lost phone, and the next
sign-in at home sets it up again. Phones already paired keep their device tokens.

Settings → Network chooses who handles HTTPS. With a reverse proxy (default) it holds the
certificate and requests count as HTTPS when the trusted proxy says so (`X-Forwarded-Proto`), which
makes cookies `Secure`. With Cloudform, a second listener (port 443 by default) serves a Let's Encrypt
certificate obtained through TLS-ALPN-01 on that same port, so only 443 needs forwarding; it renews by
itself, and a failure raises an alert and shows on the health page. `cloudform install` opens the
listen port and 443 in Windows Firewall.

Phones learn every address of the server (`alt_urls`: the public address and the home-network
address) and fail over between them, so backup keeps working away from home.

The phone's Rust core checks certificates with Android's own verifier (rustls-platform-verifier,
set up by `TlsInit` at app start), so the phone's certificate store applies, including user-installed
CAs (the app's network security config allows them). The public roots built into the app are
accepted too, as a fallback if the platform check isn't available. A certificate error is reported as
`CoreError::Untrusted` with the reason, stops the backup run like a network error, and isn't retried.

## Alerts

Health items that need attention become alerts, which phones show as notifications. Sign-ins from a
new browser or phone raise an alert for that account.
