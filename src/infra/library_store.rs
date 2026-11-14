use crate::application::config::AppConfig;
use crate::application::ports::LibraryStore;
use crate::domain::ids::LibraryId;
use crate::domain::library::Library;
use crate::infra::errors::InfraError;
use crate::infra::library_toml::decode_library;
use crate::infra::paths::AppDirs;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

pub struct TomlLibraryStore {
    pub dirs: AppDirs,
}

impl TomlLibraryStore {
    pub fn new(dirs: AppDirs) -> Self {
        Self { dirs }
    }
    fn library_path(&self) -> PathBuf {
        self.dirs.data_dir.join("library.toml")
    }
    fn config_path(&self) -> PathBuf {
        self.dirs.config_dir.join("config.toml")
    }
    pub fn import_cover(&self, game_id: &str, source: &Path) -> Result<PathBuf, InfraError> {
        let ext = source
            .extension()
            .and_then(|value| value.to_str())
            .map(str::to_ascii_lowercase)
            .filter(|ext| matches!(ext.as_str(), "png" | "jpg" | "jpeg" | "svg"))
            .ok_or_else(|| InfraError::InvalidPath(source.to_path_buf()))?;
        let metadata = fs::metadata(source).map_err(|error| io_error(source, error))?;
        if !metadata.is_file() || metadata.len() > 10 * 1024 * 1024 {
            return Err(InfraError::Unsupported(
                "La portada debe ser un archivo de hasta 10 MiB".into(),
            ));
        }
        let id =
            uuid::Uuid::parse_str(game_id).map_err(|error| InfraError::Parse(error.to_string()))?;
        let covers = self.dirs.data_dir.join("covers");
        fs::create_dir_all(&covers).map_err(|error| io_error(&covers, error))?;
        let destination = covers.join(format!("{id}.{ext}"));
        let tmp = destination.with_extension(format!("{ext}.tmp"));
        let bytes = fs::read(source).map_err(|error| io_error(source, error))?;
        atomic_write_bytes(&destination, &tmp, &bytes)?;
        Ok(destination)
    }
}

impl LibraryStore for TomlLibraryStore {
    fn import_cover(&self, game_id: &str, source: &Path) -> Result<PathBuf, InfraError> {
        TomlLibraryStore::import_cover(self, game_id, source)
    }

    fn load_library(&self) -> Result<Library, InfraError> {
        let path = self.library_path();
        let bytes = match fs::read(&path) {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                return empty_library(&path)
            }
            Err(error) => return Err(io_error(&path, error)),
        };
        let text = match std::str::from_utf8(&bytes) {
            Ok(text) => text,
            Err(error) => {
                backup_corrupt(&path)?;
                return Err(InfraError::ConfigParse {
                    path: path.clone(),
                    message: format!(
                        "El archivo no es UTF-8 válido; copia de respaldo creada. {error}"
                    ),
                });
            }
        };
        let value: toml::Value = match toml::from_str(text) {
            Ok(value) => value,
            Err(error) => {
                backup_corrupt(&path)?;
                return Err(InfraError::ConfigParse {
                    path,
                    message: format!("TOML dañado; copia de respaldo creada. {error}"),
                });
            }
        };
        match decode_library(value) {
            Ok(library) => Ok(library),
            Err(message) => {
                backup_corrupt(&path)?;
                Err(InfraError::ConfigParse {
                    path,
                    message: format!("Documento inválido; copia de respaldo creada y original preservado. {message}"),
                })
            }
        }
    }

    fn save_library(&self, library: &Library) -> Result<(), InfraError> {
        let path = self.library_path();
        let text = toml::to_string_pretty(library).map_err(|error| InfraError::ConfigWrite {
            path: path.clone(),
            message: error.to_string(),
        })?;
        write_document(&path, &text)
    }

    fn load_config(&self) -> Result<AppConfig, InfraError> {
        let path = self.config_path();
        let text = match fs::read_to_string(&path) {
            Ok(text) => text,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                return Ok(AppConfig::new())
            }
            Err(error) => return Err(io_error(&path, error)),
        };
        let mut config: AppConfig =
            toml::from_str(&text).map_err(|error| InfraError::ConfigParse {
                path,
                message: error.to_string(),
            })?;
        config.window_width = config.window_width.max(800);
        config.window_height = config.window_height.max(500);
        Ok(config)
    }

    fn save_config(&self, config: &AppConfig) -> Result<(), InfraError> {
        let path = self.config_path();
        let text = toml::to_string_pretty(config).map_err(|error| InfraError::ConfigWrite {
            path: path.clone(),
            message: error.to_string(),
        })?;
        write_document(&path, &text)
    }
}

