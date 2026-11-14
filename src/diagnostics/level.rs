use std::sync::atomic::{AtomicUsize, Ordering};

const LEVELS: [&str; 5] = ["error", "warn", "info", "debug", "trace"];
static CURRENT: AtomicUsize = AtomicUsize::new(2);

pub(super) fn initial_filter() -> tracing_subscriber::EnvFilter {
    let saved = load_preference().unwrap_or(2);
    CURRENT.store(saved, Ordering::Relaxed);
    tracing_subscriber::EnvFilter::try_from_env("CERVUS_LOG")
        .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new(LEVELS[saved]))
}

pub(super) fn current() -> i32 {
    CURRENT.load(Ordering::Relaxed) as i32
}

pub(super) fn set(index: i32) -> Result<(), &'static str> {
    let index = usize::try_from(index).map_err(|_| "invalid log level")?;
    let level = LEVELS.get(index).ok_or("invalid log level")?;
    save_preference(level).map_err(|_| "unable to save log level")?;
    if std::env::var_os("CERVUS_LOG").is_none() {
        super::reload_filter(level)?;
    }
    CURRENT.store(index, Ordering::Relaxed);
    Ok(())
}

#[cfg(windows)]
fn preference_path() -> std::io::Result<std::path::PathBuf> {
    let executable = std::env::current_exe()?;
    let directory = executable
        .parent()
        .ok_or_else(|| std::io::Error::other("executable directory unavailable"))?;
    if directory.join("portable.txt").is_file() {
        return Ok(directory.join("data").join("logging-level"));
    }
    let dirs = directories::BaseDirs::new()
        .ok_or_else(|| std::io::Error::other("application data is unavailable"))?;
    Ok(dirs.config_dir().join("Cervus").join("logging-level"))
}

#[cfg(windows)]
fn load_preference() -> Option<usize> {
    use std::io::Read;
    let mut content = String::new();
    std::fs::File::open(preference_path().ok()?)
        .ok()?
        .take(64)
        .read_to_string(&mut content)
        .ok()?;
    LEVELS.iter().position(|level| *level == content.trim())
}

#[cfg(not(windows))]
fn load_preference() -> Option<usize> {
    None
}

#[cfg(windows)]
fn save_preference(value: &str) -> std::io::Result<()> {
    let path = preference_path()?;
    let parent = path
        .parent()
        .ok_or_else(|| std::io::Error::other("configuration directory is unavailable"))?;
    std::fs::create_dir_all(parent)?;
    std::fs::write(path, value)
}

#[cfg(not(windows))]
fn save_preference(_value: &str) -> std::io::Result<()> {
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::LEVELS;

    #[test]
    fn five_levels_are_distinct_and_ordered() {
        assert_eq!(LEVELS, ["error", "warn", "info", "debug", "trace"]);
    }
}
