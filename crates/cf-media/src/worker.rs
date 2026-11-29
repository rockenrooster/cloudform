//! The isolated media worker: JSON lines over stdin/stdout, one request at a time.
//!
//! `cloudform.exe worker` should call [`serve`] and nothing else, and must not print to stdout.
//! Output files are written by the worker itself (temp file + rename), so no pixels cross the pipe.

use std::io::{BufRead, Write};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::PathBuf;

use base64::Engine;
use serde::{Deserialize, Serialize};

use crate::{MediaMeta, ThumbSpec, Tools};

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum Request {
    /// Metadata + grid thumbnail written to `out` + thumbhash.
    Process {
        path: PathBuf,
        grid: ThumbSpec,
        out: PathBuf,
    },
    /// Viewer preview written to `out`.
    Render {
        path: PathBuf,
        spec: ThumbSpec,
        out: PathBuf,
    },
    Probe {
        path: PathBuf,
    },
}

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum Response {
    /// `thumbhash` is base64 (standard alphabet).
    Processed {
        meta: MediaMeta,
        thumbhash: Option<String>,
    },
    Rendered,
    Probed {
        meta: MediaMeta,
    },
    Error {
        message: String,
    },
}

/// Serves requests from stdin until it closes. Tools come from [`Tools::discover`].
pub fn serve() -> anyhow::Result<()> {
    let tools = Tools::discover();
    let mut out = std::io::stdout().lock();
    for line in std::io::stdin().lock().lines() {
        let line = line?;
        if line.trim().is_empty() {
            continue;
        }
        let resp = match serde_json::from_str(&line) {
            Ok(req) => {
                catch_unwind(AssertUnwindSafe(|| handle(req, &tools))).unwrap_or_else(|panic| {
                    let why = panic
                        .downcast_ref::<&str>()
                        .copied()
                        .or(panic.downcast_ref::<String>().map(|s| s.as_str()));
                    Response::Error {
                        message: format!("worker panicked: {}", why.unwrap_or("unknown")),
                    }
                })
            }
            Err(e) => Response::Error {
                message: format!("bad request: {e}"),
            },
        };
        serde_json::to_writer(&mut out, &resp)?;
        out.write_all(b"\n")?;
        out.flush()?;
    }
    Ok(())
}

fn handle(req: Request, tools: &Tools) -> Response {
    let result = match req {
        Request::Process { path, grid, out } => {
            crate::process(&path, &grid, &out, tools).map(|(meta, hash)| {
                let thumbhash = hash.map(|h| base64::engine::general_purpose::STANDARD.encode(h));
                Response::Processed { meta, thumbhash }
            })
        }
        Request::Render { path, spec, out } => {
            crate::render(&path, &spec, &out, tools).map(|()| Response::Rendered)
        }
        Request::Probe { path } => crate::probe(&path, tools).map(|meta| Response::Probed { meta }),
    };
    result.unwrap_or_else(|e| Response::Error {
        message: format!("{e:#}"),
    })
}
