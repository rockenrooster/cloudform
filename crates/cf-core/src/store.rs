//! Local SQLite: hash cache, backup queue and "done" records, and the compact library listing copy.

use std::path::Path;
use std::sync::Mutex;

use cf_proto::{ChangesResponse, ItemSummary, MediaKind};
use rusqlite::{Connection, OptionalExtension, params};

use crate::error::Result;

const SCHEMA: &str = r#"
CREATE TABLE IF NOT EXISTS kv (key TEXT PRIMARY KEY, value TEXT NOT NULL);
CREATE TABLE IF NOT EXISTS hash_cache (
  local_id TEXT PRIMARY KEY, size INTEGER NOT NULL, modified_at INTEGER NOT NULL, hash TEXT NOT NULL);
CREATE TABLE IF NOT EXISTS queue (
  local_id TEXT PRIMARY KEY, name TEXT NOT NULL, size INTEGER NOT NULL, modified_at INTEGER NOT NULL,
  taken_at INTEGER, mime TEXT, source_dir TEXT, enqueued_at INTEGER NOT NULL,
  attempts INTEGER NOT NULL DEFAULT 0, last_error TEXT);
CREATE TABLE IF NOT EXISTS done (
  local_id TEXT NOT NULL, hash TEXT NOT NULL, rel_path TEXT, backed_up_at INTEGER NOT NULL,
  PRIMARY KEY (local_id, hash));
CREATE INDEX IF NOT EXISTS done_hash ON done(hash);
CREATE TABLE IF NOT EXISTS uploads (hash TEXT PRIMARY KEY, upload_id TEXT NOT NULL);
CREATE TABLE IF NOT EXISTS items (
  uid TEXT PRIMARY KEY, library_id INTEGER NOT NULL, path TEXT NOT NULL, kind INTEGER NOT NULL,
  taken_at INTEGER NOT NULL, tz INTEGER, width INTEGER NOT NULL, height INTEGER NOT NULL,
  size INTEGER NOT NULL, duration_ms INTEGER, thumbhash TEXT, thumb_v INTEGER NOT NULL,
  mime TEXT NOT NULL, origin_device INTEGER, favorite INTEGER NOT NULL DEFAULT 0);
DROP INDEX IF EXISTS items_taken;
DROP INDEX IF EXISTS items_path;
CREATE INDEX IF NOT EXISTS items_when ON items(taken_at DESC, uid, tz);
CREATE INDEX IF NOT EXISTS items_place ON items(library_id, path, taken_at);
CREATE INDEX IF NOT EXISTS items_hearts ON items(taken_at DESC, uid, tz) WHERE favorite = 1;
CREATE INDEX IF NOT EXISTS items_videos ON items(taken_at DESC, uid, tz) WHERE kind = 2;
"#;

/// A phone file as it is now: which version of it a question is about.
#[derive(Debug, Clone)]
pub struct ItemVersion {
    pub local_id: String,
    pub size: u64,
    /// Modified time, ms (as in [`LocalItem`]).
    pub modified_at: i64,
}

/// A phone file waiting for backup, as Kotlin (or the CLI) describes it.
#[derive(Debug, Clone)]
pub struct LocalItem {
    /// MediaStore id (phone) or absolute path (CLI).
    pub local_id: String,
    pub name: String,
    pub size: u64,
    pub modified_at: i64,
    pub taken_at: Option<i64>,
    pub mime: Option<String>,
    pub source_dir: Option<String>,
}

#[derive(Debug, Clone)]
pub struct QueuedItem {
    pub item: LocalItem,
    pub attempts: u32,
}

#[derive(Debug, Clone, Default)]
pub struct QueueStats {
    pub pending: u64,
    pub pending_bytes: u64,
    pub failed: u64,
    pub done: u64,
    pub last_error: Option<String>,
}

#[derive(Debug, Clone, Default)]
pub struct ListFilter {
    pub kind: Option<MediaKind>,
    pub favorites_only: bool,
    pub device: Option<i64>,
    pub library_id: Option<i64>,
    /// Taken at or after this, in the photos' local time (ms, as if that time were UTC).
    pub taken_from: Option<i64>,
    /// Taken before this, in the photos' local time (ms, as if that time were UTC).
    pub taken_to: Option<i64>,
    /// The phone's own UTC offset in minutes, for photos with no offset of their own (most videos):
    /// their days and months are counted in the phone's time, as the phone shows them. None: UTC.
    pub local_tz: Option<i32>,
}

#[derive(Debug, Clone)]
pub struct MonthCount {
    pub key: String,
    pub count: u64,
}

#[derive(Debug, Clone)]
pub struct FolderView {
    pub dirs: Vec<FolderDir>,
    pub items: Vec<ItemSummary>,
}

#[derive(Debug, Clone)]
pub struct FolderDir {
    pub name: String,
    pub dir: String,
    pub count: u64,
    pub cover: Option<ItemSummary>,
}

const DAY_MS: i64 = 24 * 60 * 60 * 1000;

/// Items failed this many times are parked until the user retries.
pub const MAX_ATTEMPTS: u32 = 5;

pub struct Store {
    conn: Mutex<Connection>,
}

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

fn kind_code(k: MediaKind) -> i64 {
    match k {
        MediaKind::Image => 1,
        MediaKind::Video => 2,
    }
}

fn kind_from(c: i64) -> MediaKind {
    if c == 2 {
        MediaKind::Video
    } else {
        MediaKind::Image
    }
}

