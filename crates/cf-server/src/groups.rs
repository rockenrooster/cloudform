//! Groups ("Us", "In-laws"): who sees which folders, and where members' phones back up. A library
//! in a group is seen only by its members, admins included (see `auth::granted_libraries`).

use std::collections::HashSet;
use std::sync::Arc;

use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::routing::{get, patch, post};
use axum::{Json, Router};
use cf_proto::{Group, GroupPatch, RecoverRequest, RecoveryCode, Settings};
use rusqlite::{Connection, OptionalExtension, params};

use crate::api::{backup_dest_for, dest_folder};
use crate::app::App;
use crate::auth::{Admin, Caller};
use crate::db::now_ms;
use crate::error::{ApiResult, AppError};
use crate::library;

type S = State<Arc<App>>;

const MEMBERS: &str = "SELECT user_id FROM group_members WHERE group_id = ?1 ORDER BY user_id";
const LIBRARIES: &str =
    "SELECT library_id FROM group_libraries WHERE group_id = ?1 ORDER BY library_id";

pub fn routes() -> Router<Arc<App>> {
    Router::new()
        .route("/admin/groups", get(list).post(create))
        .route("/admin/groups/{id}", patch(update).delete(remove))
        .route("/admin/groups/{id}/encrypt", post(encrypt))
        .route("/admin/groups/{id}/decrypt", post(decrypt))
        .route("/admin/groups/{id}/recovery-code", post(recovery_code))
        .route("/admin/groups/{id}/unlock", post(unlock))
}

/// The folder an account's phones back up into when it has one of its own, or its group has one:
/// (library, template). An account in several groups (an admin who joined another family's to see
/// their photos) keeps its own folder or the default, so joining never moves its phones.
pub fn own_dest(c: &Connection, user_id: i64) -> anyhow::Result<Option<(i64, Option<String>)>> {
    let own = c
        .query_row(
            "SELECT backup_library_id, backup_template FROM users WHERE id = ?1 AND backup_library_id IS NOT NULL",
            [user_id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?;
    if own.is_some() {
        return Ok(own);
    }
    Ok(c.query_row(
        "SELECT g.backup_library_id, g.backup_template FROM user_groups g JOIN group_members m ON m.group_id = g.id
          WHERE m.user_id = ?1 AND g.backup_library_id IS NOT NULL
            AND (SELECT COUNT(*) FROM group_members WHERE user_id = ?1) = 1",
        [user_id],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )
    .optional()?)
}

/// Where an account's phones back up: its own folder, else its group's, else the server's default.
pub fn backup_dest(
    c: &Connection,
    user_id: i64,
    s: &Settings,
) -> anyhow::Result<(Option<i64>, String)> {
    Ok(match own_dest(c, user_id)? {
        Some((l, t)) => (
            Some(l),
            t.unwrap_or_else(|| s.backup.default_template.clone()),
        ),
        None => (
            s.backup.default_library_id,
            s.backup.default_template.clone(),
        ),
    })
}

/// Points every paired phone of these accounts at where they back up now.
pub fn repoint_devices(c: &Connection, users: &[i64], s: &Settings) -> anyhow::Result<()> {
    for &u in users {
        let (lib, t) = backup_dest(c, u, s)?;
        c.execute(
            "UPDATE devices SET dest_library_id = ?2, dest_template = ?3 WHERE user_id = ?1 AND revoked_at IS NULL",
            params![u, lib, t],
        )?;
    }
    Ok(())
}

/// False when the library is in groups and the account is in none of them: its phones must not
/// back up there (the group would see their photos, and they wouldn't).
pub fn may_back_up_into(c: &Connection, user_id: i64, library_id: i64) -> anyhow::Result<bool> {
    Ok(c.query_row(
        "SELECT NOT EXISTS (SELECT 1 FROM group_libraries WHERE library_id = ?2) OR EXISTS (
           SELECT 1 FROM group_libraries g JOIN group_members m ON m.group_id = g.group_id
            WHERE g.library_id = ?2 AND m.user_id = ?1)",
        params![user_id, library_id],
        |r| r.get(0),
    )?)
}

fn ids(c: &Connection, sql: &str, id: i64) -> anyhow::Result<Vec<i64>> {
    let mut st = c.prepare_cached(sql)?;
    let rows = st.query_map([id], |r| r.get(0))?;
    Ok(rows.collect::<Result<_, _>>()?)
}

fn load(c: &Connection, id: i64) -> anyhow::Result<Option<Group>> {
    let Some((name, lib, template, created_at, state)) = c
        .query_row(
            "SELECT name, backup_library_id, backup_template, created_at, private FROM user_groups WHERE id = ?1",
            [id],
            |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, Option<i64>>(1)?,
                    r.get::<_, Option<String>>(2)?,
                    r.get(3)?,
                    r.get::<_, i64>(4)?,
                ))
            },
        )
        .optional()?
    else {
        return Ok(None);
    };
    let backup_dir = match lib {
        Some(l) => library::load(c, l)?.map(|l| {
            dest_folder(&l.path, template.as_deref().unwrap_or(""))
                .display()
                .to_string()
        }),
        None => None,
    };
    Ok(Some(Group {
        id,
        name,
        member_ids: ids(c, MEMBERS, id)?,
        library_ids: ids(c, LIBRARIES, id)?,
        backup_dir,
        created_at,
        crypt: crate::private::status(c, id, state)?,
    }))
}

