# Cloudform

One self-hosted app for a family's photos: phones back up into ordinary folders on a Windows PC,
everyone browses the whole library on the phone or the web, and friends open share links in any
browser. It replaces a photo server, a sync tool and a file server with one service.

- **Backup:** QR-code pairing, automatic background backup of chosen phone folders into year folders
  (`2026\`, `2027\`, … created on their own), chunked resumable uploads, every file hash-verified,
  nothing ever overwritten by a phone. Each account's phones can back up into a folder of its own
  (say, the in-laws'), anywhere on the PC.
- **Groups:** "Us", "In-laws", "Parents": each group's folders are seen only by its members, admins
  included, and its phones back up into its own folder. A group's photos can also be encrypted on
  the PC, opened only for its members, with a printed recovery code for when everyone is locked out.
- **Gallery:** your folders exactly as Explorer shows them, a date timeline across all of them,
  curated albums and folder albums (real subfolders), any folder shown in Albums as it is with its
  subfolders as sub-albums, favorites, search, full-quality video.
  Immich's albums come over in one step; the photos stay where they are.
- **Sharing:** links for photos, albums, folders and files with expiry, password and "Download all";
  locations are stripped unless you allow them; chat apps show a preview.
- **Careful deletes:** deleted files wait in a Trash folder on their own drive (30 days), every
  delete asks first and shows what it affects, its button works only after a second, and Undo is
  offered right after. Each account deletes only what it added (admins anything), and a phone
  only a mistaken picture it backed up in the last 30 days.
- **Music sync (optional):** TrueForm phones keep a copy of the music folders their owner picks and
  stay in step with the PC; music added or deleted on a phone reaches the PC only after its owner
  confirms it there (Settings → Music sync).
- **Low admin:** one Windows service with SQLite built in, a health page and phone alerts, nightly
  state snapshots, and seamless signed updates for the server, web app and phone app with
  automatic rollback.

Status: early development (0.1). Expect rough edges; never point an early build at the only copy of anything.

## Layout

| Path | What |
| --- | --- |
| `crates/cf-server` | `cloudform.exe`: HTTP API, backup ingest, folder scanner, auth/MFA/passkeys, sharing, updates, Windows service and supervisor; `cloudform-tray.exe`, the tray icon |
| `crates/cf-media` | Decoding, thumbnails, thumbhash, metadata and GPS stripping, run in isolated worker processes |
| `crates/cf-core`, `crates/cf-ffi` | The phone's backup engine and listing cache in Rust, with UniFFI bindings for Kotlin |
| `crates/cf-cli` | Test client (same engine as the phone) and release signing |
| `crates/cf-proto` | API types; routes in [`docs/api.md`](docs/api.md) |
| `web/` | SvelteKit web app, embedded into `cloudform.exe` |
| `android/` | Kotlin + Jetpack Compose app |
| `design/` | Design tokens shared by the web app and the Compose theme |
| `installer/` | `Cloudform-Setup.exe` (Inno Setup script) and the app icon |
| `scripts/` | Release keys, test scripts and drills (see Tests) |

See [`docs/architecture.md`](docs/architecture.md) for the data layout, backup rules and update design,
and [`docs/migration.md`](docs/migration.md) for moving over from Syncthing, Immich and Nextcloud.

## Build

Requirements: Rust (stable), Node 24, JDK 17 and the Android SDK/NDK 29 for the phone app, and
`ffmpeg`/`ffprobe` on PATH (video posters and HEIC).

```powershell
cd web; npm ci; npm run build; cd ..          # web app (embedded at compile time)
cargo build --release -p cf-server -p cf-cli  # target\release\cloudform.exe and cf-cli.exe
cd android; .\gradlew assembleDebug           # builds the Rust core with cargo-ndk, then the APK
```

Android also needs `rustup target add aarch64-linux-android x86_64-linux-android` and
`cargo install cargo-ndk`. Add `-PskipRust` to reuse the last Rust build.

## Install

Download `Cloudform-Setup.exe` from the
[latest release](https://github.com/rockenrooster/cloudform/releases/latest) and run it. It isn't
code-signed yet, so Windows SmartScreen may ask first: More info → Run anyway. Setup installs
Cloudform as a Windows service that starts with Windows (data in `C:\ProgramData\Cloudform`; your
photo folders are never changed by installing), opens the firewall for phones, and opens the
first-run setup in your browser (library folders, account, two-step sign-in, phone pairing).

There's no console window. A tray icon, green while Cloudform answers, starts at every sign-in:
click it to open Cloudform, or right-click for Pair a phone, Health and Updates. Cloudform in the
Start menu opens it too. Uninstall from Settings → Apps; your folders and the data folder stay.
Installed servers update themselves, and running a newer setup also updates in place. To try it beside
an existing setup, follow "Trying it out" in [`docs/migration.md`](docs/migration.md).

For development, run it in a terminal instead (`cloudform.exe install` in an administrator terminal
installs a local build as the service):

```powershell
target\release\cloudform.exe serve --data-dir .\data --listen 0.0.0.0:8420
```

The service runs as the low-privilege `NT SERVICE\Cloudform` account. If it can't read or write a
folder you add as a library, the web app shows the command to run in PowerShell as administrator:
`& "C:\Program Files\Cloudform\cloudform.exe" grant "D:\Photos" --write` (without `--write` for a
read-only folder).

Settings → Network → "Who handles the HTTPS certificate" picks the setup. **My reverse proxy**
(default): the proxy holds the certificate; add its address under Trusted proxies and allow 8 MB
request bodies and long timeouts in it. Requests with forwarding headers from any other peer count
as coming from outside your home. **Cloudform**: it gets and renews a Let's Encrypt certificate for
your domain itself (forward port 443 to the PC; the installer opens it in Windows Firewall).

Phones trust what Android trusts: certificates from public authorities (Let's Encrypt and the like,
which is what reverse proxies normally use), and your own CA once it's installed on the phone
(search the phone's Settings for "CA certificate"). A certificate the phone doesn't trust shows as
such when pairing, not as "can't reach".

Every account signs in with its password and a code from an authenticator app such as Google
Authenticator; a new account sets it up at its first sign-in (from a browser at home).

## Releases and updates

Releases are signed: `manifest.json` lists every asset with its BLAKE3 hash and is signed with an
Ed25519 key whose public half is compiled into the server (`crates/cf-server/release-key.pub`).
Servers check GitHub Releases daily, verify, install at a quiet hour under the supervisor, health-check
the new version, and roll back (restoring a state snapshot) if it isn't healthy. Phones update from
their own server after it updates. Setup and the server zip it's built from carry an LGPL ffmpeg
build in `ffmpeg\` (`scripts/fetch-ffmpeg.sh`, checksum-verified), so installs need nothing else;
the health page shows which ffmpeg is in use, and also warns when Windows reports a failing drive.

Every push to `main` (docs and Markdown aside) builds and publishes a signed release
(`.github/workflows/release.yml`): `v<major>.<minor>.<build>`, with major.minor from `Cargo.toml` and
build = one more than the latest release's (from its tag), so don't delete release tags. It builds
`Cloudform-Setup.exe` from the signed server zip (`installer/Cloudform.iss`, Inno Setup 6) and tests
it on the runner first: a silent install, the service answering as the new version, and a silent
uninstall that leaves no service or files. The notes list the commits since the previous release.

Signing keys come from `scripts\release-key.ps1`, run once on the development PC. It creates the
Android release keystore in `keys\` (gitignored) with a random password that is never shown: it is
kept encrypted with Windows DPAPI, readable only by your Windows account. It then sets the five
repository secrets through `gh` (values on standard input, never on a command line): the four
`CLOUDFORM_KEY*` ones and `CLOUDFORM_RELEASE_KEY`, read from `%USERPROFILE%\.cloudform\release-signing.key`
(from `cf-cli keygen`; its public half is `crates/cf-server/release-key.pub`). Last, it starts a
release build. `-SecretsOnly` sets the secrets again, and `-ShowPassword` prints the keystore password
for your backup. Without the secrets nothing is published, and `cf-cli release` refuses any key other
than the release key.

Back up `keys\` and the signing key off the PC. Losing the Android key means every phone must
uninstall and reinstall; losing the release key means shipping a new public key by hand. Keys never
go in the repository.

## Tests

```bash
cargo test --workspace                 # unit tests
bash scripts/e2e-smoke.sh              # live server + CLI: backup, albums, Immich album import (a fake
                                       # Immich), shares, trash, security, renames, and killing
                                       # client/server mid-upload
bash scripts/e2e-music.sh              # music sync for TrueForm: index, feed, downloads, uploads, deletes,
                                       # Undo, another account's rights, an offline drive, the switch
bash scripts/update-drill.sh           # supervisor: signed update (tray program too), broken update
                                       # rolls back, power cut mid-update
bash scripts/identity-check.sh <dir>   # albums/hearts/links survive Explorer renames, restarts and a
                                       # deleted cache; run with <dir> on a normal drive and on a pool
bash scripts/phone-reboot-test.sh <lib> [network]
                                       # emulator/phone rebooted (or Wi-Fi and data cut) mid-upload:
                                       # backup carries on by itself, every video arrives intact, once
bash scripts/scale-test.sh [count]     # 10k photos: backup, re-run, listing sync, deleted cache rebuild
cargo +nightly fuzz run media_parsers  # fuzz the metadata/GPS parsers (CI runs it on Linux)
```

Unit tests include property tests (proptest) for the upload protocol, path safety, name clashes and
dates. The e2e script also covers the nightly backup self-check.

`scripts/make-test-media.py` builds a fake camera roll; `scripts/adb-ui.sh` has small helpers for
driving the app on an emulator. The `android/benchmark` module holds the Baseline Profile generator
and the 120 Hz scroll benchmark (`gradlew :benchmark:connectedBenchmarkReleaseAndroidTest
:benchmark:verifyFrameGate`, on a paired physical device).

## License

All rights reserved. No license is granted to use, copy or distribute this code.
