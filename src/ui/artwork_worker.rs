use crate::domain::ids::GameId;
use crate::infra::artwork::ArtworkKind;
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, SyncSender};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

const CACHE_LIMIT: u64 = 128 * 1024 * 1024;
const CACHE_MAX_ENTRIES: usize = 10_000;
const CACHE_MAX_DEPTH: usize = 8;
const FAILURE_BACKOFF: Duration = Duration::from_secs(15 * 60);
const MAX_JOB_STATES: usize = 512;

#[derive(Clone)]
struct JobState {
    name: String,
    pending: bool,
    retry_after: Instant,
}

pub struct ArtworkWorker {
    sender: SyncSender<(GameId, String, PathBuf)>,
    states: Arc<Mutex<HashMap<GameId, JobState>>>,
}

impl ArtworkWorker {
    pub fn start(output: mpsc::Sender<super::controller_worker::ControllerCommand>) -> Self {
        let (sender, receiver) = mpsc::sync_channel::<(GameId, String, PathBuf)>(8);
        let states = Arc::new(Mutex::new(HashMap::<GameId, JobState>::new()));
        let worker_states = states.clone();
        let _ = thread::Builder::new()
            .name("cervus-artwork".into())
            .spawn(move || {
                for (id, name, root) in receiver {
                    let files = find_and_download(id, &name, &root);
                    if let Ok(mut states) = worker_states.lock() {
                        if let Some(state) = states.get_mut(&id) {
                            if state.name == name {
                                state.pending = false;
                                state.retry_after = Instant::now() + FAILURE_BACKOFF;
                            }
                        }
                    }
                    let _ = output.send(super::controller_worker::ControllerCommand::ArtworkReady(
                        id, name, files,
                    ));
                }
            });
        Self { sender, states }
    }

    pub fn enqueue(&self, id: GameId, name: String, data_dir: PathBuf) {
        let Ok(mut states) = self.states.lock() else {
            return;
        };
        if states.len() >= MAX_JOB_STATES {
            let now = Instant::now();
            states.retain(|_, state| state.pending || state.retry_after > now);
            if states.len() >= MAX_JOB_STATES && !states.contains_key(&id) {
                return;
            }
        }
        if let Some(state) = states.get(&id) {
            if state.name == name && (state.pending || Instant::now() < state.retry_after) {
                return;
            }
        }
        states.insert(
            id,
            JobState {
                name: name.clone(),
                pending: true,
                retry_after: Instant::now(),
            },
        );
        if self.sender.try_send((id, name, data_dir)).is_err() {
            states.remove(&id);
        }
    }
}

fn find_and_download(id: GameId, name: &str, data_dir: &Path) -> Vec<(ArtworkKind, PathBuf)> {
    let root = data_dir.join("cache").join("artwork");
    let Ok(used) = dir_size(&root) else {
        return Vec::new();
    };
    let Ok(found) = crate::infra::artwork::search(name, None) else {
        return Vec::new();
    };
    let dir = root.join(id.to_string());
    if !ensure_cache_dir(&root, &dir) {
        return Vec::new();
    }
    let mut remaining = CACHE_LIMIT.saturating_sub(used);
    let mut saved = Vec::new();
    for item in found {
        if remaining == 0 {
            break;
        }
        let token = uuid::Uuid::new_v4().to_string();
        let temp = dir.join(format!(".download-{token}"));
        let Ok(bytes) = crate::infra::artwork::download_bytes(&item) else {
            continue;
        };
        let Some(extension) = image_extension(&bytes) else {
            continue;
        };
        if bytes.len() as u64 > remaining {
            continue;
        }
        let destination = dir.join(format!("{}-{token}.{extension}", kind_name(item.kind)));
        if write_new(&temp, &bytes) && publish_new(&temp, &destination) {
            remaining = remaining.saturating_sub(bytes.len() as u64);
            saved.push((item.kind, destination));
        }
        let _ = fs::remove_file(&temp);
    }
    saved
}

fn ensure_cache_dir(root: &Path, game_dir: &Path) -> bool {
    let Some(cache_dir) = root.parent() else {
        return false;
    };
    for path in [cache_dir, root, game_dir] {
        match fs::symlink_metadata(path) {
            Ok(meta) if meta.file_type().is_dir() && !is_link_or_reparse(&meta) => continue,
            Ok(_) => return false,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                if fs::create_dir(path).is_err() {
                    return false;
                }
                let Ok(meta) = fs::symlink_metadata(path) else {
                    return false;
                };
                if !meta.file_type().is_dir() || is_link_or_reparse(&meta) {
                    return false;
                }
            }
            Err(_) => return false,
        }
    }
    true
}

