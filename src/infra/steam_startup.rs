use std::path::PathBuf;
use std::process::Command;
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
};
use std::time::{Duration, Instant};

const STARTUP_TIMEOUT: Duration = Duration::from_secs(60);
const POLL_INTERVAL: Duration = Duration::from_millis(500);
pub fn ensure_started() -> Result<(), String> {
    ensure_started_cancelable(Arc::new(AtomicBool::new(false)))
}

pub fn ensure_started_cancelable(cancelled: Arc<AtomicBool>) -> Result<(), String> {
    ensure_started_with(
        &|| steam_executable(),
        &steam_is_active,
        &|path| {
            Command::new(path)
                .spawn()
                .map(|_| ())
                .map_err(|error| error.to_string())
        },
        &cancelled,
    )
}

pub fn ensure_started_with(
    executable: &dyn Fn() -> Option<PathBuf>,
    active: &dyn Fn() -> bool,
    spawn: &dyn Fn(&std::path::Path) -> Result<(), String>,
    cancelled: &Arc<AtomicBool>,
) -> Result<(), String> {
    ensure_started_with_timeout(executable, active, spawn, cancelled, STARTUP_TIMEOUT)
}

fn ensure_started_with_timeout(
    executable: &dyn Fn() -> Option<PathBuf>,
    active: &dyn Fn() -> bool,
    spawn: &dyn Fn(&std::path::Path) -> Result<(), String>,
    cancelled: &Arc<AtomicBool>,
    timeout: Duration,
) -> Result<(), String> {
    let executable = executable().ok_or_else(|| "Steam no está instalado".to_owned())?;
    if active() {
        return Ok(());
    }
    if cancelled.load(Ordering::Acquire) {
        return Err("Inicio cancelado".into());
    }
    spawn(&executable).map_err(|error| {
        tracing::warn!(operation = "steam_start", error, "Steam could not start");
        "No se pudo iniciar Steam".to_owned()
    })?;
    let deadline = Instant::now() + timeout;
    while Instant::now() < deadline {
        if cancelled.load(Ordering::Acquire) {
            return Err("Inicio cancelado".into());
        }
        if active() {
            return Ok(());
        }
        std::thread::sleep(POLL_INTERVAL);
    }
    Err("Steam no estuvo listo dentro del tiempo límite".to_owned())
}

#[cfg(test)]
#[allow(clippy::items_after_test_module)]
mod tests {
    use super::*;
    use std::sync::atomic::Ordering;

    fn fake(
        active: &dyn Fn() -> bool,
        cancelled: Arc<AtomicBool>,
        timeout: Duration,
    ) -> Result<(), String> {
        ensure_started_with_timeout(
            &|| Some(PathBuf::from("fake-steam")),
            active,
            &|_| Ok(()),
            &cancelled,
            timeout,
        )
    }

    #[test]
    fn fake_launcher_waits_until_active() {
        let polls = std::sync::atomic::AtomicUsize::new(0);
        fake(
            &|| polls.fetch_add(1, Ordering::SeqCst) > 1,
            Arc::new(AtomicBool::new(false)),
            Duration::from_secs(2),
        )
        .unwrap();
        assert!(polls.load(Ordering::SeqCst) >= 3);
    }

    #[test]
    fn fake_launcher_cancelled_does_not_wait_or_launch_game() {
        let cancelled = Arc::new(AtomicBool::new(true));
        assert_eq!(
            fake(&|| false, cancelled, Duration::from_secs(2)).unwrap_err(),
            "Inicio cancelado"
        );
    }

    #[test]
    fn fake_launcher_times_out() {
        assert!(
            fake(&|| false, Arc::new(AtomicBool::new(false)), Duration::ZERO)
                .unwrap_err()
                .contains("tiempo límite")
        );
    }

    #[test]
    fn fake_launcher_cancelled_during_wait_stops_before_game_launch() {
        let cancelled = Arc::new(AtomicBool::new(false));
        let polls = std::sync::atomic::AtomicUsize::new(0);
        let flag = cancelled.clone();
        let result = fake(
            &|| {
                if polls.fetch_add(1, Ordering::SeqCst) > 0 {
                    flag.store(true, Ordering::Release);
                }
                false
            },
            cancelled,
            Duration::from_secs(2),
        );
        assert_eq!(result.unwrap_err(), "Inicio cancelado");
    }
}

#[allow(dead_code)]
fn _legacy() {}

#[cfg(windows)]
fn steam_executable() -> Option<PathBuf> {
    use winreg::enums::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_READ};
    use winreg::RegKey;

    for (hive, path) in [
        (HKEY_CURRENT_USER, "Software\\Valve\\Steam"),
        (HKEY_LOCAL_MACHINE, "SOFTWARE\\WOW6432Node\\Valve\\Steam"),
    ] {
        let Ok(key) = RegKey::predef(hive).open_subkey_with_flags(path, KEY_READ) else {
            continue;
        };
        if let Ok(value) = key.get_value::<String, _>("SteamExe") {
            let executable = PathBuf::from(value);
            if executable.is_file() {
                return Some(executable);
            }
        }
        if let Ok(value) = key.get_value::<String, _>("SteamPath") {
            let executable = PathBuf::from(value).join("steam.exe");
            if executable.is_file() {
                return Some(executable);
            }
        }
    }
    None
}

#[cfg(not(windows))]
fn steam_executable() -> Option<PathBuf> {
    None
}

#[cfg(windows)]
fn steam_is_active() -> bool {
    use winreg::enums::HKEY_CURRENT_USER;
    use winreg::RegKey;
    RegKey::predef(HKEY_CURRENT_USER)
        .open_subkey("Software\\Valve\\Steam\\ActiveProcess")
        .ok()
        .and_then(|key| key.get_value::<u32, _>("ActiveUser").ok())
        .is_some_and(|user| user != 0)
}

#[cfg(not(windows))]
fn steam_is_active() -> bool {
    false
}
