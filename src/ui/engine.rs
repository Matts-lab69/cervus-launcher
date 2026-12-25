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
    shortcut_states: HashMap<String, (bool, bool)>,
}

impl UiEngine {
    fn refresh_shortcut_state(&mut self, id: &str, game: &crate::domain::game::Game) {
        let desktop = crate::ui::shortcut_actions::is_created(
            game,
            crate::infra::shortcuts::ShortcutLocation::Desktop,
        );
        let start_menu = crate::ui::shortcut_actions::is_created(
            game,
            crate::infra::shortcuts::ShortcutLocation::StartMenu,
        );
        match (desktop, start_menu) {
            (Ok(desktop), Ok(start_menu)) => {
                self.shortcut_states
                    .insert(id.to_owned(), (desktop, start_menu));
            }
            (Err(error), _) | (_, Err(error)) => {
                tracing::warn!(game_id = id, error = %error, "Unable to inspect managed shortcuts");
                self.shortcut_states.remove(id);
            }
        }
    }

    pub fn launching(&self) -> bool {
        !self.launch_tokens.is_empty()
    }
    pub fn shortcut_state(&self, id: &str) -> (bool, bool) {
        self.shortcut_states
            .get(id)
            .copied()
            .unwrap_or((false, false))
    }
    pub fn shortcut_state_known(&self, id: &str) -> bool {
        self.shortcut_states.contains_key(id)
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
        let mut engine = Self {
            controller,
            store,
            data_dir,
            sender,
            workflow: WorkflowState::default(),
            launch_errors: HashMap::new(),
            dialogs: DialogAdapter::default(),
            launch_tokens: HashMap::new(),
            shortcut_states: HashMap::new(),
        };
        let snapshot = engine.controller.snapshot();
        if let Some(game) = snapshot.config.selected_game.as_deref().and_then(|value| {
            GameId::parse(value)
                .ok()
                .and_then(|id| snapshot.library.as_ref()?.find(&id))
        }) {
            let id = game.id.to_string();
            engine.refresh_shortcut_state(&id, game);
        }
        engine
    }

