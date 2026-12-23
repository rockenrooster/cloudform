//! Windows service: install (copies itself into the install folder, registers an auto-start service
//! under the low-privilege virtual account `NT SERVICE\Cloudform`), uninstall, folder grants, and the
//! SCM entry point that runs the supervisor.

#[cfg(windows)]
pub use imp::*;

#[cfg(not(windows))]
pub fn run_service() -> anyhow::Result<()> {
    anyhow::bail!("the service mode only exists on Windows; use `cloudform supervise`")
}

pub const SERVICE_NAME: &str = "Cloudform";
pub const SERVICE_ACCOUNT: &str = r"NT SERVICE\Cloudform";

#[cfg(windows)]
mod imp {
    use std::ffi::OsString;
    use std::net::SocketAddr;
    use std::path::{Path, PathBuf};
    use std::sync::Arc;
    use std::sync::OnceLock;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::time::Duration;

    use anyhow::{Context, Result};
    use windows_service::service::{
        ServiceAccess, ServiceAction, ServiceActionType, ServiceControl, ServiceControlAccept,
        ServiceErrorControl, ServiceExitCode, ServiceFailureActions, ServiceFailureResetPeriod,
        ServiceInfo, ServiceStartType, ServiceState, ServiceStatus, ServiceType,
    };
    use windows_service::service_control_handler::{self, ServiceControlHandlerResult};
    use windows_service::service_manager::{ServiceManager, ServiceManagerAccess};
    use windows_service::{define_windows_service, service_dispatcher};

    use super::{SERVICE_ACCOUNT, SERVICE_NAME};
    use crate::supervisor;

    pub struct ServiceArgs {
        pub data: PathBuf,
        pub install: PathBuf,
        pub listen: SocketAddr,
    }

    static ARGS: OnceLock<ServiceArgs> = OnceLock::new();

    define_windows_service!(ffi_service_main, service_main);

    /// Entry point when the Service Control Manager starts `cloudform.exe service ...`.
    pub fn run_service_with(args: ServiceArgs) -> Result<()> {
        let _ = ARGS.set(args);
        service_dispatcher::start(SERVICE_NAME, ffi_service_main)
            .context("not started by the Service Control Manager")?;
        Ok(())
    }

    fn service_main(_args: Vec<OsString>) {
        if let Err(e) = run() {
            tracing::error!("service failed: {e:#}");
        }
    }

    fn run() -> Result<()> {
        let args = ARGS.get().context("service args")?;
        let stop = Arc::new(AtomicBool::new(false));
        let stop2 = stop.clone();
        let handle = service_control_handler::register(SERVICE_NAME, move |ev| match ev {
            ServiceControl::Stop | ServiceControl::Shutdown | ServiceControl::Preshutdown => {
                stop2.store(true, Ordering::SeqCst);
                ServiceControlHandlerResult::NoError
            }
            ServiceControl::Interrogate => ServiceControlHandlerResult::NoError,
            _ => ServiceControlHandlerResult::NotImplemented,
        })?;
        let status = |state, accept| ServiceStatus {
            service_type: ServiceType::OWN_PROCESS,
            current_state: state,
            controls_accepted: accept,
            exit_code: ServiceExitCode::Win32(0),
            checkpoint: 0,
            wait_hint: Duration::from_secs(30),
            process_id: None,
        };
        handle.set_service_status(status(
            ServiceState::Running,
            ServiceControlAccept::STOP | ServiceControlAccept::SHUTDOWN,
        ))?;
        let asked = stop.clone();
        let r = supervisor::run(
            supervisor::Config {
                install: args.install.clone(),
                data: args.data.clone(),
                listen: args.listen,
                console: false,
            },
            stop,
        );
        if let Err(e) = &r
            && !asked.load(Ordering::SeqCst)
        {
            // Nobody asked it to stop: end without saying "stopped", which Windows takes as a
            // failure and answers with the service's restart actions (a clean stop gets none,
            // and the PC would be without CloudForm until someone restarted it).
            tracing::error!("supervisor failed: {e:#}; ending so Windows restarts the service");
            std::thread::sleep(Duration::from_millis(500));
            std::process::exit(1);
        }
        handle.set_service_status(status(ServiceState::Stopped, ServiceControlAccept::empty()))?;
        r
    }

