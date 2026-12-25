#[cfg(test)]
use std::fs::{self, OpenOptions};
use std::io::Write;
#[cfg(test)]
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
#[cfg(test)]
use std::time::{SystemTime, UNIX_EPOCH};

mod crash;
mod formatter;
mod level;
mod manage;
pub(crate) mod platform;
mod redaction;
#[cfg(any(windows, target_os = "linux", test))]
mod retention;
#[cfg(any(windows, target_os = "linux", test))]
mod session;

#[cfg(test)]
const MAX_LOG_BYTES: u64 = 1024 * 1024;
static FILTER: OnceLock<
    tracing_subscriber::reload::Handle<tracing_subscriber::EnvFilter, tracing_subscriber::Registry>,
> = OnceLock::new();
#[cfg(any(windows, target_os = "linux"))]
type ClearRequest = session::ClearRequest;
#[cfg(any(windows, target_os = "linux"))]
static CLEAR_REQUEST: OnceLock<ClearRequest> = OnceLock::new();
#[cfg(any(windows, target_os = "linux"))]
static NON_BLOCKING: OnceLock<tracing_appender::non_blocking::NonBlocking> = OnceLock::new();
#[cfg(any(windows, target_os = "linux"))]
static FLUSH_REQUEST: OnceLock<session::FlushRequest> = OnceLock::new();

pub fn initialize_tracing(
) -> Result<tracing_appender::non_blocking::WorkerGuard, Box<dyn std::error::Error + Send + Sync>> {
    let output = tracing_output()?;
    let (writer, guard) = tracing_appender::non_blocking(output);
    #[cfg(any(windows, target_os = "linux"))]
    let _ = NON_BLOCKING.set(writer.clone());
    let filter = level::initial_filter();
    let profile =
        directories::BaseDirs::new().map(|dirs| dirs.home_dir().to_string_lossy().into_owned());
    let secrets = environment_secrets();
    use tracing_subscriber::layer::SubscriberExt;
    use tracing_subscriber::util::SubscriberInitExt;
    let (filter, handle) = tracing_subscriber::reload::Layer::new(filter);
    let output = tracing_subscriber::fmt::layer()
        .with_writer(writer)
        .event_format(formatter::RedactingFormatter::new(profile, secrets));
    tracing_subscriber::registry()
        .with(filter)
        .with(output)
        .try_init()?;
    let _ = FILTER.set(handle);
    tracing::info!("Tracing initialized");
    Ok(guard)
}

fn environment_secrets() -> Vec<String> {
    std::env::vars_os()
        .filter_map(|(key, value)| {
            let key = key.to_string_lossy().to_ascii_uppercase();
            let value = value.into_string().ok()?;
            (value.len() >= 4
                && ["KEY", "TOKEN", "SECRET", "PASSWORD"]
                    .iter()
                    .any(|part| key.contains(part)))
            .then_some(value)
        })
        .collect()
}

fn reload_filter(value: &str) -> Result<(), &'static str> {
    FILTER
        .get()
        .ok_or("log filter unavailable")?
        .reload(tracing_subscriber::EnvFilter::new(value))
        .map_err(|_| "unable to update log filter")
}

pub fn log_level() -> i32 {
    level::current()
}

pub fn set_log_level(value: i32) -> Result<(), &'static str> {
    level::set(value)
}

pub fn read_logs(filter: i32) -> Result<String, &'static str> {
    manage::read_logs(filter).map_err(|_| "unable to read logs")
}

pub fn error_report() -> Result<String, &'static str> {
    let logs = read_logs(1)?;
    Ok(manage::report(
        &logs,
        env!("CARGO_PKG_VERSION"),
        env!("CERVUS_BUILD_STAMP"),
        &crash::windows_version(),
    ))
}

pub fn open_log_folder() -> Result<(), &'static str> {
    platform::open_folder()
}

pub fn copy_error_report() -> Result<(), &'static str> {
    platform::copy_to_clipboard(&error_report()?)
}

pub fn previous_crash() -> Result<Option<String>, &'static str> {
    crash::previous().map_err(|_| "unable to read crash report")
}

#[cfg(windows)]
pub fn dismiss_crash() -> Result<(), &'static str> {
    crash::clear_pending().map_err(|_| "unable to remove crash report")
}

#[cfg(not(windows))]
pub fn dismiss_crash() -> Result<(), &'static str> {
    Ok(())
}

