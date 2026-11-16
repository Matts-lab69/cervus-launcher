use crate::application::controller::AppController;
use crate::application::ports::LibraryStore;
use crate::application::scanner;
use crate::domain::game::normalized_path;
use crate::domain::ids::GameId;
use crate::ui::controller_worker::{ControllerCommand as Command, TaskResult};
use crate::ui::dialogs::{DialogAdapter, DialogPurpose};
use crate::ui::workflows::{ImportPresentation, WorkflowState};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc};

pub struct UiEngine {
    pub controller: AppController,
    pub workflow: WorkflowState,
    pub launch_errors: HashMap<String, String>,
    pub data_dir: PathBuf,
    store: Arc<dyn LibraryStore>,
    sender: mpsc::Sender<Command>,
    dialogs: DialogAdapter,
    launch_tokens: HashMap<String, Arc<AtomicBool>>,
    optibep_operations: HashMap<String, String>,
    optibep_installed: HashMap<String, bool>,
    optibep_variants: HashMap<String, i32>,
    optibep_suggestions: HashMap<String, String>,
    optibep_detected_variants: HashMap<String, Option<i32>>,
    unity_detected: HashMap<String, Option<bool>>,
    optibep_protected: std::collections::HashSet<String>,
    optibep_detection_inflight: std::collections::HashSet<String>,
    optibep_detection_target: Option<String>,
    optibep_detection_generation: u64,
    unreal_operations: std::collections::HashSet<String>,
    unreal_status: HashMap<String, String>,
    unreal_anticheat: HashMap<String, bool>,
    unreal_detected: HashMap<String, Option<bool>>,
    unreal_detection_inflight: std::collections::HashSet<String>,
}

impl UiEngine {
    pub fn launching(&self) -> bool {
        !self.launch_tokens.is_empty()
    }
    pub fn optibep_busy(&self, id: &str) -> bool {
        self.optibep_operations.contains_key(id)
    }
    pub fn unreal_busy(&self, id: &str) -> bool {
        self.unreal_operations.contains(id)
    }
    pub fn has_active_mutations(&self) -> bool {
        !self.optibep_operations.is_empty() || !self.unreal_operations.is_empty()
    }
    pub fn unreal_status(&self, id: &str) -> &str {
        self.unreal_status
            .get(id)
            .map(String::as_str)
            .unwrap_or("Experimental · selección manual requerida")
    }
    pub fn unreal_anticheat_active(&self, id: &str) -> bool {
        self.unreal_anticheat.get(id).copied().unwrap_or(false)
    }
    pub fn optibep_installed(&self, id: &str) -> bool {
        self.optibep_installed.get(id).copied().unwrap_or(false)
    }
    pub fn show_optibep(&self, id: &str) -> bool {
        self.optibep_installed(id) || self.unity_detected.get(id).copied().flatten() != Some(false)
    }
    pub fn show_unreal(&self, id: &str) -> bool {
        unreal_recovery_present(&self.data_dir, id)
            || self.unreal_detected.get(id).copied().flatten() != Some(false)
    }
    pub fn optibep_enabled(&self, id: &str) -> bool {
        cfg!(windows) && self.optibep_installed(id)
    }
    pub fn optibep_can_install(&self, id: &str) -> bool {
        cfg!(windows)
            && !self.optibep_installed(id)
            && !self.optibep_protected.contains(id)
            && self
                .optibep_detected_variants
                .get(id)
                .copied()
                .flatten()
                .is_some()
    }
    pub fn optibep_variant(&self, id: &str) -> i32 {
        self.optibep_variants.get(id).copied().unwrap_or(0)
    }
    pub fn optibep_suggestion(&self, id: &str) -> &str {
        self.optibep_suggestions
            .get(id)
            .map(String::as_str)
            .unwrap_or("")
    }
    pub fn cancel_launch(&mut self) {
        for token in self.launch_tokens.values() {
            token.store(true, Ordering::Release);
        }
    }
    pub fn new(
        controller: AppController,
        store: Arc<dyn LibraryStore>,
        data_dir: PathBuf,
        sender: mpsc::Sender<Command>,
    ) -> Self {
        Self {
            controller,
            store,
            data_dir,
            sender,
            workflow: WorkflowState::default(),
            launch_errors: HashMap::new(),
            dialogs: DialogAdapter::default(),
            launch_tokens: HashMap::new(),
            optibep_operations: HashMap::new(),
            optibep_installed: HashMap::new(),
            optibep_variants: HashMap::new(),
            optibep_suggestions: HashMap::new(),
            optibep_detected_variants: HashMap::new(),
            unity_detected: HashMap::new(),
            optibep_protected: std::collections::HashSet::new(),
            optibep_detection_inflight: std::collections::HashSet::new(),
            optibep_detection_target: None,
            optibep_detection_generation: 0,
            unreal_operations: std::collections::HashSet::new(),
            unreal_status: HashMap::new(),
            unreal_anticheat: HashMap::new(),
            unreal_detected: HashMap::new(),
            unreal_detection_inflight: std::collections::HashSet::new(),
        }
    }

