//! Albums: curated (files stay put) and folder albums (real subfolders of a year folder).

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use anyhow::Context;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::routing::{get, post};
use axum::{Json, Router};
use cf_proto::*;
use chrono::Datelike;
use rusqlite::{OptionalExtension, params};

use crate::app::App;
use crate::auth::{Caller, Web};
use crate::cache;
use crate::db::now_ms;
use crate::error::{ApiResult, AppError};
use crate::library::{self, Library, free_name, sanitize_name};
use crate::{fsutil, scanner};

type S = State<Arc<App>>;

pub fn routes() -> Router<Arc<App>> {
    Router::new()
        .route("/albums", get(list).post(create))
        .route("/albums/folders", post(link_folder))
        .route("/albums/{id}", get(detail).patch(patch).delete(remove))
        .route("/albums/{id}/items", post(change_items))
        .route("/albums/{id}/convert", post(convert))
}

enum Id {
    Curated(i64),
    Folder(i64, String),
}

fn parse_id(s: &str) -> ApiResult<Id> {
    if let Some(n) = s.strip_prefix('c') {
        return n
            .parse()
            .map(Id::Curated)
            .map_err(|_| AppError::not_found("No such album."));
    }
    if let Some(rest) = s.strip_prefix('f')
        && let Some((lib, dir)) = rest.split_once(':')
        && let Ok(l) = lib.parse()
    {
        return Ok(Id::Folder(l, library::norm_rel(dir)));
    }
    Err(AppError::not_found("No such album."))
}

fn is_year(s: &str) -> Option<i32> {
    (s.len() == 4 && s.chars().all(|c| c.is_ascii_digit()))
        .then(|| s.parse().ok())
        .flatten()
        .filter(|y| (1900..=2200).contains(y))
}

/// Album root for a folder path: `<...>/<year>/<name>` → (root, year, name).
fn album_root(dir: &str) -> Option<(String, i32, String)> {
    let segs: Vec<&str> = dir.split('/').filter(|s| !s.is_empty()).collect();
    for k in (0..segs.len().saturating_sub(1)).rev() {
        if let Some(y) = is_year(segs[k]) {
            return Some((segs[..=k + 1].join("/"), y, segs[k + 1].to_string()));
        }
    }
    None
}

/// The folder album an item belongs to, if any.
pub fn folder_album_id(library_id: i64, path: &str) -> Option<String> {
    let dir = path.rsplit_once('/').map(|(d, _)| d).unwrap_or("");
    album_root(dir).map(|(root, _, _)| format!("f{library_id}:{root}"))
}

fn display_name(name: &str, year: i32) -> String {
    if name.contains(&year.to_string()) {
        name.to_string()
    } else {
        format!("{name} {year}")
    }
}

async fn folder_albums(app: &Arc<App>, caller: &Caller) -> ApiResult<Vec<AlbumSummary>> {
    let libs = caller.lib_sql();
    let writable: Vec<i64> = app
        .state
        .read(|c| {
            Ok(library::all(c)?
                .into_iter()
                .filter(|l| l.writable)
                .map(|l| l.id)
                .collect())
        })
        .await?;
    let rows: Vec<(i64, String, u64, i64, i64, String, u32)> = app
        .cache
        .read(move |c| {
            let mut st = c.prepare(&format!(
                "SELECT library_id, dir, COUNT(*), MIN(taken_at), MAX(taken_at), uid, thumb_v FROM items
                 WHERE library_id IN ({libs}) AND dir LIKE '%/%' GROUP BY library_id, dir"
            ))?;
            let rows = st.query_map([], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get::<_, i64>(2)? as u64, r.get(3)?, r.get(4)?, r.get(5)?, r.get::<_, i64>(6)? as u32))
            })?;
            Ok(rows.collect::<Result<Vec<_>, _>>()?)
        })
        .await?;
    let mut by_root: HashMap<(i64, String), AlbumSummary> = HashMap::new();
    for (lib, dir, n, start, end, cover, v) in rows {
        let Some((root, year, name)) = album_root(&dir) else {
            continue;
        };
        let e = by_root
            .entry((lib, root.clone()))
            .or_insert_with(|| AlbumSummary {
                id: format!("f{lib}:{root}"),
                kind: AlbumKind::Folder,
                name: display_name(&name, year),
                count: 0,
                cover: None,
                cover_thumb_v: None,
                start: None,
                end: None,
                library_id: Some(lib),
                dir: Some(root.clone()),
                owner: None,
                editable: writable.contains(&lib),
                removable: writable.contains(&lib),
                linked: false,
            });
        e.count += n;
        e.start = Some(e.start.map_or(start, |s| s.min(start)));
        if e.end.is_none_or(|x| end > x) {
            e.end = Some(end);
            e.cover = Some(cover);
            e.cover_thumb_v = Some(v);
        }
    }
    let mut out: Vec<AlbumSummary> = by_root.into_values().collect();
    for (lib, dir) in linked(app).await? {
        if !caller.can_see(lib) {
            continue;
        }
        let key = format!("f{lib}:{dir}");
        if let Some(a) = out.iter_mut().find(|a| a.id == key) {
            a.linked = true;
        } else if let Some(st) = folder_stats(app, lib, &dir).await? {
            out.push(as_is(lib, &dir, st, true));
        }
    }
    Ok(out)
}

/// Folders shown in Albums as they are.
async fn linked(app: &Arc<App>) -> ApiResult<Vec<(i64, String)>> {
    Ok(app
        .state
        .read(|c| {
            let mut st = c.prepare("SELECT library_id, dir FROM linked_folders")?;
            let rows = st.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?;
            Ok(rows.collect::<Result<Vec<_>, _>>()?)
        })
        .await?)
}

