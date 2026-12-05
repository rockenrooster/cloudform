//! Filesystem and Windows helpers: atomic writes, no-replace renames, disk space, DPAPI, keep-awake.

use std::io::Write;
use std::path::Path;

use anyhow::{Context, Result};

/// Temp file, flush, rename: a crash leaves the old file or the new one, never half of one.
pub fn write_atomic(path: &Path, bytes: &[u8]) -> Result<()> {
    let dir = path.parent().context("no parent dir")?;
    std::fs::create_dir_all(dir)?;
    let tmp = dir.join(format!(
        ".{}.tmp-{}",
        path.file_name().unwrap_or_default().to_string_lossy(),
        std::process::id()
    ));
    {
        let mut f = std::fs::File::create(&tmp)?;
        f.write_all(bytes)?;
        f.sync_all()?;
    }
    std::fs::rename(&tmp, path).with_context(|| format!("replace {}", path.display()))?;
    Ok(())
}

/// Renames within a drive, failing if `to` exists (std::fs::rename would replace it on Windows).
#[cfg(windows)]
pub fn rename_no_replace(from: &Path, to: &Path) -> std::io::Result<()> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Storage::FileSystem::{MOVEFILE_WRITE_THROUGH, MoveFileExW};
    let f: Vec<u16> = from.as_os_str().encode_wide().chain(Some(0)).collect();
    let t: Vec<u16> = to.as_os_str().encode_wide().chain(Some(0)).collect();
    // No MOVEFILE_REPLACE_EXISTING and no MOVEFILE_COPY_ALLOWED: same drive only, never overwrite.
    let ok = unsafe { MoveFileExW(f.as_ptr(), t.as_ptr(), MOVEFILE_WRITE_THROUGH) };
    if ok == 0 {
        Err(std::io::Error::last_os_error())
    } else {
        Ok(())
    }
}

#[cfg(not(windows))]
pub fn rename_no_replace(from: &Path, to: &Path) -> std::io::Result<()> {
    if to.exists() {
        return Err(std::io::Error::new(
            std::io::ErrorKind::AlreadyExists,
            "target exists",
        ));
    }
    std::fs::rename(from, to)
}

/// (free, total) bytes on the drive holding `path`.
#[cfg(windows)]
pub fn disk_space(path: &Path) -> Option<(u64, u64)> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
    let w: Vec<u16> = path.as_os_str().encode_wide().chain(Some(0)).collect();
    let (mut free, mut total, mut _all) = (0u64, 0u64, 0u64);
    let ok = unsafe { GetDiskFreeSpaceExW(w.as_ptr(), &mut free, &mut total, &mut _all) };
    (ok != 0).then_some((free, total))
}

#[cfg(not(windows))]
pub fn disk_space(_path: &Path) -> Option<(u64, u64)> {
    None
}

/// Keeps the PC from sleeping while this process runs (the plan's "the PC must never sleep").
#[cfg(windows)]
pub fn keep_awake() {
    std::thread::Builder::new()
        .name("keep-awake".into())
        .spawn(|| {
            use windows_sys::Win32::System::Power::{
                ES_CONTINUOUS, ES_SYSTEM_REQUIRED, SetThreadExecutionState,
            };
            unsafe { SetThreadExecutionState(ES_CONTINUOUS | ES_SYSTEM_REQUIRED) };
            // The request lasts as long as this thread lives.
            loop {
                std::thread::park();
            }
        })
        .ok();
}

#[cfg(not(windows))]
pub fn keep_awake() {}

/// Encrypts a secret for this machine (Windows DPAPI). Elsewhere it is stored as-is.
#[cfg(windows)]
pub fn protect(data: &[u8]) -> Result<Vec<u8>> {
    use windows_sys::Win32::Security::Cryptography::{
        CRYPT_INTEGER_BLOB, CRYPTPROTECT_LOCAL_MACHINE, CryptProtectData,
    };
    let input = CRYPT_INTEGER_BLOB {
        cbData: data.len() as u32,
        pbData: data.as_ptr() as *mut u8,
    };
    let mut out = CRYPT_INTEGER_BLOB {
        cbData: 0,
        pbData: std::ptr::null_mut(),
    };
    let ok = unsafe {
        CryptProtectData(
            &input,
            std::ptr::null(),
            std::ptr::null(),
            std::ptr::null(),
            std::ptr::null(),
            CRYPTPROTECT_LOCAL_MACHINE,
            &mut out,
        )
    };
    if ok == 0 {
        anyhow::bail!(
            "CryptProtectData failed: {}",
            std::io::Error::last_os_error()
        );
    }
    let v = unsafe { std::slice::from_raw_parts(out.pbData, out.cbData as usize).to_vec() };
    unsafe { windows_sys::Win32::Foundation::LocalFree(out.pbData as _) };
    Ok(v)
}

