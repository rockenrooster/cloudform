//! The parsers that read untrusted uploads: EXIF/metadata, the hand-written GPS strippers for
//! JPEG/PNG/WebP/ISO-BMFF, and file-name dates. The first input byte picks the file type.
//! Run: `cargo +nightly fuzz run media_parsers` (from the repository root).
#![no_main]

use std::sync::OnceLock;

use libfuzzer_sys::fuzz_target;

const EXTS: [&str; 5] = ["jpg", "png", "webp", "heic", "mp4"];

fn dir() -> &'static tempfile::TempDir {
    static D: OnceLock<tempfile::TempDir> = OnceLock::new();
    D.get_or_init(|| tempfile::tempdir().expect("temp dir"))
}

fuzz_target!(|data: &[u8]| {
    let Some((&pick, body)) = data.split_first() else {
        return;
    };
    let path = dir()
        .path()
        .join(format!("x.{}", EXTS[pick as usize % EXTS.len()]));
    std::fs::write(&path, body).expect("write input");
    let _ = cf_media::gps_patches(&path);
    let _ = cf_media::probe(&path, &cf_media::Tools::default());
    let _ = cf_media::date_from_filename(&String::from_utf8_lossy(&body[..body.len().min(64)]));
});
