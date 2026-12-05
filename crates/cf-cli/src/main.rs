//! cf-cli: drives the same cf-core backup engine the phone uses, so backup can be tested on a PC,
//! and builds/signs release bundles for the seamless updater.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use anyhow::{Context, Result, bail};
use base64::Engine;
use cf_core::{BackupListener, Core, FileOpener, LocalItem, Progress};
use cf_proto::{AndroidBuild, DeviceHello, ReleaseAsset, ReleaseManifest};
use clap::{Parser, Subcommand};
use ed25519_dalek::Signer;

#[derive(Parser)]
#[command(
    name = "cf-cli",
    version,
    about = "Cloudform test client and release tool"
)]
struct Cli {
    /// Folder holding this client's pairing and local database.
    #[arg(long, global = true)]
    profile: Option<PathBuf>,
    #[command(subcommand)]
    cmd: Cmd,
}

#[derive(Subcommand)]
enum Cmd {
    /// Pair with a pairing link from the web app (`<server>/pair/<code>` or `cloudform://pair?...`).
    Pair {
        link: String,
        #[arg(long, default_value = "cf-cli")]
        name: String,
    },
    /// Sign in with a password (no MFA step: for home-network testing).
    Login {
        server: String,
        username: String,
        #[arg(long, env = "CF_PASSWORD")]
        password: String,
        #[arg(long, default_value = "cf-cli")]
        name: String,
    },
    /// Back up every photo and video below these folders.
    Backup { dirs: Vec<PathBuf> },
    /// Show queue state and the server's view of this device.
    Status,
    /// Pull the library listing into the local copy and print counts.
    Sync,
    /// Ask the server to re-hash backed-up files; prints the ones safe to delete locally.
    Verify { files: Vec<PathBuf> },
    /// Move photos this device backed up (by uid) to the Trash on the server, like the app's Delete.
    Trash {
        uids: Vec<String>,
        /// Only print which of them this device may delete.
        #[arg(long)]
        check: bool,
    },
    /// List what this account deleted (its Trash).
    TrashList,
    /// Put a Trash entry back.
    Restore { id: i64 },
    /// Make a release signing key (keep the secret file out of the repo).
    Keygen {
        #[arg(long)]
        out: PathBuf,
    },
    /// Build a signed release: server zip (+ APK), manifest.json and manifest.json.sig.
    Release {
        #[arg(long)]
        version: String,
        #[arg(long)]
        exe: PathBuf,
        #[arg(long)]
        apk: Option<PathBuf>,
        #[arg(long)]
        apk_code: Option<i64>,
        /// Secret key file from `keygen` (or set CLOUDFORM_RELEASE_KEY to its hex).
        #[arg(long)]
        key: Option<PathBuf>,
        #[arg(long)]
        out: PathBuf,
        #[arg(long, default_value = "")]
        notes: String,
        /// Also write releases.json, a GitHub-style feed whose asset URLs start here (local update tests).
        #[arg(long)]
        feed_base: Option<String>,
        /// A folder to ship inside the server zip under its own name (e.g. `ffmpeg`).
        #[arg(long)]
        extra_dir: Vec<PathBuf>,
    },
}

#[derive(serde::Serialize, serde::Deserialize)]
struct Profile {
    server_url: String,
    token: String,
    #[serde(default)]
    alt_urls: Vec<String>,
}

fn profile_dir(p: &Option<PathBuf>) -> PathBuf {
    p.clone().unwrap_or_else(|| {
        std::env::var_os("APPDATA")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("."))
            .join("cloudform-cli")
    })
}

fn hello(name: &str) -> DeviceHello {
    DeviceHello {
        name: name.into(),
        platform: "cli".into(),
        app_version: env!("CARGO_PKG_VERSION").into(),
        app_version_code: 0,
    }
}