#[cfg(windows)]
pub fn unprotect(data: &[u8]) -> Result<Vec<u8>> {
    use windows_sys::Win32::Security::Cryptography::{CRYPT_INTEGER_BLOB, CryptUnprotectData};
    let input = CRYPT_INTEGER_BLOB {
        cbData: data.len() as u32,
        pbData: data.as_ptr() as *mut u8,
    };
    let mut out = CRYPT_INTEGER_BLOB {
        cbData: 0,
        pbData: std::ptr::null_mut(),
    };
    let ok = unsafe {
        CryptUnprotectData(
            &input,
            std::ptr::null_mut(),
            std::ptr::null(),
            std::ptr::null(),
            std::ptr::null(),
            0,
            &mut out,
        )
    };
    if ok == 0 {
        anyhow::bail!(
            "CryptUnprotectData failed: {}",
            std::io::Error::last_os_error()
        );
    }
    let v = unsafe { std::slice::from_raw_parts(out.pbData, out.cbData as usize).to_vec() };
    unsafe { windows_sys::Win32::Foundation::LocalFree(out.pbData as _) };
    Ok(v)
}

#[cfg(not(windows))]
pub fn protect(data: &[u8]) -> Result<Vec<u8>> {
    Ok(data.to_vec())
}

#[cfg(not(windows))]
pub fn unprotect(data: &[u8]) -> Result<Vec<u8>> {
    Ok(data.to_vec())
}

/// BLAKE3 of a file, lowercase hex: of its plaintext when it's encrypted (fails while locked).
pub fn hash_file(path: &Path) -> std::io::Result<String> {
    crate::crypto::hash_file(path)
}

/// Drops Windows' `\\?\` prefix from a resolved path (not from UNC ones), so it compares with
/// paths as they're stored.
pub fn strip_verbatim(p: std::path::PathBuf) -> std::path::PathBuf {
    let s = p.to_string_lossy();
    match s.strip_prefix(r"\\?\") {
        Some(rest) if !rest.starts_with("UNC") => std::path::PathBuf::from(rest),
        _ => p,
    }
}

/// A folder as Windows names it for good (case, short names and junctions resolved), so two folders
/// compare however they were typed. One that doesn't exist yet stays as given.
pub fn resolved(p: &Path) -> std::path::PathBuf {
    std::fs::canonicalize(p)
        .map(strip_verbatim)
        .unwrap_or_else(|_| p.to_path_buf())
}

/// The library `dir` is inside, or that is inside `dir`.
pub fn overlapping<'a>(
    libs: &'a [crate::library::Library],
    dir: &Path,
) -> Option<&'a crate::library::Library> {
    let p = resolved(dir);
    libs.iter()
        .find(|l| p.starts_with(&l.path) || l.path.starts_with(&p))
}

/// Gives a file a modified time (ms since 1970), leaving its contents alone.
pub fn set_mtime_ms(path: &Path, ms: i64) -> std::io::Result<()> {
    let t = std::time::UNIX_EPOCH + std::time::Duration::from_millis(ms.max(0) as u64);
    std::fs::OpenOptions::new()
        .write(true)
        .open(path)?
        .set_modified(t)
}