fn all(c: &Connection) -> anyhow::Result<Vec<Group>> {
    let mut st = c.prepare("SELECT id FROM user_groups ORDER BY name COLLATE NOCASE")?;
    let group_ids: Vec<i64> = st.query_map([], |r| r.get(0))?.collect::<Result<_, _>>()?;
    group_ids
        .into_iter()
        .filter_map(|id| load(c, id).transpose())
        .collect()
}

type Dests = Vec<(i64, (Option<i64>, String))>;

/// Where these accounts' phones back up now, to compare after a change.
fn dests(
    c: &Connection,
    users: impl IntoIterator<Item = i64>,
    s: &Settings,
) -> anyhow::Result<Dests> {
    users
        .into_iter()
        .collect::<HashSet<_>>()
        .into_iter()
        .map(|u| Ok((u, backup_dest(c, u, s)?)))
        .collect()
}

/// Repoints the phones of the accounts whose backup folder changed since `before`, and only those:
/// a phone given its own folder in Settings → Devices keeps it otherwise.
fn repoint_changed(c: &Connection, before: Dests, s: &Settings) -> anyhow::Result<()> {
    let mut moved = vec![];
    for (u, d) in before {
        if backup_dest(c, u, s)? != d {
            moved.push(u);
        }
    }
    repoint_devices(c, &moved, s)
}

async fn list(State(app): S, Admin(_c): Admin) -> ApiResult<Json<Vec<Group>>> {
    Ok(Json(app.state.read(all).await?))
}

async fn create(
    State(app): S,
    Admin(caller): Admin,
    Json(p): Json<GroupPatch>,
) -> ApiResult<Json<Group>> {
    Ok(Json(save(&app, &caller, None, p).await?))
}

async fn update(
    State(app): S,
    Admin(caller): Admin,
    Path(id): Path<i64>,
    Json(p): Json<GroupPatch>,
) -> ApiResult<Json<Group>> {
    Ok(Json(save(&app, &caller, Some(id), p).await?))
}

