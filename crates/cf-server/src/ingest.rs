//! Backup ingest and browser uploads: chunked, resumable, verified, never overwriting.
//!
//! Rules: chunks append to `<library>\.cloudform\tmp\<id>.<ext>`; the resume offset is the real file
//! length; commit re-checks the full hash, flushes, and moves the file into place without replacing
//! anything. Only then is the ledger written and the phone told it's backed up.

use std::collections::HashMap;
use std::io::{Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use anyhow::Context;
use axum::http::StatusCode;
use cf_proto::*;
use chrono::{Datelike, Local, NaiveDateTime, TimeZone};
use rusqlite::{OptionalExtension, params};

use crate::app::{App, random_hex};
use crate::auth::Caller;
use crate::db::now_ms;
use crate::error::{ApiResult, AppError};
use crate::fsutil;
use crate::library::{self, Library, free_name, norm_rel, safe_join, sanitize_name};

const MAX_FILE: u64 = 128 * 1024 * 1024 * 1024;
/// Most bytes one check request may hash on the PC while matching files already in place.
const CHECK_HASH_BUDGET: u64 = 4 * 1024 * 1024 * 1024;

/// Running hashes of uploads in progress, so commit doesn't re-read big files.
static HASHERS: Mutex<Option<HashMap<String, (u64, blake3::Hasher)>>> = Mutex::new(None);

fn take_hasher(id: &str) -> Option<(u64, blake3::Hasher)> {
    HASHERS
        .lock()
        .unwrap_or_else(|p| p.into_inner())
        .as_mut()?
        .remove(id)
}

fn put_hasher(id: &str, h: (u64, blake3::Hasher)) {
    HASHERS
        .lock()
        .unwrap_or_else(|p| p.into_inner())
        .get_or_insert_with(HashMap::new)
        .insert(id.to_string(), h);
}

/// The uploads being put away right now, each with its turn.
static PUTTING_AWAY: Mutex<Option<HashMap<String, Arc<tokio::sync::Mutex<()>>>>> = Mutex::new(None);

/// Does what's left to do for a finished upload (`work`: its commit) to the end, also when the
/// sender hangs up halfway: its file would be in the library with no record of it, and asking
/// again would say it never arrived. One at a time per upload: a sender who lost the answer and
/// asks again meanwhile waits here, and gets the same one.
pub async fn to_the_end<T: Send + 'static>(
    id: &str,
    work: impl Future<Output = ApiResult<T>> + Send + 'static,
) -> ApiResult<T> {
    let id = id.to_string();
    let turn = PUTTING_AWAY
        .lock()
        .unwrap_or_else(|p| p.into_inner())
        .get_or_insert_with(HashMap::new)
        .entry(id.clone())
        .or_default()
        .clone();
    tokio::spawn(async move {
        let done = {
            let _mine = turn.lock().await;
            work.await
        };
        let mut all = PUTTING_AWAY.lock().unwrap_or_else(|p| p.into_inner());
        // Nobody else waits for it: this one's and the list's are the last two.
        if let Some(all) = all.as_mut()
            && Arc::strong_count(&turn) <= 2
        {
            all.remove(&id);
        }
        done
    })
    .await
    .map_err(|e| AppError::internal(e.to_string()))?
}

#[derive(Debug, Clone)]
struct Upload {
    id: String,
    kind: String,
    device_id: Option<i64>,
    user_id: i64,
    library_id: i64,
    hash: Option<String>,
    size: u64,
    name: String,
    dir: Option<String>,
    taken_at: Option<i64>,
    modified_at: Option<i64>,
    local_id: Option<String>,
    source_dir: Option<String>,
    tmp_name: String,
    committed: bool,
    result_path: Option<String>,
    result_status: Option<String>,
    /// Uploads through an upload link: the link, and the name its sender gave.
    share_id: Option<i64>,
    sender: Option<String>,
}

fn load_upload(c: &rusqlite::Connection, id: &str) -> anyhow::Result<Option<Upload>> {
    Ok(c.query_row(
        "SELECT id, kind, device_id, user_id, library_id, hash, size, name, dir, taken_at, modified_at, local_id,
                source_dir, tmp_name, committed_at IS NOT NULL, result_path, result_status, share_id, sender
         FROM uploads WHERE id = ?1",
        [id],
        |r| {
            Ok(Upload {
                id: r.get(0)?,
                kind: r.get(1)?,
                device_id: r.get(2)?,
                user_id: r.get(3)?,
                library_id: r.get(4)?,
                hash: r.get(5)?,
                size: r.get::<_, i64>(6)? as u64,
                name: r.get(7)?,
                dir: r.get(8)?,
                taken_at: r.get(9)?,
                modified_at: r.get(10)?,
                local_id: r.get(11)?,
                source_dir: r.get(12)?,
                tmp_name: r.get(13)?,
                committed: r.get(14)?,
                result_path: r.get(15)?,
                result_status: r.get(16)?,
                share_id: r.get(17)?,
                sender: r.get(18)?,
            })
        },
    )
    .optional()?)
}

pub(crate) struct DeviceDest {
    name: String,
    pub(crate) library: Library,
    template: String,
}

