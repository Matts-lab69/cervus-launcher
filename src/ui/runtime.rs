use crate::application::controller::AppController;
use crate::application::ports::{GameLauncher, LibraryStore};
use crate::infra::library_store::TomlLibraryStore;
use crate::infra::paths::AppDirs;
use crate::infra::process_launcher::WindowsProcessLauncher;
use crate::ui::controller_worker::ControllerCommand;
use crate::ui::engine::UiEngine;
use crate::ui::{view, MainWindow};
use slint::ComponentHandle;
use std::sync::{mpsc, Arc};
use std::thread::{self, JoinHandle};
use std::time::Duration;

pub struct UiRuntime {
    sender: mpsc::Sender<ControllerCommand>,
    join: Option<JoinHandle<()>>,
}

impl UiRuntime {
    pub fn start(ui: slint::Weak<MainWindow>) -> Result<Self, String> {
        let (sender, receiver) = mpsc::channel();
        let worker_sender = sender.clone();
        let join = thread::Builder::new()
            .name("cervus-controller".into())
            .spawn(move || run_worker(receiver, worker_sender, ui))
            .map_err(|e| e.to_string())?;
        Ok(Self {
            sender,
            join: Some(join),
        })
    }
    pub fn sender(&self) -> mpsc::Sender<ControllerCommand> {
        self.sender.clone()
    }
    pub fn shutdown(mut self) {
        let _ = self.sender.send(ControllerCommand::Shutdown);
        if let Some(join) = self.join.take() {
            let _ = join.join();
        }
    }
}

