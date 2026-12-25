use cervus_launcher::application::config::AppConfig;
use cervus_launcher::application::controller::AppController;
use cervus_launcher::application::ports::LibraryStore;
use cervus_launcher::application::ports::{GameLauncher, RunningProcess};
use cervus_launcher::application::scanner::scan_library_folder;
use cervus_launcher::domain::game::Game;
use cervus_launcher::infra::errors::InfraError;
use cervus_launcher::infra::library_store::MemoryLibraryStore;
use cervus_launcher::ui::controller_worker::{ControllerCommand as Command, TaskResult};
use cervus_launcher::ui::engine::UiEngine;
use cervus_launcher::ui::game_form::GameForm;
use std::path::Path;
use std::process::ExitStatus;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{mpsc, Arc};
use std::sync::{Condvar, Mutex};
use std::time::Duration;

static LAUNCHES: AtomicUsize = AtomicUsize::new(0);
static STOPS: AtomicUsize = AtomicUsize::new(0);
struct FakeLauncher;
struct FakeProcess;
impl GameLauncher for FakeLauncher {
    fn launch(&self, _: &Game) -> Result<Box<dyn RunningProcess>, InfraError> {
        LAUNCHES.fetch_add(1, Ordering::SeqCst);
        Ok(Box::new(FakeProcess))
    }
}
impl RunningProcess for FakeProcess {
    fn try_wait(&mut self) -> Result<Option<ExitStatus>, InfraError> {
        Ok(None)
    }
    fn stop(&mut self) -> Result<(), InfraError> {
        STOPS.fetch_add(1, Ordering::SeqCst);
        Ok(())
    }
}

fn engine(root: &Path) -> (UiEngine, Arc<MemoryLibraryStore>) {
    let store = Arc::new(MemoryLibraryStore::new(None, AppConfig::new()));
    let port: Arc<dyn LibraryStore> = store.clone();
    let mut controller = AppController::new(port.clone(), Arc::new(FakeLauncher));
    controller.load();
    let (sender, _receiver) = mpsc::channel();
    (
        UiEngine::new(controller, port, root.to_path_buf(), sender),
        store,
    )
}

#[test]
fn launch_stop_retry_and_preferences_are_routed_through_engine() {
    let temp = tempfile::tempdir().unwrap();
    LAUNCHES.store(0, Ordering::SeqCst);
    STOPS.store(0, Ordering::SeqCst);
    let (mut app, store) = engine(temp.path());
    app.handle(Command::FormChanged(form(temp.path())));
    app.handle(Command::SubmitForm);
    let game = store.load_library().unwrap().games.remove(0);
    let id = game.id.to_string();
    app.handle(Command::Launch(id.clone()));
    assert_eq!(LAUNCHES.load(Ordering::SeqCst), 1);
    app.handle(Command::Stop(id.clone()));
    assert_eq!(STOPS.load(Ordering::SeqCst), 1);
    app.handle(Command::UpdatePreferences {
        section: 2,
        sort: 3,
        list_view: true,
        theme: 2,
    });
    app.handle(Command::RetryLoad);
    let config = store.load_config().unwrap();
    assert_eq!(config.section, 2);
    assert_eq!(
        config.sort,
        cervus_launcher::application::config::SortMode::Name
    );
    assert_eq!(
        config.theme,
        cervus_launcher::application::config::Theme::Dark
    );
    assert!(app.controller.snapshot().running.is_empty());
}

struct PendingSteamLauncher(Arc<(Mutex<(bool, bool)>, Condvar)>);
impl GameLauncher for PendingSteamLauncher {
    fn launch(&self, _: &Game) -> Result<Box<dyn RunningProcess>, InfraError> {
        unreachable!("Steam launch uses launch_with_cancel")
    }

    fn launch_with_cancel(
        &self,
        _: &Game,
        _: Arc<std::sync::atomic::AtomicBool>,
    ) -> Result<Box<dyn RunningProcess>, InfraError> {
        let (state, changed) = &*self.0;
        let mut state = state.lock().unwrap();
        state.0 = true;
        changed.notify_all();
        while !state.1 {
            state = changed.wait(state).unwrap();
        }
        Ok(Box::new(FakeProcess))
    }
}

