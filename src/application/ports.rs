use crate::application::config::AppConfig;
use crate::domain::game::Game;
use crate::domain::library::Library;
use crate::infra::errors::InfraError;
use std::path::{Path, PathBuf};
use std::process::ExitStatus;
use std::time::Duration;

pub trait LibraryStore: Send + Sync {
    fn load_library(&self) -> Result<Library, InfraError>;
    fn save_library(&self, library: &Library) -> Result<(), InfraError>;
    fn load_config(&self) -> Result<AppConfig, InfraError>;
    fn save_config(&self, config: &AppConfig) -> Result<(), InfraError>;
    fn import_cover(&self, _game_id: &str, source: &Path) -> Result<PathBuf, InfraError> {
        Err(InfraError::Unsupported(format!(
            "La importación de portadas no está disponible para {}",
            source.display()
        )))
    }
}

pub trait RunningProcess: Send {
    fn try_wait(&mut self) -> Result<Option<ExitStatus>, InfraError>;
    fn stop(&mut self) -> Result<(), InfraError>;
    fn tracking_lost(&self) -> Option<String> {
        None
    }
    fn is_started(&self) -> bool {
        true
    }
    fn tracked_elapsed(&self) -> Option<Duration> {
        None
    }
    fn launch_warning(&self) -> Option<String> {
        None
    }
}

pub trait GameLauncher: Send + Sync {
    fn launch(&self, game: &Game) -> Result<Box<dyn RunningProcess>, InfraError>;
}
