use crate::ui::controller_worker::ControllerCommand;
use crate::ui::game_form::GameForm;
use crate::ui::runtime::{UiEvent, UiRuntime};
use crate::ui::{CandidateRow, FormData, ImportRow, MainWindow, Texts};
use slint::{ComponentHandle, Model, VecModel};
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::mpsc;
use std::sync::{Arc, Condvar, Mutex};
use std::thread;
use std::time::{Duration, Instant};

type SizeRequest = Option<(String, std::path::PathBuf)>;
type SizeResult = (String, std::path::PathBuf, String);
type SizeWorker = (
    Arc<(Mutex<SizeRequest>, Condvar)>,
    mpsc::Receiver<SizeResult>,
    thread::JoinHandle<()>,
);

fn size_worker() -> SizeWorker {
    let slot = Arc::new((
        Mutex::new(None::<(String, std::path::PathBuf)>),
        Condvar::new(),
    ));
    let worker_slot = slot.clone();
    let (sender, receiver) = mpsc::channel();
    let join = thread::Builder::new()
        .name("cervus-game-size".into())
        .spawn(move || {
            let cache = crate::infra::game_size::GameSizeCache::default();
            loop {
                let request = {
                    let (lock, wake) = &*worker_slot;
                    let Ok(mut pending) = lock.lock() else { break };
                    while pending.is_none() {
                        let Ok(next) = wake.wait(pending) else { return };
                        pending = next;
                    }
                    pending.take().unwrap()
                };
                let (id, path) = request;
                if id.is_empty() {
                    break;
                }
                let value = cache
                    .calculate(&path, crate::infra::game_size::SizeLimits::default())
                    .map(|estimate| {
                        format_size(estimate.bytes, estimate.truncated || estimate.errors > 0)
                    })
                    .unwrap_or_else(|_| "≈ —".to_owned());
                if sender.send((id, path, value)).is_err() {
                    break;
                }
            }
        })
        .expect("failed to start game-size worker");
    (slot, receiver, join)
}

fn format_size(bytes: u64, approximate: bool) -> String {
    let units = ["B", "KB", "MB", "GB", "TB"];
    let mut value = bytes as f64;
    let mut unit = 0;
    while value >= 1024.0 && unit < units.len() - 1 {
        value /= 1024.0;
        unit += 1;
    }
    let prefix = if approximate { "≈ " } else { "" };
    format!("{prefix}{value:.1} {}", units[unit])
}

fn apply_artwork_candidates(
    ui: &MainWindow,
    result: Result<Vec<crate::ui::artwork_manual::Candidate>, String>,
    candidates: &Rc<RefCell<Vec<crate::ui::artwork_manual::Candidate>>>,
) {
    match result {
        Ok(found) => {
            *candidates.borrow_mut() = found.clone();
            let rows = found
                .into_iter()
                .map(|candidate| CandidateRow {
                    path: candidate.index.to_string().into(),
                    label: format!("Portada {}", candidate.index + 1).into(),
                    score: format!(
                        "{} · {}×{}",
                        candidate.artwork.score, candidate.artwork.width, candidate.artwork.height
                    )
                    .into(),
                    selected: false,
                })
                .collect::<Vec<_>>();
            ui.set_artwork_results(Rc::new(VecModel::from(rows)).into());
            ui.set_artwork_state(if ui.get_artwork_results().row_count() == 0 {
                2
            } else {
                0
            });
            ui.set_artwork_preview_available(false);
        }
        Err(error) => {
            candidates.borrow_mut().clear();
            ui.set_artwork_state(3);
            ui.set_artwork_message(artwork_message(&error).into());
        }
    }
}

