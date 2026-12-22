//! CloudForm's entry in Windows' Programs and Features (Settings → Apps), which Cloudform-Setup.exe
//! makes. Setup writes the version once; after that the service swaps versions by itself (updates
//! from the web app or a phone, and rollbacks), so the server keeps the entry's version and date
//! current: at each start under the service it writes its own version there.
//!
//! The service account may only change values of that one key: Setup's elevated `install` step
//! grants it (since 0.1.72; an install made by an older Setup needs a newer one run once). That adds
//! no new way up: setup and uninstall already run programs from the install folder, which the service
//! account can write.

/// Setup's key: `AppId` in `installer/Cloudform.iss` plus Inno Setup's `_is1`.
#[cfg(windows)]
const ENTRY: &str = r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\{599233AD-78CF-4DE3-81C9-99A305A32CE2}_is1";

/// Lets `account` (the service's) set values of the entry. Run elevated (setup's `install` step);
/// an install without Setup has no entry, which is fine.
#[cfg(windows)]
pub fn allow(account: &str) -> std::io::Result<()> {
    win::allow(win::HKEY_LOCAL_MACHINE, ENTRY, account)
}

/// Writes `version` into the entry (its version, the version in its name, its major and minor numbers, and
/// today as its date) when it shows another one. Nothing to do without Setup's entry.
#[cfg(windows)]
pub fn sync(version: &str) {
    match win::sync(win::HKEY_LOCAL_MACHINE, ENTRY, version) {
        Ok(true) => tracing::info!("Programs and Features now shows CloudForm {version}"),
        Ok(false) => {}
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => tracing::info!(
            "Programs and Features still shows an older CloudForm ({e}). Running the newest Cloudform-Setup.exe once lets updates keep it current."
        ),
    }
}

#[cfg(not(windows))]
pub fn sync(_version: &str) {}

/// Today the way Setup writes the entry's date ("20261130").
#[cfg(windows)]
fn today() -> String {
    chrono::Local::now().format("%Y%m%d").to_string()
}

/// "0.1.62" → (0, 1).
#[cfg_attr(not(windows), allow(dead_code))]
fn major_minor(version: &str) -> Option<(u32, u32)> {
    let mut n = version.split('.').map(|p| p.parse::<u32>().ok());
    Some((n.next()??, n.next()??))
}

#[cfg(windows)]
mod win {
    use std::io;
    use std::ptr::{null, null_mut};

    use windows_sys::Win32::Foundation::{ERROR_SUCCESS, LocalFree};
    use windows_sys::Win32::Security::Authorization::{
        EXPLICIT_ACCESS_W, GRANT_ACCESS, GetSecurityInfo, NO_MULTIPLE_TRUSTEE, SE_REGISTRY_KEY,
        SetEntriesInAclW, SetSecurityInfo, TRUSTEE_IS_NAME, TRUSTEE_IS_UNKNOWN, TRUSTEE_W,
    };
    use windows_sys::Win32::Security::{
        ACL, DACL_SECURITY_INFORMATION, NO_INHERITANCE, PSECURITY_DESCRIPTOR,
    };
    pub use windows_sys::Win32::System::Registry::HKEY_LOCAL_MACHINE;
    use windows_sys::Win32::System::Registry::{
        HKEY, KEY_QUERY_VALUE, KEY_SET_VALUE, KEY_WOW64_64KEY, REG_DWORD, REG_SZ, RRF_RT_REG_SZ,
        RegCloseKey, RegGetValueW, RegOpenKeyExW, RegSetValueExW,
    };

    const READ_CONTROL: u32 = 0x0002_0000;
    const WRITE_DAC: u32 = 0x0004_0000;