pub fn mtime_ms(md: &std::fs::Metadata) -> i64 {
    md.modified()
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

/// One physical disk's health, as Windows reports it (`Get-PhysicalDisk`; no admin rights needed).
#[derive(Debug, Clone, PartialEq)]
pub struct DiskHealth {
    pub name: String,
    /// Serial number (or the disk's id), for telling alerts apart.
    pub id: String,
    /// "Healthy", "Warning", "Unhealthy" or "Unknown".
    pub health: String,
    pub status: String,
}

/// Reads `Get-PhysicalDisk | ConvertTo-Json` output (one object or an array).
pub fn parse_disks(json: &str) -> Option<Vec<DiskHealth>> {
    let v: serde_json::Value = serde_json::from_str(json.trim()).ok()?;
    let list = match v {
        serde_json::Value::Array(a) => a,
        o @ serde_json::Value::Object(_) => vec![o],
        _ => return None,
    };
    let text = |d: &serde_json::Value, k: &str| match &d[k] {
        serde_json::Value::String(s) => s.trim().to_string(),
        serde_json::Value::Null => String::new(),
        other => other.to_string(),
    };
    Some(
        list.iter()
            .map(|d| DiskHealth {
                name: text(d, "FriendlyName"),
                id: Some(text(d, "SerialNumber"))
                    .filter(|s| !s.is_empty())
                    .unwrap_or_else(|| text(d, "FriendlyName")),
                health: text(d, "HealthStatus"),
                status: text(d, "OperationalStatus"),
            })
            .collect(),
    )
}

/// Every physical disk's health, cached for 30 minutes (asking starts PowerShell). `None` when
/// Windows won't say.
#[cfg(windows)]
pub fn disk_health() -> Option<Vec<DiskHealth>> {
    use std::os::windows::process::CommandExt;
    use std::sync::Mutex;
    type Cached = Option<(i64, Option<Vec<DiskHealth>>)>;
    static CACHE: Mutex<Cached> = Mutex::new(None);
    let now = crate::db::now_ms();
    if let Some((at, v)) = &*CACHE.lock().unwrap_or_else(|p| p.into_inner())
        && now - at < 30 * 60_000
    {
        return v.clone();
    }
    let out = std::process::Command::new("powershell")
        .args([
            "-NoProfile",
            "-NonInteractive",
            "-Command",
            "Get-PhysicalDisk | Select-Object FriendlyName, SerialNumber, HealthStatus, @{n='OperationalStatus';e={\"$($_.OperationalStatus)\"}} | ConvertTo-Json -Compress",
        ])
        .creation_flags(0x0800_0000) // CREATE_NO_WINDOW
        .output()
        .ok()
        .filter(|o| o.status.success());
    let v = out.and_then(|o| parse_disks(&String::from_utf8_lossy(&o.stdout)));
    *CACHE.lock().unwrap_or_else(|p| p.into_inner()) = Some((now, v.clone()));
    v
}

#[cfg(not(windows))]
pub fn disk_health() -> Option<Vec<DiskHealth>> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_disk_health() {
        let one = r#"{"FriendlyName":"WDC WD80","SerialNumber":"VGGSD0TG","HealthStatus":"Warning","OperationalStatus":"Predictive Failure"}"#;
        assert_eq!(
            parse_disks(one).unwrap(),
            vec![DiskHealth {
                name: "WDC WD80".into(),
                id: "VGGSD0TG".into(),
                health: "Warning".into(),
                status: "Predictive Failure".into()
            }]
        );
        let many = r#"[{"FriendlyName":"A","SerialNumber":null,"HealthStatus":"Healthy","OperationalStatus":"OK"},{"FriendlyName":"B","SerialNumber":"2","HealthStatus":2,"OperationalStatus":"OK"}]"#;
        let d = parse_disks(many).unwrap();
        assert_eq!((d[0].id.as_str(), d[1].health.as_str()), ("A", "2"));
        assert_eq!(parse_disks(""), None);
    }

    #[test]
    fn atomic_write_replaces_whole_file() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("x.json");
        write_atomic(&p, b"one").unwrap();
        write_atomic(&p, b"two").unwrap();
        assert_eq!(std::fs::read(&p).unwrap(), b"two");
    }

    #[cfg(windows)]
    #[test]
    fn dpapi_roundtrip() {
        let s = protect(b"ghp_example").unwrap();
        assert_ne!(s, b"ghp_example");
        assert_eq!(unprotect(&s).unwrap(), b"ghp_example");
    }
}
