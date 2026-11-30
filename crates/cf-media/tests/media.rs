//! Pipeline tests. Fixtures are generated on the fly; ffmpeg tests skip when ffmpeg is missing.

use std::fs::{self, File};
use std::io::{BufReader, Cursor};
use std::path::Path;
use std::process::Command;

use cf_media::{
    Kind, ThumbFormat, ThumbSpec, Tools, date_from_filename, gps_patches, gps_patches_from,
    kind_for, mime_for, probe, process, render,
};
use chrono::{DateTime, Local, NaiveDate, NaiveDateTime, TimeZone, Utc};
use exif::{Field, In, Rational, Tag, Value};
use image::codecs::{jpeg::JpegEncoder, png::PngEncoder, webp::WebPEncoder};
use image::{ExtendedColorType, GenericImageView, ImageEncoder, Rgb, RgbImage, Rgba, RgbaImage};

fn field(tag: Tag, value: Value) -> Field {
    Field {
        tag,
        ifd_num: In::PRIMARY,
        value,
    }
}

fn text(tag: Tag, s: &str) -> Field {
    field(tag, Value::Ascii(vec![s.as_bytes().to_vec()]))
}

fn rationals(v: &[(u32, u32)]) -> Value {
    Value::Rational(
        v.iter()
            .map(|&(num, denom)| Rational { num, denom })
            .collect(),
    )
}

fn exif_block(fields: &[Field]) -> Vec<u8> {
    let mut w = exif::experimental::Writer::new();
    for f in fields {
        w.push_field(f);
    }
    let mut out = Cursor::new(Vec::new());
    w.write(&mut out, false).unwrap();
    out.into_inner()
}

/// 37.775 N, 122.4194 W, 10 m (the altitude is an out-of-line value).
fn gps() -> Vec<Field> {
    vec![
        text(Tag::GPSLatitudeRef, "N"),
        field(
            Tag::GPSLatitude,
            rationals(&[(37, 1), (46, 1), (2994, 100)]),
        ),
        text(Tag::GPSLongitudeRef, "W"),
        field(
            Tag::GPSLongitude,
            rationals(&[(122, 1), (25, 1), (984, 100)]),
        ),
        field(Tag::GPSAltitude, rationals(&[(10, 1)])),
    ]
}

/// Left half red, right half blue.
fn halves(w: u32, h: u32) -> RgbImage {
    RgbImage::from_fn(w, h, |x, _| {
        if x < w / 2 {
            Rgb([255, 0, 0])
        } else {
            Rgb([0, 0, 255])
        }
    })
}

/// Saves `img` with an EXIF block, in the format named by the extension (jpg, png, webp).
fn save(path: &Path, img: &RgbImage, exif: Vec<u8>) {
    let (w, h) = img.dimensions();
    let mut buf = Vec::new();
    match path.extension().unwrap().to_str().unwrap() {
        "jpg" => {
            let mut e = JpegEncoder::new_with_quality(&mut buf, 95);
            e.set_exif_metadata(exif).unwrap();
            e.write_image(img, w, h, ExtendedColorType::Rgb8).unwrap();
        }
        "png" => {
            let mut e = PngEncoder::new(&mut buf);
            e.set_exif_metadata(exif).unwrap();
            e.write_image(img, w, h, ExtendedColorType::Rgb8).unwrap();
        }
        "webp" => {
            let mut e = WebPEncoder::new_lossless(&mut buf);
            e.set_exif_metadata(exif).unwrap();
            e.write_image(img, w, h, ExtendedColorType::Rgb8).unwrap();
        }
        other => panic!("no fixture writer for {other}"),
    }
    fs::write(path, buf).unwrap();
}

fn spec(max_px: u32, format: ThumbFormat) -> ThumbSpec {
    ThumbSpec {
        max_px,
        format,
        quality: 80,
    }
}