    /// Return true only after a requested close has safely checkpointed state.
    pub fn handle(&mut self, command: Command) -> bool {
        let result = match command {
            Command::BeginAdd => {
                self.workflow.begin_add();
                self.validate();
                Ok(())
            }
            Command::BeginEdit(id) => self.begin_edit(&id),
            Command::FormChanged(form) => {
                self.workflow.change_form(form);
                self.validate();
                Ok(())
            }
            Command::CandidateSelected(path) => {
                self.workflow.choose_candidate(&path);
                self.validate();
                Ok(())
            }
            Command::SubmitForm => self.submit(),
            Command::RequestDialog {
                purpose,
                title,
                target,
            } => self.pick(purpose, title, target),
            Command::TaskCompleted(generation, task) => {
                if generation != self.workflow.generation {
                    return false;
                }
                self.workflow.busy = false;
                self.finish_task(task)
            }
            Command::ImportToggled { id, selected } => {
                self.workflow.toggle_import(&id, selected);
                Ok(())
            }
            Command::ConfirmImport => self.import_selected(),
            Command::DiscoverSteam => {
                self.workflow.generation = self.workflow.generation.wrapping_add(1);
                self.workflow.dialog = "steam-import".into();
                self.workflow.imports.clear();
                self.workflow.import_presentation = ImportPresentation::Searching;
                #[cfg(not(windows))]
                {
                    self.workflow.busy = false;
                    self.workflow.import_summary = crate::ui::copy::STEAM_UNAVAILABLE_LINUX.into();
                    self.workflow.import_presentation = ImportPresentation::Unavailable;
                    return false;
                }
                #[cfg(windows)]
                self.start_task(|| match crate::infra::steam::steam_path() {
                    Ok(root) => TaskResult::Steam(
                        crate::infra::steam::discover_from_root(&root)
                            .map_err(|error| error.to_string()),
                    ),
                    Err(crate::infra::errors::InfraError::NotFound(_)) => {
                        TaskResult::SteamNotInstalled
                    }
                    Err(error) => TaskResult::Steam(Err(error.to_string())),
                })
            }
            Command::CancelWorkflow => {
                self.workflow.cancel();
                Ok(())
            }
            Command::ShowDialog(dialog) => {
                self.workflow.dialog = dialog;
                self.workflow.import_presentation = ImportPresentation::None;
                Ok(())
            }
            Command::RetryLoad => {
                self.controller.retry_load();
                return false;
            }
            Command::RetrySave => {
                if self.controller.has_pending_writes()
                    && self.controller.snapshot().status.is_some()
                {
                    self.controller.checkpoint();
                }
                return false;
            }
            Command::Select(selected) => self.controller.select(selected),
            Command::ArtworkReady(id, expected_name, files) => {
                let snapshot = self.controller.snapshot();
                let Some(mut game) = snapshot
                    .library
                    .and_then(|library| library.find(&id).cloned())
                else {
                    return false;
                };
                if game.name != expected_name {
                    return false;
                }
                for (kind, path) in files {
                    match kind {
                        crate::infra::artwork::ArtworkKind::Grid if game.cover.is_none() => {
                            game.cover = Some(path)
                        }
                        crate::infra::artwork::ArtworkKind::Hero if game.banner.is_none() => {
                            game.banner = Some(path)
                        }
                        crate::infra::artwork::ArtworkKind::Icon if game.icon.is_none() => {
                            game.icon = Some(path)
                        }
                        _ => {}
                    }
                }
                self.controller.edit(game)
            }
            Command::ApplyManualArtwork { game_id, path } => {
                let snapshot = self.controller.snapshot();
                if snapshot.config.selected_game.as_deref() != Some(game_id.as_str()) {
                    self.controller
                        .report_result(Err("La selección cambió; no se aplicó la portada.".into()));
                    return false;
                }
                let Ok(id) = GameId::parse(&game_id) else {
                    return false;
                };
                let cache = self.data_dir.join("cache").join("artwork-manual");
                let canonical_cache = match cache.canonicalize() {
                    Ok(path) => path,
                    Err(error) => {
                        self.controller.report_result(Err(format!(
                            "No se pudo validar el cache de portadas: {error}"
                        )));
                        return false;
                    }
                };
                let canonical_path = match path.canonicalize() {
                    Ok(path) if path.starts_with(&canonical_cache) && path.is_file() => path,
                    _ => {
                        self.controller.report_result(Err(
                            "La imagen seleccionada no pertenece al cache de portadas.".into(),
                        ));
                        return false;
                    }
                };
                match std::fs::symlink_metadata(&canonical_path) {
                    Ok(metadata)
                        if metadata.is_file()
                            && !is_link_or_reparse(&metadata)
                            && metadata.len() > 0
                            && metadata.len() <= 16 * 1024 * 1024 => {}
                    _ => {
                        self.controller.report_result(Err(
                            "El archivo de portada no es seguro o supera el límite.".into(),
                        ));
                        return false;
                    }
                }
                let mut signature = [0u8; 8];
                let signature_len = std::fs::File::open(&canonical_path)
                    .and_then(|mut file| std::io::Read::read(&mut file, &mut signature))
                    .unwrap_or_default();
                let signature = &signature[..signature_len];
                let valid_image = signature.starts_with(b"\x89PNG\r\n\x1a\n")
                    || signature.starts_with(b"\xff\xd8\xff");
                if !valid_image {
                    self.controller.report_result(Err(
                        "El archivo elegido no es una imagen PNG o JPEG válida.".into(),
                    ));
                    return false;
                }
                let Some(mut game) = snapshot
                    .library
                    .and_then(|library| library.find(&id).cloned())
                else {
                    return false;
                };
                if snapshot.config.selected_game.as_deref() != Some(game_id.as_str()) {
                    return false;
                }
                game.cover = Some(canonical_path);
                self.controller.edit(game)
            }
            Command::Filter(filter) => self.controller.set_filter(filter),
            Command::Add(game) => self.controller.add(game).map(|_| ()),
            Command::Edit(game) => self.controller.edit(game),
            Command::Remove(value) => self.remove(&value),
            Command::ToggleFavorite(value) => {
                parse_id(&value).and_then(|id| self.controller.toggle_favorite(&id).map(|_| ()))
            }
            Command::UpdateConfig(config) => self.controller.update_config(config),
            Command::UpdateSearchStore(index) => {
                let mut config = self.controller.snapshot().config;
                config.search_store = match index {
                    1 => crate::application::config::SearchStore::Epic,
                    2 => crate::application::config::SearchStore::Gog,
                    3 => crate::application::config::SearchStore::Amazon,
                    4 => crate::application::config::SearchStore::Itch,
                    _ => crate::application::config::SearchStore::Steam,
                };
                self.controller.update_config(config)
            }
            Command::SetTutorialCompleted(completed) => {
                let mut config = self.controller.snapshot().config;
                config.tutorial_completed = completed;
                self.controller.update_config(config)
            }
            Command::UpdatePreferences {
                section,
                sort,
                list_view,
                theme,
            } => {
                let config = crate::ui::view::config_from_preferences(
                    &self.controller.snapshot().config,
                    section,
                    sort,
                    list_view,
                    theme,
                );
                self.controller.update_config(config)
            }
            Command::UpdateVisualPreferences {
                accent_color,
                use_system_accent,
                reduced_effects,
                card_size,
            } => {
                let config = crate::ui::visual_preferences::update_config(
                    &self.controller.snapshot().config,
                    accent_color,
                    use_system_accent,
                    reduced_effects,
                    card_size,
                );
                self.controller.update_config(config)
            }
            Command::VisibleRange { .. } => return false,
            Command::Geometry(width, height) => {
                let mut config = self.controller.snapshot().config;
                config.window_width = width.max(800);
                config.window_height = height.max(500);
                self.controller.update_config(config)
            }
            Command::Launch(value) => {
                if self.unreal_busy(&value) {
                    self.controller.report_result(Err(
                        "Espera a que termine Unreal Optimizer antes de iniciar el juego.".into(),
                    ));
                    return false;
                }
                if self.optibep_busy(&value) {
                    self.controller.report_result(Err(
                        "Espera a que termine la operación de OptiBep antes de iniciar el juego."
                            .into(),
                    ));
                    return false;
                }
                if self.launch_tokens.contains_key(&value) {
                    self.controller
                        .report_result(Err("El juego ya se está iniciando".into()));
                    return false;
                }
                let Ok(id) = parse_id(&value) else {
                    return false;
                };
                let (game, launcher) = match self.controller.launch_job(&id) {
                    Ok(job) => job,
                    Err(error) => {
                        self.controller.report_result(Err(error));
                        return false;
                    }
                };
                if !game.open_steam_before_launch {
                    let result = self.controller.launch(&id);
                    if let Err(error) = &result {
                        self.launch_errors.insert(value.clone(), error.clone());
                    } else {
                        self.launch_errors.remove(&value);
                    }
                    if result.is_err() {
                        self.controller.report_result(result);
                    }
                    return false;
                }
                let token = Arc::new(AtomicBool::new(false));
                self.launch_tokens.insert(value.clone(), token.clone());
                let launch_id = value.clone();
                let sender = self.sender.clone();
                let spawned = std::thread::Builder::new()
                    .name("cervus-steam-launch".into())
                    .spawn(move || {
                        let result = launcher
                            .launch_with_cancel(&game, token)
                            .map_err(|error| error.to_string());
                        let _ = sender.send(Command::LaunchCompleted(value, result));
                    });
                if let Err(error) = spawned {
                    self.launch_tokens.remove(&launch_id);
                    self.controller.report_result(Err(error.to_string()));
                    return false;
                }
                self.controller.report_result(Ok(()));
                return false;
            }
            Command::CancelLaunch(value) => {
                if value.is_empty() {
                    self.cancel_launch();
                } else if let Some(token) = self.launch_tokens.get(&value) {
                    token.store(true, Ordering::Release);
                }
                return false;
            }
            Command::LaunchCompleted(value, result) => {
                self.launch_tokens.remove(&value);
                let result =
                    parse_id(&value).and_then(|id| self.controller.complete_launch(&id, result));
                if let Err(error) = &result {
                    self.launch_errors.insert(value, error.clone());
                    self.controller.report_result(Err(error.clone()));
                } else {
                    self.launch_errors.remove(&value);
                }
                return false;
            }
            Command::OptiBep {
                id,
                action,
                variant,
            } => self.begin_optibep(&id, &action, variant),
            Command::OptiBepCompleted { id, action, result } => {
                self.optibep_operations.remove(&id);
                if result.is_ok() {
                    self.optibep_installed
                        .insert(id.clone(), action == "install");
                }
                // A failed transaction can leave a recovery journal behind.
                self.optibep_suggestions.remove(&id);
                self.optibep_detected_variants.remove(&id);
                self.optibep_detection_generation =
                    self.optibep_detection_generation.wrapping_add(1);
                self.optibep_detection_inflight.remove(&id);
                self.controller.report_result(result);
                return false;
            }
            Command::OptiBepDetectionCompleted {
                id,
                generation,
                suggestion,
                installed,
                detected_variant,
                protected,
                unity_detected,
            } => {
                self.optibep_detection_inflight.remove(&id);
                let selected = self
                    .controller
                    .snapshot()
                    .config
                    .selected_game
                    .unwrap_or_default();
                if self.optibep_detection_target.as_deref() == Some(id.as_str())
                    && selected == id
                    && self.optibep_detection_generation == generation
                {
                    self.optibep_suggestions.insert(id.clone(), suggestion);
                    self.optibep_installed.insert(id.clone(), installed);
                    self.optibep_detected_variants
                        .insert(id.clone(), detected_variant);
                    self.unity_detected.insert(id.clone(), unity_detected);
                    if protected {
                        self.optibep_protected.insert(id.clone());
                    } else {
                        self.optibep_protected.remove(&id);
                    }
                    if let Some(variant) = detected_variant {
                        self.optibep_variants.insert(id, variant);
                    }
                }
                return false;
            }
            Command::OptiBepVariantSelected { id, variant } => {
                if (0..=3).contains(&variant)
                    && self.optibep_detected_variants.get(&id).copied().flatten() == Some(variant)
                {
                    self.optibep_variants.insert(id, variant);
                }
                return false;
            }
            Command::UnrealOptimizer {
                id,
                action,
                profile,
                read_only,
                confirmed_anticheat,
            } => self.begin_unreal(id, action, profile, read_only, confirmed_anticheat),
            Command::UnrealConfigPicked {
                id,
                action,
                profile,
                read_only,
                confirmed_anticheat,
                path,
            } => self.start_unreal_operation(
                id,
                action,
                profile,
                read_only,
                confirmed_anticheat,
                path,
            ),
            Command::UnrealOptimizerCompleted {
                id,
                status,
                success,
            } => {
                self.unreal_operations.remove(&id);
                self.unreal_status.insert(id, status.clone());
                self.controller
                    .report_result(if success { Ok(()) } else { Err(status) });
                return false;
            }
            Command::UnrealDetectionCompleted {
                id,
                anticheat,
                status,
                unreal_detected,
            } => {
                self.unreal_detection_inflight.remove(&id);
                self.unreal_anticheat.insert(id.clone(), anticheat);
                self.unreal_status.insert(id.clone(), status);
                self.unreal_detected.insert(id, unreal_detected);
                return false;
            }
            Command::Stop(value) => {
                let result = parse_id(&value).and_then(|id| self.controller.stop(&id));
                match &result {
                    Ok(()) => {
                        self.launch_errors.remove(&value);
                    }
                    Err(error) => {
                        self.launch_errors.insert(value, error.clone());
                    }
                }
                result
            }
            Command::OpenFolder(id) => self.open_folder(id.as_deref()),
            Command::ShortcutAction { id, remove } => {
                let snapshot = self.controller.snapshot();
                let Some(game) = snapshot.library.as_ref().and_then(|library| {
                    GameId::parse(&id)
                        .ok()
                        .and_then(|game_id| library.find(&game_id))
                }) else {
                    return false;
                };
                let result = crate::ui::shortcut_actions::execute(game, remove);
                tracing::info!(
                    operation = "shortcuts",
                    success = result.is_ok(),
                    remove,
                    "Shortcut operation completed"
                );
                self.controller.report_result(result.map(|_| ()));
                return false;
            }
            Command::OpenSearch(id) => {
                let snapshot = self.controller.snapshot();
                let Some(game) = snapshot.library.as_ref().and_then(|library| {
                    GameId::parse(&id)
                        .ok()
                        .and_then(|game_id| library.find(&game_id))
                }) else {
                    return false;
                };
                let name = game.name.clone();
                let store = snapshot.config.search_store;
                self.start_task(move || {
                    TaskResult::WebSearch(crate::infra::web_search::open_search(store, &name))
                })
            }
            Command::Tick => {
                self.controller.tick();
                return false;
            }
            Command::PrepareClose => {
                if self.has_active_mutations() {
                    Err("Espera a que finalicen las operaciones de OptiBep y Unreal Optimizer antes de cerrar.".into())
                } else if self.launching() {
                    self.cancel_launch();
                    self.controller.checkpoint();
                    if !self.controller.has_pending_writes() {
                        return true;
                    }
                    return false;
                } else if self.workflow.busy {
                    Err(crate::ui::copy::WAIT_OPERATION_OR_CANCEL.into())
                } else {
                    self.controller.checkpoint();
                    if !self.controller.has_pending_writes() {
                        return true;
                    }
                    return false;
                }
            }
            Command::Shutdown => {
                if self.has_active_mutations() {
                    self.controller.report_result(Err(
                        "No se puede cerrar durante una operación de OptiBep o Unreal Optimizer."
                            .into(),
                    ));
                    return false;
                }
                self.cancel_launch();
                self.controller.shutdown();
                return false;
            }
        };
        if let Err(error) = &result {
            if matches!(
                self.workflow.dialog.as_str(),
                "folder-import" | "steam-import"
            ) {
                self.workflow.import_summary = error.clone();
                self.workflow.import_presentation = ImportPresentation::Unavailable;
            }
            if matches!(self.workflow.dialog.as_str(), "add" | "edit") {
                self.workflow.form_error = error.clone();
            }
        }
        self.controller.report_result(result);
        false
    }

