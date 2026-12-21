//! cloudform.exe: the server, its supervisor/service, the media worker and admin commands.

mod albums;
mod api;
mod app;
mod auth;
mod cache;
mod cast;
mod crypto;
mod db;
mod edit;
mod error;
mod files;
mod fsutil;
mod groups;
mod health;
mod immich;
mod ingest;
mod library;
mod library_api;
mod media;
mod mfa;
mod music;
mod net;
mod priority;
mod private;
mod programs;
mod scanner;
mod schema;
mod service;
mod setup_link;
mod shares;
mod storage;
mod supervisor;
mod tasks;
mod templates;
mod tls;
mod updates;
mod web;
mod webauthn;

use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use anyhow::{Context, Result};
use clap::{Parser, Subcommand};

#[derive(Parser)]
#[command(
    name = "cloudform",
    version,
    about = "Photo backup, gallery and sharing for your family"
)]
struct Cli {
    #[command(subcommand)]
    cmd: Option<Cmd>,
}

#[derive(clap::Args, Clone)]
struct Common {
    /// Where CloudForm keeps its state, cache, logs and snapshots.
    #[arg(long, env = "CLOUDFORM_DATA_DIR", default_value_os_t = default_data_dir())]
    data_dir: PathBuf,
    /// Address to listen on.
    #[arg(long, env = "CLOUDFORM_LISTEN", default_value = "0.0.0.0:8420")]
    listen: SocketAddr,
}

#[derive(Subcommand)]
enum Cmd {
    /// Run the server in this terminal.
    Serve {
        #[command(flatten)]
        common: Common,
        /// Thumbnail cache folder (defaults to <data-dir>\cache; keep it on an SSD).
        #[arg(long, env = "CLOUDFORM_CACHE_DIR")]
        cache_dir: Option<PathBuf>,
    },
    /// Run the supervisor in this terminal (what the service does): swaps versions and rolls back.
    Supervise {
        #[command(flatten)]
        common: Common,
        #[arg(long, default_value_os_t = default_install_dir())]
        install_dir: PathBuf,
    },
    /// Entry point for the Windows Service Control Manager.
    #[command(hide = true)]
    Service {
        #[command(flatten)]
        common: Common,
        #[arg(long, default_value_os_t = default_install_dir())]
        install_dir: PathBuf,
    },
    /// Install CloudForm as a Windows service that starts at boot (administrator terminal).
    Install {
        #[command(flatten)]
        common: Common,
        #[arg(long, default_value_os_t = default_install_dir())]
        install_dir: PathBuf,
        /// Keep the window open on errors (double-click setup).
        #[arg(long, hide = true)]
        wait: bool,
    },
    /// Remove the Windows service (keeps your folders and the data folder).
    Uninstall,
    /// Let the service read (or with --write, modify) a library folder.
    Grant {
        path: PathBuf,
        #[arg(long)]
        write: bool,
    },
    /// Isolated media decoder (started by the server; speaks JSON over stdin/stdout).
    #[command(hide = true)]
    Worker,
    /// Set a new random password for an account (for when you're locked out).
    ResetPassword {
        username: String,
        #[arg(long, env = "CLOUDFORM_DATA_DIR", default_value_os_t = default_data_dir())]
        data_dir: PathBuf,
        /// Also turn off two-step sign-in for the account.
        #[arg(long)]
        reset_mfa: bool,
    },
    /// Write a state snapshot now.
    Snapshot {
        #[arg(long, env = "CLOUDFORM_DATA_DIR", default_value_os_t = default_data_dir())]
        data_dir: PathBuf,
    },
}

fn default_data_dir() -> PathBuf {
    std::env::var_os("ProgramData")
        .map(|p| PathBuf::from(p).join("Cloudform"))
        .unwrap_or_else(|| PathBuf::from("cloudform-data"))
}

fn default_install_dir() -> PathBuf {
    std::env::var_os("ProgramFiles")
        .map(|p| PathBuf::from(p).join("Cloudform"))
        .unwrap_or_else(|| PathBuf::from("cloudform-install"))
}

