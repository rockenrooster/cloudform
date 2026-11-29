//! Metadata: EXIF for images, ffprobe for videos, then file-name and mtime date fallbacks.

use std::fs::File;
use std::io::BufReader;
use std::path::Path;
use std::process::Command;

use anyhow::{Context, Result};
use chrono::{DateTime, Local, NaiveDate, NaiveDateTime, NaiveTime, TimeDelta, TimeZone, Utc};
use exif::{In, Tag, Value};
use serde_json::Value as Json;

use crate::{FF_INPUT, Kind, MediaMeta, Tools, ff_url, gps, kind_for, mime_for, run};

/// Metadata plus the EXIF-style orientation (1..=8) that turns the decoded pixels upright.
pub(crate) fn inspect(path: &Path, tools: &Tools) -> Result<(MediaMeta, u8)> {
    let kind = kind_for(path).context("not a supported media file")?;
    let mut meta = MediaMeta {
        kind,
        width: 0,
        height: 0,
        taken_at: None,
        tz_offset_min: None,
        date_source: String::new(),
        camera: None,
        lat: None,
        lon: None,
        duration_ms: None,
        mime: mime_for(path).to_string(),
    };
    let orient = match kind {
        Kind::Image => image_meta(path, &mut meta)?,
        Kind::Video => {
            video_meta(path, tools, &mut meta)?;
            1 // ffmpeg autorotates posters
        }
    };
    if meta.taken_at.is_none() {
        let name = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or_default();
        if let Some(local) = date_from_filename(name) {
            set_local(&mut meta, local, "filename");
        } else if let Ok(mtime) = std::fs::metadata(path).and_then(|m| m.modified()) {
            set_utc(
                &mut meta,
                DateTime::<Utc>::from(mtime).timestamp_millis(),
                None,
                "file",
            );
        }
    }
    Ok((meta, orient))
}

fn image_meta(path: &Path, meta: &mut MediaMeta) -> Result<u8> {
    let exif = exif::Reader::new()
        .read_from_container(&mut BufReader::new(File::open(path)?))
        .ok();
    let exif_orient = exif
        .as_ref()
        .and_then(|e| {
            e.get_field(Tag::Orientation, In::PRIMARY)?
                .value
                .get_uint(0)
        })
        .filter(|o| (1..=8).contains(o))
        .unwrap_or(1) as u8;
    let (w, h, orient) = if gps::is_bmff(path)? {
        // HEIF/AVIF: size and rotation are container properties; EXIF orientation is informative.
        // Unparsable layout → size 0 here; `process` still fills it from the decoded pixels.
        match gps::heif_layout(path) {
            Ok(l) => (l.width, l.height, l.orientation),
            Err(_) => (0, 0, exif_orient),
        }
    } else {
        let (w, h) = image::ImageReader::open(path)?
            .with_guessed_format()?
            .into_dimensions()?;
        (w, h, exif_orient)
    };
    (meta.width, meta.height) = if orient >= 5 { (h, w) } else { (w, h) };
    if let Some(e) = &exif {
        exif_details(e, meta);
    }
    Ok(orient)
}

fn ascii(e: &exif::Exif, tag: Tag) -> Option<String> {
    let Value::Ascii(v) = &e.get_field(tag, In::PRIMARY)?.value else {
        return None;
    };
    let s = String::from_utf8_lossy(v.first()?);
    let s = s.trim_matches(|c: char| c == '\0' || c.is_whitespace());
    (!s.is_empty()).then(|| s.to_string())
}