#[cfg(any(windows, target_os = "linux"))]
pub fn clear_logs() -> Result<(), &'static str> {
    use std::io::Write as _;
    use std::time::{Duration, Instant};

    let request = CLEAR_REQUEST.get().ok_or("log writer is unavailable")?;
    let mut writer = NON_BLOCKING
        .get()
        .ok_or("log writer is unavailable")?
        .clone();
    let (sender, receiver) = std::sync::mpsc::sync_channel(0);
    let marker = format!("cervus-clear-{}", uuid::Uuid::new_v4()).into_bytes();
    {
        let mut slot = request.lock().map_err(|_| "log writer is unavailable")?;
        if slot.is_some() {
            return Err("log deletion is already pending");
        }
        *slot = Some((marker.clone(), sender));
    }
    let deadline = Instant::now() + Duration::from_secs(5);
    let cleared = loop {
        if writer.write_all(&marker).is_err() {
            if let Ok(mut slot) = request.lock() {
                *slot = None;
            }
            return Err("unable to request log deletion");
        }
        match receiver.recv_timeout(Duration::from_millis(100)) {
            Ok(cleared) => break cleared,
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) if Instant::now() < deadline => {}
            Err(_) => {
                if let Ok(mut slot) = request.lock() {
                    *slot = None;
                }
                return Err("log deletion timed out");
            }
        }
    };
    if !cleared {
        return Err("unable to remove previous log files");
    }
    #[cfg(windows)]
    {
        crash::clear_pending().map_err(|_| "unable to remove crash report")?;
        clear_legacy_logs().map_err(|_| "unable to remove legacy logs")?;
    }
    Ok(())
}

#[cfg(windows)]
fn clear_legacy_logs() -> std::io::Result<()> {
    let executable = std::env::current_exe()?;
    let executable_dir = executable
        .parent()
        .ok_or_else(|| std::io::Error::other("executable directory unavailable"))?;
    let root = if executable_dir.join("portable.txt").is_file() {
        executable_dir.join("data")
    } else {
        directories::BaseDirs::new()
            .ok_or_else(|| std::io::Error::other("configuration directory unavailable"))?
            .config_dir()
            .join("Cervus")
    };
    for name in ["cervus.log", "cervus.log.1"] {
        let path = root.join("logs").join(name);
        match std::fs::symlink_metadata(&path) {
            Ok(metadata) if metadata.file_type().is_file() => std::fs::remove_file(path)?,
            Ok(_) => return Err(std::io::Error::other("invalid legacy log file")),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => return Err(error),
        }
    }
    Ok(())
}

#[cfg(not(any(windows, target_os = "linux")))]
pub fn clear_logs() -> Result<(), &'static str> {
    Err("log deletion is available on Windows")
}

#[cfg(any(windows, target_os = "linux"))]
fn tracing_output() -> std::io::Result<Box<dyn Write + Send>> {
    let directory = logs_directory()?;
    let request = CLEAR_REQUEST
        .get_or_init(|| std::sync::Arc::new(std::sync::Mutex::new(None)))
        .clone();
    let flush = FLUSH_REQUEST
        .get_or_init(|| std::sync::Arc::new(std::sync::Mutex::new(Vec::new())))
        .clone();
    Ok(Box::new(session::SessionWriter::new(
        &directory, request, flush,
    )?))
}

#[cfg(any(windows, target_os = "linux"))]
fn logs_directory() -> std::io::Result<std::path::PathBuf> {
    let base = directories::BaseDirs::new()
        .ok_or_else(|| std::io::Error::other("local application data is unavailable"))?;
    Ok(base.data_local_dir().join("Cervus").join("logs"))
}

#[cfg(not(any(windows, target_os = "linux")))]
fn tracing_output() -> std::io::Result<Box<dyn Write + Send>> {
    Ok(Box::new(std::io::sink()))
}

#[cfg(test)]
struct Logger {
    directory: PathBuf,
}

#[cfg(test)]
impl Logger {
    fn log(&self, level: &str, message: &str) -> std::io::Result<()> {
        fs::create_dir_all(&self.directory)?;
        let path = self.directory.join("cervus.log");
        rotate_if_needed(&path)?;
        let mut file = OpenOptions::new().create(true).append(true).open(path)?;
        // Keep one physical line per record, even for multi-line OS errors.
        let message = message.replace('\r', "\\r").replace('\n', "\\n");
        writeln!(file, "{} [{level}] {message}", timestamp())
    }
}

#[cfg(test)]
fn rotate_if_needed(path: &Path) -> std::io::Result<()> {
    if fs::metadata(path)
        .map(|metadata| metadata.len() >= MAX_LOG_BYTES)
        .unwrap_or(false)
    {
        let backup = path.with_file_name("cervus.log.1");
        if backup.exists() {
            fs::remove_file(&backup)?;
        }
        fs::rename(path, backup)?;
    }
    Ok(())
}

