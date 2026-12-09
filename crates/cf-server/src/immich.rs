//! Moving over from Immich: its albums are the one thing to bring along. Immich keeps albums in its
//! own database, but the photos in them are the same files CloudForm reads, so each album's photos are
//! looked up among the libraries' files by name, folders and size. Nothing is copied or moved.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::Duration;

use axum::extract::State;
use axum::http::StatusCode;
use axum::routing::post;
use axum::{Json, Router};
use cf_proto::{ImmichAlbumResult, ImmichImport, ImmichImportResult};
use rusqlite::{Connection, OptionalExtension, params};
use serde::Deserialize;
use serde::de::DeserializeOwned;

use crate::app::{App, VERSION};
use crate::auth::{Admin, Caller};
use crate::db::now_ms;
use crate::error::{ApiResult, AppError};
use crate::library;

pub fn routes() -> Router<Arc<App>> {
    Router::new().route("/admin/import/immich", post(import))
}

const KEY_HELP: &str = "Immich didn't accept that API key. Make one in Immich under Account Settings → API Keys, \
     with the album.read and asset.read permissions (or all).";
/// Immich's largest search page.
const PAGE: u32 = 1000;
const MISSING_LISTED: usize = 20;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Album {
    id: String,
    album_name: String,
    asset_count: u64,
    album_thumbnail_asset_id: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Asset {
    id: String,
    original_path: String,
    original_file_name: String,
    exif_info: Option<Exif>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Exif {
    file_size_in_byte: Option<u64>,
}

#[derive(Deserialize)]
struct Search {
    assets: SearchPage,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SearchPage {
    items: Vec<Asset>,
    next_page: Option<String>,
    #[serde(default)]
    next_cursor: Option<String>,
}

async fn import(
    State(app): State<Arc<App>>,
    Admin(caller): Admin,
    Json(req): Json<ImmichImport>,
) -> ApiResult<Json<ImmichImportResult>> {
    let key = req.api_key.trim();
    if key.is_empty() {
        return Err(AppError::bad(
            "Paste an API key from Immich (Account Settings → API Keys).",
        ));
    }
    let immich = Immich::new(&req.url, key)?;
    let albums: Vec<Album> = immich.albums().await?;
    let index = Index::load(&app, &caller).await?;
    let owner = caller.user.id;
    let mut out = vec![];
    for album in albums {
        let assets = immich.album_assets(&album).await?;
        let (mut uids, mut missing, mut cover) = (vec![], vec![], None);
        for a in &assets {
            match index.find(a) {
                Some(uid) => {
                    if album.album_thumbnail_asset_id.as_deref() == Some(a.id.as_str()) {
                        cover = Some(uid.to_string());
                    }
                    uids.push(uid.to_string());
                }
                None if missing.len() < MISSING_LISTED => {
                    missing.push(a.original_file_name.clone())
                }
                None => {}
            }
        }
        let name = match album.album_name.trim() {
            "" => "Immich album".to_string(),
            n => n.to_string(),
        };
        let matched = uids.len() as u64;
        let (album_id, existing) = if req.dry_run || uids.is_empty() {
            let n = name.clone();
            let found = app.state.read(move |c| same_name(c, owner, &n)).await?;
            (None, found.is_some())
        } else {
            let (id, existing) = save(&app, owner, name.clone(), uids, cover).await?;
            (Some(format!("c{id}")), existing)
        };
        out.push(ImmichAlbumResult {
            name,
            total: album.asset_count,
            matched,
            missing,
            album_id,
            existing,
        });
    }
    if !req.dry_run {
        let n = out.iter().filter(|a| a.album_id.is_some()).count();
        app.audit(
            Some(owner),
            caller.client.ip,
            "immich_import",
            format!("{n} albums from {}", immich.base),
        )
        .await;
    }
    Ok(Json(ImmichImportResult { albums: out }))
}

/// The caller's album of that name, if any: importing again fills it in instead of making another.
fn same_name(c: &Connection, owner: i64, name: &str) -> anyhow::Result<Option<i64>> {
    Ok(c.query_row(
        "SELECT id FROM albums WHERE owner_id = ?1 AND name = ?2 ORDER BY id LIMIT 1",
        params![owner, name],
        |r| r.get(0),
    )
    .optional()?)
}

async fn save(
    app: &Arc<App>,
    owner: i64,
    name: String,
    uids: Vec<String>,
    cover: Option<String>,
) -> ApiResult<(i64, bool)> {
    Ok(app
        .state
        .write(move |c| {
            let now = now_ms();
            let tx = c.transaction()?;
            let found = same_name(&tx, owner, &name)?;
            let id = match found {
                Some(id) => id,
                None => {
                    tx.execute(
                        "INSERT INTO albums(owner_id, name, cover_uid, created_at, updated_at) VALUES (?1, ?2, ?3, ?4, ?4)",
                        params![owner, name, cover, now],
                    )?;
                    tx.last_insert_rowid()
                }
            };
            for u in &uids {
                tx.execute(
                    "INSERT OR IGNORE INTO album_items(album_id, uid, added_at) VALUES (?1, ?2, ?3)",
                    params![id, u, now],
                )?;
            }
            tx.execute(
                "UPDATE albums SET updated_at = ?2 WHERE id = ?1",
                params![id, now],
            )?;
            tx.commit()?;
            Ok((id, found.is_some()))
        })
        .await?)
}

// ---------------------------------------------------------------------------
// Immich's API (the parts used here: stable since Immich 2)
// ---------------------------------------------------------------------------

struct Immich {
    base: String,
    key: String,
    http: reqwest::Client,
}

impl Immich {
    fn new(url: &str, key: &str) -> ApiResult<Self> {
        Ok(Self {
            base: base_url(url)?,
            key: key.to_string(),
            http: reqwest::Client::builder()
                .user_agent(format!("CloudForm/{VERSION}"))
                .connect_timeout(Duration::from_secs(10))
                .timeout(Duration::from_secs(120))
                .build()
                .map_err(|e| AppError::internal(e.to_string()))?,
        })
    }

    async fn send<T: DeserializeOwned>(
        &self,
        req: reqwest::RequestBuilder,
        path: &str,
    ) -> ApiResult<T> {
        let resp = req
            .header("x-api-key", &self.key)
            .header("accept", "application/json")
            .send()
            .await
            .map_err(|e| {
                AppError::bad(format!(
                    "Can't reach Immich at {}: {}. Check the address, and that this PC can open it.",
                    self.base,
                    deepest(&e)
                ))
            })?;
        match resp.status() {
            s if s.is_success() => {}
            StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN => {
                return Err(AppError::bad(KEY_HELP));
            }
            StatusCode::NOT_FOUND => {
                return Err(AppError::bad(format!(
                    "{} doesn't look like Immich: it has no {path}.",
                    self.base
                )));
            }
            s => return Err(AppError::bad(format!("Immich answered {s} to {path}."))),
        }
        let body = resp.bytes().await.map_err(|e| {
            AppError::bad(format!(
                "Immich's answer to {path} broke off: {}",
                deepest(&e)
            ))
        })?;
        serde_json::from_slice(&body).map_err(|e| {
            AppError::bad(format!(
                "Immich's answer to {path} isn't what CloudForm expects ({e}). It needs Immich 2 or later."
            ))
        })
    }

    /// Every album the key's account sees: its own and those shared with it.
    async fn albums(&self) -> ApiResult<Vec<Album>> {
        let path = "/api/albums";
        self.send(self.http.get(format!("{}{path}", self.base)), path)
            .await
    }

    async fn album_assets(&self, album: &Album) -> ApiResult<Vec<Asset>> {
        let path = "/api/search/metadata";
        let (mut out, mut seen) = (vec![], HashSet::new());
        // Search may leave archived photos out unless asked for them: ask, if some are still missing.
        for visibility in [None, Some("archive")] {
            if visibility.is_some() && out.len() as u64 >= album.asset_count {
                break;
            }
            let mut next: Option<(&str, serde_json::Value)> = None;
            loop {
                let mut body =
                    serde_json::json!({ "albumIds": [album.id], "size": PAGE, "withExif": true });
                if let Some(v) = visibility {
                    body["visibility"] = v.into();
                }
                if let Some((k, v)) = &next {
                    body[*k] = v.clone();
                }
                let page: Search = self
                    .send(
                        self.http.post(format!("{}{path}", self.base)).json(&body),
                        path,
                    )
                    .await?;
                let got = page.assets.items.len();
                for a in page.assets.items {
                    if seen.insert(a.id.clone()) {
                        out.push(a);
                    }
                }
                // An Immich that ignored the album filter would hand over the whole library.
                if out.len() as u64 > album.asset_count {
                    return Err(AppError::bad(format!(
                        "Immich listed more photos for \"{}\" than the album holds, so nothing was imported. It needs Immich 2 or later.",
                        album.album_name
                    )));
                }
                next = match (page.assets.next_cursor, page.assets.next_page) {
                    (Some(c), _) => Some(("cursor", c.into())),
                    (None, Some(p)) => Some((
                        "page",
                        p.parse::<u64>()
                            .map(Into::into)
                            .unwrap_or_else(|_| p.into()),
                    )),
                    (None, None) => None,
                };
                if next.is_none() || got == 0 {
                    break;
                }
            }
        }
        Ok(out)
    }
}

/// `http://host:2283`, from what people paste: with or without `http://`, a trailing `/` or `/api`.
fn base_url(url: &str) -> ApiResult<String> {
    let bad = || AppError::bad("Enter Immich's address, for example http://192.168.1.20:2283.");
    let mut u = url.trim().trim_end_matches('/').to_string();
    if !u.contains("://") {
        u = format!("http://{u}");
    }
    if let Some(s) = u.strip_suffix("/api") {
        u = s.trim_end_matches('/').to_string();
    }
    let parsed = reqwest::Url::parse(&u).map_err(|_| bad())?;
    if !matches!(parsed.scheme(), "http" | "https") || parsed.host_str().is_none_or(str::is_empty) {
        return Err(bad());
    }
    Ok(u)
}

fn deepest(e: &(dyn std::error::Error + 'static)) -> String {
    let mut cur = e;
    while let Some(next) = cur.source() {
        cur = next;
    }
    cur.to_string()
}

// ---------------------------------------------------------------------------
// Finding Immich's photos among the libraries' files
// ---------------------------------------------------------------------------

struct Cand {
    uid: String,
    /// Library root + path, lowercased, one entry per folder.
    parts: Vec<String>,
    size: u64,
}

/// Every file the caller sees, by lowercased file name.
struct Index(HashMap<String, Vec<Cand>>);

impl Index {
    async fn load(app: &Arc<App>, caller: &Caller) -> ApiResult<Self> {
        let roots: HashMap<i64, Vec<String>> = app
            .state
            .read(library::all)
            .await?
            .into_iter()
            .filter(|l| caller.can_see(l.id))
            .map(|l| (l.id, parts(&l.path.to_string_lossy())))
            .collect();
        let libs = caller.lib_sql();
        let rows: Vec<(String, i64, String, i64)> = app
            .cache
            .read(move |c| {
                let mut st = c.prepare(&format!(
                    "SELECT uid, library_id, path, size FROM items WHERE library_id IN ({libs}) ORDER BY library_id, path"
                ))?;
                let rows = st.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?;
                Ok(rows.collect::<Result<Vec<_>, _>>()?)
            })
            .await?;
        let mut by_name: HashMap<String, Vec<Cand>> = HashMap::new();
        for (uid, lib, path, size) in rows {
            let mut p = roots.get(&lib).cloned().unwrap_or_default();
            p.extend(parts(&path));
            let Some(name) = p.last().cloned() else {
                continue;
            };
            by_name.entry(name).or_default().push(Cand {
                uid,
                parts: p,
                size: size.max(0) as u64,
            });
        }
        Ok(Self(by_name))
    }

    fn find(&self, a: &Asset) -> Option<&str> {
        let size = a.exif_info.as_ref().and_then(|e| e.file_size_in_byte);
        let want = parts(&a.original_path);
        // Files in Immich's own upload folder are stored under another name: try the name the phone gave it.
        let original = vec![a.original_file_name.to_lowercase()];
        [want, original]
            .iter()
            .find_map(|w| pick(self.0.get(w.last()?)?, w, size))
            .map(|c| c.uid.as_str())
    }
}

fn parts(path: &str) -> Vec<String> {
    path.split(['/', '\\'])
        .filter(|s| !s.is_empty())
        .map(str::to_lowercase)
        .collect()
}

/// How many trailing folders (and the name) two paths share.
fn score(a: &[String], b: &[String]) -> usize {
    a.iter()
        .rev()
        .zip(b.iter().rev())
        .take_while(|(x, y)| x == y)
        .count()
}

/// The file an Immich photo is, among those with its name: the same size settles it (copies of a
/// photo are as good as each other; the one in the most similar folders wins). Without one of the
/// same size, only a file that alone sits in the same folder (edited since), or that alone has the
/// name when Immich gave no size. Anything else would be a guess, so the photo is reported missing.
fn pick<'a>(cands: &'a [Cand], want: &[String], size: Option<u64>) -> Option<&'a Cand> {
    let same: Vec<&Cand> = cands.iter().filter(|c| Some(c.size) == size).collect();
    let sized = !same.is_empty();
    let pool = if sized { same } else { cands.iter().collect() };
    let best = pool.iter().map(|c| score(&c.parts, want)).max()?;
    let mut top = pool.into_iter().filter(|c| score(&c.parts, want) == best);
    let first = top.next()?;
    let alone = top.next().is_none();
    (sized || (alone && (best >= 2 || size.is_none()))).then_some(first)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cand(uid: &str, path: &str, size: u64) -> Cand {
        Cand {
            uid: uid.into(),
            parts: parts(path),
            size,
        }
    }

    fn pick_uid(cands: &[Cand], immich_path: &str, size: Option<u64>) -> Option<String> {
        pick(cands, &parts(immich_path), size).map(|c| c.uid.clone())
    }

    #[test]
    fn matches_by_name_folders_and_size() {
        let one = [cand("a", r"D:\Media\2026\IMG_1.jpg", 100)];
        assert_eq!(
            pick_uid(&one, "/mnt/photos/Media/2026/IMG_1.jpg", Some(100)).as_deref(),
            Some("a")
        );
        // Edited since Immich read it: still the file in the same folder.
        assert_eq!(
            pick_uid(&one, "/mnt/photos/Media/2026/img_1.JPG", Some(99)).as_deref(),
            Some("a")
        );
        // Only the name in common, and another size: a different photo.
        assert_eq!(pick_uid(&one, "/other/IMG_1.jpg", Some(99)), None);
        // Only the name, no size from Immich: the only file with that name.
        assert_eq!(
            pick_uid(&one, "/other/IMG_1.jpg", None).as_deref(),
            Some("a")
        );

        let two = [
            cand("a", r"D:\Media\2025\IMG_1.jpg", 100),
            cand("b", r"E:\Phone\2026\IMG_1.jpg", 200),
        ];
        assert_eq!(
            pick_uid(&two, "/x/2026/IMG_1.jpg", Some(100)).as_deref(),
            Some("a"),
            "size beats folders"
        );
        assert_eq!(
            pick_uid(&two, "/x/2026/IMG_1.jpg", Some(300)).as_deref(),
            Some("b"),
            "the same folder"
        );
        assert_eq!(
            pick_uid(&two, "/x/2024/IMG_1.jpg", Some(300)),
            None,
            "a guess"
        );
        assert_eq!(pick_uid(&two, "/x/2024/IMG_1.jpg", None), None, "a guess");

        // Copies of one photo: the one in the most similar folders.
        let copies = [
            cand("a", r"D:\Backup\Media\2026\IMG_1.jpg", 100),
            cand("b", r"D:\Media\Trip\IMG_1.jpg", 100),
        ];
        assert_eq!(
            pick_uid(&copies, "/mnt/Media/Trip/IMG_1.jpg", Some(100)).as_deref(),
            Some("b")
        );
    }

    #[test]
    fn reads_pasted_addresses() {
        for u in [
            "192.168.1.20:2283",
            "http://192.168.1.20:2283/",
            "http://192.168.1.20:2283/api/",
        ] {
            assert_eq!(base_url(u).unwrap(), "http://192.168.1.20:2283");
        }
        assert_eq!(
            base_url(" https://photos.example.com/api ").unwrap(),
            "https://photos.example.com"
        );
        assert!(base_url("").is_err());
        assert!(base_url("ftp://host").is_err());
    }
}