fn save(dir: &Path, server_url: &str, token: &str, alt_urls: &[String]) -> Result<()> {
    std::fs::create_dir_all(dir)?;
    std::fs::write(
        dir.join("profile.json"),
        serde_json::to_vec_pretty(&Profile {
            server_url: server_url.into(),
            token: token.into(),
            alt_urls: alt_urls.to_vec(),
        })?,
    )?;
    Ok(())
}

fn open(dir: &Path) -> Result<Core> {
    let core = Core::open(dir)?;
    let p: Profile = serde_json::from_slice(
        &std::fs::read(dir.join("profile.json"))
            .context("not paired yet: run `cf-cli pair <link>`")?,
    )?;
    core.set_session(&p.server_url, &p.token, &p.alt_urls)?;
    Ok(core)
}

struct PathOpener;
impl FileOpener for PathOpener {
    fn open(&self, local_id: &str) -> cf_core::Result<std::fs::File> {
        Ok(std::fs::File::open(local_id)?)
    }
}

struct Printer;
impl BackupListener for Printer {
    fn on_progress(&self, p: Progress) {
        eprint!(
            "\r{:?}: {}/{} items, {:.1}/{:.1} MB {}          ",
            p.phase,
            p.done,
            p.total,
            p.bytes_done as f64 / 1e6,
            p.bytes_total as f64 / 1e6,
            p.current.unwrap_or_default()
        );
    }
}

const MEDIA: &[&str] = &[
    "jpg", "jpeg", "png", "webp", "gif", "heic", "heif", "avif", "mp4", "mov", "m4v", "3gp", "mkv",
    "webm",
];

fn scan(dirs: &[PathBuf]) -> Vec<LocalItem> {
    let mut out = vec![];
    for d in dirs {
        for e in walkdir::WalkDir::new(d)
            .into_iter()
            .filter_map(|e| e.ok())
            .filter(|e| e.file_type().is_file())
        {
            let p = e.path();
            let ext = p
                .extension()
                .map(|x| x.to_string_lossy().to_lowercase())
                .unwrap_or_default();
            if !MEDIA.contains(&ext.as_str()) {
                continue;
            }
            let Ok(md) = e.metadata() else { continue };
            let modified = md
                .modified()
                .ok()
                .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                .map(|d| d.as_millis() as i64)
                .unwrap_or(0);
            out.push(LocalItem {
                local_id: std::fs::canonicalize(p)
                    .unwrap_or_else(|_| p.to_path_buf())
                    .display()
                    .to_string(),
                name: p
                    .file_name()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .into_owned(),
                size: md.len(),
                modified_at: modified,
                taken_at: None,
                mime: None,
                source_dir: p
                    .parent()
                    .and_then(|x| x.file_name())
                    .map(|x| x.to_string_lossy().into_owned()),
            });
        }
    }
    out
}

