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
                backup_corrupt(&path, &bytes)?;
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
                backup_corrupt(&path, &bytes)?;
                let location = error
                    .span()
                    .map(|span| {
                        let prefix = text.get(..span.start).unwrap_or("");
                        let line = prefix.bytes().filter(|byte| *byte == b'\n').count() + 1;
                        format!(" Línea aproximada: {line}.")
                    })
                    .unwrap_or_default();
                return Err(InfraError::ConfigParse {
                    path,
                    message: format!("TOML dañado; copia de respaldo creada.{location}"),
                });
            }
        };
        match decode_library(value) {
            Ok(library) => Ok(library),
            Err(_) => {
                backup_corrupt(&path, &bytes)?;
                Err(InfraError::ConfigParse {
                    path,
                    message: "Documento inválido; copia de respaldo creada y original preservado."
                        .into(),
                })
            }
        }
    }

    fn save_library(&self, library: &Library) -> Result<(), InfraError> {
        let path = self.library_path();
        // Otro proceso puede cambiar el archivo entre esta validación y el reemplazo.
        self.load_library()?;
        let text = toml::to_string_pretty(library).map_err(|error| InfraError::ConfigWrite {
            path: path.clone(),
            message: error.to_string(),
        })?;
        write_document(&path, &text)
    }

    fn load_config(&self) -> Result<AppConfig, InfraError> {
        let path = self.config_path();
        let bytes = match fs::read(&path) {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                return Ok(AppConfig::new())
            }
            Err(error) => return Err(io_error(&path, error)),
        };
        let parsed = std::str::from_utf8(&bytes)
            .map_err(|error| error.to_string())
            .and_then(|text| toml::from_str::<toml::Value>(text).map_err(|error| error.to_string()))
            .and_then(|value| {
                let table = value.as_table().ok_or("Se esperaba una tabla TOML")?;
                if table.is_empty() {
                    return Err("El archivo de configuración está vacío".to_owned());
                }
                if let Some(version) = table.get("schema_version") {
                    let version = version.as_integer().ok_or("Versión de esquema inválida")?;
                    if version > 1 {
                        return Err(format!(
                            "Versión futura de esquema no compatible: {version}"
                        ));
                    }
                    if version == 0 {
                        return Err("Versión de esquema 0 no compatible".to_owned());
                    }
                }
                value
                    .try_into::<AppConfig>()
                    .map_err(|error| error.to_string())
            });
        let mut config = match parsed {
            Ok(config) => config,
            Err(message) => {
                backup_corrupt(&path, &bytes)?;
                return Err(InfraError::ConfigParse { path, message });
            }
        };
        config.window_width = config.window_width.max(800);
        config.window_height = config.window_height.max(500);
        Ok(config)
    }

    fn save_config(&self, config: &AppConfig) -> Result<(), InfraError> {
        let path = self.config_path();
        if config.schema_version != 1 {
            return Err(InfraError::ConfigWrite {
                path,
                message: "Versión de esquema de configuración no compatible".into(),
            });
        }
        if path.exists() {
            self.load_config()?;
        }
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
fn backup_corrupt(path: &Path, bytes: &[u8]) -> Result<(), InfraError> {
    backup_corrupt_with(path, bytes, copy_backup)
}

fn backup_corrupt_with(
    path: &Path,
    original: &[u8],
    mut copy: impl FnMut(&[u8], &Path) -> std::io::Result<()>,
) -> Result<(), InfraError> {
    let mut index = 0u32;
    loop {
        let filename = path
            .file_name()
            .ok_or_else(|| InfraError::InvalidPath(path.to_path_buf()))?
            .to_string_lossy();
        let name = if index == 0 {
            format!("{filename}.bak")
        } else {
            format!("{filename}.bak.{index}")
        };
        let backup = path.with_file_name(name);
        match copy(original, &backup) {
            Ok(()) => return Ok(()),
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {
                match fs::symlink_metadata(&backup) {
                    Ok(metadata) if metadata.file_type().is_file() => {
                        let existing =
                            fs::read(&backup).map_err(|error| io_error(&backup, error))?;
                        if existing == original {
                            return Ok(());
                        }
                    }
                    Ok(_) => {}
                    Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
                    Err(error) => return Err(io_error(&backup, error)),
                }
                index = index.checked_add(1).ok_or_else(|| {
                    io_error(
                        &backup,
                        std::io::Error::other("No quedan nombres de respaldo disponibles"),
                    )
                })?;
            }
            Err(error) => return Err(io_error(&backup, error)),
        }
    }
}
fn copy_backup(bytes: &[u8], destination: &Path) -> std::io::Result<()> {
    copy_backup_with(destination, |output| {
        output.write_all(bytes)?;
        output.sync_all()
    })
}

fn copy_backup_with(
    destination: &Path,
    write: impl FnOnce(&mut fs::File) -> std::io::Result<()>,
) -> std::io::Result<()> {
    let mut output = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(destination)?;
    let result = write(&mut output);
    drop(output);
    if let Err(error) = result {
        // Un proceso no cooperante podría sustituir la ruta antes de esta limpieza.
        if let Err(cleanup) = fs::remove_file(destination) {
            return Err(std::io::Error::new(
                cleanup.kind(),
                format!("Falló la escritura del respaldo: {error}; falló su limpieza: {cleanup}"),
            ));
        }
        return Err(error);
    }
    Ok(())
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
        let error = backup_corrupt_with(&path, original, |_, _| {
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
    fn backup_uses_read_snapshot_even_if_source_changes() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("library.toml");
        let snapshot = "documento dañado".as_bytes();
        fs::write(&path, b"documento reemplazado").unwrap();
        backup_corrupt(&path, snapshot).unwrap();
        backup_corrupt(&path, snapshot).unwrap();
        assert_eq!(
            fs::read(path.with_file_name("library.toml.bak")).unwrap(),
            snapshot
        );
        assert!(!path.with_file_name("library.toml.bak.1").exists());
        assert_eq!(fs::read(path).unwrap(), b"documento reemplazado");
    }

    #[test]
    fn backup_creation_never_overwrites_and_cleans_partial_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("library.toml.bak");
        fs::write(&path, b"anterior").unwrap();
        assert_eq!(
            copy_backup(b"nuevo", &path).unwrap_err().kind(),
            std::io::ErrorKind::AlreadyExists
        );
        assert_eq!(fs::read(&path).unwrap(), b"anterior");
        let partial = dir.path().join("library.toml.bak.1");
        let result = copy_backup_with(&partial, |file| {
            file.write_all(b"parcial")?;
            Err(std::io::Error::other("fallo simulado"))
        });
        assert!(result.is_err());
        assert!(!partial.exists());
        assert_eq!(fs::read(path).unwrap(), b"anterior");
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
    fn save_preserves_and_backs_up_invalid_or_future_library() {
        for original in [
            b"".as_slice(),
            b"# vacia\n",
            b"games = [",
            b"\xff",
            b"version = 2\nid = 'default'\nname = ''\ngames = []\n",
            b"version = 3\nid = 'default'\nname = 'Futura'\ngames = []\n",
            b"schema_version = 2\nid = 'default'\nname = 'Futura'\ngames = []\n",
        ] {
            let dir = tempfile::tempdir().unwrap();
            let store = TomlLibraryStore::new(AppDirs::for_root(dir.path().to_path_buf()));
            let path = store.library_path();
            fs::write(&path, original).unwrap();
            let library = Library::new(LibraryId::default_library(), "Nueva");
            assert!(store.save_library(&library).is_err());
            assert_eq!(fs::read(&path).unwrap(), original);
            assert_eq!(
                fs::read(path.with_file_name("library.toml.bak")).unwrap(),
                original
            );
        }
    }

    #[test]
    fn save_creates_and_updates_valid_library() {
        let dir = tempfile::tempdir().unwrap();
        let store = TomlLibraryStore::new(AppDirs::for_root(dir.path().to_path_buf()));
        let mut library = Library::new(LibraryId::default_library(), "Primera");
        store.save_library(&library).unwrap();
        assert_eq!(store.load_library().unwrap(), library);
        library.name = "Actualizada".into();
        store.save_library(&library).unwrap();
        assert_eq!(store.load_library().unwrap(), library);
        assert!(!store
            .library_path()
            .with_file_name("library.toml.bak")
            .exists());
    }

    #[test]
    fn invalid_config_is_preserved_and_cannot_be_overwritten() {
        for original in [
            b"".as_slice(),
            b"# vacio\n",
            b"theme = [",
            b"\xff",
            b"schema_version = 0\ntheme = 'dark'\n",
            b"schema_version = 2\ntheme = 'future'\n",
        ] {
            let dir = tempfile::tempdir().unwrap();
            let store = TomlLibraryStore::new(AppDirs::for_root(dir.path().to_path_buf()));
            let path = store.config_path();
            fs::write(&path, original).unwrap();
            assert!(store.load_config().is_err());
            assert!(store.save_config(&AppConfig::new()).is_err());
            assert_eq!(fs::read(&path).unwrap(), original);
            assert_eq!(
                fs::read(path.with_file_name("config.toml.bak")).unwrap(),
                original
            );
        }
    }

    #[test]
    fn invalid_config_retries_reuse_matching_backup_and_preserve_distinct_versions() {
        let dir = tempfile::tempdir().unwrap();
        let store = TomlLibraryStore::new(AppDirs::for_root(dir.path().to_path_buf()));
        let path = store.config_path();
        let first = b"theme = [";
        let second = b"schema_version = 2\n";
        let backup = path.with_file_name("config.toml.bak");
        let backup_one = path.with_file_name("config.toml.bak.1");
        let backup_two = path.with_file_name("config.toml.bak.2");
        fs::write(&backup, b"respaldo anterior").unwrap();
        fs::write(&path, first).unwrap();
        for _ in 0..5 {
            assert!(store.save_config(&AppConfig::new()).is_err());
        }
        assert_eq!(fs::read(&path).unwrap(), first);
        assert_eq!(fs::read(&backup).unwrap(), b"respaldo anterior");
        assert_eq!(fs::read(&backup_one).unwrap(), first);
        assert!(!backup_two.exists());

        fs::write(&path, second).unwrap();
        for _ in 0..5 {
            assert!(store.save_config(&AppConfig::new()).is_err());
        }
        assert_eq!(fs::read(&path).unwrap(), second);
        assert_eq!(fs::read(&backup_one).unwrap(), first);
        assert_eq!(fs::read(&backup_two).unwrap(), second);
        assert!(!path.with_file_name("config.toml.bak.3").exists());

        fs::write(&path, first).unwrap();
        assert!(store.save_config(&AppConfig::new()).is_err());
        assert!(!path.with_file_name("config.toml.bak.3").exists());
    }

    #[test]
    fn config_without_schema_version_remains_compatible() {
        let dir = tempfile::tempdir().unwrap();
        let store = TomlLibraryStore::new(AppDirs::for_root(dir.path().to_path_buf()));
        let path = store.config_path();
        let original = b"theme = 'dark'\n";
        fs::write(&path, original).unwrap();
        fs::write(path.with_file_name("config.toml.bak"), b"anterior").unwrap();
        let config = store.load_config().unwrap();
        assert_eq!(config.schema_version, 1);
        store.save_config(&config).unwrap();
        assert_eq!(
            fs::read(path.with_file_name("config.toml.bak")).unwrap(),
            b"anterior"
        );
        assert!(!path.with_file_name("config.toml.bak.1").exists());
        assert_eq!(store.load_config().unwrap(), config);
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