#[derive(Default)]
pub struct MemoryLibraryStore {
    state: Mutex<(Option<Library>, AppConfig)>,
}
impl MemoryLibraryStore {
    pub fn new(library: Option<Library>, config: AppConfig) -> Self {
        Self {
            state: Mutex::new((library, config)),
        }
    }
}
impl LibraryStore for MemoryLibraryStore {
    fn load_library(&self) -> Result<Library, InfraError> {
        self.state
            .lock()
            .map_err(lock_error)?
            .0
            .clone()
            .map(Ok)
            .unwrap_or_else(|| empty_library(Path::new("memory")))
    }
    fn save_library(&self, library: &Library) -> Result<(), InfraError> {
        self.state.lock().map_err(lock_error)?.0 = Some(library.clone());
        Ok(())
    }
    fn load_config(&self) -> Result<AppConfig, InfraError> {
        Ok(self.state.lock().map_err(lock_error)?.1.clone())
    }
    fn save_config(&self, config: &AppConfig) -> Result<(), InfraError> {
        self.state.lock().map_err(lock_error)?.1 = config.clone();
        Ok(())
    }
}

fn empty_library(path: &Path) -> Result<Library, InfraError> {
    let id = LibraryId::new("default").map_err(|error| InfraError::ConfigParse {
        path: path.to_path_buf(),
        message: error.to_string(),
    })?;
    Ok(Library::new(id, "Default"))
}
fn write_document(path: &Path, text: &str) -> Result<(), InfraError> {
    let parent = path
        .parent()
        .ok_or_else(|| InfraError::InvalidPath(path.to_path_buf()))?;
    fs::create_dir_all(parent).map_err(|error| io_error(parent, error))?;
    let tmp = path.with_extension("toml.tmp");
    atomic_write_bytes(path, &tmp, text.as_bytes())
}
fn atomic_write_bytes(path: &Path, tmp: &Path, bytes: &[u8]) -> Result<(), InfraError> {
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(tmp)
        .map_err(|error| io_error(tmp, error))?;
    let result = file.write_all(bytes).and_then(|()| file.sync_all());
    drop(file);
    if let Err(error) = result {
        let _ = fs::remove_file(tmp);
        return Err(io_error(tmp, error));
    }
    if let Err(error) = replace_file(tmp, path) {
        let _ = fs::remove_file(tmp);
        return Err(io_error(path, error));
    }
    Ok(())
}
fn replace_file(from: &Path, to: &Path) -> std::io::Result<()> {
    fs::rename(from, to)
}
fn backup_corrupt(path: &Path) -> Result<(), InfraError> {
    backup_corrupt_with(path, copy_backup)
}

