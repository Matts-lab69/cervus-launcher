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
}

impl UiEngine {
    pub fn launching(&self) -> bool {
        !self.launch_tokens.is_empty()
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
    use crate::infra::errors::InfraError;
    use crate::infra::library_store::MemoryLibraryStore;
    use crate::ui::controller_worker::ControllerCommand;
    use std::process::ExitStatus;
    use std::sync::{mpsc, Arc};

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
}