fn exif_details(e: &exif::Exif, meta: &mut MediaMeta) {
    let dates = [
        (
            Tag::DateTimeOriginal,
            Tag::OffsetTimeOriginal,
            Tag::SubSecTimeOriginal,
        ),
        (
            Tag::DateTimeDigitized,
            Tag::OffsetTimeDigitized,
            Tag::SubSecTimeDigitized,
        ),
    ];
    for (date, offset, subsec) in dates {
        let Some(mut dt) =
            ascii(e, date).and_then(|s| exif::DateTime::from_ascii(s.as_bytes()).ok())
        else {
            continue;
        };
        if let Some(s) = ascii(e, subsec) {
            let _ = dt.parse_subsec(s.as_bytes());
        }
        if let Some(s) = ascii(e, offset) {
            let _ = dt.parse_offset(s.as_bytes());
        }
        let Some(local) = NaiveDate::from_ymd_opt(dt.year.into(), dt.month.into(), dt.day.into())
            .and_then(|d| {
                d.and_hms_nano_opt(
                    dt.hour.into(),
                    dt.minute.into(),
                    dt.second.into(),
                    dt.nanosecond.unwrap_or(0),
                )
            })
        else {
            continue;
        };
        match dt.offset {
            Some(off) => {
                let utc = local.and_utc().timestamp_millis() - i64::from(off) * 60_000;
                set_utc(meta, utc, Some(off.into()), "exif");
            }
            None => set_local(meta, local, "exif"),
        }
        break;
    }
    meta.camera = camera(ascii(e, Tag::Make), ascii(e, Tag::Model));
    let coord = |value: Tag, reference: Tag, negative: &str| -> Option<f64> {
        let Value::Rational(r) = &e.get_field(value, In::PRIMARY)?.value else {
            return None;
        };
        let v: f64 = r
            .iter()
            .zip([1.0, 60.0, 3600.0])
            .map(|(x, div)| x.to_f64() / div)
            .sum();
        Some(if ascii(e, reference).as_deref() == Some(negative) {
            -v
        } else {
            v
        })
    };
    let lat = coord(Tag::GPSLatitude, Tag::GPSLatitudeRef, "S");
    set_gps(
        meta,
        lat.zip(coord(Tag::GPSLongitude, Tag::GPSLongitudeRef, "W")),
    );
}

fn video_meta(path: &Path, tools: &Tools, meta: &mut MediaMeta) -> Result<()> {
    let ffprobe = tools.ffprobe.as_deref().context("ffprobe not found")?;
    let mut cmd = Command::new(ffprobe);
    cmd.args(["-v", "error"])
        .args(FF_INPUT)
        .arg("-i")
        .arg(ff_url(path));
    cmd.args(["-print_format", "json", "-show_format", "-show_streams"]);
    let j: Json = serde_json::from_slice(&run(&mut cmd)?).context("unreadable ffprobe output")?;
    let video = j["streams"]
        .as_array()
        .and_then(|s| {
            s.iter()
                .find(|s| s["codec_type"] == "video" && s["disposition"]["attached_pic"] != 1)
        })
        .context("no video stream")?;
    let dim = |k: &str| {
        video[k]
            .as_u64()
            .and_then(|v| u32::try_from(v).ok())
            .unwrap_or(0)
    };
    let rotation = video["side_data_list"]
        .as_array()
        .into_iter()
        .flatten()
        .find_map(|d| d["rotation"].as_f64())
        .or_else(|| video["tags"]["rotate"].as_str()?.parse().ok())
        .unwrap_or(0.0);
    let (w, h) = (dim("width"), dim("height"));
    (meta.width, meta.height) = if rotation.round() as i64 % 180 != 0 {
        (h, w)
    } else {
        (w, h)
    };
    meta.duration_ms = j["format"]["duration"]
        .as_str()
        .or(video["duration"].as_str())
        .and_then(|d| d.parse::<f64>().ok())
        .filter(|d| d.is_finite() && *d >= 0.0)
        .map(|d| (d * 1000.0).round() as u64);

    let tag = |k: &str| {
        let v = j["format"]["tags"][k]
            .as_str()
            .or(video["tags"][k].as_str())?
            .trim();
        (!v.is_empty()).then_some(v)
    };
    // Apple's creationdate keeps the local offset; creation_time is UTC (1970/1904 = unset).
    let apple = tag("com.apple.quicktime.creationdate").and_then(|s| {
        DateTime::parse_from_rfc3339(s)
            .or_else(|_| DateTime::parse_from_str(s, "%Y-%m-%dT%H:%M:%S%z"))
            .ok()
    });
    if let Some(t) = apple {
        set_utc(
            meta,
            t.timestamp_millis(),
            Some(t.offset().local_minus_utc() / 60),
            "video",
        );
    } else if let Some(t) = tag("creation_time").and_then(|s| DateTime::parse_from_rfc3339(s).ok())
        && t.timestamp() > 0
    {
        set_utc(meta, t.timestamp_millis(), None, "video");
    }
    set_gps(
        meta,
        tag("com.apple.quicktime.location.ISO6709")
            .or(tag("location"))
            .and_then(iso6709),
    );
    let make = tag("com.apple.quicktime.make")
        .or(tag("make"))
        .map(String::from);
    meta.camera = camera(
        make,
        tag("com.apple.quicktime.model")
            .or(tag("model"))
            .map(String::from),
    );
    Ok(())
}

