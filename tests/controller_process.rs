#![cfg(unix)]

use cervus_launcher::application::config::AppConfig;
use cervus_launcher::application::controller::AppController;
use cervus_launcher::application::ports::{GameLauncher, LibraryStore, RunningProcess};
use cervus_launcher::domain::game::Game;
use cervus_launcher::domain::ids::{GameId, LibraryId};
use cervus_launcher::domain::library::Library;
use cervus_launcher::infra::errors::InfraError;
use cervus_launcher::infra::library_store::MemoryLibraryStore;
use std::path::PathBuf;
use std::process::{Child, Command, ExitStatus};
use std::sync::Arc;
use std::time::Duration;

struct TestLauncher;
struct TestProcess(Child);

impl GameLauncher for TestLauncher {
    fn launch(&self, game: &Game) -> Result<Box<dyn RunningProcess>, InfraError> {
        let shell = PathBuf::from(std::path::MAIN_SEPARATOR.to_string())
            .join("bin")
            .join("sh");
        let child = Command::new(shell)
            .args(&game.args)
            .spawn()
            .map_err(|error| InfraError::ProcessSpawn {
                program: game.executable.display().to_string(),
                message: error.to_string(),
            })?;
        Ok(Box::new(TestProcess(child)))
    }
}

impl RunningProcess for TestProcess {
    fn try_wait(&mut self) -> Result<Option<ExitStatus>, InfraError> {
        self.0
            .try_wait()
            .map_err(|error| InfraError::LaunchFailed(error.to_string()))
    }
    fn stop(&mut self) -> Result<(), InfraError> {
        self.0
            .kill()
            .and_then(|()| self.0.wait().map(|_| ()))
            .map_err(|error| InfraError::LaunchFailed(error.to_string()))
    }
}

fn controller(script: &str) -> (AppController, GameId) {
    let id = GameId::new("process-game").unwrap();
    let mut library = Library::new(LibraryId::default_library(), "Test");
    let shell = PathBuf::from(std::path::MAIN_SEPARATOR.to_string())
        .join("bin")
        .join("sh");
    let mut game = Game::new(id, "Process test", shell).unwrap();
    game.args = vec!["-c".into(), script.into()];
    library.add(game).unwrap();
    let store: Arc<dyn LibraryStore> =
        Arc::new(MemoryLibraryStore::new(Some(library), AppConfig::new()));
    let launcher: Arc<dyn GameLauncher> = Arc::new(TestLauncher);
    let mut controller =
        AppController::with_checkpoint_interval(store, launcher, Duration::from_millis(20));
    controller.load();
    (controller, id)
}

#[test]
fn launch_is_unique_and_stop_handles_real_child() {
    let (mut controller, id) = controller("sleep 5");
    controller.launch(&id).unwrap();
    assert!(controller.launch(&id).is_err());
    controller.stop(&id).unwrap();
    assert!(controller.snapshot().running.is_empty());
}

#[test]
fn natural_exit_accounts_monotonic_runtime() {
    let (mut controller, id) = controller("sleep 1");
    controller.launch(&id).unwrap();
    let deadline = std::time::Instant::now() + Duration::from_secs(10);
    while !controller.snapshot().running.is_empty() && std::time::Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(50));
        controller.tick();
    }
    assert!(controller.snapshot().running.is_empty());
    assert!(
        controller
            .snapshot()
            .library
            .unwrap()
            .find(&id)
            .unwrap()
            .playtime_secs
            >= 1
    );
}

#[test]
fn missing_executable_is_reported_in_snapshot() {
    let id = GameId::new("missing-game").unwrap();
    let mut library = Library::new(LibraryId::default_library(), "Test");
    library
        .add(Game::new(id, "Missing", PathBuf::from("no-such-game.exe")).unwrap())
        .unwrap();
    let store: Arc<dyn LibraryStore> =
        Arc::new(MemoryLibraryStore::new(Some(library), AppConfig::new()));
    let launcher: Arc<dyn GameLauncher> = Arc::new(TestLauncher);
    let mut controller = AppController::new(store, launcher);
    controller.load();
    assert_eq!(controller.snapshot().missing_executables, vec![id]);
    assert!(controller.launch(&id).is_err());
}