    fn begin_unreal(
        &mut self,
        id: String,
        action: String,
        profile: i32,
        read_only: bool,
        confirmed_anticheat: bool,
    ) -> Result<(), String> {
        if !cfg!(windows) {
            return Err("Unreal Optimizer solo está disponible en Windows.".into());
        }
        if action != "apply" && action != "restore" {
            return Err("Operación Unreal no válida.".into());
        }
        let game_id = parse_id(&id)?;
        self.ensure_no_mutating_operation(&id)?;
        let snapshot = self.controller.snapshot();
        if snapshot.running.contains(&game_id) || self.launch_tokens.contains_key(&id) {
            return Err("El juego está activo o iniciándose.".into());
        }
        let game_name = snapshot
            .library
            .and_then(|library| library.find(&game_id).cloned())
            .ok_or(crate::ui::copy::GAME_NOT_FOUND)?
            .name;
        if !self.unreal_operations.insert(id.clone()) {
            return Err("Ya hay una operación Unreal en curso.".into());
        }
        self.unreal_status.insert(
            id.clone(),
            "Selecciona explícitamente GameUserSettings.ini".into(),
        );
        let dialog = match self.dialogs.request(
            DialogPurpose::UnrealConfig,
            "Selecciona GameUserSettings.ini".into(),
        ) {
            Ok(dialog) => dialog,
            Err(error) => {
                self.unreal_operations.remove(&id);
                return Err(format!("No se pudo abrir el selector: {error:?}"));
            }
        };
        let sender = self.sender.clone();
        let selected_id = id.clone();
        let result = std::thread::Builder::new()
            .name("cervus-unreal-picker".into())
            .spawn(move || {
                let picked = dialog
                    .receiver
                    .recv()
                    .map_err(|error| error.to_string())
                    .and_then(|result| result.map_err(|error| format!("{error:?}")));
                match picked {
                    Ok(Some(path)) => {
                        let description = format!(
                            "Juego: {game_name}\nArchivo seleccionado: {}\n\nSe modificará solo este archivo. Confirma que pertenece a este juego.",
                            path.display()
                        );
                        let confirmed = rfd::MessageDialog::new()
                            .set_title("Confirmar archivo de configuración")
                            .set_description(description)
                            .set_buttons(rfd::MessageButtons::YesNo)
                            .show() == rfd::MessageDialogResult::Yes;
                        if !confirmed {
                            let _ = sender.send(Command::UnrealOptimizerCompleted {
                                id: selected_id,
                                status: "Operación cancelada; no se modificó ningún archivo".into(),
                                success: false,
                            });
                            return;
                        }
                        let _ = sender.send(Command::UnrealConfigPicked {
                            id: selected_id,
                            action,
                            profile,
                            read_only,
                            confirmed_anticheat,
                            path,
                        });
                    }
                    Ok(None) => {
                        let _ = sender.send(Command::UnrealOptimizerCompleted {
                            id: selected_id,
                            status: "Selección cancelada".into(),
                            success: false,
                        });
                    }
                    Err(error) => {
                        let _ = sender.send(Command::UnrealOptimizerCompleted {
                            id: selected_id,
                            status: error,
                            success: false,
                        });
                    }
                }
            });
        if let Err(error) = result {
            self.unreal_operations.remove(&id);
            return Err(error.to_string());
        }
        Ok(())
    }

