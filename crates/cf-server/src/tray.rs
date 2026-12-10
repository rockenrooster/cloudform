//! Tray icon for whoever is signed in to the PC: CloudForm's mark, in colour while CloudForm
//! answers, grey while it doesn't. Click to open the web app; right-click for Pair a phone, Health, Updates and Hide.
//! Built into `cloudform-tray.exe` (a windowless program); setup starts it at every sign-in.

use std::net::{SocketAddr, TcpStream};
use std::path::Path;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use anyhow::{Result, bail};
use windows_sys::Win32::Foundation::{
    CloseHandle, ERROR_ALREADY_EXISTS, GetLastError, HWND, LPARAM, LRESULT, POINT, WPARAM,
};
use windows_sys::Win32::Graphics::Gdi::{CreateBitmap, DeleteObject};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::Threading::CreateMutexW;
use windows_sys::Win32::UI::HiDpi::{
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext,
};
use windows_sys::Win32::UI::Shell::{
    NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NIM_MODIFY, NOTIFYICONDATAW,
    Shell_NotifyIconW, ShellExecuteW,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreateIconIndirect, CreatePopupMenu, CreateWindowExW, DefWindowProcW, DestroyIcon,
    DestroyMenu, DispatchMessageW, FindWindowW, GetCursorPos, GetMessageW, GetSystemMetrics, HICON,
    ICONINFO, MF_SEPARATOR, MF_STRING, MSG, PostMessageW, PostQuitMessage, RegisterClassW,
    RegisterWindowMessageW, SM_CXSMICON, SW_SHOWNORMAL, SetForegroundWindow, SetMenuDefaultItem,
    TPM_BOTTOMALIGN, TPM_RIGHTBUTTON, TrackPopupMenu, TranslateMessage, WM_APP, WM_COMMAND,
    WM_CONTEXTMENU, WM_LBUTTONUP, WM_RBUTTONUP, WNDCLASSW,
};

const WM_TRAY: u32 = WM_APP + 1;
const WM_STATUS: u32 = WM_APP + 2;
const WM_RELAUNCH: u32 = WM_APP + 3;
const ID_OPEN: usize = 1;
const ID_HEALTH: usize = 2;
const ID_QUIT: usize = 3;
const ID_PAIR: usize = 4;
const ID_UPDATES: usize = 5;
const CLASS: &str = "CloudformTray";

static PORT: OnceLock<u16> = OnceLock::new();
static TASKBAR_CREATED: OnceLock<u32> = OnceLock::new();
/// When the web app was last opened (ms): a double-click is two clicks, but one browser tab.
static LAST_OPEN: AtomicU64 = AtomicU64::new(0);
/// An update replaced this program: start the new one on the way out.
static RELAUNCH: AtomicBool = AtomicBool::new(false);

/// A program file's size and time, to notice an update swapping in a new one.
fn stamp(p: &Path) -> Option<(u64, SystemTime)> {
    let m = std::fs::metadata(p).ok()?;
    Some((m.len(), m.modified().ok()?))
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(Some(0)).collect()
}

/// Does CloudForm answer on this PC?
fn running(port: u16) -> bool {
    use std::io::{Read, Write};
    let addr = SocketAddr::from(([127, 0, 0, 1], port));
    let Ok(mut s) = TcpStream::connect_timeout(&addr, Duration::from_secs(2)) else {
        return false;
    };
    let _ = s.set_read_timeout(Some(Duration::from_secs(3)));
    let req = "GET /health HTTP/1.0\r\nHost: localhost\r\nConnection: close\r\n\r\n";
    let mut buf = String::new();
    s.write_all(req.as_bytes()).is_ok()
        && s.read_to_string(&mut buf).is_ok()
        && buf.starts_with("HTTP/1.")
        && buf.contains(" 200 ")
        && buf.contains("\"ok\"")
}

