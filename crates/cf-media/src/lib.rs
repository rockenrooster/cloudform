//! CloudForm media pipeline.
//!
//! The server never decodes media in its own process: it runs `cloudform.exe worker`, whose main
//! calls [`worker::serve`], and talks to those processes through [`pool::WorkerPool`]. The rest of
//! this crate is the pipeline that runs inside the worker: metadata ([`probe`]), grid thumbnail +
//! thumbhash ([`process`]), viewer previews ([`render`]) and GPS removal ([`gps_patches`]).
//!
//! JPEG, PNG, WebP and GIF decode in-process with `image`; HEIC/HEIF/AVIF stills and video
//! posters come from an `ffmpeg` subprocess, video metadata from `ffprobe` (see [`Tools`]).

mod gps;
mod meta;
pub mod pool;
pub mod rotate;
pub mod worker;

use std::borrow::Cow;
use std::ffi::OsString;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use anyhow::{Context, Result, anyhow, ensure};
use fast_image_resize::{ResizeOptions, Resizer};
use image::codecs::jpeg::JpegEncoder;
use image::metadata::Orientation;
use image::{DynamicImage, ImageFormat, ImageReader};
use serde::{Deserialize, Serialize};

/// Image or video; the same type as the API's `MediaKind`.
pub use cf_proto::MediaKind as Kind;
pub use cf_proto::ThumbFormat;
pub use gps::{Patch, gps_patches, gps_patches_from};
pub use meta::date_from_filename;

const TYPES: &[(&str, Kind, &str)] = &[
    ("jpg", Kind::Image, "image/jpeg"),
    ("jpeg", Kind::Image, "image/jpeg"),
    ("png", Kind::Image, "image/png"),
    ("webp", Kind::Image, "image/webp"),
    ("gif", Kind::Image, "image/gif"),
    ("heic", Kind::Image, "image/heic"),
    ("heif", Kind::Image, "image/heif"),
    ("avif", Kind::Image, "image/avif"),
    ("mp4", Kind::Video, "video/mp4"),
    ("m4v", Kind::Video, "video/mp4"),
    ("mov", Kind::Video, "video/quicktime"),
    ("3gp", Kind::Video, "video/3gpp"),
    ("mkv", Kind::Video, "video/x-matroska"),
    ("webm", Kind::Video, "video/webm"),
];

fn file_type(path: &Path) -> Option<&'static (&'static str, Kind, &'static str)> {
    let ext = path.extension()?.to_str()?;
    TYPES.iter().find(|t| t.0.eq_ignore_ascii_case(ext))
}

/// Media kind by file extension; `None` for files CloudForm does not index.
pub fn kind_for(path: &Path) -> Option<Kind> {
    file_type(path).map(|t| t.1)
}

/// MIME type by file extension (`application/octet-stream` when unknown).
pub fn mime_for(path: &Path) -> &'static str {
    file_type(path).map_or("application/octet-stream", |t| t.2)
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct MediaMeta {
    pub kind: Kind,
    /// Display size, after EXIF orientation / HEIF `irot` / video rotation.
    pub width: u32,
    pub height: u32,
    /// Date taken, real UTC ms.
    pub taken_at: Option<i64>,
    /// Offset of the local time where it was taken. This PC's zone when the source has none.
    pub tz_offset_min: Option<i32>,
    /// `exif`, `video`, `filename` or `file` (mtime).
    pub date_source: String,
    pub camera: Option<String>,
    pub lat: Option<f64>,
    pub lon: Option<f64>,
    pub duration_ms: Option<u64>,
    pub mime: String,
}

/// Output of [`process`] / [`render`]: long edge at most `max_px` (never upscaled).
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
pub struct ThumbSpec {
    pub max_px: u32,
    pub format: ThumbFormat,
    /// 1..=100.
    pub quality: u8,
}

impl From<&cf_proto::ThumbSettings> for ThumbSpec {
    /// The grid thumbnail spec.
    fn from(s: &cf_proto::ThumbSettings) -> Self {
        Self {
            max_px: s.grid_px,
            format: s.format,
            quality: s.quality,
        }
    }
}

/// External tools. Without them videos and HEIC/HEIF/AVIF fail with an error; other images work.
#[derive(Clone, Debug, Default)]
pub struct Tools {
    pub ffmpeg: Option<PathBuf>,
    pub ffprobe: Option<PathBuf>,
}

impl Tools {
    /// `CLOUDFORM_FFMPEG` / `CLOUDFORM_FFPROBE`, else next to the current exe (or in the `ffmpeg`
    /// folder beside it, where releases ship it), else `PATH`.
    pub fn discover() -> Self {
        Self {
            ffmpeg: find_tool("CLOUDFORM_FFMPEG", "ffmpeg"),
            ffprobe: find_tool("CLOUDFORM_FFPROBE", "ffprobe"),
        }
    }
}