fn init_logs(
    dir: Option<&std::path::Path>,
    console: bool,
) -> Option<tracing_appender::non_blocking::WorkerGuard> {
    use tracing_subscriber::{EnvFilter, fmt, layer::SubscriberExt, util::SubscriberInitExt};
    let filter = EnvFilter::try_from_env("CLOUDFORM_LOG")
        .unwrap_or_else(|_| EnvFilter::new("info,tower_http=warn,hyper=warn"));
    let (file_layer, guard) = match dir {
        Some(d) => {
            let _ = std::fs::create_dir_all(d);
            match tracing_appender::rolling::Builder::new()
                .rotation(tracing_appender::rolling::Rotation::DAILY)
                .filename_prefix("cloudform")
                .filename_suffix("log")
                .max_log_files(14)
                .build(d)
            {
                Ok(appender) => {
                    let (nb, g) = tracing_appender::non_blocking(appender);
                    (Some(fmt::layer().with_ansi(false).with_writer(nb)), Some(g))
                }
                Err(_) => (None, None),
            }
        }
        None => (None, None),
    };
    let console_layer = console.then(|| fmt::layer().with_writer(std::io::stderr));
    let _ = tracing_subscriber::registry()
        .with(filter)
        .with(file_layer)
        .with(console_layer)
        .try_init();
    guard
}

fn main() -> Result<()> {
    let cli = Cli::parse();
    #[cfg(windows)]
    if cli.cmd.is_none() && service::launched_from_explorer() {
        return double_click_setup();
    }
    let cmd = cli.cmd.unwrap_or(Cmd::Serve {
        common: Common {
            data_dir: std::env::var_os("CLOUDFORM_DATA_DIR")
                .map(PathBuf::from)
                .unwrap_or_else(default_data_dir),
            listen: std::env::var("CLOUDFORM_LISTEN")
                .unwrap_or_else(|_| "0.0.0.0:8420".into())
                .parse()?,
        },
        cache_dir: None,
    });
    // The server's own work runs at the lowest priority (priority.rs); setup and the rest are interactive.
    if matches!(
        cmd,
        Cmd::Worker | Cmd::Serve { .. } | Cmd::Supervise { .. } | Cmd::Service { .. }
    ) {
        priority::lower();
    }
    match cmd {
        Cmd::Worker => cf_media::worker::serve(),
        Cmd::Serve { common, cache_dir } => {
            let _g = init_logs(Some(&common.data_dir.join("logs")), true);
            let code = tokio::runtime::Builder::new_multi_thread()
                .enable_all()
                .build()?
                .block_on(serve(common, cache_dir))?;
            drop(_g);
            std::process::exit(code);
        }
        Cmd::Supervise {
            common,
            install_dir,
        } => {
            let _g = init_logs(Some(&common.data_dir.join("logs")), true);
            supervisor::ensure_not_running_twice(common.listen)?;
            let stop = Arc::new(AtomicBool::new(false));
            ctrlc_flag(stop.clone());
            supervisor::run(
                supervisor::Config {
                    install: install_dir,
                    data: common.data_dir,
                    listen: common.listen,
                    console: true,
                },
                stop,
            )
        }
        Cmd::Service {
            common,
            install_dir,
        } => {
            let _g = init_logs(Some(&common.data_dir.join("logs")), false);
            #[cfg(windows)]
            {
                service::run_service_with(service::ServiceArgs {
                    data: common.data_dir,
                    install: install_dir,
                    listen: common.listen,
                })
            }
            #[cfg(not(windows))]
            {
                let _ = (common, install_dir);
                service::run_service()
            }
        }
        Cmd::Install {
            common,
            install_dir,
            wait,
        } => {
            #[cfg(windows)]
            {
                let r = service::install(&install_dir, &common.data_dir, common.listen);
                if let (true, Err(e)) = (wait, &r) {
                    println!("\nSetup didn't finish: {e:#}\n\nPress Enter to close.");
                    let _ = std::io::stdin().read_line(&mut String::new());
                }
                r
            }
            #[cfg(not(windows))]
            {
                let _ = (common, install_dir, wait);
                anyhow::bail!("install is Windows-only")
            }
        }
        Cmd::Uninstall => {
            #[cfg(windows)]
            {
                service::uninstall()
            }
            #[cfg(not(windows))]
            {
                anyhow::bail!("uninstall is Windows-only")
            }
        }
        Cmd::Grant { path, write } => {
            #[cfg(windows)]
            {
                service::grant(&path, write)
            }
            #[cfg(not(windows))]
            {
                let _ = (path, write);
                anyhow::bail!("grant is Windows-only")
            }
        }
        Cmd::ResetPassword {
            username,
            data_dir,
            reset_mfa,
        } => reset_password(&data_dir, &username, reset_mfa),
        Cmd::Snapshot { data_dir } => {
            let _g = init_logs(None, true);
            tokio::runtime::Builder::new_multi_thread()
                .enable_all()
                .build()?
                .block_on(async {
                    let app = app::App::open(app::AppConfig {
                        data_dir,
                        cache_dir: None,
                        install_dir: None,
                        supervised: false,
                        listen: "127.0.0.1:0".parse()?,
                        worker_program: std::env::current_exe()?,
                    })
                    .await?;
                    let p = tasks::snapshot(&app).await?;
                    println!("Snapshot written: {}", p.display());
                    Ok(())
                })
        }
    }
}