    fn start_unreal_operation(
        &mut self,
        id: String,
        action: String,
        profile: i32,
        read_only: bool,
        confirmed_anticheat: bool,
        target: PathBuf,
    ) -> Result<(), String> {
        let result = self.start_unreal_operation_inner(
            id.clone(),
            action,
            profile,
            read_only,
            confirmed_anticheat,
            target,
        );
        if result.is_err() {
            self.unreal_operations.remove(&id);
        }
        result
    }

    fn start_unreal_operation_inner(
        &mut self,
        id: String,
        action: String,
        profile: i32,
        read_only: bool,
        confirmed_anticheat: bool,
        target: PathBuf,
    ) -> Result<(), String> {
        if !is_game_user_settings(&target) {
            self.unreal_operations.remove(&id);
            return Err(
                "Debes seleccionar un archivo llamado exactamente GameUserSettings.ini.".into(),
            );
        }
        let game_id = parse_id(&id)?;
        let snapshot = self.controller.snapshot();
        if snapshot.running.contains(&game_id) || self.launch_tokens.contains_key(&id) {
            self.unreal_operations.remove(&id);
            return Err("El juego está activo o iniciándose.".into());
        }
        let game = snapshot
            .library
            .and_then(|library| library.find(&game_id).cloned())
            .ok_or(crate::ui::copy::GAME_NOT_FOUND)?;
        let journal = self.data_dir.join("unreal-optimizer").join(&id);
        #[cfg(not(windows))]
        let _ = (
            &action,
            profile,
            read_only,
            confirmed_anticheat,
            &game,
            &journal,
        );
        let sender = self.sender.clone();
        let operation_id = id.clone();
        std::thread::Builder::new()
            .name("cervus-unreal-worker".into())
            .spawn(move || {
                let result = (|| -> Result<(), String> {
                    #[cfg(not(windows))]
                    return Err("Unreal Optimizer solo está disponible en Windows.".into());
                    #[cfg(windows)]
                    {
                        use crate::infra::unreal_optimizer::ScalabilityProfile as Profile;
                        if crate::infra::optibep_process::executable_is_running(&game.executable)
                            .map_err(|e| e.to_string())?
                        {
                            return Err("El proceso del juego sigue activo.".into());
                        }
                        if action == "apply" {
                            let detection =
                                crate::infra::unreal_detection::detect_unreal_in_directory(
                                    &game.install_dir,
                                )
                                .map_err(|e| e.to_string())?;
                            if !detection.is_unreal() {
                                return Err("No se confirmó que el juego use Unreal Engine.".into());
                            }
                            if !detection.anti_cheats.is_empty() && !confirmed_anticheat {
                                return Err(
                                    "Anticheat detectado; confirma explícitamente para continuar."
                                        .into(),
                                );
                            }
                            let profile = match profile {
                                0 => Profile::LOW,
                                1 => Profile::BALANCED,
                                _ => Profile::HIGH,
                            };
                            crate::infra::unreal_optimizer::apply_with_read_only(
                                &target, &journal, profile, false, false, read_only,
                            )
                            .map_err(|e| e.to_string())
                        } else {
                            crate::infra::unreal_optimizer::restore_profile(
                                &target, &journal, false,
                            )
                            .map_err(|e| e.to_string())
                        }
                    }
                })();
                let status = result
                    .as_ref()
                    .map(|_| "Operación completada".to_owned())
                    .unwrap_or_else(Clone::clone);
                let _ = sender.send(Command::UnrealOptimizerCompleted {
                    id: operation_id,
                    status,
                    success: result.is_ok(),
                });
            })
            .map_err(|error| {
                self.unreal_operations.remove(&id);
                error.to_string()
            })?;
        Ok(())
    }

    fn begin_optibep(&mut self, value: &str, action: &str, variant: i32) -> Result<(), String> {
        if cfg!(not(windows)) {
            return Err("OptiBep solo está disponible en Windows.".into());
        }
        if action != "install" && action != "uninstall" {
            return Err("Operación OptiBep no válida.".into());
        }
        let id = parse_id(value)?;
        self.ensure_no_mutating_operation(value)?;
        let snapshot = self.controller.snapshot();
        if snapshot.running.iter().any(|running| running == &id) {
            return Err("No se puede modificar OptiBep mientras el juego está activo.".into());
        }
        if self.launch_tokens.contains_key(value) {
            return Err(
                "Espera a que finalice el inicio de Steam antes de modificar OptiBep.".into(),
            );
        }
        let game = snapshot
            .library
            .and_then(|library| library.find(&id).cloned())
            .ok_or(crate::ui::copy::GAME_NOT_FOUND)?;
        let has_journal = has_install_journal(&game.executable);
        if action == "install" {
            if self.optibep_protected.contains(value) {
                return Err("Instalación protegida: posible anticheat o Game Pass.".into());
            }
            let detected = self.optibep_detected_variants.get(value).copied().flatten();
            if detected.is_none() || detected != Some(variant) {
                return Err("No se puede instalar sin detectar Unity, backend, arquitectura y la variante exacta.".into());
            }
        } else if !has_journal {
            return Err("No hay journal de OptiBep para recuperar o desinstalar.".into());
        }
        let executable = game.executable;
        #[cfg(not(windows))]
        let _ = (&executable, variant);
        let sender = self.sender.clone();
        self.optibep_operations
            .insert(value.to_owned(), action.to_owned());
        let operation_id = value.to_owned();
        let operation = action.to_owned();
        let spawned = std::thread::Builder::new()
            .name("cervus-optibep".into())
            .spawn(move || {
                #[cfg(windows)]
                let result: Result<(), String> = (|| {
                    use crate::infra::optibep_import::Variant;
                    let variant = match variant {
                        1 => Variant::Mono64,
                        2 => Variant::Il2Cpp32,
                        3 => Variant::Il2Cpp64,
                        _ => Variant::Mono32,
                    };
                    if operation == "install" {
                        let assets_root = std::env::current_exe()
                            .ok()
                            .and_then(|launcher| {
                                launcher
                                    .parent()
                                    .map(|parent| parent.join("assets").join("optibep"))
                            })
                            .filter(|path| path.is_dir())
                            .or_else(|| {
                                std::env::current_dir()
                                    .ok()
                                    .map(|cwd| cwd.join("assets").join("optibep"))
                            })
                            .ok_or_else(|| {
                                "No se encontraron los assets locales de OptiBep.".to_owned()
                            })?;
                        crate::infra::optibep_import::install_variant(
                            &executable,
                            &assets_root,
                            variant,
                            false,
                        )
                        .map(|_| ())
                        .map_err(|error| format!("{error:?}"))
                    } else {
                        use crate::infra::optibep_import::RecoveryStatus;
                        match crate::infra::optibep_import::recover_installation(&executable, false)
                            .map_err(|error| format!("{error:?}"))?
                        {
                            RecoveryStatus::Installed => {
                                crate::infra::optibep_import::uninstall(&executable, false)
                                    .map_err(|error| format!("{error:?}"))
                            }
                            RecoveryStatus::RolledBack | RecoveryStatus::Uninstalled => Ok(()),
                            RecoveryStatus::NoTransaction => {
                                Err("No hay instalación de OptiBep.".into())
                            }
                        }
                    }
                })();
                #[cfg(not(windows))]
                let result: Result<(), String> =
                    Err("OptiBep solo está disponible en Windows.".into());
                let _ = sender.send(Command::OptiBepCompleted {
                    id: operation_id,
                    action: operation,
                    result,
                });
            });
        if let Err(error) = spawned {
            self.optibep_operations.remove(value);
            return Err(error.to_string());
        }
        Ok(())
    }