/// Count, dates and cover of everything at or below `dir`; None when there's nothing.
type Stats = (u64, i64, i64, String, u32);
async fn folder_stats(app: &Arc<App>, lib: i64, dir: &str) -> ApiResult<Option<Stats>> {
    let dir = dir.to_string();
    Ok(app
        .cache
        .read(move |c| {
            let under = format!("library_id = ?1 AND {}", cache::at_or_below("dir", "?2"));
            let (n, start, end): (i64, Option<i64>, Option<i64>) = c.query_row(
                &format!("SELECT COUNT(*), MIN(taken_at), MAX(taken_at) FROM items WHERE {under}"),
                params![lib, dir],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )?;
            if n == 0 {
                return Ok(None);
            }
            let (cover, v): (String, i64) = c.query_row(
                &format!(
                    "SELECT uid, thumb_v FROM items WHERE {under} ORDER BY taken_at DESC LIMIT 1"
                ),
                params![lib, dir],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )?;
            Ok(Some((
                n as u64,
                start.unwrap_or(0),
                end.unwrap_or(0),
                cover,
                v as u32,
            )))
        })
        .await?)
}

/// A folder shown as it is: a linked one, or a sub-album inside an album. Never changed from here.
fn as_is(lib: i64, dir: &str, (count, start, end, cover, v): Stats, linked: bool) -> AlbumSummary {
    AlbumSummary {
        id: format!("f{lib}:{dir}"),
        kind: AlbumKind::Folder,
        name: dir.rsplit('/').next().unwrap_or(dir).to_string(),
        count,
        cover: Some(cover),
        cover_thumb_v: Some(v),
        start: Some(start),
        end: Some(end),
        library_id: Some(lib),
        dir: Some(dir.to_string()),
        owner: None,
        editable: false,
        removable: false,
        linked,
    }
}

/// The subfolders of `dir` that hold photos (directly or deeper), as sub-albums, by name.
async fn subalbums(app: &Arc<App>, lib: i64, dir: &str) -> ApiResult<Vec<AlbumSummary>> {
    let d = dir.to_string();
    let below: Vec<String> = app
        .cache
        .read(move |c| {
            let mut st = c.prepare(
                "SELECT DISTINCT substr(dir, length(?2) + 2) FROM items
                 WHERE library_id = ?1 AND dir > ?2 || '/' AND dir < ?2 || '0'",
            )?;
            let rows = st.query_map(params![lib, d], |r| r.get::<_, String>(0))?;
            Ok(rows.collect::<Result<Vec<_>, _>>()?)
        })
        .await?;
    let mut names: Vec<String> = below
        .iter()
        .filter_map(|rest| rest.split('/').next().filter(|s| !s.is_empty()))
        .map(str::to_string)
        .collect();
    names.sort_by_key(|n| n.to_lowercase());
    names.dedup();
    let mut out = vec![];
    for n in names {
        let sub = format!("{dir}/{n}");
        if let Some(st) = folder_stats(app, lib, &sub).await? {
            out.push(as_is(lib, &sub, st, false));
        }
    }
    Ok(out)
}

/// `POST /albums/folders`: shows a folder in Albums as it is.
async fn link_folder(
    State(app): S,
    caller: Caller,
    Json(r): Json<FolderLink>,
) -> ApiResult<Json<AlbumSummary>> {
    caller.check_lib(r.library_id)?;
    let dir = library::norm_rel(&r.dir);
    if dir.is_empty() {
        return Err(AppError::bad("Pick a folder inside the library."));
    }
    let lib_id = r.library_id;
    let lib = app
        .state
        .read(move |c| library::load(c, lib_id))
        .await?
        .ok_or_else(|| AppError::not_found("No such library."))?;
    if lib.online() && !library::safe_join(&lib.path, &dir)?.is_dir() {
        return Err(AppError::not_found("That folder doesn't exist."));
    }
    if folder_stats(&app, lib_id, &dir).await?.is_none() {
        return Err(AppError::bad("That folder has no photos or videos yet."));
    }
    let (d2, uid) = (dir.clone(), caller.user.id);
    app.state
        .write(move |c| {
            c.execute(
                "INSERT OR IGNORE INTO linked_folders(library_id, dir, added_by, created_at) VALUES (?1, ?2, ?3, ?4)",
                params![lib_id, d2, uid, now_ms()],
            )?;
            Ok(())
        })
        .await?;
    app.audit(
        Some(caller.user.id),
        caller.client.ip,
        "album_linked",
        format!("{}: {dir}", lib.name),
    )
    .await;
    Ok(Json(
        summary(&app, &caller, &format!("f{lib_id}:{dir}")).await?,
    ))
}

/// Folders shown as they are (linked ones and sub-albums) never move: no rename, no adding or
/// taking out, no turning into another kind, no dissolving.
fn changeable(a: &AlbumSummary) -> ApiResult<()> {
    if a.kind == AlbumKind::Curated && !a.editable {
        return Err(AppError::forbidden(
            "This album is someone else's: only they (or an admin) can change it.",
        ));
    }
    if a.kind == AlbumKind::Folder && (a.linked || !a.editable) {
        return Err(AppError::bad(
            "This album shows a folder as it is, so it can't be changed here. Change the folder itself in Files.",
        ));
    }
    Ok(())
}

