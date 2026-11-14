use crate::infra::errors::InfraError;
use std::path::PathBuf;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppDirs {
    pub config_dir: PathBuf,
    pub data_dir: PathBuf,
    pub cache_dir: PathBuf,
    pub logs_dir: PathBuf,
}

impl AppDirs {
    pub fn resolve() -> Result<Self, InfraError> {
        let executable = std::env::current_exe().map_err(|error| InfraError::Io {
            path: PathBuf::from("current executable"),
            message: error.to_string(),
        })?;
        Self::from_executable(&executable)
    }

    pub fn from_executable(executable: &std::path::Path) -> Result<Self, InfraError> {
        let executable_dir = executable
            .parent()
            .ok_or_else(|| InfraError::InvalidPath(executable.to_path_buf()))?;
        if executable_dir.join("portable.txt").is_file() {
            let root = executable_dir.join("data");
            let dirs = Self::from_data_dir(root);
            dirs.ensure_writable()?;
            return Ok(dirs);
        }
        let dirs = directories::BaseDirs::new().ok_or(InfraError::MissingEnvVar("APPDATA"))?;
        let root = dirs.config_dir().join("Cervus");
        let dirs = Self::from_data_dir(root);
        dirs.ensure_writable()?;
        Ok(dirs)
    }

    pub fn from_data_dir(root: PathBuf) -> Self {
        Self {
            config_dir: root.clone(),
            cache_dir: root.join("cache"),
            logs_dir: root.join("logs"),
            data_dir: root,
        }
    }

    pub fn for_root(root: PathBuf) -> Self {
        Self::from_data_dir(root)
    }

    pub fn ensure_writable(&self) -> Result<(), InfraError> {
        std::fs::create_dir_all(&self.data_dir).map_err(|error| InfraError::Io {
            path: self.data_dir.clone(),
            message: error.to_string(),
        })?;
        let probe = self
            .data_dir
            .join(format!(".cervus-write-{}.tmp", uuid::Uuid::new_v4()));
        let file = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&probe)
            .map_err(|error| InfraError::Io {
                path: probe.clone(),
                message: error.to_string(),
            })?;
        drop(file);
        std::fs::remove_file(&probe).map_err(|error| InfraError::Io {
            path: probe,
            message: format!("No se pudo retirar la prueba de escritura: {error}"),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn portable_data_is_sibling_of_executable_not_working_directory() {
        let root = tempfile::tempdir().unwrap();
        let bin = root.path().join("bin");
        let cwd = root.path().join("cwd");
        std::fs::create_dir_all(&bin).unwrap();
        std::fs::create_dir_all(&cwd).unwrap();
        std::fs::write(bin.join("portable.txt"), "").unwrap();
        let dirs = AppDirs::from_executable(&bin.join("cervus.exe")).unwrap();
        assert_eq!(dirs.data_dir, bin.join("data"));
        assert_ne!(dirs.data_dir, cwd.join("data"));
    }
}
