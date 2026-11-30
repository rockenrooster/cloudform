//! Tray icon for whoever is signed in to the PC: green while Cloudform answers, grey while it
//! doesn't. Click to open the web app; right-click for Pair a phone, Health, Updates and Hide.
//! Built into `cloudform-tray.exe` (a windowless program); setup starts it at every sign-in.

use std::net::{SocketAddr, TcpStream};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use anyhow::{Result, bail};
use windows_sys::Win32::Foundation::{
    ERROR_ALREADY_EXISTS, GetLastError, HWND, LPARAM, LRESULT, POINT, WPARAM,
};
use windows_sys::Win32::Graphics::Gdi::{CreateBitmap, DeleteObject};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::Threading::CreateMutexW;
use windows_sys::Win32::UI::Shell::{
    NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NIM_MODIFY, NOTIFYICONDATAW,
    Shell_NotifyIconW, ShellExecuteW,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreateIconIndirect, CreatePopupMenu, CreateWindowExW, DefWindowProcW, DestroyIcon,
    DestroyMenu, DispatchMessageW, FindWindowW, GetCursorPos, GetMessageW, HICON, ICONINFO,
    MF_SEPARATOR, MF_STRING, MSG, PostMessageW, PostQuitMessage, RegisterClassW,
    RegisterWindowMessageW, SW_SHOWNORMAL, SetForegroundWindow, SetMenuDefaultItem,
    TPM_BOTTOMALIGN, TPM_RIGHTBUTTON, TrackPopupMenu, TranslateMessage, WM_APP, WM_COMMAND,
    WM_CONTEXTMENU, WM_LBUTTONUP, WM_RBUTTONUP, WNDCLASSW,
};

const WM_TRAY: u32 = WM_APP + 1;
const WM_STATUS: u32 = WM_APP + 2;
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

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(Some(0)).collect()
}

/// Does Cloudform answer on this PC?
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

/// A 16×16 dot: Cloudform's green when running, grey when not.
fn dot(up: bool) -> HICON {
    let (r, g, b) = if up {
        (0x3b, 0xb2, 0x73)
    } else {
        (0x8a, 0x8f, 0x98)
    };
    let mut px = [0u8; 16 * 16 * 4];
    for y in 0..16 {
        for x in 0..16 {
            let (dx, dy) = (x as f32 - 7.5, y as f32 - 7.5);
            if dx * dx + dy * dy <= 6.5 * 6.5 {
                let i = (y * 16 + x) * 4;
                px[i..i + 4].copy_from_slice(&[b, g, r, 255]);
            }
        }
    }
    let mask = [0u8; 16 * 2];
    // SAFETY: the pixel buffers outlive the calls; the bitmaps are freed after the icon copies them.
    unsafe {
        let color = CreateBitmap(16, 16, 1, 32, px.as_ptr().cast());
        let mono = CreateBitmap(16, 16, 1, 1, mask.as_ptr().cast());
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
            "Cloudform is running (port {})",
            PORT.get().copied().unwrap_or(0)
        )
    } else {
        "Cloudform isn't answering. Open Health for details.".to_string()
    };
    // SAFETY: plain struct filled field by field; the icon is copied by the shell, then freed.
    unsafe {
        let mut nid: NOTIFYICONDATAW = std::mem::zeroed();
        nid.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
        nid.hWnd = hwnd;
        nid.uID = 1;
        nid.uFlags = NIF_ICON | NIF_TIP | NIF_MESSAGE;
        nid.uCallbackMessage = WM_TRAY;
        nid.hIcon = dot(up);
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
    // SAFETY: null-terminated strings that live through the call.
    unsafe {
        ShellExecuteW(
            std::ptr::null_mut(),
            verb.as_ptr(),
            url.as_ptr(),
            std::ptr::null(),
            std::ptr::null(),
            SW_SHOWNORMAL,
        );
    }
}

fn menu(hwnd: HWND) {
    // SAFETY: a popup menu owned by this thread, destroyed after it closes.
    unsafe {
        let m = CreatePopupMenu();
        let items = [
            (ID_OPEN, wide("Open Cloudform")),
            (ID_PAIR, wide("Pair a phone")),
            (ID_HEALTH, wide("Health")),
            (ID_UPDATES, wide("Updates")),
            (0, Vec::new()),
            (ID_QUIT, wide("Hide this icon (Cloudform keeps running)")),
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
    if open_now {
        open("/");
    }
    let name = wide("Local\\CloudformTray");
    // SAFETY: a named mutex held for the life of the process (single instance per user).
    let _guard = unsafe { CreateMutexW(std::ptr::null(), 0, name.as_ptr()) };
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
    // Check every 30 seconds off the UI thread; the window gets the result as a message.
    let target = hwnd as usize;
    std::thread::spawn(move || {
        loop {
            std::thread::sleep(Duration::from_secs(30));
            let up = running(port) as usize;
            // SAFETY: posting to a window owned by the UI thread is thread-safe.
            if unsafe { PostMessageW(target as HWND, WM_STATUS, up, 0) } == 0 {
                return;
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
    Ok(())
}

#[cfg(test)]
mod tests {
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