async fn curated(
    app: &Arc<App>,
    caller: &Caller,
    only: Option<i64>,
) -> ApiResult<Vec<AlbumSummary>> {
    let (uid, admin) = (caller.user.id, caller.user.is_admin);
    let libs = caller.lib_sql();
    type Row = (i64, String, Option<String>, String, i64, bool);
    let rows: Vec<Row> = app
        .state
        .read(move |c| {
            // Others' albums: an admin's to manage, or shared by their owner.
            let mut st = c.prepare(
                "SELECT a.id, a.name, a.cover_uid, u.display_name, a.owner_id, u.share_albums = 1 AND u.share_albums_edit = 1
                 FROM albums a JOIN users u ON u.id = a.owner_id
                 WHERE (a.owner_id = ?1 OR ?2 OR u.share_albums = 1) AND (?3 IS NULL OR a.id = ?3)
                 ORDER BY a.updated_at DESC",
            )?;
            let rows = st.query_map(params![uid, admin, only], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?))
            })?;
            Ok(rows.collect::<Result<Vec<_>, _>>()?)
        })
        .await?;
    let mut out = vec![];
    for (id, name, cover_uid, owner, owner_id, others_edit) in rows {
        let libs = libs.clone();
        let stats: (u64, Option<i64>, Option<i64>, Option<String>, Option<u32>) = app
            .cache
            .read(move |c| {
                let (n, s, e): (i64, Option<i64>, Option<i64>) = c.query_row(
                    &format!(
                        "SELECT COUNT(*), MIN(i.taken_at), MAX(i.taken_at) FROM st.album_items ai JOIN items i ON i.uid = ai.uid
                         WHERE ai.album_id = ?1 AND i.library_id IN ({libs})"
                    ),
                    [id],
                    |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
                )?;
                // The cover too only from what the caller sees.
                let cover: Option<(String, i64)> = match cover_uid {
                    Some(cu) => c
                        .query_row(
                            &format!("SELECT uid, thumb_v FROM items WHERE uid = ?1 AND library_id IN ({libs})"),
                            [cu],
                            |r| Ok((r.get(0)?, r.get(1)?)),
                        )
                        .optional()?,
                    None => None,
                };
                let cover = match cover {
                    Some(x) => Some(x),
                    None => c
                        .query_row(
                            &format!(
                                "SELECT i.uid, i.thumb_v FROM st.album_items ai JOIN items i ON i.uid = ai.uid
                                 WHERE ai.album_id = ?1 AND i.library_id IN ({libs}) ORDER BY i.taken_at DESC LIMIT 1"
                            ),
                            [id],
                            |r| Ok((r.get(0)?, r.get(1)?)),
                        )
                        .optional()?,
                };
                Ok((n as u64, s, e, cover.as_ref().map(|c| c.0.clone()), cover.map(|c| c.1 as u32)))
            })
            .await?;
        // Admins see others' albums, and everyone sees the albums of accounts that share theirs,
        // but not ones made only of photos they can't see (another group's): only what they see.
        if owner_id != uid && stats.0 == 0 {
            continue;
        }
        out.push(AlbumSummary {
            id: format!("c{id}"),
            kind: AlbumKind::Curated,
            name,
            count: stats.0,
            cover: stats.3,
            cover_thumb_v: stats.4,
            start: stats.1,
            end: stats.2,
            library_id: None,
            dir: None,
            owner: Some(owner),
            // Someone else's shared album: changed only if its owner lets others change theirs,
            // and never deleted by them.
            editable: owner_id == uid || admin || others_edit,
            removable: owner_id == uid || admin,
            linked: false,
        });
    }
    Ok(out)
}

async fn list(State(app): S, caller: Caller) -> ApiResult<Json<Vec<AlbumSummary>>> {
    let mut all = curated(&app, &caller, None).await?;
    all.extend(folder_albums(&app, &caller).await?);
    all.sort_by_key(|a| std::cmp::Reverse(a.end));
    Ok(Json(all))
}

async fn summary(app: &Arc<App>, caller: &Caller, id: &str) -> ApiResult<AlbumSummary> {
    match parse_id(id)? {
        Id::Curated(n) => curated(app, caller, Some(n))
            .await?
            .pop()
            .ok_or_else(|| AppError::not_found("No such album.")),
        Id::Folder(lib, dir) => {
            caller.check_lib(lib)?;
            let key = format!("f{lib}:{dir}");
            if let Some(a) = folder_albums(app, caller)
                .await?
                .into_iter()
                .find(|a| a.id == key)
            {
                return Ok(a);
            }
            // A sub-album: a folder inside an album, shown as it is.
            folder_stats(app, lib, &dir)
                .await?
                .map(|st| as_is(lib, &dir, st, false))
                .ok_or_else(|| AppError::not_found("That album is empty or gone."))
        }
    }
}

pub async fn album_items(app: &Arc<App>, caller: &Caller, id: &str) -> ApiResult<Vec<ItemSummary>> {
    let (uid, libs) = (caller.user.id, caller.lib_sql());
    match parse_id(id)? {
        Id::Curated(n) => {
            summary(app, caller, id).await?;
            Ok(app
                .cache
                .read(move |c| {
                    cache::query(
                        c,
                        uid,
                        &format!("i.uid IN (SELECT uid FROM st.album_items WHERE album_id = ?2) AND i.library_id IN ({libs})"),
                        &[&n],
                        "ORDER BY i.taken_at DESC",
                    )
                })
                .await?)
        }
        Id::Folder(lib, dir) => {
            caller.check_lib(lib)?;
            Ok(app
                .cache
                .read(move |c| {
                    cache::query(
                        c,
                        uid,
                        &format!(
                            "i.library_id = ?2 AND {}",
                            cache::at_or_below("i.dir", "?3")
                        ),
                        &[&lib, &dir],
                        "ORDER BY i.taken_at DESC",
                    )
                })
                .await?)
        }
    }
}