/// `±DD.DDDD±DDD.DDDD[±AAA.AAA]/` → (lat, lon).
fn iso6709(s: &str) -> Option<(f64, f64)> {
    let signs: Vec<usize> = s.match_indices(['+', '-']).map(|(i, _)| i).collect();
    let lat = s.get(*signs.first()?..*signs.get(1)?)?.parse().ok()?;
    let end = signs
        .get(2)
        .copied()
        .unwrap_or_else(|| s.find('/').unwrap_or(s.len()));
    Some((lat, s.get(signs[1]..end)?.parse().ok()?))
}

fn set_gps(meta: &mut MediaMeta, coords: Option<(f64, f64)>) {
    if let Some((lat, lon)) = coords
        && lat.is_finite()
        && lon.is_finite()
        && lat.abs() <= 90.0
        && lon.abs() <= 180.0
        && (lat != 0.0 || lon != 0.0)
    {
        (meta.lat, meta.lon) = (Some(lat), Some(lon));
    }
}

fn camera(make: Option<String>, model: Option<String>) -> Option<String> {
    match (make, model) {
        (Some(make), Some(model)) if model.to_lowercase().starts_with(&make.to_lowercase()) => {
            Some(model)
        }
        (Some(make), Some(model)) => Some(format!("{make} {model}")),
        (make, model) => make.or(model),
    }
}

/// A real instant. Without a known offset, use this PC's offset at that instant.
fn set_utc(meta: &mut MediaMeta, ms: i64, offset_min: Option<i32>, source: &str) {
    let offset = offset_min.unwrap_or_else(|| {
        DateTime::from_timestamp_millis(ms).map_or(0, |t| {
            Local
                .offset_from_utc_datetime(&t.naive_utc())
                .local_minus_utc()
                / 60
        })
    });
    (meta.taken_at, meta.tz_offset_min, meta.date_source) = (Some(ms), Some(offset), source.into());
}

/// A wall-clock time with no zone: assume this PC's zone (DST-aware).
fn set_local(meta: &mut MediaMeta, local: NaiveDateTime, source: &str) {
    // In a spring-forward gap the camera clock was not moved yet: use the offset from before it.
    let offset = Local
        .offset_from_local_datetime(&local)
        .earliest()
        .or_else(|| {
            Local
                .offset_from_local_datetime(&(local - TimeDelta::hours(3)))
                .earliest()
        })
        .map_or(0, |o| o.local_minus_utc());
    let ms = local.and_utc().timestamp_millis() - i64::from(offset) * 1000;
    set_utc(meta, ms, Some(offset / 60), source);
}

/// A date (and time, when present) in a camera/app file name, in the photo's local time:
/// `IMG_20261129_123456`, `VID_…`, `PXL_20261129_123456789`, `Screenshot_20261129-123456`,
/// `IMG-20261129-WA0001` (date only), `signal-2026-11-29-123456`, `2026-11-29 12.34.56`,
/// `20261129_123456`.
// ponytail: PXL_ names are UTC on Pixel phones but are read as local like the rest; only matters
// when EXIF is missing.
pub fn date_from_filename(name: &str) -> Option<NaiveDateTime> {
    let b = name.as_bytes();
    (0..b.len())
        .filter(|&i| i == 0 || !b[i - 1].is_ascii_digit())
        .find_map(|i| date_at(b, i))
}

