#![cfg(windows)]

use cervus_launcher::application::config::AppConfig;
use cervus_launcher::application::controller::AppController;
use cervus_launcher::application::ports::LibraryStore;
use cervus_launcher::domain::game::Game;
use cervus_launcher::domain::ids::{GameId, LibraryId};
use cervus_launcher::domain::library::Library;
use cervus_launcher::infra::library_store::MemoryLibraryStore;
use cervus_launcher::infra::process_launcher::WindowsProcessLauncher;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

fn controller(args: &[&str]) -> (AppController, GameId) {
    let system_root = std::env::var_os("SystemRoot").expect("SystemRoot is set on Windows");
    let executable = PathBuf::from(system_root).join("System32").join("cmd.exe");
    let id = GameId::new("windows-timeout").expect("valid test id");
    let mut game = Game::new(id, "Windows timeout", executable).expect("valid test game");
    game.args = args.iter().map(|value| (*value).to_owned()).collect();
    let mut library = Library::new(LibraryId::default_library(), "Process tests");
    library.add(game).expect("game added");
    let store: Arc<dyn LibraryStore> =
        Arc::new(MemoryLibraryStore::new(Some(library), AppConfig::new()));
    let launcher = Arc::new(WindowsProcessLauncher);
    let mut controller =
        AppController::with_checkpoint_interval(store, launcher, Duration::from_millis(10));
    controller.load();
    (controller, id)
}

#[test]
fn windows_process_can_be_stopped_by_owned_child_pid() {
    let (mut controller, id) =
        controller(&["/D", "/V:OFF", "/C", "timeout", "/T", "5", "/NOBREAK"]);
    controller.launch(&id).expect("launch cmd timeout");
    assert!(controller.launch(&id).is_err());
    controller.stop(&id).expect("taskkill owned process tree");
}

#[test]
fn windows_process_natural_exit_is_observed() {
    let (mut controller, id) =
        controller(&["/D", "/V:OFF", "/C", "timeout", "/T", "1", "/NOBREAK"]);
    controller.launch(&id).expect("launch cmd timeout");
    std::thread::sleep(Duration::from_millis(1400));
    controller.tick();
    assert!(controller.snapshot().running.is_empty());
}