    fn icacls(path: &Path, rights: &str) -> Result<()> {
        let out = std::process::Command::new("icacls")
            .arg(path)
            .arg("/grant")
            .arg(format!("{SERVICE_ACCOUNT}:{rights}"))
            .arg("/T")
            .arg("/C")
            .arg("/Q")
            .output()
            .context("run icacls")?;
        if !out.status.success() {
            anyhow::bail!("icacls failed: {}", String::from_utf8_lossy(&out.stderr));
        }
        Ok(())
    }

    fn netsh(args: &[&str]) -> bool {
        std::process::Command::new("netsh")
            .args(["advfirewall", "firewall"])
            .args(args)
            .output()
            .map(|o| o.status.success())
            .unwrap_or(false)
    }

    /// Lets phones on the home network, a reverse proxy on another machine, and (when CloudForm
    /// handles HTTPS itself) the internet on 443 reach the service. Nothing answers on 443 unless
    /// that's turned on, so opening it up front is harmless.
    fn open_firewall(listen: SocketAddr) {
        netsh(&["delete", "rule", "name=Cloudform"]);
        let ports = if listen.ip().is_loopback() {
            "443".to_string()
        } else {
            format!("{},443", listen.port())
        };
        if netsh(&[
            "add",
            "rule",
            "name=Cloudform",
            "dir=in",
            "action=allow",
            "protocol=TCP",
            &format!("localport={ports}"),
            "profile=any",
        ]) {
            println!("Windows Firewall now lets phones and browsers reach ports {ports}.");
        } else {
            println!(
                "Couldn't add a Windows Firewall rule; allow incoming TCP on ports {ports} yourself."
            );
        }
    }

    const RUN_KEY: &str = r"SOFTWARE\Microsoft\Windows\CurrentVersion\Run";

    /// The tray icon program (windowless), next to the supervisor.
    fn tray_exe(install: &Path) -> PathBuf {
        install.join(crate::supervisor::TRAY_EXE)
    }

    /// Starts the tray icon now, for the signed-in user.
    pub fn start_tray(install: &Path, port: u16) {
        let _ = std::process::Command::new(tray_exe(install))
            .args(["--port", &port.to_string()])
            .spawn();
    }

    /// The command that starts the tray icon at sign-in.
    fn tray_command(install: &Path, port: u16) -> String {
        format!("\"{}\" --port {port}", tray_exe(install).display())
    }

    /// Stops the service if it's installed and running, and waits (up to 30 s) until it has.
    fn stop_running() -> Result<()> {
        let mgr = ServiceManager::local_computer(None::<&str>, ServiceManagerAccess::CONNECT)?;
        let Ok(svc) = mgr.open_service(
            SERVICE_NAME,
            ServiceAccess::QUERY_STATUS | ServiceAccess::STOP,
        ) else {
            return Ok(()); // not installed yet
        };
        if svc.query_status()?.current_state != ServiceState::Stopped {
            let _ = svc.stop();
            for _ in 0..60 {
                if svc.query_status()?.current_state == ServiceState::Stopped {
                    break;
                }
                std::thread::sleep(Duration::from_millis(500));
            }
        }
        Ok(())
    }