/// CloudForm's mark: a sun over two hills on a dark-blue tile, in the 64-unit square of the app
/// icon (web/static/favicon.svg). Colours as RGB.
const TILE: [f32; 3] = [19.0, 48.0, 79.0];
const SUN: [f32; 3] = [255.0, 194.0, 75.0];
const HILL_BACK: [f32; 3] = [140.0, 194.0, 255.0];
const HILL_FRONT: [f32; 3] = [59.0, 130.0, 214.0];

fn inside_circle(x: f32, y: f32, cx: f32, cy: f32, r: f32) -> bool {
    (x - cx) * (x - cx) + (y - cy) * (y - cy) <= r * r
}

/// The tile: 64 units square with corners of 16.
fn inside_tile(x: f32, y: f32) -> bool {
    let (qx, qy) = ((x - 32.0).abs() - 16.0, (y - 32.0).abs() - 16.0);
    (0.0..=64.0).contains(&x)
        && (0.0..=64.0).contains(&y)
        && (qx <= 0.0 || qy <= 0.0 || qx * qx + qy * qy <= 16.0 * 16.0)
}

/// The mark as `n`×`n` BGRA pixels (straight alpha), 4×4 samples a pixel for smooth edges; `up`
/// false greys it.
fn mark_pixels(n: usize, up: bool) -> Vec<u8> {
    const SS: usize = 4;
    let unit = 64.0 / n as f32;
    let mut out = vec![0u8; n * n * 4];
    for y in 0..n {
        for x in 0..n {
            let (mut sum, mut hits) = ([0f32; 3], 0usize);
            for sy in 0..SS {
                for sx in 0..SS {
                    let ux = (x as f32 + (sx as f32 + 0.5) / SS as f32) * unit;
                    let uy = (y as f32 + (sy as f32 + 0.5) / SS as f32) * unit;
                    if !inside_tile(ux, uy) {
                        continue;
                    }
                    let mut c = TILE;
                    if inside_circle(ux, uy, 40.0, 25.0, 10.0) {
                        c = SUN;
                    }
                    for (cx, cy, hill) in [(19.0, 63.0, HILL_BACK), (50.0, 67.0, HILL_FRONT)] {
                        if inside_circle(ux, uy, cx, cy, 26.0) {
                            for i in 0..3 {
                                c[i] = c[i] * 0.05 + hill[i] * 0.95;
                            }
                        }
                    }
                    for i in 0..3 {
                        sum[i] += c[i];
                    }
                    hits += 1;
                }
            }
            if hits == 0 {
                continue;
            }
            let mut c = sum.map(|v| v / hits as f32);
            if !up {
                let grey = 0.299 * c[0] + 0.587 * c[1] + 0.114 * c[2];
                c = [grey; 3];
            }
            let i = (y * n + x) * 4;
            out[i..i + 4].copy_from_slice(&[
                c[2].round() as u8,
                c[1].round() as u8,
                c[0].round() as u8,
                (hits * 255 / (SS * SS)) as u8,
            ]);
        }
    }
    out
}

/// The mark at the tray's own size (16 px at 100% scaling, 24 at 150%, 32 at 200%), so it's sharp.
fn mark(up: bool) -> HICON {
    // SAFETY: a plain metrics query.
    let n = unsafe { GetSystemMetrics(SM_CXSMICON) }.clamp(16, 64) as usize;
    let px = mark_pixels(n, up);
    let mask = vec![0u8; n.div_ceil(16) * 2 * n]; // 1 bit a pixel, rows padded to whole words
    // SAFETY: the pixel buffers outlive the calls; the bitmaps are freed after the icon copies them.
    unsafe {
        let color = CreateBitmap(n as i32, n as i32, 1, 32, px.as_ptr().cast());
        let mono = CreateBitmap(n as i32, n as i32, 1, 1, mask.as_ptr().cast());
        let info = ICONINFO {
            fIcon: 1,
            xHotspot: 0,
            yHotspot: 0,
            hbmMask: mono,
            hbmColor: color,
        };
        let icon = CreateIconIndirect(&info);
        DeleteObject(color);
        DeleteObject(mono);
        icon
    }
}