    /// Return true only after a requested close has safely checkpointed state.
    pub fn handle(&mut self, command: Command) -> bool {
        let result = match command {
            Command::EditGameField {
                request_id,
                id,
                field,
                value,
            } => {
                let result =
                    parse_id(&id).and_then(|game_id| self.edit_game_field(game_id, field, value));
                if result.is_ok() && field == crate::application::inline_edit::GameField::Executable
                {
                    let snapshot = self.controller.snapshot();
                    if let Some(game) = GameId::parse(&id)
                        .ok()
                        .and_then(|game_id| snapshot.library.as_ref()?.find(&game_id))
                    {
                        self.refresh_shortcut_state(&id, game);
                    } else {
                        self.shortcut_states.remove(&id);
                    }
                }
                let completion = if field == crate::application::inline_edit::GameField::Name {
                    Command::InlineNameCompleted {
                        request_id,
                        id,
                        result: result.clone(),
                    }
                } else {
                    Command::InlineGameFieldCompleted {
                        request_id,
                        id,
                        result: result.clone(),
                    }
                };
                let _ = self.sender.send(completion);
                result
            }
            Command::InlineNameCompleted { .. } => return false,
            Command::InlineGameFieldCompleted { .. } => return false,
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
            Command::Select(selected) => {
                let result = self.controller.select(selected);
                if result.is_ok() {
                    let snapshot = self.controller.snapshot();
                    if let Some(game) = snapshot.config.selected_game.as_deref().and_then(|value| {
                        GameId::parse(value)
                            .ok()
                            .and_then(|id| snapshot.library.as_ref()?.find(&id))
                    }) {
                        let selected_id = game.id.to_string();
                        self.refresh_shortcut_state(&selected_id, game);
                    }
                }
                result
            }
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
                self.workflow.dialog.clear();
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
            Command::ResetStatistics(value) => {
                if self.launch_tokens.contains_key(&value) {
                    Err("Espera a que termine el inicio del juego antes de reiniciar sus estadísticas.".into())
                } else {
                    parse_id(&value).and_then(|id| self.controller.reset_statistics(&id))
                }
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
            Command::OptimizerMutation(id) => self.reject_optimizer_mutation(&id),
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
                self.refresh_shortcut_state(&id, game);
                tracing::info!(
                    operation = "shortcuts",
                    success = result.is_ok(),
                    remove,
                    "Shortcut operation completed"
                );
                self.controller.report_result(result.map(|_| ()));
                return false;
            }
            Command::ShortcutLocationAction {
                id,
                location,
                create,
            } => {
                let snapshot = self.controller.snapshot();
                let Some(game) = snapshot.library.as_ref().and_then(|library| {
                    GameId::parse(&id)
                        .ok()
                        .and_then(|game_id| library.find(&game_id))
                }) else {
                    return false;
                };
                let result = crate::ui::shortcut_actions::execute_at(game, location, create);
                self.refresh_shortcut_state(&id, game);
                tracing::info!(
                    operation = "shortcut_location",
                    success = result.is_ok(),
                    create,
                    "Shortcut location operation completed"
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
            Command::InlineCloseBarrier(ack) => {
                let _ = ack.send(());
                return false;
            }
            Command::PrepareClose => {
                if self.launching() {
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

    fn reject_optimizer_mutation(&self, id: &str) -> Result<(), String> {
        let id = parse_id(id)?;
        let snapshot = self.controller.snapshot();
        let game = snapshot
            .library
            .as_ref()
            .and_then(|library| library.find(&id))
            .ok_or(crate::ui::copy::GAME_NOT_FOUND)?;
        Err(
            crate::application::optimizer_policy::ManualOnly::for_game(game)
                .reason()
                .into(),
        )
    }

    fn validate(&mut self) {
        let snapshot = self.controller.snapshot();
        if let Some(library) = snapshot.library {
            self.workflow.validate(&library.games);
        } else {
            self.workflow.form_valid = false;
            self.workflow.executable_error.clear();
            self.workflow.working_directory_error.clear();
            self.workflow.arguments_error.clear();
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

    fn edit_game_field(
        &mut self,
        id: crate::domain::ids::GameId,
        field: crate::application::inline_edit::GameField,
        mut value: crate::application::inline_edit::GameFieldValue,
    ) -> Result<(), String> {
        use crate::application::inline_edit::{GameField, GameFieldValue};
        if field == GameField::OpenSteamBeforeLaunch {
            value = GameFieldValue::Boolean(
                matches!(value, GameFieldValue::Text(ref v) if v == "true"),
            );
        }
        if field == GameField::Cover {
            if let GameFieldValue::Text(path) = value {
                let old = self
                    .controller
                    .snapshot()
                    .library
                    .and_then(|library| library.find(&id).and_then(|game| game.cover.clone()));
                let cover = if path.trim().is_empty() {
                    GameFieldValue::Text(String::new())
                } else {
                    let source = std::path::PathBuf::from(path.trim());
                    if old.as_ref() == Some(&source) {
                        GameFieldValue::Text(path)
                    } else {
                        let imported = self
                            .store
                            .import_cover(&id.to_string(), &source)
                            .map_err(|error| error.to_string())?;
                        GameFieldValue::Text(imported.to_string_lossy().into_owned())
                    }
                };
                return self.controller.edit_field(id, field, cover);
            }
            return Err("El tipo de valor no coincide con el campo".into());
        }
        self.controller.edit_field(id, field, value)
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
                        if let Some(id) = target.strip_prefix("game-executable:") {
                            let id = parse_id(id)?;
                            return self.edit_game_field(
                                id,
                                crate::application::inline_edit::GameField::Executable,
                                crate::application::inline_edit::GameFieldValue::Text(
                                    path.to_string_lossy().into_owned(),
                                ),
                            );
                        }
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
                        if let Some(id) = target.strip_prefix("game-install:") {
                            let id = parse_id(id)?;
                            return self.edit_game_field(
                                id,
                                crate::application::inline_edit::GameField::InstallDirectory,
                                crate::application::inline_edit::GameFieldValue::Text(
                                    path.to_string_lossy().into_owned(),
                                ),
                            );
                        }
                        if let Some(id) = target.strip_prefix("game-working:") {
                            let id = parse_id(id)?;
                            return self.edit_game_field(
                                id,
                                crate::application::inline_edit::GameField::WorkingDirectory,
                                crate::application::inline_edit::GameFieldValue::Text(
                                    path.to_string_lossy().into_owned(),
                                ),
                            );
                        }
                        self.workflow.draft.working_dir = path.to_string_lossy().into_owned();
                        self.validate();
                    }
                    DialogPurpose::Cover => {
                        if let Some(id) = target.strip_prefix("game-cover:") {
                            let id = parse_id(id)?;
                            return self.edit_game_field(
                                id,
                                crate::application::inline_edit::GameField::Cover,
                                crate::application::inline_edit::GameFieldValue::Text(
                                    path.to_string_lossy().into_owned(),
                                ),
                            );
                        }
                        self.workflow.draft.cover = path.to_string_lossy().into_owned();
                        self.validate();
                    }
                    DialogPurpose::Icon => {
                        if let Some(id) = target.strip_prefix("game-icon:") {
                            let id = parse_id(id)?;
                            return self.edit_game_field(
                                id,
                                crate::application::inline_edit::GameField::Icon,
                                crate::application::inline_edit::GameFieldValue::Text(
                                    path.to_string_lossy().into_owned(),
                                ),
                            );
                        }
                        self.workflow.draft.icon = path.to_string_lossy().into_owned();
                        self.validate();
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

fn parse_id(value: &str) -> Result<GameId, String> {
    GameId::parse(value).map_err(|e| e.to_string())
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
    use std::path::PathBuf;
    use std::process::ExitStatus;
    use std::sync::{mpsc, Arc};

    fn test_engine() -> UiEngine {
        let store: Arc<dyn LibraryStore> =
            Arc::new(MemoryLibraryStore::new(None, AppConfig::new()));
        let mut controller = AppController::new(store.clone(), Arc::new(NoopLauncher));
        controller.load();
        let (sender, _receiver) = mpsc::channel();
        UiEngine::new(controller, store, std::env::temp_dir(), sender)
    }

    #[test]
    fn optimizer_actions_and_direct_commands_are_read_only() {
        let temp = tempfile::tempdir().unwrap();
        let mut engine = test_engine();
        engine.data_dir = temp.path().join("launcher-data");
        let executable = temp.path().join("FortniteClient.exe");
        let settings = temp.path().join("GameUserSettings.ini");
        let journal = temp.path().join(".optibep-install.json");
        std::fs::write(&executable, b"fixture").unwrap();
        std::fs::write(&settings, b"settings").unwrap();
        std::fs::write(&journal, br#"{"files":[]}"#).unwrap();
        let competitive = temp.path().join("competitive.exe");
        let unknown = temp.path().join("unknown.exe");
        for path in [&competitive, &unknown] {
            std::fs::write(path, b"fixture").unwrap();
        }
        for (name, path, message) in [
            ("Renamed", executable.as_path(), "protegido"),
            ("Valorant", competitive.as_path(), "protegido"),
            ("Unknown offline title", unknown.as_path(), "no verificada"),
        ] {
            let game = Game::new(GameId::random(), name, path.to_path_buf()).unwrap();
            let id = game.id.to_string();
            engine.controller.add(game).unwrap();
            let actions = [
                "optibep-install:0",
                "optibep-uninstall:0",
                "optibep-recover:0",
                "unreal-apply:2:true:true",
                "unreal-restore:0:false:true",
            ];
            for command in actions
                .into_iter()
                .map(|action| crate::ui::app::optimizer_command(action, &id).unwrap())
                .chain([ControllerCommand::OptimizerMutation(id.clone())])
            {
                assert!(!engine.handle(command));
                assert!(engine
                    .controller
                    .snapshot()
                    .status
                    .unwrap()
                    .contains(message));
            }
        }
        assert_eq!(std::fs::read(&executable).unwrap(), b"fixture");
        assert_eq!(std::fs::read(&settings).unwrap(), b"settings");
        assert_eq!(std::fs::read(&journal).unwrap(), br#"{"files":[]}"#);
        assert!(!engine.data_dir.exists());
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
        let outside = temp.path().join("outside.png");
        std::fs::write(&outside, b"\x89PNG\r\n\x1a\nmock").unwrap();

        assert!(!engine.handle(ControllerCommand::ApplyManualArtwork {
            game_id: "another-game-id".into(),
            path: image.clone(),
        }));
        assert!(!engine.handle(ControllerCommand::ApplyManualArtwork {
            game_id: id.clone(),
            path: outside,
        }));
        let rejected = engine.controller.snapshot().library.unwrap();
        assert!(rejected
            .find(&GameId::parse(&id).unwrap())
            .unwrap()
            .cover
            .is_none());
        assert!(!engine.handle(ControllerCommand::ApplyManualArtwork {
            game_id: id.clone(),
            path: image.clone(),
        }));
        let current = engine.controller.snapshot();
        let library = current.library.unwrap();
        let game = library.find(&GameId::parse(&id).unwrap()).unwrap();
        // Engine persists the validated canonical path. Windows temporary
        // directories may have short names and canonicalize to extended paths.
        assert_eq!(
            game.cover.as_deref(),
            Some(image.canonicalize().unwrap().as_path())
        );
    }

    #[test]
    fn manual_cover_apply_closes_dialog_without_erasing_failure() {
        let mut engine = test_engine();
        engine.workflow.dialog = "artwork".into();
        engine.handle(ControllerCommand::ApplyManualArtwork {
            game_id: "otro".into(),
            path: PathBuf::from("inexistente.png"),
        });
        assert!(engine.workflow.dialog.is_empty());
        assert!(engine
            .controller
            .snapshot()
            .status
            .unwrap()
            .contains("no se aplicó la portada"));
    }

    #[test]
    fn inline_picker_cancel_keeps_values_and_captured_game_id_survives_selection_change() {
        use crate::application::inline_edit::{GameField, GameFieldValue};
        let temp = tempfile::tempdir().unwrap();
        let first_exe = temp.path().join("first.exe");
        let second_exe = temp.path().join("second.exe");
        let picked_exe = temp.path().join("picked.exe");
        for path in [&first_exe, &second_exe, &picked_exe] {
            std::fs::write(path, b"test").unwrap();
        }
        let mut engine = test_engine();
        let first = Game::new(GameId::random(), "First", first_exe.clone()).unwrap();
        let second = Game::new(GameId::random(), "Second", second_exe.clone()).unwrap();
        let first_id = first.id;
        let second_id = second.id;
        engine.controller.add(first).unwrap();
        engine.controller.add(second).unwrap();

        assert!(engine
            .finish_task(super::TaskResult::Picked(
                super::DialogPurpose::Executable,
                format!("game-executable:{first_id}"),
                Ok(None),
            ))
            .is_ok());
        assert_eq!(
            engine
                .controller
                .snapshot()
                .library
                .unwrap()
                .find(&first_id)
                .unwrap()
                .executable,
            first_exe
        );

        engine
            .controller
            .select(Some(second_id.to_string()))
            .unwrap();
        engine
            .finish_task(super::TaskResult::Picked(
                super::DialogPurpose::Executable,
                format!("game-executable:{first_id}"),
                Ok(Some(picked_exe.clone())),
            ))
            .unwrap();
        let library = engine.controller.snapshot().library.unwrap();
        assert_eq!(library.find(&first_id).unwrap().executable, picked_exe);
        assert_eq!(library.find(&second_id).unwrap().executable, second_exe);

        let invalid = temp.path().join("missing.exe");
        assert!(engine
            .edit_game_field(
                first_id,
                GameField::Executable,
                GameFieldValue::Text(invalid.to_string_lossy().into_owned())
            )
            .is_err());
        assert!(engine
            .edit_game_field(
                first_id,
                GameField::InstallDirectory,
                GameFieldValue::Text(invalid.to_string_lossy().into_owned())
            )
            .is_err());
        assert!(engine
            .edit_game_field(
                first_id,
                GameField::WorkingDirectory,
                GameFieldValue::Text(invalid.to_string_lossy().into_owned())
            )
            .is_err());
        let library = engine.controller.snapshot().library.unwrap();
        assert_eq!(library.find(&first_id).unwrap().executable, picked_exe);
        assert_eq!(
            library.find(&first_id).unwrap().install_dir,
            first_exe.parent().unwrap()
        );
    }
}