async fn save(app: &Arc<App>, caller: &Caller, id: Option<i64>, p: GroupPatch) -> ApiResult<Group> {
    let name = p.name.as_deref().map(|n| n.trim().to_string());
    if name.as_deref() == Some("") || (id.is_none() && name.is_none()) {
        return Err(AppError::bad("Give the group a name."));
    }
    let n2 = name.clone();
    let (exists, taken) = app
        .state
        .read(move |c| {
            let exists = match id {
                Some(id) => c
                    .query_row("SELECT 1 FROM user_groups WHERE id = ?1", [id], |_| Ok(()))
                    .optional()?
                    .is_some(),
                None => true,
            };
            let taken = match n2 {
                Some(n) => c
                    .query_row("SELECT id FROM user_groups WHERE name = ?1", [n], |r| {
                        r.get::<_, i64>(0)
                    })
                    .optional()?
                    .filter(|t| Some(*t) != id),
                None => None,
            };
            Ok((exists, taken.is_some()))
        })
        .await?;
    if !exists {
        return Err(AppError::not_found("No such group."));
    }
    if taken {
        return Err(AppError::conflict(format!(
            "There's already a group called \"{}\".",
            name.unwrap_or_default()
        )));
    }
    // The backup folder. One outside every library becomes a library, and joins the group.
    let dest = match p.backup_dir.as_deref().map(str::trim) {
        None => None,
        Some("") => Some(None),
        Some(d) => {
            let before: HashSet<i64> = app
                .state
                .read(library::all)
                .await?
                .iter()
                .map(|l| l.id)
                .collect();
            let (lib, t) = backup_dest_for(app, d).await?;
            Some(Some((lib.id, t, !before.contains(&lib.id))))
        }
    };
    let s = app.settings();
    let (id, created, state, joined, new_libs) = app
        .state
        .write(move |c| {
            let tx = c.transaction()?;
            let (id, created) = match id {
                Some(id) => {
                    if let Some(n) = &name {
                        tx.execute("UPDATE user_groups SET name = ?2 WHERE id = ?1", params![id, n])?;
                    }
                    (id, false)
                }
                None => {
                    tx.execute(
                        "INSERT INTO user_groups(name, created_at) VALUES (?1, ?2)",
                        params![name, now_ms()],
                    )?;
                    (tx.last_insert_rowid(), true)
                }
            };
            let state: i64 = tx.query_row("SELECT private FROM user_groups WHERE id = ?1", [id], |r| r.get(0))?;
            let members_before = ids(&tx, MEMBERS, id)?;
            let libs_before = ids(&tx, LIBRARIES, id)?;
            let touched = members_before.iter().copied().chain(p.member_ids.iter().flatten().copied());
            let before = dests(&tx, touched, &s)?;
            if let Some(l) = &p.library_ids {
                check_libraries(&tx, id, state, &libs_before, l)?;
            }
            if let Some(m) = &p.member_ids {
                tx.execute("DELETE FROM group_members WHERE group_id = ?1", [id])?;
                for u in m {
                    tx.execute(
                        "INSERT OR IGNORE INTO group_members(group_id, user_id) SELECT ?1, id FROM users WHERE id = ?2",
                        params![id, u],
                    )?;
                }
            }
            if let Some(l) = &p.library_ids {
                tx.execute("DELETE FROM group_libraries WHERE group_id = ?1", [id])?;
                for x in l {
                    tx.execute(
                        "INSERT OR IGNORE INTO group_libraries(group_id, library_id) SELECT ?1, id FROM libraries WHERE id = ?2",
                        params![id, x],
                    )?;
                }
            }
            match &dest {
                Some(Some((lib, t, new_lib))) => {
                    if *new_lib {
                        tx.execute(
                            "INSERT OR IGNORE INTO group_libraries(group_id, library_id) VALUES (?1, ?2)",
                            params![id, lib],
                        )?;
                    }
                    tx.execute(
                        "UPDATE user_groups SET backup_library_id = ?2, backup_template = ?3 WHERE id = ?1",
                        params![id, lib, t],
                    )?;
                }
                Some(None) => {
                    tx.execute(
                        "UPDATE user_groups SET backup_library_id = NULL, backup_template = NULL WHERE id = ?1",
                        [id],
                    )?;
                }
                None => {}
            }
            // Phones only ever back up into one of the group's own folders.
            let (lib, lib_name): (Option<i64>, Option<String>) = tx.query_row(
                "SELECT g.backup_library_id, l.name FROM user_groups g LEFT JOIN libraries l ON l.id = g.backup_library_id WHERE g.id = ?1",
                [id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )?;
            if let Some(lib) = lib
                && !ids(&tx, LIBRARIES, id)?.contains(&lib)
            {
                let n = lib_name.unwrap_or_default();
                return Err(AppError::bad(if dest.is_some() {
                    format!("That folder is in \"{n}\", which isn't one of this group's folders. Tick \"{n}\" under Folders to share it with the group, or pick a folder outside your libraries.")
                } else {
                    format!("This group's phones back up into \"{n}\". Keep it ticked, or choose another backup folder first.")
                })
                .into());
            }
            repoint_changed(&tx, before, &s)?;
            // Members who left an encrypted group lose their way in; new ones are announced.
            let members_after = ids(&tx, MEMBERS, id)?;
            let mut joined = vec![];
            if state != 0 {
                for u in &members_before {
                    if !members_after.contains(u) {
                        crate::private::left(&tx, id, *u)?;
                    }
                }
                for u in &members_after {
                    if !members_before.contains(u) {
                        joined.push(tx.query_row("SELECT display_name FROM users WHERE id = ?1", [u], |r| r.get::<_, String>(0))?);
                    }
                }
            }
            let new_libs = ids(&tx, LIBRARIES, id)?.iter().any(|l| !libs_before.contains(l));
            tx.commit()?;
            Ok((id, created, state, joined, new_libs))
        })
        .await?;
    crate::private::refresh(app).await?;
    if state != 0 && new_libs {
        crate::private::sweep(app, id);
    }
    let g = app
        .state
        .read(move |c| load(c, id))
        .await?
        .ok_or_else(|| AppError::not_found("No such group."))?;
    app.audit(
        Some(caller.user.id),
        caller.client.ip,
        if created {
            "group_added"
        } else {
            "group_changed"
        },
        g.name.clone(),
    )
    .await;
    if !joined.is_empty() {
        crate::private::tell_group(
            app,
            id,
            &format!("{}: {} joined", g.name, joined.join(", ")),
            &format!(
                "{} added {} to {}. They can see its photos now.",
                caller.user.display_name,
                joined.join(", "),
                g.name
            ),
        )
        .await;
    }
    Ok(g)
}

/// An encrypted folder belongs to its group alone: it can't leave it (its files would stay sealed)
/// or be in another group too (that group would see them).
fn check_libraries(
    c: &Connection,
    id: i64,
    state: i64,
    before: &[i64],
    after: &[i64],
) -> Result<(), AppError> {
    let name = |l: i64| -> String {
        c.query_row("SELECT name FROM libraries WHERE id = ?1", [l], |r| {
            r.get(0)
        })
        .unwrap_or_else(|_| format!("Library {l}"))
    };
    if state != 0
        && let Some(gone) = before.iter().find(|l| !after.contains(l))
    {
        return Err(AppError::bad(format!(
            "\"{}\" is encrypted with this group's key. Turn off encryption first, then untick it.",
            name(*gone)
        )));
    }
    for l in after.iter().filter(|l| !before.contains(l)) {
        let music: bool = c
            .query_row(
                "SELECT kind = 'music' FROM libraries WHERE id = ?1",
                [l],
                |r| r.get(0),
            )
            .optional()?
            .unwrap_or(false);
        if music {
            return Err(AppError::bad(format!(
                "\"{}\" is a music library: who syncs it is chosen under Settings → Music sync, not in groups.",
                name(*l)
            )));
        }
        // Its files would be left as they are while the group says "Encrypted".
        let writable: bool = c
            .query_row("SELECT writable FROM libraries WHERE id = ?1", [l], |r| {
                r.get(0)
            })
            .optional()?
            .unwrap_or(true);
        if state != 0 && !writable {
            return Err(AppError::bad(format!(
                "\"{}\" is read-only, so its files can't be encrypted. Make it writable under Libraries first.",
                name(*l)
            )));
        }
        let other: Option<(String, i64)> = c
            .query_row(
                "SELECT g.name, g.private FROM user_groups g JOIN group_libraries gl ON gl.group_id = g.id
                  WHERE gl.library_id = ?1 AND g.id != ?2 ORDER BY g.private DESC LIMIT 1",
                params![l, id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()
            .map_err(|e| AppError::internal(e.to_string()))?;
        match other {
            Some((g, p)) if p != 0 => {
                return Err(AppError::bad(format!(
                    "\"{}\" belongs to {g}, whose photos are encrypted, so it can't be in another group.",
                    name(*l)
                )));
            }
            Some((g, _)) if state != 0 => {
                return Err(AppError::bad(format!(
                    "\"{}\" is in {g} too. This group's photos are encrypted, so its folders can't be in another group.",
                    name(*l)
                )));
            }
            _ => {}
        }
    }
    Ok(())
}

async fn encrypt(
    State(app): S,
    Admin(caller): Admin,
    Path(id): Path<i64>,
) -> ApiResult<Json<RecoveryCode>> {
    let code = crate::private::encrypt(&app, &caller, id).await?;
    Ok(Json(RecoveryCode {
        recovery_code: code,
    }))
}

async fn decrypt(
    State(app): S,
    Admin(caller): Admin,
    Path(id): Path<i64>,
) -> ApiResult<StatusCode> {
    crate::private::decrypt(&app, &caller, id).await?;
    Ok(StatusCode::ACCEPTED)
}

async fn recovery_code(
    State(app): S,
    Admin(caller): Admin,
    Path(id): Path<i64>,
) -> ApiResult<Json<RecoveryCode>> {
    let code = crate::private::new_recovery_code(&app, &caller, id).await?;
    Ok(Json(RecoveryCode {
        recovery_code: code,
    }))
}

async fn unlock(
    State(app): S,
    Admin(caller): Admin,
    Path(id): Path<i64>,
    Json(r): Json<RecoverRequest>,
) -> ApiResult<StatusCode> {
    crate::private::recover(&app, &caller, id, &r.code).await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn remove(State(app): S, Admin(caller): Admin, Path(id): Path<i64>) -> ApiResult<StatusCode> {
    let s = app.settings();
    let name = app
        .state
        .write(move |c| {
            let tx = c.transaction()?;
            let name: Option<String> = tx
                .query_row("SELECT name FROM user_groups WHERE id = ?1", [id], |r| {
                    r.get(0)
                })
                .optional()?;
            let Some(name) = name else {
                return Err(AppError::not_found("No such group.").into());
            };
            let state: i64 = tx.query_row("SELECT private FROM user_groups WHERE id = ?1", [id], |r| r.get(0))?;
            if state != 0 {
                return Err(AppError::bad(
                    "This group's photos are encrypted. Turn off encryption first (that decrypts them), then delete the group.",
                )
                .into());
            }
            let before = dests(&tx, ids(&tx, MEMBERS, id)?, &s)?;
            tx.execute("DELETE FROM user_groups WHERE id = ?1", [id])?;
            repoint_changed(&tx, before, &s)?;
            tx.commit()?;
            Ok(name)
        })
        .await?;
    app.audit(
        Some(caller.user.id),
        caller.client.ip,
        "group_removed",
        name,
    )
    .await;
    Ok(StatusCode::NO_CONTENT)
}
