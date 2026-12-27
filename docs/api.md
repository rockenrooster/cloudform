# CloudForm HTTP API (v1)

Types are defined in `crates/cf-proto/src/lib.rs` (the source of truth). All JSON is snake_case,
timestamps are milliseconds since the Unix epoch (UTC), errors are `ApiError { error, message, detail? }`.

## Auth

| Caller | How |
| --- | --- |
| Web app | `cf_session` cookie (HttpOnly, SameSite=Lax, Secure on HTTPS), set by `/auth/login` or `/auth/mfa` |
| Phone / CLI | `Authorization: Bearer <device token>` from `/pair` or a device login |
| Share page | `cf_share_<id>` cookie after a share password is entered |
| TV (Google Cast) | `?cast=<key>` on media URLs, from `POST /api/v1/cast` (see Casting) |

- Every mutating request (POST/PUT/PATCH/DELETE) with a cookie must send `X-Cloudform: 1`
  (CSRF guard). Bearer-token requests don't need it.
- Device tokens may: back up, browse, read media, add to albums (including "move into a folder"),
  and rename, set the cover of or delete the curated albums their own account made (a curated album
  is only a list; its photos never move). They can never delete, rename or move arbitrary files, or
  reach admin routes.
- **home** = request comes from a home network / VPN range (settings `home_networks`). Admin routes
  answer only at home.
- Every account uses an authenticator app (TOTP), and every sign-in asks for its code. A browser
  session of an account without one may only call `/me`, `/account/totp/*` and `/auth/logout`
  (anything else: 403 `mfa_setup_required`) until it is set up.
- Every API response carries `X-Cloudform-Version`. When it changes, web tabs reload on their next
  page change.

Legend: P = public, S = signed-in user (cookie or device), W = web session only, D = device token only,
A = admin + home.

## Server

| Method | Path | Auth | Body → Response |
| --- | --- | --- | --- |
| GET | `/health` | P | → `HealthPing` (`{"status":"ok","version":"0.1.0"}`) |
| GET | `/api/v1/info` | P | → `ServerInfo` |
| POST | `/api/v1/device/home-proof` | P | `HomeProofRequest` → `HomeProof`: the answer to a phone's random question, which only a server keeping its token's hash can give (`cf_proto::home_proof`). Answered only to requests straight from the home network (403 through any proxy), so it can't be fetched through the public address; 404 for a phone it doesn't know. A phone sends its token to a plain-HTTP address only after this checks out on the network it's on |
| GET | `/api/v1/me` | S | → `Me` (`home_urls` for admins: the direct home-network and `localhost` addresses) |
| GET | `/api/v1/alerts` | S | → `Alert[]` (admins see server alerts, users see their own) |
| POST | `/api/v1/alerts/{id}/dismiss` | S | → 204 |

## First-run setup

| Method | Path | Auth | Body → Response |
| --- | --- | --- | --- |
| POST | `/api/v1/setup` | P + home, only while no account exists | `SetupRequest` → `Me` + session cookie |
| GET | `/api/v1/admin/fs/browse?path=` | A (also allowed during setup) | → `BrowseResponse` (empty path = drives) |

## Sign-in and account

