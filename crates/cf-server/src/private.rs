//! Private groups: turning encryption on and off, and unlocking a group's key when one of its
//! members shows up (format and keyring: `crypto.rs`).
//!
//! The key opens with a member's password (at sign-in), any of their browser sessions or paired
//! phones (each request carries its token), or the admin's recovery code. Whenever the key is in
//! memory, a member's credential that can't open it yet gets a wrap of its own: that's how members
//! added later, new phones and reset passwords get in. Admins aren't members by default; joining,
//! using the recovery code and turning encryption off are all announced to the group.

use std::collections::{HashMap, HashSet};
use std::io::{BufReader, BufWriter, Read};
use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock, Mutex};
use std::time::SystemTime;

use anyhow::Context;
use rusqlite::{Connection, OptionalExtension, params};

use crate::app::App;
use crate::auth::Caller;
use crate::crypto::{self, GroupInfo, Key};
use crate::db::now_ms;
use crate::error::{ApiResult, AppError};
use crate::library::{self, INTERNAL, Library};

/// At startup: what's private, and conversions a crash interrupted are finished (that needs no
/// key). Every group starts locked.
pub async fn startup(app: &Arc<App>) {
    crypto::init(&app.paths.cache);
    if let Err(e) = refresh(app).await {
        tracing::warn!("private groups: {e:#}");
    }
    let libs: Vec<Library> = app
        .state
        .read(|c| {
            let ids: HashSet<i64> = private_libraries(c)?;
            let mut out = vec![];
            for id in ids {
                out.extend(library::load(c, id)?);
            }
            Ok(out)
        })
        .await
        .unwrap_or_default();
    for lib in libs {
        let _ = tokio::task::spawn_blocking(move || finish_interrupted(&lib)).await;
    }
}

/// Reloads which groups are private, who's in them and where their files live.
pub async fn refresh(app: &Arc<App>) -> anyhow::Result<()> {
    let groups = app.state.read(load_groups).await?;
    crypto::set_groups(groups);
    Ok(())
}

fn load_groups(c: &Connection) -> anyhow::Result<HashMap<i64, GroupInfo>> {
    let mut out: HashMap<i64, GroupInfo> = HashMap::new();
    let mut st = c.prepare("SELECT id FROM user_groups WHERE private != 0")?;
    for id in st.query_map([], |r| r.get::<_, i64>(0))? {
        out.insert(id?, GroupInfo::default());
    }
    let mut st = c.prepare(
        "SELECT m.group_id, m.user_id FROM group_members m JOIN user_groups g ON g.id = m.group_id WHERE g.private != 0",
    )?;
    for r in st.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?)))? {
        let (g, u) = r?;
        out.entry(g).or_default().members.insert(u);
    }
    let mut st = c.prepare(
        "SELECT gl.group_id, gl.library_id FROM group_libraries gl JOIN user_groups g ON g.id = gl.group_id WHERE g.private != 0",
    )?;
    let pairs: Vec<(i64, i64)> = st
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<Result<_, _>>()?;
    for (g, lib) in pairs {
        if let Some(l) = library::load(c, lib)? {
            out.entry(g).or_default().roots.push(l.path);
        }
    }
    Ok(out)
}

/// The private group a library belongs to, with its state (1 private, 2 being decrypted).
pub fn group_of_library(c: &Connection, library_id: i64) -> anyhow::Result<Option<(i64, i64)>> {
    Ok(c.query_row(
        "SELECT g.id, g.private FROM user_groups g JOIN group_libraries gl ON gl.group_id = g.id
          WHERE gl.library_id = ?1 AND g.private != 0",
        [library_id],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )
    .optional()?)
}

/// Libraries of encrypted groups that are locked right now (no member since the restart).
pub fn locked_libraries(c: &Connection) -> anyhow::Result<HashSet<i64>> {
    let mut st = c.prepare(
        "SELECT gl.library_id, g.id FROM group_libraries gl JOIN user_groups g ON g.id = gl.group_id WHERE g.private != 0",
    )?;
    let rows = st.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?)))?;
    let mut out = HashSet::new();
    for r in rows {
        let (lib, g) = r?;
        if !crypto::unlocked(g) {
            out.insert(lib);
        }
    }
    Ok(out)
}

/// Libraries in private groups.
pub fn private_libraries(c: &Connection) -> anyhow::Result<HashSet<i64>> {
    let mut st = c.prepare(
        "SELECT gl.library_id FROM group_libraries gl JOIN user_groups g ON g.id = gl.group_id WHERE g.private != 0",
    )?;
    let rows = st.query_map([], |r| r.get(0))?;
    Ok(rows.collect::<Result<_, _>>()?)
}

/// The key new files in this library are sealed with: None for a library in no private group.
/// A private group that's locked refuses the upload, so the phone tries again later.
pub async fn upload_key(app: &Arc<App>, library_id: i64) -> ApiResult<Option<(i64, Key)>> {
    let Some((g, state)) = app
        .state
        .read(move |c| group_of_library(c, library_id))
        .await?
    else {
        return Ok(None);
    };
    if state != 1 {
        return Ok(None);
    }
    match crypto::key(g) {
        Some(k) => Ok(Some((g, k))),
        None => Err(AppError::new(
            axum::http::StatusCode::SERVICE_UNAVAILABLE,
            cf_proto::codes::READ_ONLY,
            crypto::Locked.to_string(),
        )),
    }
}

// ---------------------------------------------------------------------------
// Unlocking
// ---------------------------------------------------------------------------

/// What a request was signed with.
pub enum Cred<'a> {
    Session { id: &'a str, token: &'a str },
    Device { id: i64, token: &'a str },
}

