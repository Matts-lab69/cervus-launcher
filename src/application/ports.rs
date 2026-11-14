use crate::application::config::AppConfig;
use crate::domain::game::Game;
use crate::domain::library::Library;
use crate::infra::errors::InfraError;
use std::path::{Path, PathBuf};
use std::process::ExitStatus;
use std::sync::{atomic::AtomicBool, Arc};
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
    fn launch_with_cancel(
        &self,
        game: &Game,
        cancelled: Arc<AtomicBool>,
    ) -> Result<Box<dyn RunningProcess>, InfraError> {
        if cancelled.load(std::sync::atomic::Ordering::Acquire) {
            return Err(InfraError::Unsupported("Inicio cancelado".into()));
        }
        self.launch(game)
    }
}

#[cfg(test)]
mod cancellation_tests {
    use super::*;
    use crate::domain::ids::GameId;
    use std::sync::atomic::{AtomicUsize, Ordering};

    struct FakeLauncher(AtomicUsize);

    impl GameLauncher for FakeLauncher {
        fn launch(&self, _: &Game) -> Result<Box<dyn RunningProcess>, InfraError> {
            self.0.fetch_add(1, Ordering::SeqCst);
            Err(InfraError::Unsupported("fake".into()))
        }
    }

    #[test]
    fn cancellation_immediately_before_launch_skips_fake_launcher() {
        let launcher = FakeLauncher(AtomicUsize::new(0));
        let game = Game::new(GameId::random(), "Example", "example.exe".into()).unwrap();
        let cancelled = Arc::new(AtomicBool::new(true));
        assert!(launcher.launch_with_cancel(&game, cancelled).is_err());
        assert_eq!(launcher.0.load(Ordering::SeqCst), 0);
    }
}