#[tokio::main]
async fn main() -> Result<()> {
    let cli = Cli::parse();
    let dir = profile_dir(&cli.profile);
    match cli.cmd {
        Cmd::Pair { link, name } => {
            std::fs::create_dir_all(&dir)?;
            let core = Core::open(&dir)?;
            let (server, r) = core.pair(&link, hello(&name)).await?;
            save(&dir, &server, &r.token, &r.alt_urls)?;
            println!(
                "Paired with {} as device {} ({}).",
                r.server_name, r.device_id, r.user.display_name
            );
        }
        Cmd::Login {
            server,
            username,
            password,
            name,
        } => {
            std::fs::create_dir_all(&dir)?;
            let core = Core::open(&dir)?;
            match core
                .login(&server, &username, &password, hello(&name))
                .await?
            {
                cf_core::DeviceLogin::Paired(r) => {
                    save(&dir, server.trim_end_matches('/'), &r.token, &r.alt_urls)?;
                    println!("Signed in to {} as device {}.", r.server_name, r.device_id);
                }
                cf_core::DeviceLogin::MfaRequired { .. } => {
                    bail!("this server wants a second factor; pair with a QR link instead")
                }
            }
        }
        Cmd::Backup { dirs } => {
            let core = open(&dir)?;
            let items = scan(&dirs);
            let queued = core.enqueue(&items)?;
            println!(
                "Found {} media files, {queued} new or changed.",
                items.len()
            );
            let s = core
                .run_backup(Arc::new(PathOpener), Arc::new(Printer))
                .await?;
            eprintln!();
            println!(
                "Uploaded {}, already there {}, failed {}, {:.1} MB sent, {} left{}",
                s.uploaded,
                s.already_there,
                s.failed,
                s.bytes_uploaded as f64 / 1e6,
                s.remaining,
                s.stopped_reason
                    .map(|r| format!(" — stopped: {r}"))
                    .unwrap_or_default()
            );
            if s.failed > 0 {
                if let Some(e) = core.store.queue_stats()?.last_error {
                    println!("Last error: {e}");
                }
                std::process::exit(2);
            }
        }
        Cmd::Status => {
            let core = open(&dir)?;
            let q = core.store.queue_stats()?;
            println!(
                "Local queue: {} pending ({:.1} MB), {} failed, {} backed up",
                q.pending,
                q.pending_bytes as f64 / 1e6,
                q.failed,
                q.done
            );
            let st = core.client()?.device_status().await?;
            println!("{}", serde_json::to_string_pretty(&st)?);
        }
        Cmd::Sync => {
            let core = open(&dir)?;
            let n = core.sync_listing().await?;
            let f = cf_core::ListFilter::default();
            println!(
                "{n} changes; listing has {} items",
                core.store.item_count(&f)?
            );
            for m in core.store.month_counts(&f)?.iter().take(12) {
                println!("  {}  {}", m.key, m.count);
            }
        }
        Cmd::Verify { files } => {
            let core = open(&dir)?;
            // Each file as it is now, the way `backup` described it (an edited one doesn't count).
            let items: Vec<cf_core::ItemVersion> = files
                .iter()
                .filter_map(|p| {
                    let md = std::fs::metadata(p).ok()?;
                    let modified_at = md
                        .modified()
                        .ok()
                        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                        .map(|d| d.as_millis() as i64)
                        .unwrap_or(0);
                    Some(cf_core::ItemVersion {
                        local_id: std::fs::canonicalize(p)
                            .unwrap_or_else(|_| p.clone())
                            .display()
                            .to_string(),
                        size: md.len(),
                        modified_at,
                    })
                })
                .collect();
            for v in core.verify_for_free_up(&items).await? {
                println!("safe to delete: {v}");
            }
        }
        Cmd::Trash { uids, check: true } => {
            let r = open(&dir)?.trash_check(uids).await?;
            for t in r.trashed {
                println!("may delete {}", t.uid);
            }
            for u in r.refused {
                println!("may not delete {u}");
            }
        }
        Cmd::Trash { uids, check: false } => {
            let core = open(&dir)?;
            for t in core.trash_items(uids).await? {
                println!(
                    "trashed {} (local copy: {})",
                    t.uid,
                    t.local_id.unwrap_or_default()
                );
            }
        }
        Cmd::TrashList => {
            for t in open(&dir)?.client()?.trash_list().await? {
                println!("{} {}", t.id, t.original_path);
            }
        }
        Cmd::Restore { id } => {
            open(&dir)?.client()?.restore(id).await?;
            println!("restored {id}");
        }
        Cmd::Keygen { out } => {
            let mut seed = [0u8; 32];
            rand::RngCore::fill_bytes(&mut rand::rngs::OsRng, &mut seed);
            let sk = ed25519_dalek::SigningKey::from_bytes(&seed);
            let mut f = std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&out)
                .context("key file exists; refusing to overwrite it")?;
            f.write_all(hex::encode(seed).as_bytes())?;
            println!(
                "Secret key written to {} — back it up and keep it out of the repo.",
                out.display()
            );
            println!(
                "Public key (put in crates/cf-server/release-key.pub):\n{}",
                hex::encode(sk.verifying_key().as_bytes())
            );
        }
        Cmd::Release {
            version,
            exe,
            apk,
            apk_code,
            key,
            out,
            notes,
            feed_base,
            extra_dir,
        } => {
            release(
                &version,
                &exe,
                apk.as_deref(),
                apk_code,
                key.as_deref(),
                &out,
                &notes,
                feed_base.as_deref(),
                &extra_dir,
            )?;
        }
    }
    Ok(())
}