impl Store {
    pub fn open(path: &Path) -> Result<Self> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let conn = Connection::open(path)?;
        conn.pragma_update(None, "journal_mode", "WAL")?;
        conn.pragma_update(None, "synchronous", "NORMAL")?;
        // Pages kept in memory, up to 8 MB, which is most of a big library's listing. With SQLite's own
        // 2 MB, writing 45,000 photos went to the disk and back for nearly every one of them.
        conn.pragma_update(None, "cache_size", -8000)?;
        conn.execute_batch(SCHEMA)?;
        Ok(Self {
            conn: Mutex::new(conn),
        })
    }

    pub fn open_in_memory() -> Result<Self> {
        let conn = Connection::open_in_memory()?;
        conn.execute_batch(SCHEMA)?;
        Ok(Self {
            conn: Mutex::new(conn),
        })
    }

    fn c(&self) -> std::sync::MutexGuard<'_, Connection> {
        self.conn.lock().unwrap_or_else(|p| p.into_inner())
    }

    // --- key/value ----------------------------------------------------------

    pub fn get(&self, key: &str) -> Result<Option<String>> {
        Ok(self
            .c()
            .query_row("SELECT value FROM kv WHERE key = ?1", [key], |r| r.get(0))
            .optional()?)
    }

    pub fn set(&self, key: &str, value: &str) -> Result<()> {
        self.c().execute(
            "INSERT INTO kv(key, value) VALUES (?1, ?2) ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            params![key, value],
        )?;
        Ok(())
    }

    pub fn delete(&self, key: &str) -> Result<()> {
        self.c().execute("DELETE FROM kv WHERE key = ?1", [key])?;
        Ok(())
    }

    // --- hash cache ---------------------------------------------------------

    pub fn cached_hash(
        &self,
        local_id: &str,
        size: u64,
        modified_at: i64,
    ) -> Result<Option<String>> {
        Ok(self
            .c()
            .query_row(
                "SELECT hash FROM hash_cache WHERE local_id = ?1 AND size = ?2 AND modified_at = ?3",
                params![local_id, size as i64, modified_at],
                |r| r.get(0),
            )
            .optional()?)
    }

    pub fn put_hash(&self, local_id: &str, size: u64, modified_at: i64, hash: &str) -> Result<()> {
        self.c().execute(
            "INSERT INTO hash_cache(local_id, size, modified_at, hash) VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT(local_id) DO UPDATE SET size = excluded.size, modified_at = excluded.modified_at, hash = excluded.hash",
            params![local_id, size as i64, modified_at, hash],
        )?;
        Ok(())
    }

    pub fn forget_hash(&self, local_id: &str) -> Result<()> {
        self.c()
            .execute("DELETE FROM hash_cache WHERE local_id = ?1", [local_id])?;
        Ok(())
    }

    // --- queue --------------------------------------------------------------

    /// Adds items to the backup queue. Items whose current version is already backed up are skipped.
    /// Returns how many were queued.
    pub fn enqueue(&self, items: &[LocalItem]) -> Result<u64> {
        let mut conn = self.c();
        let tx = conn.transaction()?;
        let mut n = 0;
        {
            let mut already = tx.prepare(
                "SELECT 1 FROM hash_cache h JOIN done d ON d.local_id = h.local_id AND d.hash = h.hash
                 WHERE h.local_id = ?1 AND h.size = ?2 AND h.modified_at = ?3",
            )?;
            let mut ins = tx.prepare(
                "INSERT INTO queue(local_id, name, size, modified_at, taken_at, mime, source_dir, enqueued_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
                 ON CONFLICT(local_id) DO UPDATE SET name = excluded.name, size = excluded.size,
                   modified_at = excluded.modified_at, taken_at = excluded.taken_at, mime = excluded.mime,
                   source_dir = excluded.source_dir,
                   attempts = CASE WHEN queue.size != excluded.size OR queue.modified_at != excluded.modified_at
                                   THEN 0 ELSE queue.attempts END",
            )?;
            let now = now_ms();
            for it in items {
                let done: Option<i64> = already
                    .query_row(params![it.local_id, it.size as i64, it.modified_at], |r| {
                        r.get(0)
                    })
                    .optional()?;
                if done.is_some() {
                    continue;
                }
                ins.execute(params![
                    it.local_id,
                    it.name,
                    it.size as i64,
                    it.modified_at,
                    it.taken_at,
                    it.mime,
                    it.source_dir,
                    now
                ])?;
                n += 1;
            }
        }
        tx.commit()?;
        Ok(n)
    }

    /// Next items to back up, newest first (so today's photos land before an old backlog).
    pub fn next_batch(&self, limit: u32) -> Result<Vec<QueuedItem>> {
        let conn = self.c();
        let mut st = conn.prepare(
            "SELECT local_id, name, size, modified_at, taken_at, mime, source_dir, attempts FROM queue
             WHERE attempts < ?1 ORDER BY COALESCE(taken_at, modified_at) DESC LIMIT ?2",
        )?;
        let rows = st.query_map(params![MAX_ATTEMPTS, limit], |r| {
            Ok(QueuedItem {
                item: LocalItem {
                    local_id: r.get(0)?,
                    name: r.get(1)?,
                    size: r.get::<_, i64>(2)? as u64,
                    modified_at: r.get(3)?,
                    taken_at: r.get(4)?,
                    mime: r.get(5)?,
                    source_dir: r.get(6)?,
                },
                attempts: r.get(7)?,
            })
        })?;
        Ok(rows.collect::<Result<Vec<_>, _>>()?)
    }

    pub fn mark_done(&self, local_id: &str, hash: &str, rel_path: Option<&str>) -> Result<()> {
        let mut conn = self.c();
        let tx = conn.transaction()?;
        tx.execute(
            "INSERT INTO done(local_id, hash, rel_path, backed_up_at) VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT(local_id, hash) DO UPDATE SET rel_path = COALESCE(excluded.rel_path, done.rel_path)",
            params![local_id, hash, rel_path, now_ms()],
        )?;
        tx.execute("DELETE FROM queue WHERE local_id = ?1", [local_id])?;
        tx.execute("DELETE FROM uploads WHERE hash = ?1", [hash])?;
        tx.commit()?;
        Ok(())
    }

    pub fn mark_failed(&self, local_id: &str, error: &str) -> Result<()> {
        self.c().execute(
            "UPDATE queue SET attempts = attempts + 1, last_error = ?2 WHERE local_id = ?1",
            params![local_id, error],
        )?;
        Ok(())
    }

    /// The file disappeared from the phone before it was backed up: nothing left to do.
    pub fn drop_queued(&self, local_id: &str) -> Result<()> {
        self.c()
            .execute("DELETE FROM queue WHERE local_id = ?1", [local_id])?;
        Ok(())
    }

    /// Gives parked items another chance (the "Retry" button).
    pub fn retry_failed(&self) -> Result<u64> {
        Ok(self.c().execute(
            "UPDATE queue SET attempts = 0, last_error = NULL WHERE attempts > 0",
            [],
        )? as u64)
    }

    pub fn queue_stats(&self) -> Result<QueueStats> {
        let conn = self.c();
        let (pending, pending_bytes): (i64, i64) = conn.query_row(
            "SELECT COUNT(*), COALESCE(SUM(size), 0) FROM queue WHERE attempts < ?1",
            [MAX_ATTEMPTS],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )?;
        let failed: i64 = conn.query_row(
            "SELECT COUNT(*) FROM queue WHERE attempts >= ?1",
            [MAX_ATTEMPTS],
            |r| r.get(0),
        )?;
        let done: i64 = conn.query_row("SELECT COUNT(DISTINCT local_id) FROM done", [], |r| {
            r.get(0)
        })?;
        let last_error: Option<String> = conn
            .query_row(
                "SELECT last_error FROM queue WHERE last_error IS NOT NULL ORDER BY attempts DESC LIMIT 1",
                [],
                |r| r.get(0),
            )
            .optional()?;
        Ok(QueueStats {
            pending: pending as u64,
            pending_bytes: pending_bytes as u64,
            failed: failed as u64,
            done: done as u64,
            last_error,
        })
    }

    pub fn upload_id(&self, hash: &str) -> Result<Option<String>> {
        Ok(self
            .c()
            .query_row(
                "SELECT upload_id FROM uploads WHERE hash = ?1",
                [hash],
                |r| r.get(0),
            )
            .optional()?)
    }

    pub fn set_upload_id(&self, hash: &str, upload_id: &str) -> Result<()> {
        self.c().execute(
            "INSERT INTO uploads(hash, upload_id) VALUES (?1, ?2) ON CONFLICT(hash) DO UPDATE SET upload_id = excluded.upload_id",
            params![hash, upload_id],
        )?;
        Ok(())
    }

    /// For each item: is it backed up as it is now (this size and modified time)? Badges on the
    /// phone's own photos, and what "Free up space" offers: one edited since isn't on the PC.
    pub fn backed_up(&self, items: &[ItemVersion]) -> Result<Vec<bool>> {
        let conn = self.c();
        let mut st = conn.prepare(
            "SELECT EXISTS(SELECT 1 FROM done d JOIN hash_cache h ON h.local_id = d.local_id AND h.hash = d.hash
                           WHERE d.local_id = ?1 AND h.size = ?2 AND h.modified_at = ?3)",
        )?;
        items
            .iter()
            .map(|it| {
                Ok(
                    st.query_row(params![it.local_id, it.size as i64, it.modified_at], |r| {
                        r.get::<_, bool>(0)
                    })?,
                )
            })
            .collect()
    }

    /// Hash of an item's backed-up version, for "Free up space": only when that's the item as it
    /// is now. An edit saved over a photo since it was sent isn't on the PC, so it isn't freed.
    pub fn done_hash(&self, it: &ItemVersion) -> Result<Option<String>> {
        Ok(self
            .c()
            .query_row(
                "SELECT d.hash FROM done d JOIN hash_cache h ON h.local_id = d.local_id AND h.hash = d.hash
                 WHERE d.local_id = ?1 AND h.size = ?2 AND h.modified_at = ?3",
                params![it.local_id, it.size as i64, it.modified_at],
                |r| r.get(0),
            )
            .optional()?)
    }

    // --- listing copy -------------------------------------------------------

    pub fn apply_changes(&self, ch: &ChangesResponse) -> Result<()> {
        let mut conn = self.c();
        let tx = conn.transaction()?;
        if ch.reset {
            tx.execute("DELETE FROM items", [])?;
        }
        {
            upsert_items(&tx, &ch.items)?;
            let mut del = tx.prepare("DELETE FROM items WHERE uid = ?1")?;
            for uid in &ch.deleted {
                del.execute([uid])?;
            }
        }
        tx.execute(
            "INSERT INTO kv(key, value) VALUES ('listing_cache_id', ?1) ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            [&ch.cache_id],
        )?;
        tx.execute(
            "INSERT INTO kv(key, value) VALUES ('listing_seq', ?1) ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            [ch.next.to_string()],
        )?;
        tx.commit()?;
        Ok(())
    }

    /// Items as the server just gave them (one changed here: turned, say), ahead of the next sync.
    pub fn put_items(&self, items: &[ItemSummary]) -> Result<()> {
        upsert_items(&self.c(), items)
    }

    /// Drops items from the local listing copy (the server sends their tombstones later too).
    pub fn forget_items(&self, uids: &[String]) -> Result<()> {
        let c = self.c();
        for u in uids {
            c.execute("DELETE FROM items WHERE uid = ?1", [u])?;
        }
        Ok(())
    }

    pub fn set_favorite_local(&self, uid: &str, on: bool) -> Result<()> {
        self.c().execute(
            "UPDATE items SET favorite = ?2 WHERE uid = ?1",
            params![uid, on],
        )?;
        Ok(())
    }

    fn where_clause(f: &ListFilter) -> (String, Vec<rusqlite::types::Value>) {
        use rusqlite::types::Value;
        let mut w = vec!["1=1".to_string()];
        let mut p: Vec<Value> = vec![];
        if let Some(k) = f.kind {
            // As a number, not a parameter: only then does SQLite use the index of videos.
            w.push(format!("kind = {}", kind_code(k)));
        }
        if f.favorites_only {
            w.push("favorite = 1".into());
        }
        if let Some(d) = f.device {
            w.push(format!("origin_device = ?{}", p.len() + 1));
            p.push(Value::Integer(d));
        }
        if let Some(l) = f.library_id {
            w.push(format!("library_id = ?{}", p.len() + 1));
            p.push(Value::Integer(l));
        }
        // Local time, the way the month and day buckets count it.
        let fallback = f.local_tz.unwrap_or(0);
        if let Some(t) = f.taken_from {
            w.push(format!(
                "taken_at + COALESCE(tz, {fallback}) * 60000 >= ?{}",
                p.len() + 1
            ));
            p.push(Value::Integer(t));
        }
        if let Some(t) = f.taken_to {
            w.push(format!(
                "taken_at + COALESCE(tz, {fallback}) * 60000 < ?{}",
                p.len() + 1
            ));
            p.push(Value::Integer(t));
        }
        (w.join(" AND "), p)
    }

    pub fn item_count(&self, f: &ListFilter) -> Result<u64> {
        let (w, p) = Self::where_clause(f);
        let n: i64 = self.c().query_row(
            &format!("SELECT COUNT(*) FROM items WHERE {w}"),
            rusqlite::params_from_iter(p),
            |r| r.get(0),
        )?;
        Ok(n as u64)
    }

    /// Month buckets (`YYYY-MM`) in the photos' local time, newest first.
    pub fn month_counts(&self, f: &ListFilter) -> Result<Vec<MonthCount>> {
        self.buckets(f, "%Y-%m")
    }

    /// Day buckets (`YYYY-MM-DD`) in the photos' local time, newest first.
    pub fn day_counts(&self, f: &ListFilter) -> Result<Vec<MonthCount>> {
        self.buckets(f, "%Y-%m-%d")
    }

    /// The app waits for this to show the first photo, so it reads only the index `items_when`, and
    /// asks SQLite what a date is called once a day, not once a photo.
    fn buckets(&self, f: &ListFilter, fmt: &str) -> Result<Vec<MonthCount>> {
        let (w, p) = Self::where_clause(f);
        let fallback = f.local_tz.unwrap_or(0) as i64;
        let conn = self.c();
        let mut st = conn.prepare(&format!("SELECT taken_at, tz FROM items WHERE {w}"))?;
        let mut rows = st.query(rusqlite::params_from_iter(p))?;
        let mut days = std::collections::BTreeMap::<i64, u64>::new();
        while let Some(r) = rows.next()? {
            let tz: Option<i64> = r.get(1)?;
            let local = r.get::<_, i64>(0)? + tz.unwrap_or(fallback) * 60_000;
            *days.entry(local.div_euclid(DAY_MS)).or_default() += 1;
        }
        let mut name = conn.prepare("SELECT strftime(?1, ?2 * 86400, 'unixepoch')")?;
        let mut out: Vec<MonthCount> = vec![];
        for (day, count) in days.into_iter().rev() {
            let key: Option<String> = name.query_row(params![fmt, day], |r| r.get(0))?;
            let key = key.unwrap_or_default();
            match out.last_mut() {
                Some(last) if last.key == key => last.count += count,
                _ => out.push(MonthCount { key, count }),
            }
        }
        Ok(out)
    }

    pub fn items(&self, f: &ListFilter, offset: u64, limit: u32) -> Result<Vec<ItemSummary>> {
        let (w, mut p) = Self::where_clause(f);
        let n = p.len();
        p.push(rusqlite::types::Value::Integer(limit as i64));
        p.push(rusqlite::types::Value::Integer(offset as i64));
        let conn = self.c();
        let mut st = conn.prepare(&format!(
            "SELECT {COLS} FROM items WHERE {w} ORDER BY taken_at DESC, uid LIMIT ?{} OFFSET ?{}",
            n + 1,
            n + 2
        ))?;
        let rows = st.query_map(rusqlite::params_from_iter(p), row_to_item)?;
        Ok(rows.collect::<Result<Vec<_>, _>>()?)
    }

    /// The newest arrivals in the listing copy, newest first. Rows keep their rowid when they
    /// change, so this is the order the PC first sent them in: its own order on a fresh copy.
    pub fn recently_added(&self, f: &ListFilter, limit: u32) -> Result<Vec<ItemSummary>> {
        let (w, mut p) = Self::where_clause(f);
        let n = p.len();
        p.push(rusqlite::types::Value::Integer(limit as i64));
        let conn = self.c();
        let mut st = conn.prepare(&format!(
            "SELECT {COLS} FROM items WHERE {w} ORDER BY rowid DESC LIMIT ?{}",
            n + 1
        ))?;
        let rows = st.query_map(rusqlite::params_from_iter(p), row_to_item)?;
        Ok(rows.collect::<Result<Vec<_>, _>>()?)
    }

    /// "On this day": items taken on `month_day` ("MM-DD", in the photos' local time) in a year
    /// before `before_year`, newest first.
    /// `local_tz`: the phone's UTC offset in minutes, for items with none of their own (most videos).
    pub fn on_this_day(
        &self,
        month_day: &str,
        before_year: i32,
        local_tz: Option<i32>,
    ) -> Result<Vec<ItemSummary>> {
        let fallback = local_tz.unwrap_or(0); // an i32 of ours: safe to put in the SQL as it is
        let conn = self.c();
        let first: Option<i32> = conn.query_row(
            "SELECT CAST(strftime('%Y', MIN(taken_at) / 1000 - 86400, 'unixepoch') AS INTEGER) FROM items",
            [],
            |r| r.get(0),
        )?;
        // Each year's day through the index, a day wider at both ends for the photos' own time
        // zones, then their exact date.
        let mut st = conn.prepare(&format!(
            "SELECT {COLS} FROM items WHERE taken_at >= (strftime('%s', ?1) - 86400) * 1000
               AND taken_at < (strftime('%s', ?1) + 2 * 86400) * 1000
               AND strftime('%Y-%m-%d', (taken_at + COALESCE(tz, {fallback}) * 60000) / 1000, 'unixepoch') = ?1
             ORDER BY taken_at DESC, uid"
        ))?;
        let mut out = vec![];
        for year in (first.unwrap_or(before_year)..before_year).rev() {
            let rows = st.query_map([format!("{year:04}-{month_day}")], row_to_item)?;
            for r in rows {
                out.push(r?);
            }
        }
        Ok(out)
    }

    pub fn item(&self, uid: &str) -> Result<Option<ItemSummary>> {
        Ok(self
            .c()
            .query_row(
                &format!("SELECT {COLS} FROM items WHERE uid = ?1"),
                [uid],
                row_to_item,
            )
            .optional()?)
    }

    /// Folder view from the local copy: works offline. What's below the folder is counted, and each
    /// folder's newest photo found, in the index `items_place` alone; only the photos shown are read.
    pub fn folder(&self, library_id: i64, dir: &str) -> Result<FolderView> {
        let dir = dir.trim_matches('/');
        let prefix = if dir.is_empty() {
            String::new()
        } else {
            format!("{dir}/")
        };
        let conn = self.c();
        // In the order of paths what a folder holds comes in one piece, up to the one that would end
        // in '0' ('0' comes right after '/').
        let mut st = conn.prepare_cached(
            "SELECT rowid, path, taken_at FROM items WHERE library_id = ?1 AND path > ?2 AND (?2 = '' OR path < ?3)
             ORDER BY path",
        )?;
        let mut rows = st.query(params![library_id, prefix, format!("{dir}0")])?;
        // Each folder with how many it holds, and its newest photo (several when they're as new).
        struct Dir {
            name: String,
            count: u64,
            taken_at: i64,
            newest: Vec<i64>,
        }
        let mut dirs: Vec<Dir> = vec![];
        let mut here: Vec<i64> = vec![];
        while let Some(r) = rows.next()? {
            let (row, taken_at) = (r.get(0)?, r.get(2)?);
            let path = r.get_ref(1)?.as_str().map_err(rusqlite::Error::from)?;
            let Some((name, _)) = path[prefix.len()..].split_once('/') else {
                here.push(row);
                continue;
            };
            if dirs.last().is_none_or(|d| d.name != name) {
                dirs.push(Dir {
                    name: name.to_string(),
                    count: 0,
                    taken_at,
                    newest: vec![],
                });
            }
            let d = dirs.last_mut().expect("just made");
            d.count += 1;
            if taken_at > d.taken_at {
                d.taken_at = taken_at;
                d.newest.clear();
            }
            if taken_at == d.taken_at {
                d.newest.push(row);
            }
        }
        let mut one = conn.prepare_cached(&format!("SELECT {COLS} FROM items WHERE rowid = ?1"))?;
        let mut read = |rows: Vec<i64>| -> Result<Vec<ItemSummary>> {
            let mut items = vec![];
            for r in rows {
                items.push(one.query_row([r], row_to_item)?);
            }
            items.sort_by(|a, b| (b.taken_at, &a.uid).cmp(&(a.taken_at, &b.uid)));
            Ok(items)
        };
        let items = read(here)?;
        let mut views = vec![];
        for d in dirs {
            views.push(FolderDir {
                dir: format!("{prefix}{}", d.name),
                name: d.name,
                count: d.count,
                cover: read(d.newest)?.into_iter().next(),
            });
        }
        views.sort_by_cached_key(|d| d.name.to_lowercase());
        Ok(FolderView { dirs: views, items })
    }

    pub fn libraries_in_listing(&self) -> Result<Vec<i64>> {
        let conn = self.c();
        let mut st = conn.prepare("SELECT DISTINCT library_id FROM items ORDER BY library_id")?;
        let rows = st.query_map([], |r| r.get(0))?;
        Ok(rows.collect::<Result<Vec<_>, _>>()?)
    }

    pub fn reset_listing(&self) -> Result<()> {
        let conn = self.c();
        conn.execute("DELETE FROM items", [])?;
        conn.execute(
            "DELETE FROM kv WHERE key IN ('listing_cache_id', 'listing_seq')",
            [],
        )?;
        Ok(())
    }

    /// Forgets which photos went to which PC: for a phone now paired with a different server,
    /// which has none of them (so far as this phone knows). Content hashes stay: they say what
    /// the files are, wherever they go.
    pub fn reset_backups(&self) -> Result<()> {
        let mut conn = self.c();
        let tx = conn.transaction()?;
        tx.execute("DELETE FROM done", [])?;
        tx.execute("DELETE FROM uploads", [])?;
        tx.commit()?;
        Ok(())
    }
}

