use cervus_launcher::application::config::AppConfig;
use cervus_launcher::application::controller::AppController;
use cervus_launcher::application::ports::{GameLauncher, LibraryStore, RunningProcess};
use cervus_launcher::domain::game::Game;
use cervus_launcher::domain::ids::{GameId, LibraryId};
use cervus_launcher::domain::library::Library;
use cervus_launcher::infra::errors::InfraError;
use cervus_launcher::infra::library_store::MemoryLibraryStore;
use std::path::PathBuf;
use std::process::ExitStatus;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

struct TestProcess(Arc<AtomicBool>);
impl RunningProcess for TestProcess {
    fn try_wait(&mut self) -> Result<Option<ExitStatus>, InfraError> {
        Ok(None)
    }
    fn stop(&mut self) -> Result<(), InfraError> {
        self.0.store(true, Ordering::SeqCst);
        Ok(())
    }
}
struct TestLauncher(Arc<AtomicBool>);
impl GameLauncher for TestLauncher {
    fn launch(&self, _game: &Game) -> Result<Box<dyn RunningProcess>, InfraError> {
        Ok(Box::new(TestProcess(self.0.clone())))
    }
}

struct FaultStore {
    memory: MemoryLibraryStore,
    fail_library_load: AtomicBool,
    fail_config_load: AtomicBool,
    fail_library_save_once: AtomicBool,
    library_saves: AtomicUsize,
    config_saves: AtomicUsize,
    persisted: Mutex<Option<Library>>,
}
impl FaultStore {
    fn new(
        library: Option<Library>,
        fail_library_load: bool,
        fail_config_load: bool,
        fail_save_once: bool,
    ) -> Self {
        Self {
            memory: MemoryLibraryStore::new(library, AppConfig::new()),
            fail_library_load: AtomicBool::new(fail_library_load),
            fail_config_load: AtomicBool::new(fail_config_load),
            fail_library_save_once: AtomicBool::new(fail_save_once),
            library_saves: AtomicUsize::new(0),
            config_saves: AtomicUsize::new(0),
            persisted: Mutex::new(None),
        }
    }
}
impl LibraryStore for FaultStore {
    fn load_library(&self) -> Result<Library, InfraError> {
        if self.fail_library_load.load(Ordering::SeqCst) {
            Err(InfraError::Unsupported(
                "injected library load failure".into(),
            ))
        } else {
            self.memory.load_library()
        }
    }
    fn save_library(&self, library: &Library) -> Result<(), InfraError> {
        self.library_saves.fetch_add(1, Ordering::SeqCst);
        if self.fail_library_save_once.swap(false, Ordering::SeqCst) {
            return Err(InfraError::Unsupported(
                "injected library save failure".into(),
            ));
        }
        *self
            .persisted
            .lock()
            .map_err(|_| InfraError::Unsupported("persisted lock poisoned".into()))? =
            Some(library.clone());
        self.memory.save_library(library)
    }
    fn load_config(&self) -> Result<AppConfig, InfraError> {
        if self.fail_config_load.load(Ordering::SeqCst) {
            Err(InfraError::Unsupported(
                "injected config load failure".into(),
            ))
        } else {
            self.memory.load_config()
        }
    }
    fn save_config(&self, config: &AppConfig) -> Result<(), InfraError> {
        self.config_saves.fetch_add(1, Ordering::SeqCst);
        self.memory.save_config(config)
    }
}

fn sample_library() -> (Library, GameId) {
    let id = GameId::new("controller-game").unwrap();
    let mut library = Library::new(LibraryId::default_library(), "Tests");
    library
        .add(
            Game::new(
                id,
                "Game",
                std::env::current_exe().unwrap_or_else(|_| PathBuf::from("missing.exe")),
            )
            .unwrap(),
        )
        .unwrap();
    (library, id)
}
fn setup(
    fail_library_load: bool,
    fail_config_load: bool,
    fail_save_once: bool,
    interval: Duration,
) -> (AppController, GameId, Arc<FaultStore>, Arc<AtomicBool>) {
    let (library, id) = sample_library();
    let store = Arc::new(FaultStore::new(
        Some(library),
        fail_library_load,
        fail_config_load,
        fail_save_once,
    ));
    let stopped = Arc::new(AtomicBool::new(false));
    let launcher: Arc<dyn GameLauncher> = Arc::new(TestLauncher(stopped.clone()));
    let store_port: Arc<dyn LibraryStore> = store.clone();
    let mut controller = AppController::with_checkpoint_interval(store_port, launcher, interval);
    controller.load();
    (controller, id, store, stopped)
}

#[test]
fn failed_library_load_blocks_mutation_launch_and_save() {
    let (mut controller, id, store, _) = setup(true, false, false, Duration::from_secs(60));
    let new_id = GameId::new("other-game").unwrap();
    let new_game = Game::new(new_id, "Other", std::env::current_exe().unwrap()).unwrap();
    assert!(controller.add(new_game).is_err());
    let existing = Game::new(id, "Edited", std::env::current_exe().unwrap()).unwrap();
    assert!(controller.edit(existing).is_err());
    assert!(controller.remove(&id).is_err());
    assert!(controller.toggle_favorite(&id).is_err());
    assert!(controller.launch(&id).is_err());
    assert_eq!(store.library_saves.load(Ordering::SeqCst), 0);
}

