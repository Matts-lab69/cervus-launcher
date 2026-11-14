//! Bounded directory-size estimation for callers to run on a background thread.

use std::collections::HashMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// Maximum number of filesystem entries inspected in one calculation.
pub const DEFAULT_MAX_ENTRIES: usize = 100_000;
/// Maximum number of cached directory estimates.
pub const DEFAULT_CACHE_CAPACITY: usize = 128;
/// Cached estimates are short-lived because directory contents may change.
pub const DEFAULT_CACHE_TTL: Duration = Duration::from_secs(60);

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct SizeLimits {
    pub max_entries: usize,
}

impl Default for SizeLimits {
    fn default() -> Self {
        Self {
            max_entries: DEFAULT_MAX_ENTRIES,
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SizeEstimate {
    /// Sum of regular-file lengths encountered. Directories and links are excluded.
    pub bytes: u64,
    /// Entries examined, including the root directory.
    pub entries: usize,
    /// True when the work limit stopped the traversal; bytes are then a lower bound.
    pub truncated: bool,
    /// Number of entries skipped because metadata or directory enumeration failed.
    pub errors: usize,
}

#[derive(Debug)]
pub enum SizeError {
    Io(io::Error),
    CachePoisoned,
}

impl std::fmt::Display for SizeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Io(error) => write!(f, "directory size calculation failed: {error}"),
            Self::CachePoisoned => write!(f, "directory size cache is unavailable"),
        }
    }
}

impl std::error::Error for SizeError {}

/// Calculate recursively without following symbolic links or Windows reparse points.
/// Errors on individual entries are counted in the returned partial estimate; failure
/// to inspect the requested root is returned as `Err`.
pub fn calculate(path: impl AsRef<Path>, limits: SizeLimits) -> Result<SizeEstimate, SizeError> {
    let root = path.as_ref();
    let root_metadata = fs::symlink_metadata(root).map_err(SizeError::Io)?;
    if is_link_or_reparse(&root_metadata) || !root_metadata.is_dir() {
        return Ok(SizeEstimate {
            bytes: 0,
            entries: 1,
            truncated: false,
            errors: 0,
        });
    }

    let mut estimate = SizeEstimate {
        bytes: 0,
        entries: 1,
        truncated: false,
        errors: 0,
    };
    let mut pending = vec![root.to_path_buf()];
    let max_entries = limits.max_entries.max(1);
    while let Some(directory) = pending.pop() {
        let read_dir = match fs::read_dir(&directory) {
            Ok(entries) => entries,
            Err(_) => {
                estimate.errors += 1;
                continue;
            }
        };
        for entry in read_dir {
            if estimate.entries >= max_entries {
                estimate.truncated = true;
                return Ok(estimate);
            }
            estimate.entries += 1;
            let entry = match entry {
                Ok(entry) => entry,
                Err(_) => {
                    estimate.errors += 1;
                    continue;
                }
            };
            let metadata = match fs::symlink_metadata(entry.path()) {
                Ok(metadata) => metadata,
                Err(_) => {
                    estimate.errors += 1;
                    continue;
                }
            };
            let file_type = metadata.file_type();
            if file_type.is_symlink() || is_link_or_reparse(&metadata) {
                continue;
            }
            if metadata.is_dir() {
                pending.push(entry.path());
            } else if metadata.is_file() {
                estimate.bytes = estimate.bytes.saturating_add(metadata.len());
            }
        }
    }
    Ok(estimate)
}

#[cfg(windows)]
fn is_link_or_reparse(metadata: &fs::Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;
    const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
    metadata.file_type().is_symlink()
        || metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0
}

#[cfg(not(windows))]
fn is_link_or_reparse(metadata: &fs::Metadata) -> bool {
    metadata.file_type().is_symlink()
}

#[derive(Clone, Debug, Eq, Hash, PartialEq)]
struct CacheKey {
    path: PathBuf,
    limits: SizeLimits,
}

struct CacheEntry {
    estimate: SizeEstimate,
    inserted: Instant,
}

struct CacheState {
    entries: HashMap<CacheKey, CacheEntry>,
    order: Vec<CacheKey>,
}

/// Small exact-path-and-limits cache. Invalidation is explicit; capacity eviction is FIFO.
pub struct GameSizeCache {
    capacity: usize,
    ttl: Duration,
    state: Mutex<CacheState>,
}

impl Default for GameSizeCache {
    fn default() -> Self {
        Self::new(DEFAULT_CACHE_CAPACITY)
    }
}