fn write_new(path: &Path, bytes: &[u8]) -> bool {
    use std::io::Write;
    let Ok(mut file) = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
    else {
        return false;
    };
    file.write_all(bytes).is_ok() && file.sync_all().is_ok()
}

fn publish_new(temp: &Path, destination: &Path) -> bool {
    if fs::hard_link(temp, destination).is_err() {
        return false;
    }
    fs::remove_file(temp).is_ok()
}

fn image_extension(bytes: &[u8]) -> Option<&'static str> {
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        Some("png")
    } else if bytes.starts_with(b"\xff\xd8\xff") {
        Some("jpg")
    } else {
        None
    }
}

fn kind_name(kind: ArtworkKind) -> &'static str {
    match kind {
        ArtworkKind::Grid => "grid",
        ArtworkKind::Hero => "hero",
        ArtworkKind::Icon => "icon",
    }
}

fn dir_size(path: &Path) -> Result<u64, ()> {
    match fs::symlink_metadata(path) {
        Ok(metadata) if metadata.file_type().is_dir() && !is_link_or_reparse(&metadata) => {}
        Ok(_) => return Err(()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(0),
        Err(_) => return Err(()),
    }
    let mut entries = 0usize;
    let mut total = 0u64;
    dir_size_inner(path, 0, &mut entries, &mut total)?;
    Ok(total)
}

fn dir_size_inner(
    path: &Path,
    depth: usize,
    entries: &mut usize,
    total: &mut u64,
) -> Result<(), ()> {
    if depth > CACHE_MAX_DEPTH {
        return Err(());
    }
    let listing = match fs::read_dir(path) {
        Ok(listing) => listing,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(_) => return Err(()),
    };
    for entry in listing {
        *entries += 1;
        if *entries > CACHE_MAX_ENTRIES {
            return Err(());
        }
        let entry = entry.map_err(|_| ())?;
        let metadata = fs::symlink_metadata(entry.path()).map_err(|_| ())?;
        let kind = metadata.file_type();
        if is_link_or_reparse(&metadata) {
            return Err(());
        }
        if kind.is_dir() {
            dir_size_inner(&entry.path(), depth + 1, entries, total)?;
        } else if kind.is_file() {
            *total = total.checked_add(metadata.len()).ok_or(())?;
        } else {
            return Err(());
        }
        if *total > CACHE_LIMIT {
            return Err(());
        }
    }
    Ok(())
}

#[cfg(windows)]
fn is_link_or_reparse(metadata: &fs::Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;
    metadata.file_type().is_symlink() || metadata.file_attributes() & 0x400 != 0
}

#[cfg(not(windows))]
fn is_link_or_reparse(metadata: &fs::Metadata) -> bool {
    metadata.file_type().is_symlink()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cache_size_counts_files_recursively() {
        let temp = tempfile::tempdir().unwrap();
        fs::create_dir_all(temp.path().join("game")).unwrap();
        fs::write(temp.path().join("game/image"), [0; 17]).unwrap();
        assert_eq!(dir_size(temp.path()), Ok(17));
    }

    #[test]
    fn cache_size_fails_closed_on_symlink() {
        let temp = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        fs::write(outside.path().join("secret"), [0; 5]).unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink(outside.path(), temp.path().join("link")).unwrap();
        #[cfg(windows)]
        std::os::windows::fs::symlink_dir(outside.path(), temp.path().join("link")).unwrap();
        assert!(dir_size(temp.path()).is_err());
    }

    #[test]
    fn cache_size_rejects_excessive_entry_count() {
        let temp = tempfile::tempdir().unwrap();
        for i in 0..=CACHE_MAX_ENTRIES {
            fs::write(temp.path().join(format!("{i}")), []).unwrap();
        }
        assert!(dir_size(temp.path()).is_err());
    }

    #[test]
    fn image_format_comes_from_signature() {
        assert_eq!(image_extension(b"\x89PNG\r\n\x1a\nrest"), Some("png"));
        assert_eq!(image_extension(b"\xff\xd8\xffrest"), Some("jpg"));
        assert_eq!(image_extension(b"not an image"), None);
    }
}