fn find_tool(var: &str, name: &str) -> Option<PathBuf> {
    let file = format!("{name}{}", std::env::consts::EXE_SUFFIX);
    let env = std::env::var_os(var)
        .filter(|v| !v.is_empty())
        .map(PathBuf::from);
    let dir = std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(Path::to_path_buf));
    let beside = dir
        .iter()
        .flat_map(|d| [d.join(&file), d.join("ffmpeg").join(&file)])
        .collect::<Vec<_>>();
    let path = std::env::var_os("PATH").unwrap_or_default();
    let on_path = std::env::split_paths(&path).map(|dir| dir.join(&file));
    env.into_iter()
        .chain(beside)
        .chain(on_path)
        .find(|p| p.is_file())
}

/// Metadata only; no pixels are decoded.
pub fn probe(path: &Path, tools: &Tools) -> Result<MediaMeta> {
    Ok(meta::inspect(path, tools)?.0)
}

/// Metadata, the grid thumbnail written to `out`, and the thumbhash bytes, from one decode.
///
/// `width`/`height` are taken from the decoded pixels here, so they always match the thumbnail.
/// The thumbhash is always `Some` on success; a file whose pixels cannot be decoded is an error
/// (use [`probe`] to still index it).
pub fn process(
    path: &Path,
    grid: &ThumbSpec,
    out: &Path,
    tools: &Tools,
) -> Result<(MediaMeta, Option<Vec<u8>>)> {
    let (mut meta, orient) = meta::inspect(path, tools)?;
    let (thumb, (width, height)) = thumbnail(path, &meta, orient, grid.max_px, tools)?;
    (meta.width, meta.height) = (width, height);
    write_atomic(path, out, &encode(&thumb, grid)?)?;
    let small = resize(&thumb, 100)?.into_rgba8();
    let (w, h) = (small.width() as usize, small.height() as usize);
    Ok((
        meta,
        Some(thumbhash::rgba_to_thumb_hash(w, h, small.as_raw())),
    ))
}

/// Writes a viewer preview of `path` to `out`.
pub fn render(path: &Path, spec: &ThumbSpec, out: &Path, tools: &Tools) -> Result<()> {
    let (meta, orient) = meta::inspect(path, tools)?;
    let (img, _) = thumbnail(path, &meta, orient, spec.max_px, tools)?;
    write_atomic(path, out, &encode(&img, spec)?)
}

/// Decodes `path`, shrinks it to fit `max_px` and turns it upright.
/// Returns the image and the full-size display dimensions.
fn thumbnail(
    path: &Path,
    meta: &MediaMeta,
    orient: u8,
    max_px: u32,
    tools: &Tools,
) -> Result<(DynamicImage, (u32, u32))> {
    ensure!(max_px > 0, "max_px must be positive");
    let img = match meta.kind {
        Kind::Video => {
            let seek = meta.duration_ms.is_some_and(|d| d >= 2000);
            ffmpeg_frame(path, tools, seek, false).or_else(|e| match seek {
                true => ffmpeg_frame(path, tools, false, false),
                false => Err(e),
            })?
        }
        Kind::Image if gps::is_bmff(path)? => {
            let img = ffmpeg_frame(path, tools, false, true)?;
            // An ffmpeg without HEIF tile-grid support hands back a single tile.
            let (got, want) = (
                img.width() as u64 * img.height() as u64,
                meta.width as u64 * meta.height as u64,
            );
            ensure!(
                2 * got >= want,
                "ffmpeg decoded only {}x{} of this HEIF image",
                img.width(),
                img.height()
            );
            img
        }
        Kind::Image => ImageReader::open(path)?.with_guessed_format()?.decode()?,
    };
    let full = if orient >= 5 {
        (img.height(), img.width())
    } else {
        (img.width(), img.height())
    };
    let mut small = resize(&img, max_px)?;
    drop(img);
    if let Some(o) = Orientation::from_exif(orient) {
        small.apply_orientation(o);
    }
    Ok((small, full))
}

/// ffmpeg input options: local files only, and only container demuxers, so a playlist or concat
/// file disguised as a video cannot pull other files into a thumbnail.
const FF_INPUT: [&str; 4] = [
    "-protocol_whitelist",
    "file",
    "-format_whitelist",
    "mov,matroska",
];

fn ff_url(path: &Path) -> OsString {
    let mut url = OsString::from("file:");
    url.push(path);
    url
}