    /// Starts the tray icon at every sign-in, for every user of this PC (or stops doing so).
    fn tray_at_sign_in(command: Option<&str>) {
        use windows_sys::Win32::System::Registry::{
            HKEY_LOCAL_MACHINE, REG_SZ, RegDeleteKeyValueW, RegSetKeyValueW,
        };
        let wide = |s: &str| s.encode_utf16().chain(Some(0)).collect::<Vec<u16>>();
        let (key, name) = (wide(RUN_KEY), wide("Cloudform"));
        // SAFETY: null-terminated UTF-16 strings that live through each call.
        unsafe {
            match command {
                Some(c) => {
                    let data = wide(c);
                    RegSetKeyValueW(
                        HKEY_LOCAL_MACHINE,
                        key.as_ptr(),
                        name.as_ptr(),
                        REG_SZ,
                        data.as_ptr().cast(),
                        (data.len() * 2) as u32,
                    );
                }
                None => {
                    RegDeleteKeyValueW(HKEY_LOCAL_MACHINE, key.as_ptr(), name.as_ptr());
                }
            }
        }
    }

    /// True when Explorer started us (a double-click): nobody else shares our console window.
    pub fn launched_from_explorer() -> bool {
        use windows_sys::Win32::System::Console::GetConsoleProcessList;
        let mut ids = [0u32; 4];
        // SAFETY: the buffer and its length match.
        unsafe { GetConsoleProcessList(ids.as_mut_ptr(), ids.len() as u32) == 1 }
    }

    /// Runs this exe with `args` as administrator (Windows shows its permission prompt) and waits.
    pub fn run_elevated(args: &str) -> Result<u32> {
        use std::os::windows::ffi::OsStrExt;
        use windows_sys::Win32::Foundation::CloseHandle;
        use windows_sys::Win32::System::Threading::{
            GetExitCodeProcess, INFINITE, WaitForSingleObject,
        };
        use windows_sys::Win32::UI::Shell::{
            SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW, ShellExecuteExW,
        };
        let wide = |s: &std::ffi::OsStr| s.encode_wide().chain(Some(0)).collect::<Vec<u16>>();
        let exe = wide(std::env::current_exe()?.as_os_str());
        let (verb, params) = (wide("runas".as_ref()), wide(args.as_ref()));
        // SAFETY: all-zero is a valid SHELLEXECUTEINFOW; the strings outlive the call.
        let mut info: SHELLEXECUTEINFOW = unsafe { std::mem::zeroed() };
        info.cbSize = std::mem::size_of::<SHELLEXECUTEINFOW>() as u32;
        info.fMask = SEE_MASK_NOCLOSEPROCESS;
        info.lpVerb = verb.as_ptr();
        info.lpFile = exe.as_ptr();
        info.lpParameters = params.as_ptr();
        info.nShow = 1; // SW_SHOWNORMAL
        // SAFETY: `info` is fully initialized above.
        if unsafe { ShellExecuteExW(&mut info) } == 0 || info.hProcess.is_null() {
            anyhow::bail!("Setup needs administrator permission, and it wasn't given.");
        }
        let mut code = 1u32;
        // SAFETY: hProcess is a live process handle we own (SEE_MASK_NOCLOSEPROCESS).
        unsafe {
            WaitForSingleObject(info.hProcess, INFINITE);
            GetExitCodeProcess(info.hProcess, &mut code);
            CloseHandle(info.hProcess);
        }
        Ok(code)
    }

    /// Lets the service account read (or modify) a library folder.
    pub fn grant(path: &Path, write: bool) -> Result<()> {
        icacls(path, if write { "(OI)(CI)M" } else { "(OI)(CI)RX" })?;
        println!(
            "CloudForm can now {} {}",
            if write { "read and write" } else { "read" },
            path.display()
        );
        Ok(())
    }