#[test]
fn statistics_reset_is_rejected_while_steam_launch_is_pending() {
    let temp = tempfile::tempdir().unwrap();
    let store = Arc::new(MemoryLibraryStore::new(None, AppConfig::new()));
    let port: Arc<dyn LibraryStore> = store.clone();
    let gate = Arc::new((Mutex::new((false, false)), Condvar::new()));
    let launcher: Arc<dyn GameLauncher> = Arc::new(PendingSteamLauncher(gate.clone()));
    let mut controller = AppController::new(port.clone(), launcher);
    controller.load();
    let (sender, _receiver) = mpsc::channel();
    let mut app = UiEngine::new(controller, port, temp.path().to_path_buf(), sender);

    let id = cervus_launcher::domain::ids::GameId::new("pending-steam-game").unwrap();
    let mut game = Game::new(id, "Pending Steam", std::env::current_exe().unwrap()).unwrap();
    game.open_steam_before_launch = true;
    game.last_played = Some(123);
    game.playtime_secs = 456;
    app.controller.add(game).unwrap();
    app.handle(Command::Launch(id.to_string()));

    let (state, changed) = &*gate;
    let mut state = state.lock().unwrap();
    while !state.0 {
        let (next, timeout) = changed.wait_timeout(state, Duration::from_secs(5)).unwrap();
        state = next;
        assert!(!timeout.timed_out(), "Steam launch worker entered");
    }
    drop(state);

    app.handle(Command::ResetStatistics(id.to_string()));
    assert!(app.controller.snapshot().status.unwrap().contains("inicio"));
    let persisted = store.load_library().unwrap();
    let unchanged = persisted.find(&id).unwrap();
    assert_eq!(unchanged.last_played, Some(123));
    assert_eq!(unchanged.playtime_secs, 456);

    let (state, changed) = &*gate;
    state.lock().unwrap().1 = true;
    changed.notify_all();
}

fn form(root: &Path) -> GameForm {
    let path = root.join("Juego Ñ.exe");
    std::fs::write(&path, b"fixture").unwrap();
    GameForm {
        name: "Juego Ñ".into(),
        executable: path.to_string_lossy().into_owned(),
        install_dir: root.to_string_lossy().into_owned(),
        args: "--name \"two words\"".into(),
        ..GameForm::default()
    }
}

#[test]
fn add_edit_validate_and_remove_use_one_controller_and_store() {
    let temp = tempfile::tempdir().unwrap();
    let (mut app, store) = engine(temp.path());
    app.handle(Command::BeginAdd);
    assert!(!app.workflow.form_valid);
    app.handle(Command::FormChanged(form(temp.path())));
    assert!(app.workflow.form_valid);
    app.handle(Command::SubmitForm);
    let saved = store.load_library().unwrap();
    assert_eq!(saved.games.len(), 1);
    assert_eq!(saved.games[0].args, ["--name", "two words"]);
    let id = saved.games[0].id;
    assert!(app.workflow.dialog.is_empty());
    app.handle(Command::ToggleFavorite(id.to_string()));
    app.handle(Command::BeginEdit(id.to_string()));
    let mut changed = form(temp.path());
    changed.name = "Nombre cambiado".into();
    app.handle(Command::FormChanged(changed));
    app.handle(Command::SubmitForm);
    let saved = store.load_library().unwrap();
    assert_eq!(saved.games.len(), 1);
    assert_eq!(saved.games[0].id, id);
    assert_eq!(saved.games[0].name, "Nombre cambiado");
    assert!(saved.games[0].favorite);
    app.handle(Command::Remove(id.to_string()));
    assert!(store.load_library().unwrap().games.is_empty());
    assert!(temp.path().join("Juego Ñ.exe").exists());
}

#[test]
fn bulk_import_reports_duplicates_and_missing_executables() {
    let temp = tempfile::tempdir().unwrap();
    let game_dir = temp.path().join("Adventure");
    std::fs::create_dir(&game_dir).unwrap();
    std::fs::create_dir(temp.path().join("Empty")).unwrap();
    std::fs::write(game_dir.join("Adventure.exe"), b"fixture").unwrap();
    let (mut app, store) = engine(temp.path());
    let rows = scan_library_folder(temp.path()).unwrap();
    app.handle(Command::TaskCompleted(
        app.workflow.generation,
        TaskResult::Library(Ok(rows.clone())),
    ));
    app.handle(Command::ConfirmImport);
    assert_eq!(store.load_library().unwrap().games.len(), 1);
    assert!(app.workflow.import_summary.contains("1 añadidos"));
    assert!(app.workflow.import_summary.contains("1 sin ejecutable"));
    app.handle(Command::TaskCompleted(
        app.workflow.generation,
        TaskResult::Library(Ok(rows)),
    ));
    app.handle(Command::ConfirmImport);
    assert_eq!(store.load_library().unwrap().games.len(), 1);
    assert!(app.workflow.import_summary.contains("1 duplicados"));
}

struct IsolatedLauncher;
struct IsolatedProcess;

