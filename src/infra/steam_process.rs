#[cfg(not(windows))]
use crate::infra::errors::InfraError;
#[cfg(any(windows, test))]
use std::collections::HashSet;
#[cfg(any(windows, test))]
use std::time::{Duration, Instant};

#[cfg(any(windows, test))]
fn missing_registry_means_not_running(result: std::io::Result<bool>) -> std::io::Result<bool> {
    match result {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(false),
        other => other,
    }
}

#[cfg(any(windows, test))]
const STARTUP_TIMEOUT: Duration = Duration::from_secs(120);
#[cfg(any(windows, test))]
const EXIT_DEBOUNCE: Duration = Duration::from_secs(2);

#[cfg(any(windows, test))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Lifecycle {
    Pending {
        since: Instant,
    },
    Running {
        started: Instant,
        last_alive: Instant,
    },
    Complete {
        started: Instant,
        elapsed: Duration,
    },
    TimedOut,
}

#[cfg(any(windows, test))]
impl Lifecycle {
    fn new(now: Instant) -> Self {
        Self::Pending { since: now }
    }

    fn observe(&mut self, now: Instant, has_live_process: bool) -> Observation {
        match *self {
            Self::Pending { since: _ } if has_live_process => {
                *self = Self::Running {
                    started: now,
                    last_alive: now,
                };
                Observation::Started
            }
            Self::Pending { since } if now.duration_since(since) >= STARTUP_TIMEOUT => {
                *self = Self::TimedOut;
                Observation::Finished
            }
            Self::Pending { .. } => Observation::Pending,
            Self::Running { started, .. } if has_live_process => {
                *self = Self::Running {
                    started,
                    last_alive: now,
                };
                Observation::Running
            }
            Self::Running {
                started,
                last_alive,
            } if now.duration_since(last_alive) >= EXIT_DEBOUNCE => {
                *self = Self::Complete {
                    started,
                    elapsed: last_alive.duration_since(started),
                };
                Observation::Finished
            }
            Self::Running { .. } => Observation::Running,
            Self::Complete { .. } | Self::TimedOut => Observation::Finished,
        }
    }

    fn started_at(&self) -> Option<Instant> {
        match *self {
            Self::Running { started, .. } | Self::Complete { started, .. } => Some(started),
            _ => None,
        }
    }

    fn elapsed(&self, now: Instant) -> Option<Duration> {
        match *self {
            Self::Running { started, .. } => Some(now.saturating_duration_since(started)),
            Self::Complete { elapsed, .. } => Some(elapsed),
            _ => None,
        }
    }
    fn is_timed_out(&self) -> bool {
        matches!(self, Self::TimedOut)
    }
}

#[cfg(any(windows, test))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Observation {
    Pending,
    Started,
    Running,
    Finished,
}

#[cfg(any(windows, test))]
fn is_new_process(pid: u32, baseline: &HashSet<u32>) -> bool {
    !baseline.contains(&pid)
}

#[cfg(any(windows, test))]
fn can_claim_process(
    is_new: bool,
    app_running: bool,
    is_steam_client: bool,
    exact_root: bool,
    owned_parent: bool,
) -> bool {
    is_new && app_running && !is_steam_client && (exact_root || owned_parent)
}