pub(crate) async fn device_dest(app: &Arc<App>, device_id: i64) -> ApiResult<DeviceDest> {
    let default_lib = app.settings().backup.default_library_id;
    app.state
        .read(move |c| {
            let (name, lib_id, template, user_id): (String, Option<i64>, String, i64) = c.query_row(
                "SELECT name, dest_library_id, dest_template, user_id FROM devices WHERE id = ?1",
                [device_id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
            )?;
            let own = match lib_id {
                Some(l) => Some(l),
                None => crate::groups::own_dest(c, user_id)?.map(|d| d.0),
            };
            let libs = library::photos(c)?;
            // A phone (or its account, or its group) with a folder of its own never spills into
            // another library: if that one turned read-only, backups pause instead.
            let library = match own {
                Some(id) => libs.iter().find(|l| l.id == id).cloned(),
                None => default_lib
                    .and_then(|id| libs.iter().find(|l| l.id == id && l.writable).cloned())
                    .or_else(|| libs.iter().find(|l| l.writable).cloned()),
            };
            // Nor into another group's folder: they'd see these photos, and this account wouldn't.
            if let Some(l) = &library
                && !crate::groups::may_back_up_into(c, user_id, l.id)?
            {
                return Err(AppError::new(
                    StatusCode::SERVICE_UNAVAILABLE,
                    codes::READ_ONLY,
                    format!("Backups are paused: this phone's folder, \"{}\", belongs to a group this account isn't in. An admin can choose your group's folder in CloudForm's Settings → Groups.", l.name),
                )
                .into());
            }
            if let Some(l) = library.as_ref().filter(|l| !l.writable) {
                return Err(AppError::new(
                    StatusCode::SERVICE_UNAVAILABLE,
                    codes::READ_ONLY,
                    format!("This phone backs up into \"{}\", which is read-only now. Make it writable in the web app, or choose another folder for this phone.", l.name),
                )
                .into());
            }
            let Some(library) = library else {
                return Err(AppError::new(
                    StatusCode::SERVICE_UNAVAILABLE,
                    codes::READ_ONLY,
                    "No writable library is set up for backups. Mark a library folder writable in the web app.",
                )
                .into());
            };
            Ok(DeviceDest { name, library, template })
        })
        .await
        .map_err(Into::into)
}

/// Picks the date that decides the folder: EXIF/video date, then a date in the file name,
/// then when the phone saved it. Returns (utc ms, tz offset minutes).
pub fn pick_date(
    meta: Option<&cf_media::MediaMeta>,
    name: &str,
    taken_hint: Option<i64>,
    modified: Option<i64>,
) -> (i64, i32) {
    if let Some(m) = meta
        && matches!(m.date_source.as_str(), "exif" | "video")
        && let Some(t) = m.taken_at
    {
        return (t, m.tz_offset_min.unwrap_or_else(|| local_offset(t)));
    }
    if let Some(naive) = cf_media::date_from_filename(name)
        && let Some(t) = local_naive_to_utc(naive)
    {
        return (t, local_offset(t));
    }
    let t = taken_hint
        .filter(|t| *t > 0)
        .or(modified.filter(|t| *t > 0))
        .unwrap_or_else(now_ms);
    (t, local_offset(t))
}

/// The modified time a phone or browser gave for its file, when it's believable (after 1970, not
/// in the future). The copy on the PC keeps it, as a copy made in Explorer would.
fn kept_mtime(t: Option<i64>) -> Option<i64> {
    t.filter(|t| *t > 0 && *t <= now_ms())
}

/// Date in a file name like `IMG_20261129_123456.jpg`, as UTC ms (assuming this PC's time zone).
pub fn name_date(name: &str) -> Option<i64> {
    cf_media::date_from_filename(name).and_then(local_naive_to_utc)
}

fn local_naive_to_utc(n: NaiveDateTime) -> Option<i64> {
    Local
        .from_local_datetime(&n)
        .earliest()
        .map(|d| d.timestamp_millis())
}

pub fn local_offset(utc_ms: i64) -> i32 {
    Local
        .timestamp_millis_opt(utc_ms)
        .single()
        .map(|d| d.offset().local_minus_utc() / 60)
        .unwrap_or(0)
}

/// Expands a folder template: `{year}`, `{month}`, `{device}`, `{source}`.
pub fn expand_template(
    template: &str,
    utc_ms: i64,
    tz: i32,
    device: &str,
    source_dir: Option<&str>,
) -> String {
    let local = chrono::DateTime::from_timestamp_millis(utc_ms + tz as i64 * 60_000)
        .map(|d| d.naive_utc())
        .unwrap_or_default();
    let source = source_dir
        .and_then(|s| s.split(['/', '\\']).rfind(|x| !x.is_empty()))
        .unwrap_or("Phone");
    let t = if template.trim().is_empty() {
        "{year}"
    } else {
        template
    };
    let expanded = t
        .replace("{year}", &format!("{:04}", local.year()))
        .replace("{month}", &format!("{:02}", local.month()))
        .replace("{device}", &sanitize_name(device))
        .replace("{source}", &sanitize_name(source));
    norm_rel(&expanded)
        .split('/')
        .map(sanitize_name)
        .collect::<Vec<_>>()
        .join("/")
}

fn tmp_path(lib: &Library, tmp_name: &str) -> PathBuf {
    lib.tmp_dir().join(tmp_name)
}

fn file_len(p: &Path) -> u64 {
    std::fs::metadata(p).map(|m| m.len()).unwrap_or(0)
}

// ---------------------------------------------------------------------------
// Check
// ---------------------------------------------------------------------------

pub async fn check(app: &Arc<App>, caller: &Caller, req: CheckRequest) -> ApiResult<CheckResponse> {
    let device_id = caller
        .device_id
        .ok_or_else(|| AppError::forbidden("Only paired phones can back up."))?;
    if req.items.len() > 500 {
        return Err(AppError::bad("Send at most 500 items per check."));
    }
    let dest = device_dest(app, device_id).await?;
    let app2 = app.clone();
    let results = tokio::task::spawn_blocking(move || -> anyhow::Result<Vec<CheckResult>> {
        let mut budget = CHECK_HASH_BUDGET;
        let mut out = Vec::with_capacity(req.items.len());
        for it in req.items {
            let hash = it.hash.to_ascii_lowercase();
            let found = find_existing(&app2, device_id, &dest, &it, &hash, &mut budget)?;
            out.push(match found {
                Some(rel) => CheckResult {
                    local_id: it.local_id,
                    hash,
                    status: CheckStatus::Have,
                    rel_path: Some(rel),
                },
                None => CheckResult {
                    local_id: it.local_id,
                    hash,
                    status: CheckStatus::Need,
                    rel_path: None,
                },
            });
        }
        Ok(out)
    })
    .await
    .context("check task")??;
    Ok(CheckResponse { results })
}

/// Does the server already hold this file? Records a ledger row for this phone when it does.
fn find_existing(
    app: &Arc<App>,
    device_id: i64,
    dest: &DeviceDest,
    it: &CheckItem,
    hash: &str,
    budget: &mut u64,
) -> anyhow::Result<Option<String>> {
    // 1. This phone sent it before (even if it was moved or deleted in Explorer since).
    let mine: Option<String> = app.state.read_blocking(|c| {
        Ok(c.query_row(
            "SELECT rel_path FROM ledger WHERE device_id = ?1 AND hash = ?2",
            params![device_id, hash],
            |r| r.get(0),
        )
        .optional()?)
    })?;
    if mine.is_some() {
        return Ok(mine);
    }
    // The photo as the phone has it, and every version CloudForm made of it (turned).
    let versions = app
        .state
        .read_blocking(|c| crate::edit::versions(c, hash))?;
    let edited = versions.len() > 1;
    let lib = &dest.library;
    // Sizes as the phone knows them (an encrypted file is a little bigger on disk).
    let present = |rel: &str| -> bool {
        safe_join(&lib.path, rel)
            .ok()
            .and_then(|p| crate::crypto::plain_len(&p).ok())
            .is_some_and(|n| n == it.size)
    };
    // 2. Another phone sent the same file into this library.
    let others: Vec<String> = app.state.read_blocking(|c| {
        let mut st =
            c.prepare("SELECT rel_path FROM ledger WHERE hash = ?1 AND library_id = ?2")?;
        let rows = st.query_map(params![hash, lib.id], |r| r.get(0))?;
        Ok(rows.collect::<Result<Vec<String>, _>>()?)
    })?;
    // 3. A file in this library is already known to have this hash (or a version's).
    let known: Vec<String> = app.cache.read_blocking(|c| {
        let mut st = c.prepare("SELECT path FROM hashes WHERE hash = ?1 AND library_id = ?2")?;
        let mut out = vec![];
        for v in &versions {
            let rows = st.query_map(params![v, lib.id], |r| r.get(0))?;
            out.extend(rows.collect::<Result<Vec<String>, _>>()?);
        }
        Ok(out)
    })?;
    // A turned version can differ in size: it's checked by its hash instead.
    let a_version = |rel: &str| {
        edited && matches!(hash_library_file(app, lib, rel), Ok(Some(h)) if versions.contains(&h))
    };
    for rel in others.iter().chain(known.iter()) {
        if present(rel) || a_version(rel) {
            record_ledger(
                app,
                device_id,
                hash,
                it.size,
                lib.id,
                rel,
                Some(&it.local_id),
            )?;
            return Ok(Some(rel.clone()));
        }
    }
    // 4. Where it would land, a file with the same name and size: hash it once to be sure
    //    (this is what lets a library filled by another sync tool match without re-uploading).
    if it.size <= *budget {
        let (t, tz) = pick_date(None, &it.name, it.taken_at, None);
        let dir = expand_template(&dest.template, t, tz, &dest.name, None);
        let rel = if dir.is_empty() {
            sanitize_name(&it.name)
        } else {
            format!("{dir}/{}", sanitize_name(&it.name))
        };
        if present(&rel) {
            *budget -= it.size;
            if let Some(h) = hash_library_file(app, lib, &rel)?
                && versions.contains(&h)
            {
                record_ledger(
                    app,
                    device_id,
                    hash,
                    it.size,
                    lib.id,
                    &rel,
                    Some(&it.local_id),
                )?;
                return Ok(Some(rel));
            }
        }
    }
    Ok(None)
}

/// Hashes a library file, caching the result in the metadata cache.
pub fn hash_library_file(
    app: &Arc<App>,
    lib: &Library,
    rel: &str,
) -> anyhow::Result<Option<String>> {
    let Ok(path) = safe_join(&lib.path, rel) else {
        return Ok(None);
    };
    let Ok(md) = std::fs::metadata(&path) else {
        return Ok(None);
    };
    let (size, mtime) = (md.len() as i64, fsutil::mtime_ms(&md));
    let (lib_id, rel_s) = (lib.id, rel.to_string());
    let cached: Option<String> = app.cache.read_blocking(|c| {
        Ok(c.query_row(
            "SELECT hash FROM hashes WHERE library_id = ?1 AND path = ?2 AND size = ?3 AND mtime = ?4",
            params![lib_id, rel_s, size, mtime],
            |r| r.get(0),
        )
        .optional()?)
    })?;
    if let Some(h) = cached {
        return Ok(Some(h));
    }
    let h = match fsutil::hash_file(&path) {
        Ok(h) => h,
        // Encrypted and locked: unknown for now.
        Err(e) if crate::crypto::is_locked(&e) => return Ok(None),
        Err(e) => return Err(e.into()),
    };
    let h2 = h.clone();
    app.cache.write_blocking(|c| {
        c.execute(
            "INSERT INTO hashes(library_id, path, size, mtime, hash) VALUES (?1, ?2, ?3, ?4, ?5)
             ON CONFLICT(library_id, path) DO UPDATE SET size = excluded.size, mtime = excluded.mtime, hash = excluded.hash",
            params![lib_id, rel_s, size, mtime, h2],
        )?;
        Ok(())
    })?;
    Ok(Some(h))
}

fn record_ledger(
    app: &Arc<App>,
    device_id: i64,
    hash: &str,
    size: u64,
    library_id: i64,
    rel: &str,
    local_id: Option<&str>,
) -> anyhow::Result<()> {
    let (hash, rel, local_id) = (
        hash.to_string(),
        rel.to_string(),
        local_id.map(str::to_string),
    );
    app.state.write_blocking(|c| {
        c.execute(
            "INSERT INTO ledger(device_id, hash, size, library_id, rel_path, local_id, received_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7) ON CONFLICT(device_id, hash) DO NOTHING",
            params![
                device_id,
                hash,
                size as i64,
                library_id,
                rel,
                local_id,
                now_ms()
            ],
        )?;
        Ok(())
    })
}

// ---------------------------------------------------------------------------
// Start / chunk / commit
// ---------------------------------------------------------------------------

pub async fn start_backup(
    app: &Arc<App>,
    caller: &Caller,
    s: UploadStart,
) -> ApiResult<UploadState> {
    let device_id = caller
        .device_id
        .ok_or_else(|| AppError::forbidden("Only paired phones can back up."))?;
    let hash = s.hash.to_ascii_lowercase();
    if hash.len() != 64 || !hash.chars().all(|c| c.is_ascii_hexdigit()) {
        return Err(AppError::bad("hash must be a BLAKE3 hex digest"));
    }
    if s.size == 0 || s.size > MAX_FILE {
        return Err(AppError::bad("That file size isn't supported."));
    }
    let dest = device_dest(app, device_id).await?;
    let floor = app.settings().backup.free_space_floor_gb;
    let lib = dest.library.clone();
    // Resume an unfinished upload of the same file.
    let h2 = hash.clone();
    let existing: Option<String> = app
        .state
        .read(move |c| {
            Ok(c.query_row(
                "SELECT id FROM uploads WHERE kind = 'backup' AND device_id = ?1 AND hash = ?2 ORDER BY created_at DESC LIMIT 1",
                params![device_id, h2],
                |r| r.get(0),
            )
            .optional()?)
        })
        .await?;
    if let Some(id) = existing {
        let id2 = id.clone();
        if let Some(u) = app.state.read(move |c| load_upload(c, &id2)).await?
            && (u.library_id == lib.id || u.committed)
        {
            let offset = if u.committed {
                u.size
            } else {
                file_len(&tmp_path(&lib, &u.tmp_name))
            };
            if !u.committed {
                lib.check_writable(u.size.saturating_sub(offset), floor)?;
            }
            return Ok(UploadState {
                upload_id: id,
                offset,
                chunk_size: MAX_CHUNK,
            });
        }
    }
    lib.check_writable(s.size, floor)?;
    let id = random_hex(16);
    let ext = library::split_ext(&sanitize_name(&s.name))
        .1
        .to_ascii_lowercase();
    let tmp_name = format!("{id}{ext}");
    std::fs::create_dir_all(lib.tmp_dir())?;
    std::fs::File::create(tmp_path(&lib, &tmp_name))?;
    let (id2, user_id, lib_id) = (id.clone(), caller.user.id, lib.id);
    app.state
        .write(move |c| {
            let now = now_ms();
            c.execute(
                "INSERT INTO uploads(id, kind, device_id, user_id, library_id, hash, size, name, taken_at, modified_at, mime,
                                     local_id, source_dir, tmp_name, created_at, updated_at)
                 VALUES (?1, 'backup', ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?14)",
                params![
                    id2, device_id, user_id, lib_id, hash, s.size as i64, s.name, s.taken_at, s.modified_at, s.mime,
                    s.local_id, s.source_dir, tmp_name, now
                ],
            )?;
            Ok(())
        })
        .await?;
    Ok(UploadState {
        upload_id: id,
        offset: 0,
        chunk_size: MAX_CHUNK,
    })
}