fn artwork_message(error: &str) -> String {
    error.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn invalidate_artwork(
    latest: &Cell<u64>,
    candidates: &RefCell<Vec<crate::ui::artwork_manual::Candidate>>,
    preview: &RefCell<Option<std::path::PathBuf>>,
) {
    latest.set(0);
    candidates.borrow_mut().clear();
    *preview.borrow_mut() = None;
}

fn cancel_artwork_preview(
    ui: Option<&MainWindow>,
    latest: &Cell<u64>,
    preview: &RefCell<Option<std::path::PathBuf>>,
) {
    latest.set(0);
    *preview.borrow_mut() = None;
    let Some(ui) = ui else { return };
    let rows = ui
        .get_artwork_results()
        .iter()
        .map(|mut row| {
            row.selected = false;
            row
        })
        .collect::<Vec<_>>();
    ui.set_artwork_results(Rc::new(VecModel::from(rows)).into());
    ui.set_artwork_busy(false);
    ui.set_artwork_state(0);
    ui.set_artwork_preview_available(false);
}

fn artwork_event_is_current(
    operation: u64,
    latest: u64,
    dialog: &str,
    owner: &str,
    selected: &str,
) -> bool {
    operation != 0
        && operation == latest
        && dialog == "artwork"
        && !owner.is_empty()
        && owner == selected
}

fn drain_inline_removals(
    close_barrier: &mut Option<mpsc::Receiver<()>>,
    events: &mpsc::Receiver<UiEvent>,
    names: &mut crate::ui::inline_name::InlineNameAutosave,
    fields: &mut crate::ui::inline_game_field::InlineGameFieldAutosave,
) -> bool {
    // Observe the barrier before draining: the worker sent every earlier removal
    // before acknowledging it. A disconnected worker cannot send more removals.
    let waiting = close_barrier
        .as_ref()
        .is_some_and(|ack| matches!(ack.try_recv(), Err(mpsc::TryRecvError::Empty)));
    if !waiting {
        *close_barrier = None;
    }
    for UiEvent::GameRemoved(id) in events.try_iter() {
        names.remove_game(&id);
        fields.remove_game(&id);
    }
    !waiting
}

fn advance_inline_close(
    ui: &MainWindow,
    closing: &Cell<bool>,
    prepare_sent: &Cell<bool>,
    name_state: &crate::ui::inline_name::InlineNameAutosave,
    field_state: &crate::ui::inline_game_field::InlineGameFieldAutosave,
    commands: &mpsc::Sender<ControllerCommand>,
) {
    if !closing.get() {
        return;
    }
    if name_state.has_error() || field_state.has_error() {
        if name_state.has_work() || field_state.has_work() {
            return;
        }
        closing.set(false);
        prepare_sent.set(false);
        ui.set_inline_save_closing(false);
        ui.set_status("Hay cambios inline sin guardar. Reinténtalos antes de cerrar.".into());
        ui.set_status_error(true);
        return;
    }
    if !name_state.has_work() && !field_state.has_work() && !prepare_sent.replace(true) {
        if let Err(error) = commands.send(ControllerCommand::PrepareClose) {
            closing.set(false);
            prepare_sent.set(false);
            ui.set_inline_save_closing(false);
            ui.set_status(format!("No se pudo cerrar con seguridad: {error}").into());
            ui.set_status_error(true);
        }
    }
}

fn publish_inline_field_state(
    ui: &MainWindow,
    state: &crate::ui::inline_game_field::InlineGameFieldAutosave,
    id: &str,
) {
    use crate::application::inline_edit::GameField;
    let (pending, error) = state.view(id);
    ui.set_inline_field_pending(pending);
    ui.set_inline_field_error(error.into());
    ui.set_inline_arguments_error(state.field_error(id, GameField::Arguments).into());
    ui.set_inline_working_directory_error(
        state.field_error(id, GameField::WorkingDirectory).into(),
    );
    ui.set_inline_cover_error(state.field_error(id, GameField::Cover).into());
    ui.set_inline_icon_error(state.field_error(id, GameField::Icon).into());
    ui.set_inline_environment_error(state.field_error(id, GameField::Environment).into());
    ui.set_inline_priority_error(state.field_error(id, GameField::ProcessPriority).into());
    ui.set_inline_executable_error(state.field_error(id, GameField::Executable).into());
    ui.set_inline_install_directory_error(
        state.field_error(id, GameField::InstallDirectory).into(),
    );
    ui.set_inline_notes_error(state.field_error(id, GameField::Notes).into());
    ui.set_inline_steam_error(
        state
            .field_error(id, GameField::OpenSteamBeforeLaunch)
            .into(),
    );
}

enum LogTask {
    PreviousCrash,
    Action(String, i32),
}

pub(super) fn optimizer_command(action: &str, id: &str) -> Option<ControllerCommand> {
    (action.starts_with("optibep-") || action.starts_with("unreal-"))
        .then(|| ControllerCommand::OptimizerMutation(id.to_owned()))
}

pub fn run() -> Result<(), slint::PlatformError> {
    let ui = MainWindow::new()?;
    ui.set_app_version(env!("CARGO_PKG_VERSION").into());
    ui.set_build_stamp(env!("CERVUS_BUILD_STAMP").into());
    ui.set_private_memory(
        crate::ui::private_memory::current_process_private_mib()
            .map(|mib| format!("Memoria privada (commit): {mib} MiB"))
            .unwrap_or_default()
            .into(),
    );
    ui.set_loading(true);
    ui.set_form_valid(false);
    ui.set_form_data(FormData::default());
    ui.set_candidates(Rc::new(VecModel::from(Vec::<CandidateRow>::new())).into());
    ui.set_imports(Rc::new(VecModel::from(Vec::<ImportRow>::new())).into());
    ui.set_artwork_games(Rc::new(VecModel::from(Vec::<CandidateRow>::new())).into());
    ui.set_artwork_results(Rc::new(VecModel::from(Vec::<CandidateRow>::new())).into());
    ui.set_status(crate::ui::copy::LOADING.into());
    ui.set_logs_available(cfg!(any(windows, target_os = "linux")));
    ui.set_logs_platform_actions_available(cfg!(windows));
    ui.set_log_level(crate::diagnostics::log_level());
    let texts = ui.global::<Texts>();
    let logs_error_title = texts.get_logs_error_title().to_string();
    let logs_error_message = texts.get_logs_error_message().to_string();
    let logs_copied_message = texts.get_logs_copied_message().to_string();
    let clear_logs_title = texts.get_clear_logs_title().to_string();
    let clear_logs_message = if cfg!(windows) {
        texts.get_clear_logs_message().to_string()
    } else {
        "¿Borrar los registros?".to_string()
    };
    let logs_ui = ui.as_weak();
    let (logs_sender, logs_receiver) = mpsc::channel();
    let logs_worker_ui = logs_ui.clone();
    thread::spawn(move || {
        for task in logs_receiver {
            match task {
                LogTask::PreviousCrash => {
                    let result = crate::diagnostics::previous_crash();
                    let weak = logs_worker_ui.clone();
                    let _ = slint::invoke_from_event_loop(move || {
                        if let Some(ui) = weak.upgrade() {
                            ui.set_previous_crash(matches!(result, Ok(Some(_))));
                        }
                    });
                }
                LogTask::Action(action, value) => {
                    let is_copy_report = action == "copy-report";
                    let result = match action.as_str() {
                        "view" => crate::diagnostics::read_logs(value).map(Some),
                        "crash" => crate::diagnostics::previous_crash()
                            .map(|report| Some(report.unwrap_or_default())),
                        "copy-report" => crate::diagnostics::copy_error_report().map(|()| None),
                        "level" => crate::diagnostics::set_log_level(value).map(|()| None),
                        "dismiss-crash" => crate::diagnostics::dismiss_crash().map(|()| None),
                        "open-folder" => crate::diagnostics::open_log_folder().map(|()| None),
                        "clear" => {
                            let confirmed = rfd::MessageDialog::new()
                                .set_title(&clear_logs_title)
                                .set_description(&clear_logs_message)
                                .set_buttons(rfd::MessageButtons::YesNo)
                                .show()
                                == rfd::MessageDialogResult::Yes;
                            if confirmed {
                                crate::diagnostics::clear_logs().map(|()| Some(String::new()))
                            } else {
                                Ok(None)
                            }
                        }
                        _ => Ok(None),
                    };
                    let weak = logs_worker_ui.clone();
                    let copied_message = logs_copied_message.clone();
                    if let Err(error) = &result {
                        tracing::warn!(operation = "logs_action", action = %action, error = %error, "Log management operation failed");
                        let description = format!("{logs_error_message}\n\nAcción: {action}");
                        rfd::MessageDialog::new()
                            .set_title(&logs_error_title)
                            .set_description(description)
                            .set_buttons(rfd::MessageButtons::Ok)
                            .show();
                        continue;
                    }
                    let _ = slint::invoke_from_event_loop(move || {
                        let Some(ui) = weak.upgrade() else { return };
                        match result {
                            Err(_) => {}
                            Ok(Some(content)) => {
                                ui.set_log_content(content.into());
                                if action == "clear" {
                                    ui.set_previous_crash(false);
                                } else {
                                    ui.set_logs_open(true);
                                }
                            }
                            Ok(None) if is_copy_report => {
                                ui.set_status(copied_message.into());
                                ui.set_status_error(false);
                            }
                            Ok(None) if action == "dismiss-crash" => ui.set_previous_crash(false),
                            Ok(None) if action == "level" => ui.set_log_level(value),
                            Ok(None) => {}
                        }
                    });
                }
            }
        }
    });
    let _ = logs_sender.send(LogTask::PreviousCrash);
    ui.on_logs_action(move |action, value| {
        if matches!(
            action.as_str(),
            "level" | "dismiss-crash" | "open-folder" | "view" | "crash" | "copy-report" | "clear"
        ) {
            let _ = logs_sender.send(LogTask::Action(action.to_string(), value));
        }
    });

    let mut runtime = match UiRuntime::start(ui.as_weak()) {
        Ok(runtime) => runtime,
        Err(error) => {
            ui.set_loading(false);
            ui.set_load_error(
                crate::ui::copy::APP_RUNTIME_ERROR
                    .replace("{error}", &error.to_string())
                    .into(),
            );
            return ui.run();
        }
    };
    let commands = runtime.sender();
    let (artwork_manual, artwork_events) = match crate::infra::paths::AppDirs::resolve() {
        Ok(dirs) => {
            let (worker, events) = crate::ui::artwork_manual::ArtworkManual::start(
                dirs.data_dir.join("cache").join("artwork-manual"),
            );
            (Some(worker), Some(events))
        }
        Err(error) => {
            ui.set_artwork_message(format!("Búsqueda manual no disponible: {error}").into());
            (None, None)
        }
    };
    let artwork_latest = Rc::new(Cell::new(0u64));
    let artwork_candidates = Rc::new(RefCell::new(
        Vec::<crate::ui::artwork_manual::Candidate>::new(),
    ));
    let artwork_preview_path = Rc::new(RefCell::new(None::<std::path::PathBuf>));
    let artwork_game_id = Rc::new(Cell::new(0u64));
    let artwork_owner = Rc::new(RefCell::new(String::new()));
    let ui_weak = ui.as_weak();
    let texts = ui.global::<Texts>();
    let key_ui = ui.as_weak();
    ui.set_sgdb_key_saved(crate::infra::sgdb_key::exists());
    let (key_sender, key_receiver) = mpsc::channel::<(String, String)>();
    let key_worker_ui = key_ui.clone();
    let _ = thread::Builder::new()
        .name("cervus-sgdb-key".into())
        .spawn(move || {
            for (action, value) in key_receiver {
                let result = match action.as_str() {
                    "save" => crate::infra::sgdb_key::save(&value),
                    "clear" => crate::infra::sgdb_key::clear(),
                    _ => continue,
                };
                let weak = key_worker_ui.clone();
                let _ = slint::invoke_from_event_loop(move || {
                    if let Some(ui) = weak.upgrade() {
                        if result.is_ok() {
                            ui.set_sgdb_key_saved(action == "save");
                        }
                        ui.set_status(if result.is_ok() {
                            "SteamGridDB: cambio guardado.".into()
                        } else {
                            "No se pudo actualizar la clave de SteamGridDB.".into()
                        });
                        ui.set_status_error(result.is_err());
                    }
                });
            }
        });
    ui.on_sgdb_key_action(move |action, value| {
        let _ = key_sender.send((action.to_string(), value.to_string()));
    });
    let title_game_folder = texts.get_pick_game_folder().to_string();
    let title_executable = texts.get_pick_executable().to_string();
    let title_working_dir = texts.get_pick_working_dir().to_string();
    let title_cover = texts.get_pick_cover().to_string();
    let title_icon = texts.get_pick_icon().to_string();
    let title_library_folder = texts.get_pick_library_folder().to_string();
    let action_artwork_worker = artwork_manual.clone();
    let action_artwork_owner = artwork_owner.clone();
    let action_artwork_latest = artwork_latest.clone();
    let action_artwork_candidates = artwork_candidates.clone();
    let action_artwork_preview = artwork_preview_path.clone();
    ui.on_action(move |action, value| {
        let action = action.as_str();
        let value = value.to_string();
        let command = match action {
            "quit" => {
                if let Some(ui) = ui_weak.upgrade() {
                    if let Err(error) = ui
                        .window()
                        .dispatch_event_with_result(slint::platform::WindowEvent::CloseRequested)
                    {
                        ui.set_status(
                            crate::ui::copy::CLOSE_WINDOW_ERROR
                                .replace("{error}", &error.to_string())
                                .into(),
                        );
                        ui.set_status_error(true);
                    }
                }
                None
            }
            "select" => Some(ControllerCommand::Select(Some(value))),
            "play" => Some(ControllerCommand::Launch(value)),
            "cancel-launch" => Some(ControllerCommand::CancelLaunch(String::new())),
            "stop" => Some(ControllerCommand::Stop(value)),
            "favorite" => Some(ControllerCommand::ToggleFavorite(value)),
            "reset-statistics" => Some(ControllerCommand::ResetStatistics(value)),
            "confirm-remove" => Some(ControllerCommand::Remove(value)),
            "retry-load" => Some(ControllerCommand::RetryLoad),
            "retry-save" => Some(ControllerCommand::RetrySave),
            "search" => None,
            "artwork" => {
                if let Some(ui) = ui_weak.upgrade() {
                    if ui.get_selected_id().is_empty() {
                        ui.set_status("Selecciona un juego antes de buscar una portada.".into());
                        ui.set_status_error(true);
                    } else {
                        invalidate_artwork(
                            &action_artwork_latest,
                            &action_artwork_candidates,
                            &action_artwork_preview,
                        );
                        if let Some(worker) = &action_artwork_worker {
                            worker.cancel();
                        }
                        *action_artwork_owner.borrow_mut() = ui.get_selected_id().to_string();
                        ui.set_artwork_busy(false);
                        ui.set_artwork_state(0);
                        ui.set_artwork_query(ui.get_detail().name.to_string().into());
                        ui.set_artwork_games(
                            Rc::new(VecModel::from(Vec::<CandidateRow>::new())).into(),
                        );
                        ui.set_artwork_results(
                            Rc::new(VecModel::from(Vec::<CandidateRow>::new())).into(),
                        );
                        ui.set_artwork_message("".into());
                        ui.set_artwork_preview_available(false);
                        ui.set_artwork_preview_title("".into());
                        ui.set_artwork_preview_detail("".into());
                        ui.set_dialog("artwork".into());
                        let _ = commands.send(ControllerCommand::ShowDialog("artwork".into()));
                    }
                }
                None
            }
            "cancel-artwork" => {
                invalidate_artwork(
                    &action_artwork_latest,
                    &action_artwork_candidates,
                    &action_artwork_preview,
                );
                action_artwork_owner.borrow_mut().clear();
                if let Some(worker) = &action_artwork_worker {
                    worker.cancel();
                }
                if let Some(ui) = ui_weak.upgrade() {
                    ui.set_artwork_busy(false);
                    ui.set_dialog("".into());
                }
                let _ = commands.send(ControllerCommand::CancelWorkflow);
                None
            }
            "add" => {
                if let Some(ui) = ui_weak.upgrade() {
                    ui.set_dialog("add".into());
                }
                Some(ControllerCommand::BeginAdd)
            }
            "edit" => {
                if let Some(ui) = ui_weak.upgrade() {
                    ui.set_dialog("edit".into());
                }
                Some(ControllerCommand::BeginEdit(value))
            }
            "change-executable" => {
                if let Some(ui) = ui_weak.upgrade() {
                    ui.set_dialog("edit".into());
                }
                if commands.send(ControllerCommand::BeginEdit(value)).is_ok() {
                    let _ = commands.send(ControllerCommand::RequestDialog {
                        purpose: crate::ui::dialogs::DialogPurpose::Executable,
                        title: title_executable.clone(),
                        target: String::new(),
                    });
                }
                None
            }
            "remove" => {
                if let Some(ui) = ui_weak.upgrade() {
                    ui.set_dialog("remove".into());
                }
                Some(ControllerCommand::ShowDialog("remove".into()))
            }
            "settings" | "about" => Some(ControllerCommand::ShowDialog(action.to_owned())),
            "cancel" => {
                if let Some(ui) = ui_weak.upgrade() {
                    ui.set_dialog("".into());
                }
                Some(ControllerCommand::CancelWorkflow)
            }
            "pick-game-folder" => Some(ControllerCommand::RequestDialog {
                purpose: crate::ui::dialogs::DialogPurpose::GameFolder,
                title: title_game_folder.clone(),
                target: String::new(),
            }),
            "pick-executable" => Some(ControllerCommand::RequestDialog {
                purpose: crate::ui::dialogs::DialogPurpose::Executable,
                title: title_executable.clone(),
                target: value,
            }),
            "pick-working-dir" => Some(ControllerCommand::RequestDialog {
                purpose: crate::ui::dialogs::DialogPurpose::WorkingFolder,
                title: title_working_dir.clone(),
                target: String::new(),
            }),
            "pick-cover" => Some(ControllerCommand::RequestDialog {
                purpose: crate::ui::dialogs::DialogPurpose::Cover,
                title: title_cover.clone(),
                target: String::new(),
            }),
            "pick-game-cover" => Some(ControllerCommand::RequestDialog {
                purpose: crate::ui::dialogs::DialogPurpose::Cover,
                title: title_cover.clone(),
                target: format!("game-cover:{value}"),
            }),
            "pick-game-executable" | "pick-game-install-folder" | "pick-game-working-folder" => {
                let (purpose, title, field) = match action {
                    "pick-game-executable" => (
                        crate::ui::dialogs::DialogPurpose::Executable,
                        title_executable.clone(),
                        "executable",
                    ),
                    "pick-game-install-folder" => (
                        crate::ui::dialogs::DialogPurpose::WorkingFolder,
                        title_game_folder.clone(),
                        "install",
                    ),
                    _ => (
                        crate::ui::dialogs::DialogPurpose::WorkingFolder,
                        title_working_dir.clone(),
                        "working",
                    ),
                };
                Some(ControllerCommand::RequestDialog {
                    purpose,
                    title,
                    target: format!("game-{field}:{value}"),
                })
            }
            "pick-icon" => Some(ControllerCommand::RequestDialog {
                purpose: crate::ui::dialogs::DialogPurpose::Icon,
                title: title_icon.clone(),
                target: String::new(),
            }),
            "pick-game-icon" => Some(ControllerCommand::RequestDialog {
                purpose: crate::ui::dialogs::DialogPurpose::Icon,
                title: title_icon.clone(),
                target: format!("game-icon:{value}"),
            }),
            "import-folder" => {
                if let Some(ui) = ui_weak.upgrade() {
                    ui.set_dialog("folder-import".into());
                }
                Some(ControllerCommand::RequestDialog {
                    purpose: crate::ui::dialogs::DialogPurpose::LibraryFolder,
                    title: title_library_folder.clone(),
                    target: "folder-import".into(),
                })
            }
            "import-steam" => {
                if let Some(ui) = ui_weak.upgrade() {
                    ui.set_dialog("steam-import".into());
                }
                Some(ControllerCommand::DiscoverSteam)
            }
            "open-game-folder" => Some(ControllerCommand::OpenFolder(Some(value))),
            "search-game" => Some(ControllerCommand::OpenSearch(value)),
            "create-shortcuts" => Some(ControllerCommand::ShortcutAction {
                id: value,
                remove: false,
            }),
            "remove-shortcuts" => Some(ControllerCommand::ShortcutAction {
                id: value,
                remove: true,
            }),
            action if action.starts_with("shortcut-") => {
                let (location, create) = match action {
                    "shortcut-desktop-on" => {
                        (crate::infra::shortcuts::ShortcutLocation::Desktop, true)
                    }
                    "shortcut-desktop-off" => {
                        (crate::infra::shortcuts::ShortcutLocation::Desktop, false)
                    }
                    "shortcut-start-menu-on" => {
                        (crate::infra::shortcuts::ShortcutLocation::StartMenu, true)
                    }
                    "shortcut-start-menu-off" => {
                        (crate::infra::shortcuts::ShortcutLocation::StartMenu, false)
                    }
                    _ => return,
                };
                Some(ControllerCommand::ShortcutLocationAction {
                    id: value,
                    location,
                    create,
                })
            }
            "open-data-folder" => Some(ControllerCommand::OpenFolder(None)),
            "focus-search" => None,
            _ => optimizer_command(action, &value),
        };
        if let Some(command) = command {
            if let Err(error) = commands.send(command) {
                if let Some(ui) = ui_weak.upgrade() {
                    ui.set_status(
                        crate::ui::copy::SEND_OPERATION_ERROR
                            .replace("{error}", &error.to_string())
                            .into(),
                    );
                }
            }
        }
    });

    let commands = runtime.sender();
    ui.on_search_store_changed(move |index| {
        let _ = commands.send(ControllerCommand::UpdateSearchStore(index));
    });

    let inline_name_state = Rc::new(RefCell::new(
        crate::ui::inline_name::InlineNameAutosave::default(),
    ));
    let field_state = Rc::new(RefCell::new(
        crate::ui::inline_game_field::InlineGameFieldAutosave::default(),
    ));
    let inline_close_requested = Rc::new(Cell::new(false));
    let inline_close_prepare_sent = Rc::new(Cell::new(false));
    let inline_close_barrier = Rc::new(RefCell::new(None));
    let pending_name = inline_name_state.clone();
    let inline_ui = ui.as_weak();
    ui.on_inline_name_edited(move |id, value| {
        let id = id.to_string();
        let result = pending_name
            .borrow_mut()
            .edit(id.clone(), value.to_string());
        if let Some(ui) = inline_ui.upgrade() {
            let (pending, error) = pending_name.borrow().view(&id);
            ui.set_inline_name_pending(pending);
            ui.set_inline_name_error(error.into());
            if result.is_err() {
                ui.set_status("El nombre no puede estar vacío.".into());
                ui.set_status_error(true);
            }
        }
    });

    let retry_name_state = inline_name_state.clone();
    let retry_name_ui = ui.as_weak();
    ui.on_inline_name_retry(move |id, value| {
        let id = id.to_string();
        let _ = retry_name_state.borrow_mut().retry(&id, value.to_string());
        if let Some(ui) = retry_name_ui.upgrade() {
            let (pending, error) = retry_name_state.borrow().view(&id);
            ui.set_inline_name_pending(pending);
            ui.set_inline_name_error(error.into());
        }
    });

    let ack_name_state = inline_name_state.clone();
    let ack_name_ui = ui.as_weak();
    ui.on_inline_name_saved(move |request_id, id, success, error| {
        let result = if success {
            Ok(())
        } else {
            Err(error.to_string())
        };
        let mut state = ack_name_state.borrow_mut();
        if !state.acknowledge(&request_id, &id, result) {
            return;
        }
        if let Some(ui) = ack_name_ui.upgrade() {
            let selected_id = ui.get_selected_id().to_string();
            let (pending, error) = state.view(&selected_id);
            ui.set_inline_name_pending(pending);
            ui.set_inline_name_error(error.into());
        }
    });

    let inline_timer_state = inline_name_state.clone();
    let inline_timer_field_state = field_state.clone();
    let removal_events = runtime.take_events();
    let inline_timer_barrier = inline_close_barrier.clone();
    let inline_timer_closing = inline_close_requested.clone();
    let inline_timer_prepare_sent = inline_close_prepare_sent.clone();
    let inline_timer_commands = runtime.sender();
    let inline_timer_close_commands = runtime.sender();
    let inline_timer_ui = ui.as_weak();
    let inline_timer = slint::Timer::default();
    inline_timer.start(
        slint::TimerMode::Repeated,
        Duration::from_millis(100),
        move || {
            let Some(ui) = inline_timer_ui.upgrade() else {
                return;
            };
            let selected_id = ui.get_selected_id().to_string();
            let mut state = inline_timer_state.borrow_mut();
            let close_ready = drain_inline_removals(
                &mut inline_timer_barrier.borrow_mut(),
                &removal_events,
                &mut state,
                &mut inline_timer_field_state.borrow_mut(),
            );
            let closing = inline_timer_closing.get();
            if let crate::ui::inline_name::InlineNameEvent::Save {
                request_id,
                id,
                value,
            } = state.tick_any(closing)
            {
                if let Err(error) = inline_timer_commands.send(ControllerCommand::EditGameField {
                    request_id: request_id.clone(),
                    id,
                    field: crate::application::inline_edit::GameField::Name,
                    value: crate::application::inline_edit::GameFieldValue::Text(value),
                }) {
                    state.send_failed(&request_id, error.to_string());
                }
            }
            let (pending, error) = state.view(&selected_id);
            ui.set_inline_name_pending(pending);
            ui.set_inline_name_error(error.into());
            drop(state);
            if close_ready {
                advance_inline_close(
                    &ui,
                    &inline_timer_closing,
                    &inline_timer_prepare_sent,
                    &inline_timer_state.borrow(),
                    &inline_timer_field_state.borrow(),
                    &inline_timer_close_commands,
                );
            }
        },
    );

    let edit_state = field_state.clone();
    let edit_ui = ui.as_weak();
    ui.on_inline_game_field_edited(move |id, field, value| {
        let field = match field {
            0 => crate::application::inline_edit::GameField::Arguments,
            1 => crate::application::inline_edit::GameField::WorkingDirectory,
            2 => crate::application::inline_edit::GameField::Cover,
            3 => crate::application::inline_edit::GameField::Icon,
            4 => crate::application::inline_edit::GameField::Environment,
            5 => crate::application::inline_edit::GameField::ProcessPriority,
            6 => crate::application::inline_edit::GameField::Executable,
            7 => crate::application::inline_edit::GameField::InstallDirectory,
            8 => crate::application::inline_edit::GameField::Notes,
            9 => crate::application::inline_edit::GameField::OpenSteamBeforeLaunch,
            _ => return,
        };
        let id = id.to_string();
        edit_state
            .borrow_mut()
            .edit(id.clone(), field, value.to_string());
        if let Some(ui) = edit_ui.upgrade() {
            publish_inline_field_state(&ui, &edit_state.borrow(), &id);
        }
    });
    let field_ack_state = field_state.clone();
    let field_ack_ui = ui.as_weak();
    ui.on_inline_game_field_saved(move |request_id, id, success, error| {
        let result = if success {
            Ok(())
        } else {
            Err(error.to_string())
        };
        let mut state = field_ack_state.borrow_mut();
        if !state.acknowledge(&request_id, &id, result) {
            return;
        }
        if let Some(ui) = field_ack_ui.upgrade() {
            let selected = ui.get_selected_id().to_string();
            publish_inline_field_state(&ui, &state, &selected);
        }
    });
    let retry_field_state = field_state.clone();
    let retry_field_ui = ui.as_weak();
    ui.on_inline_game_field_retry(move |id, field| {
        let id = id.to_string();
        let field = match field {
            0 => crate::application::inline_edit::GameField::Arguments,
            1 => crate::application::inline_edit::GameField::WorkingDirectory,
            2 => crate::application::inline_edit::GameField::Cover,
            3 => crate::application::inline_edit::GameField::Icon,
            4 => crate::application::inline_edit::GameField::Environment,
            5 => crate::application::inline_edit::GameField::ProcessPriority,
            6 => crate::application::inline_edit::GameField::Executable,
            7 => crate::application::inline_edit::GameField::InstallDirectory,
            8 => crate::application::inline_edit::GameField::Notes,
            9 => crate::application::inline_edit::GameField::OpenSteamBeforeLaunch,
            _ => return,
        };
        retry_field_state.borrow_mut().retry(&id, field);
        if let Some(ui) = retry_field_ui.upgrade() {
            publish_inline_field_state(&ui, &retry_field_state.borrow(), &id);
        }
    });
    let field_timer_state = field_state.clone();
    let field_timer_closing = inline_close_requested.clone();
    let field_timer_commands = runtime.sender();
    let field_timer_ui = ui.as_weak();
    let field_timer = slint::Timer::default();
    field_timer.start(
        slint::TimerMode::Repeated,
        Duration::from_millis(100),
        move || {
            let Some(ui) = field_timer_ui.upgrade() else {
                return;
            };
            let selected = ui.get_selected_id().to_string();
            let mut state = field_timer_state.borrow_mut();
            let closing = field_timer_closing.get();
            if let crate::ui::inline_game_field::Event::Save {
                request_id,
                id,
                field,
                value,
            } = state.tick_any(closing)
            {
                if let Err(error) = field_timer_commands.send(ControllerCommand::EditGameField {
                    request_id: request_id.clone(),
                    id,
                    field,
                    value: crate::application::inline_edit::GameFieldValue::Text(value),
                }) {
                    state.send_failed(&request_id, error.to_string());
                }
            }
            publish_inline_field_state(&ui, &state, &selected);
        },
    );

    let commands = runtime.sender();
    ui.on_tutorial_completed(move || {
        let _ = commands.send(ControllerCommand::SetTutorialCompleted(true));
    });

    let commands = runtime.sender();
    let ui_weak = ui.as_weak();
    ui.on_preferences_changed(move |section, sort, list_view, theme| {
        if let Err(error) = commands.send(ControllerCommand::UpdatePreferences {
            section,
            sort,
            list_view,
            theme,
        }) {
            if let Some(ui) = ui_weak.upgrade() {
                ui.set_status(
                    crate::ui::copy::SAVE_PREFERENCES_ERROR
                        .replace("{error}", &error.to_string())
                        .into(),
                );
            }
        }
    });

    let commands = runtime.sender();
    let ui_weak = ui.as_weak();
    ui.on_visual_preferences_changed(
        move |accent_color, use_system_accent, reduced_effects, card_size| {
            if let Err(error) = commands.send(ControllerCommand::UpdateVisualPreferences {
                accent_color: accent_color.to_string(),
                use_system_accent,
                reduced_effects,
                card_size,
            }) {
                if let Some(ui) = ui_weak.upgrade() {
                    ui.set_status(
                        crate::ui::copy::SAVE_PREFERENCES_ERROR
                            .replace("{error}", &error.to_string())
                            .into(),
                    );
                }
            }
        },
    );

    let commands = runtime.sender();
    ui.on_visible_range_changed(move |first, last| {
        let _ = commands.send(ControllerCommand::VisibleRange { first, last });
    });

    let commands = runtime.sender();
    ui.on_form_changed(move |data| {
        let _ = commands.send(ControllerCommand::FormChanged(GameForm {
            name: data.name.to_string(),
            install_dir: data.install_dir.to_string(),
            executable: data.executable.to_string(),
            args: data.arguments.to_string(),
            environment: data.environment.to_string(),
            working_dir: data.working_dir.to_string(),
            cover: data.cover.to_string(),
            icon: data.icon.to_string(),
            notes: data.notes.to_string(),
            open_steam_before_launch: data.open_steam_before_launch,
            ..GameForm::default()
        }));
    });
    let commands = runtime.sender();
    ui.on_submit_form(move || {
        let _ = commands.send(ControllerCommand::SubmitForm);
    });
    let commands = runtime.sender();
    ui.on_candidate_selected(move |path| {
        let _ = commands.send(ControllerCommand::CandidateSelected(path.to_string()));
    });
    let manual_worker = artwork_manual.clone();
    let latest = artwork_latest.clone();
    let candidate_state = artwork_candidates.clone();
    let preview_path = artwork_preview_path.clone();
    let game_id_state = artwork_game_id.clone();
    let artwork_ui = ui.as_weak();
    ui.on_artwork_search_requested(move |query| {
        latest.set(0);
        let Some(worker) = &manual_worker else {
            if let Some(ui) = artwork_ui.upgrade() {
                ui.set_artwork_message("El trabajador de búsqueda no está disponible.".into());
            }
            return;
        };
        candidate_state.borrow_mut().clear();
        *preview_path.borrow_mut() = None;
        game_id_state.set(0);
        if let Some(ui) = artwork_ui.upgrade() {
            ui.set_artwork_busy(true);
            ui.set_artwork_state(1);
            ui.set_artwork_message("".into());
            ui.set_artwork_games(Rc::new(VecModel::from(Vec::<CandidateRow>::new())).into());
            ui.set_artwork_results(Rc::new(VecModel::from(Vec::<CandidateRow>::new())).into());
            ui.set_artwork_preview_available(false);
        }
        match worker.search(query.to_string(), None) {
            Ok(operation) => latest.set(operation),
            Err(error) => {
                if let Some(ui) = artwork_ui.upgrade() {
                    ui.set_artwork_busy(false);
                    ui.set_artwork_state(3);
                    ui.set_artwork_message(error.into());
                }
            }
        }
    });
    let manual_worker = artwork_manual.clone();
    let latest = artwork_latest.clone();
    let selected_game = artwork_game_id.clone();
    let candidate_state = artwork_candidates.clone();
    let preview_path = artwork_preview_path.clone();
    let artwork_ui = ui.as_weak();
    ui.on_artwork_game_selected(move |id| {
        let Ok(id) = id.parse::<u64>() else { return };
        invalidate_artwork(&latest, &candidate_state, &preview_path);
        selected_game.set(id);
        let Some(worker) = &manual_worker else { return };
        if let Some(ui) = artwork_ui.upgrade() {
            let rows: Vec<CandidateRow> = ui
                .get_artwork_games()
                .iter()
                .map(|mut row| {
                    row.selected = row.path.as_str() == id.to_string();
                    row
                })
                .collect();
            ui.set_artwork_games(Rc::new(VecModel::from(rows)).into());
            ui.set_artwork_results(Rc::new(VecModel::from(Vec::<CandidateRow>::new())).into());
            ui.set_artwork_preview_available(false);
            ui.set_artwork_busy(true);
            ui.set_artwork_state(1);
        }
        match worker.select_game(id, None) {
            Ok(operation) => latest.set(operation),
            Err(error) => {
                if let Some(ui) = artwork_ui.upgrade() {
                    ui.set_artwork_busy(false);
                    ui.set_artwork_state(3);
                    ui.set_artwork_message(error.into());
                }
            }
        }
    });
    let manual_worker = artwork_manual.clone();
    let latest = artwork_latest.clone();
    let candidate_state = artwork_candidates.clone();
    let preview_path = artwork_preview_path.clone();
    let artwork_ui = ui.as_weak();
    ui.on_artwork_selection_changed(move |index, selected| {
        if !selected {
            return;
        }
        let Ok(index) = index.parse::<usize>() else {
            return;
        };
        let Some(candidate) = candidate_state.borrow().get(index).cloned() else {
            return;
        };
        let Some(worker) = &manual_worker else { return };
        latest.set(0);
        *preview_path.borrow_mut() = None;
        if let Some(ui) = artwork_ui.upgrade() {
            ui.set_artwork_preview_available(false);
            ui.set_artwork_busy(true);
            ui.set_artwork_results(
                Rc::new(VecModel::from(
                    ui.get_artwork_results()
                        .iter()
                        .map(|mut row| {
                            row.selected = row.path.as_str() == index.to_string();
                            row
                        })
                        .collect::<Vec<_>>(),
                ))
                .into(),
            );
        }
        match worker.preview(candidate) {
            Ok(operation) => latest.set(operation),
            Err(error) => {
                if let Some(ui) = artwork_ui.upgrade() {
                    ui.set_artwork_busy(false);
                    ui.set_artwork_state(3);
                    ui.set_artwork_message(error.into());
                }
            }
        }
    });
    let manual_worker = artwork_manual.clone();
    let artwork_ui = ui.as_weak();
    let latest = artwork_latest.clone();
    let preview_path = artwork_preview_path.clone();
    ui.on_artwork_cancel_requested(move || {
        let ui = artwork_ui.upgrade();
        cancel_artwork_preview(ui.as_ref(), &latest, &preview_path);
        if let Some(worker) = &manual_worker {
            worker.cancel();
        }
    });
    let commands = runtime.sender();
    let artwork_ui = ui.as_weak();
    let preview_path = artwork_preview_path.clone();
    let apply_owner = artwork_owner.clone();
    let latest = artwork_latest.clone();
    let candidate_state = artwork_candidates.clone();
    let manual_worker = artwork_manual.clone();
    ui.on_artwork_apply_requested(move || {
        let Some(ui) = artwork_ui.upgrade() else {
            return;
        };
        let game_id = ui.get_selected_id().to_string();
        let Some(path) = preview_path.borrow().clone() else {
            ui.set_artwork_message("Selecciona y espera la vista previa antes de aplicar.".into());
            return;
        };
        if game_id.is_empty() || game_id != *apply_owner.borrow() || ui.get_dialog() != "artwork" {
            ui.set_artwork_message("La selección actual no es válida.".into());
            return;
        }
        let confirmed = rfd::MessageDialog::new()
            .set_title("Aplicar portada")
            .set_description("¿Quieres reemplazar la portada del juego seleccionado?")
            .set_buttons(rfd::MessageButtons::YesNo)
            .show()
            == rfd::MessageDialogResult::Yes;
        if !confirmed {
            return;
        }
        if ui.get_selected_id().as_str() != game_id
            || ui.get_dialog() != "artwork"
            || *apply_owner.borrow() != game_id
            || preview_path.borrow().as_ref() != Some(&path)
        {
            ui.set_artwork_message("La selección actual no es válida.".into());
            return;
        }
        if let Err(error) = commands.send(ControllerCommand::ApplyManualArtwork { game_id, path }) {
            ui.set_artwork_message(format!("No se pudo enviar la operación: {error}").into());
            return;
        }
        invalidate_artwork(&latest, &candidate_state, &preview_path);
        apply_owner.borrow_mut().clear();
        if let Some(worker) = &manual_worker {
            worker.cancel();
        }
        ui.set_dialog("".into());
        ui.set_status("Aplicando la portada elegida…".into());
        ui.set_status_error(false);
    });
    let commands = runtime.sender();
    ui.on_import_toggled(move |id, selected| {
        let _ = commands.send(ControllerCommand::ImportToggled {
            id: id.to_string(),
            selected,
        });
    });
    let commands = runtime.sender();
    ui.on_confirm_import(move || {
        let _ = commands.send(ControllerCommand::ConfirmImport);
    });

    let timer_commands = runtime.sender();
    let ui_weak = ui.as_weak();
    let timer = slint::Timer::default();
    let mut last_search = ui.get_search().to_string();
    let mut search_changed_at = None;
    let mut last_tick = Instant::now();
    let mut last_geometry = None;
    let mut pending_geometry = None;
    let (size_slot, size_results, size_join) = size_worker();
    let timer_size_slot = size_slot.clone();
    let mut artwork_events = artwork_events;
    let timer_artwork_latest = artwork_latest.clone();
    let timer_artwork_candidates = artwork_candidates.clone();
    let timer_artwork_preview = artwork_preview_path.clone();
    let timer_artwork_owner = artwork_owner.clone();
    let mut requested_size: SizeRequest = None;
    timer.start(
        slint::TimerMode::Repeated,
        Duration::from_secs(1),
        move || {
            if let Some(ui) = ui_weak.upgrade() {
                if let Some(events) = artwork_events.as_mut() {
                    while let Ok(event) = events.try_recv() {
                        let operation = match &event {
                            crate::ui::artwork_manual::Event::Games { operation, .. }
                            | crate::ui::artwork_manual::Event::Results { operation, .. }
                            | crate::ui::artwork_manual::Event::Preview { operation, .. }
                            | crate::ui::artwork_manual::Event::Cancelled { operation } => *operation,
                        };
                        if !artwork_event_is_current(operation, timer_artwork_latest.get(), ui.get_dialog().as_str(), &timer_artwork_owner.borrow(), ui.get_selected_id().as_str()) {
                            continue;
                        }
                        match event {
                            crate::ui::artwork_manual::Event::Games { operation, result } if operation == timer_artwork_latest.get() => {
                                ui.set_artwork_busy(false);
                                match result {
                                    Ok(games) => {
                                        let rows = games.into_iter().map(|game| CandidateRow {
                                            path: game.id.to_string().into(), label: game.name.into(),
                                            score: format!("SteamGridDB · #{}", game.id).into(), selected: false,
                                        }).collect::<Vec<_>>();
                                        ui.set_artwork_games(Rc::new(VecModel::from(rows)).into());
                                        ui.set_artwork_state(if ui.get_artwork_games().row_count() == 0 { 2 } else { 0 });
                                    }
                                    Err(error) => {
                                        ui.set_artwork_state(3);
                                        ui.set_artwork_message(artwork_message(&error).into());
                                    }
                                }
                            }
                            crate::ui::artwork_manual::Event::Results { operation, result, .. } if operation == timer_artwork_latest.get() => {
                                ui.set_artwork_busy(false);
                                apply_artwork_candidates(&ui, result, &timer_artwork_candidates);
                            }
                            crate::ui::artwork_manual::Event::Preview { operation, result } if operation == timer_artwork_latest.get() => {
                                ui.set_artwork_busy(false);
                                match result {
                                    Ok(preview) => {
                                        let title = preview.path.file_name().unwrap_or_default().to_string_lossy().into_owned();
                                        *timer_artwork_preview.borrow_mut() = Some(preview.path);
                                        let pixels = slint::SharedPixelBuffer::<slint::Rgba8Pixel>::clone_from_slice(&preview.rgba, preview.width, preview.height);
                                        ui.set_artwork_preview(slint::Image::from_rgba8(pixels));
                                        ui.set_artwork_preview_title(title.into());
                                        ui.set_artwork_preview_detail("Vista previa validada en el cache local".into());
                                        ui.set_artwork_preview_available(true);
                                    }
                                    Err(error) => {
                                        *timer_artwork_preview.borrow_mut() = None;
                                        ui.set_artwork_state(3);
                                        ui.set_artwork_message(artwork_message(&error).into());
                                    }
                                }
                            }
                            crate::ui::artwork_manual::Event::Cancelled { operation } if operation == timer_artwork_latest.get() => {
                                ui.set_artwork_busy(false);
                                ui.set_artwork_state(0);
                            }
                            _ => {}
                        }
                    }
                }
                let selected_id = ui.get_selected_id().to_string();
                let current_path =
                    std::path::PathBuf::from(ui.get_detail_install_path().to_string());
                let detail_id = ui.get_detail_install_id().to_string();
                while let Ok((id, path, value)) = size_results.try_recv() {
                    if id == selected_id && id == detail_id && path == current_path {
                        ui.set_detail_size(value.into());
                    }
                }
                let current = if !selected_id.is_empty()
                    && selected_id == detail_id
                    && !current_path.as_os_str().is_empty()
                {
                    Some((selected_id, current_path))
                } else {
                    None
                };
                if current != requested_size {
                    requested_size = current.clone();
                    ui.set_detail_size("".into());
                    if let Some(request) = current {
                        if let Ok(mut pending) = timer_size_slot.0.lock() {
                            *pending = Some(request);
                            timer_size_slot.1.notify_one();
                        }
                    }
                }
                if !ui.get_loading() {
                    let size = ui.window().size().to_logical(ui.window().scale_factor());
                    let geometry = (size.width.round() as u32, size.height.round() as u32);
                    if geometry.0 >= 800 && geometry.1 >= 500 && Some(geometry) != last_geometry {
                        last_geometry = Some(geometry);
                        pending_geometry = Some((Instant::now(), geometry));
                    }
                    if let Some((changed, (width, height))) = pending_geometry {
                        if changed.elapsed() > Duration::from_millis(500) {
                            let _ = timer_commands.send(ControllerCommand::Geometry(width, height));
                            pending_geometry = None;
                        }
                    }
                }
                let current_search = ui.get_search().to_string();
                if current_search != last_search {
                    last_search.clone_from(&current_search);
                    search_changed_at = Some(Instant::now());
                }
                if search_changed_at
                    .is_some_and(|time| time.elapsed() >= Duration::from_millis(300))
                {
                    search_changed_at = None;
                    let _ = timer_commands.send(ControllerCommand::Filter(current_search));
                }
            }
            if last_tick.elapsed() >= Duration::from_secs(1) {
                last_tick = Instant::now();
                if let Some(ui) = ui_weak.upgrade() {
                    if ui.get_dialog() == "about" {
                        ui.set_private_memory(
                            crate::ui::private_memory::current_process_private_mib()
                                .map(|mib| format!("Memoria privada (commit): {mib} MiB"))
                                .unwrap_or_default()
                                .into(),
                        );
                    }
                }
                let _ = timer_commands.send(ControllerCommand::Tick);
            }
        },
    );

    let close_commands = runtime.sender();
    let close_ui = ui.as_weak();
    let close_drain = inline_close_requested.clone();
    let close_prepare_sent = inline_close_prepare_sent.clone();
    ui.window().on_close_requested(move || {
        if let Some(ui) = close_ui.upgrade() {
            close_drain.set(true);
            close_prepare_sent.set(false);
            ui.set_inline_save_closing(true);
            let _ = close_commands.send(ControllerCommand::Filter(ui.get_search().to_string()));
            let size = ui.window().size().to_logical(ui.window().scale_factor());
            let _ = close_commands.send(ControllerCommand::Geometry(
                size.width.round() as u32,
                size.height.round() as u32,
            ));
            let (ack, barrier) = mpsc::channel();
            let _ = close_commands.send(ControllerCommand::InlineCloseBarrier(ack));
            *inline_close_barrier.borrow_mut() = Some(barrier);
            return slint::CloseRequestResponse::KeepWindowShown;
        }
        slint::CloseRequestResponse::HideWindow
    });

    let result = ui.run();
    timer.stop();
    inline_timer.stop();
    if let Ok(mut pending) = size_slot.0.lock() {
        *pending = Some((String::new(), std::path::PathBuf::new()));
        size_slot.1.notify_one();
    }
    // A slow filesystem operation cannot be interrupted; do not delay shutdown.
    drop(size_join);
    runtime.shutdown();
    result
}

#[cfg(test)]
mod inline_removal_tests {
    use super::*;
    use crate::application::inline_edit::GameField;
    use crate::ui::inline_game_field::{Event, InlineGameFieldAutosave};
    use crate::ui::inline_name::{InlineNameAutosave, InlineNameEvent};

    #[test]
    fn removing_a_game_discards_only_its_inline_edits() {
        let (sender, events) = mpsc::channel();
        let (ack, barrier) = mpsc::channel();
        let mut barrier = Some(barrier);
        let mut names = InlineNameAutosave::default();
        let mut fields = InlineGameFieldAutosave::default();
        names.edit("removed".into(), "Old edit".into()).unwrap();
        let InlineNameEvent::Save { request_id, .. } = names.tick_any(true) else {
            panic!("expected an in-flight name save");
        };
        assert!(names.edit("removed".into(), " ".into()).is_err());
        names.edit("kept".into(), "Keep this edit".into()).unwrap();
        fields.edit("removed".into(), GameField::Notes, "Old notes".into());
        let Event::Save {
            request_id: field_request_id,
            ..
        } = fields.tick_any(true)
        else {
            panic!("expected an in-flight field save");
        };
        fields.send_failed(&field_request_id, "write failed".into());
        let picker = fields.begin_picker("removed", GameField::Cover);
        fields.edit("removed".into(), GameField::Arguments, "--old".into());
        fields.edit("kept".into(), GameField::Notes, "Keep these notes".into());
        assert!(names.has_error());
        assert!(fields.has_error());

        assert!(!drain_inline_removals(
            &mut barrier,
            &events,
            &mut names,
            &mut fields,
        ));
        assert!(names.has_error());
        assert!(fields.has_error());

        sender.send(UiEvent::GameRemoved("removed".into())).unwrap();
        ack.send(()).unwrap();
        assert!(drain_inline_removals(
            &mut barrier,
            &events,
            &mut names,
            &mut fields,
        ));

        assert!(!names.acknowledge(&request_id, "removed", Err("late error".into())));
        assert!(!fields.apply_picker(picker, "removed", GameField::Cover, "old.png".into()));
        assert!(!names.has_error());
        assert!(!fields.has_error());
        assert_eq!(fields.view("removed"), (false, String::new()));
        assert!(matches!(names.tick_any(true), InlineNameEvent::Save { id, .. } if id == "kept"));
        assert!(matches!(fields.tick_any(true), Event::Save { id, .. } if id == "kept"));
    }

    #[test]
    fn disconnected_close_barrier_preserves_errors_for_other_games() {
        let (sender, events) = mpsc::channel();
        let (ack, barrier) = mpsc::channel();
        let mut barrier = Some(barrier);
        let mut names = InlineNameAutosave::default();
        let mut fields = InlineGameFieldAutosave::default();
        assert!(names.edit("kept".into(), " ".into()).is_err());

        sender.send(UiEvent::GameRemoved("removed".into())).unwrap();
        drop(ack);
        assert!(drain_inline_removals(
            &mut barrier,
            &events,
            &mut names,
            &mut fields,
        ));
        assert!(barrier.is_none());
        assert!(names.has_error());
    }
}

#[cfg(test)]
mod artwork_session_tests {
    use super::{
        apply_artwork_candidates, artwork_event_is_current, cancel_artwork_preview,
        invalidate_artwork,
    };
    use crate::infra::artwork::{Artwork, ArtworkKind};
    use crate::ui::artwork_manual::Candidate;
    use crate::ui::MainWindow;
    use slint::platform::software_renderer::{MinimalSoftwareWindow, RepaintBufferType};
    use slint::platform::{Platform, PlatformError, WindowAdapter};
    use slint::{Model, VecModel};
    use std::cell::{Cell, RefCell};
    use std::path::PathBuf;
    use std::rc::Rc;

    struct TestPlatform(Rc<MinimalSoftwareWindow>);

    impl Platform for TestPlatform {
        fn create_window_adapter(&self) -> Result<Rc<dyn WindowAdapter>, PlatformError> {
            Ok(self.0.clone())
        }
    }

    #[test]
    fn cancelling_preview_preserves_selectable_results() {
        let window = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
        slint::platform::set_platform(Box::new(TestPlatform(window))).unwrap();
        let ui = MainWindow::new().unwrap();
        let candidate = Candidate {
            index: 0,
            artwork: Artwork {
                kind: ArtworkKind::Grid,
                url: "https://example.com/cover.png".into(),
                score: 1,
                width: 600,
                height: 900,
            },
        };
        let candidates = Rc::new(RefCell::new(Vec::new()));
        apply_artwork_candidates(&ui, Ok(vec![candidate.clone()]), &candidates);
        let mut row = ui.get_artwork_results().row_data(0).unwrap();
        row.selected = true;
        ui.set_artwork_results(Rc::new(VecModel::from(vec![row])).into());
        ui.set_artwork_busy(true);
        ui.set_artwork_preview_available(true);
        let latest = Cell::new(42);
        let preview = RefCell::new(Some(PathBuf::from("anterior.png")));

        cancel_artwork_preview(Some(&ui), &latest, &preview);

        assert_eq!(latest.get(), 0);
        assert!(preview.borrow().is_none());
        assert!(!ui.get_artwork_busy());
        assert!(!ui.get_artwork_preview_available());
        let row = ui.get_artwork_results().row_data(0).unwrap();
        assert!(!row.selected);
        let index = row.path.parse::<usize>().unwrap();
        assert_eq!(candidates.borrow().get(index), Some(&candidate));
        assert!(!artwork_event_is_current(
            42,
            latest.get(),
            "artwork",
            "a",
            "a"
        ));
    }

    #[test]
    fn closing_and_reopening_rejects_old_events_and_clears_preview() {
        let latest = Cell::new(7);
        let candidates = RefCell::new(Vec::new());
        let preview = RefCell::new(Some(PathBuf::from("anterior.png")));
        assert!(artwork_event_is_current(
            7,
            latest.get(),
            "artwork",
            "a",
            "a"
        ));
        invalidate_artwork(&latest, &candidates, &preview);
        assert!(preview.borrow().is_none());
        assert!(!artwork_event_is_current(
            7,
            latest.get(),
            "artwork",
            "b",
            "b"
        ));
        latest.set(8);
        assert!(!artwork_event_is_current(
            7,
            latest.get(),
            "artwork",
            "b",
            "b"
        ));
        assert!(!artwork_event_is_current(
            8,
            latest.get(),
            "artwork",
            "a",
            "b"
        ));
        assert!(!artwork_event_is_current(8, latest.get(), "", "b", "b"));
        assert!(artwork_event_is_current(
            8,
            latest.get(),
            "artwork",
            "b",
            "b"
        ));
    }
}