#[test]
fn reset_statistics_clears_and_persists_both_fields() {
    let (mut controller, id, store, _) = setup(false, false, false, Duration::from_secs(60));
    let mut game = controller
        .snapshot()
        .library
        .unwrap()
        .find(&id)
        .unwrap()
        .clone();
    game.last_played = Some(123);
    game.playtime_secs = 456;
    controller.edit(game).unwrap();
    controller.reset_statistics(&id).unwrap();
    let persisted = store.persisted.lock().unwrap().clone().unwrap();
    let game = persisted.find(&id).unwrap();
    assert_eq!(game.last_played, None);
    assert_eq!(game.playtime_secs, 0);
}

#[test]
fn reset_statistics_rejects_active_or_missing_games() {
    let (mut controller, id, _, _) = setup(false, false, false, Duration::from_secs(60));
    controller.launch(&id).unwrap();
    assert!(controller
        .reset_statistics(&id)
        .unwrap_err()
        .contains("Detén"));
    controller.stop(&id).unwrap();
    let missing = GameId::new("missing-game").unwrap();
    assert_eq!(
        controller.reset_statistics(&missing).unwrap_err(),
        "Juego no encontrado"
    );
}

#[test]
fn failed_statistics_reset_save_is_retried_by_checkpoint() {
    let (mut controller, id, store, _) = setup(false, false, true, Duration::from_secs(60));
    assert!(controller.reset_statistics(&id).is_err());
    assert!(controller.has_pending_writes());
    controller.checkpoint();
    let persisted = store.persisted.lock().unwrap().clone().unwrap();
    let game = persisted.find(&id).unwrap();
    assert_eq!(game.last_played, None);
    assert_eq!(game.playtime_secs, 0);
    assert!(!controller.has_pending_writes());
}

#[test]
fn retry_load_after_failed_save_preserves_unsaved_mutation() {
    let (mut controller, _, store, _) = setup(false, false, true, Duration::from_secs(60));
    let new_id = GameId::new("pending-game").unwrap();
    let game = Game::new(new_id, "Pending", PathBuf::from("pending-game.exe")).unwrap();
    assert!(controller.add(game).is_err());
    controller.retry_load();
    let snapshot = controller.snapshot();
    assert!(snapshot
        .status
        .as_deref()
        .unwrap_or_default()
        .contains("Guarda"));
    assert!(snapshot.library.unwrap().find(&new_id).is_some());
    controller.checkpoint();
    assert!(store
        .persisted
        .lock()
        .unwrap()
        .as_ref()
        .unwrap()
        .find(&new_id)
        .is_some());
}

#[test]
fn reload_is_refused_while_a_session_is_active() {
    let (mut controller, id, _, _) = setup(false, false, false, Duration::from_secs(60));
    controller.launch(&id).unwrap();
    controller.load();
    let snapshot = controller.snapshot();
    assert_eq!(snapshot.running, vec![id]);
    assert!(snapshot
        .status
        .as_deref()
        .unwrap_or_default()
        .contains("Detén"));
    assert!(snapshot.library.unwrap().find(&id).is_some());
}

#[test]
fn healthy_retry_after_load_failure_restores_library() {
    let (mut controller, id, store, _) = setup(true, false, false, Duration::from_secs(60));
    store.fail_library_load.store(false, Ordering::SeqCst);
    controller.retry_load();
    let snapshot = controller.snapshot();
    assert!(snapshot.library_error.is_none());
    assert!(snapshot.library.unwrap().find(&id).is_some());
}

#[test]
fn failed_config_load_blocks_selection_without_overwriting_config() {
    let (mut controller, _, store, _) = setup(false, true, false, Duration::from_secs(60));
    assert!(controller.select(Some("selected".into())).is_err());
    controller.checkpoint();
    assert_eq!(store.config_saves.load(Ordering::SeqCst), 0);
    assert!(controller.snapshot().config_error.is_some());
}

#[test]
fn failed_checkpoint_retry_does_not_double_count_elapsed_time() {
    let (mut controller, id, store, _) = setup(false, false, false, Duration::from_millis(10));
    controller.launch(&id).unwrap();
    store.fail_library_save_once.store(true, Ordering::SeqCst);
    std::thread::sleep(Duration::from_millis(1050));
    controller.tick();
    let failed_time = controller
        .snapshot()
        .library
        .unwrap()
        .find(&id)
        .unwrap()
        .playtime_secs;
    controller.checkpoint();
    let persisted = store
        .persisted
        .lock()
        .unwrap()
        .as_ref()
        .unwrap()
        .find(&id)
        .unwrap()
        .playtime_secs;
    assert_eq!(persisted, failed_time);
}

#[test]
fn periodic_checkpoint_persists_running_game_time() {
    let (mut controller, id, store, _) = setup(false, false, false, Duration::from_millis(10));
    controller.launch(&id).unwrap();
    std::thread::sleep(Duration::from_millis(1050));
    controller.tick();
    assert!(
        store
            .persisted
            .lock()
            .unwrap()
            .as_ref()
            .unwrap()
            .find(&id)
            .unwrap()
            .playtime_secs
            >= 1
    );
}

#[test]
fn shutdown_checkpoints_without_stopping_live_game() {
    let (mut controller, id, store, stopped) = setup(false, false, false, Duration::from_secs(60));
    controller.launch(&id).unwrap();
    std::thread::sleep(Duration::from_millis(1050));
    controller.shutdown();
    assert!(!stopped.load(Ordering::SeqCst));
    assert!(
        store
            .persisted
            .lock()
            .unwrap()
            .as_ref()
            .unwrap()
            .find(&id)
            .unwrap()
            .playtime_secs
            >= 1
    );
    controller.stop(&id).unwrap();
    assert!(stopped.load(Ordering::SeqCst));
}