pub async fn start_file(
    app: &Arc<App>,
    caller: &Caller,
    s: FileUploadStart,
) -> ApiResult<UploadState> {
    caller.check_lib(s.library_id)?;
    if s.size > MAX_FILE {
        return Err(AppError::bad("That file is too big."));
    }
    let lib = load_lib(app, s.library_id).await?;
    lib.check_writable(s.size, app.settings().backup.free_space_floor_gb)?;
    let dir = norm_rel(&s.dir);
    safe_join(&lib.path, &dir)?;
    let name = sanitize_name(&s.name);
    let id = random_hex(16);
    let ext = library::split_ext(&name).1.to_ascii_lowercase();
    let tmp_name = format!("{id}{ext}");
    std::fs::create_dir_all(lib.tmp_dir())?;
    std::fs::File::create(tmp_path(&lib, &tmp_name))?;
    let (id2, user_id) = (id.clone(), caller.user.id);
    app.state
        .write(move |c| {
            let now = now_ms();
            c.execute(
                "INSERT INTO uploads(id, kind, user_id, library_id, size, name, dir, tmp_name, created_at, updated_at, modified_at)
                 VALUES (?1, 'file', ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?8, ?9)",
                params![id2, user_id, s.library_id, s.size as i64, name, dir, tmp_name, now, s.modified_at],
            )?;
            Ok(())
        })
        .await?;
    Ok(UploadState {
        upload_id: id,
        offset: 0,
        chunk_size: MAX_CHUNK,
    })
}

/// A file arriving through upload link `share_id` (owned by `owner`) into `dir`.
pub async fn start_drop(
    app: &Arc<App>,
    owner: &Caller,
    share_id: i64,
    sender: &str,
    f: FileUploadStart,
) -> ApiResult<UploadState> {
    let (library_id, size) = (f.library_id, f.size);
    owner.check_lib(library_id)?;
    if size > MAX_FILE {
        return Err(AppError::bad("That file is too big."));
    }
    let lib = load_lib(app, library_id).await?;
    lib.check_writable(size, app.settings().backup.free_space_floor_gb)?;
    let dir = norm_rel(&f.dir);
    safe_join(&lib.path, &dir)?;
    let name = sanitize_name(&f.name);
    let id = random_hex(16);
    let ext = library::split_ext(&name).1.to_ascii_lowercase();
    let tmp_name = format!("{id}{ext}");
    std::fs::create_dir_all(lib.tmp_dir())?;
    std::fs::File::create(tmp_path(&lib, &tmp_name))?;
    let (id2, user_id, sender, modified) =
        (id.clone(), owner.user.id, sender.to_string(), f.modified_at);
    app.state
        .write(move |c| {
            let now = now_ms();
            c.execute(
                "INSERT INTO uploads(id, kind, user_id, library_id, size, name, dir, tmp_name, created_at, updated_at, share_id, sender,
                                     modified_at)
                 VALUES (?1, 'drop', ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?8, ?9, ?10, ?11)",
                params![id2, user_id, library_id, size as i64, name, dir, tmp_name, now, share_id, sender, modified],
            )?;
            Ok(())
        })
        .await?;
    Ok(UploadState {
        upload_id: id,
        offset: 0,
        chunk_size: MAX_CHUNK,
    })
}

/// A finished upload-link file, where it landed.
pub struct Dropped {
    pub path: String,
    pub sender: String,
    pub size: u64,
    /// False when this commit was a repeat (the reply to the first one got lost).
    pub fresh: bool,
}

/// Puts an upload-link file in its folder, under a free name (nothing is overwritten), marked as
/// from the internet; the link's owner counts as the one who added it.
pub async fn commit_drop(
    app: &Arc<App>,
    owner: &Caller,
    share_id: i64,
    id: &str,
) -> ApiResult<Dropped> {
    let u = own_upload(app, owner, id, &format!("drop:{share_id}")).await?;
    let sender = u.sender.clone().unwrap_or_default();
    if u.committed {
        return Ok(Dropped {
            path: u.result_path.unwrap_or_default(),
            sender,
            size: u.size,
            fresh: false,
        });
    }
    let lib = load_lib(app, u.library_id).await?;
    lib.check_writable(0, 0)?;
    let tmp = tmp_path(&lib, &u.tmp_name);
    let len = file_len(&tmp);
    if len != u.size {
        return Err(AppError::new(
            StatusCode::CONFLICT,
            codes::OFFSET_MISMATCH,
            "The upload isn't finished yet.",
        )
        .with_detail(serde_json::json!({ "offset": len })));
    }
    let hash = full_hash(&u.id, &tmp, u.size).await?;
    let dir = u.dir.clone().unwrap_or_default();
    let (_, rel) = place(
        app,
        &lib,
        &tmp,
        &dir,
        &u.name,
        None,
        None,
        u.size,
        kept_mtime(u.modified_at),
    )
    .await?;
    if let Ok(p) = safe_join(&lib.path, &rel) {
        mark_from_internet(&p);
    }
    let (id2, rel2, lib_id, user) = (u.id.clone(), rel.clone(), lib.id, owner.user.id);
    app.state
        .write(move |c| {
            let tx = c.transaction()?;
            let now = now_ms();
            tx.execute(
                "UPDATE uploads SET committed_at = ?2, result_path = ?3, result_status = 'committed', updated_at = ?2 WHERE id = ?1",
                params![id2, now, rel2],
            )?;
            // A new file at this path: records still kept there were another file's.
            crate::scanner::forget_owners(&tx, lib_id, &rel2)?;
            crate::shares::revoke_at(&tx, lib_id, &rel2)?;
            tx.execute(
                "INSERT OR REPLACE INTO file_owners(library_id, rel_path, user_id) VALUES (?1, ?2, ?3)",
                params![lib_id, rel2, user],
            )?;
            tx.commit()?;
            Ok(())
        })
        .await?;
    take_hasher(&u.id);
    let _ = cache_hash(app, lib.id, &rel, &hash).await;
    crate::scanner::index_new(app, lib.id, &rel, None);
    Ok(Dropped {
        path: rel,
        sender,
        size: u.size,
        fresh: true,
    })
}