async fn detail(
    State(app): S,
    caller: Caller,
    Path(id): Path<String>,
) -> ApiResult<Json<AlbumDetail>> {
    let album = summary(&app, &caller, &id).await?;
    let subalbums = match parse_id(&id)? {
        Id::Folder(lib, dir) => subalbums(&app, lib, &dir).await?,
        Id::Curated(_) => vec![],
    };
    // With sub-albums, the grid shows what's in this folder itself; each sub-album holds the rest.
    let items = match parse_id(&id)? {
        Id::Folder(lib, dir) if !subalbums.is_empty() => {
            let uid = caller.user.id;
            app.cache
                .read(move |c| {
                    cache::query(
                        c,
                        uid,
                        "i.library_id = ?2 AND i.dir = ?3",
                        &[&lib, &dir],
                        "ORDER BY i.taken_at DESC",
                    )
                })
                .await?
        }
        _ => album_items(&app, &caller, &id).await?,
    };
    Ok(Json(AlbumDetail {
        album,
        items,
        subalbums,
    }))
}

/// Visible items for uids, each once, with their library.
pub(crate) async fn files_for(
    app: &Arc<App>,
    caller: &Caller,
    uids: &[Uid],
) -> ApiResult<Vec<cache::ItemFile>> {
    let mut seen = HashSet::new();
    let once = uids.iter().filter(|u| seen.insert(*u));
    let uids: Vec<Uid> = once.cloned().collect();
    let files: Vec<cache::ItemFile> = app
        .cache
        .read(move |c| {
            let mut out = vec![];
            for u in &uids {
                if let Some(f) = cache::item_file(c, u)? {
                    out.push(f);
                }
            }
            Ok(out)
        })
        .await?;
    Ok(files
        .into_iter()
        .filter(|f| caller.can_see(f.library_id))
        .collect())
}

async fn taken_at(app: &Arc<App>, uid: &str) -> ApiResult<(i64, i32)> {
    let u = uid.to_string();
    Ok(app
        .cache
        .read(move |c| {
            Ok(c.query_row(
                "SELECT taken_at, COALESCE(tz, 0) FROM items WHERE uid = ?1",
                [u],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )?)
        })
        .await?)
}

fn year_of(t: i64, tz: i32) -> i32 {
    chrono::DateTime::from_timestamp_millis(t + tz as i64 * 60_000)
        .map(|d| d.year())
        .unwrap_or(1970)
}

/// The year folder an item would normally live in.
fn year_folder_for(path: &str, year: i32) -> String {
    let dir = path.rsplit_once('/').map(|(d, _)| d).unwrap_or("");
    let segs: Vec<&str> = dir.split('/').filter(|s| !s.is_empty()).collect();
    for k in (0..segs.len()).rev() {
        if is_year(segs[k]).is_some() {
            let parent = segs[..k].join("/");
            let y = year.to_string();
            return if parent.is_empty() {
                y
            } else {
                format!("{parent}/{y}")
            };
        }
    }
    year.to_string()
}

/// Moves one item into `dest_dir` (same library), updating the gallery and the backup ledger.
async fn move_item(
    app: &Arc<App>,
    lib: &Library,
    f: &cache::ItemFile,
    dest_dir: &str,
) -> ApiResult<String> {
    let from = library::safe_join(&lib.path, &f.path)?;
    let to_dir = library::safe_join(&lib.path, dest_dir)?;
    let current_dir = f.path.rsplit_once('/').map(|(d, _)| d).unwrap_or("");
    if current_dir == dest_dir {
        return Ok(f.path.clone());
    }
    let name = f.name.clone();
    let to = tokio::task::spawn_blocking(move || -> anyhow::Result<std::path::PathBuf> {
        std::fs::create_dir_all(&to_dir)?;
        let target = free_name(&to_dir, &name, None);
        fsutil::rename_no_replace(&from, &target)?;
        Ok(target)
    })
    .await
    .map_err(|e| AppError::internal(e.to_string()))??;
    let new_rel = library::rel_of(&lib.path, &to).context("moved outside library")?;
    fix_paths(app, lib.id, &f.path, &new_rel).await?;
    crate::shares::fix_paths(app, lib.id, &f.path, &new_rel).await?;
    scanner::moved(app, lib, &f.path, &new_rel).await?;
    Ok(new_rel)
}

/// Keeps the ledger, hash cache and folders shown in Albums pointing at files after CloudForm moves
/// them. Every move calls this first. Nothing was at `to` before (moves never replace), so records
/// still kept there belong to a file that's gone: they go, so whoever added that file can't delete
/// this one.
pub async fn fix_paths(app: &Arc<App>, lib_id: i64, from: &str, to: &str) -> anyhow::Result<()> {
    if from == to {
        return Ok(());
    }
    let (f, t) = (from.to_string(), to.to_string());
    let moved = |table: &str, col: &str| {
        format!(
            "UPDATE {table} SET {col} = ?3 || substr({col}, length(?2) + 1) WHERE library_id = ?1 AND {}",
            cache::at_or_below(col, "?2")
        )
    };
    let (ledger, hashes) = (moved("ledger", "rel_path"), moved("hashes", "path"));
    let (f2, t2) = (f.clone(), t.clone());
    app.state
        .write(move |c| {
            crate::scanner::forget_owners(c, lib_id, &t2)?;
            c.execute(&ledger, params![lib_id, f2, t2])?;
            relink(c, lib_id, &f2, &t2)
        })
        .await?;
    app.cache
        .write(move |c| {
            // A hash kept for a file deleted from `to` would clash with the one moving there.
            c.execute(
                &format!(
                    "DELETE FROM hashes WHERE library_id = ?1 AND {}",
                    cache::at_or_below("path", "?2")
                ),
                params![lib_id, t],
            )?;
            c.execute(&hashes, params![lib_id, f, t])?;
            Ok(())
        })
        .await?;
    Ok(())
}

