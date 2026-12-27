# Developing CloudForm

How the repository is laid out, how to build and test it, and how releases and signing work. For
what CloudForm does and how to install it, see the [README](../README.md).

## Layout

| Path | What |
| --- | --- |
| `crates/cf-server` | `cloudform.exe`: HTTP API, backup ingest, folder scanner, auth/MFA/passkeys, sharing, updates, Windows service and supervisor; `cloudform-tray.exe`, the tray icon |
| `crates/cf-media` | Decoding, thumbnails, thumbhash, metadata and GPS stripping, run in isolated worker processes |
| `crates/cf-core`, `crates/cf-ffi` | The phone's backup engine and listing cache in Rust, with UniFFI bindings for Kotlin |
| `crates/cf-cli` | Test client (same engine as the phone) and release signing |
| `crates/cf-proto` | API types; routes in [`api.md`](api.md) |
| `web/` | SvelteKit web app, embedded into `cloudform.exe` |
| `android/` | Kotlin + Jetpack Compose app |
| `design/` | Design tokens shared by the web app and the Compose theme |
| `installer/` | `Cloudform-Setup.exe` (Inno Setup script) and the app icon |
| `scripts/` | Release keys, test scripts and drills (see Tests) |
| `docs/` | [`architecture.md`](architecture.md) (data layout, backup rules, update design), [`api.md`](api.md), [`migration.md`](migration.md), and the README's screenshots in `images/` |

## Build

Requirements: Rust (stable), Node 24, JDK 17 and the Android SDK with NDK 29 for the phone app, and
`ffmpeg`/`ffprobe` on PATH (video posters and HEIC).

```powershell
cd web; npm ci; npm run build; cd ..          # web app (embedded at compile time)
cargo build --release -p cf-server -p cf-cli  # target\release\cloudform.exe and cf-cli.exe
cd android; .\gradlew assembleDebug           # builds the Rust core with cargo-ndk, then the APK
```

Android also needs `rustup target add aarch64-linux-android x86_64-linux-android` and
`cargo install cargo-ndk`. Add `-PskipRust` to reuse the last Rust build.

Run a build in a terminal instead of as the service (`cloudform.exe install` in an administrator
terminal installs a local build as the service):

```powershell
target\release\cloudform.exe serve --data-dir .\data --listen 0.0.0.0:8420
```

`npm run mock` in `web/` serves the web app against a mock API, without the Rust server.

## Releases and updates

Releases are signed: `manifest.json` lists every asset with its BLAKE3 hash and is signed with an
Ed25519 key whose public half is compiled into the server (`crates/cf-server/release-key.pub`).
Servers check GitHub Releases daily, verify, install at a quiet hour under the supervisor,
health-check the new version, and roll back (restoring a state snapshot) if it isn't healthy. Phones
update from their own server after it updates. Setup and the server zip it's built from carry an
LGPL ffmpeg build in `ffmpeg\` (`scripts/fetch-ffmpeg.sh`, checksum-verified), so installs need
nothing else.

Every push to `main` (docs and Markdown aside) builds and publishes a signed release
(`.github/workflows/release.yml`): `v<major>.<minor>.<build>`, with major.minor from `Cargo.toml` and
build = one more than the latest release's (from its tag), so don't delete release tags. All of CI's
tests (`ci.yml`), the phone's app and the server's programs run side by side, and nothing is signed or
released if one of them fails. Once all are done it signs, builds
`Cloudform-Setup.exe` from the signed server zip (`installer/Cloudform.iss`, Inno Setup 6) and tests
it on the runner first: a silent install, the service answering as the new version, and a silent
uninstall that leaves no service or files. The notes list the commits since the previous release.

The release file names, the service name, the install folder and the data folder keep the original
spelling (`Cloudform-Setup.exe`, `Cloudform`, `C:\Program Files\Cloudform`,
`C:\ProgramData\Cloudform`) so installed copies keep updating; only the name people read is
"CloudForm".

### Signing keys

Signing keys come from `scripts\release-key.ps1`, run once on the development PC. It creates the
Android release keystore in `keys\` (gitignored) with a random password that is never shown: it is
kept encrypted with Windows DPAPI, readable only by your Windows account. It then sets the five
repository secrets through `gh` (values on standard input, never on a command line): the four
`CLOUDFORM_KEY*` ones and `CLOUDFORM_RELEASE_KEY`, read from
`%USERPROFILE%\.cloudform\release-signing.key` (from `cf-cli keygen`; its public half is
`crates/cf-server/release-key.pub`). Last, it starts a release build. `-SecretsOnly` sets the secrets
again, and `-ShowPassword` prints the keystore password for your backup. Without the secrets nothing
is published, and `cf-cli release` refuses any key other than the release key.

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
dates. The e2e script also covers the nightly backup self-check. CI (`.github/workflows/ci.yml`; on
pull requests, and as part of every release) runs `cargo fmt --check`,
`cargo clippy --workspace --all-targets -- -D warnings`, the unit tests, `npm run check` and the
Android build.

`scripts/make-test-media.py` builds a fake camera roll; `scripts/adb-ui.sh` has small helpers for
driving the app on an emulator. The `android/benchmark` module holds the Baseline Profile generator
and the 120 Hz scroll benchmark (`gradlew :benchmark:connectedBenchmarkReleaseAndroidTest
:benchmark:verifyFrameGate`, on a paired physical device).
