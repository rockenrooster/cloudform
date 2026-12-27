//! Filesystem and Windows helpers: atomic writes, no-replace renames, disk space, DPAPI, keep-awake.

use std::io::Write;
use std::path::Path;

use anyhow::{Context, Result};

/// Forces a file's contents onto the disk. Until then they may be in memory only, for minutes: a power
/// cut leaves the file with its name, size and dates, and zeros inside. So this comes before anything
/// relies on the file, and before it takes the place of another.
pub fn to_disk(path: &Path) -> std::io::Result<()> {
    sync(&std::fs::OpenOptions::new().write(true).open(path)?, path)
}

/// [`to_disk`] for the file at `path`, open as `f`.
fn sync(f: &std::fs::File, _path: &Path) -> std::io::Result<()> {
    f.sync_all()?;
    #[cfg(test)]
    FORCED.lock().unwrap().insert(_path.to_path_buf());
    Ok(())
}

/// What was forced onto the disk so far, by the path each file had then.
#[cfg(test)]
static FORCED: std::sync::LazyLock<
    std::sync::Mutex<std::collections::HashSet<std::path::PathBuf>>,
> = std::sync::LazyLock::new(Default::default);

/// For tests: was the file forced onto the disk while it was at `path`?
#[cfg(test)]
pub fn forced(path: &Path) -> bool {
    FORCED.lock().unwrap().contains(path)
}

/// Writes a whole file, forced onto the disk.
pub fn write(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let mut f = std::fs::File::create(path)?;
    f.write_all(bytes)?;
    sync(&f, path)
}

/// Copies a file and its date, forced onto the disk. Through one handle: a virus scanner may hold a file
/// that was just written, and it couldn't be opened again for that.
pub fn copy(from: &Path, to: &Path) -> std::io::Result<()> {
    let mut src = std::fs::File::open(from)?;
    let mut out = std::io::BufWriter::with_capacity(1 << 20, std::fs::File::create(to)?);
    std::io::copy(&mut src, &mut out)?;
    let f = out.into_inner().map_err(|e| e.into_error())?;
    f.set_modified(src.metadata()?.modified()?)?;
    sync(&f, to)
}

/// Temp file, flush, rename: a crash leaves the old file or the new one, never half of one.
pub fn write_atomic(path: &Path, bytes: &[u8]) -> Result<()> {
    let dir = path.parent().context("no parent dir")?;
    std::fs::create_dir_all(dir)?;
    let tmp = dir.join(format!(
        ".{}.tmp-{}",
        path.file_name().unwrap_or_default().to_string_lossy(),
        std::process::id()
    ));
    write(&tmp, bytes)?;
    std::fs::rename(&tmp, path).with_context(|| format!("replace {}", path.display()))?;
    Ok(())
}

/// Windows' answer while another program has a file open: a sharing or a lock violation.
pub fn in_use(e: &std::io::Error) -> bool {
    cfg!(windows) && matches!(e.raw_os_error(), Some(32 | 33))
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

/// What tells a file's versions apart without reading it: its size, modified time (ms) and change
/// time. The change time moves on every write and every change to the file's metadata, even when a
/// program puts the modified time back (a tag editor that keeps file dates). It is NTFS ChangeTime
/// (100 ns ticks) on Windows and ctime (ns) elsewhere, and is only ever compared.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Stamp {
    pub size: u64,
    pub mtime: i64,
    pub ctime: i64,
}

/// A file's stamp. On Windows the file is opened for its attributes only, which works even while
/// another program holds it open.
#[cfg(windows)]
pub fn stamp(path: &Path) -> std::io::Result<Stamp> {
    use std::os::windows::fs::OpenOptionsExt;
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Storage::FileSystem::{
        FILE_BASIC_INFO, FILE_READ_ATTRIBUTES, FileBasicInfo, GetFileInformationByHandleEx,
    };
    let f = std::fs::OpenOptions::new()
        .access_mode(FILE_READ_ATTRIBUTES)
        .open(path)?;
    let md = f.metadata()?;
    let mut info: FILE_BASIC_INFO = unsafe { std::mem::zeroed() };
    let ok = unsafe {
        GetFileInformationByHandleEx(
            f.as_raw_handle(),
            FileBasicInfo,
            (&raw mut info).cast(),
            size_of::<FILE_BASIC_INFO>() as u32,
        )
    };
    if ok == 0 {
        return Err(std::io::Error::last_os_error());
    }
    Ok(Stamp {
        size: md.len(),
        mtime: mtime_ms(&md),
        ctime: info.ChangeTime,
    })
}

#[cfg(not(windows))]
pub fn stamp(path: &Path) -> std::io::Result<Stamp> {
    let md = std::fs::metadata(path)?;
    Ok(Stamp {
        size: md.len(),
        mtime: mtime_ms(&md),
        ctime: ctime(&md),
    })
}

#[cfg(not(windows))]
fn ctime(md: &std::fs::Metadata) -> i64 {
    use std::os::unix::fs::MetadataExt;
    md.ctime()
        .saturating_mul(1_000_000_000)
        .saturating_add(md.ctime_nsec())
}