impl Cred<'_> {
    fn cache_key(&self, user_id: i64) -> String {
        match self {
            Cred::Session { id, .. } => format!("u{user_id}:s:{id}"),
            Cred::Device { id, .. } => format!("u{user_id}:d:{id}"),
        }
    }
    fn context(&self) -> &'static str {
        match self {
            Cred::Session { .. } => crypto::SESSION_KEK,
            Cred::Device { .. } => crypto::DEVICE_KEK,
        }
    }
    fn token(&self) -> &str {
        match self {
            Cred::Session { token, .. } | Cred::Device { token, .. } => token,
        }
    }
}

/// On every signed-in request: unlocks the member's private groups with this session or phone,
/// or gives it a wrap of its own while the key is in memory.
pub async fn touch(app: &Arc<App>, user_id: i64, cred: Cred<'_>) {
    for g in crypto::groups_of(user_id) {
        let ck = cred.cache_key(user_id);
        let have = crypto::key(g);
        if have.is_some() && crypto::is_wrapped(g, &ck) {
            continue;
        }
        if let Err(e) = touch_one(app, g, user_id, &cred, &ck, have).await {
            tracing::warn!("unlocking group {g}: {e:#}");
        }
    }
}

async fn touch_one(
    app: &Arc<App>,
    g: i64,
    user_id: i64,
    cred: &Cred<'_>,
    ck: &str,
    have: Option<Key>,
) -> anyhow::Result<()> {
    let (sid, did) = match cred {
        Cred::Session { id, .. } => (Some(id.to_string()), None),
        Cred::Device { id, .. } => (None, Some(*id)),
    };
    let (sid2, did2) = (sid.clone(), did);
    let row: Option<(Vec<u8>, Vec<u8>)> = app
        .state
        .read(move |c| {
            Ok(c.query_row(
                "SELECT salt, wrapped FROM group_keys WHERE group_id = ?1
                  AND ((?2 IS NOT NULL AND session_id = ?2) OR (?3 IS NOT NULL AND device_id = ?3))",
                params![g, sid2, did2],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?)
        })
        .await?;
    let token = cred.token().as_bytes();
    match (row, have) {
        (Some((salt, w)), None) => {
            let kek = crypto::kek_secret(cred.context(), token, &salt16(&salt)?);
            if let Some(gk) = crypto::unwrap(&kek, &w) {
                crypto::mark_wrapped(g, ck);
                if crypto::insert(g, gk) {
                    unlocked(app, g).await;
                }
            }
        }
        (Some(_), Some(_)) => crypto::mark_wrapped(g, ck),
        (None, Some(gk)) => {
            let salt: [u8; 16] = crypto::random();
            let w = crypto::wrap(&crypto::kek_secret(cred.context(), token, &salt), &gk);
            let kind = if sid.is_some() { "session" } else { "device" };
            app.state
                .write(move |c| {
                    c.execute(
                        "INSERT INTO group_keys(group_id, kind, user_id, session_id, device_id, salt, wrapped, created_at)
                         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
                        params![g, kind, user_id, sid, did, salt.to_vec(), w, now_ms()],
                    )?;
                    Ok(())
                })
                .await?;
            crypto::mark_wrapped(g, ck);
        }
        (None, None) => {}
    }
    Ok(())
}

fn salt16(b: &[u8]) -> anyhow::Result<[u8; 16]> {
    b.try_into().ok().context("bad salt")
}

/// At a password sign-in (right after the password checked out): unlocks the account's private
/// groups, and gives this password a wrap of its own if it has none that opens (a member added
/// since, or a password an admin reset) while the key is in memory.
pub async fn password_unlock(app: &Arc<App>, user_id: i64, password: &str) {
    for g in crypto::groups_of(user_id) {
        if let Err(e) = password_unlock_one(app, g, user_id, password).await {
            tracing::warn!("unlocking group {g} with a password: {e:#}");
        }
    }
}

async fn password_unlock_one(
    app: &Arc<App>,
    g: i64,
    user_id: i64,
    password: &str,
) -> anyhow::Result<()> {
    let row: Option<(Vec<u8>, Vec<u8>)> = app
        .state
        .read(move |c| {
            Ok(c.query_row(
                "SELECT salt, wrapped FROM group_keys WHERE group_id = ?1 AND kind = 'password' AND user_id = ?2",
                params![g, user_id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?)
        })
        .await?;
    if let Some((salt, w)) = row {
        let (pw, salt) = (password.to_string(), salt16(&salt)?);
        let kek = tokio::task::spawn_blocking(move || crypto::kek_password(&pw, &salt)).await?;
        if let Some(gk) = crypto::unwrap(&kek, &w) {
            if crypto::insert(g, gk) {
                unlocked(app, g).await;
            }
            return Ok(());
        }
    }
    if let Some(gk) = crypto::key(g) {
        set_password_wrap(app, g, user_id, password, gk).await?;
    }
    Ok(())
}

async fn set_password_wrap(
    app: &Arc<App>,
    g: i64,
    user_id: i64,
    password: &str,
    gk: Key,
) -> anyhow::Result<()> {
    let salt: [u8; 16] = crypto::random();
    let pw = password.to_string();
    let kek = tokio::task::spawn_blocking(move || crypto::kek_password(&pw, &salt)).await?;
    let w = crypto::wrap(&kek, &gk);
    app.state
        .write(move |c| {
            let tx = c.transaction()?;
            tx.execute(
                "DELETE FROM group_keys WHERE group_id = ?1 AND kind = 'password' AND user_id = ?2",
                params![g, user_id],
            )?;
            tx.execute(
                "INSERT INTO group_keys(group_id, kind, user_id, salt, wrapped, created_at) VALUES (?1, 'password', ?2, ?3, ?4, ?5)",
                params![g, user_id, salt.to_vec(), w, now_ms()],
            )?;
            tx.commit()?;
            Ok(())
        })
        .await
}

/// After a member changed their own password (signed in, so the key is in memory).
pub async fn password_changed(app: &Arc<App>, user_id: i64, password: &str) {
    for g in crypto::groups_of(user_id) {
        if let Some(gk) = crypto::key(g)
            && let Err(e) = set_password_wrap(app, g, user_id, password, gk).await
        {
            tracing::warn!("re-wrapping group {g} for a new password: {e:#}");
        }
    }
}

/// A group's key just came into memory: its waiting work can run now.
async fn unlocked(app: &Arc<App>, g: i64) {
    tracing::info!("private group {g} unlocked");
    crate::scanner::retry_transient(app).await;
    sweep(app, g);
}

/// An account left a private group: its wraps go, so its sessions and phones can't open it.
pub fn left(c: &Connection, g: i64, user_id: i64) -> anyhow::Result<()> {
    c.execute(
        "DELETE FROM group_keys WHERE group_id = ?1 AND user_id = ?2",
        params![g, user_id],
    )?;
    crypto::unmark_user(&format!("u{user_id}:"));
    Ok(())
}

// ---------------------------------------------------------------------------
// Turning encryption on and off (admins)
// ---------------------------------------------------------------------------

/// Tells every member of a group.
pub async fn tell_group(app: &Arc<App>, g: i64, title: &str, detail: &str) {
    let members: Vec<i64> = app
        .state
        .read(move |c| {
            let mut st = c.prepare("SELECT user_id FROM group_members WHERE group_id = ?1")?;
            let rows = st.query_map([g], |r| r.get(0))?;
            Ok(rows.collect::<Result<_, _>>()?)
        })
        .await
        .unwrap_or_default();
    let tag = crate::app::random_token(6);
    for m in members {
        app.raise_alert(
            &format!("group:{g}:{m}:{tag}"),
            Some(m),
            cf_proto::Level::Warn,
            title,
            detail,
        )
        .await;
    }
}

async fn group_name(app: &Arc<App>, g: i64) -> ApiResult<(String, i64)> {
    app.state
        .read(move |c| {
            Ok(c.query_row(
                "SELECT name, private FROM user_groups WHERE id = ?1",
                [g],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?)
        })
        .await?
        .ok_or_else(|| AppError::not_found("No such group."))
}

/// Encrypts a group's files from now on and starts on the ones already there. Returns the recovery
/// code: shown once, never stored.
pub async fn encrypt(app: &Arc<App>, caller: &Caller, g: i64) -> ApiResult<String> {
    let (name, state) = group_name(app, g).await?;
    if state != 0 {
        return Err(AppError::bad("This group's photos are already encrypted."));
    }
    let problem: Option<String> = app
        .state
        .read(move |c| {
            let shared: Option<String> = c
                .query_row(
                    "SELECT l.name FROM group_libraries a JOIN group_libraries b ON b.library_id = a.library_id AND b.group_id != a.group_id
                       JOIN libraries l ON l.id = a.library_id WHERE a.group_id = ?1 LIMIT 1",
                    [g],
                    |r| r.get(0),
                )
                .optional()?;
            if let Some(n) = shared {
                return Ok(Some(format!("\"{n}\" is in another group too. Untick it there first: an encrypted folder belongs to one group only.")));
            }
            let read_only: Option<String> = c
                .query_row(
                    "SELECT l.name FROM group_libraries gl JOIN libraries l ON l.id = gl.library_id WHERE gl.group_id = ?1 AND l.writable = 0 LIMIT 1",
                    [g],
                    |r| r.get(0),
                )
                .optional()?;
            Ok(read_only.map(|n| format!("\"{n}\" is read-only, so its files can't be encrypted. Make it writable under Libraries first.")))
        })
        .await?;
    if let Some(p) = problem {
        return Err(AppError::bad(p));
    }
    let gk: Key = crypto::random();
    let code = crypto::new_recovery_code();
    let salt: [u8; 16] = crypto::random();
    let w = crypto::wrap(
        &crypto::kek_secret(
            crypto::RECOVERY_KEK,
            crypto::normalize_code(&code).as_bytes(),
            &salt,
        ),
        &gk,
    );
    let changed = app
        .state
        .write(move |c| {
            let tx = c.transaction()?;
            let n = tx.execute(
                "UPDATE user_groups SET private = 1 WHERE id = ?1 AND private = 0",
                [g],
            )?;
            if n == 1 {
                tx.execute("DELETE FROM group_keys WHERE group_id = ?1", [g])?;
                tx.execute(
                    "INSERT INTO group_keys(group_id, kind, salt, wrapped, created_at) VALUES (?1, 'recovery', ?2, ?3, ?4)",
                    params![g, salt.to_vec(), w, now_ms()],
                )?;
            }
            tx.commit()?;
            Ok(n == 1)
        })
        .await?;
    if !changed {
        return Err(AppError::conflict("Someone else just changed this group."));
    }
    crypto::insert(g, gk);
    refresh(app).await?;
    sweep(app, g);
    app.audit(
        Some(caller.user.id),
        caller.client.ip,
        "group_encrypted",
        name.clone(),
    )
    .await;
    tell_group(
        app,
        g,
        &format!("{name}: photos are now encrypted"),
        &format!("{} turned on encryption for {name}. Its photos are stored encrypted, and CloudForm opens them only for the group's members.", caller.user.display_name),
    )
    .await;
    Ok(code)
}

/// Decrypts a group's files again; encryption ends once the last one is done.
pub async fn decrypt(app: &Arc<App>, caller: &Caller, g: i64) -> ApiResult<()> {
    let (name, state) = group_name(app, g).await?;
    if state != 1 {
        return Err(AppError::bad("This group's photos aren't encrypted."));
    }
    if !crypto::unlocked(g) {
        return Err(AppError::bad(
            "The group is locked. Wait until one of its members signs in, or unlock it with the recovery code first.",
        ));
    }
    app.state
        .write(move |c| Ok(c.execute("UPDATE user_groups SET private = 2 WHERE id = ?1", [g])?))
        .await?;
    refresh(app).await?;
    sweep(app, g);
    app.audit(
        Some(caller.user.id),
        caller.client.ip,
        "group_decrypting",
        name.clone(),
    )
    .await;
    tell_group(
        app,
        g,
        &format!("{name}: encryption turned off"),
        &format!("{} turned off encryption for {name}. Its photos are being decrypted, so admins can open them again.", caller.user.display_name),
    )
    .await;
    Ok(())
}

/// Unlocks a group with its recovery code (every member lost their way in). Announced.
pub async fn recover(app: &Arc<App>, caller: &Caller, g: i64, code: &str) -> ApiResult<()> {
    let key = format!("recover:{g}");
    app.limiter.begin(&[&key])?;
    let look_up = async {
        let (name, state) = group_name(app, g).await?;
        if state == 0 {
            return Err(AppError::bad("This group's photos aren't encrypted."));
        }
        let row: Option<(Vec<u8>, Vec<u8>)> = app
            .state
            .read(move |c| {
                Ok(c.query_row(
                    "SELECT salt, wrapped FROM group_keys WHERE group_id = ?1 AND kind = 'recovery'",
                    [g],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
                .optional()?)
            })
            .await?;
        Ok::<_, AppError>((name, row))
    };
    let found = look_up.await;
    let (name, row) = found.inspect_err(|_| app.limiter.undo(&[&key]))?;
    let gk = row.and_then(|(salt, w)| {
        let salt = salt16(&salt).ok()?;
        let kek = crypto::kek_secret(
            crypto::RECOVERY_KEK,
            crypto::normalize_code(code).as_bytes(),
            &salt,
        );
        crypto::unwrap(&kek, &w)
    });
    let Some(gk) = gk else {
        app.audit(
            Some(caller.user.id),
            caller.client.ip,
            "group_recovery_failed",
            name,
        )
        .await;
        return Err(AppError::bad("That recovery code doesn't fit this group."));
    };
    app.limiter.ok(&key);
    if crypto::insert(g, gk) {
        unlocked(app, g).await;
    }
    app.audit(
        Some(caller.user.id),
        caller.client.ip,
        "group_recovery_used",
        name.clone(),
    )
    .await;
    tell_group(
        app,
        g,
        &format!("{name}: unlocked with the recovery code"),
        &format!("{} unlocked {name} with its recovery code, so members can sign in again after a lost phone or password.", caller.user.display_name),
    )
    .await;
    Ok(())
}

/// A new recovery code (the old one stops working). Needs the group unlocked. Announced.
pub async fn new_recovery_code(app: &Arc<App>, caller: &Caller, g: i64) -> ApiResult<String> {
    let (name, state) = group_name(app, g).await?;
    if state != 1 {
        return Err(AppError::bad("This group's photos aren't encrypted."));
    }
    let Some(gk) = crypto::key(g) else {
        return Err(AppError::bad(
            "The group is locked. Wait until one of its members signs in.",
        ));
    };
    let code = crypto::new_recovery_code();
    let salt: [u8; 16] = crypto::random();
    let w = crypto::wrap(
        &crypto::kek_secret(
            crypto::RECOVERY_KEK,
            crypto::normalize_code(&code).as_bytes(),
            &salt,
        ),
        &gk,
    );
    app.state
        .write(move |c| {
            let tx = c.transaction()?;
            tx.execute(
                "DELETE FROM group_keys WHERE group_id = ?1 AND kind = 'recovery'",
                [g],
            )?;
            tx.execute(
                "INSERT INTO group_keys(group_id, kind, salt, wrapped, created_at) VALUES (?1, 'recovery', ?2, ?3, ?4)",
                params![g, salt.to_vec(), w, now_ms()],
            )?;
            tx.commit()?;
            Ok(())
        })
        .await?;
    app.audit(
        Some(caller.user.id),
        caller.client.ip,
        "group_recovery_code",
        name.clone(),
    )
    .await;
    tell_group(
        app,
        g,
        &format!("{name}: new recovery code"),
        &format!(
            "{} made a new recovery code for {name}; the old one no longer works.",
            caller.user.display_name
        ),
    )
    .await;
    Ok(code)
}

/// A group's encryption, for the Groups page.
pub fn status(c: &Connection, g: i64, state: i64) -> anyhow::Result<Option<cf_proto::GroupCrypt>> {
    if state == 0 {
        return Ok(None);
    }
    let mut st = c.prepare(
        "SELECT m.user_id FROM group_members m WHERE m.group_id = ?1
           AND NOT EXISTS (SELECT 1 FROM group_keys k WHERE k.group_id = m.group_id AND k.user_id = m.user_id)
         ORDER BY m.user_id",
    )?;
    let waiting = st.query_map([g], |r| r.get(0))?.collect::<Result<_, _>>()?;
    Ok(Some(cf_proto::GroupCrypt {
        unlocked: crypto::unlocked(g),
        decrypting: state == 2,
        progress: lock(&SWEEPS).get(&g).map(|s| (s.done, s.total)),
        waiting,
        left: leftover(g),
    }))
}

/// What the last finished pass couldn't convert, per group: shown on the Groups page and in Health
/// until a pass converts everything (each night's rescan tries again).
static LEFTOVER: LazyLock<Mutex<HashMap<i64, String>>> = LazyLock::new(Default::default);

pub fn leftover(g: i64) -> Option<String> {
    lock(&LEFTOVER).get(&g).cloned()
}

/// In words: the files a pass couldn't convert (the first one and why), and the folders it
/// couldn't reach. None when there's nothing.
fn left_words(
    seal: bool,
    failed: u64,
    first: Option<String>,
    skipped: &[String],
) -> Option<String> {
    let done = if seal { "encrypted" } else { "decrypted" };
    let mut out = vec![];
    if failed > 0 {
        let what = if failed == 1 {
            format!("1 file isn't {done} yet")
        } else {
            format!("{failed} files aren't {done} yet")
        };
        out.push(match first {
            Some(f) => format!("{what} ({f}); they're tried again each night."),
            None => format!("{what}; they're tried again each night."),
        });
    }
    for s in skipped {
        out.push(format!("{s}, so its files aren't {done}."));
    }
    (!out.is_empty()).then(|| out.join(" "))
}

// ---------------------------------------------------------------------------
// The sweep: encrypts (or decrypts) every file of a group's libraries in place
// ---------------------------------------------------------------------------

#[derive(Default)]
struct Sweep {
    done: u64,
    total: u64,
    again: bool,
}

static SWEEPS: LazyLock<Mutex<HashMap<i64, Sweep>>> = LazyLock::new(Default::default);

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|p| p.into_inner())
}

/// Starts (or queues another pass of) the sweep for a group. It runs only while the group is
/// unlocked; `unlocked` starts it again otherwise.
pub fn sweep(app: &Arc<App>, g: i64) {
    {
        let mut s = lock(&SWEEPS);
        if let Some(run) = s.get_mut(&g) {
            run.again = true;
            return;
        }
        s.insert(g, Sweep::default());
    }
    let app = app.clone();
    tokio::spawn(async move {
        loop {
            if let Err(e) = run_sweep(&app, g).await {
                tracing::warn!("encryption sweep for group {g}: {e:#}");
            }
            let mut s = lock(&SWEEPS);
            match s.get_mut(&g) {
                Some(run) if run.again && !app.shutdown.is_cancelled() => {
                    *run = Sweep::default();
                }
                _ => {
                    s.remove(&g);
                    return;
                }
            }
        }
    });
}

/// After a scan of a private library found new files (copied in with Explorer, say).
pub async fn sweep_library(app: &Arc<App>, library_id: i64) {
    if let Ok(Some((g, _))) = app
        .state
        .read(move |c| group_of_library(c, library_id))
        .await
    {
        sweep(app, g);
    }
}

async fn run_sweep(app: &Arc<App>, g: i64) -> anyhow::Result<()> {
    let state: Option<i64> = app
        .state
        .read(move |c| {
            Ok(
                c.query_row("SELECT private FROM user_groups WHERE id = ?1", [g], |r| {
                    r.get(0)
                })
                .optional()?,
            )
        })
        .await?;
    let Some(state) = state.filter(|s| *s != 0) else {
        return Ok(());
    };
    let Some(gk) = crypto::key(g) else {
        return Ok(());
    };
    let seal = state == 1;
    let libs: Vec<Library> = app
        .state
        .read(move |c| {
            let mut st = c.prepare("SELECT library_id FROM group_libraries WHERE group_id = ?1")?;
            let ids: Vec<i64> = st.query_map([g], |r| r.get(0))?.collect::<Result<_, _>>()?;
            let mut out = vec![];
            for id in ids {
                out.extend(library::load(c, id)?);
            }
            Ok(out)
        })
        .await?;
    let mut unfinished = 0u64;
    let (mut failed, mut first, mut skipped) = (0u64, None::<String>, Vec::<String>::new());
    for lib in libs {
        if !lib.online() || !lib.writable {
            unfinished += 1;
            skipped.push(if lib.online() {
                format!(
                    "\"{}\" is read-only (make it writable under Libraries)",
                    lib.name
                )
            } else {
                format!("\"{}\" isn't connected", lib.name)
            });
            continue;
        }
        let l2 = lib.clone();
        let files = tokio::task::spawn_blocking(move || {
            finish_interrupted(&l2);
            walk(&l2.path)
        })
        .await?;
        if let Some(s) = lock(&SWEEPS).get_mut(&g) {
            s.total += files.len() as u64;
        }
        for p in files {
            if app.shutdown.is_cancelled() {
                return Ok(());
            }
            let (l2, p2) = (lib.clone(), p.clone());
            match tokio::task::spawn_blocking(move || convert(&l2, &p2, g, &gk, seal)).await? {
                Ok(Some(done)) => {
                    let _ = record(app, &lib, &p, done).await;
                }
                Ok(None) => {}
                Err(e) => {
                    unfinished += 1;
                    failed += 1;
                    if first.is_none() {
                        let name = p.file_name().map(|n| n.to_string_lossy().into_owned());
                        first = Some(format!("{}: {e}", name.unwrap_or_default()));
                    }
                    tracing::warn!(
                        "couldn't {} {}: {e}",
                        if seal { "encrypt" } else { "decrypt" },
                        p.display()
                    );
                }
            }
            if let Some(s) = lock(&SWEEPS).get_mut(&g) {
                s.done += 1;
            }
        }
        thumbnails(app, &lib, g, &gk, seal).await;
    }
    {
        let mut m = lock(&LEFTOVER);
        match left_words(seal, failed, first, &skipped) {
            Some(words) => {
                m.insert(g, words);
            }
            None => {
                m.remove(&g);
            }
        }
    }
    if !seal && unfinished == 0 {
        // Everything is readable again: the group key goes.
        app.state
            .write(move |c| {
                let tx = c.transaction()?;
                tx.execute(
                    "UPDATE user_groups SET private = 0 WHERE id = ?1 AND private = 2",
                    [g],
                )?;
                tx.execute("DELETE FROM group_keys WHERE group_id = ?1", [g])?;
                tx.commit()?;
                Ok(())
            })
            .await?;
        crypto::forget(g);
        refresh(app).await?;
        tracing::info!("group {g}: decrypted");
    }
    Ok(())
}

/// Every file of a library, its Trash included; not CloudForm's own working files.
fn walk(root: &Path) -> Vec<PathBuf> {
    let skip = root.join(INTERNAL);
    let trash = skip.join("trash");
    let files = |dir: &Path, skip: Option<&Path>| -> Vec<PathBuf> {
        walkdir::WalkDir::new(dir)
            .into_iter()
            .filter_entry(|e| skip.is_none_or(|s| e.path() != s))
            .filter_map(Result::ok)
            .filter(|e| e.file_type().is_file())
            .map(|e| e.into_path())
            .collect()
    };
    let mut out = files(root, Some(&skip));
    if trash.is_dir() {
        out.extend(files(&trash, None));
    }
    out
}

/// What converting a file changed: its new size, its modified time (kept), and the plaintext's
/// hash when it was computed on the way.
struct Converted {
    size: u64,
    mtime: i64,
    hash: Option<String>,
}

fn crypt_dir(lib: &Library) -> PathBuf {
    lib.path.join(INTERNAL).join("crypt")
}

/// Encrypts or decrypts one file in place, keeping its file id, name and modified time (so its uid,
/// albums and hearts stay). Crash-safe: the converted copy is written and noted first, then copied
/// over the original; an interrupted copy is finished at the next start or sweep.
fn convert(
    lib: &Library,
    path: &Path,
    g: i64,
    gk: &Key,
    seal: bool,
) -> std::io::Result<Option<Converted>> {
    let h = crypto::sealed(path)?;
    let needed = match (seal, &h) {
        (true, None) => true,
        (false, Some(h)) => h.group == g,
        _ => false,
    };
    if !needed {
        return Ok(None);
    }
    let md = std::fs::metadata(path)?;
    // The converted copy needs room next to the original for a moment.
    if crate::fsutil::disk_space(&lib.path).is_some_and(|(free, _)| free < md.len() + (256 << 20)) {
        return Err(std::io::Error::other(
            "not enough free space on the drive to convert it",
        ));
    }
    let mtime = md.modified()?;
    // Not while it's being edited (turned): the sweep that edit asks for comes back to it.
    let Some(_busy) = crypto::Busy::try_new(path) else {
        return Err(std::io::Error::other("it's being changed right now"));
    };
    let dir = crypt_dir(lib);
    std::fs::create_dir_all(&dir)?;
    let n = hex::encode(crypto::random::<8>());
    let (part, note) = (
        dir.join(format!("{n}.part")),
        dir.join(format!("{n}.target")),
    );
    let hash = {
        let mut dst = BufWriter::new(std::fs::File::create(&part)?);
        let mut src = std::fs::File::open(path)?;
        let hash = match h {
            None => Some(crypto::seal(
                gk,
                g,
                md.len(),
                &mut BufReader::new(&mut src),
                &mut dst,
            )?),
            Some(h) => {
                crypto::Opener::new(gk, h).all(&mut src, &mut dst)?;
                None
            }
        };
        dst.into_inner().map_err(|e| e.into_error())?.sync_all()?;
        hash
    };
    let rel = library::rel_of(&lib.path, path).unwrap_or_default();
    let ms = crate::fsutil::mtime_ms(&md);
    // Someone changed the file while it was being read (an editor saving it): leave it for the
    // next sweep rather than overwrite their change.
    let now = std::fs::metadata(path)?;
    if now.len() != md.len() || crate::fsutil::mtime_ms(&now) != ms {
        let _ = std::fs::remove_file(&part);
        return Err(std::io::Error::other("it changed while being converted"));
    }
    // Opened for writing before anything is noted: a file that can't be (another program holds
    // it) stays exactly as it is, with nothing left behind for every later pass to pile up.
    let opened = match open_rewrite(path) {
        Ok(o) => o,
        Err(e) => {
            let _ = std::fs::remove_file(&part);
            return Err(e);
        }
    };
    {
        // Flushing needs a handle opened for writing (Windows refuses on a read-only one).
        let mut nf = std::fs::File::create(&note)?;
        std::io::Write::write_all(&mut nf, format!("{ms}\n{}\n{rel}", md.len()).as_bytes())?;
        nf.sync_all()?;
    }
    rewrite(path, opened, &part, mtime)?;
    let _ = std::fs::remove_file(&note);
    let _ = std::fs::remove_file(&part);
    Ok(Some(Converted {
        size: std::fs::metadata(path)?.len(),
        mtime: ms,
        hash,
    }))
}

/// Opens a file to be rewritten in place. One marked read-only (cameras mark "protected" photos
/// so, and copies keep it) has the mark lifted for the rewrite; [`rewrite`] puts it back.
#[allow(clippy::permissions_set_readonly_false)] // on Windows this is only that attribute
pub(crate) fn open_rewrite(path: &Path) -> std::io::Result<(std::fs::File, bool)> {
    let mut perms = std::fs::metadata(path)?.permissions();
    let readonly = perms.readonly();
    if readonly {
        perms.set_readonly(false);
        std::fs::set_permissions(path, perms)?;
    }
    match std::fs::OpenOptions::new().write(true).open(path) {
        Ok(f) => Ok((f, readonly)),
        Err(e) => {
            if readonly {
                mark_readonly(path);
            }
            Err(e)
        }
    }
}

/// Copies `part` over the opened file (the same file, so the same file id), restores its time,
/// and its read-only mark if it had one.
pub(crate) fn rewrite(
    path: &Path,
    (mut f, readonly): (std::fs::File, bool),
    part: &Path,
    mtime: SystemTime,
) -> std::io::Result<()> {
    let r = (|| {
        f.set_len(0)?;
        std::io::copy(&mut std::fs::File::open(part)?, &mut f)?;
        f.sync_all()?;
        f.set_modified(mtime)
    })();
    drop(f);
    if readonly {
        mark_readonly(path);
    }
    r
}

pub(crate) fn mark_readonly(path: &Path) {
    if let Ok(md) = std::fs::metadata(path) {
        let mut p = md.permissions();
        p.set_readonly(true);
        let _ = std::fs::set_permissions(path, p);
    }
}

/// Copies `part` over `path` in place (same file, so the same file id), then restores its time.
pub(crate) fn overwrite(path: &Path, part: &Path, mtime: SystemTime) -> std::io::Result<()> {
    let opened = open_rewrite(path)?;
    rewrite(path, opened, part, mtime)
}

fn first_bytes(p: &Path) -> Option<Vec<u8>> {
    let mut b = vec![0u8; 64];
    let n = std::fs::File::open(p).ok()?.read(&mut b).ok()?;
    b.truncate(n);
    Some(b)
}

/// Is `target` visibly part-way through being replaced by `part` (it starts like it)? Empty counts:
/// a crash right after it was cut to nothing.
pub(crate) fn starts_alike(target: &Path, part: &Path) -> bool {
    first_bytes(target)
        .is_some_and(|t| first_bytes(part).is_some_and(|p| p.starts_with(&t) || t.starts_with(&p)))
}

/// Finishes copies a crash interrupted, but only onto a file that is still the original (same size
/// and time) or visibly half-way through being replaced (it starts like the converted copy); a file
/// someone changed since keeps their change. Drops converted copies that never got that far.
fn finish_interrupted(lib: &Library) {
    let dir = crypt_dir(lib);
    let Ok(entries) = std::fs::read_dir(&dir) else {
        return;
    };
    for e in entries.flatten() {
        let p = e.path();
        if p.extension().and_then(|x| x.to_str()) != Some("target") {
            continue;
        }
        let part = p.with_extension("part");
        let mut s = String::new();
        let _ = std::fs::File::open(&p).and_then(|mut f| f.read_to_string(&mut s));
        let mut lines = s.splitn(3, '\n');
        let (ms, size, rel) = (lines.next(), lines.next(), lines.next());
        if let (Some(ms), Some(size), Some(rel)) = (ms, size, rel)
            && let (Ok(ms), Ok(size)) = (ms.parse::<i64>(), size.parse::<u64>())
            && part.is_file()
            && let Ok(target) = library::safe_join(&lib.path, rel)
            && let Ok(md) = std::fs::metadata(&target)
        {
            let untouched = md.len() == size && crate::fsutil::mtime_ms(&md) == ms;
            if untouched || starts_alike(&target, &part) {
                let t = SystemTime::UNIX_EPOCH + std::time::Duration::from_millis(ms.max(0) as u64);
                match overwrite(&target, &part, t) {
                    Ok(()) => {
                        tracing::info!("finished an interrupted conversion of {}", target.display())
                    }
                    Err(e) => {
                        tracing::warn!("couldn't finish converting {}: {e}", target.display());
                        continue;
                    }
                }
            } else {
                tracing::warn!(
                    "{} changed since its conversion was interrupted; left as it is",
                    target.display()
                );
            }
        }
        let _ = std::fs::remove_file(&p);
        let _ = std::fs::remove_file(&part);
    }
    // Converted copies whose note was never written: the original is untouched.
    if let Ok(entries) = std::fs::read_dir(&dir) {
        for e in entries.flatten() {
            let p = e.path();
            if p.extension().and_then(|x| x.to_str()) == Some("part")
                && !p.with_extension("target").exists()
            {
                let _ = std::fs::remove_file(&p);
            }
        }
    }
}

/// Keeps the metadata cache in step with a converted file (so a rescan sees nothing new).
async fn record(app: &Arc<App>, lib: &Library, path: &Path, c: Converted) -> anyhow::Result<()> {
    let rel = library::rel_of(&lib.path, path).context("outside the library")?;
    let lib_id = lib.id;
    app.cache
        .write(move |db| {
            db.execute(
                "UPDATE items SET size = ?3, mtime = ?4 WHERE library_id = ?1 AND path = ?2",
                params![lib_id, rel, c.size as i64, c.mtime],
            )?;
            match &c.hash {
                Some(h) => db.execute(
                    "INSERT INTO hashes(library_id, path, size, mtime, hash) VALUES (?1, ?2, ?3, ?4, ?5)
                     ON CONFLICT(library_id, path) DO UPDATE SET size = excluded.size, mtime = excluded.mtime, hash = excluded.hash",
                    params![lib_id, rel, c.size as i64, c.mtime, h],
                )?,
                None => db.execute(
                    "UPDATE hashes SET size = ?3, mtime = ?4 WHERE library_id = ?1 AND path = ?2",
                    params![lib_id, rel, c.size as i64, c.mtime],
                )?,
            };
            Ok(())
        })
        .await
}

/// Encrypting: seals the library's grid thumbnails, drops the viewer previews made before (made
/// again, sealed, when next viewed; those sealed already stay: this runs after every scan) and
/// forgets locations and blurred placeholders. Decrypting: drops both, and the files are processed
/// again (as plain files) to bring everything back.
async fn thumbnails(app: &Arc<App>, lib: &Library, g: i64, gk: &Key, seal: bool) {
    let lib_id = lib.id;
    let items: Vec<(String, i64)> = app
        .cache
        .read(move |c| {
            let mut st = c.prepare("SELECT uid, thumb_v FROM items WHERE library_id = ?1")?;
            let rows = st.query_map([lib_id], |r| Ok((r.get(0)?, r.get(1)?)))?;
            Ok(rows.collect::<Result<_, _>>()?)
        })
        .await
        .unwrap_or_default();
    let fmt = app.settings().thumbs.format;
    let (a, gk) = (app.clone(), *gk);
    let dropped = tokio::task::spawn_blocking(move || {
        let mut dropped: Vec<(String, u32)> = vec![];
        for (uid, v) in items {
            let thumb = a.media.thumb_path(&uid, fmt);
            for size in crate::media::PREVIEW_SIZES {
                let p = a.media.preview_path(&uid, size, v as u32, fmt);
                let keep = seal && matches!(crypto::sealed(&p), Ok(Some(_)));
                if !keep && std::fs::remove_file(p).is_ok() {
                    dropped.push((uid.clone(), size));
                }
            }
            if !seal {
                let _ = std::fs::remove_file(&thumb);
                continue;
            }
            let Ok(data) = std::fs::read(&thumb) else {
                continue;
            };
            if crypto::header_of(&mut &data[..]).ok().flatten().is_some() {
                continue;
            }
            let out = crypto::seal_bytes(&gk, g, &data);
            let tmp = thumb.with_extension("crypt-tmp");
            if crate::fsutil::write(&tmp, &out).is_ok() {
                let _ = std::fs::rename(&tmp, &thumb);
            }
        }
        dropped
    })
    .await
    .unwrap_or_default();
    let _ = app
        .cache
        .write(move |c| {
            for (uid, size) in &dropped {
                c.execute(
                    "DELETE FROM previews WHERE uid = ?1 AND size = ?2",
                    params![uid, size],
                )?;
            }
            if seal {
                c.execute(
                    "UPDATE items SET lat = NULL, lon = NULL, thumbhash = NULL
                     WHERE library_id = ?1 AND (lat IS NOT NULL OR lon IS NOT NULL OR thumbhash IS NOT NULL)",
                    [lib_id],
                )?;
            } else {
                c.execute("UPDATE items SET work = 1 WHERE library_id = ?1", [lib_id])?;
            }
            Ok(())
        })
        .await;
    if !seal {
        app.scanner.wake();
    }
}

/// Puts a grid thumbnail or preview made from a sealed original in the cache, sealed with the same
/// group key.
pub fn seal_output(made: &Path, out: &Path, g: i64) -> std::io::Result<()> {
    let gk = crypto::key(g).ok_or_else(crypto::locked)?;
    let sealed = crypto::seal_bytes(&gk, g, &std::fs::read(made)?);
    let tmp = out.with_extension("crypt-tmp");
    crate::fsutil::write(&tmp, &sealed)?;
    std::fs::rename(&tmp, out)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// Encrypted group `g` has this library. It's locked: nobody in it has signed in.
    pub(crate) async fn encrypted_group(app: &App, g: i64, lib_id: i64) {
        let new = app.state.write(move |c| {
            c.execute(
                "INSERT INTO user_groups(id, name, created_at, private) VALUES (?1, 'Family', 0, 1)",
                [g],
            )?;
            c.execute("INSERT INTO group_libraries VALUES (?1, ?2)", [g, lib_id])?;
            Ok(())
        });
        new.await.unwrap();
    }

    fn lib(dir: &Path) -> Library {
        Library {
            id: 1,
            name: "t".into(),
            path: dir.to_path_buf(),
            writable: true,
            marker_id: String::new(),
            kind: library::Kind::Photos,
        }
    }

    /// Once its row says a picture is made, nothing makes it again: a power cut must not empty it.
    #[test]
    fn a_sealed_picture_is_on_the_disk_before_it_gets_its_name() {
        let d = tempfile::tempdir().unwrap();
        let (made, out) = (d.path().join("made"), d.path().join("picture.webp"));
        std::fs::write(&made, b"picture").unwrap();
        let g = 850_001; // no other test's group
        crypto::insert(g, crypto::random());
        let r = seal_output(&made, &out, g);
        crypto::forget(g);
        r.unwrap();
        assert!(out.is_file());
        assert!(crate::fsutil::forced(&out.with_extension("crypt-tmp")));
    }

    /// A crash between noting a conversion and finishing its copy: resumed onto the untouched
    /// original or a half-written file, never onto a file someone changed since.
    #[test]
    fn interrupted_conversions_resume_only_safely() {
        let d = tempfile::tempdir().unwrap();
        let l = lib(d.path());
        let gk: Key = crypto::random();
        let cases = [("untouched", true), ("emptied", true), ("edited", false)];
        for (name, resumed) in cases {
            let target = d.path().join(format!("{name}.jpg"));
            let original = format!("original photo {name}").repeat(50).into_bytes();
            std::fs::write(&target, &original).unwrap();
            let md = std::fs::metadata(&target).unwrap();
            let sealed = crypto::seal_bytes(&gk, 3, &original);
            let dir = crypt_dir(&l);
            std::fs::create_dir_all(&dir).unwrap();
            std::fs::write(dir.join(format!("{name}.part")), &sealed).unwrap();
            std::fs::write(
                dir.join(format!("{name}.target")),
                format!("{}\n{}\n{name}.jpg", crate::fsutil::mtime_ms(&md), md.len()),
            )
            .unwrap();
            match name {
                "emptied" => std::fs::OpenOptions::new()
                    .write(true)
                    .open(&target)
                    .unwrap()
                    .set_len(0)
                    .unwrap(),
                "edited" => {
                    std::thread::sleep(std::time::Duration::from_millis(20));
                    std::fs::write(&target, b"someone's edit").unwrap()
                }
                _ => {}
            }
            finish_interrupted(&l);
            let now = std::fs::read(&target).unwrap();
            if resumed {
                assert_eq!(now, sealed, "{name}");
            } else {
                assert_eq!(now, b"someone's edit", "{name}");
            }
            assert!(
                std::fs::read_dir(&dir).unwrap().next().is_none(),
                "{name}: notes cleaned up"
            );
        }
    }
}