fn at(y: i32, mo: u32, d: u32, h: u32, mi: u32, s: u32, ms: u32) -> NaiveDateTime {
    NaiveDate::from_ymd_opt(y, mo, d)
        .unwrap()
        .and_hms_milli_opt(h, mi, s, ms)
        .unwrap()
}

/// Applies the patches to a copy of `path` and returns the copy's path.
fn stripped_copy(path: &Path) -> std::path::PathBuf {
    let before = fs::read(path).unwrap();
    let patches = gps_patches(path).unwrap();
    assert!(!patches.is_empty(), "{}: no patches", path.display());
    assert_eq!(
        fs::read(path).unwrap(),
        before,
        "original must stay untouched"
    );
    let mut after = before.clone();
    for p in &patches {
        p.apply(&mut after, 0);
    }
    // Chunked application (streaming) gives the same bytes.
    let mut chunked = before.clone();
    for (i, chunk) in chunked.chunks_mut(7).enumerate() {
        patches.iter().for_each(|p| p.apply(chunk, i as u64 * 7));
    }
    assert_eq!(chunked, after);
    assert_eq!(after.len(), before.len());
    let copy = path.with_file_name(format!(
        "stripped-{}",
        path.file_name().unwrap().to_str().unwrap()
    ));
    fs::write(&copy, after).unwrap();
    copy
}

#[test]
fn kinds_and_mimes() {
    assert_eq!(kind_for(Path::new("a/B.JPG")), Some(Kind::Image));
    assert_eq!(kind_for(Path::new("clip.mov")), Some(Kind::Video));
    assert_eq!(kind_for(Path::new("notes.txt")), None);
    assert_eq!(mime_for(Path::new("x.HEIC")), "image/heic");
    assert_eq!(mime_for(Path::new("x.webm")), "video/webm");
    assert_eq!(mime_for(Path::new("x")), "application/octet-stream");
}

#[test]
fn filename_dates() {
    let t = |h, m, s, ms| Some(at(2026, 11, 29, h, m, s, ms));
    let cases = [
        ("IMG_20261129_123456.jpg", t(12, 34, 56, 0)),
        ("VID_20261129_123456_1.mp4", t(12, 34, 56, 0)),
        ("PXL_20261129_123456789.jpg", t(12, 34, 56, 789)),
        ("Screenshot_20261129-123456_Chrome.jpg", t(12, 34, 56, 0)),
        ("IMG-20261129-WA0001.jpg", t(0, 0, 0, 0)),
        ("signal-2026-11-29-123456.jpg", t(12, 34, 56, 0)),
        ("2026-11-29 12.34.56.jpg", t(12, 34, 56, 0)),
        ("20261129_123456.jpg", t(12, 34, 56, 0)),
        ("IMG_1234.JPG", None),
        ("DSC_123456789012.jpg", None),
        ("IMG_20261340_123456.jpg", None),
        ("holiday.png", None),
    ];
    for (name, want) in cases {
        assert_eq!(date_from_filename(name), want, "{name}");
    }
}

#[test]
fn exif_date_offset_camera_gps() {
    let dir = tempfile::tempdir().unwrap();
    // The EXIF date must win over the date in the name.
    let path = dir.path().join("IMG_20200101_000000.jpg");
    let mut fields = vec![
        text(Tag::DateTimeOriginal, "2026:11:29 12:34:56"),
        text(Tag::OffsetTimeOriginal, "+02:00"),
        text(Tag::SubSecTimeOriginal, "250"),
        text(Tag::Make, "Google"),
        text(Tag::Model, "Pixel 9"),
    ];
    fields.extend(gps());
    save(&path, &halves(64, 32), exif_block(&fields));

    let meta = probe(&path, &Tools::discover()).unwrap();
    assert_eq!(
        meta.taken_at,
        Some(
            at(2026, 11, 29, 10, 34, 56, 250)
                .and_utc()
                .timestamp_millis()
        )
    );
    assert_eq!(meta.tz_offset_min, Some(120));
    assert_eq!(meta.date_source, "exif");
    assert_eq!(meta.camera.as_deref(), Some("Google Pixel 9"));
    assert!((meta.lat.unwrap() - 37.775).abs() < 1e-3, "{:?}", meta.lat);
    assert!(
        (meta.lon.unwrap() + 122.4194).abs() < 1e-3,
        "{:?}",
        meta.lon
    );
    assert_eq!(
        (meta.kind, meta.width, meta.height, meta.mime.as_str()),
        (Kind::Image, 64, 32, "image/jpeg")
    );
}