/// Windows' "downloaded from the internet" mark on a file a stranger sent: Explorer warns before
/// running it, and Office opens it in Protected View. Best effort: a drive without alternate data
/// streams just doesn't get it.
fn mark_from_internet(p: &Path) {
    #[cfg(windows)]
    {
        let mut s = p.as_os_str().to_os_string();
        s.push(":Zone.Identifier");
        if let Err(e) = std::fs::write(&s, b"[ZoneTransfer]\r\nZoneId=3\r\n") {
            tracing::debug!("no internet mark on {}: {e}", p.display());
        }
    }
    #[cfg(not(windows))]
    let _ = p;
}

async fn load_lib(app: &Arc<App>, id: i64) -> ApiResult<Library> {
    app.state
        .read(move |c| library::load(c, id))
        .await?
        .ok_or_else(|| AppError::not_found("That library doesn't exist."))
}

async fn own_upload(app: &Arc<App>, caller: &Caller, id: &str, kind: &str) -> ApiResult<Upload> {
    let id2 = id.to_string();
    let u = app
        .state
        .read(move |c| load_upload(c, &id2))
        .await?
        .ok_or_else(|| AppError::not_found("Unknown upload. Start again."))?;
    let mine = match kind {
        "backup" => u.kind == "backup" && u.device_id.is_some() && u.device_id == caller.device_id,
        // An upload link's: `drop:<share id>`, sent for the link's owner.
        k if k.starts_with("drop:") => {
            u.kind == "drop"
                && u.user_id == caller.user.id
                && u.share_id.map(|s| format!("drop:{s}")).as_deref() == Some(k)
        }
        _ => u.kind == "file" && u.user_id == caller.user.id,
    };
    if !mine {
        return Err(AppError::not_found("Unknown upload. Start again."));
    }
    Ok(u)
}

pub async fn chunk(
    app: &Arc<App>,
    caller: &Caller,
    id: &str,
    kind: &str,
    offset: u64,
    body: bytes::Bytes,
) -> ApiResult<UploadState> {
    let u = own_upload(app, caller, id, kind).await?;
    if u.committed {
        return Ok(UploadState {
            upload_id: u.id,
            offset: u.size,
            chunk_size: MAX_CHUNK,
        });
    }
    if body.len() as u64 > MAX_CHUNK {
        return Err(AppError::bad("Chunks can be at most 8 MiB."));
    }
    let lib = load_lib(app, u.library_id).await?;
    let floor = app.settings().backup.free_space_floor_gb;
    let path = tmp_path(&lib, &u.tmp_name);
    let upload_id = u.id.clone();
    let size = u.size;
    let a = app.clone();
    let new_len = tokio::task::spawn_blocking(move || -> ApiResult<u64> {
        // The drive's marker and free space are read here too: a disk waking up holds this
        // thread, not one that serves requests.
        lib.check_writable(body.len() as u64, floor)?;
        a.last_upload_at
            .store(now_ms(), std::sync::atomic::Ordering::Relaxed);
        let mut f = std::fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(false)
            .open(&path)?;
        let len = f.metadata()?.len();
        if offset > len {
            return Err(AppError::new(
                StatusCode::CONFLICT,
                codes::OFFSET_MISMATCH,
                "Resume from the server's offset.",
            )
            .with_detail(serde_json::json!({ "offset": len })));
        }
        if offset + body.len() as u64 > size {
            return Err(AppError::bad("More data than the file size."));
        }
        let mut hasher = take_hasher(&upload_id).filter(|(o, _)| *o == offset);
        if offset < len {
            // A chunk sent again after a lost reply: rewrite from there.
            f.set_len(offset)?;
            if offset == 0 {
                hasher = None;
            }
        }
        f.seek(SeekFrom::Start(offset))?;
        f.write_all(&body)?;
        let end = offset + body.len() as u64;
        let h = match hasher {
            Some((_, mut h)) => {
                h.update(&body);
                Some(h)
            }
            None if offset == 0 => {
                let mut h = blake3::Hasher::new();
                h.update(&body);
                Some(h)
            }
            None => None,
        };
        if let Some(h) = h {
            put_hasher(&upload_id, (end, h));
        }
        Ok(end)
    })
    .await
    .map_err(|e| AppError::internal(e.to_string()))??;
    let id2 = u.id.clone();
    // Tells the cleanup of abandoned uploads it's still coming. Every ten minutes will do: each
    // write waits for the disk.
    app.state
        .write(move |c| {
            c.execute(
                "UPDATE uploads SET updated_at = ?2 WHERE id = ?1 AND updated_at < ?2 - 600000",
                params![id2, now_ms()],
            )?;
            Ok(())
        })
        .await?;
    Ok(UploadState {
        upload_id: u.id,
        offset: new_len,
        chunk_size: MAX_CHUNK,
    })
}

pub async fn commit_backup(app: &Arc<App>, caller: &Caller, id: &str) -> ApiResult<CommitResult> {
    let u = own_upload(app, caller, id, "backup").await?;
    if u.committed {
        return Ok(CommitResult {
            status: if u.result_status.as_deref() == Some("duplicate") {
                CommitStatus::Duplicate
            } else {
                CommitStatus::Committed
            },
            library_id: u.library_id,
            rel_path: u.result_path.unwrap_or_default(),
        });
    }
    let device_id = u
        .device_id
        .ok_or_else(|| AppError::forbidden("not a backup"))?;
    let dest = device_dest(app, device_id).await?;
    let lib = load_lib(app, u.library_id).await?;
    lib.check_writable(0, 0)?;
    let tmp = tmp_path(&lib, &u.tmp_name);
    let len = file_len(&tmp);
    if len != u.size {
        return Err(AppError::new(
            StatusCode::CONFLICT,
            codes::OFFSET_MISMATCH,
            "The upload isn't finished yet.",
        )
        .with_detail(serde_json::json!({ "offset": len })));
    }
    let actual = full_hash(&u.id, &tmp, u.size).await?;
    let expected = u.hash.clone().unwrap_or_default();
    if actual != expected {
        let _ = std::fs::remove_file(&tmp);
        let id2 = u.id.clone();
        app.state
            .write(move |c| Ok(c.execute("DELETE FROM uploads WHERE id = ?1", [id2])?))
            .await?;
        return Err(AppError::new(
            StatusCode::UNPROCESSABLE_ENTITY,
            codes::HASH_MISMATCH,
            "The file arrived damaged (hash mismatch). It will be sent again.",
        ));
    }
    // Where does it go? EXIF date, then file name date, then the phone's date.
    let meta = app.media.probe(&tmp).await;
    let (t, tz) = pick_date(meta.as_ref(), &u.name, u.taken_at, u.modified_at);
    let dir = expand_template(&dest.template, t, tz, &dest.name, u.source_dir.as_deref());
    let (status, rel) = place(
        app,
        &lib,
        &tmp,
        &dir,
        &u.name,
        Some(&dest.name),
        Some(&actual),
        u.size,
        kept_mtime(u.modified_at),
    )
    .await?;
    let st = if status == CommitStatus::Duplicate {
        "duplicate"
    } else {
        "committed"
    };
    let (id2, rel2, hash2, local_id) = (
        u.id.clone(),
        rel.clone(),
        actual.clone(),
        u.local_id.clone(),
    );
    let lib_id = lib.id;
    let size = u.size as i64;
    app.state
        .write(move |c| {
            let tx = c.transaction()?;
            let now = now_ms();
            // A new file at this path: records still kept there were another file's.
            if st == "committed" {
                crate::scanner::forget_owners(&tx, lib_id, &rel2)?;
                crate::shares::revoke_at(&tx, lib_id, &rel2)?;
            }
            tx.execute(
                "INSERT INTO ledger(device_id, hash, size, library_id, rel_path, local_id, received_at, added)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
                 ON CONFLICT(device_id, hash) DO UPDATE SET rel_path = excluded.rel_path, added = MAX(added, excluded.added)",
                params![device_id, hash2, size, lib_id, rel2, local_id, now, st == "committed"],
            )?;
            tx.execute(
                "UPDATE uploads SET committed_at = ?2, result_path = ?3, result_status = ?4, updated_at = ?2 WHERE id = ?1",
                params![id2, now, rel2, st],
            )?;
            tx.execute("UPDATE devices SET last_backup_at = ?2 WHERE id = ?1", params![device_id, now])?;
            tx.commit()?;
            Ok(())
        })
        .await?;
    take_hasher(&u.id);
    if status == CommitStatus::Committed {
        crate::scanner::index_new(app, lib.id, &rel, Some(device_id));
    }
    Ok(CommitResult {
        status,
        library_id: lib.id,
        rel_path: rel,
    })
}