/// One frame via ffmpeg: a video poster (1 s in when `seek`, autorotated) or a HEIF/AVIF still
/// (`still`: not autorotated, the caller applies `irot`/`imir`).
fn ffmpeg_frame(path: &Path, tools: &Tools, seek: bool, still: bool) -> Result<DynamicImage> {
    let ffmpeg = tools.ffmpeg.as_deref().context("ffmpeg not found")?;
    let mut cmd = Command::new(ffmpeg);
    cmd.args(["-v", "error", "-nostdin"]).args(FF_INPUT);
    if still {
        cmd.arg("-noautorotate");
    }
    if seek {
        cmd.args(["-ss", "1"]);
    }
    cmd.arg("-i")
        .arg(ff_url(path))
        .args(["-frames:v", "1", "-an", "-sn", "-dn"]);
    cmd.args([
        "-pix_fmt",
        "rgb24",
        "-c:v",
        "png",
        "-compression_level",
        "0",
        "-f",
        "image2pipe",
        "-",
    ]);
    Ok(image::load_from_memory_with_format(
        &run(&mut cmd)?,
        ImageFormat::Png,
    )?)
}

#[cfg(windows)]
pub(crate) const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// Runs a tool and returns its stdout; empty output counts as failure.
fn run(cmd: &mut Command) -> Result<Vec<u8>> {
    #[cfg(windows)]
    std::os::windows::process::CommandExt::creation_flags(cmd, CREATE_NO_WINDOW);
    let name = Path::new(cmd.get_program()).display().to_string();
    let out = cmd
        .stdin(Stdio::null())
        .output()
        .with_context(|| format!("cannot run {name}"))?;
    let err = String::from_utf8_lossy(&out.stderr);
    ensure!(
        out.status.success() && !out.stdout.is_empty(),
        "{name} failed ({}): {}",
        out.status,
        err.trim()
    );
    Ok(out.stdout)
}

/// Fits `img` into `max`×`max` (never upscales), as 8-bit RGB or RGBA.
fn resize(img: &DynamicImage, max: u32) -> Result<DynamicImage> {
    let img: Cow<DynamicImage> = match img {
        DynamicImage::ImageRgb8(_) | DynamicImage::ImageRgba8(_) => Cow::Borrowed(img),
        _ if img.color().has_alpha() => Cow::Owned(img.to_rgba8().into()),
        _ => Cow::Owned(img.to_rgb8().into()),
    };
    let (w, h) = (img.width(), img.height());
    if w <= max && h <= max {
        return Ok(img.into_owned());
    }
    let scale = f64::from(max) / f64::from(w.max(h));
    let size = |v: u32| ((f64::from(v) * scale).round() as u32).max(1);
    let mut dst = DynamicImage::new(size(w), size(h), img.color());
    Resizer::new().resize(&*img, &mut dst, &ResizeOptions::new())?; // Lanczos3, alpha-aware
    Ok(dst)
}

/// Encodes without any metadata (no EXIF, XMP or ICC).
fn encode(img: &DynamicImage, spec: &ThumbSpec) -> Result<Vec<u8>> {
    let (w, h) = (img.width(), img.height());
    match spec.format {
        ThumbFormat::Webp => {
            let enc = match img {
                DynamicImage::ImageRgba8(px) => webp::Encoder::from_rgba(px, w, h),
                _ => webp::Encoder::from_rgb(img.as_rgb8().context("expected RGB pixels")?, w, h),
            };
            let quality = f32::from(spec.quality.min(100));
            let webp = enc
                .encode_simple(false, quality)
                .map_err(|e| anyhow!("WebP encoding failed: {e:?}"))?;
            Ok(webp.to_vec())
        }
        ThumbFormat::Jpeg => {
            // ponytail: alpha is dropped, not composited; WebP (the default) keeps it.
            let rgb;
            let img = if img.color().has_alpha() {
                rgb = DynamicImage::ImageRgb8(img.to_rgb8());
                &rgb
            } else {
                img
            };
            let mut out = Vec::new();
            JpegEncoder::new_with_quality(&mut out, spec.quality.clamp(1, 100))
                .encode_image(img)?;
            Ok(out)
        }
    }
}

/// Temp file next to `out`, then rename, so readers never see a partial file.
fn write_atomic(src: &Path, out: &Path, bytes: &[u8]) -> Result<()> {
    ensure!(src != out, "refusing to overwrite the original");
    let dir = out
        .parent()
        .filter(|d| !d.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    fs::create_dir_all(dir)?;
    let mut tmp = tempfile::NamedTempFile::new_in(dir)?;
    tmp.write_all(bytes)?;
    // On the disk before it gets its name: a picture is made once, and a power cut would empty it.
    tmp.as_file().sync_all()?;
    tmp.persist(out)?;
    Ok(())
}