fn signing_key(key: Option<&Path>) -> Result<ed25519_dalek::SigningKey> {
    let hexs = match key {
        Some(p) => std::fs::read_to_string(p).with_context(|| format!("read {}", p.display()))?,
        None => std::env::var("CLOUDFORM_RELEASE_KEY")
            .context("pass --key or set CLOUDFORM_RELEASE_KEY")?,
    };
    let seed: [u8; 32] = hex::decode(hexs.trim())?
        .try_into()
        .map_err(|_| anyhow::anyhow!("key must be 32 bytes of hex"))?;
    Ok(ed25519_dalek::SigningKey::from_bytes(&seed))
}

/// Servers install only manifests signed by the secret half of this key.
const RELEASE_PUB: &str = include_str!("../../cf-server/release-key.pub");

/// The Android versionCode of version `x.y.z` (the same formula as android/app/build.gradle.kts).
fn version_code(v: &str) -> Result<i64> {
    let p: Vec<i64> = v
        .split('-')
        .next()
        .unwrap_or_default()
        .split('.')
        .map(str::parse)
        .collect::<Result<_, _>>()
        .with_context(|| format!("version {v} isn't x.y.z"))?;
    anyhow::ensure!(
        p.len() == 3 && p[1] < 100 && p[2] < 10_000,
        "version {v} must be x.y.z with y < 100 and z < 10000"
    );
    Ok(p[0] * 1_000_000 + p[1] * 10_000 + p[2])
}

fn asset(path: &Path, kind: &str) -> Result<ReleaseAsset> {
    let bytes = std::fs::read(path)?;
    Ok(ReleaseAsset {
        name: path
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned(),
        kind: kind.into(),
        size: bytes.len() as u64,
        blake3: blake3::hash(&bytes).to_hex().to_string(),
    })
}