| Method | Path | Auth | Body → Response |
| --- | --- | --- | --- |
| POST | `/api/v1/auth/login` | P (rate-limited) | `LoginRequest` → `LoginResponse` |
| POST | `/api/v1/auth/mfa` | P (rate-limited) | `MfaRequest` → `LoginResponse` |
| POST | `/api/v1/auth/passkey/options` | P | `PasskeyOptionsRequest` → WebAuthn `PublicKeyCredentialRequestOptions` JSON (`{publicKey:{...}}`, binary fields base64url) |
| POST | `/api/v1/auth/logout` | W | → 204 |
| PATCH | `/api/v1/account` | S | `AccountPatch` → `UserInfo`: your own settings (`share_albums`: your albums show to everyone who sees photos in them; `share_albums_edit`: they may change them too, not delete them) |
| POST | `/api/v1/account/password` | W | `PasswordChange` → 204 |
| POST | `/api/v1/account/totp/begin` | W | `{"password"?}` → `TotpBegin` (password only to move to a new app) |
| POST | `/api/v1/account/totp/confirm` | W | `CodeRequest` → `RecoveryCodes` (the new app replaces the old one here) |
| POST | `/api/v1/account/recovery-codes` | W | `PasswordConfirm` → `RecoveryCodes` |
| GET | `/api/v1/account/sessions` | W | → `SessionInfo[]` |
| DELETE | `/api/v1/account/sessions/{id}` | W | → 204 |
| GET | `/api/v1/account/passkeys` | W | → `PasskeyInfo[]` |
| POST | `/api/v1/account/passkeys/options` | W | → WebAuthn `PublicKeyCredentialCreationOptions` JSON (`{publicKey:{...}}`, base64url) |
| POST | `/api/v1/account/passkeys/finish` | W | `PasskeyRegister` → `PasskeyInfo` |
| DELETE | `/api/v1/account/passkeys/{id}` | W | → 204 |

`LoginResponse.status = "mfa_required"` → show the second-factor step (`methods`: `totp`,
`recovery`, and `passkey` when the account has one). Accounts with an authenticator app always get
it. A 403 `mfa_setup_required` on sign-in means the account has no authenticator app yet and the
request isn't a browser at home (where it gets a session that can only set one up).

## Admin

