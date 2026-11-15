use crate::ui::controller_worker::ControllerCommand;
use crate::ui::game_form::GameForm;
use crate::ui::runtime::UiRuntime;
use crate::ui::{CandidateRow, FormData, ImportRow, MainWindow, Texts};
use slint::{ComponentHandle, VecModel};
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

enum LogTask {
    PreviousCrash,
    Action(String, i32),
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
    ui.set_status(crate::ui::copy::LOADING.into());
    ui.set_log_level(crate::diagnostics::log_level());
    let texts = ui.global::<Texts>();
    let logs_error_title = texts.get_logs_error_title().to_string();
    let logs_error_message = texts.get_logs_error_message().to_string();
    let logs_copied_message = texts.get_logs_copied_message().to_string();
    let clear_logs_title = texts.get_clear_logs_title().to_string();
    let clear_logs_message = texts.get_clear_logs_message().to_string();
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

    let runtime = match UiRuntime::start(ui.as_weak()) {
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
            "confirm-remove" => Some(ControllerCommand::Remove(value)),
            "retry-load" => Some(ControllerCommand::RetryLoad),
            "retry-save" => Some(ControllerCommand::RetrySave),
            "search" => None,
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
            "pick-icon" => Some(ControllerCommand::RequestDialog {
                purpose: crate::ui::dialogs::DialogPurpose::Icon,
                title: title_icon.clone(),
                target: String::new(),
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
            action if action.starts_with("optibep-") => {
                let mut parts = action[8..].split(':');
                let operation = parts.next().unwrap_or_default().to_owned();
                let variant = parts
                    .next()
                    .and_then(|value| value.parse().ok())
                    .unwrap_or(0);
                if operation == "variant" {
                    Some(ControllerCommand::OptiBepVariantSelected { id: value, variant })
                } else {
                    Some(ControllerCommand::OptiBep {
                        id: value,
                        action: operation,
                        variant,
                    })
                }
            }
            "create-shortcuts" => Some(ControllerCommand::ShortcutAction {
                id: value,
                remove: false,
            }),
            "remove-shortcuts" => Some(ControllerCommand::ShortcutAction {
                id: value,
                remove: true,
            }),
            "open-data-folder" => Some(ControllerCommand::OpenFolder(None)),
            "focus-search" => None,
            _ => None,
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
    let mut requested_size: SizeRequest = None;
    timer.start(
        slint::TimerMode::Repeated,
        Duration::from_secs(1),
        move || {
            if let Some(ui) = ui_weak.upgrade() {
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
    ui.window().on_close_requested(move || {
        if let Some(ui) = close_ui.upgrade() {
            let _ = close_commands.send(ControllerCommand::Filter(ui.get_search().to_string()));
            let size = ui.window().size().to_logical(ui.window().scale_factor());
            let _ = close_commands.send(ControllerCommand::Geometry(
                size.width.round() as u32,
                size.height.round() as u32,
            ));
        }
        if close_commands
            .send(ControllerCommand::PrepareClose)
            .is_err()
        {
            slint::CloseRequestResponse::HideWindow
        } else {
            slint::CloseRequestResponse::KeepWindowShown
        }
    });

    let result = ui.run();
    timer.stop();
    if let Ok(mut pending) = size_slot.0.lock() {
        *pending = Some((String::new(), std::path::PathBuf::new()));
        size_slot.1.notify_one();
    }
    // A slow filesystem operation cannot be interrupted; do not delay shutdown.
    drop(size_join);
    runtime.shutdown();
    result
}