    /// Installs and starts the service. Needs an administrator terminal.
    pub fn install(install: &Path, data: &Path, listen: SocketAddr) -> Result<()> {
        let version = crate::app::VERSION;
        // Over an existing install (a newer setup): stop it, so the new version is what starts.
        stop_running()?;
        supervisor::lay_out(install, version)?;
        // A build without its own ffmpeg/ffprobe (releases bring them) gets those on PATH now, next to the
        // supervisor: the service account's PATH may lack them.
        let vdir = install.join("versions").join(version);
        for tool in ["ffmpeg", "ffprobe"] {
            let file = format!("{tool}.exe");
            if supervisor::ships(&vdir, &file) {
                continue;
            }
            if let Some(found) =
                std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default())
                    .map(|d| d.join(&file))
                    .find(|p| p.is_file())
            {
                let _ = crate::fsutil::copy(&found, &install.join(&file));
            }
        }
        std::fs::create_dir_all(data)?;
        let mgr = ServiceManager::local_computer(
            None::<&str>,
            ServiceManagerAccess::CONNECT | ServiceManagerAccess::CREATE_SERVICE,
        )
        .context("open the service manager (run this in an administrator terminal)")?;
        let info = ServiceInfo {
            name: SERVICE_NAME.into(),
            display_name: "CloudForm".into(),
            service_type: ServiceType::OWN_PROCESS,
            start_type: ServiceStartType::AutoStart,
            error_control: ServiceErrorControl::Normal,
            executable_path: install.join("cloudform.exe"),
            launch_arguments: vec![
                "service".into(),
                "--data-dir".into(),
                data.as_os_str().to_owned(),
                "--install-dir".into(),
                install.as_os_str().to_owned(),
                "--listen".into(),
                listen.to_string().into(),
            ],
            dependencies: vec![],
            account_name: Some(SERVICE_ACCOUNT.into()),
            account_password: None,
        };
        let access =
            ServiceAccess::QUERY_STATUS | ServiceAccess::START | ServiceAccess::CHANGE_CONFIG;
        let service = match mgr.open_service(SERVICE_NAME, access) {
            Ok(s) => {
                s.change_config(&info)?;
                s
            }
            Err(_) => mgr.create_service(&info, access)?,
        };
        service.set_description(
            "Photo backup, gallery and sharing for your family. Keeps your folders as the library.",
        )?;
        service.update_failure_actions(ServiceFailureActions {
            reset_period: ServiceFailureResetPeriod::After(Duration::from_secs(86400)),
            reboot_msg: None,
            command: None,
            actions: Some(vec![
                ServiceAction {
                    action_type: ServiceActionType::Restart,
                    delay: Duration::from_secs(10),
                },
                ServiceAction {
                    action_type: ServiceActionType::Restart,
                    delay: Duration::from_secs(30),
                },
                ServiceAction {
                    action_type: ServiceActionType::Restart,
                    delay: Duration::from_secs(120),
                },
            ]),
        })?;
        // The virtual account exists once the service does: give it its folders.
        icacls(data, "(OI)(CI)M")?;
        icacls(install, "(OI)(CI)M")?;
        // Setup's Programs and Features entry: the service updates itself, so it may keep the version there current.
        match crate::programs::allow(SERVICE_ACCOUNT) {
            Ok(()) => crate::programs::sync(version),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => {
                println!("Couldn't let the service update its entry in Programs and Features: {e}")
            }
        }
        open_firewall(listen);
        tray_at_sign_in(Some(&tray_command(install, listen.port())));
        let started = service.start::<&str>(&[]);
        if started.is_ok() {
            // Wait (up to 30 s) until it answers, so the page Cloudform-Setup.exe opens next loads the first time.
            for _ in 0..60 {
                if supervisor::healthy(listen, version) {
                    break;
                }
                std::thread::sleep(Duration::from_millis(500));
            }
        }
        match started {
            Ok(()) => println!(
                "CloudForm is installed and running. Open http://localhost:{}/ to finish setup.",
                listen.port()
            ),
            Err(e) => println!(
                "CloudForm is installed but didn't start yet ({e}). Start it from Services or reboot."
            ),
        }
        Ok(())
    }

    pub fn uninstall() -> Result<()> {
        stop_running()?;
        let mgr = ServiceManager::local_computer(None::<&str>, ServiceManagerAccess::CONNECT)?;
        mgr.open_service(SERVICE_NAME, ServiceAccess::DELETE)?
            .delete()?;
        netsh(&["delete", "rule", "name=Cloudform"]);
        tray_at_sign_in(None);
        println!(
            "CloudForm service removed. Your folders and its data folder were left untouched."
        );
        Ok(())
    }
}