| Method | Path | Auth | Body → Response |
| --- | --- | --- | --- |
| GET | `/api/v1/libraries` | S | → `LibraryInfo[]` (only the ones the caller sees; `path` and `group_ids` only for admins) |
| GET | `/api/v1/admin/libraries` | A | → `LibraryInfo[]` (every library, groups the admin isn't in too) |
| POST | `/api/v1/admin/libraries` | A | `NewLibrary` → `LibraryInfo` |
| PATCH | `/api/v1/admin/libraries/{id}` | A | `LibraryPatch` → `LibraryInfo` |
| DELETE | `/api/v1/admin/libraries/{id}` | A | → 204 (files untouched) |
| POST | `/api/v1/admin/libraries/{id}/rescan` | A | → 202 (a music library: every file is also read again for its checksum) |
| GET | `/api/v1/admin/users` | A | → `AdminUser[]` |
| POST | `/api/v1/admin/users` | A | `NewUser` → `AdminUser` |
| PATCH | `/api/v1/admin/users/{id}` | A | `UserPatch` → `AdminUser` (`backup_dir`: any folder for their phones, paired ones too, `""` = default; outside the libraries it becomes a new library granted to them; `can_edit_photos`: they may turn photos they see, whoever's phone they came from) |
| DELETE | `/api/v1/admin/users/{id}` | A | → 204 |
| GET | `/api/v1/admin/groups` | A | → `Group[]` |
| POST | `/api/v1/admin/groups` | A | `GroupPatch` (name required) → `Group` (`backup_dir`: inside one of the group's libraries, or outside every library: it becomes one of the group's) |
| PATCH | `/api/v1/admin/groups/{id}` | A | `GroupPatch` → `Group` (phones whose destination changes move with it) |
| DELETE | `/api/v1/admin/groups/{id}` | A | → 204 (its libraries go back to admins and ticked accounts; refused while encrypted) |
| POST | `/api/v1/admin/groups/{id}/encrypt` | A | → `RecoveryCode` (shown once; files are encrypted in the background, `Group.crypt.progress`) |
| POST | `/api/v1/admin/groups/{id}/decrypt` | A | → 202 (needs the group unlocked; ends when every file is decrypted) |
| POST | `/api/v1/admin/groups/{id}/recovery-code` | A | → `RecoveryCode` (a new one; the old stops working; needs the group unlocked) |
| POST | `/api/v1/admin/groups/{id}/unlock` | A | `RecoverRequest` → 204 (with the recovery code; members are told) |
| GET | `/api/v1/admin/settings` | A | → `Settings` |
| PUT | `/api/v1/admin/settings` | A | `Settings` → `Settings` |
| GET | `/api/v1/admin/health` | A | → `HealthReport` |
| POST | `/api/v1/admin/users/{id}/setup-link` | A | → `SetupLink` (a one-time link for an account without its authenticator app: its first sign-in from anywhere, to set it up; a day long; a new one replaces the last) |
| GET | `/api/v1/auth/setup-link/{token}` | – | → `SetupLinkInfo` (who a still-usable link is for) |
| POST | `/api/v1/auth/setup-link` | – | `SetupLinkSignIn` → `LoginResponse` + session cookie (HTTPS from outside; the account's password; once) |
| GET | `/api/v1/admin/storage` | A | → `CacheUsage` (the cache folder by part: thumbnails, previews, photo index, other; free space on its drive; measured at most once a minute) |
| POST | `/api/v1/admin/self-check` | A | → `SelfCheckResult` (re-reads a sample of backed-up files now; also runs nightly) |
| POST | `/api/v1/admin/import/immich` | A | `ImmichImport` → `ImmichImportResult` (Immich's albums become the caller's albums; `dry_run` only reports) |
| GET | `/api/v1/admin/updates` | A | → `UpdateStatus` |
| POST | `/api/v1/admin/updates/check` | A | → `UpdateStatus` |
| POST | `/api/v1/admin/updates/install` | A | → `UpdateStatus` (installs now if an update is ready) |
| PUT | `/api/v1/admin/updates/token` | A | `{"token"}` → `UpdateStatus` (read-only GitHub token for a private release repo; empty clears it) |
| GET | `/api/v1/admin/audit?limit=` | A | → `AuditEntry[]` |
| GET | `/api/v1/admin/diagnostics` | A | → zip download (logs, health, settings; no secrets) |

## Devices

| Method | Path | Auth | Body → Response |
| --- | --- | --- | --- |
| POST | `/api/v1/devices/pair-code` | W | → `PairCode` (valid 5 minutes, single use) |
| POST | `/api/v1/admin/users/{id}/pair-code` | A | → `PairCode` for that account: its phone pairs as them (the web app opens it after Add user) |
| POST | `/api/v1/pair` | P (rate-limited) | `PairRequest` → `PairResponse` |
| GET | `/api/v1/devices` | W | → `DeviceInfo[]` (own; admins see all) |
| PATCH | `/api/v1/devices/{id}` | W | `DevicePatch` → `DeviceInfo` |
| DELETE | `/api/v1/devices/{id}` | W | → 204 (revokes the token) |
| GET | `/api/v1/device/me` | D | → `DeviceStatus` (heartbeat: updates last seen; `admin` when its account is one) |
| GET | `/api/v1/device/server-update` | D | → `UpdateStatus` (an admin's phone: CloudForm on the PC and its update) |
| GET | `/api/v1/device/storage` | D | → `CacheUsage` (an admin's phone: the PC's cache folder) |
| POST | `/api/v1/device/server-update/check` | D | → `UpdateStatus` (looks for a newer release now) |
| POST | `/api/v1/device/server-update/install` | D | → `UpdateStatus` (installs the newest signed release now; the server restarts into it, and rolls back by itself if it fails) |

A `PairCode` has two links. `web_url`, `<server_url>/pair/<code>`, is the one people send and the one
the QR code holds: any camera app opens it, and its page (below) hands the code to the app.
`pair_url`, `cloudform://pair?server=<url>&code=<code>`, is the app link that page opens. The app and
`cf-cli pair` take either, or an address and a code typed separately.

`PairResponse` and `DeviceStatus` carry `alt_urls`: every address the phone may use for this server
(the public URL, and the home-network address when listening on all interfaces). Clients try the
paired address first and fail over to the others on connect errors or timeouts.

## Backup (device token)

| Method | Path | Body → Response |
| --- | --- | --- |
| POST | `/api/v1/backup/check` | `CheckRequest` (≤500) → `CheckResponse` |
| POST | `/api/v1/backup/uploads` | `UploadStart` → `UploadState` (resumes an existing upload of the same hash) |
| PUT | `/api/v1/backup/uploads/{id}?offset=N` | raw bytes (≤ 8 MiB) → `UploadState`; 409 `offset_mismatch` with `detail.offset` |
| POST | `/api/v1/backup/uploads/{id}/commit` | → `CommitResult` (422 `hash_mismatch`: restart from 0) |
| POST | `/api/v1/backup/verify` | `VerifyRequest` → `VerifyResponse` (server re-hashes files on disk; only verified ids may be freed on the phone). That can take many minutes: a space goes out every 10 s until then, before the JSON. An answer that breaks off means the check failed |
| POST | `/api/v1/backup/trash` | `PhoneTrash` (1–100 uids) → `PhoneTrashResult` (a mistaken picture: to the Trash, only files this device uploaded itself in the last 30 days, else 403 and nothing moves; answers with the phone's own ids for its copies). `dry_run` only sorts them into `trashed` (allowed) and `refused` |

Errors that pause backup: 503 `library_offline` (drive missing), 507 `disk_full` (below the free-space floor).

## Library (signed-in user or device)

| Method | Path | Response |
| --- | --- | --- |
| GET | `/api/v1/library/changes?cache_id=&since=&limit=` | `ChangesResponse` (phone listing sync; limit ≤ 5000). `cache_id` names the cache and the photo libraries the account sees: when either changes (a library given or taken away, a group joined or left) the answer is `reset` and the phone starts over from 0 |
| GET | `/api/v1/timeline/buckets?device=&kind=` | `Buckets` (newest first). A bucket's `v` changes when anything in that month does, so an open page reloads only those |
| GET | `/api/v1/timeline/bucket/{YYYY-MM}?device=&kind=` | `ItemList` (newest first) |
| GET | `/api/v1/folders?library_id=&dir=` | `FolderListing` |
| GET | `/api/v1/items/{uid}` | `ItemDetail` |
| GET | `/api/v1/search?q=&from=&to=&kind=&limit=` | `SearchResults` (newest first; limit 500, at most 2,000). `q`: up to 10 words, and every one has to fit, in any order (commas after a word don't count). A word fits a photo when its path contains it (in any case; `%` and `_` are ordinary characters), or when it's a date the photo was taken on in its own local time: `2024`, `2024-07` or `2024-07-15`. An English month's name (whole, or cut short after three letters or more) beside a year means that month, and a number with them that day: `July 2024`, `2024 jul`, `July 4, 2024`; without a year it's a name like any other. `dirs`: folders whose path contains every word (dates don't count there). Without `q`, everything `from`, `to` (ms) and `kind` leave |
| GET | `/api/v1/favorites` | `ItemList` |
| PUT | `/api/v1/favorites/{uid}` | 204 |
| DELETE | `/api/v1/favorites/{uid}` | 204 |
| POST | `/api/v1/items/{uid}/rotate` | `RotateRequest` (`degrees`: 90, 180 or 270 clockwise; `op`: a new random id per turn, so a request sent again doesn't turn it twice) → `ItemSummary` with a new `thumb_v`. Admins, and accounts with `can_edit_photos`; any item the caller sees in a writable library. JPEG, HEIC/HEIF/AVIF and MP4/MOV/3GP only (else 422 `unsupported`); nothing is re-encoded and the file keeps its dates (see architecture.md, Editing photos) |

## Media bytes (signed-in user or device)

| Path | Notes |
| --- | --- |
| `/api/v1/media/{uid}/thumb?v={thumb_v}` | Grid thumbnail (WebP or JPEG). Immutable per `v`; cache forever. |
| `/api/v1/media/{uid}/preview?size=1080\|1600\|2160\|4096&v={thumb_v}` | Viewer preview, made on first request. Cached a year: clients add `v` so a turned photo is fetched again. |
| `/api/v1/media/{uid}/original` | The original file, Range supported (video seeking). `?download=1` forces a download. |
| `POST /api/v1/media/zip` | `ZipRequest` (`uids`, and a `name` for the zip if it shouldn't be called `23 photos`) → `ZipTicket`, for the address below. |
| `/api/v1/media/zip/{ticket}` | Those originals as one zip (stored, not recompressed; locations kept; a number after names that clash). For 15 minutes, and only for the account that asked: what it may see is looked up again. |

Rather than leaving some out, both zip routes answer 503 while a drive the photos are on is away
(`library_offline`) or their encrypted group is locked (`/files/zip` too); 404 when none of them is there any more.

`<img>` tags in the web app work through the session cookie. Phones send the bearer token.

## Casting (device token)

A TV (Chromecast, Google TV: the Default Media Receiver) fetches photos and videos itself and can't
send a phone's token, so the phone puts a cast key in the URLs it hands the TV.

| Method | Path | Auth | Body → Response |
| --- | --- | --- | --- |
| POST | `/api/v1/cast` | D | → `CastKey { key, expires_at }` (valid a day; ask again once half of it is gone) |
| DELETE | `/api/v1/cast` | D | → 204 (stopped casting: this phone's keys stop working) |

`?cast=<key>` works only on GET/HEAD of `/api/v1/media/{uid}/thumb|preview|original` and
`/api/v1/files/thumb|download`, and sees what the phone's account sees. Elsewhere a key counts for
nothing (401). Only the key's hash is stored; a revoked phone's keys stop with it.

## Albums

| Method | Path | Auth | Body → Response |
| --- | --- | --- | --- |
| GET | `/api/v1/albums` | S | → `AlbumSummary[]` (curated + folder albums, including folders shown as they are: `linked`). Curated ones: your own, others' whose maker shares their albums (with only the photos you see), and for admins every one with photos they see. `editable`: you may rename it, set its cover, add and take out photos; `removable`: you may delete or convert it |
| POST | `/api/v1/albums` | S | `AlbumCreate` → `AlbumSummary` |
| GET | `/api/v1/albums/{id}` | S | → `AlbumDetail` (folder albums: `subalbums` are its subfolders; with any, `items` are only the folder's own) |
| POST | `/api/v1/albums/folders` | S | `FolderLink` → `AlbumSummary` (show a folder in Albums as it is; nothing on disk changes) |
| PATCH | `/api/v1/albums/{id}` | S (devices: curated albums their own account made, or whose maker lets others change theirs) | `AlbumPatch` → `AlbumSummary` |
| POST | `/api/v1/albums/{id}/items` | S (devices: add only) | `AlbumItemsChange` → `AlbumSummary` |
| POST | `/api/v1/albums/{id}/convert` | W | `AlbumConvert` → `AlbumSummary` |
| DELETE | `/api/v1/albums/{id}` | S (devices: curated albums their own account made, and linked folders) | → 204 (a curated album: only the list goes, its photos stay; folder albums: photos move back to the year folder, from a browser only; a linked folder only leaves Albums, by whoever added it or an admin). Linked folders and sub-albums can't be renamed, filled, converted or dissolved (400) |

## Files (browser sessions and phones)

Every route below works with a browser session or a phone's token. On a phone even an admin's
account deletes, renames and moves only what it added (403 otherwise; a delete's `dry_run` lists the
rest in `refused`); the rest waits for a browser, so a lost phone can't empty or rearrange a shared
folder. Who added a file follows it through renames and moves.

| Method | Path | Body → Response |
| --- | --- | --- |
| GET | `/api/v1/files?library_id=&path=` | → `FileListing` |
| GET | `/api/v1/files/download?library_id=&path=&inline=1` | → file: an attachment, or with `inline=1` shown in the tab when that's safe (pictures but not SVG, video, audio, PDF; text kinds as `text/plain`), sandboxed by its Content-Security-Policy except PDFs |
| GET | `/api/v1/files/thumb?library_id=&path=&size=&v=` | → image of a photo or video anywhere in a library (Files libraries aren't scanned): made on first request, cached by path, size and time; `v` is the file's time so a changed file gets a new URL |
| GET | `/api/v1/files/zip?library_id=&path=&names=` | → a zip of the folder `path`, or of the `names` in it (one a line); subfolders included, CloudForm's own folder never |
| POST | `/api/v1/files/mkdir` | `MkdirRequest` → 204 |
| POST | `/api/v1/files/rename` | `RenameRequest` → 204 |
| POST | `/api/v1/files/move` | `MoveRequest` → 204 |
| POST | `/api/v1/files/delete` | `DeleteRequest` → `DeleteResult` (`trash_ids`: moved to the Trash; restoring them is the undo). Admins may delete anything, others only what they added (else 403, nothing moves); `dry_run` only lists those in `refused`. When one can't go (409: it's open in another program), those before it have: the error's `detail` has their `trash_ids`, and how many of `paths` are `done` |
| POST | `/api/v1/files/uploads` | `FileUploadStart` → `UploadState`. `modified_at` (optional, ms): the file's own modified time, which the copy on the PC keeps |
| PUT | `/api/v1/files/uploads/{id}?offset=N` | raw bytes → `UploadState` |
| POST | `/api/v1/files/uploads/{id}/commit` | → `FileUploadDone`. The same file already there, under its name or a copy's (`name (2).ext`, ...), is the answer and nothing new is written (it stays whoever's it was); any other name clash gets a suffix |
| GET | `/api/v1/trash` | → `TrashEntry[]` (admins in a browser: everything; others and phones: what that account deleted) |
| POST | `/api/v1/trash/{id}/restore` | → 204 (admins in a browser, or the account that deleted it, from a browser or its phones) |
| GET | `/api/v1/trash/{id}/preview?size=` | → image (a picture of a deleted photo or video: 360 px for lists, viewer sizes up to 4096; whoever may restore it) |
| GET | `/api/v1/trash/{id}/original` | → the deleted file as it is (Range for video seeking; whoever may restore it) |
| DELETE | `/api/v1/trash/{id}` | → 204 (admin: purge now) |

## Share links

| Method | Path | Auth | Body → Response |
| --- | --- | --- | --- |
| GET | `/api/v1/shares` | S | → `ShareInfo[]` |
| POST | `/api/v1/shares` | S | `ShareCreate` → `ShareInfo` |
| PATCH | `/api/v1/shares/{id}` | S | `SharePatch` → `ShareInfo`. The link's owner only (its answer holds the link's address) |
| DELETE | `/api/v1/shares/{id}` | S | → 204 (revoke; its owner or an admin) |
| GET | `/api/v1/shares/{id}/uploads` | S | → `ShareUpload[]` (an upload link's log: who sent what, newest first; its owner only) |

An upload link is a share whose target is `{"type":"drop","library_id","dir"}` (a writable folder),
with `note`, `max_bytes` and `per_person` (a folder per sender). `ShareInfo` counts what came in
(`received_files`, `received_bytes`, `last_received_at`). Its page `/s/{token}` asks the sender's
name and sends files with `POST /s/{token}/u` (`{name, size, sender, modified_at?}` → `UploadState`),
`PUT /s/{token}/u/{id}?offset=` (raw bytes, up to 8 MiB a chunk) and `POST /s/{token}/u/{id}/commit`
(→ `{name}`: the name it got; never anything about the folder). They need `x-cloudform: 1`, and from
outside the home network HTTPS. Limits: the link's `max_bytes` (counting files still arriving), 20,000
files a link, 1,000 starts an hour per address and 3,000 per link. Files never overwrite (a clash gets
a suffix), get Windows' downloaded-from-the-internet mark, count as the link owner's, and raise one
`drop:<id>` alert (level `ok`) per batch for the owner.

Public share pages are rendered by the server (no SvelteKit): `/s/{token}` (page with Open Graph tags),
`/s/{token}/unlock` (POST form: password), `/s/{token}/t/{uid}` thumb, `/s/{token}/p/{uid}?size=` preview,
`/s/{token}/o/{uid}` original, `/s/{token}/zip` download all. A link to just one photo or video shows it
large instead of as a grid, and downloads the original itself. A folder link into a Files library is a
file list instead: `/s/{token}?p=sub` opens a subfolder, `/s/{token}/f?p=` a file (in the tab when
safe), `/s/{token}/ft?p=&size=` a picture of a photo or video, `/s/{token}/zip?p=` a subfolder's zip.
`p` is relative to the shared folder and can't leave it. A file link's page plays its video or song
and shows its photo (`/s/{token}/ft?size=`); other files get a download card. `/s/{token}/file`
downloads the file. With `play=1` (there and on `/f`) a video or song streams in the browser instead,
even with downloads off, like a photo link's videos, and isn't counted as a download.

A folder link with `allow_upload` (in `ShareCreate` or `SharePatch`; its library must be writable)
is read and write: its page (file list or gallery) adds an "Add files" panel that sends files the
way an upload link does (`POST /s/{token}/u`, chunks, commit, the sender's name required), with `p`
in the start request naming the subfolder the page shows. Files land there under a free name, so
nothing is overwritten, and nothing can be renamed or deleted through any link. `ShareInfo` counts
what came in, and the owner gets the same alert as for an upload link.

## Music sync for TrueForm

Optional: Settings → Music sync (`Settings.music_sync`, off by default; `ServerInfo.music_sync` says
whether it is on). Off, every route below answers 404 `music_sync_off`. A TrueForm phone pairs with
`POST /api/v1/devices/pair-code?app=trueform` (link `trueform://pair?server=…&code=…`); its token is a
device token that may call only `/music/*`, `/device/me` and `/trash*` (403 elsewhere). Music
libraries are added with `NewLibrary.music: true` and never show in the photo routes. Design:
`docs/plan/12-sync.md` in the TrueForm repository.

| Method | Path | Auth | Body → Response |
| --- | --- | --- | --- |
| GET | `/api/v1/music/libraries` | TrueForm | → `MusicLibraries` (the account's music libraries, `cache_id`, `alt_urls`) |
| GET | `/api/v1/music/folders?library=` | TrueForm | → `MusicFolder[]` (each folder's own files and bytes) |
| GET | `/api/v1/music/changes?library=&cache_id=&since=&limit=` | TrueForm | → `MusicChanges` (≤ 5000; `reset` when `cache_id` differs: start over; `deletable`: this account may delete or replace the file) |
| GET | `/api/v1/music/file?library=&path=` | TrueForm | → the file, Range supported; only files the index lists |
| POST | `/api/v1/music/uploads` | TrueForm | `MusicUploadStart` → `UploadState` (resumes the same file; 409 `exists` with `detail.sha256` when a different file is there and `replaces` doesn't name it; 403 when this account may not replace it, as for deletes; 400 `bad_name`) |
| PUT | `/api/v1/music/uploads/{id}?offset=N` | TrueForm | raw bytes (≤ 8 MiB) → `UploadState`; 409 `offset_mismatch` with `detail.offset` |
| POST | `/api/v1/music/uploads/{id}/commit` | TrueForm | → `MusicCommitResult` (422 `hash_mismatch`: send again; a replaced copy goes to the Trash) |
| POST | `/api/v1/music/delete` | TrueForm | `MusicDeleteRequest` (1–200) → `MusicDeleteResult` (to the Trash; refused: `not_yours`, `changed`, `gone`; an alert per batch) |
| PUT | `/api/v1/music/status` | TrueForm | `MusicStatus` → 204 |
| GET | `/api/v1/admin/music` | A | → `MusicAdmin` |
| PUT | `/api/v1/admin/music/libraries/{id}/accounts` | A | `MusicAccounts` → 204 (non-admin accounts that may sync it) |

A file that changes on the PC (its size, modified time or change time: a tag editor that keeps file
dates counts) stays in `changes` with its old `sha256` until it has been read again. Then it comes
again with a new `seq`, but only if its checksum, size or `mtime` changed.

Errors that pause one library: 503 `library_offline`, 507 `disk_full` (uploads).

## Phone app distribution

| Path | Notes |
| --- | --- |
| `/app` | Landing page with a big download button (first install) |
| `/app/cloudform.apk` | The APK this server carries |
| `/api/v1/app/latest` | `AppRelease` (P) |
| `/pair/{code}` | What a pairing link opens on the phone: an Open CloudForm button (an `intent://` link to `cloudform://pair?...`, falling back to this page with `?missing=1` when the app isn't installed), the app's download, and the address and code to type. The code isn't checked or used here. |

## Web app routing

The server serves the SvelteKit static build for every non-API GET path (SPA fallback to `index.html`),
except `/api/*`, `/s/*`, `/app*`, `/pair/*` and `/health`.