/// Folders shown in Albums ("Show in Albums") stay shown when they, or a folder they're in, get
/// another name or place. In the caller's transaction.
pub(crate) fn relink(
    c: &rusqlite::Connection,
    lib_id: i64,
    from: &str,
    to: &str,
) -> anyhow::Result<()> {
    c.execute(
        &format!(
            "UPDATE OR REPLACE linked_folders SET dir = ?3 || substr(dir, length(?2) + 1)
             WHERE library_id = ?1 AND {}",
            cache::at_or_below("dir", "?2")
        ),
        params![lib_id, from, to],
    )?;
    Ok(())
}

async fn writable_lib(app: &Arc<App>, id: i64) -> ApiResult<Library> {
    let lib = app
        .state
        .read(move |c| library::load(c, id))
        .await?
        .ok_or_else(|| AppError::not_found("No such library."))?;
    lib.check_writable(0, 0)?;
    Ok(lib)
}

/// Moves items into a new or existing folder album root. All items must be on one drive.
async fn move_into_folder(
    app: &Arc<App>,
    caller: &Caller,
    files: &[cache::ItemFile],
    name: Option<&str>,
    root: Option<(i64, String)>,
) -> ApiResult<String> {
    let Some(first) = files.first() else {
        return Err(AppError::bad("Pick some photos first."));
    };
    let lib_id = root.as_ref().map(|r| r.0).unwrap_or(first.library_id);
    if files.iter().any(|f| f.library_id != lib_id) {
        return Err(AppError::bad(
            "These photos are on different drives, so they can't move into one folder. Make a curated album instead.",
        ));
    }
    caller.check_lib(lib_id)?;
    let lib = writable_lib(app, lib_id).await?;
    let dir = match root {
        Some((_, d)) => d,
        None => {
            // The year folder of the earliest photo.
            let mut earliest = (i64::MAX, 0, first.path.clone());
            for f in files {
                let (t, tz) = taken_at(app, &f.uid).await?;
                if t < earliest.0 {
                    earliest = (t, tz, f.path.clone());
                }
            }
            let yf = year_folder_for(&earliest.2, year_of(earliest.0, earliest.1));
            let name = sanitize_name(name.unwrap_or("Album"));
            format!("{yf}/{name}")
        }
    };
    for f in files {
        move_item(app, &lib, f, &dir).await?;
    }
    app.scanner.wake();
    Ok(format!("f{lib_id}:{dir}"))
}

/// Lists photos in a curated album, in the caller's transaction. It can be the whole library, so the
/// statement is prepared once, not once per photo.
fn list_in(c: &rusqlite::Connection, album: i64, uids: &[Uid], now: i64) -> rusqlite::Result<()> {
    let mut st = c.prepare_cached(
        "INSERT OR IGNORE INTO album_items(album_id, uid, added_at) VALUES (?1, ?2, ?3)",
    )?;
    for u in uids {
        st.execute(params![album, u, now])?;
    }
    Ok(())
}

async fn create(
    State(app): S,
    caller: Caller,
    Json(req): Json<AlbumCreate>,
) -> ApiResult<Json<AlbumSummary>> {
    let name = req.name.trim().to_string();
    if name.is_empty() {
        return Err(AppError::bad("Give the album a name."));
    }
    if req.move_into_folder {
        let files = files_for(&app, &caller, &req.items).await?;
        let id = move_into_folder(&app, &caller, &files, Some(&name), None).await?;
        app.audit(
            Some(caller.user.id),
            caller.client.ip,
            "album_folder_created",
            name,
        )
        .await;
        return Ok(Json(summary(&app, &caller, &id).await?));
    }
    let uid = caller.user.id;
    let files = files_for(&app, &caller, &req.items).await?;
    let uids: Vec<String> = files.into_iter().map(|f| f.uid).collect();
    let n2 = name.clone();
    let id = app
        .state
        .write(move |c| {
            let now = now_ms();
            let tx = c.transaction()?;
            tx.execute("INSERT INTO albums(owner_id, name, created_at, updated_at) VALUES (?1, ?2, ?3, ?3)", params![uid, n2, now])?;
            let id = tx.last_insert_rowid();
            list_in(&tx, id, &uids, now)?;
            tx.commit()?;
            Ok(id)
        })
        .await?;
    Ok(Json(summary(&app, &caller, &format!("c{id}")).await?))
}