#[test]
fn exif_date_without_offset_uses_local_zone() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("a.jpg");
    save(
        &path,
        &halves(8, 8),
        exif_block(&[text(Tag::DateTimeOriginal, "2026:07:01 08:00:00")]),
    );
    let meta = probe(&path, &Tools::discover()).unwrap();
    let local = Local
        .from_local_datetime(&at(2026, 7, 1, 8, 0, 0, 0))
        .unwrap();
    assert_eq!(meta.taken_at, Some(local.timestamp_millis()));
    assert_eq!(
        meta.tz_offset_min,
        Some(local.offset().local_minus_utc() / 60)
    );
}

#[test]
fn date_falls_back_to_file_name_then_mtime() {
    let dir = tempfile::tempdir().unwrap();
    let tools = Tools::discover();
    let named = dir.path().join("IMG_20261129_123456.png");
    halves(8, 8).save(&named).unwrap();
    let meta = probe(&named, &tools).unwrap();
    let local = Local
        .from_local_datetime(&at(2026, 11, 29, 12, 34, 56, 0))
        .unwrap();
    assert_eq!(
        (meta.date_source.as_str(), meta.taken_at),
        ("filename", Some(local.timestamp_millis()))
    );

    let plain = dir.path().join("plain.png");
    halves(8, 8).save(&plain).unwrap();
    let meta = probe(&plain, &tools).unwrap();
    let mtime = DateTime::<Utc>::from(fs::metadata(&plain).unwrap().modified().unwrap());
    assert_eq!(
        (meta.date_source.as_str(), meta.taken_at),
        ("file", Some(mtime.timestamp_millis()))
    );
}

#[test]
fn exif_orientation_swaps_size_and_rotates_pixels() {
    let dir = tempfile::tempdir().unwrap();
    let tools = Tools::discover();
    let path = dir.path().join("o.jpg");
    save(
        &path,
        &halves(64, 32),
        exif_block(&[field(Tag::Orientation, Value::Short(vec![6]))]),
    );
    assert_eq!(
        probe(&path, &tools).map(|m| (m.width, m.height)).unwrap(),
        (32, 64)
    );

    let out = dir.path().join("thumbs").join("o.webp");
    let (meta, hash) = process(&path, &spec(16, ThumbFormat::Webp), &out, &tools).unwrap();
    assert_eq!((meta.width, meta.height), (32, 64));
    let thumb = image::open(&out).unwrap().to_rgb8();
    assert_eq!(thumb.dimensions(), (8, 16));
    // Orientation 6 = rotate 90° clockwise: the red left half ends up on top.
    assert!(thumb.get_pixel(4, 2)[0] > 200 && thumb.get_pixel(4, 13)[2] > 200);
    assert!(hash.is_some_and(|h| !h.is_empty()));
}