fn run_worker(
    receiver: mpsc::Receiver<ControllerCommand>,
    sender: mpsc::Sender<ControllerCommand>,
    ui: slint::Weak<MainWindow>,
) {
    let dirs = loop {
        match AppDirs::resolve() {
            Ok(dirs) => break dirs,
            Err(error) => {
                crate::diagnostics::log_error(&error.to_string());
                let _ = ui.upgrade_in_event_loop(move |ui| {
                    ui.set_loading(false);
                    ui.set_load_error(
                        crate::ui::copy::CONFIG_DIR_ERROR
                            .replace("{error}", &error.to_string())
                            .into(),
                    );
                });
                loop {
                    match receiver.recv() {
                        Ok(ControllerCommand::RetryLoad) => break,
                        Ok(ControllerCommand::PrepareClose | ControllerCommand::Shutdown)
                        | Err(_) => {
                            let _ = ui.upgrade_in_event_loop(|ui| {
                                let _ = ui.hide();
                                let _ = slint::quit_event_loop();
                            });
                            return;
                        }
                        Ok(_) => {}
                    }
                }
            }
        }
    };
    let store: Arc<dyn LibraryStore> = Arc::new(TomlLibraryStore::new(dirs.clone()));
    let launcher: Arc<dyn GameLauncher> = Arc::new(WindowsProcessLauncher);
    let mut controller = AppController::new(store.clone(), launcher);
    controller.load();
    let startup = controller.snapshot();
    if let Some(config) = startup_config(&startup.config, startup.config_error.is_some()) {
        if let Err(error) = controller.update_config(config) {
            controller.report_result(Err(error));
        }
    }
    #[cfg(feature = "demo")]
    seed_demo(&mut controller, &dirs);
    let artwork_worker = crate::ui::artwork_worker::ArtworkWorker::start(sender.clone());
    let mut engine = UiEngine::new(controller, store, dirs.data_dir, sender);
    engine.request_selected_optibep_detection();
    engine.request_selected_unreal_detection();
    let mut media = crate::ui::media_coordinator::MediaCoordinator::new(engine.data_dir.clone());
    media.refresh(&engine.controller.snapshot());
    let mut last_diagnostic = None;
    let mut shutdown_requested = false;
    log_controller_errors(&engine, &mut last_diagnostic);
    publish(&ui, &engine, true, true, &media);
    request_selected_artwork(&engine, &artwork_worker);
    loop {
        let mut sync_search = false;
        match receiver.recv_timeout(Duration::from_millis(500)) {
            Ok(ControllerCommand::Shutdown) => {
                if engine.has_active_mutations() {
                    shutdown_requested = true;
                    continue;
                }
                engine.cancel_launch();
                engine.controller.shutdown();
                break;
            }
            Ok(command) => {
                if let ControllerCommand::VisibleRange { first, last } = &command {
                    media.set_range(*first, *last);
                }
                sync_search = sync_search_for_command(&command);
                if engine.handle(command) {
                    let _ = ui.upgrade_in_event_loop(|ui| {
                        let _ = ui.hide();
                        let _ = slint::quit_event_loop();
                    });
                    break;
                }
                if shutdown_requested && !engine.has_active_mutations() {
                    engine.cancel_launch();
                    engine.controller.shutdown();
                    break;
                }
                engine.request_selected_optibep_detection();
                engine.request_selected_unreal_detection();
                request_selected_artwork(&engine, &artwork_worker);
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {
                engine.controller.tick();
                if shutdown_requested && !engine.has_active_mutations() {
                    engine.cancel_launch();
                    engine.controller.shutdown();
                    break;
                }
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => {
                engine.cancel_launch();
                engine.controller.shutdown();
                break;
            }
        }
        log_controller_errors(&engine, &mut last_diagnostic);
        media.set_form_preview(&engine.workflow);
        media.refresh(&engine.controller.snapshot());
        publish(&ui, &engine, false, sync_search, &media);
        media.publish_ready(&ui);
    }
}

fn request_selected_artwork(engine: &UiEngine, worker: &crate::ui::artwork_worker::ArtworkWorker) {
    if !automatic_artwork_requests_enabled() {
        return;
    }
    let snapshot = engine.controller.snapshot();
    let selected = snapshot.config.selected_game.as_deref().and_then(|id| {
        snapshot
            .library
            .as_ref()?
            .games
            .iter()
            .find(|game| game.id.to_string() == id)
    });
    if let Some(game) = selected {
        if game.cover.is_none() || game.banner.is_none() || game.icon.is_none() {
            worker.enqueue(game.id, game.name.clone(), engine.data_dir.clone());
        }
    }
}

const fn automatic_artwork_requests_enabled() -> bool {
    false
}

fn startup_config(
    current: &crate::application::config::AppConfig,
    config_error: bool,
) -> Option<crate::application::config::AppConfig> {
    if config_error {
        return None;
    }
    let mut next = current.clone();
    crate::ui::visual_preferences::normalize(&mut next.visual);
    next.section = 0;
    Some(next)
}

fn sync_search_for_command(command: &ControllerCommand) -> bool {
    matches!(command, ControllerCommand::RetryLoad)
}

fn log_controller_errors(engine: &UiEngine, previous: &mut Option<String>) {
    let snapshot = engine.controller.snapshot();
    let message = snapshot
        .library_error
        .or(snapshot.config_error)
        .or(snapshot.status);
    if message != *previous {
        if let Some(message) = &message {
            crate::diagnostics::log_error(message);
        }
        *previous = message;
    }
}

fn publish(
    ui: &slint::Weak<MainWindow>,
    engine: &UiEngine,
    initialize_window: bool,
    sync_search: bool,
    media: &crate::ui::media_coordinator::MediaCoordinator,
) {
    let mut snapshot = engine.controller.snapshot();
    // Steam launches still require the selected exact executable for safe
    // tracking. Surface its disappearance as a missing-file UI state too.
    if let Some(library) = &snapshot.library {
        snapshot.missing_executables.extend(
            library
                .games
                .iter()
                .filter(|game| {
                    matches!(game.source, crate::domain::game::GameSource::Steam { .. })
                        && !game.executable.is_file()
                })
                .map(|game| game.id),
        );
    }
    let workflow = engine.workflow.clone();
    let errors = engine.launch_errors.clone();
    let data_path = engine.data_dir.to_string_lossy().into_owned();
    let pending_writes = engine.controller.has_pending_writes();
    let steam_launching = engine.launching();
    let selected_optibep_id = snapshot.config.selected_game.clone().unwrap_or_default();
    let optibep_busy = engine.optibep_busy(&selected_optibep_id);
    let optibep_installed = engine.optibep_installed(&selected_optibep_id);
    let optibep_enabled = engine.optibep_enabled(&selected_optibep_id);
    let optibep_can_install = engine.optibep_can_install(&selected_optibep_id);
    let optibep_suggestion = engine.optibep_suggestion(&selected_optibep_id).to_owned();
    let optibep_variant = engine.optibep_variant(&selected_optibep_id);
    let unreal_busy = engine.unreal_busy(&selected_optibep_id);
    let unreal_status = engine.unreal_status(&selected_optibep_id).to_owned();
    let unreal_anticheat_active = engine.unreal_anticheat_active(&selected_optibep_id);
    let show_optibep = engine.show_optibep(&selected_optibep_id);
    let show_unreal = engine.show_unreal(&selected_optibep_id);
    let media_generation = media.generation();
    let media_keys = media.keys();
    let rejected_ids = media.rejected_ids();
    let _ = ui.upgrade_in_event_loop(move |ui| {
        if initialize_window {
            ui.window().set_size(slint::LogicalSize::new(
                snapshot.config.window_width as f32,
                snapshot.config.window_height as f32,
            ));
        }
        view::with_cache(|cache| {
            view::prepare_media_generation(
                &ui,
                media_generation,
                &media_keys,
                &rejected_ids,
                cache,
            );
            cache.game_errors = errors;
            view::apply_snapshot(
                &ui,
                &snapshot,
                &data_path,
                cache,
                sync_search,
                pending_writes,
            );
        });
        view::apply_workflow(&ui, &workflow);
        ui.set_steam_launching(steam_launching);
        ui.set_optibep_enabled(optibep_enabled);
        ui.set_optibep_can_install(optibep_can_install);
        ui.set_optibep_busy(optibep_busy);
        ui.set_optibep_installed(optibep_installed);
        ui.set_optibep_suggestion(optibep_suggestion.into());
        ui.set_optibep_variant(optibep_variant);
        ui.set_unreal_busy(unreal_busy);
        ui.set_unreal_status(unreal_status.into());
        ui.set_unreal_anticheat_active(unreal_anticheat_active);
        ui.set_show_optibep(show_optibep);
        ui.set_show_unreal(show_unreal);
    });
}

#[cfg(test)]
mod tests {
    use super::{startup_config, sync_search_for_command};
    use crate::ui::controller_worker::ControllerCommand;

    #[test]
    fn automatic_artwork_requests_are_disabled() {
        assert!(!super::automatic_artwork_requests_enabled());
    }

    #[test]
    fn retry_load_syncs_search_but_regular_commands_do_not() {
        assert!(sync_search_for_command(&ControllerCommand::RetryLoad));
        assert!(!sync_search_for_command(&ControllerCommand::Tick));
        assert!(!sync_search_for_command(&ControllerCommand::Filter(
            "typing".into()
        )));
    }

    #[test]
    fn startup_normalizes_and_selects_todos_without_library_state() {
        let mut config = crate::application::config::AppConfig::new();
        config.section = 3;
        config.visual.accent_color = "bad".into();
        let updated = startup_config(&config, false).unwrap();
        assert_eq!(updated.section, 0);
        assert_eq!(
            updated.visual.accent_color,
            crate::ui::visual_preferences::DEFAULT_ACCENT
        );
        assert!(startup_config(&config, true).is_none());
    }
}

#[cfg(feature = "demo")]
fn seed_demo(controller: &mut AppController, dirs: &AppDirs) {
    if dirs.data_dir.join("library.toml").exists() || controller.snapshot().library.is_none() {
        return;
    }
    for (name, file) in [
        ("Aventura del bosque", "forest.exe"),
        ("Horizonte espacial", "space.exe"),
        ("Carrera del norte", "racing.exe"),
    ] {
        match crate::domain::game::Game::new(
            crate::domain::ids::GameId::random(),
            name,
            dirs.data_dir.join("demo").join(file),
        ) {
            Ok(game) => {
                if let Err(error) = controller.add(game) {
                    controller.report_result(Err(error));
                    return;
                }
            }
            Err(error) => {
                controller.report_result(Err(error.to_string()));
                return;
            }
        }
    }
}
