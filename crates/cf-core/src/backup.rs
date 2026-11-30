//! The backup engine: hash once, ask the server what it lacks, upload in resumable chunks,
//! and mark an item backed up only after the server confirms the commit.

use std::io::{Read, Seek, SeekFrom};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use cf_proto::{CheckItem, CheckStatus, MAX_CHUNK, UploadStart, codes};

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

pub struct Engine<'a> {
    pub client: &'a Client,
    pub store: &'a Store,
    pub opener: Arc<dyn FileOpener>,
    pub listener: Arc<dyn BackupListener>,
    pub cancel: &'a AtomicBool,
}

struct Run {
    progress: Progress,
    summary: BackupSummary,
}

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
        let mut skip = std::collections::HashSet::<String>::new();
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

            // 3. Upload what's missing.
            run.progress.phase = Phase::Uploading;
            for (q, h) in need {
                self.check_cancel()?;
                run.progress.current = Some(q.item.name.clone());
                self.emit(run);
                match self.upload_one(&q, &h, run).await {
                    Ok(rel) => {
                        self.store.mark_done(&q.item.local_id, &h, Some(&rel))?;
                        run.summary.uploaded += 1;
                    }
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
                        run.summary.failed += 1;
                    }
                }
                run.progress.done += 1;
                self.emit(run);
            }
        }
    }

    async fn hash_item(&self, local_id: &str) -> Result<(String, u64)> {
        let file = self.opener.open(local_id)?;
        tokio::task::spawn_blocking(move || crate::hash::hash_reader(file))
            .await
            .map_err(|e| CoreError::Other(e.to_string()))?
    }

    async fn upload_one(&self, q: &QueuedItem, hash: &str, run: &mut Run) -> Result<String> {
        let it = &q.item;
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
        let base_bytes = run.progress.bytes_done;
        let mut file = self.opener.open(&it.local_id)?;
        while offset < it.size {
            self.check_cancel()?;
            let len = chunk.min(it.size - offset) as usize;
            let (f, buf) = read_at(file, offset, len).await?;
            file = f;
            let mut attempt = 0;
            let next = loop {
                match self
                    .client
                    .upload_chunk(&state.upload_id, offset, buf.clone())
                    .await
                {
                    Ok(s) => break s.offset,
                    Err(e) if e.is(codes::OFFSET_MISMATCH) => {
                        let server = e_offset(&e).ok_or(e)?;
                        break server;
                    }
                    Err(CoreError::Network(m)) if attempt < NETWORK_RETRIES => {
                        attempt += 1;
                        tracing::warn!("chunk retry {attempt}: {m}");
                        tokio::time::sleep(backoff(attempt)).await;
                    }
                    Err(e) => return Err(e),
                }
            };
            offset = next;
            run.progress.bytes_done = base_bytes + offset;
            self.emit(run);
        }
        let commit = self
            .retrying(|| self.client.upload_commit(&state.upload_id))
            .await?;
        run.progress.bytes_done = base_bytes + it.size;
        run.summary.bytes_uploaded += it.size - state.offset.min(it.size);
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

fn backoff(attempt: u32) -> Duration {
    Duration::from_millis(500 * 2u64.pow(attempt.min(6)))
}

fn e_offset(e: &CoreError) -> Option<u64> {
    match e {
        CoreError::Api {
            detail: Some(d), ..
        } => d.get("offset").and_then(|v| v.as_u64()),
        _ => None,
    }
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
