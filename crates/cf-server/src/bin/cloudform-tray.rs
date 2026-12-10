//! CloudForm's tray icon as its own program: a Windows GUI app, so no console window ever opens.
//! Setup starts it at every sign-in, and the Start menu shortcut runs it with `--open`.
//!   cloudform-tray [--port 8420] [--open] [--exit]
//! `--open` also opens CloudForm in the browser (if the icon is already there, it only does that);
//! `--exit` closes a running icon (setup and uninstall, before replacing or removing this file).
#![cfg_attr(all(windows, not(test)), windows_subsystem = "windows")]

#[cfg(windows)]
#[path = "../priority.rs"]
mod priority;
#[cfg(windows)]
#[path = "../tray.rs"]
mod tray;

fn main() {
    #[cfg(windows)]
    {
        let args: Vec<String> = std::env::args().skip(1).collect();
        if args.iter().any(|a| a == "--exit") {
            tray::close_running();
            return;
        }
        priority::lower();
        let port = args
            .iter()
            .position(|a| a == "--port")
            .and_then(|i| args.get(i + 1))
            .and_then(|p| p.parse().ok())
            .unwrap_or(8420);
        // Nowhere to show an error without a console; the icon simply doesn't appear.
        let _ = tray::run(port, args.iter().any(|a| a == "--open"));
    }
}