#[cfg(windows)]
mod windows {
    use super::{can_claim_process, is_new_process, Lifecycle, Observation};
    use crate::application::ports::RunningProcess;
    use crate::infra::errors::InfraError;
    use std::collections::{HashMap, HashSet};
    use std::ffi::OsString;
    use std::os::windows::ffi::OsStringExt;
    use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
    use std::os::windows::process::CommandExt;
    use std::os::windows::process::ExitStatusExt;
    use std::path::{Path, PathBuf};
    use std::process::{Command, ExitStatus};
    use std::time::Instant;
    use windows_sys::core::BOOL;
    use windows_sys::Win32::Foundation::{
        GetLastError, ERROR_NO_MORE_FILES, FILETIME, HANDLE, INVALID_HANDLE_VALUE, WAIT_OBJECT_0,
        WAIT_TIMEOUT,
    };
    use windows_sys::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W,
        TH32CS_SNAPPROCESS,
    };
    use windows_sys::Win32::System::Threading::{
        GetProcessTimes, OpenProcess, QueryFullProcessImageNameW, WaitForSingleObject,
        PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE,
    };

    struct ProcessIdentity {
        pid: u32,
        handle: OwnedHandle,
        path: PathBuf,
        created: u64,
    }

    pub struct SteamProcess {
        app_id: u32,
        expected_executable: PathBuf,
        baseline: HashSet<u32>,
        owned: HashMap<u32, ProcessIdentity>,
        lifecycle: Lifecycle,
        tracking_error: Option<String>,
    }

    pub fn launch(
        app_id: u32,
        _install_dir: &Path,
        expected_executable: Option<&Path>,
    ) -> Result<SteamProcess, InfraError> {
        tracing::info!(
            operation = "steam_launch",
            app_id,
            "Starting Steam launch dispatch"
        );
        let expected_executable = expected_executable
            .filter(|path| path.is_file())
            .and_then(|path| path.canonicalize().ok())
            .filter(|path| !is_steam_client(path))
            .ok_or_else(|| InfraError::Unsupported(
                "El seguimiento de Steam requiere seleccionar un ejecutable exacto; no se puede detener ni medir el juego de forma segura".into(),
            ))?;
        let baseline = snapshot_processes()?
            .into_iter()
            .map(|process| process.pid)
            .collect();
        let root = std::env::var_os("SystemRoot").ok_or(InfraError::MissingEnvVar("SystemRoot"))?;
        let cmd = PathBuf::from(root).join("System32").join("cmd.exe");
        let mut command = Command::new(cmd);
        command.args(["/D", "/V:OFF", "/C"]);
        command.raw_arg(format!("start \"\" steam://rungameid/{app_id}"));
        command.spawn().map_err(|error| {
            let probable_cause = match error.raw_os_error() {
                Some(2 | 3) => "Steam dispatch executable or system directory missing",
                Some(5 | 740) => "access denied or elevation required; security software may also block execution",
                _ => "inspect the Windows error and Steam launch configuration",
            };
            tracing::error!(
                operation = "steam_launch",
                app_id,
                windows_error = ?error.raw_os_error(),
                error = %error,
                probable_cause,
                "Steam launch dispatch failed"
            );
            InfraError::ProcessSpawn {
                program: "Steam".into(),
                message: error.to_string(),
            }
        })?;
        tracing::info!(
            operation = "steam_launch",
            app_id,
            "Steam launch dispatch started"
        );
        Ok(SteamProcess {
            app_id,
            expected_executable,
            baseline,
            owned: HashMap::new(),
            lifecycle: Lifecycle::new(Instant::now()),
            tracking_error: None,
        })
    }

    impl SteamProcess {
        fn refresh(&mut self) -> Result<bool, InfraError> {
            if !app_running(self.app_id)? {
                return Ok(false);
            }
            let records = snapshot_processes()?;
            // Repeat to resolve children even when Toolhelp lists them before their parent.
            loop {
                let mut added = false;
                for record in &records {
                    if !is_new_process(record.pid, &self.baseline)
                        || self.owned.contains_key(&record.pid)
                    {
                        continue;
                    }
                    let Some(identity) = open_identity(record.pid)? else {
                        continue;
                    };
                    let owned_parent = match self.owned.get(&record.parent_pid) {
                        Some(parent) => {
                            is_live(&parent.handle)? && parent.created <= identity.created
                        }
                        None => false,
                    };
                    let exact_root = self.owned.is_empty()
                        && exact_path(&identity.path, &self.expected_executable);
                    if can_claim_process(
                        true,
                        true,
                        is_steam_client(&identity.path),
                        exact_root,
                        owned_parent,
                    ) {
                        self.owned.insert(record.pid, identity);
                        added = true;
                    }
                }
                if !added {
                    break;
                }
            }
            let mut live = false;
            for process in self.owned.values() {
                if is_live(&process.handle)? {
                    live = true;
                }
            }
            Ok(live)
        }

        fn finish_status(&self) -> ExitStatus {
            ExitStatus::from_raw(0)
        }
    }

    impl RunningProcess for SteamProcess {
        fn try_wait(&mut self) -> Result<Option<ExitStatus>, InfraError> {
            if self.tracking_error.is_some() {
                return Ok(Some(self.finish_status()));
            }
            let now = Instant::now();
            let live = match self.refresh() {
                Ok(live) => live,
                Err(error) => {
                    self.tracking_error = Some(error.to_string());
                    return Ok(Some(self.finish_status()));
                }
            };
            match self.lifecycle.observe(now, live) {
                Observation::Pending => Ok(None),
                Observation::Started | Observation::Running => Ok(None),
                Observation::Finished => {
                    if self.lifecycle.is_timed_out() {
                        self.tracking_error = Some("Seguimiento de Steam no compatible: no se corroboró el AppID activo y el ejecutable exacto en 120 segundos; no se contabiliza tiempo ni se permite detener".into());
                    }
                    Ok(Some(self.finish_status()))
                }
            }
        }

        fn stop(&mut self) -> Result<(), InfraError> {
            if self.tracking_error.is_some() {
                return Err(InfraError::Unsupported(
                    "Se perdió el seguimiento de Steam; no se permite detener".into(),
                ));
            }
            if !app_running(self.app_id)? {
                return Err(InfraError::Unsupported(
                    "Steam no confirma el AppID en ejecución; no se puede detener de forma segura"
                        .into(),
                ));
            }
            let has_live_process = self.refresh()?;
            self.lifecycle.observe(Instant::now(), has_live_process);
            if self.lifecycle.started_at().is_none() {
                return Err(InfraError::LaunchFailed(
                    "No hay un proceso de juego de Steam rastreado para detener".into(),
                ));
            }
            let taskkill =
                std::env::var_os("SystemRoot").ok_or(InfraError::MissingEnvVar("SystemRoot"))?;
            let taskkill = PathBuf::from(taskkill)
                .join("System32")
                .join("taskkill.exe");
            for process in self.owned.values() {
                if !is_live(&process.handle)? {
                    continue;
                }
                if is_steam_client(&process.path) || !app_running(self.app_id)? {
                    continue;
                }
                let pid = process.pid.to_string();
                let result = Command::new(&taskkill)
                    .args(["/PID", &pid, "/F"])
                    .output()
                    .map_err(|error| InfraError::LaunchFailed(error.to_string()))?;
                if !result.status.success() && is_live(&process.handle)? {
                    return Err(InfraError::LaunchFailed(
                        String::from_utf8_lossy(&result.stderr).into_owned(),
                    ));
                }
            }
            Ok(())
        }

        fn tracking_lost(&self) -> Option<String> {
            self.tracking_error.clone()
        }
        fn is_started(&self) -> bool {
            self.tracking_error.is_none() && self.lifecycle.started_at().is_some()
        }
        fn tracked_elapsed(&self) -> Option<std::time::Duration> {
            self.tracking_error
                .is_none()
                .then(|| self.lifecycle.elapsed(Instant::now()))
                .flatten()
        }
    }

    #[derive(Clone)]
    struct ProcessRecord {
        pid: u32,
        parent_pid: u32,
    }

    fn snapshot_processes() -> Result<Vec<ProcessRecord>, InfraError> {
        // SAFETY: Toolhelp takes scalar flags and returns an owned snapshot handle or INVALID_HANDLE_VALUE.
        let snapshot = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) };
        if snapshot == INVALID_HANDLE_VALUE {
            return Err(last_error("CreateToolhelp32Snapshot"));
        }
        // SAFETY: snapshot is a valid handle and is closed by OwnedHandle exactly once.
        let _snapshot = unsafe { OwnedHandle::from_raw_handle(snapshot as _) };
        let mut entry = PROCESSENTRY32W {
            dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };
        // SAFETY: entry is initialized with its required size and remains writable for the call.
        if unsafe { Process32FirstW(snapshot, &mut entry) } == 0 {
            return Err(last_error("Process32FirstW"));
        }
        let mut records = Vec::new();
        loop {
            records.push(ProcessRecord {
                pid: entry.th32ProcessID,
                parent_pid: entry.th32ParentProcessID,
            });
            entry.dwSize = std::mem::size_of::<PROCESSENTRY32W>() as u32;
            // SAFETY: snapshot remains valid and entry is a writable PROCESSENTRY32W.
            if unsafe { Process32NextW(snapshot, &mut entry) } == 0 {
                // SAFETY: GetLastError has no preconditions; distinguish normal enumeration end from failure.
                let error = unsafe { GetLastError() };
                if error != ERROR_NO_MORE_FILES {
                    return Err(InfraError::LaunchFailed(format!(
                        "Process32NextW falló (código {error})"
                    )));
                }
                break;
            }
        }
        Ok(records)
    }

    fn open_identity(pid: u32) -> Result<Option<ProcessIdentity>, InfraError> {
        // SAFETY: OpenProcess receives only the enumerated PID and requests read-only query/synchronization rights.
        let raw = unsafe {
            OpenProcess(
                PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE,
                0,
                pid,
            )
        };
        if raw.is_null() {
            return Ok(None);
        }
        // SAFETY: raw is a valid process handle returned by OpenProcess and is owned from here.
        let handle = unsafe { OwnedHandle::from_raw_handle(raw as _) };
        let mut buffer = vec![0u16; 32768];
        let mut length = buffer.len() as u32;
        // SAFETY: buffer is writable for `length` UTF-16 units and process handle has query rights.
        let ok: BOOL = unsafe {
            QueryFullProcessImageNameW(
                handle.as_raw_handle() as HANDLE,
                0,
                buffer.as_mut_ptr(),
                &mut length,
            )
        };
        if ok == 0 {
            return Ok(None);
        }
        let path = PathBuf::from(OsString::from_wide(&buffer[..length as usize]));
        let mut created = FILETIME::default();
        let mut exited = FILETIME::default();
        let mut kernel = FILETIME::default();
        let mut user = FILETIME::default();
        // SAFETY: the process handle has query rights and each FILETIME output is valid and writable.
        if unsafe {
            GetProcessTimes(
                handle.as_raw_handle() as HANDLE,
                &mut created,
                &mut exited,
                &mut kernel,
                &mut user,
            )
        } == 0
        {
            return Err(last_error("GetProcessTimes"));
        }
        let created = (u64::from(created.dwHighDateTime) << 32) | u64::from(created.dwLowDateTime);
        Ok(Some(ProcessIdentity {
            pid,
            handle,
            path,
            created,
        }))
    }

    fn is_live(handle: &OwnedHandle) -> Result<bool, InfraError> {
        // SAFETY: the borrowed OwnedHandle remains valid for this zero-time wait.
        match unsafe { WaitForSingleObject(handle.as_raw_handle() as HANDLE, 0) } {
            WAIT_TIMEOUT => Ok(true),
            WAIT_OBJECT_0 => Ok(false),
            _ => Err(last_error("WaitForSingleObject")),
        }
    }

    fn is_steam_client(path: &Path) -> bool {
        path.file_name()
            .is_some_and(|name| name.to_string_lossy().eq_ignore_ascii_case("steam.exe"))
    }

    fn exact_path(path: &Path, expected: &Path) -> bool {
        let Ok(path) = path.canonicalize() else {
            return false;
        };
        path.as_os_str()
            .to_string_lossy()
            .eq_ignore_ascii_case(&expected.as_os_str().to_string_lossy())
    }

    fn app_running(app_id: u32) -> Result<bool, InfraError> {
        use winreg::enums::{HKEY_CURRENT_USER, KEY_READ};
        use winreg::RegKey;
        let result = (|| -> std::io::Result<bool> {
            let user = RegKey::predef(HKEY_CURRENT_USER);
            let software = user.open_subkey_with_flags("Software", KEY_READ)?;
            let valve = software.open_subkey_with_flags("Valve", KEY_READ)?;
            let steam = valve.open_subkey_with_flags("Steam", KEY_READ)?;
            let apps = steam.open_subkey_with_flags("Apps", KEY_READ)?;
            let app = apps.open_subkey_with_flags(app_id.to_string(), KEY_READ)?;
            let running: u32 = app.get_value("Running")?;
            Ok(running == 1)
        })();
        match super::missing_registry_means_not_running(result) {
            Ok(running) => Ok(running),
            Err(error) => Err(InfraError::Unsupported(format!(
                "No se puede verificar el AppID {app_id} en Steam; seguimiento y parada no disponibles: {error}"
            ))),
        }
    }

    fn last_error(operation: &str) -> InfraError {
        // SAFETY: GetLastError has no preconditions and returns the calling thread's last Win32 error.
        let code = unsafe { GetLastError() };
        let error = std::io::Error::from_raw_os_error(code as i32);
        tracing::error!(
            operation = "steam_tracking",
            windows_operation = operation,
            windows_error = code,
            error = %error,
            probable_cause = "inspect the failing Windows process API and its permissions",
            "Steam process tracking failed"
        );
        InfraError::LaunchFailed(format!("{operation} falló (código {code})"))
    }
}

