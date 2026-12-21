//! The backup engine: hash once, ask the server what it lacks, upload in resumable chunks,
//! and mark an item backed up only after the server confirms the commit.

use std::collections::HashSet;
use std::io::{Read, Seek, SeekFrom};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use bytes::Bytes;
use cf_proto::{CheckItem, CheckStatus, MAX_CHUNK, UploadStart, codes};
use futures::StreamExt;

use crate::client::Client;
use crate::error::{CoreError, Result};
use crate::store::{QueuedItem, Store};

/// Opens a local file for reading. Kotlin hands over a MediaStore file descriptor; the CLI opens a path.
pub trait FileOpener: Send + Sync {
    fn open(&self, local_id: &str) -> Result<std::fs::File>;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Phase {
    Hashing,
    Checking,
    Uploading,
    Done,
}

#[derive(Debug, Clone)]
pub struct Progress {
    pub phase: Phase,
    /// Items finished this run (backed up, already there, or given up on).
    pub done: u64,
    /// Items in the queue when the run started.
    pub total: u64,
    pub bytes_done: u64,
    pub bytes_total: u64,
    pub current: Option<String>,
}

pub trait BackupListener: Send + Sync {
    fn on_progress(&self, p: Progress);
}

#[derive(Debug, Clone, Default)]
pub struct BackupSummary {
    pub uploaded: u64,
    pub already_there: u64,
    pub failed: u64,
    pub bytes_uploaded: u64,
    pub remaining: u64,
    /// Set when the run stopped early: drive missing, disk full, cancelled, ...
    pub stopped_reason: Option<String>,
}

const BATCH: u32 = 200;
const NETWORK_RETRIES: u32 = 4;
/// Photos sent at the same time. Most of a photo's time is waiting, for the network and for the PC
/// to check it and put it away, so a few at once take a fraction of the time one by one does.
const AT_ONCE: usize = 3;

pub struct Engine<'a> {
    pub client: &'a Client,
    pub store: &'a Store,
    pub opener: Arc<dyn FileOpener>,
    pub listener: Arc<dyn BackupListener>,
    pub cancel: &'a AtomicBool,
}

/// How much of a file goes in one piece. A piece counts once all of it has arrived: on a connection
/// that keeps dropping, big ones may never get through; on a good one, small ones waste time.
#[derive(Debug, Clone, Copy)]
struct Piece(u64);

impl Piece {
    const FIRST: Piece = Piece(2 * 1024 * 1024);
    const SMALLEST: u64 = 256 * 1024;

    fn arrived(&mut self, took: Duration) {
        if took < Duration::from_secs(2) {
            self.0 = (self.0 * 2).min(MAX_CHUNK);
        } else if took > Duration::from_secs(15) {
            self.lost();
        }
    }

    fn lost(&mut self) {
        self.0 = (self.0 / 2).max(Self::SMALLEST);
    }
}

struct Run {
    progress: Progress,
    summary: BackupSummary,
    piece: Piece,
}

/// The run as the uploads going on at the same time share it.
type Shared<'r> = Mutex<&'r mut Run>;