impl GameLauncher for IsolatedLauncher {
    fn launch(&self, _: &Game) -> Result<Box<dyn RunningProcess>, InfraError> {
        Ok(Box::new(IsolatedProcess))
    }
}

impl RunningProcess for IsolatedProcess {
    fn try_wait(&mut self) -> Result<Option<ExitStatus>, InfraError> {
        Ok(None)
    }
    fn stop(&mut self) -> Result<(), InfraError> {
        Ok(())
    }
}

#[test]
fn failed_running_game_removal_clears_confirmation_without_removing_game() {
    let temp = tempfile::tempdir().unwrap();
    let store = Arc::new(MemoryLibraryStore::new(None, AppConfig::new()));
    let port: Arc<dyn LibraryStore> = store.clone();
    let mut controller = AppController::new(port.clone(), Arc::new(IsolatedLauncher));
    controller.load();
    let (sender, _receiver) = mpsc::channel();
    let mut app = UiEngine::new(controller, port, temp.path().to_path_buf(), sender);
    app.handle(Command::FormChanged(form(temp.path())));
    app.handle(Command::SubmitForm);
    let game = store.load_library().unwrap().games.remove(0);
    let id = game.id.to_string();
    app.handle(Command::Launch(id.clone()));
    app.workflow.dialog = "remove".into();
    app.handle(Command::Remove(id));
    assert!(app.workflow.dialog.is_empty());
    assert_eq!(store.load_library().unwrap().games.len(), 1);
}

#[test]
fn manual_artwork_opening_routes_dialog_and_cancel_closes_workflow() {
    let temp = tempfile::tempdir().unwrap();
    let (mut app, store) = engine(temp.path());
    app.handle(Command::FormChanged(form(temp.path())));
    app.handle(Command::SubmitForm);
    let id = store.load_library().unwrap().games[0].id.to_string();
    app.handle(Command::Select(Some(id.clone())));
    app.handle(Command::ShowDialog("artwork".into()));
    assert_eq!(app.workflow.dialog, "artwork");
    app.handle(Command::CancelWorkflow);
    assert!(app.workflow.dialog.is_empty());
}

#[test]
fn manual_artwork_application_requires_selected_game_and_cached_image() {
    let temp = tempfile::tempdir().unwrap();
    let (mut app, store) = engine(temp.path());
    app.handle(Command::FormChanged(form(temp.path())));
    app.handle(Command::SubmitForm);
    let id = store.load_library().unwrap().games[0].id.to_string();
    app.handle(Command::Select(Some(id.clone())));
    let cache = temp.path().join("cache/artwork-manual");
    std::fs::create_dir_all(&cache).unwrap();
    let image = cache.join("cover.png");
    std::fs::write(&image, b"\x89PNG\r\n\x1a\nfixture").unwrap();
    // The engine stores the validated canonical path; Windows may expand
    // a short temporary-directory name into a full extended path.
    let expected_cover = image.canonicalize().unwrap();

    app.handle(Command::ApplyManualArtwork {
        game_id: id.clone(),
        path: image.clone(),
    });
    assert_eq!(
        store.load_library().unwrap().games[0].cover.as_deref(),
        Some(expected_cover.as_path())
    );

    let outside = temp.path().join("outside.png");
    std::fs::write(&outside, b"\x89PNG\r\n\x1a\nfixture").unwrap();
    app.handle(Command::ApplyManualArtwork {
        game_id: id,
        path: outside,
    });
    assert!(app
        .controller
        .snapshot()
        .status
        .unwrap()
        .contains("cache de portadas"));
    assert_eq!(
        store.load_library().unwrap().games[0].cover.as_deref(),
        Some(expected_cover.as_path()),
        "rejecting an out-of-cache image must preserve the valid cover"
    );
}

#[test]
fn cancelled_library_picker_clears_import_state_but_other_picker_preserves_draft() {
    let temp = tempfile::tempdir().unwrap();
    let (mut app, _) = engine(temp.path());
    app.workflow.dialog = "folder-import".into();
    app.workflow.import_summary = "stale summary".into();
    app.workflow
        .imports
        .push(cervus_launcher::ui::workflows::ImportEntry {
            id: "test".into(),
            name: "Test".into(),
            detail: String::new(),
            selected: true,
            enabled: true,
            warning: String::new(),
            install_dir: temp.path().to_path_buf(),
            executable: None,
            origin: cervus_launcher::ui::workflows::ImportOrigin::Folder,
        });
    app.handle(Command::TaskCompleted(
        app.workflow.generation,
        TaskResult::Picked(
            cervus_launcher::ui::dialogs::DialogPurpose::LibraryFolder,
            String::new(),
            Ok(None),
        ),
    ));
    assert!(app.workflow.dialog.is_empty());
    assert!(app.workflow.import_summary.is_empty());
    assert!(app.workflow.imports.is_empty());

    app.workflow.dialog = "edit".into();
    app.workflow.draft.name = "Draft remains".into();
    app.handle(Command::TaskCompleted(
        app.workflow.generation,
        TaskResult::Picked(
            cervus_launcher::ui::dialogs::DialogPurpose::Executable,
            String::new(),
            Ok(None),
        ),
    ));
    assert_eq!(app.workflow.dialog, "edit");
    assert_eq!(app.workflow.draft.name, "Draft remains");
}