#[cfg(test)]
mod registry_result_tests {
    #[test]
    fn absent_steam_app_key_is_not_running_but_access_errors_remain_errors() {
        use super::missing_registry_means_not_running;
        use std::io::{Error, ErrorKind};
        assert!(
            !missing_registry_means_not_running(Err(Error::from(ErrorKind::NotFound))).unwrap()
        );
        assert_eq!(
            missing_registry_means_not_running(Err(Error::from(ErrorKind::PermissionDenied)))
                .unwrap_err()
                .kind(),
            ErrorKind::PermissionDenied
        );
    }
}

#[cfg(windows)]
pub use windows::launch;
#[cfg(windows)]
pub use windows::SteamProcess;

#[cfg(not(windows))]
pub fn launch(
    _app_id: u32,
    _install_dir: &std::path::Path,
    _expected_executable: Option<&std::path::Path>,
) -> Result<(), InfraError> {
    Err(InfraError::Unsupported(
        "El seguimiento de procesos Steam solo está disponible en Windows".into(),
    ))
}

#[cfg(test)]
mod tests {
    use super::{
        can_claim_process, is_new_process, Lifecycle, Observation, EXIT_DEBOUNCE, STARTUP_TIMEOUT,
    };
    use std::collections::HashSet;
    use std::time::{Duration, Instant};