fn set_icon(hwnd: HWND, up: bool, msg: u32) {
    let tip = if up {
        format!(
            "CloudForm is running (port {})",
            PORT.get().copied().unwrap_or(0)
        )
    } else {
        "CloudForm isn't answering. Open Health for details.".to_string()
    };
    // SAFETY: plain struct filled field by field; the icon is copied by the shell, then freed.
    unsafe {
        let mut nid: NOTIFYICONDATAW = std::mem::zeroed();
        nid.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
        nid.hWnd = hwnd;
        nid.uID = 1;
        nid.uFlags = NIF_ICON | NIF_TIP | NIF_MESSAGE;
        nid.uCallbackMessage = WM_TRAY;
        nid.hIcon = mark(up);
        for (i, c) in tip.encode_utf16().take(nid.szTip.len() - 1).enumerate() {
            nid.szTip[i] = c;
        }
        Shell_NotifyIconW(msg, &nid);
        DestroyIcon(nid.hIcon);
    }
}

fn remove_icon(hwnd: HWND) {
    // SAFETY: identifies the icon by window and id only.
    unsafe {
        let mut nid: NOTIFYICONDATAW = std::mem::zeroed();
        nid.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
        nid.hWnd = hwnd;
        nid.uID = 1;
        Shell_NotifyIconW(NIM_DELETE, &nid);
    }
}

fn open(path: &str) {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as u64);
    if now.saturating_sub(LAST_OPEN.swap(now, Ordering::Relaxed)) < 1500 {
        return;
    }
    let url = wide(&format!(
        "http://localhost:{}{path}",
        PORT.get().copied().unwrap_or(8420)
    ));
    let verb = wide("open");
    // At normal priority: a browser this starts would otherwise inherit the tray's lowest one.
    // SAFETY: null-terminated strings that live through the call.
    crate::priority::normal_for(|| unsafe {
        ShellExecuteW(
            std::ptr::null_mut(),
            verb.as_ptr(),
            url.as_ptr(),
            std::ptr::null(),
            std::ptr::null(),
            SW_SHOWNORMAL,
        );
    });
}

fn menu(hwnd: HWND) {
    // SAFETY: a popup menu owned by this thread, destroyed after it closes.
    unsafe {
        let m = CreatePopupMenu();
        let items = [
            (ID_OPEN, wide("Open CloudForm")),
            (ID_PAIR, wide("Pair a phone")),
            (ID_HEALTH, wide("Health")),
            (ID_UPDATES, wide("Updates")),
            (0, Vec::new()),
            (ID_QUIT, wide("Hide this icon (CloudForm keeps running)")),
        ];
        for (id, label) in &items {
            if *id == 0 {
                AppendMenuW(m, MF_SEPARATOR, 0, std::ptr::null());
            } else {
                AppendMenuW(m, MF_STRING, *id, label.as_ptr());
            }
        }
        SetMenuDefaultItem(m, ID_OPEN as u32, 0); // bold: what a click on the icon does
        let mut pt = POINT { x: 0, y: 0 };
        GetCursorPos(&mut pt);
        // Without this the menu doesn't close when you click elsewhere.
        SetForegroundWindow(hwnd);
        TrackPopupMenu(
            m,
            TPM_RIGHTBUTTON | TPM_BOTTOMALIGN,
            pt.x,
            pt.y,
            0,
            hwnd,
            std::ptr::null(),
        );
        DestroyMenu(m);
    }
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_TRAY => {
            match (lp as u32) & 0xFFFF {
                WM_LBUTTONUP => open("/"),
                WM_RBUTTONUP | WM_CONTEXTMENU => menu(hwnd),
                _ => {}
            }
            0
        }
        WM_STATUS => {
            set_icon(hwnd, wp != 0, NIM_MODIFY);
            0
        }
        WM_RELAUNCH => {
            RELAUNCH.store(true, Ordering::Relaxed);
            remove_icon(hwnd);
            // SAFETY: ends this thread's message loop; `run` starts the new program after it.
            unsafe { PostQuitMessage(0) };
            0
        }
        WM_COMMAND => {
            match wp & 0xFFFF {
                ID_OPEN => open("/"),
                ID_PAIR => open("/settings/devices"),
                ID_HEALTH => open("/settings/health"),
                ID_UPDATES => open("/settings/updates"),
                ID_QUIT => {
                    remove_icon(hwnd);
                    // SAFETY: ends this thread's message loop.
                    unsafe { PostQuitMessage(0) };
                }
                _ => {}
            }
            0
        }
        // Explorer restarted: put the icon back.
        m if Some(&m) == TASKBAR_CREATED.get() => {
            set_icon(hwnd, false, NIM_ADD);
            0
        }
        // SAFETY: default handling for everything else.
        _ => unsafe { DefWindowProcW(hwnd, msg, wp, lp) },
    }
}

