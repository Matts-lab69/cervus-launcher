#[cfg(windows)]
use std::path::PathBuf;

#[cfg(windows)]
fn key_path() -> Option<PathBuf> {
    directories::BaseDirs::new()
        .map(|dirs| dirs.config_dir().join("cervus").join("steamgriddb.key"))
}

#[cfg(windows)]
pub fn save(value: &str) -> Result<(), String> {
    let value = value.trim();
    if value.len() > 512 || value.is_empty() || value.contains(['\r', '\n']) {
        return Err("Invalid key value".into());
    }
    let path = key_path().ok_or_else(|| "Configuration directory unavailable".to_string())?;
    let parent = path
        .parent()
        .ok_or_else(|| "Invalid configuration path".to_string())?;
    std::fs::create_dir_all(parent)
        .map_err(|_| "Could not create configuration directory".to_string())?;
    use std::io::Write;
    use std::os::windows::fs::MetadataExt;
    const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
    match std::fs::symlink_metadata(&path) {
        Ok(metadata)
            if metadata.is_file()
                && metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT == 0 => {}
        Ok(_) => return Err("Invalid key file".into()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(_) => return Err("Could not inspect the key file".into()),
    }
    let temporary = parent.join(format!(".sgdb-{}.tmp", uuid::Uuid::new_v4()));
    let result = (|| -> std::io::Result<()> {
        let mut file = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temporary)?;
        file.write_all(value.as_bytes())?;
        file.sync_all()?;
        drop(file);
        std::fs::rename(&temporary, &path)
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(&temporary);
    }
    result.map_err(|_| "Could not save the key".to_string())
}

#[cfg(windows)]
pub fn clear() -> Result<(), String> {
    if let Some(path) = key_path() {
        match std::fs::remove_file(path) {
            Ok(()) => (),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => (),
            Err(_) => return Err("Could not remove the saved key".into()),
        }
    }
    Ok(())
}

#[cfg(windows)]
pub fn exists() -> bool {
    key_path().is_some_and(|path| path.is_file())
}

#[cfg(target_os = "linux")]
mod linux {
    use std::fs::{self, File, OpenOptions};
    use std::io::{Read, Write};
    use std::os::fd::AsRawFd;
    use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt, PermissionsExt};
    use std::path::{Component, Path, PathBuf};

    const NOFOLLOW: i32 = 0o400000;
    const DIRECTORY: i32 = 0o200000;
    const NONBLOCK: i32 = 0o4000;
    const NAME: &str = "steamgriddb.key";

    unsafe extern "C" {
        fn geteuid() -> u32;
    }

    fn child(dir: &File, name: &std::ffi::OsStr) -> PathBuf {
        PathBuf::from(format!("/proc/self/fd/{}", dir.as_raw_fd())).join(name)
    }

    fn directory(path: &Path, create: bool) -> Result<File, String> {
        if !path.is_absolute() {
            return Err("Ruta de configuración inválida".into());
        }
        let mut dir = File::open("/").map_err(|_| "No se pudo abrir la configuración")?;
        for component in path.components() {
            let name = match component {
                Component::RootDir => continue,
                Component::Normal(name) => name,
                _ => return Err("Ruta de configuración inválida".into()),
            };
            let next = child(&dir, name);
            if create {
                match fs::DirBuilder::new().mode(0o700).create(&next) {
                    Ok(()) => (),
                    Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => (),
                    Err(_) => return Err("No se pudo crear la configuración".into()),
                }
            }
            dir = OpenOptions::new()
                .read(true)
                .custom_flags(NOFOLLOW | DIRECTORY)
                .open(next)
                .map_err(|_| "No se pudo abrir la configuración")?;
        }
        let meta = dir
            .metadata()
            .map_err(|_| "No se pudo inspeccionar la configuración")?;
        if meta.uid() != unsafe { geteuid() } || meta.mode() & 0o077 != 0 {
            return Err("Permisos inseguros en la configuración".into());
        }
        Ok(dir)
    }

    fn path() -> Option<PathBuf> {
        directories::BaseDirs::new().map(|d| d.config_dir().join("cervus"))
    }

    fn open_key(dir: &File) -> Result<Option<File>, String> {
        let file = match OpenOptions::new()
            .read(true)
            .custom_flags(NOFOLLOW | NONBLOCK)
            .open(child(dir, NAME.as_ref()))
        {
            Ok(file) => file,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(_) => return Err("No se pudo abrir la clave".into()),
        };
        let meta = file
            .metadata()
            .map_err(|_| "No se pudo inspeccionar la clave")?;
        if !meta.is_file()
            || meta.uid() != unsafe { geteuid() }
            || meta.mode() & 0o7777 != 0o600
            || meta.nlink() != 1
        {
            return Err("Archivo de clave inseguro".into());
        }
        Ok(Some(file))
    }

    fn read_at(path: &Path) -> Result<Option<String>, String> {
        let dir = directory(path, false)?;
        let Some(file) = open_key(&dir)? else {
            return Ok(None);
        };
        let mut value = String::new();
        file.take(513)
            .read_to_string(&mut value)
            .map_err(|_| "Clave inválida")?;
        if value.len() > 512 {
            return Err("Clave inválida".into());
        }
        let value = value.trim();
        if value.is_empty() || value.len() > 512 || value.contains(['\r', '\n']) {
            return Err("Clave inválida".into());
        }
        Ok(Some(value.to_owned()))
    }

    fn save_at(path: &Path, value: &str) -> Result<(), String> {
        let value = value.trim();
        if value.is_empty() || value.len() > 512 || value.contains(['\r', '\n']) {
            return Err("Clave inválida".into());
        }
        let dir = directory(path, true)?;
        open_key(&dir)?;
        let temporary = child(&dir, format!(".sgdb-{}.tmp", uuid::Uuid::new_v4()).as_ref());
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .custom_flags(NOFOLLOW)
            .open(&temporary)
            .map_err(|_| "No se pudo guardar la clave")?;
        let result = (|| -> std::io::Result<()> {
            file.set_permissions(fs::Permissions::from_mode(0o600))?;
            file.write_all(value.as_bytes())?;
            file.sync_all()?;
            fs::rename(&temporary, child(&dir, NAME.as_ref()))?;
            dir.sync_all()
        })();
        if result.is_err() {
            let _ = fs::remove_file(&temporary);
        }
        result.map_err(|_| "No se pudo guardar la clave".into())
    }

    pub fn save(value: &str) -> Result<(), String> {
        save_at(&path().ok_or("Configuración no disponible")?, value)
    }

    pub fn read() -> Option<String> {
        read_at(&path()?).ok().flatten()
    }
    pub fn exists() -> bool {
        read().is_some()
    }

    pub fn clear() -> Result<(), String> {
        let Some(path) = path() else { return Ok(()) };
        match fs::symlink_metadata(&path) {
            Ok(_) => (),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
            Err(_) => return Err("No se pudo inspeccionar la configuración".into()),
        }
        let dir = directory(&path, false)?;
        if open_key(&dir)?.is_none() {
            return Ok(());
        }
        fs::remove_file(child(&dir, NAME.as_ref()))
            .map_err(|_| "No se pudo borrar la clave".to_string())?;
        dir.sync_all()
            .map_err(|_| "No se pudo confirmar el borrado".into())
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        use std::os::unix::fs::{symlink, PermissionsExt};

        #[test]
        fn guardar_y_leer_con_permisos_restrictivos() {
            let tmp = tempfile::tempdir().unwrap();
            let path = tmp.path().join("cervus");
            save_at(&path, " secreto ").unwrap();
            assert_eq!(read_at(&path).unwrap().as_deref(), Some("secreto"));
            assert_eq!(
                fs::metadata(path.join(NAME)).unwrap().permissions().mode() & 0o777,
                0o600
            );
            save_at(&path, "nueva").unwrap();
            assert_eq!(read_at(&path).unwrap().as_deref(), Some("nueva"));
        }

        #[test]
        fn rechazar_enlaces_y_permisos_inseguros() {
            let tmp = tempfile::tempdir().unwrap();
            let path = tmp.path().join("cervus");
            fs::create_dir(&path).unwrap();
            fs::set_permissions(&path, fs::Permissions::from_mode(0o700)).unwrap();
            let target = tmp.path().join("target");
            fs::write(&target, "original").unwrap();
            symlink(&target, path.join(NAME)).unwrap();
            assert!(save_at(&path, "clave").is_err());
            assert!(read_at(&path).is_err());
            assert_eq!(fs::read_to_string(&target).unwrap(), "original");
            fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
            assert!(save_at(&path, "clave").is_err());
        }

        #[test]
        fn rechazar_clave_corrupta_y_directorio_enlazado() {
            let tmp = tempfile::tempdir().unwrap();
            let path = tmp.path().join("cervus");
            save_at(&path, "válida").unwrap();
            fs::write(path.join(NAME), format!("x{}", " ".repeat(512))).unwrap();
            assert!(read_at(&path).is_err());
            let linked = tmp.path().join("enlace");
            symlink(&path, &linked).unwrap();
            assert!(save_at(&linked, "nueva").is_err());
            assert!(read_at(&linked).is_err());
        }
    }
}

#[cfg(target_os = "linux")]
pub use linux::{clear, exists, read, save};

#[cfg(not(any(windows, target_os = "linux")))]
pub fn save(_: &str) -> Result<(), String> {
    Err("Saving a SteamGridDB key is supported on Windows only".into())
}

#[cfg(not(any(windows, target_os = "linux")))]
pub fn clear() -> Result<(), String> {
    Err("Removing a SteamGridDB key is supported on Windows only".into())
}

#[cfg(not(any(windows, target_os = "linux")))]
pub fn exists() -> bool {
    false
}