impl Engine<'_> {
    pub async fn run(&self) -> Result<BackupSummary> {
        let stats = self.store.queue_stats()?;
        let mut run = Run {
            progress: Progress {
                phase: Phase::Hashing,
                done: 0,
                total: stats.pending,
                bytes_done: 0,
                bytes_total: stats.pending_bytes,
                current: None,
            },
            summary: BackupSummary::default(),
            piece: Piece::FIRST,
        };
        self.emit(&run);
        let result = self.run_inner(&mut run).await;
        run.summary.remaining = self.store.queue_stats().map(|s| s.pending).unwrap_or(0);
        match result {
            Ok(()) => {}
            Err(CoreError::Cancelled) => {
                run.summary.stopped_reason = Some("Stopped before finishing.".into())
            }
            Err(e) if e.pauses_backup() => run.summary.stopped_reason = Some(e.to_string()),
            Err(e) => return Err(e),
        }
        run.progress.phase = Phase::Done;
        run.progress.current = None;
        self.emit(&run);
        Ok(run.summary)
    }

    fn emit(&self, run: &Run) {
        self.listener.on_progress(run.progress.clone());
    }

    fn check_cancel(&self) -> Result<()> {
        if self.cancel.load(Ordering::Relaxed) {
            Err(CoreError::Cancelled)
        } else {
            Ok(())
        }
    }

    async fn run_inner(&self, run: &mut Run) -> Result<()> {
        // Items that error this run are skipped for the rest of it, so one bad file can't spin forever.
        let mut skip = HashSet::<String>::new();
        loop {
            self.check_cancel()?;
            let batch: Vec<QueuedItem> = self
                .store
                .next_batch(BATCH + skip.len() as u32)?
                .into_iter()
                .filter(|q| !skip.contains(&q.item.local_id))
                .take(BATCH as usize)
                .collect();
            if batch.is_empty() {
                return Ok(());
            }

            // 1. Hash (cached against id + size + modified time).
            run.progress.phase = Phase::Hashing;
            let mut hashed = Vec::with_capacity(batch.len());
            for q in batch {
                self.check_cancel()?;
                let it = &q.item;
                if let Some(h) = self
                    .store
                    .cached_hash(&it.local_id, it.size, it.modified_at)?
                {
                    hashed.push((q, h));
                    continue;
                }
                run.progress.current = Some(it.name.clone());
                self.emit(run);
                match self.hash_item(&it.local_id).await {
                    Ok((h, size)) => {
                        self.store
                            .put_hash(&it.local_id, it.size, it.modified_at, &h)?;
                        let mut q = q;
                        q.item.size = size;
                        hashed.push((q, h));
                    }
                    Err(CoreError::Gone(_)) => {
                        self.store.drop_queued(&it.local_id)?;
                        run.progress.done += 1;
                    }
                    Err(e) => {
                        self.store.mark_failed(&it.local_id, &e.to_string())?;
                        skip.insert(it.local_id.clone());
                        run.summary.failed += 1;
                        run.progress.done += 1;
                    }
                }
            }

            // 2. Ask the server which ones it lacks.
            run.progress.phase = Phase::Checking;
            self.emit(run);
            let items: Vec<CheckItem> = hashed
                .iter()
                .map(|(q, h)| CheckItem {
                    hash: h.clone(),
                    size: q.item.size,
                    name: q.item.name.clone(),
                    taken_at: q.item.taken_at,
                    local_id: q.item.local_id.clone(),
                })
                .collect();
            let resp = self.retrying(|| self.client.check(items.clone())).await?;
            let mut need = vec![];
            for (q, h) in hashed {
                let r = resp
                    .results
                    .iter()
                    .find(|r| r.local_id == q.item.local_id && r.hash == h);
                match r.map(|r| (r.status, r.rel_path.clone())) {
                    Some((CheckStatus::Have, rel)) => {
                        self.store.mark_done(&q.item.local_id, &h, rel.as_deref())?;
                        run.summary.already_there += 1;
                        run.progress.done += 1;
                        run.progress.bytes_done += q.item.size;
                    }
                    _ => need.push((q, h)),
                }
            }
            self.emit(run);

            // 3. Upload what's missing, a few at once. Of two alike (a copy in another folder) one
            //    goes: the next round finds the PC has the other.
            run.progress.phase = Phase::Uploading;
            let mut going = HashSet::new();
            need.retain(|(_, h)| going.insert(h.clone()));
            let shared: Shared = Mutex::new(run);
            let mut uploads = futures::stream::iter(need)
                .map(|(q, h)| async {
                    let r = self.upload_one(&q, &h, &shared).await;
                    (q, h, r)
                })
                .buffer_unordered(AT_ONCE);
            // Leaving early (paused, cancelled, no network) lets go of the others too: they carry on
            // from what the PC has.
            while let Some((q, h, r)) = uploads.next().await {
                let mut failed = false;
                match r {
                    Ok(rel) => self.store.mark_done(&q.item.local_id, &h, Some(&rel))?,
                    Err(e)
                        if e.pauses_backup()
                            || matches!(e, CoreError::Cancelled)
                            || e.is_unauthorized() =>
                    {
                        return Err(e);
                    }
                    Err(e @ (CoreError::Network(_) | CoreError::Untrusted(_))) => return Err(e),
                    Err(CoreError::Gone(_)) => self.store.drop_queued(&q.item.local_id)?,
                    Err(e) => {
                        if e.is(codes::HASH_MISMATCH) {
                            // The file changed after hashing; hash it again next time.
                            self.store.forget_hash(&q.item.local_id)?;
                        }
                        self.store.mark_failed(&q.item.local_id, &e.to_string())?;
                        skip.insert(q.item.local_id.clone());
                        failed = true;
                    }
                }
                self.note(&shared, |run| {
                    run.progress.done += 1;
                    run.summary.failed += u64::from(failed);
                });
            }
        }
    }

    /// Changes the shared run and tells the listener.
    fn note(&self, run: &Shared<'_>, change: impl FnOnce(&mut Run)) {
        let now = with(run, |run| {
            change(run);
            run.progress.clone()
        });
        self.listener.on_progress(now);
    }

    async fn hash_item(&self, local_id: &str) -> Result<(String, u64)> {
        let file = self.opener.open(local_id)?;
        tokio::task::spawn_blocking(move || crate::hash::hash_reader(file))
            .await
            .map_err(|e| CoreError::Other(e.to_string()))?
    }

    async fn upload_one(&self, q: &QueuedItem, hash: &str, run: &Shared<'_>) -> Result<String> {
        self.check_cancel()?;
        let it = &q.item;
        self.note(run, |run| run.progress.current = Some(it.name.clone()));
        let start = UploadStart {
            hash: hash.to_string(),
            size: it.size,
            name: it.name.clone(),
            taken_at: it.taken_at,
            modified_at: Some(it.modified_at),
            mime: it.mime.clone(),
            local_id: it.local_id.clone(),
            source_dir: it.source_dir.clone(),
        };
        let state = self.retrying(|| self.client.upload_start(&start)).await?;
        self.store.set_upload_id(hash, &state.upload_id)?;
        let chunk = state.chunk_size.clamp(64 * 1024, MAX_CHUNK);
        let mut offset = state.offset;
        // Bytes of this file counted as done so far.
        let mut counted = 0;
        let mut count = |now: u64| {
            self.note(run, |run| {
                run.progress.bytes_done = (run.progress.bytes_done + now).saturating_sub(counted);
            });
            counted = now;
        };
        let mut file = self.opener.open(&it.local_id)?;
        while offset < it.size {
            self.check_cancel()?;
            let len = with(run, |run| run.piece.0)
                .min(chunk)
                .min(it.size - offset);
            let (f, buf) = read_at(file, offset, len as usize).await?;
            file = f;
            let mut buf = Bytes::from(buf);
            let mut attempt = 0;
            let next = loop {
                let began = Instant::now();
                match self
                    .client
                    .upload_chunk(&state.upload_id, offset, buf.clone())
                    .await
                {
                    Ok(s) => {
                        with(run, |run| run.piece.arrived(began.elapsed()));
                        break s.offset;
                    }
                    Err(e) if e.is(codes::OFFSET_MISMATCH) => {
                        let server = e.server_offset().ok_or(e)?;
                        break server;
                    }
                    Err(CoreError::Network(m)) if attempt < NETWORK_RETRIES => {
                        attempt += 1;
                        tracing::warn!("chunk retry {attempt}: {m}");
                        let less = with(run, |run| {
                            run.piece.lost();
                            run.piece.0
                        });
                        buf.truncate(less as usize);
                        tokio::time::sleep(backoff(attempt)).await;
                    }
                    Err(e) => return Err(e),
                }
            };
            offset = next;
            count(offset);
        }
        let commit = self
            .retrying(|| self.client.upload_commit(&state.upload_id))
            .await?;
        count(it.size);
        self.note(run, |run| {
            run.summary.uploaded += 1;
            run.summary.bytes_uploaded += it.size - state.offset.min(it.size);
        });
        Ok(commit.rel_path)
    }

    /// Retries transient network failures with backoff.
    async fn retrying<T, F, Fut>(&self, mut f: F) -> Result<T>
    where
        F: FnMut() -> Fut,
        Fut: std::future::Future<Output = Result<T>>,
    {
        let mut attempt = 0;
        loop {
            match f().await {
                Err(CoreError::Network(m)) if attempt < NETWORK_RETRIES => {
                    attempt += 1;
                    tracing::warn!("retry {attempt}: {m}");
                    self.check_cancel()?;
                    tokio::time::sleep(backoff(attempt)).await;
                }
                other => return other,
            }
        }
    }
}

