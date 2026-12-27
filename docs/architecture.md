# CloudForm architecture

One Rust service on a Windows PC serves phones (Android app), browsers (web app) and share links.
The library is plain NTFS folders; CloudForm keeps only a rebuildable cache and a small state database.

## Repository

| Path | What |
| --- | --- |
| `crates/cf-proto` | API types shared by server, phone core and CLI (`docs/api.md` has the routes) |
| `crates/cf-server` | `cloudform.exe`: API, ingest, scanner, auth, sharing, updates, Windows service; `cloudform-tray.exe`: tray icon (Win32, GUI subsystem: no console; CloudForm's mark, grey while the server doesn't answer) |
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
  acme\                          Let's Encrypt account and certificate (when CloudForm handles HTTPS)
  snapshots\                     nightly state snapshots (point this at a folder your backups cover,
                                 outside every library: refused there, as is a cache folder there)
<install dir>                    default C:\Program Files\Cloudform (Cloudform-Setup.exe, Inno Setup)
  cloudform.exe                  supervisor (runs as the Windows service)
  cloudform-tray.exe             tray icon (a windowless program; starts at every sign-in)
  versions\<version>\cloudform.exe + cloudform-tray.exe + cloudform.apk + ffmpeg\ (LGPL ffmpeg/ffprobe and DLLs)
  current, previous              version pointers (older versions are removed)
<each library folder>\.cloudform\
  library.json                   marker: proves the drive is the right one and mounted
  tmp\                           in-flight uploads (same drive → atomic rename)
  trash\                         deleted files, kept 30 days