fn backup_corrupt_with(
    path: &Path,
    mut copy: impl FnMut(&Path, &Path) -> std::io::Result<()>,
) -> Result<(), InfraError> {
    let mut index = 0u32;
    loop {
        let name = if index == 0 {
            "library.toml.bak".to_owned()
        } else {
            format!("library.toml.bak.{index}")
        };
        let backup = path.with_file_name(name);
        match copy(path, &backup) {
            Ok(()) => return Ok(()),
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {
                index = index.saturating_add(1)
            }
            Err(error) => return Err(io_error(&backup, error)),
        }
    }
}
fn copy_backup(source: &Path, destination: &Path) -> std::io::Result<()> {
    let bytes = fs::read(source)?;
    let mut output = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(destination)?;
    let result = (|| {
        output.write_all(&bytes)?;
        output.sync_all()?;
        drop(output);
        if fs::read(destination)? != bytes {
            return Err(std::io::Error::other("La copia de respaldo no coincide"));
        }
        Ok(())
    })();
    if result.is_err() {
        let _ = fs::remove_file(destination);
    }
    result
}
fn io_error(path: &Path, error: std::io::Error) -> InfraError {
    let probable_cause = match error.kind() {
        std::io::ErrorKind::NotFound => "requested item does not exist",
        std::io::ErrorKind::PermissionDenied => "insufficient permissions",
        std::io::ErrorKind::AlreadyExists => "item already exists",
        std::io::ErrorKind::InvalidData => "data format is invalid",
        std::io::ErrorKind::StorageFull => "storage may be full",
        _ => "filesystem error; cause undetermined",
    };
    tracing::error!(
        operation = "data_file_io",
        os_code = error.raw_os_error(),
        error = %error,
        probable_cause,
        "Data file operation failed"
    );
    InfraError::Io {
        path: path.to_path_buf(),
        message: error.to_string(),
    }
}
fn lock_error<T>(_: std::sync::PoisonError<T>) -> InfraError {
    InfraError::Unsupported("Almacén en memoria bloqueado".into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::application::config::AppConfig;
    use crate::application::ports::LibraryStore;
    use crate::domain::ids::LibraryId;

    #[test]
    fn replace_overwrites_existing_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("library.toml");
        fs::write(&path, "old").unwrap();
        write_document(&path, "new").unwrap();
        assert_eq!(fs::read_to_string(path).unwrap(), "new");
    }

    #[test]
    fn rename_failure_keeps_original_and_cleans_own_temp() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("library.toml");
        fs::create_dir(&path).unwrap();
        fs::write(path.join("preserved"), "original").unwrap();
        let tmp = dir.path().join("library.toml.tmp");
        assert!(atomic_write_bytes(&path, &tmp, b"new").is_err());
        assert_eq!(
            fs::read_to_string(path.join("preserved")).unwrap(),
            "original"
        );
        assert!(!tmp.exists());
    }

    #[test]
    fn stale_temp_is_never_truncated() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("library.toml");
        let tmp = dir.path().join("library.toml.tmp");
        fs::write(&tmp, "unknown temp").unwrap();
        assert!(write_document(&path, "new").is_err());
        assert_eq!(fs::read_to_string(tmp).unwrap(), "unknown temp");
    }

    #[test]
    fn corrupt_file_is_copied_and_preserved() {
        let dir = tempfile::tempdir().unwrap();
        let store = TomlLibraryStore::new(AppDirs::for_root(dir.path().to_path_buf()));
        fs::create_dir_all(&store.dirs.data_dir).unwrap();
        let path = store.library_path();
        let corrupt = b"not = [toml";
        fs::write(&path, corrupt).unwrap();
        assert!(store.load_library().is_err());
        assert_eq!(fs::read(&path).unwrap(), corrupt);
        assert_eq!(
            fs::read(path.with_file_name("library.toml.bak")).unwrap(),
            corrupt
        );
    }

    #[test]
    fn failed_corruption_backup_preserves_original() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("library.toml");
        let original = b"not = [toml";
        fs::write(&path, original).unwrap();
        let error = backup_corrupt_with(&path, |_, _| {
            Err(std::io::Error::new(
                std::io::ErrorKind::PermissionDenied,
                "injected backup failure",
            ))
        })
        .unwrap_err();
        assert!(matches!(error, InfraError::Io { .. }));
        assert_eq!(fs::read(path).unwrap(), original);
    }

    #[test]
    fn semantic_corruption_backup_copies_without_replacing_source() {
        let dir = tempfile::tempdir().unwrap();
        let store = TomlLibraryStore::new(AppDirs::for_root(dir.path().to_path_buf()));
        let path = store.library_path();
        let original =
            b"version = 2\nid = \"default\"\nname = \"\"\nschema_version = 1\ngames = []\n";
        fs::write(&path, original).unwrap();
        assert!(store.load_library().is_err());
        assert_eq!(fs::read(&path).unwrap(), original);
        assert_eq!(
            fs::read(path.with_file_name("library.toml.bak")).unwrap(),
            original
        );
    }

    #[test]
    fn invalid_utf8_is_backed_up_and_source_is_preserved() {
        let dir = tempfile::tempdir().unwrap();
        let store = TomlLibraryStore::new(AppDirs::for_root(dir.path().to_path_buf()));
        let path = store.library_path();
        let original = [0xff, 0xfe, 0x80];
        fs::write(&path, original).unwrap();
        assert!(store.load_library().is_err());
        assert_eq!(fs::read(&path).unwrap(), original);
        assert_eq!(
            fs::read(path.with_file_name("library.toml.bak")).unwrap(),
            original
        );
    }

    #[test]
    fn missing_library_and_memory_store_work() {
        let dir = tempfile::tempdir().unwrap();
        let store = TomlLibraryStore::new(AppDirs::for_root(dir.path().to_path_buf()));
        assert!(store.load_library().unwrap().games.is_empty());
        let memory = MemoryLibraryStore::new(
            Some(Library::new(LibraryId::default_library(), "Demo")),
            AppConfig::new(),
        );
        assert_eq!(memory.load_library().unwrap().name, "Demo");
        assert_eq!(memory.load_config().unwrap(), AppConfig::new());
    }

    #[test]
    fn utf8_library_round_trips() {
        let dir = tempfile::tempdir().unwrap();
        let store = TomlLibraryStore::new(AppDirs::for_root(dir.path().join("datos-ñ")));
        let mut library = Library::new(LibraryId::default_library(), "Biblioteca ñ");
        library.games.push(
            crate::domain::game::Game::new(
                crate::domain::ids::GameId::new("g-ñ").unwrap(),
                "Juego 日本語",
                PathBuf::from("juego.exe"),
            )
            .unwrap(),
        );
        store.save_library(&library).unwrap();
        assert_eq!(store.load_library().unwrap(), library);
    }

    #[test]
    fn cover_is_copied_under_uuid_filename() {
        let dir = tempfile::tempdir().unwrap();
        let store = TomlLibraryStore::new(AppDirs::for_root(dir.path().to_path_buf()));
        let source = dir.path().join("elegida.JPG");
        fs::write(&source, b"cover").unwrap();
        let id = uuid::Uuid::new_v4();
        let copied = store.import_cover(&id.to_string(), &source).unwrap();
        assert_eq!(copied, dir.path().join("covers").join(format!("{id}.jpg")));
        assert_eq!(fs::read(copied).unwrap(), b"cover");
    }
}