    fn ensure_no_mutating_operation(&self, id: &str) -> Result<(), String> {
        if self.optibep_busy(id) {
            return Err("Ya hay una operación OptiBep para este juego.".into());
        }
        if self.unreal_busy(id) {
            return Err("Ya hay una operación Unreal para este juego.".into());
        }
        Ok(())
    }

    pub fn request_selected_optibep_detection(&mut self) {
        let snapshot = self.controller.snapshot();
        let selected_id = snapshot.config.selected_game.unwrap_or_default();
        if selected_id.is_empty() {
            self.optibep_detection_target = None;
            return;
        }
        if self.optibep_detection_target.as_deref() != Some(selected_id.as_str()) {
            self.optibep_detection_generation = self.optibep_detection_generation.wrapping_add(1);
            self.optibep_detection_target = Some(selected_id.clone());
        }
        if self.optibep_detection_target.as_deref() == Some(selected_id.as_str())
            && (self.optibep_suggestions.contains_key(&selected_id)
                || self.optibep_detection_inflight.contains(&selected_id))
        {
            return;
        }
        let Ok(id) = parse_id(&selected_id) else {
            return;
        };
        let Some(game) = snapshot
            .library
            .and_then(|library| library.find(&id).cloned())
        else {
            return;
        };
        self.optibep_suggestions.remove(&selected_id);
        self.optibep_detected_variants.remove(&selected_id);
        self.optibep_protected.remove(&selected_id);
        self.optibep_detection_inflight.insert(selected_id.clone());
        let sender = self.sender.clone();
        let game_id = selected_id.clone();
        let generation = self.optibep_detection_generation;
        let spawned = std::thread::Builder::new()
            .name("cervus-optibep-detect".into())
            .spawn(move || {
                let detected = crate::infra::unity_detection::detect_unity_in_directory(
                    &game.install_dir,
                    &game.executable,
                );
                let (suggestion, detected_variant, unity_detected) = match detected {
                    Ok(detection) => {
                        let variant = exact_variant(&detection);
                        let unity = detection.is_unity;
                        let text = unity_suggestion(detection);
                        (text, variant, Some(unity))
                    }
                    Err(_) => (
                        "Detección incierta: no instales a ciegas.".into(),
                        None,
                        None,
                    ),
                };
                let protected = is_optibep_protected(&game.name, &game.install_dir, &game.notes);
                let installed = has_install_journal(&game.executable);
                let _ = sender.send(Command::OptiBepDetectionCompleted {
                    id: game_id,
                    generation,
                    suggestion,
                    installed,
                    detected_variant,
                    protected,
                    unity_detected,
                });
            });
        if spawned.is_err() {
            self.optibep_detection_inflight.remove(&selected_id);
            self.optibep_suggestions
                .insert(selected_id, "No se pudo iniciar la detección.".into());
        }
    }

    pub fn request_selected_unreal_detection(&mut self) {
        let snapshot = self.controller.snapshot();
        let selected = snapshot.config.selected_game.unwrap_or_default();
        if selected.is_empty()
            || self.unreal_anticheat.contains_key(&selected)
            || !self.unreal_detection_inflight.insert(selected.clone())
        {
            return;
        }
        let Ok(game_id) = parse_id(&selected) else {
            self.unreal_detection_inflight.remove(&selected);
            return;
        };
        let Some(game) = snapshot
            .library
            .and_then(|library| library.find(&game_id).cloned())
        else {
            self.unreal_detection_inflight.remove(&selected);
            return;
        };
        let sender = self.sender.clone();
        let detection_id = selected.clone();
        if let Err(error) = std::thread::Builder::new()
            .name("cervus-unreal-detect".into())
            .spawn(move || {
                let (anticheat, status, unreal_detected) = match crate::infra::unreal_detection::detect_unreal_in_directory(&game.install_dir) {
                    Ok(detection) if detection.is_unreal() => {
                        let active = !detection.anti_cheats.is_empty();
                        let status = if active {
                            "Unreal confirmado; anticheat detectado. La detección no es exhaustiva."
                        } else {
                            "Unreal confirmado; anticheat no confirmado. La detección no es exhaustiva."
                        };
                        (active, status.to_owned(), Some(true))
                    }
                    Ok(_) => (false, "Unreal no confirmado; anticheat no confirmado. La detección no es exhaustiva.".into(), Some(false)),
                    Err(error) => (false, format!("Detección incompleta; anticheat no confirmado: {error}"), None),
                };
                let _ = sender.send(Command::UnrealDetectionCompleted { id: detection_id, anticheat, status, unreal_detected });
            })
        {
            self.unreal_detection_inflight.remove(&selected);
            tracing::warn!(error = %error, "Unable to start Unreal detection worker");
        }
    }

    fn validate(&mut self) {
        let snapshot = self.controller.snapshot();
        if let Some(library) = snapshot.library {
            self.workflow.validate(&library.games);
        } else {
            self.workflow.form_valid = false;
            self.workflow.form_error = snapshot
                .library_error
                .unwrap_or_else(|| crate::ui::copy::LIBRARY_NOT_AVAILABLE_YET.into());
        }
    }

    fn begin_edit(&mut self, value: &str) -> Result<(), String> {
        let id = parse_id(value)?;
        let snapshot = self.controller.snapshot();
        let game = snapshot
            .library
            .as_ref()
            .and_then(|library| library.find(&id))
            .ok_or(crate::ui::copy::GAME_NOT_FOUND)?;
        self.workflow.begin_edit(game);
        self.validate();
        Ok(())
    }

    fn submit(&mut self) -> Result<(), String> {
        if self.workflow.busy {
            return Err(crate::ui::copy::WAIT_SELECTION.into());
        }
        let snapshot = self.controller.snapshot();
        let library = snapshot
            .library
            .ok_or(crate::ui::copy::LIBRARY_NOT_AVAILABLE)?;
        let mut game = self
            .workflow
            .draft
            .validate(&library.games)
            .map_err(|e| e.reasons.join(" "))?;
        if let Some(cover) = game.cover.clone() {
            let previous = library.find(&game.id).and_then(|old| old.cover.as_ref());
            if previous != Some(&cover) {
                game.cover = Some(
                    self.store
                        .import_cover(&game.id.to_string(), &cover)
                        .map_err(|e| e.to_string())?,
                );
            }
        }
        let id = game.id;
        let result = if self.workflow.draft.existing_id.is_some() {
            self.controller.edit(game)
        } else {
            self.controller.add(game).map(|_| ())
        };
        // A failed disk write leaves the change in memory. A retry must edit that
        // same entry, not generate a second UUID or fail against itself.
        if self
            .controller
            .snapshot()
            .library
            .as_ref()
            .is_some_and(|library| library.find(&id).is_some())
        {
            self.workflow.draft.existing_id = Some(id);
        }
        result?;
        self.workflow.dialog.clear();
        self.controller.select(Some(id.to_string()))
    }