```

What was only written to a file can stay in memory for minutes, and a power cut then leaves the file with
its name, size and dates, but zeros inside. So whatever CloudForm relies on is forced onto the disk first
(`fsutil::to_disk`, `write` and `copy`): a photo, a file or a song before the phone hears that it's here, a
thumbnail before its row says it's made, a downloaded version before it counts as ready, the program the
service starts before it gets its name, and a copy of the state before older copies go or it's gone back to.
The state database does the same at every commit. The cache's doesn't: it can be rebuilt.

## Item identity

Favorites and curated albums store item `uid`s, so a uid must survive renames, moves and cache rebuilds.

- On drives with stable file IDs (real NTFS, ReFS), the uid is derived from the volume serial + file ID.
- Some drives present themselves as NTFS but hand out a new file ID on every rename (drive pools such as
  StableBit DrivePool). Each library is probed at startup (a rename test in `.cloudform\tmp` plus the
  volume's capability flags); on such drives the uid is derived from the path the file was first seen at,
  and renames carry it over: CloudForm's own moves rewrite rows in place, and renames done in Explorer are
  matched by size + modified time (preferring the same name) when the watcher or a rescan sees an old path
  vanish and a new one appear. The two may be seen up to 10 minutes apart, in either order (a long move is
  looked at while it goes on).
- Every carried-over uid (one that differs from what the path alone gives) is also recorded in the state
  database (`path_ids`), so deleting the cache still gives renamed photos their old uid. A photo that's gone
  leaves its uid there, with the size and time its file had, for as long as an album, a heart or a link goes
  by it (a renamed one's at least until 30 days after it would have left the Trash): put back, it's itself
  again, while another photo that lands at its path gets a uid of its own.
- An editor that saves by putting a new file in the old one's place gives the photo a new file ID: its
  albums, hearts, covers and links are carried to the new uid.
- What's kept by path (which phone sent a file, who uploaded it, its hash, links to files and folders,
  folders shown in Albums) follows moves made in Explorer as well as CloudForm's own.
- The mode is decided once per library and stored (`libraries.id_mode`). It can go from file IDs to paths
  (if a drive stops keeping file IDs; every current uid is recorded first) but never back, since that
  would give every photo a new uid. One server can mix both kinds of drive; the Libraries page shows
  which one each library uses. `scripts/identity-check.sh` checks both.

Thumbnails are keyed by uid + size/mtime + thumbnail settings. Once a day, those of photos that are gone,
and of older versions of a photo, leave the cache.

## Watching and scanning

A scan and the watcher work the same way (`scanner.rs`): compare a folder's listing with the gallery's rows
for it, then settle what differs. Files whose size and time are unchanged are neither opened nor written
about.

- **Watched**: changes are looked at once it has been quiet for 1.5 s, or 10 s after the first, so a long
  copy shows as it goes. When they come faster than Windows can report them it says so, and the whole
  library is compared instead (also from 2,000 changed paths on).
- **Drives**: every minute the server looks for libraries whose drive was away. One that's back (plugged in,
  or ready only some time after the PC started) is watched and scanned again. A missing drive never empties
  the gallery, and its photos don't hold up the others' thumbnails. Drives that are here are left alone,
  so their disks can sleep: Windows ends a folder's watch when its drive goes.
- **Nightly jobs** (state snapshot, rescan and self-check, Trash) that the PC was off or asleep for run once
  it has been on for 15 minutes.
- A file that couldn't be read is named on the Health page. It's tried again when its library is rescanned
  by hand, and after an update.

## Backup rules

1. Phone hashes (BLAKE3), asks `/backup/check`, uploads only what is missing, three files at a time. Its
   record of what's backed up belongs to one server: paired with a different one (a new PC, a fresh
   install), the phone asks it about every photo again, and it gets whatever it doesn't have.
2. Files go in chunks, and a chunk counts once all of it has arrived. Its size follows the connection
   (phones, browsers and upload links alike): 2 MiB at first, doubled up to 8 MiB while they arrive
   quickly, halved down to 256 KiB when one is slow or lost, so a connection that keeps dropping still
   gets a video through. The server appends them to `<library>\.cloudform\tmp\<upload>.part`; the resume
   offset is the real file length.
3. Commit runs to its end even when the phone hangs up, one at a time per upload, so asking again gets
   the same answer. It re-hashes the temp file; mismatch → discard. Match → compute the destination from
   the folder template (`{year}` from EXIF date, else a date in the file name, else the phone's date),
   flush, rename without replacing. Name clash → `name (Phone name).ext`, then `(2)`… Identical file
   already there → `duplicate`. The copy keeps the file's own modified time from the phone (browser
   uploads and upload links too, from the browser), so a photo with no date of its own sorts by it, not
   by when it came. Photos backed up before that got their arrival time; at each start the server gives
   one the phone's date back while its upload record lasts (30 days), if the timeline dates it from the
   file and it's still the copy the upload wrote.
4. Only then a ledger row (device, hash) is written and the phone marks the item backed up.
5. Device tokens cannot delete, except a mistaken picture (see Deleting). Missing drive marker or
   free space below the floor → pause + alert.
6. Nightly (after the rescan) a self-check re-reads the newest backups and a random sample of older
   ones and compares them with the ledger. Content that changed while the file's date did not is
   damage → alert; edits, moves and deletes made in Explorer are not, and neither are photos turned
   in CloudForm (see Editing photos).

On the phone, runs come from a new-media trigger, a periodic safety-net job (every 2 hours by
default; Settings offers 15 minutes to a day) and "Back up now" (a user-initiated transfer job on
Android 14+). A run cut short (Wi-Fi dropped, PC unreachable, Android stopped it, the phone
restarted) queues a `backup-resume` job that runs as soon as the backup's network and charging
conditions allow, retrying with backoff while the PC stays unreachable; changing those conditions
reruns it under the new ones. While the app is open it also looks for new photos every few seconds
(on the phone alone), so the Backup screen counts what waits before a run can start.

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

A curated album is its maker's. Each account chooses (Account in the web app or on the phone; an
admin can set it in Settings → Users) whether to share theirs: off by default; when on, everyone
who sees photos in one of their albums sees the album too, with only the photos they can see. A
second switch lets those people change them as well (rename, cover, add and take out photos), never
delete them or change their kind. Admins see every album holding photos they can see, and manage
them from a browser. Albums say what the caller may do: `editable` (name, cover, photos) and
`removable` (delete, convert).

## Library kinds

A library is one of three kinds (`libraries.kind`). **Photos** libraries are scanned into the
gallery: the timeline, search, albums, memories, and phone backups land in them. **Files** libraries
hold any files and are never scanned: nothing in them shows in Photos, and phones never back up into
them. **Music** libraries are for TrueForm phones (Music sync below). Settings → Libraries asks Photos
or Files when a folder is added.

Files is the one place to browse folders, on the web and the phone: every library you can see, as
folders. A folder shows its subfolders, then its photos and videos, then its other files; mostly
documents opens as a list. In a photo library the photos the gallery knows open in its viewer; in a
Files library pictures are drawn on request (`/files/thumb`, cached under the cache's `files` folder,
trimmed hourly to a quarter of the preview space). Opening a file shows it in the tab only when that's
safe (`media::served_type`): pictures but not SVG, video, audio, PDF, and text kinds as plain text,
sandboxed; HTML and everything else downloads. A folder link from a Files library opens as a file list
with subfolders and a zip; share links follow a folder or file renamed or moved in CloudForm. Like
every link it stops showing anything once its owner can't see the folder, and it leaves out links and
junctions, so nothing in a shared folder can lead a visitor elsewhere on the PC (zips skip them too).

## Files on the phone

The phone's Files tab (it replaced Folders) has a Cloud | This phone switch. Cloud lists every library
the account sees; a folder shows subfolders, then photos and videos (a photo library's from the phone's
own index, so they show at once and offline, in the gallery grid and viewer; a Files library's drawn
by the PC and shown in a simple swipe viewer that streams videos), then other files. Opening a file
downloads it to the app's cache and hands it to the phone's own apps; selections save to
Downloads/Cloudform, go to other apps, get a link, or are renamed, moved and deleted (to the PC's
Trash, with undo). A phone renames, moves and deletes only what its account added, admins' phones
too, so a lost phone can't empty or rearrange a shared folder; browsers can do it all. Uploads (picked files, or "Share → CloudForm" from
any app, whose files are first copied into the app because another app's permission doesn't last)
go through a queue kept on disk (`FileUploads`): one file at a time in chunks, resuming from
the PC's offset, as a user-initiated data transfer on Android 14+ so leaving the app doesn't stop it.

This phone shows its photo folders (backup on or off, as before) and "Other files": folders picked
once with Android's folder picker (each grant covers that folder only, so there is no all-files
permission). Their files open in the phone's apps or upload to Cloud. "Keep backed up" sends a picked
folder's new and changed files, one way, into a folder of the same name on the PC, on the backup
schedule and network rules (each backup pass queues them, `PhoneFolders.queueChanges`); a changed
file goes up as a new copy and nothing is ever deleted on either side.

## Upload links

"Request files" on a writable folder makes an upload link (a share with a `drop` target, shares.rs):
anyone with it sends files into that folder from a browser and never sees what's there, not even what
others sent. The page asks the sender's name, and sends each file in resumable chunks through the same
upload machinery as phones and browsers (`ingest::start_drop` / `commit_drop`, uploads of kind
`drop`), retrying on bad connections from the server's offset. A file lands in the folder (or in a
folder named after its sender) under a free name, never over another, with Windows' "downloaded from
the internet" mark so Explorer and Office warn before opening it; it counts as the link owner's, so
they may delete it, and a photo sent into a photo library shows in Photos. The owner sees a log and
counts in Shared links and gets one alert a batch. Safety: HTTPS from outside, the page's own header,
an optional password, an expiry (7 days by default in the web app), a size limit (10 GB by default)
that counts files still arriving (uploads that stopped an hour ago stop holding room), the drive's
free-space floor, and hourly limits per address and per link.

## Who sees what

A library in no group is seen by admins and by the accounts it's ticked for (Settings → Users). A
library in a group (Settings → Groups, like "Us" or "In-laws") is seen only by that group's members,
admins included, and an old tick for anyone else no longer counts. Admins still manage every library,
account and group in Settings (`GET /admin/libraries` lists them all), but browse only what they see,
so another family's photos never show in their timeline, folders, albums, search or Trash. Others'
albums show to admins only when they hold photos the admin can see, and to everyone else only when
their maker shares their albums (see Albums). Files stay ordinary files on the PC; groups keep
CloudForm's views apart, they don't encrypt anything.

## Encrypted groups

An admin can encrypt a group's photos (Settings → Groups → Encrypt). Then its files are encrypted on
disk, so they can't be opened in Explorer or from a stolen drive, and CloudForm opens them only for
the group's members.

- **Keys.** Each encrypted group has one random 256-bit key. It's stored only wrapped (AES-256-GCM),
  once per way in: each member's password (Argon2id), each of their browser sessions and paired
  phones (from their tokens, which the server keeps only as hashes), and a recovery code shown to
  the admin once. The key is in memory only after one of those was used since the server started:
  a member's sign-in, any request from their browser or phone, or the recovery code. While it's
  in memory, a member's password, session or phone without a wrap gets one, which is how a new
  member, a new phone or a password an admin reset get in. Nothing else (admin pages, the database,
  the data folder) can open it.
- **Files** (`crypto.rs`): a 42-byte header, then 64 KiB chunks, each AES-256-GCM with a key derived
  from the group key and the file's salt, its index and a last-chunk flag in the nonce, and the header
  as associated data. Any byte range decrypts on its own (video seeking); cut, swapped or changed chunks
  fail. Names stay as they are. Uploads to an encrypted group's folder are sealed before they land (the
  plaintext only sits in the library's `.cloudform\tmp` while it arrives). Grid thumbnails and viewer
  previews are sealed with the same key, before they reach the cache. A sealed file opens only inside
  its group's own folders (or the thumbnail cache), so a file dragged elsewhere in Explorer stays sealed
  for everyone.
- **Turning it on or off** encrypts or decrypts every file of the group's folders in place (a
  background sweep, `private.rs`; the one time CloudForm rewrites originals, and only when an admin
  asks): the converted copy is written to `.cloudform\crypt` and noted
  first, then copied over the original, keeping its file id and modified time, so albums and hearts
  keep it; a copy a crash interrupted is finished at the next start. Files copied in with Explorer
  get encrypted at the next rescan. Turning it off needs the group unlocked; the key is deleted once
  every file is decrypted.
- **Locked.** After a restart, new photos wait (phones pause with the reason), grid thumbnails show
  a lock, and background work on the group's files waits, until a member's browser or phone shows
  up. The recovery code also unlocks it, for when every member lost their way in.
- **Told.** Every member gets an alert when encryption is turned on or off, when the recovery code
  is used or replaced, and when someone joins.
- **Share links** made by members work as usual: CloudForm decrypts for the link (locations are
  still stripped unless allowed, in "Download all" too). While the group is locked, the link shows
  padlocks and says its photos can't be shown yet.
- **Not encrypted:** file names, folders, dates, sizes and camera models (the timeline needs them).
  Locations and blurred placeholders aren't kept outside the files, so these photos don't show on
  the map.
- **Limits.** This keeps photos from casual looking, Explorer and a stolen drive. Someone who
  controls the PC and changes CloudForm's program could still catch the key while a member is
  signed in. If every member loses every way in and the recovery code is lost too, the photos
  can't be recovered.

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

## Editing photos

Turning a photo or video the right way up (the viewer's Rotate, on the phone and in the web app,
and the selection bars) is for admins and for accounts given "Can edit photos" under Settings →
Users, on anything they see in a writable library, whoever's phone it came from.

- Nothing is re-encoded (`cf-media` `rotate.rs`): a JPEG's EXIF Orientation changes (added when it
  has none), a HEIF/AVIF image's `irot` (added, with `iloc` offsets moved along; its thumbnails and
  a matching EXIF Orientation follow), an MP4/MOV video track's display matrix. PNG, WebP, GIF, MKV
  and WebM would need re-encoding, so they aren't offered.
- The file changes in place: same file id (uid), name, albums, hearts and links. Its dates stay;
  the modified time moves within its second (a millisecond; ten on exFAT, two seconds on FAT32), so
  nothing shown changes but backup programs see it changed and `thumb_v` (made from it) is new.
  Clients put `thumb_v` in preview and original URLs, so caches fetch the new picture.
- A sealed file (encrypted group) is opened, turned and sealed again whole with a new salt: no
  chunk is ever sealed twice with one key and nonce. A group being decrypted waits.
- Crash-safe: the new bytes (in-place patches, or the whole new file next to a note) are noted in
  `.cloudform\edits` before the file is touched; the next start finishes a noted edit onto a file
  that's still as noted or visibly half-written, and leaves one someone changed since.
- Each version's hash is remembered with the hash it had before CloudForm first changed it
  (`edited_versions`), so backups (`/backup/check`, commit), Free up space and the self-check
  count every version as the photo the phone sent. Retries can't turn it twice (`op`).

## Deleting

Deletes are rare and deliberate (normally done on the PC itself, or a mistaken picture on a phone),
so every path is guarded:

- Who: admins may delete anything in a writable library. Everyone else may delete only what they
  added: files one of their phones uploaded (the ledger's `added` flag; a phone that only matched a
  file the PC already had doesn't own it) and their browser uploads (`file_owners`). A folder is
  theirs when every file in it is. CloudForm's own moves and renames carry these records along. The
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
  before the phone's own copies go to the phone's trash. Account → Trash on the phone lists what
  the account deleted and puts it back. Free up space removes only phone copies the PC has just
  re-verified: 200 files or 1 GB per request, so there's a count and a way to stop. Android's own
  question can't hold more than about 5,000 files (it then never appears, and the app isn't told),
  so it's asked about 2,000 at a time.
- Folders on the phone lists the PC's libraries and the phone's own folders (MediaStore buckets),
  backed up or not. A phone folder can start or stop backing up, or picked photos in it can back
  up on their own (queued like a scan would queue them, with their folder as `source`, so a
  `{year}/{source}` template keeps each phone folder apart on the PC). A folder that comes later and
  would have been ticked at the start (another camera app's, screenshots, WhatsApp) brings one
  notice, and Backup asks whether to back it up or leave it out: nothing starts by itself, and
  nothing stays only on the phone unnoticed (`PhoneMedia.lookAtFolders`). The phone's photos and
  videos (in its photo folders, and pictures in picked document folders) open in the app's own
  viewer: swipe, zoom, play, Share, Info, and Back up for one not in Cloud yet; its ⋮ opens one in
  another app.
- Memories ("1 year ago", "2 years ago", ...) come from the listing copy: items whose local date
  is today's month and day in an earlier year, one card per year. A card opens them full screen,
  story style: a bar per item fills while it shows (photos 5 s, videos to their end), tap right or
  left to step, hold to pause, swipe sideways for another year, swipe down to close.

## Music sync for TrueForm

An optional part of the service (Settings → Music sync, off by default; `music.rs`) that replaces
Syncthing for music: the PC keeps the master copy, TrueForm phones keep a copy of the folders their
owner picks (design: `docs/plan/12-sync.md` in the TrueForm repository).

- **Music libraries** are libraries of kind `music`: the photo scanner never reads them, they never
  show in Photos, Albums, search or the photo library lists, they are never a backup destination and
  never in a group. Admins sync every one; other accounts those ticked for them (`library_grants`,
  set on the Music sync page, kept apart from the Users page's photo grants).
- **Index** (`music` table in the cache database): audio files (TrueForm's list) and artwork (jpg,
  jpeg, png, webp in a folder that holds audio), with SHA-256 read in the background. A file joins
  the change feed (`seq`) once its checksum is known; a published file that goes away stays as a
  tombstone. A walk sees a file changed when its size, modified time or change time (NTFS
  ChangeTime, read a folder at a time) differs, so a tag editor that keeps file dates is caught too.
  A changed file stays listed with its old checksum until it has been read again (`recheck`), and
  takes a new `seq` only if its checksum, size or date changed. A watcher walks a library again 3 s
  after it changes; nightly rescans walk them too; "Read again" on the Music sync page (the library
  rescan route) also reads every file of the library for its checksum. An offline drive is never
  walked, so phones keep what they have. A deleted cache gives a new `cache_id` and phones read
  everything again.
- **TrueForm devices** pair with `app=trueform` and may call only the music routes, their heartbeat
  and the Trash. Uploads land at the phone's path and never over another file; "send the changed
  copy" names the checksum it replaces, and that copy goes to the Trash first. Deletes go to the
  Trash only while the PC's file still has the checksum the phone knew; admins' phones may delete any
  music file, other accounts' phones only files their phones sent (`file_owners`). Each delete batch
  raises an alert for admins; the phone's Undo restores from the Trash.
- `scripts/e2e-music.sh` drives all of it against a dev server.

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
opens the firewall and adds the tray icon to every sign-in. It also lets the service account change
setup's entry in Windows' Programs and Features (`programs.rs`), where each start of the service then
writes its version: updates run no setup. An install made by a setup older than 0.1.72 lacks that
permission, and its entry stays as it is until a newer setup runs once. Uninstall runs
`cloudform.exe uninstall` and deletes only these files.

Server: check daily → download + verify into `versions\<new>` → at the quiet hour (or "Update now")
exit with code 42 → supervisor snapshots the state DB, starts the new version, waits up to 60 s for a
healthy `/health` reporting the new version → keeps it (and copies its `cloudform.exe` and
`cloudform-tray.exe` to the install folder, each whole and on the disk before it replaces the old one:
the supervisor's from its next start, while a running tray icon notices its program changed, waits until
the copy has settled, and restarts into it), or kills it,
restores the snapshot and restarts the previous version (and never retries that version). A new version
that can't even start (antivirus blocking it, a damaged file) goes the same way at once, and so does
anything that fails before it runs (the snapshot, the version pointers): the old version is started
again, never left stopped. The running version and the one before it stay in `versions\`: a minute
after its start, and hourly, the server removes older ones, all but the newest four copies of the
state DB in `update-snapshots\` of the data folder, and the `ffmpeg.exe` and `ffprobe.exe` setups up to
0.1.82 put next to the supervisor (once every version there brings its own). Should the supervisor
fail anyway, the service ends without reporting "stopped", which Windows treats as a failure and
answers with its restart actions.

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
sign in only from a browser at home, and that session can only set it up; away from home, an admin's
setup link does the same (`setup_link.rs`: made at home, stored hashed, works once for a day, over
HTTPS, and still needs the account's password). It can be moved to a new
app (password needed) but not turned off; an admin can reset it for a lost phone, and the next
sign-in at home sets it up again. Phones already paired keep their device tokens.

Guessing is limited in memory (`auth::Limiter`): after 5 failures a key waits 30 s, doubling to 15
minutes, and the count resets after an hour without failures. A try counts as failed from when it
begins until it turns out right, so guesses sent all at once meet the limit too. Keys: per address for sign-in, the
second step, pairing codes and share-link passwords; per account for sign-in and the second step from
outside the home network (so guesses spread over many addresses still meet a limit, while nobody
outside can lock the owner out at home); per share link; per account for re-entering a password while
signed in; per group for recovery codes. Password checks (Argon2) run off the request threads, two at
a time. From outside the home network, sign-in, the second step, pairing and share passwords need
HTTPS (refused over plain HTTP, even if that port were forwarded). Every response carries
`Referrer-Policy: same-origin` (share pages `no-referrer`) and, over HTTPS, `Strict-Transport-Security`
(180 days); the web app and share pages have a strict CSP with no framing.

Settings → Network chooses who handles HTTPS. With a reverse proxy (default) it holds the
certificate and requests count as HTTPS when the trusted proxy says so (`X-Forwarded-Proto`), which
makes cookies `Secure`. With CloudForm, a second listener (port 443 by default) serves a Let's Encrypt
certificate obtained through TLS-ALPN-01 on that same port, so only 443 needs forwarding; it renews by
itself, and a failure raises an alert and shows on the health page. `cloudform install` opens the
listen port and 443 in Windows Firewall.

Phones learn every address of the server (`alt_urls`: the public address and the home-network
address) and fail over between them, so backup keeps working away from home. A phone sends its
token to a plain-HTTP address only after that address proved, on the network the phone is on now,
that it's the paired server (`POST /api/v1/device/home-proof`): it answers a random question with a
key derived from the token's hash, which only the server keeps, and the server answers only
requests straight from the home network, never through a proxy. Away from home, a stranger
answering at the home address can't fetch the answer through the public address, so the phone
uses HTTPS there.

While the phone app is on screen it asks its server every 15 seconds, signed in, whether it's there
(`GET /api/v1/alerts`, a database answer that wakes no drive), sooner after losing it and at once when
the network changes. The dot on the account button, the line above the tabs and the Account screen
show the answer to that request, never a guess from the phone having Wi-Fi. "Show transfer speed"
reads Android's own count of the app's bytes (`TrafficStats`), and only while a screen shows it.

The phone's Rust core checks certificates with Android's own verifier (rustls-platform-verifier,
set up by `TlsInit` at app start), so the phone's certificate store applies, including user-installed
CAs (the app's network security config allows them). The public roots built into the app are
accepted too, as a fallback if the platform check isn't available. A certificate error is reported as
`CoreError::Untrusted` with the reason, stops the backup run like a network error, and isn't retried.

## Alerts

Health items that need attention become alerts, which phones show as notifications. Sign-ins from a
new browser or phone raise an alert for that account.