pub async fn commit_file(app: &Arc<App>, caller: &Caller, id: &str) -> ApiResult<FileUploadDone> {
    let u = own_upload(app, caller, id, "file").await?;
    if u.committed {
        return Ok(FileUploadDone {
            library_id: u.library_id,
            path: u.result_path.unwrap_or_default(),
        });
    }
    let lib = load_lib(app, u.library_id).await?;
    lib.check_writable(0, 0)?;
    let tmp = tmp_path(&lib, &u.tmp_name);
    let len = file_len(&tmp);
    if len != u.size {
        return Err(AppError::new(
            StatusCode::CONFLICT,
            codes::OFFSET_MISMATCH,
            "The upload isn't finished yet.",
        )
        .with_detail(serde_json::json!({ "offset": len })));
    }
    let hash = full_hash(&u.id, &tmp, u.size).await?;
    let dir = u.dir.clone().unwrap_or_default();
    // The same file sent again (a phone folder's backup turned off and on, the app reinstalled) is
    // already here: no "(2)" copy of it.
    let (status, rel) = place(
        app,
        &lib,
        &tmp,
        &dir,
        &u.name,
        None,
        Some(&hash),
        u.size,
        kept_mtime(u.modified_at),
    )
    .await?;
    let fresh = status == CommitStatus::Committed;
    let (id2, rel2, lib_id, owner) = (u.id.clone(), rel.clone(), lib.id, caller.user.id);
    app.state
        .write(move |c| {
            let tx = c.transaction()?;
            let now = now_ms();
            tx.execute(
                "UPDATE uploads SET committed_at = ?2, result_path = ?3, result_status = ?4, updated_at = ?2 WHERE id = ?1",
                params![id2, now, rel2, if fresh { "committed" } else { "duplicate" }],
            )?;
            // Whoever uploaded a file may delete it again (admins can delete anything). One that
            // was already here stays whoever's it was.
            if fresh {
                // A new file at this path: records still kept there were another file's.
                crate::scanner::forget_owners(&tx, lib_id, &rel2)?;
                crate::shares::revoke_at(&tx, lib_id, &rel2)?;
                tx.execute(
                    "INSERT OR REPLACE INTO file_owners(library_id, rel_path, user_id) VALUES (?1, ?2, ?3)",
                    params![lib_id, rel2, owner],
                )?;
            }
            tx.commit()?;
            Ok(())
        })
        .await?;
    take_hasher(&u.id);
    if fresh {
        crate::scanner::index_new(app, lib.id, &rel, None);
    }
    app.audit(
        Some(caller.user.id),
        caller.client.ip,
        "upload",
        if fresh {
            format!("{}: {rel}", lib.name)
        } else {
            format!("{}: {rel} (already there)", lib.name)
        },
    )
    .await;
    Ok(FileUploadDone {
        library_id: lib.id,
        path: rel,
    })
}

async fn full_hash(upload_id: &str, tmp: &Path, size: u64) -> ApiResult<String> {
    if let Some((off, h)) = take_hasher(upload_id)
        && off == size
    {
        return Ok(h.finalize().to_hex().to_string());
    }
    let p = tmp.to_path_buf();
    Ok(tokio::task::spawn_blocking(move || fsutil::hash_file(&p))
        .await
        .map_err(|e| AppError::internal(e.to_string()))??)
}

async fn cache_hash(app: &Arc<App>, lib_id: i64, rel: &str, hash: &str) -> anyhow::Result<()> {
    let lib = app
        .state
        .read(move |c| library::load(c, lib_id))
        .await?
        .context("library")?;
    let p = safe_join(&lib.path, rel).map_err(|e| anyhow::anyhow!("{e}"))?;
    let md = std::fs::metadata(&p)?;
    let (rel, hash) = (rel.to_string(), hash.to_string());
    let (size, mtime) = (md.len() as i64, fsutil::mtime_ms(&md));
    app.cache
        .write(move |c| {
            c.execute(
                "INSERT INTO hashes(library_id, path, size, mtime, hash) VALUES (?1, ?2, ?3, ?4, ?5)
                 ON CONFLICT(library_id, path) DO UPDATE SET size = excluded.size, mtime = excluded.mtime, hash = excluded.hash",
                params![lib_id, rel, size, mtime, hash],
            )?;
            Ok(())
        })
        .await
}

/// Moves a finished temp file into `dir/name`. Identical file already there → `Duplicate`.
/// Name clash → `name (tag).ext`, `name (tag) (2).ext`, ... Never replaces anything.
/// `modified`: the file's own modified time, which the copy on the PC keeps (so one with no date
/// of its own sorts by it, not by when it came).
#[allow(clippy::too_many_arguments)]
async fn place(
    app: &Arc<App>,
    lib: &Library,
    tmp: &Path,
    dir: &str,
    name: &str,
    tag: Option<&str>,
    hash: Option<&str>,
    size: u64,
    modified: Option<i64>,
) -> ApiResult<(CommitStatus, String)> {
    let dest_dir = safe_join(&lib.path, dir)?;
    let name = sanitize_name(name);
    let tag = tag.map(sanitize_name);
    // Already here: the same content under its name, or under a name a clash gave it before
    // ("IMG (Pixel).jpg", "notes (2).txt"). Then nothing new is written.
    if let Some(hash) = hash {
        let (app2, lib2, dir2) = (app.clone(), lib.clone(), dest_dir.clone());
        let h2 = hash.to_string();
        // This photo and the versions CloudForm made of it (turned, maybe another size).
        let want = app
            .state
            .read(move |c| crate::edit::versions(c, &h2))
            .await?;
        let (name2, tag2, rel_dir) = (name.clone(), tag.clone(), norm_rel(dir));
        let same = tokio::task::spawn_blocking(move || {
            library::names_taken_by(&dir2, &name2, tag2.as_deref())
                .into_iter()
                .find_map(|n| {
                    if want.len() == 1 && crate::crypto::plain_len(&dir2.join(&n)).ok()? != size {
                        return None;
                    }
                    let rel = if rel_dir.is_empty() {
                        n
                    } else {
                        format!("{rel_dir}/{n}")
                    };
                    match hash_library_file(&app2, &lib2, &rel) {
                        Ok(h) => h.is_some_and(|h| want.contains(&h)).then_some(rel),
                        // Unreadable: not known to be the same, so the new one is kept beside it.
                        Err(e) => {
                            tracing::warn!("can't read {rel} to compare an upload with it: {e:#}");
                            None
                        }
                    }
                })
        })
        .await
        .map_err(|e| AppError::internal(e.to_string()))?;
        if let Some(rel) = same {
            let _ = std::fs::remove_file(tmp);
            return Ok((CommitStatus::Duplicate, rel));
        }
    }
    // An encrypted group's folder gets the file sealed (its plaintext only sat in CloudForm's
    // own tmp folder while it arrived). Locked: the phone tries again later.
    let key = crate::private::upload_key(app, lib.id).await?;
    let tmp2 = tmp.to_path_buf();
    let (dest_dir2, name2) = (dest_dir.clone(), name.clone());
    let final_path = tokio::task::spawn_blocking(move || -> anyhow::Result<PathBuf> {
        std::fs::create_dir_all(&dest_dir2)?;
        fsutil::to_disk(&tmp2)?;
        if let Some((g, gk)) = key {
            let sealed = tmp2.with_extension("sealed");
            let src = std::fs::File::open(&tmp2)?;
            let len = src.metadata()?.len();
            let mut dst = std::io::BufWriter::new(std::fs::File::create(&sealed)?);
            crate::crypto::seal(&gk, g, len, &mut std::io::BufReader::new(src), &mut dst)?;
            dst.into_inner().map_err(|e| e.into_error())?.sync_all()?;
            std::fs::rename(&sealed, &tmp2)?;
        }
        if let Some(t) = modified
            && let Err(e) = fsutil::set_mtime_ms(&tmp2, t)
        {
            tracing::warn!("couldn't give {} its own date: {e}", tmp2.display());
        }
        for _ in 0..5 {
            let target = free_name(&dest_dir2, &name2, tag.as_deref());
            match fsutil::rename_no_replace(&tmp2, &target) {
                Ok(()) => return Ok(target),
                Err(e) if target.exists() => {
                    tracing::warn!("name taken while placing ({e}); trying the next name")
                }
                Err(e) => return Err(e.into()),
            }
        }
        anyhow::bail!("couldn't find a free file name in {}", dest_dir2.display())
    })
    .await
    .map_err(|e| AppError::internal(e.to_string()))??;
    let rel = library::rel_of(&lib.path, &final_path)
        .ok_or_else(|| AppError::internal("placed outside library"))?;
    if let Some(h) = hash {
        let _ = cache_hash(app, lib.id, &rel, h).await;
    }
    Ok((CommitStatus::Committed, rel))
}