const COLS: &str = "uid, library_id, path, kind, taken_at, tz, width, height, size, duration_ms, thumbhash, thumb_v, mime, origin_device, favorite";

fn upsert_items(c: &rusqlite::Connection, items: &[ItemSummary]) -> Result<()> {
    let mut up = c.prepare_cached(
        "INSERT INTO items(uid, library_id, path, kind, taken_at, tz, width, height, size, duration_ms,
                           thumbhash, thumb_v, mime, origin_device, favorite)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15)
         ON CONFLICT(uid) DO UPDATE SET library_id = excluded.library_id, path = excluded.path,
           kind = excluded.kind, taken_at = excluded.taken_at, tz = excluded.tz, width = excluded.width,
           height = excluded.height, size = excluded.size, duration_ms = excluded.duration_ms,
           thumbhash = excluded.thumbhash, thumb_v = excluded.thumb_v, mime = excluded.mime,
           origin_device = excluded.origin_device, favorite = excluded.favorite",
    )?;
    for it in items {
        up.execute(params![
            it.uid,
            it.library_id,
            it.path,
            kind_code(it.kind),
            it.taken_at,
            it.tz,
            it.width,
            it.height,
            it.size as i64,
            it.duration_ms.map(|d| d as i64),
            it.thumbhash,
            it.thumb_v,
            it.mime,
            it.origin_device,
            it.favorite,
        ])?;
    }
    Ok(())
}

