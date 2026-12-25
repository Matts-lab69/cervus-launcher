use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

const MAX_AGE: Duration = Duration::from_secs(14 * 24 * 60 * 60);
const MAX_TOTAL_BYTES: u64 = 20 * 1024 * 1024;

struct Entry {
    path: PathBuf,
    modified: SystemTime,
    bytes: u64,
}

pub(super) fn is_session_name(name: &str) -> bool {
    let Some(stem) = name
        .strip_prefix("cervus-session-")
        .and_then(|s| s.strip_suffix(".log"))
    else {
        return false;
    };
    let Some((id, index)) = stem.rsplit_once('-') else {
        return false;
    };
    index.len() >= 6
        && index.bytes().all(|byte| byte.is_ascii_digit())
        && index.parse::<u32>().is_ok()
        && uuid::Uuid::parse_str(id).is_ok_and(|uuid| uuid.to_string() == id)
}

pub(super) fn prune(directory: &Path, active: Option<&Path>) -> io::Result<()> {
    prune_with_limits(
        directory,
        active,
        SystemTime::now(),
        MAX_AGE,
        MAX_TOTAL_BYTES,
    )
}

pub(super) fn clear_sessions(directory: &Path, active: &Path) -> io::Result<()> {
    for item in fs::read_dir(directory)? {
        let item = item?;
        let name = item.file_name();
        let Some(name) = name.to_str() else { continue };
        if !is_session_name(name) {
            continue;
        }
        let path = item.path();
        if path != active && fs::symlink_metadata(&path)?.file_type().is_file() {
            fs::remove_file(path)?;
        }
    }
    Ok(())
}

fn prune_with_limits(
    directory: &Path,
    active: Option<&Path>,
    now: SystemTime,
    max_age: Duration,
    max_total_bytes: u64,
) -> io::Result<()> {
    let mut entries = Vec::new();
    for item in fs::read_dir(directory)? {
        let item = item?;
        let name = item.file_name();
        let Some(name) = name.to_str() else { continue };
        if !is_session_name(name) {
            continue;
        }
        let metadata = fs::symlink_metadata(item.path())?;
        if !metadata.file_type().is_file() {
            continue;
        }
        entries.push(Entry {
            path: item.path(),
            modified: metadata.modified().unwrap_or(now),
            bytes: metadata.len(),
        });
    }
    entries.sort_by(|a, b| a.modified.cmp(&b.modified).then(a.path.cmp(&b.path)));
    let mut total = entries.iter().map(|entry| entry.bytes).sum::<u64>();
    for entry in entries {
        if active.is_some_and(|path| path == entry.path) {
            continue;
        }
        let expired = now.duration_since(entry.modified).unwrap_or_default() > max_age;
        if expired || total > max_total_bytes {
            fs::remove_file(&entry.path)?;
            total = total.saturating_sub(entry.bytes);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn size_retention_preserves_active_and_unrelated_files() {
        let dir = tempfile::tempdir().unwrap();
        let old = dir
            .path()
            .join("cervus-session-00000000-0000-0000-0000-000000000001-000000.log");
        let active = dir
            .path()
            .join("cervus-session-00000000-0000-0000-0000-000000000002-000000.log");
        let unrelated = dir.path().join("unrelated.log");
        fs::write(&old, b"123456").unwrap();
        fs::write(&active, b"123456").unwrap();
        fs::write(&unrelated, b"123456").unwrap();
        prune_with_limits(dir.path(), Some(&active), SystemTime::now(), MAX_AGE, 6).unwrap();
        assert!(!old.exists());
        assert!(active.exists());
        assert!(unrelated.exists());
    }

    #[test]
    fn age_retention_does_not_remove_active_file() {
        let dir = tempfile::tempdir().unwrap();
        let old = dir
            .path()
            .join("cervus-session-00000000-0000-0000-0000-000000000001-000000.log");
        let active = dir
            .path()
            .join("cervus-session-00000000-0000-0000-0000-000000000002-000000.log");
        fs::write(&old, b"old").unwrap();
        fs::write(&active, b"active").unwrap();
        let future = SystemTime::now() + MAX_AGE + Duration::from_secs(10);
        prune_with_limits(dir.path(), Some(&active), future, MAX_AGE, MAX_TOTAL_BYTES).unwrap();
        assert!(!old.exists());
        assert!(active.exists());
    }
}