    fn remove(&mut self, value: &str) -> Result<(), String> {
        let id = parse_id(value)?;
        self.workflow.dialog.clear();
        self.controller.remove(&id)?;
        if self.controller.snapshot().config.selected_game.as_deref() == Some(value) {
            self.controller.select(None)?;
        }
        Ok(())
    }

    fn pick(
        &mut self,
        purpose: DialogPurpose,
        title: String,
        target: String,
    ) -> Result<(), String> {
        if self.workflow.busy {
            return Err(crate::ui::copy::PREVIOUS_SELECTION_ACTIVE.into());
        }
        if purpose == DialogPurpose::LibraryFolder {
            self.workflow.generation = self.workflow.generation.wrapping_add(1);
            self.workflow.dialog = "folder-import".into();
            self.workflow.imports.clear();
            self.workflow.import_presentation = ImportPresentation::Searching;
        }
        let task = self.dialogs.request(purpose, title).map_err(|e| match e {
            crate::ui::dialogs::DialogError::Busy => {
                crate::ui::copy::PREVIOUS_SELECTION_ACTIVE.to_owned()
            }
            error => crate::ui::copy::DIALOG_OPEN_ERROR.replace("{error}", &format!("{error:?}")),
        })?;
        self.start_task(move || {
            TaskResult::Picked(
                purpose,
                target,
                task.receiver
                    .recv()
                    .map_err(|e| e.to_string())
                    .and_then(|result| result.map_err(|e| format!("{e:?}"))),
            )
        })
    }

    fn start_task(
        &mut self,
        task: impl FnOnce() -> TaskResult + Send + 'static,
    ) -> Result<(), String> {
        let sender = self.sender.clone();
        let generation = self.workflow.generation;
        self.workflow.busy = true;
        if let Err(error) = std::thread::Builder::new()
            .name("cervus-library-task".into())
            .spawn(move || {
                let _ = sender.send(Command::TaskCompleted(generation, task()));
            })
        {
            self.workflow.busy = false;
            return Err(error.to_string());
        }
        Ok(())
    }

    fn finish_task(&mut self, task: TaskResult) -> Result<(), String> {
        match task {
            TaskResult::Picked(purpose, target, result) => {
                let Some(path) = result? else {
                    if purpose == DialogPurpose::LibraryFolder {
                        self.workflow.dialog.clear();
                        self.workflow.imports.clear();
                        self.workflow.import_summary.clear();
                    }
                    return Ok(());
                };
                match purpose {
                    DialogPurpose::GameFolder => self.start_task(move || {
                        let name = scanner::suggest_name(&path);
                        TaskResult::Folder(
                            scanner::detect_executables(&path)
                                .map(|c| (path, name, c))
                                .map_err(|e| e.to_string()),
                        )
                    })?,
                    DialogPurpose::LibraryFolder => self.start_task(move || {
                        TaskResult::Library(
                            scanner::scan_library_folder(&path).map_err(|e| e.to_string()),
                        )
                    })?,
                    DialogPurpose::Executable => {
                        self.workflow.set_executable(
                            path.clone(),
                            (!target.is_empty()).then_some(target.as_str()),
                        );
                        if self.workflow.draft.install_dir.is_empty() && target.is_empty() {
                            self.workflow.draft.install_dir = path
                                .parent()
                                .map(|p| p.to_string_lossy().into_owned())
                                .unwrap_or_default();
                        }
                        self.validate();
                    }
                    DialogPurpose::WorkingFolder => {
                        self.workflow.draft.working_dir = path.to_string_lossy().into_owned();
                        self.validate();
                    }
                    DialogPurpose::Cover => {
                        self.workflow.draft.cover = path.to_string_lossy().into_owned();
                        self.validate();
                    }
                    DialogPurpose::Icon => {
                        self.workflow.draft.icon = path.to_string_lossy().into_owned();
                        self.validate();
                    }
                    DialogPurpose::UnrealConfig => {
                        return Err("Selector Unreal fuera del flujo de formulario.".into());
                    }
                }
            }
            TaskResult::Folder(result) => {
                let (path, name, candidates) = result?;
                self.workflow.set_folder(path, name, candidates);
                self.validate();
            }
            TaskResult::Library(result) => self.workflow.set_imports_from_scan(result?),
            TaskResult::Steam(result) => {
                let games = result?;
                let is_empty = games.is_empty();
                self.workflow.set_steam_games(games);
                if is_empty {
                    self.workflow.import_summary = crate::ui::copy::NO_STEAM_GAMES.into();
                    self.workflow.import_presentation = ImportPresentation::Empty;
                }
            }
            TaskResult::SteamNotInstalled => {
                self.workflow.set_steam_games(Vec::new());
                self.workflow.import_summary = crate::ui::copy::STEAM_NOT_INSTALLED.into();
                self.workflow.import_presentation = ImportPresentation::Unavailable;
            }
            TaskResult::WebSearch(result) => result?,
        }
        Ok(())
    }

    fn import_selected(&mut self) -> Result<(), String> {
        if self.workflow.busy {
            return Err(crate::ui::copy::WAIT_SCAN.into());
        }
        let (games, mut summary) = self.workflow.games_to_import();
        for game in games {
            let snapshot = self.controller.snapshot();
            let library = snapshot
                .library
                .ok_or(crate::ui::copy::LIBRARY_NOT_AVAILABLE)?;
            if library
                .games
                .iter()
                .any(|old| normalized_path(&old.executable) == normalized_path(&game.executable))
            {
                summary.duplicates += 1;
                continue;
            }
            self.controller.add(game)?;
            summary.added += 1;
        }
        self.workflow.import_summary = crate::ui::copy::IMPORT_COUNTS
            .replace("{added}", &summary.added.to_string())
            .replace("{duplicates}", &summary.duplicates.to_string())
            .replace("{missing}", &summary.no_executable.to_string());
        self.workflow.import_presentation = ImportPresentation::Summary;
        for entry in &mut self.workflow.imports {
            entry.selected = false;
        }
        Ok(())
    }

    fn open_folder(&self, id: Option<&str>) -> Result<(), String> {
        let path = if let Some(value) = id {
            let id = parse_id(value)?;
            self.controller
                .snapshot()
                .library
                .and_then(|library| library.find(&id).map(|g| g.install_dir.clone()))
                .ok_or(crate::ui::copy::GAME_NOT_FOUND)?
        } else {
            self.data_dir.clone()
        };
        open_directory(&path)
    }
}

fn unreal_recovery_present(data_dir: &Path, id: &str) -> bool {
    let journal_dir = data_dir.join("unreal-optimizer").join(id);
    [
        "unreal-optimizer.journal",
        "unreal-optimizer.journal.tmp",
        "unreal-optimizer.original",
    ]
    .iter()
    .any(|name| journal_dir.join(name).exists())
}

fn parse_id(value: &str) -> Result<GameId, String> {
    GameId::parse(value).map_err(|e| e.to_string())
}

fn is_game_user_settings(path: &Path) -> bool {
    path.file_name()
        .is_some_and(|name| name.eq_ignore_ascii_case("GameUserSettings.ini"))
}