#[test]
fn cancelled_workflow_ignores_late_async_results_and_invalid_input_stays_visible() {
    let temp = tempfile::tempdir().unwrap();
    let (mut app, _) = engine(temp.path());
    app.handle(Command::BeginAdd);
    let generation = app.workflow.generation;
    app.handle(Command::SubmitForm);
    assert_eq!(app.workflow.dialog, "add");
    assert!(!app.workflow.form_error.is_empty());
    app.handle(Command::CancelWorkflow);
    app.handle(Command::TaskCompleted(
        generation,
        TaskResult::Library(Ok(Vec::new())),
    ));
    assert!(app.workflow.dialog.is_empty());
}

struct StopFailureLauncher;
struct StopFailureProcess;

#[test]
fn empty_folder_scan_explains_why_there_is_nothing_to_import() {
    let temp = tempfile::tempdir().unwrap();
    let (mut app, _) = engine(temp.path());
    app.handle(Command::TaskCompleted(
        app.workflow.generation,
        TaskResult::Library(Ok(Vec::new())),
    ));
    assert!(app.workflow.imports.is_empty());
    assert_eq!(
        app.workflow.import_summary,
        cervus_launcher::ui::copy::NO_RESULTS
    );
}

#[test]
fn steam_absence_is_a_friendly_empty_result_not_a_controller_error() {
    let temp = tempfile::tempdir().unwrap();
    let (mut app, store) = engine(temp.path());
    app.handle(Command::TaskCompleted(
        app.workflow.generation,
        TaskResult::SteamNotInstalled,
    ));
    assert_eq!(app.workflow.dialog, "steam-import");
    assert_eq!(
        app.workflow.import_summary,
        cervus_launcher::ui::copy::STEAM_NOT_INSTALLED
    );
    assert!(app.controller.snapshot().status.is_none());
    assert!(store.load_library().unwrap().games.is_empty());
}

#[cfg(not(windows))]
#[test]
fn steam_discovery_on_linux_is_unavailable_without_an_error_or_io() {
    let temp = tempfile::tempdir().unwrap();
    let (mut app, _) = engine(temp.path());
    app.handle(Command::DiscoverSteam);
    assert!(!app.workflow.busy);
    assert_eq!(
        app.workflow.import_summary,
        cervus_launcher::ui::copy::STEAM_UNAVAILABLE_LINUX
    );
    assert!(app.controller.snapshot().status.is_none());
}

impl GameLauncher for StopFailureLauncher {
    fn launch(&self, _: &Game) -> Result<Box<dyn RunningProcess>, InfraError> {
        Ok(Box::new(StopFailureProcess))
    }
}

impl RunningProcess for StopFailureProcess {
    fn try_wait(&mut self) -> Result<Option<ExitStatus>, InfraError> {
        Ok(None)
    }
    fn stop(&mut self) -> Result<(), InfraError> {
        Err(InfraError::LaunchFailed("fake stop failure".into()))
    }
}

#[test]
fn failed_stop_is_visible_for_the_game_and_keeps_the_session_tracked() {
    let temp = tempfile::tempdir().unwrap();
    let store = Arc::new(MemoryLibraryStore::new(None, AppConfig::new()));
    let port: Arc<dyn LibraryStore> = store.clone();
    let mut controller = AppController::new(port.clone(), Arc::new(StopFailureLauncher));
    controller.load();
    let (sender, _receiver) = mpsc::channel();
    let mut app = UiEngine::new(controller, port, temp.path().to_path_buf(), sender);
    app.handle(Command::BeginAdd);
    app.handle(Command::FormChanged(form(temp.path())));
    app.handle(Command::SubmitForm);
    let id = store.load_library().unwrap().games[0].id.to_string();
    app.handle(Command::Launch(id.clone()));
    app.handle(Command::Stop(id.clone()));
    assert!(app.launch_errors[&id].contains("fake stop failure"));
    assert!(app
        .controller
        .snapshot()
        .running
        .contains(&cervus_launcher::domain::ids::GameId::parse(&id).unwrap()));
}