fn with<T>(run: &Shared<'_>, f: impl FnOnce(&mut Run) -> T) -> T {
    f(&mut run.lock().unwrap_or_else(|p| p.into_inner()))
}

fn backoff(attempt: u32) -> Duration {
    Duration::from_millis(500 * 2u64.pow(attempt.min(6)))
}

async fn read_at(
    mut file: std::fs::File,
    offset: u64,
    len: usize,
) -> Result<(std::fs::File, Vec<u8>)> {
    tokio::task::spawn_blocking(move || -> Result<(std::fs::File, Vec<u8>)> {
        file.seek(SeekFrom::Start(offset))?;
        let mut buf = vec![0u8; len];
        file.read_exact(&mut buf)?;
        Ok((file, buf))
    })
    .await
    .map_err(|e| CoreError::Other(e.to_string()))?
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pieces_fit_the_connection() {
        let [quick, fair, slow] = [0, 5, 20].map(Duration::from_secs);
        let mut p = Piece::FIRST;
        for _ in 0..5 {
            p.arrived(quick);
        }
        assert_eq!(p.0, MAX_CHUNK);
        p.arrived(fair);
        assert_eq!(p.0, MAX_CHUNK);
        p.arrived(slow);
        assert_eq!(p.0, MAX_CHUNK / 2);
        for _ in 0..10 {
            p.lost();
        }
        assert_eq!(p.0, Piece::SMALLEST);
    }
}