/// The change time (as in `Stamp`) of every entry in a folder, by name. On Windows it is read from
/// the folder's own listing, a batch of entries per call, so no file is opened.
#[cfg(windows)]
pub fn change_times(
    dir: &Path,
) -> std::io::Result<std::collections::HashMap<std::ffi::OsString, i64>> {
    use std::os::windows::ffi::OsStringExt;
    use std::os::windows::fs::OpenOptionsExt;
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Foundation::ERROR_NO_MORE_FILES;
    use windows_sys::Win32::Storage::FileSystem::{
        FILE_FLAG_BACKUP_SEMANTICS, FILE_FULL_DIR_INFO, FILE_LIST_DIRECTORY, FileFullDirectoryInfo,
        GetFileInformationByHandleEx,
    };
    let d = std::fs::OpenOptions::new()
        .access_mode(FILE_LIST_DIRECTORY)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS)
        .open(dir)?;
    // 64 KiB, 8-byte aligned like the entries Windows writes into it.
    let mut buf = vec![0u64; 8 * 1024];
    let mut out = std::collections::HashMap::new();
    loop {
        let ok = unsafe {
            GetFileInformationByHandleEx(
                d.as_raw_handle(),
                FileFullDirectoryInfo,
                buf.as_mut_ptr().cast(),
                (buf.len() * 8) as u32,
            )
        };
        if ok == 0 {
            let e = std::io::Error::last_os_error();
            if e.raw_os_error() == Some(ERROR_NO_MORE_FILES as i32) {
                return Ok(out);
            }
            return Err(e);
        }
        let base = buf.as_ptr().cast::<u8>();
        let mut at = 0usize;
        loop {
            // SAFETY: Windows filled the buffer with whole entries, each at an 8-byte boundary,
            // chained by NextEntryOffset (0 on the last); a name runs FileNameLength bytes past
            // FileName, inside the buffer.
            let (next, ctime, name) = unsafe {
                let e = base.add(at).cast::<FILE_FULL_DIR_INFO>();
                let name = std::slice::from_raw_parts(
                    (&raw const (*e).FileName).cast::<u16>(),
                    (*e).FileNameLength as usize / 2,
                );
                ((*e).NextEntryOffset, (*e).ChangeTime, name)
            };
            out.insert(std::ffi::OsString::from_wide(name), ctime);
            if next == 0 {
                break;
            }
            at += next as usize;
        }
    }
}

#[cfg(not(windows))]
pub fn change_times(
    dir: &Path,
) -> std::io::Result<std::collections::HashMap<std::ffi::OsString, i64>> {
    let mut out = std::collections::HashMap::new();
    for e in std::fs::read_dir(dir)? {
        let e = e?;
        if let Ok(md) = e.metadata() {
            out.insert(e.file_name(), ctime(&md));
        }
    }
    Ok(out)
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

/// Every physical disk's health, asked at most `max_age` ago (asking starts PowerShell, and can wake
/// disks). `None` when Windows won't say.
#[cfg(windows)]
pub fn disk_health(max_age: std::time::Duration) -> Option<Vec<DiskHealth>> {
    use std::os::windows::process::CommandExt;
    use std::sync::Mutex;
    type Cached = Option<(i64, Option<Vec<DiskHealth>>)>;
    static CACHE: Mutex<Cached> = Mutex::new(None);
    let now = crate::db::now_ms();
    if let Some((at, v)) = &*CACHE.lock().unwrap_or_else(|p| p.into_inner())
        && (now - at) < max_age.as_millis() as i64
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
pub fn disk_health(_max_age: std::time::Duration) -> Option<Vec<DiskHealth>> {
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

    /// What music sync relies on to see tag edits: a write that keeps the size, with the modified
    /// time put back afterwards (SetFileTime), still moves the change time, both in the file's own
    /// stamp and in its folder's listing. Reading the file or only looking at it moves nothing.
    #[test]
    fn change_time_moves_when_the_date_is_put_back() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("song.mp3");
        std::fs::write(&p, vec![b'x'; 64 * 1024]).unwrap();
        let listed = |p: &Path| change_times(d.path()).unwrap()[p.file_name().unwrap()];
        let first = stamp(&p).unwrap();
        assert_eq!(listed(&p), first.ctime);
        // Room for the clock to tick: NTFS stamps change times with the system time.
        std::thread::sleep(std::time::Duration::from_millis(100));
        std::fs::read(&p).unwrap();
        assert_eq!(stamp(&p).unwrap(), first);
        assert_eq!(listed(&p), first.ctime);

        // A tag editor's edit: new bytes inside the tag's padding, then the old date back.
        let modified = std::fs::metadata(&p).unwrap().modified().unwrap();
        {
            use std::io::{Seek, SeekFrom};
            let mut f = std::fs::OpenOptions::new().write(true).open(&p).unwrap();
            f.seek(SeekFrom::Start(100)).unwrap();
            f.write_all(b"New title").unwrap();
            f.set_modified(modified).unwrap();
        }
        let edited = stamp(&p).unwrap();
        assert_eq!((edited.size, edited.mtime), (first.size, first.mtime));
        assert_ne!(edited.ctime, first.ctime, "change time didn't move");
        assert_eq!(listed(&p), edited.ctime);

        // Only an attribute: the change time moves too (the contents don't).
        std::thread::sleep(std::time::Duration::from_millis(100));
        let mut perm = std::fs::metadata(&p).unwrap().permissions();
        perm.set_readonly(true);
        std::fs::set_permissions(&p, perm.clone()).unwrap();
        #[allow(clippy::permissions_set_readonly_false)]
        perm.set_readonly(false);
        std::fs::set_permissions(&p, perm).unwrap();
        let touched = stamp(&p).unwrap();
        assert_ne!(touched.ctime, edited.ctime);
        assert_eq!(listed(&p), touched.ctime);
    }

    #[cfg(windows)]
    #[test]
    fn dpapi_roundtrip() {
        let s = protect(b"ghp_example").unwrap();
        assert_ne!(s, b"ghp_example");
        assert_eq!(unprotect(&s).unwrap(), b"ghp_example");
    }
}
