//! Small SQLite pool: one writer, a few readers (WAL), run on the blocking thread pool.

use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use anyhow::{Context, Result};
use rusqlite::{Connection, OpenFlags};

pub struct Db {
    write: Mutex<Connection>,
    reads: Vec<Mutex<Connection>>,
    next: AtomicUsize,
}

/// Run on every new connection (e.g. ATTACH another database).
pub type Init<'a> = &'a dyn Fn(&Connection) -> Result<()>;

impl Db {
    /// Opens the database, applies `migrations` (index = user_version), and opens `readers` read connections.
    pub fn open(
        path: &Path,
        migrations: &[&str],
        readers: usize,
        durable: bool,
        init: Option<Init<'_>>,
    ) -> Result<Arc<Db>> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).with_context(|| format!("create {}", dir.display()))?;
        }
        let open = |flags: OpenFlags| -> Result<Connection> {
            let c = Connection::open_with_flags(path, flags | OpenFlags::SQLITE_OPEN_URI)
                .with_context(|| format!("open {}", path.display()))?;
            c.busy_timeout(Duration::from_secs(10))?;
            c.pragma_update(None, "journal_mode", "WAL")?;
            c.pragma_update(None, "synchronous", if durable { "FULL" } else { "NORMAL" })?;
            c.pragma_update(None, "foreign_keys", "ON")?;
            c.pragma_update(None, "temp_store", "MEMORY")?;
            Ok(c)
        };
        let mut w = open(OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_CREATE)?;
        // Pages kept in memory, up to 8 MB. With SQLite's own 2 MB, writing an album of 45,000 photos
        // went to the disk and back for nearly every one: 12 seconds, not 2, and nobody else can write.
        w.pragma_update(None, "cache_size", -8000)?;
        migrate(&mut w, migrations)?;
        if let Some(f) = init {
            f(&w)?;
        }
        let mut reads = Vec::with_capacity(readers);
        for _ in 0..readers {
            let r = open(OpenFlags::SQLITE_OPEN_READ_WRITE)?;
            r.pragma_update(None, "query_only", "ON")?;
            if let Some(f) = init {
                f(&r)?;
            }
            reads.push(Mutex::new(r));
        }
        Ok(Arc::new(Db {
            write: Mutex::new(w),
            reads,
            next: AtomicUsize::new(0),
        }))
    }

    /// Runs `f` with the write connection on a blocking thread.
    pub async fn write<T, F>(self: &Arc<Self>, f: F) -> Result<T>
    where
        T: Send + 'static,
        F: FnOnce(&mut Connection) -> Result<T> + Send + 'static,
    {
        let db = self.clone();
        tokio::task::spawn_blocking(move || {
            let mut c = db.write.lock().unwrap_or_else(|p| p.into_inner());
            f(&mut c)
        })
        .await?
    }

    /// Runs `f` with a read connection on a blocking thread.
    pub async fn read<T, F>(self: &Arc<Self>, f: F) -> Result<T>
    where
        T: Send + 'static,
        F: FnOnce(&Connection) -> Result<T> + Send + 'static,
    {
        let db = self.clone();
        tokio::task::spawn_blocking(move || db.read_blocking(f)).await?
    }

    pub fn read_blocking<T>(&self, f: impl FnOnce(&Connection) -> Result<T>) -> Result<T> {
        if self.reads.is_empty() {
            let c = self.write.lock().unwrap_or_else(|p| p.into_inner());
            return f(&c);
        }
        // Prefer an idle reader; otherwise wait on the next one in turn.
        for r in &self.reads {
            if let Ok(c) = r.try_lock() {
                return f(&c);
            }
        }
        let i = self.next.fetch_add(1, Ordering::Relaxed) % self.reads.len();
        let c = self.reads[i].lock().unwrap_or_else(|p| p.into_inner());
        f(&c)
    }

    pub fn write_blocking<T>(&self, f: impl FnOnce(&mut Connection) -> Result<T>) -> Result<T> {
        let mut c = self.write.lock().unwrap_or_else(|p| p.into_inner());
        f(&mut c)
    }
}

fn migrate(c: &mut Connection, migrations: &[&str]) -> Result<()> {
    let have: i64 = c.query_row("PRAGMA user_version", [], |r| r.get(0))?;
    for (i, sql) in migrations.iter().enumerate().skip(have as usize) {
        let tx = c.transaction()?;
        tx.execute_batch(sql)
            .with_context(|| format!("migration {}", i + 1))?;
        tx.pragma_update(None, "user_version", (i + 1) as i64)?;
        tx.commit()?;
        tracing::info!("database migrated to version {}", i + 1);
    }
    Ok(())
}

pub fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

/// Comma-separated integer list for `IN (...)` clauses (integers only, so safe to inline).
pub fn id_list(ids: &[i64]) -> String {
    if ids.is_empty() {
        return "NULL".into();
    }
    ids.iter()
        .map(|i| i.to_string())
        .collect::<Vec<_>>()
        .join(",")
}