#[test]
fn thumbnails_size_format_and_no_upscale() {
    let dir = tempfile::tempdir().unwrap();
    let tools = Tools::discover();
    let img = RgbaImage::from_fn(200, 100, |x, y| {
        Rgba([x as u8, y as u8, 99, if x < 100 { 255 } else { 128 }])
    });
    for name in ["t.png", "t.gif", "t.webp", "t.jpg"] {
        let src = dir.path().join(name);
        match name {
            "t.jpg" => image::DynamicImage::ImageRgba8(img.clone())
                .to_rgb8()
                .save(&src)
                .unwrap(),
            _ => img.save(&src).unwrap(),
        }
        let out = dir.path().join(format!("{name}.thumb"));
        let (meta, hash) = process(&src, &spec(50, ThumbFormat::Webp), &out, &tools).unwrap();
        assert_eq!((meta.width, meta.height), (200, 100), "{name}");
        let bytes = fs::read(&out).unwrap();
        assert!(
            bytes.starts_with(b"RIFF") && &bytes[8..12] == b"WEBP",
            "{name}"
        );
        assert_eq!(
            image::load_from_memory(&bytes).unwrap().dimensions(),
            (50, 25),
            "{name}"
        );
        assert!(hash.is_some_and(|h| h.len() > 5), "{name}");
    }

    let out = dir.path().join("preview.jpg");
    render(
        &dir.path().join("t.png"),
        &spec(1000, ThumbFormat::Jpeg),
        &out,
        &tools,
    )
    .unwrap();
    let bytes = fs::read(&out).unwrap();
    assert!(bytes.starts_with(&[0xFF, 0xD8]));
    assert_eq!(
        image::load_from_memory(&bytes).unwrap().dimensions(),
        (200, 100),
        "never upscaled"
    );

    let src = dir.path().join("t.png");
    assert!(
        render(&src, &spec(10, ThumbFormat::Jpeg), &src, &tools).is_err(),
        "must not overwrite the original"
    );
}

#[test]
fn gps_patches_remove_exif_gps_in_place() {
    let dir = tempfile::tempdir().unwrap();
    let tools = Tools::discover();
    for name in ["g.jpg", "g.png", "g.webp"] {
        let path = dir.path().join(name);
        let mut fields = gps();
        fields.push(text(Tag::DateTimeOriginal, "2026:11:29 12:34:56"));
        save(&path, &halves(32, 16), exif_block(&fields));
        assert!(probe(&path, &tools).unwrap().lat.is_some(), "{name}");
        // Any readable source gives the same patches (an encrypted file's plaintext, say).
        let from_reader = gps_patches_from(&mut Cursor::new(fs::read(&path).unwrap())).unwrap();
        assert_eq!(from_reader, gps_patches(&path).unwrap(), "{name}");
        assert!(!from_reader.is_empty(), "{name}");

        let stripped = stripped_copy(&path);
        let exif = exif::Reader::new()
            .read_from_container(&mut BufReader::new(File::open(&stripped).unwrap()))
            .unwrap();
        let gps_tags = exif
            .fields()
            .filter(|f| f.tag.context() == exif::Context::Gps)
            .count();
        assert_eq!(gps_tags, 0, "{name}");
        assert!(
            exif.get_field(Tag::DateTimeOriginal, In::PRIMARY).is_some(),
            "{name}: rest of EXIF intact"
        );
        image::open(&stripped).unwrap(); // still decodes (the PNG chunk CRC was fixed up)
        assert_eq!(probe(&stripped, &tools).unwrap().lat, None, "{name}");
    }
    assert!(
        gps_patches(&dir.path().join("stripped-g.jpg"))
            .unwrap()
            .iter()
            .all(|p| p.bytes.iter().all(|&b| b == 0))
    );

    // Thumbnails never carry metadata.
    let out = dir.path().join("g-preview.jpg");
    render(
        &dir.path().join("g.jpg"),
        &spec(16, ThumbFormat::Jpeg),
        &out,
        &tools,
    )
    .unwrap();
    assert!(!fs::read(&out).unwrap().windows(4).any(|w| w == b"Exif"));
}

/// Runs ffmpeg with `args`; `false` when ffmpeg is missing or the run fails (e.g. no encoder).
fn ffmpeg(tools: &Tools, args: &[&str], out: &Path) -> bool {
    let Some(ffmpeg) = &tools.ffmpeg else {
        return false;
    };
    Command::new(ffmpeg)
        .args(["-v", "error", "-y"])
        .args(args)
        .arg(out)
        .status()
        .is_ok_and(|s| s.success())
}