/// Closes the icon if one runs for this user (before setup replaces or removes its program), and
/// waits up to 5 seconds for it to go.
pub fn close_running() {
    let class = wide(CLASS);
    // SAFETY: looks up a window by class and posts to it; both calls are thread-safe.
    unsafe {
        for _ in 0..50 {
            let hwnd = FindWindowW(class.as_ptr(), std::ptr::null());
            if hwnd.is_null() {
                return;
            }
            PostMessageW(hwnd, WM_COMMAND, ID_QUIT, 0);
            std::thread::sleep(Duration::from_millis(100));
        }
    }
}

/// Runs the tray icon until it's hidden; `open_now` also opens the web app (the Start menu
/// shortcut). A second copy for the same user only does that, then exits.
pub fn run(port: u16, open_now: bool) -> Result<()> {
    let _ = PORT.set(port);
    // Sizes in real pixels: a sharp icon (and menu) on scaled displays, not a stretched 16 px one.
    // SAFETY: called once, before any window exists.
    unsafe {
        SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }
    if open_now {
        open("/");
    }
    let name = wide("Local\\CloudformTray");
    // SAFETY: a named mutex held for the life of the process (single instance per user).
    let guard = unsafe { CreateMutexW(std::ptr::null(), 0, name.as_ptr()) };
    if unsafe { GetLastError() } == ERROR_ALREADY_EXISTS {
        return Ok(());
    }
    let class = wide(CLASS);
    // SAFETY: registers a window class and creates a hidden window that receives the tray's
    // messages; the message loop below runs on this same thread.
    let hwnd = unsafe {
        let _ = TASKBAR_CREATED.set(RegisterWindowMessageW(wide("TaskbarCreated").as_ptr()));
        let hinst = GetModuleHandleW(std::ptr::null());
        let wc = WNDCLASSW {
            lpfnWndProc: Some(wndproc),
            hInstance: hinst,
            lpszClassName: class.as_ptr(),
            ..std::mem::zeroed()
        };
        RegisterClassW(&wc);
        CreateWindowExW(
            0,
            class.as_ptr(),
            class.as_ptr(),
            0,
            0,
            0,
            0,
            0,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            hinst,
            std::ptr::null(),
        )
    };
    if hwnd.is_null() {
        bail!("couldn't create the tray window");
    }
    set_icon(hwnd, running(port), NIM_ADD);
    // An update swaps in a new program file while this one runs (supervisor::refresh_root_exe).
    // Once it has settled (the same at two checks in a row, so the copy is done), this copy starts
    // the new one and steps aside: changes show at once, not at the next sign-in.
    let exe = std::env::current_exe().ok();
    let started = exe.as_deref().and_then(stamp);
    // Check every 30 seconds off the UI thread; the window gets the result as a message.
    let target = hwnd as usize;
    let watched = exe.clone();
    std::thread::spawn(move || {
        let mut seen = None;
        loop {
            std::thread::sleep(Duration::from_secs(30));
            let up = running(port) as usize;
            // SAFETY: posting to a window owned by the UI thread is thread-safe.
            if unsafe { PostMessageW(target as HWND, WM_STATUS, up, 0) } == 0 {
                return;
            }
            let now = watched.as_deref().and_then(stamp);
            if started.is_some() && now.is_some() && now != started {
                if now == seen {
                    // SAFETY: as above.
                    unsafe { PostMessageW(target as HWND, WM_RELAUNCH, 0, 0) };
                    return;
                }
                seen = now;
            }
        }
    });
    // SAFETY: the standard message loop.
    unsafe {
        let mut msg: MSG = std::mem::zeroed();
        while GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) > 0 {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
    remove_icon(hwnd);
    if RELAUNCH.load(Ordering::Relaxed)
        && let Some(exe) = exe
    {
        // Let go of the one-copy-per-user lock first, so the new program can take it.
        // SAFETY: the handle came from CreateMutexW above and isn't used after this.
        unsafe { CloseHandle(guard) };
        let _ = std::process::Command::new(exe)
            .args(["--port", &port.to_string()])
            .spawn();
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    #[test]
    fn stamp_changes_when_the_file_is_replaced() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("cloudform-tray.exe");
        std::fs::write(&p, b"old program").unwrap();
        let before = super::stamp(&p);
        assert!(before.is_some());
        std::fs::write(&p, b"the new, longer program").unwrap();
        assert_ne!(super::stamp(&p), before);
        assert_eq!(super::stamp(&d.path().join("missing.exe")), None);
    }

    #[test]
    fn mark_is_the_sun_over_hills_with_round_corners() {
        let n = 32;
        let px = |p: &[u8], x: usize, y: usize| -> [u8; 4] {
            p[(y * n + x) * 4..][..4].try_into().unwrap()
        };
        let on = super::mark_pixels(n, true);
        // The sun (centre 40,25 of 64): yellow, solid. Stored as BGRA.
        assert_eq!(px(&on, 20, 12), [75, 194, 255, 255]);
        // The tile between the sun and the corner: dark blue.
        assert_eq!(px(&on, 6, 10), [79, 48, 19, 255]);
        // The front hill near the bottom right.
        let h = px(&on, 26, 30);
        assert!(h[3] == 255 && h[0] > h[1] && h[1] > h[2], "{h:?}");
        // Round corners: the very corner is clear, and the curve's edge is smooth (part covered).
        assert_eq!(px(&on, 0, 0)[3], 0);
        let edge = px(&on, 2, 2)[3];
        assert!(edge > 0 && edge < 255, "{edge}");
        // Grey while CloudForm doesn't answer: same shape and coverage, no colour.
        let off = super::mark_pixels(n, false);
        for (a, b) in on.chunks(4).zip(off.chunks(4)) {
            assert_eq!(a[3], b[3]);
            assert!(b[0] == b[1] && b[1] == b[2]);
        }
    }

    use super::*;
    use std::io::{Read, Write};

    #[test]
    fn health_check_reads_the_answer() {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = l.local_addr().unwrap().port();
        std::thread::spawn(move || {
            for body in ["{\"status\":\"ok\",\"version\":\"0.1.0\"}", "busy"] {
                let (mut s, _) = l.accept().unwrap();
                let mut req = [0u8; 512];
                let _ = s.read(&mut req);
                let status = if body == "busy" {
                    "503 Service Unavailable"
                } else {
                    "200 OK"
                };
                let _ = write!(
                    s,
                    "HTTP/1.1 {status}\r\nContent-Length: {}\r\n\r\n{body}",
                    body.len()
                );
            }
        });
        assert!(running(port), "a healthy server is running");
        assert!(!running(port), "an error answer isn't");
        drop(std::net::TcpListener::bind("127.0.0.1:0").unwrap());
        assert!(!running(1), "nothing listening");
    }
}
