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

#[cfg(not(windows))]
pub fn save(_: &str) -> Result<(), String> {
    Err("Saving a SteamGridDB key is supported on Windows only".into())
}

#[cfg(not(windows))]
pub fn clear() -> Result<(), String> {
    Err("Removing a SteamGridDB key is supported on Windows only".into())
}

#[cfg(not(windows))]
pub fn exists() -> bool {
    false
}