fn ctrlc_flag(flag: Arc<AtomicBool>) {
    std::thread::spawn(move || {
        if let Ok(rt) = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
        {
            rt.block_on(async {
                let _ = tokio::signal::ctrl_c().await;
            });
            flag.store(true, Ordering::SeqCst);
        }
    });
}

async fn serve(common: Common, cache_dir: Option<PathBuf>) -> Result<i32> {
    let supervised = std::env::var("CLOUDFORM_SUPERVISED").as_deref() == Ok("1");
    let install_dir = std::env::var_os("CLOUDFORM_INSTALL_DIR").map(PathBuf::from);
    if supervised && install_dir.is_some() {
        // The service swapped versions by itself (an update, a rollback): Programs and Features says which.
        programs::sync(app::VERSION);
    }
    let app = app::App::open(app::AppConfig {
        data_dir: common.data_dir.clone(),
        cache_dir,
        install_dir,
        supervised,
        listen: common.listen,
        worker_program: std::env::current_exe()?,
    })
    .await?;
    if app.settings().keep_awake {
        fsutil::keep_awake();
    }
    let listener = tokio::net::TcpListener::bind(common.listen)
        .await
        .with_context(|| format!("listen on {}", common.listen))?;
    tracing::info!(
        "CloudForm {} listening on http://{} (data: {})",
        app::VERSION,
        common.listen,
        common.data_dir.display()
    );
    private::startup(&app).await;
    edit::startup(&app).await;
    scanner::start(&app);
    music::start(&app);
    tasks::start(&app);
    tls::start(&app);
    if supervised {
        // The supervisor closes our stdin to ask for a clean stop.
        let a = app.clone();
        std::thread::spawn(move || {
            let mut sink = Vec::new();
            let _ = std::io::Read::read_to_end(&mut std::io::stdin(), &mut sink);
            a.shutdown.cancel();
        });
    }
    let a = app.clone();
    tokio::spawn(async move {
        if tokio::signal::ctrl_c().await.is_ok() {
            a.shutdown.cancel();
        }
    });
    let router = api::router(app.clone());
    serve_until(listener, router, app.shutdown.clone(), STOP_GRACE).await?;
    tracing::info!("CloudForm stopped");
    Ok(app.exit_code.load(Ordering::SeqCst))
}

/// How long requests still running at a stop get to finish (as the HTTPS listener allows).
const STOP_GRACE: std::time::Duration = std::time::Duration::from_secs(10);

/// Serves until `stop`, then lets running requests finish for up to `grace`. A video someone is
/// watching, or a song a phone is fetching, can take an hour: an update or a restart doesn't wait
/// for it (players and phones pick up again with a byte range).
async fn serve_until(
    listener: tokio::net::TcpListener,
    router: axum::Router,
    stop: tokio_util::sync::CancellationToken,
    grace: std::time::Duration,
) -> std::io::Result<()> {
    use axum::serve::ListenerExt;
    // Answers go out whole at once: the end of a small one doesn't wait for the other side to say
    // it has the rest (Nagle's algorithm), which holds up each picture in a grid.
    let listener = listener.tap_io(|s| {
        let _ = s.set_nodelay(true);
    });
    let server = axum::serve(
        listener,
        router.into_make_service_with_connect_info::<SocketAddr>(),
    )
    .with_graceful_shutdown(stop.clone().cancelled_owned());
    tokio::select! {
        r = std::future::IntoFuture::into_future(server) => r,
        _ = async {
            stop.cancelled().await;
            tokio::time::sleep(grace).await;
        } => {
            tracing::warn!("requests still running {}s after the stop; ending them", grace.as_secs());
            Ok(())
        }
    }
}