impl GameSizeCache {
    pub fn new(capacity: usize) -> Self {
        Self {
            capacity,
            ttl: DEFAULT_CACHE_TTL,
            state: Mutex::new(CacheState {
                entries: HashMap::new(),
                order: Vec::new(),
            }),
        }
    }

    pub fn get(
        &self,
        path: impl AsRef<Path>,
        limits: SizeLimits,
    ) -> Result<Option<SizeEstimate>, SizeError> {
        let key = CacheKey {
            path: path.as_ref().to_path_buf(),
            limits,
        };
        let mut state = self.state.lock().map_err(|_| SizeError::CachePoisoned)?;
        if state
            .entries
            .get(&key)
            .is_some_and(|entry| entry.inserted.elapsed() >= self.ttl)
        {
            state.entries.remove(&key);
            state.order.retain(|item| item != &key);
        }
        Ok(state.entries.get(&key).map(|entry| entry.estimate.clone()))
    }

    pub fn calculate(
        &self,
        path: impl AsRef<Path>,
        limits: SizeLimits,
    ) -> Result<SizeEstimate, SizeError> {
        let path = path.as_ref();
        if let Some(value) = self.get(path, limits)? {
            return Ok(value);
        }
        let value = calculate(path, limits)?;
        if self.capacity == 0 || value.truncated || value.errors > 0 {
            return Ok(value);
        }
        let key = CacheKey {
            path: path.to_path_buf(),
            limits,
        };
        let mut state = self.state.lock().map_err(|_| SizeError::CachePoisoned)?;
        if !state.entries.contains_key(&key) {
            while state.entries.len() >= self.capacity {
                if state.order.is_empty() {
                    break;
                }
                let oldest = state.order.remove(0);
                state.entries.remove(&oldest);
            }
            state.order.push(key.clone());
        }
        state.entries.insert(
            key,
            CacheEntry {
                estimate: value.clone(),
                inserted: Instant::now(),
            },
        );
        Ok(value)
    }

    pub fn invalidate(&self, path: impl AsRef<Path>) -> Result<bool, SizeError> {
        let path = path.as_ref();
        let mut state = self.state.lock().map_err(|_| SizeError::CachePoisoned)?;
        let keys: Vec<_> = state
            .entries
            .keys()
            .filter(|key| key.path == path)
            .cloned()
            .collect();
        let removed = !keys.is_empty();
        for key in keys {
            state.entries.remove(&key);
        }
        state.order.retain(|key| key.path != path);
        Ok(removed)
    }

    pub fn clear(&self) -> Result<(), SizeError> {
        let mut state = self.state.lock().map_err(|_| SizeError::CachePoisoned)?;
        state.entries.clear();
        state.order.clear();
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn totals_files_and_stops_at_entry_limit() {
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir(dir.path().join("nested")).unwrap();
        fs::write(dir.path().join("a"), b"123").unwrap();
        fs::File::create(dir.path().join("nested/b"))
            .unwrap()
            .write_all(b"4567")
            .unwrap();
        let result = calculate(dir.path(), SizeLimits { max_entries: 20 }).unwrap();
        assert_eq!(result.bytes, 7);
        assert!(!result.truncated);
        let bounded = calculate(dir.path(), SizeLimits { max_entries: 2 }).unwrap();
        assert!(bounded.truncated);
        assert!(bounded.entries <= 2);
    }

    #[test]
    fn cache_can_be_invalidated_and_is_capacity_bounded() {
        let dir = tempfile::tempdir().unwrap();
        let first = dir.path().join("first");
        let second = dir.path().join("second");
        fs::create_dir(&first).unwrap();
        fs::create_dir(&second).unwrap();
        let cache = GameSizeCache::new(1);
        cache.calculate(&first, SizeLimits::default()).unwrap();
        cache.calculate(&second, SizeLimits::default()).unwrap();
        assert!(cache.get(&first, SizeLimits::default()).unwrap().is_none());
        assert!(cache.invalidate(&second).unwrap());
        assert!(cache.get(&second, SizeLimits::default()).unwrap().is_none());
    }

    #[test]
    fn cache_does_not_reuse_estimates_with_different_limits() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("a"), b"123456").unwrap();
        let cache = GameSizeCache::default();
        let broad = SizeLimits { max_entries: 10 };
        let narrow = SizeLimits { max_entries: 1 };
        let complete = cache.calculate(dir.path(), broad).unwrap();
        let bounded = cache.calculate(dir.path(), narrow).unwrap();
        assert_eq!(complete.bytes, 6);
        assert!(bounded.truncated);
        assert_eq!(cache.get(dir.path(), broad).unwrap(), Some(complete));
        assert!(cache.get(dir.path(), narrow).unwrap().is_none());
    }
}