    #[test]
    fn lifecycle_waits_starts_debounces_exit_and_times_out() {
        let now = Instant::now();
        let mut state = Lifecycle::new(now);
        assert_eq!(state.started_at(), None);
        assert_eq!(
            state.observe(now + Duration::from_secs(5), false),
            Observation::Pending
        );
        assert_eq!(
            state.observe(now + Duration::from_secs(6), true),
            Observation::Started
        );
        assert!(state.started_at().is_some());
        assert_eq!(
            state.elapsed(now + Duration::from_secs(7)),
            Some(Duration::from_secs(1))
        );
        assert_eq!(
            state.observe(now + Duration::from_secs(7), true),
            Observation::Running
        );
        assert_eq!(
            state.observe(now + Duration::from_secs(8), false),
            Observation::Running
        );
        assert_eq!(
            state.observe(now + Duration::from_secs(7) + EXIT_DEBOUNCE, false),
            Observation::Finished
        );
        assert!(state.started_at().is_some());
        assert_eq!(
            state.elapsed(now + Duration::from_secs(100)),
            Some(Duration::from_secs(1))
        );

        let mut timeout = Lifecycle::new(now);
        assert_eq!(
            timeout.observe(now + STARTUP_TIMEOUT, false),
            Observation::Finished
        );
        assert!(timeout.is_timed_out());
        assert_eq!(timeout.started_at(), None);
    }

    #[test]
    fn startup_does_not_claim_processes_present_in_baseline() {
        let baseline = HashSet::from([101_u32, 202_u32]);
        let after_dispatch = [101_u32, 202_u32, 303_u32];
        let new_processes: Vec<_> = after_dispatch
            .into_iter()
            .filter(|pid| is_new_process(*pid, &baseline))
            .collect();
        assert_eq!(new_processes, vec![303]);
    }

    #[test]
    fn ownership_requires_appid_and_exact_root_or_owned_parent() {
        // Folder membership alone does not authorize ownership.
        assert!(!can_claim_process(true, true, false, false, false));
        assert!(can_claim_process(true, true, false, true, false));
        assert!(can_claim_process(true, true, false, false, true));
        assert!(!can_claim_process(false, true, false, true, false));
        assert!(!can_claim_process(false, true, false, false, true));
        assert!(!can_claim_process(true, false, false, true, false));
        assert!(!can_claim_process(true, false, false, false, true));
        assert!(!can_claim_process(true, true, true, true, true));
    }
}