#[allow(clippy::too_many_arguments)]
fn release(
    version: &str,
    exe: &Path,
    apk: Option<&Path>,
    apk_code: Option<i64>,
    key: Option<&Path>,
    out: &Path,
    notes: &str,
    feed_base: Option<&str>,
    extra_dirs: &[PathBuf],
) -> Result<()> {
    let v = version.trim_start_matches('v');
    let sk = signing_key(key)?;
    anyhow::ensure!(
        hex::encode(sk.verifying_key().as_bytes()) == RELEASE_PUB.trim(),
        "this isn't the release key in crates/cf-server/release-key.pub: servers would refuse the update"
    );
    std::fs::create_dir_all(out)?;
    let code = match apk_code {
        Some(c) => c,
        None => version_code(v)?,
    };
    // Server bundle: the exe plus the matching APK, so phones update after the server does.
    let zip_path = out.join(format!("cloudform-{v}-windows-x64.zip"));
    {
        let mut z = zip::ZipWriter::new(std::fs::File::create(&zip_path)?);
        let opts = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Deflated);
        z.start_file("cloudform.exe", opts)?;
        z.write_all(&std::fs::read(exe)?)?;
        // The tray icon program, when it was built next to the server (cargo builds both).
        let tray = exe.with_file_name("cloudform-tray.exe");
        if tray.is_file() {
            z.start_file("cloudform-tray.exe", opts)?;
            z.write_all(&std::fs::read(&tray)?)?;
        }
        if let Some(a) = apk {
            z.start_file("cloudform.apk", zip::write::SimpleFileOptions::default())?;
            z.write_all(&std::fs::read(a)?)?;
            z.start_file("cloudform.apk.json", opts)?;
            z.write_all(
                serde_json::json!({ "version_code": code, "version_name": v, "notes": notes })
                    .to_string()
                    .as_bytes(),
            )?;
        }
        for d in extra_dirs {
            let name = d
                .file_name()
                .context("--extra-dir needs a folder name")?
                .to_string_lossy()
                .into_owned();
            let mut files: Vec<PathBuf> = std::fs::read_dir(d)
                .with_context(|| format!("read {}", d.display()))?
                .flatten()
                .map(|e| e.path())
                .filter(|p| p.is_file())
                .collect();
            files.sort();
            for f in files {
                let file = f.file_name().unwrap_or_default().to_string_lossy();
                z.start_file(format!("{name}/{file}"), opts)?;
                z.write_all(&std::fs::read(&f)?)?;
            }
        }
        z.finish()?;
    }
    let mut assets = vec![asset(&zip_path, "server-windows-x64")?];
    if let Some(a) = apk {
        let dst = out.join(format!("cloudform-{v}.apk"));
        std::fs::copy(a, &dst)?;
        assets.push(asset(&dst, "android-apk")?);
    }
    let manifest = ReleaseManifest {
        version: v.into(),
        released_at: std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)?
            .as_millis() as i64,
        notes: notes.into(),
        assets,
        android: apk.map(|_| AndroidBuild {
            version_code: code,
            version_name: v.into(),
            min_sdk: 30,
        }),
    };
    let bytes = serde_json::to_vec_pretty(&manifest)?;
    std::fs::write(out.join("manifest.json"), &bytes)?;
    let sig = base64::engine::general_purpose::STANDARD.encode(sk.sign(&bytes).to_bytes());
    std::fs::write(out.join("manifest.json.sig"), &sig)?;
    println!(
        "Release {v} written to {} (public key {}).",
        out.display(),
        hex::encode(sk.verifying_key().as_bytes())
    );
    if let Some(base) = feed_base {
        // A GitHub-API-shaped feed for local update drills (assets under <base>/<version>/).
        let feed_path = out.parent().unwrap_or(out).join("releases.json");
        let mut feed: Vec<serde_json::Value> = std::fs::read(&feed_path)
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default();
        feed.retain(|r| r["tag_name"] != format!("v{v}"));
        let dir_name = out
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
        let mut names: Vec<String> = manifest.assets.iter().map(|a| a.name.clone()).collect();
        names.extend(["manifest.json".to_string(), "manifest.json.sig".to_string()]);
        let assets: Vec<serde_json::Value> = names
            .iter()
            .map(|n| {
                let url = format!("{}/{dir_name}/{n}", base.trim_end_matches('/'));
                serde_json::json!({ "name": n, "url": url, "browser_download_url": url, "size": std::fs::metadata(out.join(n)).map(|m| m.len()).unwrap_or(0) })
            })
            .collect();
        feed.push(serde_json::json!({ "tag_name": format!("v{v}"), "draft": false, "prerelease": false, "assets": assets }));
        std::fs::write(&feed_path, serde_json::to_vec_pretty(&feed)?)?;
        println!("Feed updated: {}", feed_path.display());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::version_code;

    #[test]
    fn version_codes_grow_with_the_build_number() {
        assert_eq!(version_code("0.1.0").unwrap(), 10_000);
        assert_eq!(version_code("0.1.57").unwrap(), 10_057);
        assert_eq!(version_code("1.2.3-beta").unwrap(), 1_020_003);
        // The old formula gave 0.1.100 the code of 0.2.0; builds past 99 must stay below 0.2.
        assert!(version_code("0.1.9999").unwrap() < version_code("0.2.0").unwrap());
        assert!(version_code("0.1.10000").is_err());
        assert!(version_code("0.1").is_err());
    }
}