fn unity_suggestion(detection: crate::infra::unity_detection::UnityDetection) -> String {
    use crate::infra::unity_detection::{PeMachine, UnityScriptingBackend};
    if !detection.is_unity {
        return "No se detectó Unity".into();
    }
    let architecture = match detection.player_machine {
        Some(PeMachine::X86) => "32-bit",
        Some(PeMachine::X64) => "64-bit",
        Some(PeMachine::Other(_)) => "arquitectura no compatible",
        None => "arquitectura desconocida",
    };
    let backend = match detection.scripting_backend {
        UnityScriptingBackend::Mono => "Mono",
        UnityScriptingBackend::Il2Cpp => "IL2CPP",
        UnityScriptingBackend::Unknown => "backend desconocido",
    };
    if !detection.is_unity
        || detection.scripting_backend == UnityScriptingBackend::Unknown
        || detection.player_machine.is_none()
        || matches!(detection.player_machine, Some(PeMachine::Other(_)))
    {
        return format!("Detección incierta: {backend} · {architecture}. No instales a ciegas.");
    }
    format!("Unity confirmado: {backend} · {architecture}")
}

fn exact_variant(detection: &crate::infra::unity_detection::UnityDetection) -> Option<i32> {
    use crate::infra::unity_detection::{PeMachine, UnityScriptingBackend};
    if !detection.is_unity {
        return None;
    }
    let is_64 = match detection.player_machine {
        Some(PeMachine::X64) => true,
        Some(PeMachine::X86) => false,
        _ => return None,
    };
    match detection.scripting_backend {
        UnityScriptingBackend::Mono => Some(if is_64 { 1 } else { 0 }),
        UnityScriptingBackend::Il2Cpp => Some(if is_64 { 3 } else { 2 }),
        UnityScriptingBackend::Unknown => None,
    }
}

fn is_optibep_protected(name: &str, install_dir: &Path, notes: &str) -> bool {
    let haystack = format!("{} {} {}", name, install_dir.display(), notes).to_ascii_lowercase();
    [
        "anti-cheat",
        "anticheat",
        "easy anti-cheat",
        "easyanticheat",
        "battleye",
        "game pass",
        "xboxgames",
        "windowsapps",
        "gamingservices",
    ]
    .iter()
    .any(|marker| haystack.contains(marker))
}

fn has_install_journal(executable: &Path) -> bool {
    const MAX_JOURNAL_BYTES: u64 = 16 * 1024 * 1024;
    let Some(journal) = executable
        .parent()
        .map(|root| root.join(".optibep-install.json"))
    else {
        return false;
    };
    let Ok(metadata) = std::fs::symlink_metadata(&journal) else {
        return false;
    };
    if !metadata.is_file()
        || metadata.file_type().is_symlink()
        || metadata.len() > MAX_JOURNAL_BYTES
    {
        return false;
    }
    std::fs::read(journal)
        .ok()
        .and_then(|bytes| serde_json::from_slice::<serde_json::Value>(&bytes).ok())
        .is_some_and(|value| value.get("files").is_some_and(serde_json::Value::is_array))
}

#[cfg(windows)]
fn is_link_or_reparse(metadata: &std::fs::Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;
    metadata.file_type().is_symlink() || metadata.file_attributes() & 0x400 != 0
}

#[cfg(not(windows))]
fn is_link_or_reparse(metadata: &std::fs::Metadata) -> bool {
    metadata.file_type().is_symlink()
}

#[cfg(windows)]
fn open_directory(path: &Path) -> Result<(), String> {
    if !path.is_dir() {
        return Err(crate::ui::copy::FOLDER_DOES_NOT_EXIST.into());
    }
    let root = std::env::var_os("SystemRoot").ok_or(crate::ui::copy::WINDOWS_FOLDER_NOT_FOUND)?;
    std::process::Command::new(PathBuf::from(root).join("explorer.exe"))
        .arg(path)
        .spawn()
        .map(|_| ())
        .map_err(|e| e.to_string())
}
#[cfg(not(windows))]
fn open_directory(_path: &Path) -> Result<(), String> {
    Err(crate::ui::copy::OPEN_FOLDERS_WINDOWS_ONLY.into())
}

#[cfg(test)]
mod tests {
    use super::UiEngine;
    use crate::application::config::AppConfig;
    use crate::application::controller::AppController;
    use crate::application::ports::{GameLauncher, LibraryStore, RunningProcess};
    use crate::domain::game::Game;
    use crate::domain::ids::GameId;
    use crate::infra::errors::InfraError;
    use crate::infra::library_store::MemoryLibraryStore;
    use crate::ui::controller_worker::ControllerCommand;
    use std::path::{Path, PathBuf};
    use std::process::ExitStatus;
    use std::sync::{mpsc, Arc};

    #[test]
    fn unreal_panel_stays_available_for_recovery_or_uncertain_detection() {
        let temp = tempfile::tempdir().unwrap();
        let store: Arc<dyn LibraryStore> =
            Arc::new(MemoryLibraryStore::new(None, AppConfig::new()));
        let mut controller = AppController::new(store.clone(), Arc::new(NoopLauncher));
        controller.load();
        let (sender, _) = mpsc::channel();
        let mut engine = UiEngine::new(controller, store, temp.path().to_path_buf(), sender);
        engine.unreal_detected.insert("game".into(), Some(false));
        assert!(!engine.show_unreal("game"));
        let journal_dir = temp.path().join("unreal-optimizer").join("game");
        std::fs::create_dir_all(&journal_dir).unwrap();
        std::fs::write(journal_dir.join("unreal-optimizer.journal"), b"journal").unwrap();
        assert!(engine.show_unreal("game"));
        engine.unreal_detected.insert("uncertain".into(), None);
        assert!(engine.show_unreal("uncertain"));
    }

    fn test_engine() -> UiEngine {
        let store: Arc<dyn LibraryStore> =
            Arc::new(MemoryLibraryStore::new(None, AppConfig::new()));
        let mut controller = AppController::new(store.clone(), Arc::new(NoopLauncher));
        controller.load();
        let (sender, _receiver) = mpsc::channel();
        UiEngine::new(controller, store, std::env::temp_dir(), sender)
    }

    struct NoopLauncher;
    struct NoopProcess;

    impl GameLauncher for NoopLauncher {
        fn launch(&self, _: &Game) -> Result<Box<dyn RunningProcess>, InfraError> {
            Ok(Box::new(NoopProcess))
        }
    }

    impl RunningProcess for NoopProcess {
        fn try_wait(&mut self) -> Result<Option<ExitStatus>, InfraError> {
            Ok(None)
        }

        fn stop(&mut self) -> Result<(), InfraError> {
            Ok(())
        }
    }

    #[test]
    fn visible_range_does_not_clear_status_or_change_pending_writes() {
        let store: Arc<dyn LibraryStore> =
            Arc::new(MemoryLibraryStore::new(None, AppConfig::new()));
        let mut controller = AppController::new(store.clone(), Arc::new(NoopLauncher));
        controller.load();
        controller.report_result(Err("existing save failure".into()));
        let before = controller.snapshot();
        let pending_before = controller.has_pending_writes();
        let (sender, _receiver) = mpsc::channel();
        let mut engine = UiEngine::new(controller, store, std::env::temp_dir(), sender);

        assert!(!engine.handle(ControllerCommand::VisibleRange { first: 4, last: 8 }));

        let after = engine.controller.snapshot();
        assert_eq!(after.status, before.status);
        assert_eq!(engine.controller.has_pending_writes(), pending_before);
    }

    #[test]
    fn launch_and_prepare_close_are_guarded_while_optibep_transaction_is_active() {
        let mut engine = test_engine();
        let game = Game::new(GameId::random(), "Unit test", "/not-used/game.exe".into()).unwrap();
        let id = game.id.to_string();
        engine.controller.add(game).unwrap();
        engine
            .optibep_operations
            .insert(id.clone(), "install".into());

        assert!(!engine.handle(ControllerCommand::Launch(id.clone())));
        assert!(!engine.launching());
        assert!(engine
            .controller
            .snapshot()
            .status
            .unwrap()
            .contains("OptiBep"));

        assert!(!engine.handle(ControllerCommand::PrepareClose));
        assert!(engine.optibep_busy(&id));
    }

