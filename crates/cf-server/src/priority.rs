//! CloudForm is a background program: on Windows it runs at the lowest CPU, I/O and memory priority,
//! so it never competes with a game or whatever else is in front. Programs it starts inherit that
//! (ffmpeg, the next server version: good); start anything the user sees, like the browser, through
//! [`normal_for`] so it runs normally.

#[cfg(windows)]
mod imp {
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicBool, Ordering};
    use windows_sys::Win32::System::Threading::{
        GetCurrentProcess, IDLE_PRIORITY_CLASS, NORMAL_PRIORITY_CLASS,
        PROCESS_MODE_BACKGROUND_BEGIN, PROCESS_MODE_BACKGROUND_END, SetPriorityClass,
    };

    static LOWERED: AtomicBool = AtomicBool::new(false);
    static SWITCH: Mutex<()> = Mutex::new(());

    fn set(low: bool) {
        // SAFETY: the pseudo-handle for this process; a failed call leaves the priority as it was.
        unsafe {
            let me = GetCurrentProcess();
            if low {
                SetPriorityClass(me, PROCESS_MODE_BACKGROUND_BEGIN); // I/O and memory: very low
                SetPriorityClass(me, IDLE_PRIORITY_CLASS);
            } else {
                SetPriorityClass(me, PROCESS_MODE_BACKGROUND_END);
                SetPriorityClass(me, NORMAL_PRIORITY_CLASS);
            }
        }
    }

    pub fn lower() {
        let _g = SWITCH.lock().unwrap_or_else(|p| p.into_inner());
        set(true);
        LOWERED.store(true, Ordering::Relaxed);
    }

    #[allow(
        dead_code,
        reason = "only the tray program starts things the user sees"
    )]
    pub fn normal_for<T>(start: impl FnOnce() -> T) -> T {
        let _g = SWITCH.lock().unwrap_or_else(|p| p.into_inner());
        if !LOWERED.load(Ordering::Relaxed) {
            return start();
        }
        set(false);
        let r = start();
        set(true);
        r
    }
}

#[cfg(not(windows))]
mod imp {
    pub fn lower() {}

    #[allow(
        dead_code,
        reason = "only the tray program starts things the user sees"
    )]
    pub fn normal_for<T>(start: impl FnOnce() -> T) -> T {
        start()
    }
}

/// Lowest CPU, I/O and memory priority for the rest of this process and what it starts.
pub use imp::lower;
/// Runs `start` (which starts a program the user sees) at normal priority, so that program doesn't
/// inherit ours; back to lowest after.
#[allow(
    unused_imports,
    reason = "only the tray program starts things the user sees"
)]
pub use imp::normal_for;