// ---------------------------------------------------------------------------
// Free up space
// ---------------------------------------------------------------------------

/// Which of these files the PC has whole. Each is read again, so many long videos take many minutes:
/// the future ends with the answer. Dropped before that, the reading stops after the file it's at.
pub fn verify(
    app: &Arc<App>,
    caller: &Caller,
    req: VerifyRequest,
) -> ApiResult<impl Future<Output = anyhow::Result<VerifyResponse>> + Send + 'static + use<>> {
    let device_id = caller
        .device_id
        .ok_or_else(|| AppError::forbidden("Only paired phones can do that."))?;
    if req.items.len() > 500 {
        return Err(AppError::bad("Send at most 500 items at a time."));
    }
    let app2 = app.clone();
    let waiting = Arc::new(());
    let waited_for = Arc::downgrade(&waiting);
    let reading = tokio::task::spawn_blocking(move || -> anyhow::Result<Vec<String>> {
        let libs = app2.state.read_blocking(library::all)?;
        let mut ok = vec![];
        for it in req.items {
            anyhow::ensure!(waited_for.strong_count() > 0, "nobody waits for it");
            let hash = it.hash.to_ascii_lowercase();
            // The photo as the phone has it, or a version CloudForm made of it (turned).
            let versions = app2
                .state
                .read_blocking(|c| crate::edit::versions(c, &hash))?;
            let mut places: Vec<(i64, String)> = app2.state.read_blocking(|c| {
                let mut st = c.prepare(
                    "SELECT library_id, rel_path FROM ledger WHERE device_id = ?1 AND hash = ?2",
                )?;
                let rows =
                    st.query_map(params![device_id, hash], |r| Ok((r.get(0)?, r.get(1)?)))?;
                Ok(rows.collect::<Result<Vec<_>, _>>()?)
            })?;
            places.extend(app2.cache.read_blocking(|c| {
                let mut st = c.prepare("SELECT library_id, path FROM hashes WHERE hash = ?1")?;
                let mut out = vec![];
                for v in &versions {
                    let rows = st.query_map([v], |r| Ok((r.get(0)?, r.get(1)?)))?;
                    out.extend(rows.collect::<Result<Vec<_>, _>>()?);
                }
                Ok(out)
            })?);
            // A fresh re-hash of the file on disk; the ledger alone is not enough.
            let found = places.iter().any(|(lib_id, rel)| {
                let Some(lib) = libs.iter().find(|l| l.id == *lib_id) else {
                    return false;
                };
                if !lib.online() {
                    return false;
                }
                safe_join(&lib.path, rel)
                    .ok()
                    .and_then(|p| fsutil::hash_file(&p).ok())
                    .is_some_and(|h| versions.contains(&h))
            });
            if found {
                ok.push(it.local_id);
            }
        }
        Ok(ok)
    });
    Ok(async move {
        let _waiting = waiting;
        let verified = reading.await.context("verify task")??;
        Ok(VerifyResponse { verified })
    })
}