    pub(super) fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(Some(0)).collect()
    }

    fn check(code: u32) -> io::Result<()> {
        if code == ERROR_SUCCESS {
            Ok(())
        } else {
            Err(io::Error::from_raw_os_error(code as i32))
        }
    }

    /// An open registry key, closed when dropped.
    pub(super) struct Key(pub(super) HKEY);

    impl Key {
        pub(super) fn open(root: HKEY, path: &str, access: u32) -> io::Result<Key> {
            let mut h: HKEY = null_mut();
            // SAFETY: a null-terminated path that outlives the call; `h` is written on success only.
            check(unsafe {
                RegOpenKeyExW(
                    root,
                    wide(path).as_ptr(),
                    0,
                    access | KEY_WOW64_64KEY,
                    &mut h,
                )
            })?;
            Ok(Key(h))
        }

        pub(super) fn text(&self, name: &str) -> Option<String> {
            let mut buf = [0u16; 512];
            let mut len = (buf.len() * 2) as u32;
            // SAFETY: the buffer and its size in bytes; RegGetValueW null-terminates REG_SZ data.
            let ok = unsafe {
                RegGetValueW(
                    self.0,
                    null(),
                    wide(name).as_ptr(),
                    RRF_RT_REG_SZ,
                    null_mut(),
                    buf.as_mut_ptr().cast(),
                    &mut len,
                )
            };
            (ok == ERROR_SUCCESS).then(|| {
                let n = (len as usize / 2).saturating_sub(1);
                String::from_utf16_lossy(&buf[..n])
            })
        }

        pub(super) fn set_text(&self, name: &str, value: &str) -> io::Result<()> {
            let v = wide(value);
            // SAFETY: the value's bytes, null terminator included, live through the call.
            check(unsafe {
                RegSetValueExW(
                    self.0,
                    wide(name).as_ptr(),
                    0,
                    REG_SZ,
                    v.as_ptr().cast(),
                    (v.len() * 2) as u32,
                )
            })
        }

        fn set_number(&self, name: &str, value: u32) -> io::Result<()> {
            let v = value.to_le_bytes();
            // SAFETY: four bytes of a DWORD that live through the call.
            check(unsafe {
                RegSetValueExW(self.0, wide(name).as_ptr(), 0, REG_DWORD, v.as_ptr(), 4)
            })
        }
    }

    impl Drop for Key {
        fn drop(&mut self) {
            // SAFETY: a key this value opened, closed once.
            unsafe { RegCloseKey(self.0) };
        }
    }

    /// Adds an allow rule for `account` (query and set values) to the key's access list.
    pub(super) fn allow(root: HKEY, path: &str, account: &str) -> io::Result<()> {
        let key = Key::open(root, path, READ_CONTROL | WRITE_DAC)?;
        let mut name = wide(account);
        let mut dacl: *mut ACL = null_mut();
        let mut sd: PSECURITY_DESCRIPTOR = null_mut();
        // SAFETY: GetSecurityInfo fills `dacl` (pointing into `sd`) and `sd`, freed below with
        // LocalFree; the trustee name outlives SetEntriesInAclW, whose new list is freed too.
        unsafe {
            check(GetSecurityInfo(
                key.0 as _,
                SE_REGISTRY_KEY,
                DACL_SECURITY_INFORMATION,
                null_mut(),
                null_mut(),
                &mut dacl,
                null_mut(),
                &mut sd,
            ))?;
            let entry = EXPLICIT_ACCESS_W {
                grfAccessPermissions: KEY_QUERY_VALUE | KEY_SET_VALUE,
                grfAccessMode: GRANT_ACCESS,
                grfInheritance: NO_INHERITANCE,
                Trustee: TRUSTEE_W {
                    pMultipleTrustee: null_mut(),
                    MultipleTrusteeOperation: NO_MULTIPLE_TRUSTEE,
                    TrusteeForm: TRUSTEE_IS_NAME,
                    TrusteeType: TRUSTEE_IS_UNKNOWN,
                    ptstrName: name.as_mut_ptr(),
                },
            };
            let mut new_dacl: *mut ACL = null_mut();
            let made = SetEntriesInAclW(1, &entry, dacl, &mut new_dacl);
            let set = if made == ERROR_SUCCESS {
                SetSecurityInfo(
                    key.0 as _,
                    SE_REGISTRY_KEY,
                    DACL_SECURITY_INFORMATION,
                    null_mut(),
                    null_mut(),
                    new_dacl,
                    null(),
                )
            } else {
                made
            };
            if !new_dacl.is_null() {
                LocalFree(new_dacl as _);
            }
            LocalFree(sd as _);
            check(set)
        }
    }

    /// True when it wrote: the entry showed another version.
    pub(super) fn sync(root: HKEY, path: &str, version: &str) -> io::Result<bool> {
        let key = Key::open(root, path, KEY_QUERY_VALUE | KEY_SET_VALUE)?;
        let old = key.text("DisplayVersion").unwrap_or_default();
        if old == version {
            return Ok(false);
        }
        key.set_text("DisplayVersion", version)?;
        // Setup's name holds the version ("CloudForm 0.1.27", maybe with a mark after it): only
        // that part changes, and a name without it (changed by hand) stays.
        if let Some(name) = key
            .text("DisplayName")
            .filter(|n| !old.is_empty() && n.contains(old.as_str()))
        {
            key.set_text("DisplayName", &name.replacen(old.as_str(), version, 1))?;
        }
        if let Some((major, minor)) = super::major_minor(version) {
            for (name, n) in [
                ("MajorVersion", major),
                ("MinorVersion", minor),
                ("VersionMajor", major),
                ("VersionMinor", minor),
            ] {
                key.set_number(name, n)?;
            }
        }
        // "Installed on" is the day the program last changed, as for programs whose setup updates them.
        key.set_text("InstallDate", &super::today())?;
        Ok(true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn major_and_minor() {
        assert_eq!(major_minor("0.1.62"), Some((0, 1)));
        assert_eq!(major_minor("2.10"), Some((2, 10)));
        assert_eq!(major_minor("dev"), None);
    }

    /// Against a scratch key of this user's own (never Setup's entry in HKLM).
    #[cfg(windows)]
    #[test]
    fn the_entry_follows_the_running_version() {
        use windows_sys::Win32::System::Registry::{
            HKEY, HKEY_CURRENT_USER, KEY_ALL_ACCESS, REG_OPTION_NON_VOLATILE, RegCreateKeyExW,
            RegDeleteTreeW,
        };
        let path = format!(
            r"Software\Cloudform-test-{}\{{599233AD}}_is1",
            std::process::id()
        );
        let mut h: HKEY = std::ptr::null_mut();
        // SAFETY: a null-terminated path; `h` is the new key, closed by `Key`'s drop.
        let made = unsafe {
            RegCreateKeyExW(
                HKEY_CURRENT_USER,
                win::wide(&path).as_ptr(),
                0,
                std::ptr::null(),
                REG_OPTION_NON_VOLATILE,
                KEY_ALL_ACCESS,
                std::ptr::null(),
                &mut h,
                std::ptr::null_mut(),
            )
        };
        assert_eq!(made, 0);
        let key = win::Key(h);
        key.set_text("DisplayVersion", "0.1.20").unwrap();
        key.set_text("DisplayName", "CloudForm 0.1.20").unwrap();
        key.set_text("InstallDate", "20200101").unwrap();

        let day = today();
        assert!(win::sync(HKEY_CURRENT_USER, &path, "0.1.62").unwrap());
        assert_eq!(key.text("DisplayVersion").as_deref(), Some("0.1.62"));
        assert_eq!(key.text("DisplayName").as_deref(), Some("CloudForm 0.1.62"));
        let date = key.text("InstallDate").unwrap();
        assert!(
            date == day || date == today(),
            "the day of the update: {date}"
        );

        key.set_text("InstallDate", "20200101").unwrap();
        assert!(
            !win::sync(HKEY_CURRENT_USER, &path, "0.1.62").unwrap(),
            "nothing to write the second time"
        );
        assert_eq!(
            key.text("InstallDate").as_deref(),
            Some("20200101"),
            "a start without an update keeps the date"
        );

        key.set_text("DisplayName", "CloudForm 0.1.62 (64-bit)")
            .unwrap();
        assert!(win::sync(HKEY_CURRENT_USER, &path, "0.1.63").unwrap());
        assert_eq!(
            key.text("DisplayName").as_deref(),
            Some("CloudForm 0.1.63 (64-bit)"),
            "Setup's mark stays"
        );

        key.set_text("DisplayName", "Our photos").unwrap();
        assert!(win::sync(HKEY_CURRENT_USER, &path, "0.1.64").unwrap());
        assert_eq!(
            key.text("DisplayName").as_deref(),
            Some("Our photos"),
            "a name changed by hand stays"
        );

        // The rule lands in the key's access list (a well-known account stands in for the service's).
        win::allow(HKEY_CURRENT_USER, &path, r"NT AUTHORITY\LOCAL SERVICE").unwrap();
        assert!(win::allow(HKEY_CURRENT_USER, &path, r"NT SERVICE\no-such-service-here").is_err());

        drop(key);
        let top = format!(r"Software\Cloudform-test-{}", std::process::id());
        // SAFETY: a null-terminated path under this user's own key.
        unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, win::wide(&top).as_ptr()) };
        assert!(
            matches!(win::sync(HKEY_CURRENT_USER, &path, "0.1.63"), Err(e) if e.kind() == std::io::ErrorKind::NotFound)
        );
    }
}
