//! Server side of the worker protocol: a fixed number of lazily spawned worker processes.

use std::path::PathBuf;
use std::process::Stdio;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use anyhow::{Context, Result, bail};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::process::{Child, ChildStdin, ChildStdout, Command};
use tokio::sync::{Semaphore, oneshot};

use crate::worker::{Request, Response};

/// Longest accepted reply line; a compromised worker cannot balloon server memory.
const MAX_REPLY: u64 = 1 << 20;
/// How long a request goes on once nobody waits for it.
const PATIENCE: Duration = Duration::from_secs(5);

/// Up to `workers` child processes (`program args…`, e.g. `cloudform.exe worker`), spawned on
/// demand, one request at a time each. On Windows every worker runs in its own Job Object with a
/// memory limit for the worker plus its ffmpeg children; closing the job kills them all.
/// A worker that times out, crashes or replies garbage is killed; the next call spawns a fresh one.
/// Clones share the workers.
#[derive(Clone)]
pub struct WorkerPool {
    slots: Arc<Semaphore>,
    crew: Arc<Crew>,
}

struct Crew {
    program: PathBuf,
    args: Vec<String>,
    mem_limit_mb: u64,
    timeout: Duration,
    idle: Mutex<Vec<Worker>>,
}

impl WorkerPool {
    /// `mem_limit_mb == 0` means no memory limit.
    pub fn new(
        program: PathBuf,
        args: Vec<String>,
        workers: usize,
        mem_limit_mb: u64,
        timeout: Duration,
    ) -> Self {
        Self {
            slots: Arc::new(Semaphore::new(workers.max(1))),
            crew: Arc::new(Crew {
                program,
                args,
                mem_limit_mb,
                timeout,
                idle: Mutex::new(Vec::new()),
            }),
        }
    }

    /// Sends one request. `Err` means the worker failed (spawn, crash, timeout, bad reply);
    /// a request the worker could not do comes back as `Ok(Response::Error { .. })`.
    ///
    /// A caller that goes away while waiting its turn is out of the queue. One that goes away
    /// later (someone swiped on) leaves its request to finish, for a few seconds: most do, and
    /// that's less work than ending the worker and starting another for the next picture.
    pub async fn call(&self, req: Request) -> Result<Response> {
        let slot = self.slots.clone().acquire_owned().await?;
        let crew = self.crew.clone();
        let (mut tx, rx) = oneshot::channel();
        tokio::spawn(async move {
            let _slot = slot;
            let abandoned = async {
                tx.closed().await;
                tokio::time::sleep(PATIENCE).await;
            };
            let done = tokio::select! {
                r = crew.work(&req) => Some(r),
                _ = abandoned => None,
            };
            if let Some(r) = done {
                let _ = tx.send(r);
            }
        });
        rx.await.context("media worker failed")?
    }
}

impl Crew {
    async fn work(&self, req: &Request) -> Result<Response> {
        let idle = self.idle.lock().unwrap_or_else(|e| e.into_inner()).pop();
        let mut worker = match idle {
            Some(w) => w,
            None => self.spawn()?,
        };
        // Dropping `worker` on any failure (or when this future is dropped) kills it.
        match tokio::time::timeout(self.timeout, worker.call(req)).await {
            Ok(Ok(resp)) => {
                self.idle
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .push(worker);
                Ok(resp)
            }
            Ok(Err(e)) => Err(e.context("media worker failed")),
            Err(_) => bail!("media worker timed out after {:?}", self.timeout),
        }
    }

    fn spawn(&self) -> Result<Worker> {
        let mut cmd = Command::new(&self.program);
        cmd.args(&self.args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            .kill_on_drop(true);
        #[cfg(windows)]
        cmd.creation_flags(crate::CREATE_NO_WINDOW);
        let mut child = cmd
            .spawn()
            .with_context(|| format!("cannot start media worker {}", self.program.display()))?;
        // The worker does nothing until its first request, so assigning after spawn is race-free.
        #[cfg(windows)]
        let job = job::Job::new(
            child.raw_handle().context("media worker exited at start")?,
            self.mem_limit_mb,
        )
        .context("cannot put media worker in a job object")?;
        #[cfg(not(windows))]
        let _ = self.mem_limit_mb; // ponytail: no memory limit off Windows
        Ok(Worker {
            stdin: child.stdin.take().context("no worker stdin")?,
            stdout: BufReader::new(child.stdout.take().context("no worker stdout")?),
            _child: child,
            #[cfg(windows)]
            _job: job,
        })
    }
}

/// Field order is drop order: the child is killed first, then the job closes (killing ffmpeg).
struct Worker {
    _child: Child,
    stdin: ChildStdin,
    stdout: BufReader<ChildStdout>,
    #[cfg(windows)]
    _job: job::Job,
}

impl Worker {
    async fn call(&mut self, req: &Request) -> Result<Response> {
        let mut line = serde_json::to_vec(req)?;
        line.push(b'\n');
        self.stdin.write_all(&line).await?;
        self.stdin.flush().await?;
        let mut reply = Vec::new();
        (&mut self.stdout)
            .take(MAX_REPLY)
            .read_until(b'\n', &mut reply)
            .await?;
        if reply.last() != Some(&b'\n') {
            bail!("worker exited or sent an oversized reply");
        }
        serde_json::from_slice(&reply).context("unreadable worker reply")
    }
}

#[cfg(windows)]
mod job {
    use std::ffi::c_void;
    use std::io;

    use windows_sys::Win32::Foundation::{CloseHandle, HANDLE};
    use windows_sys::Win32::System::JobObjects::{
        AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_DIE_ON_UNHANDLED_EXCEPTION,
        JOB_OBJECT_LIMIT_JOB_MEMORY, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
        JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation,
        SetInformationJobObject,
    };

    /// Owned job handle; closing it kills every process in the job.
    pub struct Job(HANDLE);

    // SAFETY: a job handle is a plain kernel handle, usable from any thread; we only close it once.
    unsafe impl Send for Job {}

    impl Job {
        pub fn new(process: HANDLE, mem_limit_mb: u64) -> io::Result<Self> {
            // SAFETY: plain Win32 calls on a handle we own and a fully initialized struct.
            unsafe {
                let handle = CreateJobObjectW(std::ptr::null(), std::ptr::null());
                if handle.is_null() {
                    return Err(io::Error::last_os_error());
                }
                let job = Job(handle);
                let mut info = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
                // DIE_ON_UNHANDLED_EXCEPTION: no Windows Error Reporting dialog holding a crashed worker.
                info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE
                    | JOB_OBJECT_LIMIT_DIE_ON_UNHANDLED_EXCEPTION;
                if mem_limit_mb > 0 {
                    info.BasicLimitInformation.LimitFlags |= JOB_OBJECT_LIMIT_JOB_MEMORY;
                    info.JobMemoryLimit = usize::try_from(mem_limit_mb << 20).unwrap_or(usize::MAX);
                }
                let size = size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32;
                let ptr = (&raw const info).cast::<c_void>();
                if SetInformationJobObject(handle, JobObjectExtendedLimitInformation, ptr, size)
                    == 0
                    || AssignProcessToJobObject(handle, process) == 0
                {
                    return Err(io::Error::last_os_error());
                }
                Ok(job)
            }
        }
    }

    impl Drop for Job {
        fn drop(&mut self) {
            // SAFETY: we own the handle.
            unsafe { CloseHandle(self.0) };
        }
    }
}