/// Re-reads a sample of backed-up files (the last week's newest, plus some older ones at random) and
/// compares them with the ledger. A file that differs without having been modified since it arrived
/// is damage; edits, moves and deletes made in Explorer are not.
pub async fn self_check(app: &Arc<App>) -> anyhow::Result<SelfCheckResult> {
    const DAY: i64 = 24 * 3600 * 1000;
    let app2 = app.clone();
    let r = tokio::task::spawn_blocking(move || -> anyhow::Result<SelfCheckResult> {
        let libs = app2.state.read_blocking(library::all)?;
        let week = now_ms() - 7 * DAY;
        let rows: Vec<(String, i64, String, i64)> = app2.state.read_blocking(|c| {
            let mut out = vec![];
            for sql in [
                "SELECT hash, library_id, rel_path, received_at FROM ledger WHERE received_at >= ?1 ORDER BY received_at DESC LIMIT 200",
                "SELECT hash, library_id, rel_path, received_at FROM ledger WHERE received_at < ?1 ORDER BY RANDOM() LIMIT 50",
            ] {
                let mut st = c.prepare(sql)?;
                let rows = st.query_map([week], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?;
                out.extend(rows.collect::<Result<Vec<_>, _>>()?);
            }
            Ok(out)
        })?;
        let mut res = SelfCheckResult { at: now_ms(), ..Default::default() };
        let mut seen = std::collections::HashSet::new();
        // ponytail: fixed nightly read budget; scale it with the library if 20 GB samples too little.
        let mut budget: u64 = 20_000_000_000;
        for (hash, lib_id, rel, received) in rows {
            if budget == 0 {
                break;
            }
            let Some(lib) = libs.iter().find(|l| l.id == lib_id && l.online()) else {
                continue;
            };
            let Ok(path) = safe_join(&lib.path, &rel) else {
                continue;
            };
            // Several phones' ledger rows can point at one file; check each file once per hash.
            if !seen.insert((lib_id, rel.clone(), hash.clone())) {
                continue;
            }
            let Ok(md) = std::fs::metadata(&path) else {
                res.missing += 1;
                continue;
            };
            res.checked += 1;
            budget = budget.saturating_sub(md.len());
            match fsutil::hash_file(&path) {
                // An encrypted group that's locked: checked another time.
                Err(e) if crate::crypto::is_locked(&e) => res.checked -= 1,
                Ok(h) if h == hash => {}
                // Turned in CloudForm.
                Ok(h) if app2
                    .state
                    .read_blocking(|c| crate::edit::same_photo(c, &hash, &h))
                    .unwrap_or(false) => res.edited += 1,
                Ok(_) if fsutil::mtime_ms(&md) > received => res.edited += 1,
                Ok(_) => res.damaged.push(format!("{}\\{}", lib.name, rel.replace('/', "\\"))),
                Err(e) => res.damaged.push(format!("{}\\{} (can't be read: {e})", lib.name, rel.replace('/', "\\"))),
            }
        }
        Ok(res)
    })
    .await
    .context("self-check task")??;
    let json = serde_json::to_string(&r)?;
    app.state
        .write(move |c| crate::app::kv_set(c, "last_selfcheck", &json))
        .await?;
    if r.damaged.is_empty() {
        tracing::info!(
            "self-check: {} file(s) re-read, all match ({} edited, {} moved or deleted)",
            r.checked,
            r.edited,
            r.missing
        );
    } else {
        let mut names = r
            .damaged
            .iter()
            .take(5)
            .cloned()
            .collect::<Vec<_>>()
            .join(", ");
        if r.damaged.len() > 5 {
            names.push_str(&format!(" and {} more", r.damaged.len() - 5));
        }
        // Not resolved by a later clean run (that samples other files); dismissed by hand.
        app.raise_alert(
            "selfcheck",
            None,
            Level::Error,
            "Backed-up files changed on disk",
            &format!("These backed-up files no longer match what the phone sent, though nobody edited them: {names}. Restore them from your other backup and check the drive's health."),
        )
        .await;
    }
    Ok(r)
}

/// Removes temp files of uploads abandoned for a week.
pub async fn gc(app: &Arc<App>) -> anyhow::Result<()> {
    let cutoff = now_ms() - 7 * 24 * 3600 * 1000;
    let stale: Vec<(String, i64, String)> = app
        .state
        .read(move |c| {
            let mut st = c.prepare("SELECT id, library_id, tmp_name FROM uploads WHERE committed_at IS NULL AND updated_at < ?1")?;
            let rows = st.query_map([cutoff], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?;
            Ok(rows.collect::<Result<Vec<_>, _>>()?)
        })
        .await?;
    let libs = app.state.read(library::all).await?;
    for (id, lib_id, tmp) in &stale {
        if let Some(lib) = libs.iter().find(|l| l.id == *lib_id)
            && lib.online()
        {
            let _ = std::fs::remove_file(tmp_path(lib, tmp));
        }
        take_hasher(id);
    }
    let old_done = now_ms() - 30 * 24 * 3600 * 1000;
    app.state
        .write(move |c| {
            c.execute(
                "DELETE FROM uploads WHERE committed_at IS NULL AND updated_at < ?1",
                [cutoff],
            )?;
            c.execute(
                "DELETE FROM uploads WHERE committed_at IS NOT NULL AND committed_at < ?1",
                [old_done],
            )?;
            Ok(())
        })
        .await?;
    Ok(())
}

// ---------------------------------------------------------------------------
// Dates of photos backed up before the PC kept files' own dates
// ---------------------------------------------------------------------------

/// A backed-up file whose modified time is still when it arrived (so it's the copy the upload
/// wrote, untouched since) and differs from the phone's date for it.
fn arrival_time(mtime: i64, created_at: i64, committed_at: i64, phone: i64) -> bool {
    const SLACK: i64 = 5 * 60_000;
    (created_at - SLACK..=committed_at + SLACK).contains(&mtime) && (mtime - phone).abs() > 2_000
}

/// Before December 2026 a backed-up file got the time it arrived as its modified time, so a photo
/// with no date of its own (no camera date, none in its name) showed on the day it was backed up.
/// The phone's date stays in the upload's record for 30 days: such a photo gets it back, if it's
/// still the copy the upload wrote. Runs at each start; a photo it has fixed no longer matches.
pub async fn restore_dates(app: &Arc<App>) -> anyhow::Result<usize> {
    type Row = (i64, String, i64, i64, i64, i64);
    let rows: Vec<Row> = app
        .state
        .read(|c| {
            // The ledger follows moves CloudForm makes (albums), so it knows where the photo is now.
            let mut st = c.prepare(
                "SELECT COALESCE(l.library_id, u.library_id), COALESCE(l.rel_path, u.result_path), u.size, u.modified_at,
                        u.created_at, u.committed_at
                 FROM uploads u LEFT JOIN ledger l ON l.device_id = u.device_id AND l.hash = u.hash
                 WHERE u.kind = 'backup' AND u.result_status = 'committed' AND u.committed_at IS NOT NULL
                   AND u.result_path IS NOT NULL AND u.modified_at > 0",
            )?;
            let rows = st.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?)))?;
            Ok(rows.collect::<Result<Vec<_>, _>>()?)
        })
        .await?;
    if rows.is_empty() {
        return Ok(0);
    }
    // Only photos the timeline dates from their file: those it shows on the wrong day.
    let undated: std::collections::HashSet<(i64, String)> = app
        .cache
        .read(|c| {
            let mut st =
                c.prepare("SELECT library_id, path FROM items WHERE date_source = 'file'")?;
            let rows = st.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?;
            Ok(rows.collect::<Result<_, _>>()?)
        })
        .await?;
    let libs = app.state.read(library::all).await?;
    let now = now_ms();
    let todo: Vec<(i64, String, PathBuf, u64, Row)> = rows
        .into_iter()
        .filter_map(|row| {
            let (lib_id, rel, size, phone) = (row.0, row.1.clone(), row.2, row.3);
            if phone > now || !undated.contains(&(lib_id, rel.clone())) {
                return None;
            }
            let lib = libs.iter().find(|l| l.id == lib_id && l.online())?;
            let path = safe_join(&lib.path, &rel).ok()?;
            Some((lib_id, rel, path, size as u64, row))
        })
        .collect();
    if todo.is_empty() {
        return Ok(0);
    }
    let fixed = tokio::task::spawn_blocking(move || {
        todo.into_iter()
            .filter_map(
                |(lib_id, rel, path, size, (_, _, _, phone, created, committed))| {
                    let md = std::fs::metadata(&path).ok()?;
                    if !arrival_time(fsutil::mtime_ms(&md), created, committed, phone)
                        || crate::crypto::plain_len(&path).ok()? != size
                    {
                        return None;
                    }
                    match fsutil::set_mtime_ms(&path, phone) {
                        Ok(()) => Some((lib_id, rel)),
                        Err(e) => {
                            tracing::warn!(
                                "couldn't give {} its own date back: {e}",
                                path.display()
                            );
                            None
                        }
                    }
                },
            )
            .collect::<Vec<_>>()
    })
    .await?;
    for (lib_id, rel) in &fixed {
        crate::scanner::index_new(app, *lib_id, rel, None);
    }
    if !fixed.is_empty() {
        tracing::info!(
            "gave {} backed-up photo(s) with no date of their own the phone's date back",
            fixed.len()
        );
    }
    Ok(fixed.len())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_files_own_date_is_kept_when_believable() {
        assert_eq!(kept_mtime(Some(1_560_000_000_000)), Some(1_560_000_000_000));
        assert_eq!(kept_mtime(None), None);
        assert_eq!(kept_mtime(Some(0)), None);
        assert_eq!(kept_mtime(Some(-5)), None);
        assert_eq!(
            kept_mtime(Some(now_ms() + 3_600_000)),
            None,
            "not from the future"
        );
    }

    #[test]
    fn only_a_copy_still_dated_when_it_arrived_gets_its_date_back() {
        let (created, committed, phone) = (1_000_000_000_000, 1_000_000_060_000, 900_000_000_000);
        assert!(
            arrival_time(committed - 1_000, created, committed, phone),
            "written by the upload"
        );
        assert!(
            arrival_time(committed + 4 * 60_000, created, committed, phone),
            "a little after, still the upload's"
        );
        assert!(
            !arrival_time(committed + 3_600_000, created, committed, phone),
            "edited on the PC since"
        );
        assert!(
            !arrival_time(created - 3_600_000, created, committed, phone),
            "older than the upload"
        );
        assert!(
            !arrival_time(committed, created, committed, committed + 1_000),
            "already the phone's date"
        );
    }

    #[test]
    fn templates_expand_and_sanitize() {
        let t = Local
            .with_ymd_and_hms(2026, 12, 31, 23, 30, 0)
            .unwrap()
            .timestamp_millis();
        let tz = local_offset(t);
        assert_eq!(expand_template("{year}", t, tz, "Pixel", None), "2026");
        assert_eq!(
            expand_template("{year}/{month}", t, tz, "Pixel", None),
            "2026/12"
        );
        assert_eq!(
            expand_template(
                "{device}/{source}",
                t,
                tz,
                "Sam's: phone",
                Some("DCIM/Camera")
            ),
            "Sam's_ phone/Camera"
        );
        assert_eq!(expand_template("", t, tz, "x", None), "2026");
    }

    #[test]
    fn new_years_eve_photo_stays_in_old_year() {
        // EXIF says Dec 31 local; uploaded on Jan 1.
        let exif = Local
            .with_ymd_and_hms(2026, 12, 31, 23, 59, 0)
            .unwrap()
            .timestamp_millis();
        let meta = cf_media::MediaMeta {
            kind: cf_media::Kind::Image,
            width: 1,
            height: 1,
            taken_at: Some(exif),
            tz_offset_min: Some(local_offset(exif)),
            date_source: "exif".into(),
            camera: None,
            lat: None,
            lon: None,
            duration_ms: None,
            mime: "image/jpeg".into(),
        };
        let jan1 = Local
            .with_ymd_and_hms(2027, 1, 1, 0, 5, 0)
            .unwrap()
            .timestamp_millis();
        let (t, tz) = pick_date(Some(&meta), "IMG_9.jpg", Some(jan1), Some(jan1));
        assert_eq!(expand_template("{year}", t, tz, "p", None), "2026");
        // No EXIF: the file name wins over the phone's date.
        let (t, tz) = pick_date(None, "IMG_20251231_235900.jpg", Some(jan1), None);
        assert_eq!(expand_template("{year}", t, tz, "p", None), "2025");
        // Nothing else: the phone's date.
        let (t, tz) = pick_date(None, "photo.jpg", Some(jan1), None);
        assert_eq!(expand_template("{year}", t, tz, "p", None), "2027");
    }
}

#[cfg(test)]
pub(crate) mod props {
    use super::*;
    use crate::net;
    use proptest::prelude::*;
    use std::time::Duration;

    proptest! {
        /// Folder templates always expand to a safe path inside the library (or are refused).
        #[test]
        fn templates_stay_inside(
            template in r"[{}a-z/\\.: ]{0,30}|\{year\}/\{device\}/\{source\}",
            device in r"\PC{0,20}",
            source in prop::option::of(r"[A-Za-z0-9/\\.: ]{0,20}"),
            t in 0i64..4_102_444_800_000,
        ) {
            let rel = expand_template(&template, t, 0, &device, source.as_deref());
            prop_assert!(!rel.is_empty());
            let root = Path::new("D:/Media");
            let first = rel.split('/').next().unwrap_or("");
            prop_assert!(
                safe_join(root, &rel).is_ok() || first.eq_ignore_ascii_case(crate::library::INTERNAL),
                "{:?} -> {:?}", template, rel
            );
        }
    }