#[cfg(test)]
fn timestamp() -> String {
    match SystemTime::now().duration_since(UNIX_EPOCH) {
        Ok(duration) => format!("{}.{:03}Z", duration.as_secs(), duration.subsec_millis()),
        Err(_) => "time-unavailable".to_owned(),
    }
}

pub fn log_startup() {
    tracing::info!("Application started");
}

pub fn log_error(message: &str) {
    tracing::error!(message = %message);
}

pub fn install_panic_hook() {
    std::panic::set_hook(Box::new(|info| {
        crash::record(info);
        let backtrace = std::backtrace::Backtrace::force_capture();
        let location = info
            .location()
            .map(|location| {
                format!(
                    "{}:{}:{}",
                    location.file(),
                    location.line(),
                    location.column()
                )
            })
            .unwrap_or_else(|| "unknown".to_owned());
        #[cfg(any(windows, target_os = "linux"))]
        {
            let panic_record =
                sanitized_panic_record(&info.to_string(), &location, &backtrace.to_string());
            if let Ok(directory) = logs_directory() {
                let _ = session::SessionWriter::record_panic(&directory, &panic_record);
            }
        }
        tracing::error!(
            panic = %info,
            location = %location,
            backtrace = %backtrace,
            "Application panic"
        );
        flush_panic_logs();
        let _ = rfd::MessageDialog::new()
            .set_title(crate::ui::copy::PANIC_TITLE)
            .set_description(crate::ui::copy::PANIC_MESSAGE)
            .set_level(rfd::MessageLevel::Error)
            .show();
    }));
}

#[cfg(any(windows, target_os = "linux", test))]
fn sanitized_panic_record(message: &str, location: &str, backtrace: &str) -> String {
    let profile =
        directories::BaseDirs::new().map(|dirs| dirs.home_dir().to_string_lossy().into_owned());
    let secrets = environment_secrets();
    let record = format!("PANIC: {message}\nLocation: {location}\nBacktrace: {backtrace}");
    let sanitized = redaction::redact_multiline(&record, profile.as_deref(), &secrets);
    sanitized.chars().take(8192).collect::<String>()
}

fn flush_panic_logs() {
    #[cfg(any(windows, target_os = "linux"))]
    if let Some(writer) = NON_BLOCKING.get() {
        use std::io::Write;
        use std::time::{Duration, Instant};
        let Some(request) = FLUSH_REQUEST.get() else {
            return;
        };
        let Ok(mut slot) = request.lock() else {
            return;
        };
        let marker = format!("cervus-flush-{}", uuid::Uuid::new_v4()).into_bytes();
        let (sender, receiver) = std::sync::mpsc::sync_channel(1);
        slot.push((marker.clone(), sender));
        drop(slot);
        let deadline = Instant::now() + Duration::from_secs(2);
        let mut non_blocking = writer.clone();
        loop {
            if Instant::now() >= deadline {
                break;
            }
            let dropped = writer.error_counter().dropped_lines();
            let _ = non_blocking.write_all(&marker);
            if writer.error_counter().dropped_lines() == dropped {
                match receiver.recv_timeout(Duration::from_millis(100)) {
                    Ok(_) => break,
                    Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break,
                    Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
                }
            }
        }
        if let Ok(mut slot) = request.lock() {
            slot.retain(|(pending, _)| pending != &marker);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn logs_and_rotates_at_one_mib() {
        let temp = tempfile::tempdir().unwrap();
        let logger = Logger {
            directory: temp.path().to_path_buf(),
        };
        let path = temp.path().join("cervus.log");
        fs::write(&path, vec![b'x'; MAX_LOG_BYTES as usize]).unwrap();
        logger.log("TEST", "rotated").unwrap();
        assert_eq!(
            fs::metadata(temp.path().join("cervus.log.1"))
                .unwrap()
                .len(),
            MAX_LOG_BYTES
        );
        let contents = fs::read_to_string(path).unwrap();
        assert!(contents.contains("[TEST] rotated"));
        assert!(contents.contains('Z'));
    }

    #[test]
    fn panic_record_is_sanitized_before_direct_session_write() {
        let record = sanitized_panic_record(
            "password=dummy-password",
            "/home/dummy-user/project/main.rs:7",
            "frame token=dummy-token",
        );
        assert!(!record.contains("dummy-password"));
        assert!(!record.contains("dummy-token"));
        assert!(!record.contains("dummy-user"));
        let temp = tempfile::tempdir().unwrap();
        session::SessionWriter::record_panic(temp.path(), &record).unwrap();
        let path = fs::read_dir(temp.path())
            .unwrap()
            .next()
            .unwrap()
            .unwrap()
            .path();
        let persisted = fs::read_to_string(path).unwrap();
        assert!(persisted.contains("[REDACTED]"));
        assert!(!persisted.contains("dummy-"));
    }
}
