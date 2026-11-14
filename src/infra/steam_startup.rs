use std::path::PathBuf;
use std::process::Command;
use std::time::{Duration, Instant};

const STARTUP_TIMEOUT: Duration = Duration::from_secs(30);
const POLL_INTERVAL: Duration = Duration::from_millis(500);

pub fn ensure_started() -> Result<(), String> {
    let executable = steam_executable().ok_or_else(|| "Steam no está instalado".to_owned())?;
    if steam_is_active() {
        return Ok(());
    }
    Command::new(&executable)
        .spawn()
        .map_err(|error| {
            tracing::warn!(operation = "steam_start", windows_error = ?error.raw_os_error(), error = %error, probable_cause = "check permissions and Steam installation", "Steam could not start");
            "No se pudo iniciar Steam".to_owned()
        })?;

    let deadline = Instant::now() + STARTUP_TIMEOUT;
    while Instant::now() < deadline {
        if steam_is_active() {
            return Ok(());
        }
        std::thread::sleep(POLL_INTERVAL);
    }
    Err("Steam no estuvo listo dentro del tiempo límite".to_owned())
}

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

fn steam_is_active() -> bool {
    use winreg::enums::HKEY_CURRENT_USER;
    use winreg::RegKey;
    RegKey::predef(HKEY_CURRENT_USER)
        .open_subkey("Software\\Valve\\Steam\\ActiveProcess")
        .ok()
        .and_then(|key| key.get_value::<u32, _>("ActiveUser").ok())
        .is_some_and(|user| user != 0)
}