/// A phone changes only curated albums its own account made (an admin's phone too), so a lost phone
/// can't rearrange anyone else's, and, with `shared`, ones whose owner lets others change their
/// albums. Deleting stays the owner's. A curated album is only a list: its photos never move.
async fn own_curated(app: &Arc<App>, caller: &Caller, n: i64, shared: bool) -> ApiResult<()> {
    let row: Option<(i64, bool)> = app
        .state
        .read(move |c| {
            Ok(c.query_row(
                "SELECT a.owner_id, u.share_albums = 1 AND u.share_albums_edit = 1
                 FROM albums a JOIN users u ON u.id = a.owner_id WHERE a.id = ?1",
                [n],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?)
        })
        .await?;
    match row {
        Some((owner, _)) if owner == caller.user.id => Ok(()),
        Some((_, true)) if shared => Ok(()),
        _ => Err(AppError::forbidden(
            "From a phone you can change only albums you made, or ones their owner lets you change. Change this one in CloudForm in a browser.",
        )),
    }
}

/// Deleting an album, or turning it into the other kind: its owner's or an admin's, never someone
/// who may only edit it.
fn removable(a: &AlbumSummary) -> ApiResult<()> {
    if !a.removable {
        return Err(AppError::forbidden(
            "Only whoever made this album, or an admin, can delete it or change its kind.",
        ));
    }
    Ok(())
}

async fn patch(
    State(app): S,
    caller: Caller,
    Path(id): Path<String>,
    Json(p): Json<AlbumPatch>,
) -> ApiResult<Json<AlbumSummary>> {
    let current = summary(&app, &caller, &id).await?;
    changeable(&current)?;
    match parse_id(&id)? {
        Id::Curated(n) => {
            if caller.is_device() {
                own_curated(&app, &caller, n, true).await?;
            }
            let (name, cover) = (p.name.filter(|s| !s.trim().is_empty()), p.cover);
            app.state
                .write(move |c| {
                    if let Some(nm) = name {
                        c.execute(
                            "UPDATE albums SET name = ?2, updated_at = ?3 WHERE id = ?1",
                            params![n, nm.trim(), now_ms()],
                        )?;
                    }
                    if let Some(cv) = cover {
                        c.execute(
                            "UPDATE albums SET cover_uid = ?2 WHERE id = ?1",
                            params![n, cv],
                        )?;
                    }
                    Ok(())
                })
                .await?;
            Ok(Json(summary(&app, &caller, &id).await?))
        }
        Id::Folder(lib_id, dir) => {
            let Some(new_name) = p.name.filter(|s| !s.trim().is_empty()) else {
                return Ok(Json(current));
            };
            // Renaming a folder album renames the folder on disk: that waits for a browser.
            if caller.is_device() {
                return Err(AppError::forbidden(
                    "Rename folder albums in CloudForm in a browser.",
                ));
            }
            let lib = writable_lib(&app, lib_id).await?;
            let parent = dir
                .rsplit_once('/')
                .map(|(p, _)| p.to_string())
                .unwrap_or_default();
            let new_dir = if parent.is_empty() {
                sanitize_name(&new_name)
            } else {
                format!("{parent}/{}", sanitize_name(&new_name))
            };
            let from = library::safe_join(&lib.path, &dir)?;
            let to = library::safe_join(&lib.path, &new_dir)?;
            library::move_no_replace(&from, &to)
                .map_err(|_| AppError::conflict("A folder with that name already exists."))?;
            fix_paths(&app, lib_id, &dir, &new_dir).await?;
            crate::shares::fix_paths(&app, lib_id, &dir, &new_dir).await?;
            scanner::moved(&app, &lib, &dir, &new_dir).await?;
            Ok(Json(
                summary(&app, &caller, &format!("f{lib_id}:{new_dir}")).await?,
            ))
        }
    }
}

async fn change_items(
    State(app): S,
    caller: Caller,
    Path(id): Path<String>,
    Json(ch): Json<AlbumItemsChange>,
) -> ApiResult<Json<AlbumSummary>> {
    if caller.is_device() && !ch.remove.is_empty() {
        return Err(AppError::forbidden(
            "Phones can add to albums but not remove from them.",
        ));
    }
    changeable(&summary(&app, &caller, &id).await?)?;
    match parse_id(&id)? {
        Id::Curated(n) => {
            let add: Vec<String> = files_for(&app, &caller, &ch.add)
                .await?
                .into_iter()
                .map(|f| f.uid)
                .collect();
            let remove = ch.remove.clone();
            // All in one go: each commit waits for the disk.
            app.state
                .write(move |c| {
                    let now = now_ms();
                    let tx = c.transaction()?;
                    list_in(&tx, n, &add, now)?;
                    for u in &remove {
                        tx.prepare_cached(
                            "DELETE FROM album_items WHERE album_id = ?1 AND uid = ?2",
                        )?
                        .execute(params![n, u])?;
                    }
                    tx.execute(
                        "UPDATE albums SET updated_at = ?2 WHERE id = ?1",
                        params![n, now],
                    )?;
                    tx.commit()?;
                    Ok(())
                })
                .await?;
            Ok(Json(summary(&app, &caller, &id).await?))
        }
        Id::Folder(lib_id, dir) => {
            let add = files_for(&app, &caller, &ch.add).await?;
            if !add.is_empty() {
                move_into_folder(&app, &caller, &add, None, Some((lib_id, dir.clone()))).await?;
            }
            let remove = files_for(&app, &caller, &ch.remove).await?;
            if !remove.is_empty() {
                let lib = writable_lib(&app, lib_id).await?;
                let parent = dir.rsplit_once('/').map(|(p, _)| p).unwrap_or("");
                for f in remove.iter().filter(|f| f.library_id == lib_id) {
                    let (t, tz) = taken_at(&app, &f.uid).await?;
                    let back = year_folder_for(&format!("{parent}/x"), year_of(t, tz));
                    move_item(&app, &lib, f, &back).await?;
                }
            }
            app.scanner.wake();
            Ok(Json(
                summary(&app, &caller, &id)
                    .await
                    .unwrap_or_else(|_| empty_folder_album(lib_id, &dir)),
            ))
        }
    }
}

fn empty_folder_album(lib_id: i64, dir: &str) -> AlbumSummary {
    AlbumSummary {
        id: format!("f{lib_id}:{dir}"),
        kind: AlbumKind::Folder,
        name: dir.rsplit('/').next().unwrap_or(dir).to_string(),
        count: 0,
        cover: None,
        cover_thumb_v: None,
        start: None,
        end: None,
        library_id: Some(lib_id),
        dir: Some(dir.to_string()),
        owner: None,
        editable: true,
        removable: true,
        linked: false,
    }
}

/// Moves every item of a folder album back to its year folder and removes the emptied folders.
async fn dissolve_folder(
    app: &Arc<App>,
    caller: &Caller,
    lib_id: i64,
    dir: &str,
) -> ApiResult<Vec<Uid>> {
    let lib = writable_lib(app, lib_id).await?;
    let items = album_items(app, caller, &format!("f{lib_id}:{dir}")).await?;
    let uids: Vec<Uid> = items.iter().map(|i| i.uid.clone()).collect();
    let files = files_for(app, caller, &uids).await?;
    let parent = dir.rsplit_once('/').map(|(p, _)| p).unwrap_or("");
    for f in &files {
        let (t, tz) = taken_at(app, &f.uid).await?;
        let back = year_folder_for(&format!("{parent}/x"), year_of(t, tz));
        move_item(app, &lib, f, &back).await?;
    }
    let root = library::safe_join(&lib.path, dir)?;
    remove_empty_dirs(&root);
    app.scanner.wake();
    Ok(uids)
}

fn remove_empty_dirs(root: &std::path::Path) {
    let mut dirs: Vec<std::path::PathBuf> = walkdir::WalkDir::new(root)
        .into_iter()
        .filter_map(|e| e.ok())
        .filter(|e| e.file_type().is_dir())
        .map(|e| e.into_path())
        .collect();
    dirs.sort_by_key(|d| std::cmp::Reverse(d.components().count()));
    for d in dirs {
        let _ = std::fs::remove_dir(d); // only succeeds when empty
    }
}

async fn remove(State(app): S, caller: Caller, Path(id): Path<String>) -> ApiResult<StatusCode> {
    let current = summary(&app, &caller, &id).await?;
    if let (Id::Folder(lib, dir), true) = (parse_id(&id)?, current.linked) {
        // Only the link goes: the folder and everything in it stay exactly as they are.
        let (uid, admin) = (caller.user.id, caller.user.is_admin);
        let gone = app
            .state
            .write(move |c| {
                Ok(c.execute(
                    "DELETE FROM linked_folders WHERE library_id = ?1 AND dir = ?2
                       AND (?3 OR added_by = ?4 OR added_by IS NULL)",
                    params![lib, dir, admin, uid],
                )?)
            })
            .await?;
        if gone == 0 {
            return Err(AppError::forbidden(
                "Only the person who added it, or an admin, can take it out of Albums.",
            ));
        }
        app.audit(Some(caller.user.id), caller.client.ip, "album_unlinked", id)
            .await;
        return Ok(StatusCode::NO_CONTENT);
    }
    changeable(&current)?;
    removable(&current)?;
    match parse_id(&id)? {
        Id::Curated(n) => {
            // Only the list goes; its photos stay where they are. Phones: their own account's albums.
            if caller.is_device() {
                own_curated(&app, &caller, n, false).await?;
            }
            app.state
                .write(move |c| Ok(c.execute("DELETE FROM albums WHERE id = ?1", [n])?))
                .await?;
        }
        Id::Folder(lib, dir) => {
            // Dissolving moves the photos back to their year folders on disk: that waits for a browser.
            if caller.is_device() {
                return Err(AppError::forbidden(
                    "Delete folder albums in CloudForm in a browser.",
                ));
            }
            dissolve_folder(&app, &caller, lib, &dir).await?;
        }
    }
    app.audit(Some(caller.user.id), caller.client.ip, "album_deleted", id)
        .await;
    Ok(StatusCode::NO_CONTENT)
}

async fn convert(
    State(app): S,
    Web(caller): Web,
    Path(id): Path<String>,
    Json(req): Json<AlbumConvert>,
) -> ApiResult<Json<AlbumSummary>> {
    let current = summary(&app, &caller, &id).await?;
    changeable(&current)?;
    removable(&current)?;
    match (parse_id(&id)?, req.to) {
        (Id::Curated(n), AlbumKind::Folder) => {
            let items = album_items(&app, &caller, &id).await?;
            let uids: Vec<Uid> = items.iter().map(|i| i.uid.clone()).collect();
            let files = files_for(&app, &caller, &uids).await?;
            let new_id = move_into_folder(&app, &caller, &files, Some(&current.name), None).await?;
            app.state
                .write(move |c| Ok(c.execute("DELETE FROM albums WHERE id = ?1", [n])?))
                .await?;
            Ok(Json(summary(&app, &caller, &new_id).await?))
        }
        (Id::Folder(lib, dir), AlbumKind::Curated) => {
            let name = current.name.clone();
            let uids = dissolve_folder(&app, &caller, lib, &dir).await?;
            let owner = caller.user.id;
            let new_id = app
                .state
                .write(move |c| {
                    let now = now_ms();
                    let tx = c.transaction()?;
                    tx.execute("INSERT INTO albums(owner_id, name, created_at, updated_at) VALUES (?1, ?2, ?3, ?3)", params![owner, name, now])?;
                    let id = tx.last_insert_rowid();
                    list_in(&tx, id, &uids, now)?;
                    tx.commit()?;
                    Ok(id)
                })
                .await?;
            Ok(Json(summary(&app, &caller, &format!("c{new_id}")).await?))
        }
        _ => Ok(Json(current)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn folder_album_rules() {
        assert_eq!(
            album_root("2026/Beach trip"),
            Some(("2026/Beach trip".into(), 2026, "Beach trip".into()))
        );
        assert_eq!(
            album_root("Media/2026/Beach trip/Day 1").map(|r| r.0),
            Some("Media/2026/Beach trip".into())
        );
        assert_eq!(album_root("2026"), None);
        assert_eq!(album_root("Phone/Camera"), None);
        assert_eq!(display_name("Beach trip", 2026), "Beach trip 2026");
        assert_eq!(display_name("Xmas 2026", 2026), "Xmas 2026");
        assert_eq!(
            folder_album_id(3, "2026/Beach trip/a.jpg").as_deref(),
            Some("f3:2026/Beach trip")
        );
        assert_eq!(folder_album_id(3, "2026/a.jpg"), None);
    }

    /// A folder album renamed in CloudForm: links to it, to a folder in it and to one of its files
    /// go on working, and so does "Show in Albums".
    #[tokio::test]
    async fn links_follow_a_renamed_album() {
        let e = crate::ingest::props::env().await;
        let rel = "2026/Trip/Day 1/a.jpg";
        let p = e.lib.path.join(rel);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, b"a").unwrap();
        scanner::index_one(&e.app, &e.lib, rel, None).await.unwrap();
        e.app
            .state
            .write(|c| {
                Ok(c.execute_batch(
                    r#"INSERT INTO linked_folders(library_id, dir, created_at) VALUES (1, '2026/Trip/Day 1', 0);
                       INSERT INTO shares(token, owner_id, target, title, created_at) VALUES
                         ('a', 1, '{"type":"album","album_id":"f1:2026/Trip"}', '', 0),
                         ('b', 1, '{"type":"folder","library_id":1,"dir":"2026/Trip/Day 1"}', '', 0),
                         ('c', 1, '{"type":"file","library_id":1,"path":"2026/Trip/Day 1/a.jpg"}', '', 0),
                         ('d', 1, '{"type":"album","album_id":"f1:2026/Trips"}', '', 0);"#,
                )?)
            })
            .await
            .unwrap();
        let browser = Caller {
            device_id: None,
            ..e.caller.clone()
        };
        let name = AlbumPatch {
            name: Some("Norway".into()),
            cover: None,
        };
        let id = Path("f1:2026/Trip".to_string());
        let a = patch(State(e.app.clone()), browser, id, Json(name)).await;
        assert_eq!(
            (a.as_ref().unwrap().id.as_str(), a.as_ref().unwrap().count),
            ("f1:2026/Norway", 1)
        );
        let rows: Vec<String> = e
            .app
            .state
            .read(|c| {
                let mut st = c.prepare(
                    "SELECT target FROM shares WHERE revoked_at IS NULL UNION ALL SELECT dir FROM linked_folders",
                )?;
                let rows = st.query_map([], |r| r.get(0))?;
                Ok(rows.collect::<Result<_, _>>()?)
            })
            .await
            .unwrap();
        let ends = [
            "f1:2026/Norway\"}",
            "2026/Norway/Day 1\"}",
            "2026/Norway/Day 1/a.jpg\"}",
            "f1:2026/Trips\"}",
            "2026/Norway/Day 1",
        ];
        assert_eq!(rows.len(), ends.len());
        for (row, end) in rows.iter().zip(ends) {
            assert!(row.ends_with(end), "{row} should end with {end}");
        }
    }

    /// Photos of the library, listed: their ids, in the order given.
    async fn photos(e: &crate::ingest::props::Env, rels: &[&str]) -> Vec<Uid> {
        let mut uids = vec![];
        for rel in rels {
            let p = e.lib.path.join(rel);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, rel).unwrap();
            scanner::index_one(&e.app, &e.lib, rel, None).await.unwrap();
            let uid = |c: &rusqlite::Connection| {
                let q = "SELECT uid FROM items WHERE path = ?1";
                Ok(c.query_row(q, [rel], |r| r.get(0))?)
            };
            uids.push(e.app.cache.read_blocking::<Uid>(uid).unwrap());
        }
        uids
    }

    /// A change to an album is written in one go: when some of it can't be, none of it is.
    #[tokio::test]
    async fn an_album_changes_all_at_once() {
        let e = crate::ingest::props::env().await;
        let me = Caller {
            device_id: None,
            ..e.caller.clone()
        };
        let uids = photos(&e, &["2026/a.jpg", "2026/b.jpg", "2026/c.jpg"]).await;
        let new = AlbumCreate {
            name: "Picks".into(),
            items: vec![uids[0].clone()],
            move_into_folder: false,
        };
        let album = create(State(e.app.clone()), me.clone(), Json(new)).await;
        let id = album.unwrap().0.id;
        let stop = format!(
            "CREATE TRIGGER stop BEFORE INSERT ON album_items WHEN NEW.uid = '{}'
             BEGIN SELECT RAISE(ABORT, 'the PC went off'); END",
            uids[2]
        );
        let sql = |q: String| e.app.state.write(move |c| Ok(c.execute_batch(&q)?));
        sql(stop).await.unwrap();
        let change = || {
            let ch = AlbumItemsChange {
                add: uids[1..].to_vec(),
                remove: uids[..1].to_vec(),
            };
            change_items(State(e.app.clone()), me.clone(), Path(id.clone()), Json(ch))
        };
        let listed = || {
            e.app.state.read_blocking(|c| {
                let mut st = c.prepare("SELECT uid FROM album_items ORDER BY rowid")?;
                let rows = st.query_map([], |r| r.get(0))?;
                Ok(rows.collect::<Result<Vec<Uid>, _>>()?)
            })
        };
        assert!(change().await.is_err());
        assert_eq!(listed().unwrap(), uids[..1]);
        sql("DROP TRIGGER stop".into()).await.unwrap();
        assert_eq!(change().await.unwrap().0.count, 2);
        assert_eq!(listed().unwrap(), uids[1..]);
    }

    #[test]
    fn year_folders() {
        assert_eq!(year_folder_for("2026/Beach/a.jpg", 2026), "2026");
        assert_eq!(
            year_folder_for("Media/2026/Beach/a.jpg", 2025),
            "Media/2025"
        );
        assert_eq!(year_folder_for("Phone/a.jpg", 2024), "2024");
    }
}