#[test]
fn video_metadata_poster_and_location_blanking() {
    let tools = Tools::discover();
    if tools.ffmpeg.is_none() || tools.ffprobe.is_none() {
        eprintln!("skipping: ffmpeg/ffprobe not found");
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let src = [
        "-f",
        "lavfi",
        "-i",
        "testsrc=duration=2:size=320x240:rate=10",
        "-c:v",
        "mpeg4",
    ];
    let loc = "location=+37.7749-122.4194/";
    let cases: [(&str, &[&str]); 3] = [
        ("loci.mp4", &["-metadata", loc]), // MP4: udta/loci
        ("xyz.mov", &["-metadata", loc]),  // QuickTime: udta/©xyz
        // iPhone style: mdta keys + ilst, local creation date with offset
        (
            "keys.mov",
            &[
                "-movflags",
                "use_metadata_tags",
                "-metadata",
                "com.apple.quicktime.location.ISO6709=+37.7749-122.4194+010.000/",
                "-metadata",
                "com.apple.quicktime.creationdate=2026-11-29T14:34:56+0200",
            ],
        ),
    ];
    let utc = at(2026, 11, 29, 12, 34, 56, 0).and_utc().timestamp_millis();
    for (name, extra) in cases {
        let path = dir.path().join(name);
        let mut args = src.to_vec();
        args.extend(["-metadata", "creation_time=2026-11-29T12:34:56Z"]);
        args.extend(extra);
        assert!(ffmpeg(&tools, &args, &path), "{name}: ffmpeg failed");

        let meta = probe(&path, &tools).unwrap();
        assert_eq!(
            (meta.kind, meta.width, meta.height),
            (Kind::Video, 320, 240),
            "{name}"
        );
        assert_eq!(meta.duration_ms, Some(2000), "{name}");
        assert_eq!(
            (meta.date_source.as_str(), meta.taken_at),
            ("video", Some(utc)),
            "{name}"
        );
        assert!(
            (meta.lat.unwrap() - 37.7749).abs() < 1e-6
                && (meta.lon.unwrap() + 122.4194).abs() < 1e-6,
            "{name}"
        );
        if name == "keys.mov" {
            assert_eq!(meta.tz_offset_min, Some(120));
        }

        let stripped = stripped_copy(&path);
        let after = probe(&stripped, &tools).unwrap();
        assert_eq!((after.lat, after.lon), (None, None), "{name}");
        assert_eq!(
            (after.taken_at, after.duration_ms),
            (meta.taken_at, meta.duration_ms),
            "{name}: rest intact"
        );
        let shown = Command::new(tools.ffprobe.as_ref().unwrap())
            .args(["-v", "error", "-show_format"])
            .arg(&stripped)
            .output()
            .unwrap();
        assert!(
            !String::from_utf8_lossy(&shown.stdout).contains("37.77"),
            "{name}: ffprobe still sees a location"
        );
    }

    // Rotated clip: display size and poster are portrait.
    let rot = dir.path().join("rot.mp4");
    let loci = dir.path().join("loci.mp4");
    assert!(ffmpeg(
        &tools,
        &[
            "-display_rotation:v:0",
            "90",
            "-i",
            loci.to_str().unwrap(),
            "-c",
            "copy"
        ],
        &rot
    ));
    assert_eq!(
        probe(&rot, &tools).map(|m| (m.width, m.height)).unwrap(),
        (240, 320)
    );
    let out = dir.path().join("rot.webp");
    let (meta, hash) = process(&rot, &spec(64, ThumbFormat::Webp), &out, &tools).unwrap();
    assert_eq!((meta.width, meta.height), (240, 320));
    assert_eq!(image::open(&out).unwrap().dimensions(), (48, 64));
    assert!(hash.is_some());

    // Clip shorter than the 1 s poster position: first frame.
    let short = dir.path().join("short.mp4");
    assert!(ffmpeg(
        &tools,
        &[
            "-f",
            "lavfi",
            "-i",
            "testsrc=duration=0.5:size=160x120:rate=10",
            "-c:v",
            "mpeg4"
        ],
        &short
    ));
    let out = dir.path().join("short.jpg");
    render(&short, &spec(80, ThumbFormat::Jpeg), &out, &tools).unwrap();
    assert_eq!(image::open(&out).unwrap().dimensions(), (80, 60));
}

#[test]
fn avif_via_ffmpeg() {
    let tools = Tools::discover();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("a.avif");
    let args = [
        "-f",
        "lavfi",
        "-i",
        "testsrc=size=96x64",
        "-frames:v",
        "1",
        "-c:v",
        "libaom-av1",
        "-cpu-used",
        "8",
        "-still-picture",
        "1",
    ];
    if !ffmpeg(&tools, &args, &path) {
        eprintln!("skipping: ffmpeg with libaom-av1 not found");
        return;
    }
    assert_eq!(
        probe(&path, &tools).map(|m| (m.width, m.height)).unwrap(),
        (96, 64)
    ); // from `ispe`
    let out = dir.path().join("a.jpg");
    let (meta, hash) = process(&path, &spec(48, ThumbFormat::Jpeg), &out, &tools).unwrap();
    assert_eq!(
        (meta.width, meta.height, meta.mime.as_str()),
        (96, 64, "image/avif")
    );
    assert_eq!(image::open(&out).unwrap().dimensions(), (48, 32));
    assert!(hash.is_some());
    assert_eq!(
        gps_patches(&path).unwrap(),
        vec![],
        "no EXIF item, nothing to strip"
    );
}

mod damaged {
    use super::*;
    use proptest::prelude::*;

    /// Real files with EXIF and GPS, in each format the parsers walk by hand.
    fn seeds() -> Vec<(&'static str, Vec<u8>)> {
        let dir = tempfile::tempdir().unwrap();
        let mut out = vec![];
        for ext in ["jpg", "png", "webp"] {
            let p = dir.path().join(format!("seed.{ext}"));
            save(&p, &halves(16, 8), exif_block(&gps()));
            out.push((ext, fs::read(&p).unwrap()));
        }
        // A tiny ISO-BMFF file: ftyp + meta with an iinf/iloc skeleton, the shape HEIC and MP4 share.
        let mut bmff = Vec::new();
        for (kind, body) in [
            (*b"ftyp", b"heic\0\0\0\0mif1heic".to_vec()),
            (
                *b"meta",
                [0u8; 4]
                    .iter()
                    .copied()
                    .chain(*b"\0\0\0\x0ciinf\0\0\0\0")
                    .collect(),
            ),
            (*b"moov", b"\0\0\0\x08udta".to_vec()),
        ] {
            bmff.extend_from_slice(&((body.len() + 8) as u32).to_be_bytes());
            bmff.extend_from_slice(&kind);
            bmff.extend_from_slice(&body);
        }
        out.push(("heic", bmff.clone()));
        out.push(("mp4", bmff));
        out
    }

    proptest! {
        #![proptest_config(ProptestConfig { cases: 400, ..ProptestConfig::default() })]

        /// Damaged files (flipped bytes, cut short) never panic or hang the parsers that run on
        /// untrusted uploads: metadata, GPS stripping and file-name dates.
        #[test]
        fn parsers_survive_damage(
            which in 0usize..5,
            flips in prop::collection::vec((any::<prop::sample::Index>(), any::<u8>()), 0..24),
            cut in prop::option::of(any::<prop::sample::Index>()),
        ) {
            let (ext, mut bytes) = seeds().swap_remove(which);
            for (i, b) in flips {
                let n = bytes.len();
                bytes[i.index(n)] ^= b;
            }
            if let Some(c) = cut {
                let n = bytes.len();
                bytes.truncate(c.index(n));
            }
            let dir = tempfile::tempdir().unwrap();
            let p = dir.path().join(format!("x.{ext}"));
            fs::write(&p, &bytes).unwrap();
            let _ = gps_patches(&p);
            let _ = probe(&p, &Tools::default());
            let _ = date_from_filename(&String::from_utf8_lossy(&bytes[..bytes.len().min(64)]));
        }
    }
}