fn row_to_item(r: &rusqlite::Row<'_>) -> rusqlite::Result<ItemSummary> {
    Ok(ItemSummary {
        uid: r.get(0)?,
        library_id: r.get(1)?,
        path: r.get(2)?,
        kind: kind_from(r.get(3)?),
        taken_at: r.get(4)?,
        tz: r.get(5)?,
        width: r.get(6)?,
        height: r.get(7)?,
        size: r.get::<_, i64>(8)? as u64,
        duration_ms: r.get::<_, Option<i64>>(9)?.map(|d| d as u64),
        thumbhash: r.get(10)?,
        thumb_v: r.get(11)?,
        mime: r.get(12)?,
        origin_device: r.get(13)?,
        favorite: r.get(14)?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(id: &str, size: u64) -> LocalItem {
        LocalItem {
            local_id: id.into(),
            name: format!("{id}.jpg"),
            size,
            modified_at: 1000,
            taken_at: Some(1000),
            mime: Some("image/jpeg".into()),
            source_dir: Some("DCIM/Camera".into()),
        }
    }

    #[test]
    fn queue_skips_done_items_until_they_change() {
        let s = Store::open_in_memory().unwrap();
        assert_eq!(s.enqueue(&[item("a", 10), item("b", 20)]).unwrap(), 2);
        s.put_hash("a", 10, 1000, "h1").unwrap();
        s.mark_done("a", "h1", Some("2026/a.jpg")).unwrap();
        // Same version again: skipped.
        assert_eq!(s.enqueue(&[item("a", 10)]).unwrap(), 0);
        let v = |id: &str, size: u64| ItemVersion {
            local_id: id.into(),
            size,
            modified_at: 1000,
        };
        assert_eq!(
            s.backed_up(&[v("a", 10), v("b", 20)]).unwrap(),
            vec![true, false]
        );
        assert_eq!(s.done_hash(&v("a", 10)).unwrap().as_deref(), Some("h1"));
        // Edited (new size): queued again, and no longer counted as backed up, so "Free up
        // space" can't delete the edit while only the old version is on the PC.
        assert_eq!(s.enqueue(&[item("a", 11)]).unwrap(), 1);
        assert_eq!(s.backed_up(&[v("a", 11)]).unwrap(), vec![false]);
        assert_eq!(s.done_hash(&v("a", 11)).unwrap(), None);
        let touched = ItemVersion {
            modified_at: 2000,
            ..v("a", 10)
        };
        assert_eq!(s.backed_up(&[touched]).unwrap(), vec![false]);
        let st = s.queue_stats().unwrap();
        assert_eq!((st.pending, st.done), (2, 1));
    }

    #[test]
    fn failures_park_after_max_attempts() {
        let s = Store::open_in_memory().unwrap();
        s.enqueue(&[item("a", 10)]).unwrap();
        for _ in 0..MAX_ATTEMPTS {
            s.mark_failed("a", "boom").unwrap();
        }
        assert!(s.next_batch(10).unwrap().is_empty());
        assert_eq!(s.queue_stats().unwrap().failed, 1);
        s.retry_failed().unwrap();
        assert_eq!(s.next_batch(10).unwrap().len(), 1);
    }

    fn photo() -> ItemSummary {
        ItemSummary {
            uid: "u".into(),
            library_id: 1,
            path: "2020/a.jpg".into(),
            kind: MediaKind::Image,
            taken_at: 0,
            tz: None,
            width: 1,
            height: 1,
            size: 1,
            duration_ms: None,
            thumbhash: None,
            thumb_v: 1,
            mime: "image/jpeg".into(),
            origin_device: None,
            favorite: false,
        }
    }

    /// A listing of `n` made-up photos over 130 years (some before 1970), in all sorts of time zones.
    fn many(n: u64) -> Store {
        let s = Store::open_in_memory().unwrap();
        let mut x = 7u64;
        let mut next = move |below: u64| {
            x = x.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
            (x >> 33) % below
        };
        let items: Vec<ItemSummary> = (0..n)
            .map(|i| ItemSummary {
                uid: format!("u{i}"),
                library_id: 1 + next(2) as i64,
                path: format!("2020/{i}.jpg"),
                kind: MediaKind::Image,
                taken_at: next(130 * 366) as i64 * DAY_MS + next(DAY_MS as u64) as i64
                    - 60 * 366 * DAY_MS,
                tz: (next(3) > 0).then(|| next(27) as i32 * 60 - 720),
                width: 1,
                height: 1,
                size: 1,
                duration_ms: None,
                thumbhash: None,
                thumb_v: 1,
                mime: "image/jpeg".into(),
                origin_device: None,
                favorite: false,
            })
            .collect();
        s.put_items(&items).unwrap();
        s
    }

    /// The quick ways to count days and to find earlier years' photos say what SQLite's own date
    /// functions say of every photo.
    #[test]
    fn dates_are_what_sqlite_says() {
        let s = many(4000);
        for (tz, lib) in [(None, None), (Some(-360), Some(2)), (Some(840), None)] {
            let f = ListFilter {
                local_tz: tz,
                library_id: lib,
                ..Default::default()
            };
            let local = format!(
                "(taken_at + COALESCE(tz, {}) * 60000) / 1000.0, 'unixepoch'",
                tz.unwrap_or(0)
            );
            let lib = lib.map_or("1 = 1".into(), |l| format!("library_id = {l}"));
            let asked = |fmt: &str| -> Vec<(String, u64)> {
                let c = s.c();
                let mut st = c
                    .prepare(&format!(
                        "SELECT strftime('{fmt}', {local}) AS m, COUNT(*) FROM items WHERE {lib}
                         GROUP BY m ORDER BY m DESC"
                    ))
                    .unwrap();
                let rows = st.query_map([], |r| Ok((r.get(0)?, r.get::<_, i64>(1)? as u64)));
                rows.unwrap().map(|r| r.unwrap()).collect()
            };
            let ours = |v: Vec<MonthCount>| -> Vec<(String, u64)> {
                v.into_iter().map(|m| (m.key, m.count)).collect()
            };
            assert_eq!(ours(s.day_counts(&f).unwrap()), asked("%Y-%m-%d"));
            assert_eq!(ours(s.month_counts(&f).unwrap()), asked("%Y-%m"));
            for day in ["12-31", "01-01", "02-29", "06-15"] {
                let ours: Vec<String> = s
                    .on_this_day(day, 2026, tz)
                    .unwrap()
                    .into_iter()
                    .map(|i| i.uid)
                    .collect();
                let c = s.c();
                let mut st = c
                    .prepare(&format!(
                        "SELECT uid FROM items WHERE strftime('%m-%d', {local}) = ?1
                           AND CAST(strftime('%Y', {local}) AS INTEGER) < 2026 ORDER BY taken_at DESC, uid"
                    ))
                    .unwrap();
                let rows = st.query_map([day], |r| r.get(0)).unwrap();
                let asked: Vec<String> = rows.map(|r| r.unwrap()).collect();
                assert!(day == "02-29" || !asked.is_empty());
                assert_eq!(ours, asked, "{day} {tz:?}");
            }
        }
    }

    #[test]
    fn on_this_day_matches_the_local_date_in_earlier_years() {
        let s = Store::open_in_memory().unwrap();
        let mk = |uid: &str, t: i64, tz: i32| ItemSummary {
            uid: uid.into(),
            library_id: 1,
            path: format!("{uid}.jpg"),
            kind: MediaKind::Image,
            taken_at: t,
            tz: Some(tz),
            width: 1,
            height: 1,
            size: 1,
            duration_ms: None,
            thumbhash: None,
            thumb_v: 1,
            mime: "image/jpeg".into(),
            origin_device: None,
            favorite: false,
        };
        s.apply_changes(&ChangesResponse {
            cache_id: "c1".into(),
            reset: true,
            items: vec![
                mk("a", 1_732_960_800_000, 0),  // 2024-11-30 10:00
                mk("b", 1_764_541_800_000, 60), // 2025-11-30 23:30 local (22:30 UTC)
                mk("c", 1_764_545_400_000, 60), // 2025-12-01 00:30 local: the next day there
                mk("d", 1_796_025_600_000, 0),  // 2026-11-30: this year
                mk("e", 1_764_417_600_000, 0),  // 2025-11-29
            ],
            deleted: vec![],
            next: 5,
            more: false,
        })
        .unwrap();
        let uids: Vec<String> = s
            .on_this_day("11-30", 2026, None)
            .unwrap()
            .into_iter()
            .map(|i| i.uid)
            .collect();
        assert_eq!(uids, vec!["b", "a"]);

        // No offset of its own (a video), at 2025-12-01 03:00 UTC: Nov 30 for a phone at UTC-6.
        s.apply_changes(&ChangesResponse {
            cache_id: "c1".into(),
            reset: false,
            items: vec![ItemSummary {
                tz: None,
                ..mk("v", 1_764_558_000_000, 0)
            }],
            deleted: vec![],
            next: 6,
            more: false,
        })
        .unwrap();
        let day = |tz| -> Vec<String> {
            s.on_this_day("11-30", 2026, tz)
                .unwrap()
                .into_iter()
                .map(|i| i.uid)
                .collect()
        };
        assert!(day(Some(-360)).contains(&"v".to_string()));
        assert!(!day(None).contains(&"v".to_string()));
    }

    #[test]
    fn folder_view_groups_children() {
        let s = Store::open_in_memory().unwrap();
        let mk = |uid: &str, path: &str, t: i64| ItemSummary {
            uid: uid.into(),
            library_id: 1,
            path: path.into(),
            kind: MediaKind::Image,
            taken_at: t,
            tz: Some(0),
            width: 1,
            height: 1,
            size: 1,
            duration_ms: None,
            thumbhash: None,
            thumb_v: 1,
            mime: "image/jpeg".into(),
            origin_device: None,
            favorite: false,
        };
        s.apply_changes(&ChangesResponse {
            cache_id: "c1".into(),
            reset: true,
            items: vec![
                mk("1", "2026/a.jpg", 3),
                mk("2", "2026/Beach/b.jpg", 2),
                mk("3", "2026/Beach/c.jpg", 1),
                mk("4", "2025/d.jpg", 0),
            ],
            deleted: vec![],
            next: 4,
            more: false,
        })
        .unwrap();
        let root = s.folder(1, "").unwrap();
        assert_eq!(
            root.dirs
                .iter()
                .map(|d| d.name.as_str())
                .collect::<Vec<_>>(),
            vec!["2025", "2026"]
        );
        let y = s.folder(1, "2026").unwrap();
        assert_eq!(y.items.len(), 1);
        assert_eq!(y.dirs[0].count, 2);
        assert_eq!(
            s.month_counts(&ListFilter::default()).unwrap()[0].key,
            "1970-01"
        );
    }

    /// The quick way through the index shows what going through every photo shows, whatever folders
    /// are called and however many photos have the same date.
    #[test]
    fn a_folder_shows_what_every_photo_says() {
        let s = many(0);
        let dirs = [
            "",
            "Trip/",
            "Trip 2/",
            "Trip-1/",
            "Trip0/",
            "trip/",
            "Trip/Day 1/",
            "Trip/Day 10/",
            "Trip/Day 1/Best/",
            "100%/",
            "100_/",
            "Köln/",
            "Köln/Dom/",
            "Cumpleaños/",
            "\u{1F600}/",
            "\u{1F600}/\u{1F3D6}/",
            "A/",
            "a/",
            "z/",
            "2024/",
            "2024/07/",
        ];
        let mut items = vec![];
        for (d, dir) in dirs.iter().enumerate() {
            for n in 0..7u64 {
                items.push(ItemSummary {
                    uid: format!(
                        "{:x}",
                        (d as u64 * 7 + n).wrapping_mul(0x9E37_79B9_7F4A_7C15)
                    ),
                    library_id: 1 + n as i64 % 2,
                    path: format!("{dir}IMG_{n}.jpg"),
                    taken_at: (d as i64 + n as i64) / 3 % 5, // many at the same moment
                    ..photo()
                });
            }
        }
        s.put_items(&items).unwrap();
        let every = |lib: i64, dir: &str| -> (Vec<(String, u64, String)>, Vec<String>) {
            let mut all: Vec<_> = items.iter().filter(|i| i.library_id == lib).collect();
            all.sort_by_key(|i| (std::cmp::Reverse(i.taken_at), &i.uid));
            let mut dirs: Vec<(String, u64, String)> = vec![];
            let mut here = vec![];
            for i in all {
                let below = match dir {
                    "" => Some(i.path.as_str()),
                    _ => i.path.strip_prefix(dir).and_then(|p| p.strip_prefix('/')),
                };
                match below.map(|p| p.split_once('/')) {
                    None => {}
                    Some(None) => here.push(i.uid.clone()),
                    Some(Some((name, _))) => match dirs.iter_mut().find(|d| d.0 == name) {
                        Some(d) => d.1 += 1,
                        None => dirs.push((name.into(), 1, i.uid.clone())),
                    },
                }
            }
            dirs.sort_by(|a, b| (a.0.to_lowercase(), &a.0).cmp(&(b.0.to_lowercase(), &b.0)));
            (dirs, here)
        };
        for lib in [1, 2, 3] {
            for dir in dirs
                .iter()
                .chain(&["Tri", "Nothing/", "IMG_1.jpg/", "/Trip/"])
            {
                let dir = dir.trim_end_matches('/');
                let v = s.folder(lib, dir).unwrap();
                let shown = v.dirs.iter().map(|d| {
                    let at = if dir.is_empty() {
                        d.name.clone()
                    } else {
                        format!("{}/{}", dir.trim_matches('/'), d.name)
                    };
                    assert_eq!(d.dir, at);
                    (d.name.clone(), d.count, d.cover.clone().unwrap().uid)
                });
                let here: Vec<_> = v.items.iter().map(|i| i.uid.clone()).collect();
                assert_eq!(
                    (shown.collect(), here),
                    every(lib, dir.trim_matches('/')),
                    "{lib} {dir}"
                );
            }
        }
    }

    /// Hearts and videos are found by indexes of their own, not by reading every photo.
    #[test]
    fn hearts_and_videos_have_their_own_indexes() {
        let s = many(10);
        for (f, index) in [
            (
                ListFilter {
                    favorites_only: true,
                    ..Default::default()
                },
                "items_hearts",
            ),
            (
                ListFilter {
                    kind: Some(MediaKind::Video),
                    ..Default::default()
                },
                "items_videos",
            ),
        ] {
            let (w, _) = Store::where_clause(&f);
            for sql in [
                format!("SELECT {COLS} FROM items WHERE {w} ORDER BY taken_at DESC, uid LIMIT 9"),
                format!("SELECT taken_at, tz FROM items WHERE {w}"),
                format!("SELECT COUNT(*) FROM items WHERE {w}"),
            ] {
                let c = s.c();
                let mut st = c.prepare(&format!("EXPLAIN QUERY PLAN {sql}")).unwrap();
                let plan = st.query_map([], |r| r.get::<_, String>(3)).unwrap();
                let plan: Vec<_> = plan.map(|p| p.unwrap()).collect();
                assert!(
                    plan.len() == 1 && plan[0].contains(index),
                    "{sql}: {plan:?}"
                );
            }
        }
    }

    #[test]
    fn days_year_range_and_arrival_order() {
        let s = Store::open_in_memory().unwrap();
        let mk = |uid: &str, t: i64, tz: i32| ItemSummary {
            uid: uid.into(),
            library_id: 1,
            path: format!("{uid}.jpg"),
            kind: MediaKind::Image,
            taken_at: t,
            tz: Some(tz),
            width: 1,
            height: 1,
            size: 1,
            duration_ms: None,
            thumbhash: None,
            thumb_v: 1,
            mime: "image/jpeg".into(),
            origin_device: None,
            favorite: false,
        };
        let sync = |items: Vec<ItemSummary>, reset: bool| {
            s.apply_changes(&ChangesResponse {
                cache_id: "c1".into(),
                reset,
                items,
                deleted: vec![],
                next: 1,
                more: false,
            })
            .unwrap()
        };
        sync(
            vec![
                mk("old", 1_732_960_800_000, 0),   // 2024-11-30 10:00
                mk("late", 1_764_541_800_000, 60), // 2025-11-30 23:30 local
                mk("next", 1_764_545_400_000, 60), // 2025-12-01 00:30 local
            ],
            true,
        );
        sync(vec![mk("new", 1_764_417_600_000, 0)], false); // 2025-11-29, arrives last
        sync(vec![mk("old", 1_732_960_800_000, 0)], false); // changed: keeps its place

        let days: Vec<(String, u64)> = s
            .day_counts(&ListFilter::default())
            .unwrap()
            .into_iter()
            .map(|d| (d.key, d.count))
            .collect();
        assert_eq!(
            days,
            vec![
                ("2025-12-01".into(), 1),
                ("2025-11-30".into(), 1),
                ("2025-11-29".into(), 1),
                ("2024-11-30".into(), 1)
            ]
        );

        // No offset of its own (a video): counted in the phone's time when the phone says what that is.
        sync(
            vec![ItemSummary {
                tz: None,
                ..mk("video", 1_764_558_000_000, 0)
            }], // 2025-12-01 03:00 UTC
            false,
        );
        let cst = ListFilter {
            local_tz: Some(-360),
            ..Default::default()
        };
        assert!(
            s.day_counts(&cst)
                .unwrap()
                .iter()
                .any(|d| d.key == "2025-11-30" && d.count == 2)
        );
        assert!(
            s.day_counts(&ListFilter::default())
                .unwrap()
                .iter()
                .any(|d| d.key == "2025-12-01" && d.count == 2)
        );
        s.forget_items(&["video".to_string()]).unwrap();

        // 2025 in local time: 1_735_689_600_000 = 2025-01-01, 1_767_225_600_000 = 2026-01-01.
        let y2025 = ListFilter {
            taken_from: Some(1_735_689_600_000),
            taken_to: Some(1_767_225_600_000),
            ..Default::default()
        };
        assert_eq!(s.item_count(&y2025).unwrap(), 3);

        let order: Vec<String> = s
            .recently_added(&ListFilter::default(), 10)
            .unwrap()
            .into_iter()
            .map(|i| i.uid)
            .collect();
        assert_eq!(order, vec!["new", "next", "late", "old"]);
    }
}
