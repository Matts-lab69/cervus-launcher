#[cfg(any(windows, test))]
fn format_report(
    panic_message: &str,
    backtrace: &str,
    version: &str,
    build_stamp: &str,
    windows_version: &str,
    profile: Option<&str>,
    secrets: &[String],
) -> String {
    let details = format!(
        "Cervus {version}\nBuild {build_stamp}\nWindows {windows_version}\nPanic: {panic_message}\nBacktrace: {backtrace}"
    );
    super::redaction::redact_multiline(&details, profile, secrets)
}

#[cfg(any(windows, test))]
fn create_pending_file(path: &std::path::Path) -> std::io::Result<std::fs::File> {
    std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
}

#[cfg(windows)]
pub(super) fn record(info: &std::panic::PanicHookInfo<'_>) {
    use std::backtrace::Backtrace;
    use std::io::Write;

    let Some(directory) = super::logs_directory().ok() else {
        return;
    };
    if std::fs::create_dir_all(&directory).is_err() {
        return;
    }
    let profile =
        directories::BaseDirs::new().map(|dirs| dirs.home_dir().to_string_lossy().into_owned());
    let secrets = super::environment_secrets();
    let report = format_report(
        &info.to_string(),
        &Backtrace::force_capture().to_string(),
        env!("CARGO_PKG_VERSION"),
        env!("CERVUS_BUILD_STAMP"),
        &windows_version(),
        profile.as_deref(),
        &secrets,
    );
    if let Ok(mut file) = create_pending_file(&directory.join("crash-pending.txt")) {
        let _ = file.write_all(report.as_bytes());
        let _ = file.sync_all();
    }
}

#[cfg(not(windows))]
pub(super) fn record(_info: &std::panic::PanicHookInfo<'_>) {}

#[cfg(windows)]
pub(super) fn previous() -> std::io::Result<Option<String>> {
    use std::io::Read;

    let path = super::logs_directory()?.join("crash-pending.txt");
    let metadata = match std::fs::symlink_metadata(&path) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error),
    };
    if !metadata.file_type().is_file() {
        return Ok(None);
    }
    let mut bytes = Vec::new();
    std::fs::File::open(path)?
        .take(512 * 1024)
        .read_to_end(&mut bytes)?;
    let profile =
        directories::BaseDirs::new().map(|dirs| dirs.home_dir().to_string_lossy().into_owned());
    let secrets = super::environment_secrets();
    Ok(Some(super::redaction::redact_multiline(
        &String::from_utf8_lossy(&bytes),
        profile.as_deref(),
        &secrets,
    )))
}

#[cfg(not(windows))]
pub(super) fn previous() -> std::io::Result<Option<String>> {
    Ok(None)
}

#[cfg(windows)]
pub(super) fn clear_pending() -> std::io::Result<()> {
    let path = super::logs_directory()?.join("crash-pending.txt");
    match std::fs::symlink_metadata(&path) {
        Ok(metadata) if metadata.file_type().is_file() => std::fs::remove_file(path),
        Ok(_) => Err(std::io::Error::other("invalid crash report")),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error),
    }
}

#[cfg(windows)]
pub(super) fn windows_version() -> String {
    use winreg::enums::HKEY_LOCAL_MACHINE;
    use winreg::RegKey;

    let key = RegKey::predef(HKEY_LOCAL_MACHINE)
        .open_subkey(r"SOFTWARE\Microsoft\Windows NT\CurrentVersion");
    let Ok(key) = key else {
        return "unknown".into();
    };
    let name: String = key.get_value("ProductName").unwrap_or_default();
    let build: String = key.get_value("CurrentBuildNumber").unwrap_or_default();
    let revision: u32 = key.get_value("UBR").unwrap_or_default();
    if name.is_empty() && build.is_empty() {
        "unknown".into()
    } else {
        format!("{name} {build}.{revision}")
    }
}

#[cfg(not(windows))]
pub(super) fn windows_version() -> String {
    "unavailable".into()
}

#[cfg(test)]
mod tests {
    use super::{create_pending_file, format_report};

    #[test]
    fn report_redacts_multiline_credentials() {
        let report = format_report(
            "token=\"dummy first\ndummy second\"",
            "frame",
            "1",
            "stamp",
            "os",
            None,
            &["dummy first\ndummy second".into()],
        );
        assert!(!report.contains("dummy first"));
        assert!(!report.contains("dummy second"));
        assert!(report.contains('\n'));
    }
    use std::io::Write;

    #[test]
    fn crash_report_contains_context_without_exposing_known_secrets() {
        let report = format_report(
            "failure token=dummy-value",
            "frame one",
            "1.0",
            "12:00 UTC",
            "test-os",
            None,
            &["dummy-value".into()],
        );
        assert!(report.contains("Cervus 1.0"));
        assert!(report.contains("Build 12:00 UTC"));
        assert!(report.contains("Windows test-os"));
        assert!(report.contains("Backtrace"));
        assert!(!report.contains("dummy-value"));
    }

    #[test]
    fn pending_file_creation_never_overwrites_existing_report() {
        let path = std::env::temp_dir().join(format!(
            "cervus-crash-pending-{}-{}.txt",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::write(&path, b"previous crash report").unwrap();

        assert!(create_pending_file(&path).is_err());
        assert_eq!(std::fs::read(&path).unwrap(), b"previous crash report");
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn pending_file_creation_is_exclusive() {
        let path = std::env::temp_dir().join(format!(
            "cervus-crash-pending-{}-{}.txt",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let mut file = create_pending_file(&path).unwrap();
        file.write_all(b"new crash report").unwrap();
        assert!(create_pending_file(&path).is_err());
        assert_eq!(std::fs::read(&path).unwrap(), b"new crash report");
        std::fs::remove_file(path).unwrap();
    }
}