/// Fixed-width decimal at `b[at..at + n]`.
fn num(b: &[u8], at: usize, n: usize) -> Option<u32> {
    let d = b.get(at..at.checked_add(n)?)?;
    d.iter()
        .all(u8::is_ascii_digit)
        .then(|| d.iter().fold(0, |v, c| v * 10 + u32::from(c - b'0')))
}

fn date_at(b: &[u8], i: usize) -> Option<NaiveDateTime> {
    let dashed = b.get(i + 4) == Some(&b'-') && b.get(i + 7) == Some(&b'-');
    let (y, m, d, end) = match dashed {
        true => (num(b, i, 4)?, num(b, i + 5, 2)?, num(b, i + 8, 2)?, i + 10),
        false => (num(b, i, 4)?, num(b, i + 4, 2)?, num(b, i + 6, 2)?, i + 8),
    };
    if b.get(end).is_some_and(u8::is_ascii_digit) || !(1900..=2100).contains(&y) {
        return None; // part of a longer number, or not a plausible year
    }
    let date = NaiveDate::from_ymd_opt(y as i32, m, d)?;
    Some(date.and_time(time_at(b, end).unwrap_or_default()))
}

/// `[_- T]HHMMSS[mmm]` or `[_- T]HH.MM.SS` / `HH-MM-SS` at `b[p..]`.
fn time_at(b: &[u8], p: usize) -> Option<NaiveTime> {
    if !matches!(b.get(p)?, b'_' | b'-' | b' ' | b'T') {
        return None;
    }
    let p = p + 1;
    let (h, m, s, end) = if num(b, p, 6).is_some() {
        (num(b, p, 2)?, num(b, p + 2, 2)?, num(b, p + 4, 2)?, p + 6)
    } else {
        let sep = *b.get(p + 2)?;
        if !matches!(sep, b'.' | b'-') || b.get(p + 5) != Some(&sep) {
            return None;
        }
        (num(b, p, 2)?, num(b, p + 3, 2)?, num(b, p + 6, 2)?, p + 8)
    };
    NaiveTime::from_hms_milli_opt(h, m, s, num(b, end, 3).unwrap_or(0))
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    proptest! {
        /// Any file name: never panics, and a date it finds is a real calendar date.
        #[test]
        fn filename_dates_never_panic(name in r"\PC{0,40}") {
            if let Some(d) = date_from_filename(&name) {
                prop_assert!((1900..=2100).contains(&chrono::Datelike::year(&d)));
            }
        }

        /// Camera-style names round-trip exactly, in the common layouts.
        #[test]
        fn camera_names_round_trip(
            y in 1990i32..2100, m in 1u32..=12, d in 1u32..=28,
            h in 0u32..24, mi in 0u32..60, s in 0u32..60,
            layout in 0usize..4,
        ) {
            let name = match layout {
                0 => format!("IMG_{y:04}{m:02}{d:02}_{h:02}{mi:02}{s:02}.jpg"),
                1 => format!("PXL_{y:04}{m:02}{d:02}_{h:02}{mi:02}{s:02}123.mp4"),
                2 => format!("Screenshot_{y:04}-{m:02}-{d:02}-{h:02}-{mi:02}-{s:02}.png"),
                _ => format!("VID-{y:04}{m:02}{d:02}-WA0001.mp4"),
            };
            let day = NaiveDate::from_ymd_opt(y, m, d).unwrap();
            let want = match layout {
                1 => day.and_hms_milli_opt(h, mi, s, 123),
                3 => day.and_hms_opt(0, 0, 0),
                _ => day.and_hms_opt(h, mi, s),
            }
            .unwrap();
            prop_assert_eq!(date_from_filename(&name), Some(want), "{}", name);
        }
    }
}