    #[test]
    fn launch_is_blocked_while_unreal_operation_is_active() {
        let mut engine = test_engine();
        let game = Game::new(
            GameId::random(),
            "Unreal test",
            "/not-used/unreal.exe".into(),
        )
        .unwrap();
        let id = game.id.to_string();
        engine.controller.add(game).unwrap();
        engine.unreal_operations.insert(id.clone());
        assert!(!engine.handle(ControllerCommand::Launch(id.clone())));
        assert!(!engine.launching());
        assert!(engine
            .controller
            .snapshot()
            .status
            .unwrap()
            .contains("Unreal Optimizer"));
    }

    #[test]
    fn close_and_shutdown_wait_for_unreal_operation_to_finish() {
        let mut engine = test_engine();
        let id = GameId::random().to_string();
        engine.unreal_operations.insert(id.clone());
        assert!(engine.has_active_mutations());

        assert!(!engine.handle(ControllerCommand::PrepareClose));
        assert!(engine.unreal_busy(&id));
        assert!(!engine.handle(ControllerCommand::Shutdown));
        assert!(engine.unreal_busy(&id));
        assert!(engine
            .controller
            .snapshot()
            .status
            .unwrap_or_default()
            .contains("Unreal Optimizer"));
    }

    #[test]
    fn manual_cover_apply_requires_current_selection_and_cache_path() {
        let temp = tempfile::tempdir().unwrap();
        let mut engine = test_engine();
        engine.data_dir = temp.path().to_path_buf();
        let game = Game::new(GameId::random(), "Artwork test", "/not-used/art.exe".into()).unwrap();
        let id = game.id.to_string();
        engine.controller.add(game).unwrap();
        engine.handle(ControllerCommand::Select(Some(id.clone())));
        let cache = temp.path().join("cache/artwork-manual");
        std::fs::create_dir_all(&cache).unwrap();
        let image = cache.join("manual-grid-test.png");
        std::fs::write(&image, b"\x89PNG\r\n\x1a\nmock").unwrap();

        assert!(!engine.handle(ControllerCommand::ApplyManualArtwork {
            game_id: "another-game-id".into(),
            path: image.clone(),
        }));
        assert!(!engine.handle(ControllerCommand::ApplyManualArtwork {
            game_id: id.clone(),
            path: temp.path().join("outside.png"),
        }));
        assert!(!engine.handle(ControllerCommand::ApplyManualArtwork {
            game_id: id.clone(),
            path: image.clone(),
        }));
        let current = engine.controller.snapshot();
        let library = current.library.unwrap();
        let game = library.find(&GameId::parse(&id).unwrap()).unwrap();
        assert_eq!(game.cover.as_deref(), Some(image.as_path()));
    }

    #[test]
    fn optibep_and_unreal_mutations_block_each_other_for_the_same_game() {
        let mut engine = test_engine();
        let id = GameId::random().to_string();
        engine
            .optibep_operations
            .insert(id.clone(), "install".into());
        assert!(engine
            .ensure_no_mutating_operation(&id)
            .unwrap_err()
            .contains("OptiBep"));
        engine.optibep_operations.remove(&id);
        engine.unreal_operations.insert(id.clone());
        assert!(engine
            .ensure_no_mutating_operation(&id)
            .unwrap_err()
            .contains("Unreal"));
    }

    #[test]
    fn picker_result_errors_always_clear_unreal_busy_state() {
        let mut engine = test_engine();
        let path = PathBuf::from("GameUserSettings.ini");
        engine.unreal_operations.insert("invalid-id".into());
        assert!(engine
            .start_unreal_operation(
                "invalid-id".into(),
                "apply".into(),
                0,
                false,
                true,
                path.clone()
            )
            .is_err());
        assert!(!engine.unreal_busy("invalid-id"));

        let missing_id = GameId::random().to_string();
        engine.unreal_operations.insert(missing_id.clone());
        assert!(engine
            .start_unreal_operation(missing_id.clone(), "apply".into(), 0, false, true, path)
            .is_err());
        assert!(!engine.unreal_busy(&missing_id));
    }

    #[cfg(not(windows))]
    #[test]
    fn optibep_operation_is_disabled_on_non_windows() {
        let mut engine = test_engine();
        let error = engine.begin_optibep("unused", "install", 0).unwrap_err();
        assert!(error.contains("Windows"));
    }

    #[test]
    fn unity_suggestion_includes_detected_backend_and_pe_architecture() {
        let suggestion = super::unity_suggestion(crate::infra::unity_detection::UnityDetection {
            is_unity: true,
            scripting_backend: crate::infra::unity_detection::UnityScriptingBackend::Il2Cpp,
            player_machine: Some(crate::infra::unity_detection::PeMachine::X64),
        });
        assert_eq!(suggestion, "Unity confirmado: IL2CPP · 64-bit");
        assert_eq!(
            super::exact_variant(&crate::infra::unity_detection::UnityDetection {
                is_unity: true,
                scripting_backend: crate::infra::unity_detection::UnityScriptingBackend::Mono,
                player_machine: Some(crate::infra::unity_detection::PeMachine::X86),
            }),
            Some(0)
        );
        assert_eq!(
            super::exact_variant(&crate::infra::unity_detection::UnityDetection {
                is_unity: true,
                scripting_backend: crate::infra::unity_detection::UnityScriptingBackend::Unknown,
                player_machine: Some(crate::infra::unity_detection::PeMachine::X64),
            }),
            None
        );
        assert!(
            super::unity_suggestion(crate::infra::unity_detection::UnityDetection {
                is_unity: true,
                scripting_backend: crate::infra::unity_detection::UnityScriptingBackend::Unknown,
                player_machine: None,
            })
            .to_ascii_lowercase()
            .contains("no instales a ciegas")
        );
    }

    #[test]
    fn likely_anticheat_and_game_pass_titles_are_protected() {
        assert!(super::is_optibep_protected(
            "Example with Easy Anti-Cheat",
            Path::new("C:/Games"),
            ""
        ));
        assert!(super::is_optibep_protected(
            "Example",
            Path::new("C:/XboxGames/Game"),
            ""
        ));
        assert!(!super::is_optibep_protected(
            "Example",
            Path::new("C:/Games"),
            ""
        ));
    }

    #[test]
    fn installed_state_includes_an_empty_interrupted_install_journal() {
        let directory = tempfile::tempdir().unwrap();
        let executable = directory.path().join("sample.exe");
        std::fs::write(&executable, b"not a real executable").unwrap();
        assert!(!super::has_install_journal(&executable));
        std::fs::write(
            directory.path().join(".optibep-install.json"),
            br#"{"files":[{}]}"#,
        )
        .unwrap();
        assert!(super::has_install_journal(&executable));
        std::fs::write(
            directory.path().join(".optibep-install.json"),
            br#"{"phase":"Installing","files":[]}"#,
        )
        .unwrap();
        assert!(super::has_install_journal(&executable));
        std::fs::write(directory.path().join(".optibep-install.json"), b"invalid").unwrap();
        assert!(!super::has_install_journal(&executable));
    }

    #[test]
    fn unreal_target_requires_the_explicit_game_user_settings_filename() {
        assert!(super::is_game_user_settings(Path::new(
            "C:/Users/test/GameUserSettings.ini"
        )));
        assert!(!super::is_game_user_settings(Path::new(
            "C:/Users/test/Engine.ini"
        )));
        assert!(!super::is_game_user_settings(Path::new(
            "C:/Users/test/GameUserSettings.ini.bak"
        )));
    }
}