    /// What one simulated phone does after sending a chunk.
    #[derive(Debug, Clone, Copy)]
    enum Then {
        Next,
        /// The reply got lost: the same chunk goes again.
        Resend,
        /// The app was killed: it starts the upload over and must resume where the server is.
        Restart,
        /// A confused client sends an offset beyond what the server holds.
        Skip,
    }

    /// A server with one library and one phone, for tests elsewhere too.
    pub(crate) struct Env {
        pub(crate) dir: tempfile::TempDir,
        pub(crate) app: Arc<App>,
        pub(crate) caller: Caller,
        pub(crate) lib: Library,
    }

    pub(crate) async fn env() -> Env {
        let dir = tempfile::tempdir().unwrap();
        let app = App::open(crate::app::AppConfig {
            data_dir: dir.path().join("data"),
            cache_dir: None,
            install_dir: None,
            supervised: false,
            listen: "127.0.0.1:0".parse().unwrap(),
            // No media worker: probes fail softly and dates come from file names.
            worker_program: dir.path().join("no-worker.exe"),
        })
        .await
        .unwrap();
        let mut s = app.settings();
        s.backup.free_space_floor_gb = 0;
        app.save_settings(s).await.unwrap();
        let root = dir.path().join("lib");
        std::fs::create_dir_all(&root).unwrap();
        let lib = Library {
            id: 0,
            name: "Lib".into(),
            path: root,
            writable: true,
            marker_id: random_hex(12),
            kind: library::Kind::Photos,
        };
        lib.write_marker(&app.server_id).unwrap();
        let l2 = lib.clone();
        let (lib_id, user_id, device_id) = app
            .state
            .write(move |c| {
                c.execute(
                    "INSERT INTO users(username, display_name, password_hash, is_admin, created_at) VALUES ('t', 'T', 'x', 1, 0)",
                    [],
                )?;
                let user = c.last_insert_rowid();
                c.execute(
                    "INSERT INTO libraries(name, path, writable, marker_id, created_at) VALUES (?1, ?2, 1, ?3, 0)",
                    params![l2.name, l2.path.display().to_string(), l2.marker_id],
                )?;
                let lib = c.last_insert_rowid();
                c.execute(
                    "INSERT INTO devices(user_id, name, platform, token_hash, dest_library_id, created_at) VALUES (?1, 'Phone', 'test', 'h', ?2, 0)",
                    params![user, lib],
                )?;
                Ok((lib, user, c.last_insert_rowid()))
            })
            .await
            .unwrap();
        let user = app
            .state
            .read(move |c| crate::auth::load_user(c, user_id))
            .await
            .unwrap()
            .unwrap();
        let caller = Caller {
            user,
            device_id: Some(device_id),
            session_id: None,
            client: net::Client {
                ip: [127, 0, 0, 1].into(),
                home: true,
                https: false,
            },
            libs: vec![lib_id],
            trueform: false,
        };
        Env {
            dir,
            app,
            caller,
            lib: Library { id: lib_id, ..lib },
        }
    }

    fn rt() -> &'static tokio::runtime::Runtime {
        static RT: std::sync::OnceLock<tokio::runtime::Runtime> = std::sync::OnceLock::new();
        RT.get_or_init(|| tokio::runtime::Runtime::new().unwrap())
    }

    /// Sends `data` the way a phone with flaky connectivity might, then commits.
    async fn upload(e: &Env, data: &[u8], plan: &[(usize, Then)]) -> ApiResult<String> {
        let (app, caller) = (&e.app, &e.caller);
        let start = UploadStart {
            hash: blake3::hash(data).to_hex().to_string(),
            size: data.len() as u64,
            name: "IMG_20260101_120000.jpg".into(),
            taken_at: None,
            modified_at: None,
            mime: Some("image/jpeg".into()),
            local_id: "1".into(),
            source_dir: None,
        };
        let mut st = start_backup(app, caller, start.clone()).await?;
        let mut steps = plan.iter().cycle();
        let size = data.len() as u64;
        while st.offset < size {
            let &(len, then) = steps.next().unwrap();
            let off = st.offset;
            let end = (off + len as u64).min(size);
            let body = bytes::Bytes::copy_from_slice(&data[off as usize..end as usize]);
            st = chunk(app, caller, &st.upload_id, "backup", off, body.clone()).await?;
            assert_eq!(st.offset, end, "server must hold exactly what was sent");
            match then {
                Then::Next => {}
                Then::Resend => {
                    let again = chunk(app, caller, &st.upload_id, "backup", off, body).await?;
                    assert_eq!(again.offset, end);
                }
                Then::Restart => {
                    let resumed = start_backup(app, caller, start.clone()).await?;
                    assert_eq!(resumed.upload_id, st.upload_id);
                    assert_eq!(resumed.offset, end, "resume from the server's offset");
                }
                Then::Skip => {
                    let one = bytes::Bytes::from_static(b"x");
                    match chunk(app, caller, &st.upload_id, "backup", end + 1, one).await {
                        Err(e) => {
                            assert_eq!(e.code, codes::OFFSET_MISMATCH);
                            let told = e.detail.as_ref().and_then(|d| d["offset"].as_u64());
                            assert_eq!(told, Some(end));
                        }
                        Ok(_) => panic!("a gap must be refused"),
                    }
                }
            }
        }
        Ok(commit_backup(app, caller, &st.upload_id).await?.rel_path)
    }

    /// The phone loses its connection just as its video lands in the library: the PC knows it has
    /// it all the same, and the phone hears so when it asks again (it used to hear that the upload
    /// wasn't finished).
    #[test]
    fn a_commit_goes_on_without_the_phone() {
        rt().block_on(async {
            let e = env().await;
            let (app, caller) = (&e.app, &e.caller);
            let data = vec![7u8; 300_000];
            let start = UploadStart {
                hash: blake3::hash(&data).to_hex().to_string(),
                size: data.len() as u64,
                name: "VID_20260101_120000.mp4".into(),
                taken_at: None,
                modified_at: None,
                mime: None,
                local_id: "1".into(),
                source_dir: None,
            };
            let st = start_backup(app, caller, start.clone()).await.unwrap();
            chunk(app, caller, &st.upload_id, "backup", 0, data.into())
                .await
                .unwrap();
            let commit = || {
                let (app, caller, id) = (app.clone(), caller.clone(), st.upload_id.clone());
                async move {
                    to_the_end(&id.clone(), async move {
                        commit_backup(&app, &caller, &id).await
                    })
                    .await
                }
            };
            let landed = e.lib.path.join("2026/VID_20260101_120000.mp4");
            {
                let mut asked = std::pin::pin!(commit());
                while !landed.exists() {
                    let _ = tokio::time::timeout(Duration::from_millis(1), asked.as_mut()).await;
                }
            }
            let r = commit().await.unwrap();
            assert_eq!(r.rel_path, "2026/VID_20260101_120000.mp4");
            assert_eq!(r.status, CommitStatus::Committed);
            let again = start_backup(app, caller, start.clone()).await.unwrap();
            assert_eq!(again.offset, start.size, "nothing left to send");
            assert!(
                !PUTTING_AWAY
                    .lock()
                    .unwrap()
                    .as_ref()
                    .is_some_and(|all| all.contains_key(&st.upload_id)),
                "its turn is given up"
            );
        });
    }

    proptest! {
        #![proptest_config(ProptestConfig { cases: 24, ..ProptestConfig::default() })]

        /// However the chunks arrive (resent, interrupted, with gaps refused), the committed file
        /// is byte-for-byte what the phone has, and sending it again writes nothing new.
        #[test]
        fn uploads_commit_exactly_what_was_sent(
            data in prop::collection::vec(any::<u8>(), 1..200_000),
            plan in prop::collection::vec(
                (1usize..70_000, prop_oneof![
                    4 => Just(Then::Next),
                    1 => Just(Then::Resend),
                    1 => Just(Then::Restart),
                    1 => Just(Then::Skip),
                ]),
                1..8,
            ),
        ) {
            rt().block_on(async {
                let e = env().await;
                let rel = upload(&e, &data, &plan).await.map_err(|x| TestCaseError::fail(x.message))?;
                let on_disk = std::fs::read(e.lib.path.join(&rel)).unwrap();
                prop_assert!(on_disk == data, "committed file differs ({} vs {} bytes)", on_disk.len(), data.len());
                prop_assert!(rel.starts_with("2026/"), "{}", rel);
                let again = upload(&e, &data, &[(1 << 20, Then::Next)]).await.map_err(|x| TestCaseError::fail(x.message))?;
                prop_assert_eq!(again, rel);
                let files = std::fs::read_dir(e.lib.path.join("2026")).unwrap().count();
                prop_assert_eq!(files, 1);
                Ok(())
            })?;
        }
    }
}