/// Double-clicking cloudform.exe installs (or updates) the service, then opens the setup page.
#[cfg(windows)]
fn double_click_setup() -> Result<()> {
    let pause = |msg: &str| {
        println!("{msg}");
        let _ = std::io::stdin().read_line(&mut String::new());
    };
    println!(
        "CloudForm {}\n\n\
         This sets CloudForm up on this PC: it runs in the background, starts with\n\
         Windows, keeps its data in {}, and phones reach it on port 8420.\n\
         Your photo folders are never changed by installing.\n",
        app::VERSION,
        default_data_dir().display()
    );
    println!("Press Enter to install (Windows asks for permission), or close this window.");
    if std::io::stdin().read_line(&mut String::new())? == 0 {
        return Ok(()); // no keyboard here: never ask for elevation unattended
    }
    match service::run_elevated("install --wait") {
        Ok(0) => {
            println!(
                "CloudForm is running. Opening http://localhost:8420/ to finish setup in your browser."
            );
            let _ = std::process::Command::new("cmd")
                .args(["/C", "start", "", "http://localhost:8420/"])
                .status();
            // The status icon, for this signed-in user now (later sign-ins start it themselves).
            service::start_tray(&default_install_dir(), 8420);
            std::thread::sleep(std::time::Duration::from_secs(5));
            Ok(())
        }
        Ok(code) => {
            pause(&format!(
                "Setup didn't finish (code {code}). Press Enter to close."
            ));
            Ok(())
        }
        Err(e) => {
            pause(&format!("{e:#}\nPress Enter to close."));
            Ok(())
        }
    }
}

fn reset_password(data_dir: &std::path::Path, username: &str, reset_mfa: bool) -> Result<()> {
    let paths = app::Paths::new(data_dir, None, None);
    let db = db::Db::open(&paths.state_db, schema::STATE, 0, true, None)?;
    let pw = app::random_token(12);
    let hash = auth::hash_password(&pw)?;
    let n = db.write_blocking(|c| {
        let n = c.execute(
            "UPDATE users SET password_hash = ?2 WHERE username = ?1",
            rusqlite::params![username, hash],
        )?;
        if reset_mfa {
            c.execute(
                "UPDATE users SET totp_enabled = 0, totp_secret = NULL WHERE username = ?1",
                [username],
            )?;
            c.execute(
                "DELETE FROM passkeys WHERE user_id = (SELECT id FROM users WHERE username = ?1)",
                [username],
            )?;
        }
        c.execute(
            "DELETE FROM sessions WHERE user_id = (SELECT id FROM users WHERE username = ?1)",
            [username],
        )?;
        Ok(n)
    })?;
    if n == 0 {
        anyhow::bail!("no account named {username}");
    }
    println!("New password for {username}: {pw}\nSign in and change it in Settings → Account.");
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    /// A response that never ends (a long video, a song) doesn't keep the server from stopping.
    #[tokio::test]
    async fn a_stop_ends_long_requests_after_the_grace() {
        let router = axum::Router::new().route(
            "/slow",
            axum::routing::get(|| async {
                let s = futures::stream::unfold((), |_| async {
                    tokio::time::sleep(Duration::from_millis(50)).await;
                    Some((Ok::<_, std::io::Error>(bytes::Bytes::from_static(b"x")), ()))
                });
                axum::body::Body::from_stream(s)
            }),
        );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let stop = tokio_util::sync::CancellationToken::new();
        let grace = Duration::from_millis(300);
        let server = tokio::spawn(super::serve_until(listener, router, stop.clone(), grace));
        let mut s = tokio::net::TcpStream::connect(addr).await.unwrap();
        s.write_all(b"GET /slow HTTP/1.1\r\nHost: x\r\n\r\n")
            .await
            .unwrap();
        let mut buf = [0u8; 512];
        assert!(s.read(&mut buf).await.unwrap() > 0, "the response started");
        let t = Instant::now();
        stop.cancel();
        tokio::time::timeout(Duration::from_secs(5), server)
            .await
            .expect("the server stopped despite the open response")
            .unwrap()
            .unwrap();
        assert!(t.elapsed() >= grace - Duration::from_millis(50));
    }
}
