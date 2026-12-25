use crate::application::scanner::{best_candidate, Candidate, ImportSummary, ScanRow};
use crate::domain::game::{Game, GameSource};
use crate::domain::ids::GameId;
use crate::infra::steam::SteamGame;
use crate::ui::game_form::GameForm;
use std::path::PathBuf;

#[derive(Clone)]
pub enum ImportOrigin {
    Folder,
    Steam(SteamGame),
}

#[derive(Clone)]
pub struct ImportEntry {
    pub id: String,
    pub name: String,
    pub detail: String,
    pub selected: bool,
    pub enabled: bool,
    pub warning: String,
    pub install_dir: PathBuf,
    pub executable: Option<PathBuf>,
    pub origin: ImportOrigin,
}

#[derive(Clone, Default)]
pub struct WorkflowState {
    pub draft: GameForm,
    pub candidates: Vec<Candidate>,
    pub form_error: String,
    pub executable_error: String,
    pub working_directory_error: String,
    pub arguments_error: String,
    pub form_valid: bool,
    pub imports: Vec<ImportEntry>,
    pub import_summary: String,
    pub busy: bool,
    pub dialog: String,
    pub generation: u64,
    pub import_presentation: ImportPresentation,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(i32)]
pub enum ImportPresentation {
    #[default]
    None = 0,
    Searching = 1,
    List = 2,
    Summary = 3,
    Empty = 4,
    Unavailable = 5,
}

impl WorkflowState {
    pub fn validate(&mut self, library: &[Game]) {
        match self.draft.validate(library) {
            Ok(_) => {
                self.form_valid = true;
                self.form_error.clear();
                self.executable_error.clear();
                self.working_directory_error.clear();
                self.arguments_error.clear();
            }
            Err(error) => {
                self.form_valid = false;
                self.executable_error = error
                    .reasons
                    .iter()
                    .find(|reason| {
                        [
                            crate::ui::copy::SELECT_GAME_EXECUTABLE,
                            crate::ui::copy::SUPPORTED_EXECUTABLE_TYPES,
                            crate::ui::copy::EXECUTABLE_UNREADABLE,
                            crate::ui::copy::EXECUTABLE_NOT_FILE,
                            crate::ui::copy::EXECUTABLE_ALREADY_IN_LIBRARY,
                        ]
                        .contains(&reason.as_str())
                    })
                    .cloned()
                    .unwrap_or_default();
                self.working_directory_error = error
                    .reasons
                    .iter()
                    .find(|reason| reason.as_str() == crate::ui::copy::WORKING_FOLDER_NOT_FOUND)
                    .cloned()
                    .unwrap_or_default();
                self.arguments_error =
                    crate::application::arguments::parse_arguments(&self.draft.args)
                        .err()
                        .map(|error| error.message.to_owned())
                        .unwrap_or_default();
                self.form_error = error.reasons.join(" ");
            }
        }
    }

    pub fn change_form(&mut self, mut form: GameForm) {
        form.existing_id = self.draft.existing_id;
        form.favorite = self.draft.favorite;
        self.draft = form;
    }

    pub fn cancel(&mut self) {
        self.generation = self.generation.wrapping_add(1);
        self.dialog.clear();
        self.busy = false;
        self.import_presentation = ImportPresentation::None;
    }
    pub fn begin_add(&mut self) {
        self.generation = self.generation.wrapping_add(1);
        self.draft = GameForm::default();
        self.candidates.clear();
        self.form_error.clear();
        self.executable_error.clear();
        self.working_directory_error.clear();
        self.arguments_error.clear();
        self.form_valid = false;
        self.dialog = "add".into();
        self.import_presentation = ImportPresentation::None;
    }

    pub fn begin_edit(&mut self, game: &Game) {
        self.generation = self.generation.wrapping_add(1);
        self.draft = GameForm::from_game(game);
        self.candidates.clear();
        self.form_error.clear();
        self.executable_error.clear();
        self.working_directory_error.clear();
        self.arguments_error.clear();
        self.form_valid = false;
        self.dialog = "edit".into();
        self.import_presentation = ImportPresentation::None;
    }

    pub fn set_folder(&mut self, path: PathBuf, name: String, candidates: Vec<Candidate>) {
        self.draft.executable.clear();
        self.draft.install_dir = path.to_string_lossy().into_owned();
        if self.draft.name.trim().is_empty() || self.draft.existing_id.is_none() {
            self.draft.name = name;
        }
        self.candidates = candidates;
        if let Some(best) = best_candidate(&self.candidates) {
            self.draft.executable = best.candidate.path.to_string_lossy().into_owned();
        }
    }

    pub fn choose_candidate(&mut self, path: &str) {
        if self
            .candidates
            .iter()
            .any(|candidate| candidate.path.to_string_lossy() == path)
        {
            self.draft.executable = path.to_owned();
        }
    }

    pub fn set_executable(&mut self, path: PathBuf, import_id: Option<&str>) {
        if let Some(id) = import_id {
            if let Some(entry) = self.imports.iter_mut().find(|entry| entry.id == id) {
                entry.executable = Some(path);
                entry.warning.clear();
                entry.enabled = true;
                entry.selected = true;
                return;
            }
        }
        self.draft.executable = path.to_string_lossy().into_owned();
    }

    pub fn set_imports_from_scan(&mut self, rows: Vec<ScanRow>) {
        self.imports = rows
            .into_iter()
            .enumerate()
            .map(|(index, row)| {
                let executable = best_candidate(&row.candidates)
                    .filter(|best| best.clear_best)
                    .map(|best| best.candidate.path);
                ImportEntry {
                    id: format!("folder:{index}"),
                    name: row.suggested_name,
                    detail: row.install_dir.to_string_lossy().into_owned(),
                    selected: true,
                    enabled: true,
                    warning: if executable.is_some() {
                        String::new()
                    } else {
                        row.reason
                            .unwrap_or_else(|| crate::ui::copy::UNRESOLVED.into())
                    },
                    install_dir: row.install_dir,
                    executable,
                    origin: ImportOrigin::Folder,
                }
            })
            .collect();
        self.dialog = "folder-import".into();
        self.import_presentation = if self.imports.is_empty() {
            ImportPresentation::Empty
        } else {
            ImportPresentation::List
        };
        self.import_summary = if self.imports.is_empty() {
            crate::ui::copy::NO_RESULTS.into()
        } else {
            crate::ui::copy::IMPORT_SUMMARY.into()
        };
    }

    pub fn set_steam_games(&mut self, games: Vec<SteamGame>) {
        self.imports = games
            .into_iter()
            .map(|game| ImportEntry {
                id: format!("steam:{}", game.app_id),
                name: game.name.clone(),
                detail: game.install_dir.to_string_lossy().into_owned(),
                selected: true,
                enabled: true,
                warning: if game.executable.is_none() {
                    crate::ui::copy::UNRESOLVED.into()
                } else {
                    String::new()
                },
                install_dir: game.install_dir.clone(),
                executable: game.executable.clone(),
                origin: ImportOrigin::Steam(game),
            })
            .collect();
        self.dialog = "steam-import".into();
        self.import_presentation = if self.imports.is_empty() {
            ImportPresentation::Empty
        } else {
            ImportPresentation::List
        };
        self.import_summary = if self.imports.is_empty() {
            crate::ui::copy::NO_RESULTS.into()
        } else {
            crate::ui::copy::STEAM_GAMES_FOUND.replace("{count}", &self.imports.len().to_string())
        };
    }

    pub fn toggle_import(&mut self, id: &str, selected: bool) {
        if let Some(entry) = self.imports.iter_mut().find(|entry| entry.id == id) {
            if entry.enabled {
                entry.selected = selected;
            }
        }
    }

    pub fn games_to_import(&self) -> (Vec<Game>, ImportSummary) {
        let mut games = Vec::new();
        let mut summary = ImportSummary::default();
        for entry in self.imports.iter().filter(|entry| entry.selected) {
            let game = match &entry.origin {
                ImportOrigin::Folder => entry
                    .executable
                    .as_ref()
                    .filter(|exe| exe.is_file())
                    .and_then(|executable| {
                        Game::new(GameId::random(), entry.name.clone(), executable.clone())
                            .ok()
                            .map(|mut game| {
                                game.install_dir = entry.install_dir.clone();
                                game.working_dir = Some(entry.install_dir.clone());
                                game.source = GameSource::Folder;
                                game
                            })
                    }),
                ImportOrigin::Steam(steam) => {
                    let mut steam = steam.clone();
                    steam.executable = entry.executable.clone();
                    if steam.executable.as_ref().is_some_and(|path| path.is_file()) {
                        steam.into_game().ok()
                    } else {
                        None
                    }
                }
            };
            if let Some(game) = game {
                games.push(game);
            } else {
                summary.no_executable += 1;
            }
        }
        (games, summary)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn folder_candidates_preselect_ranked_candidate_even_when_ambiguous() {
        let path = PathBuf::from("/games/title");
        let selected = path.join("title.exe");
        let candidates = vec![
            Candidate {
                path: selected.clone(),
                score: 20,
                size: 100,
                depth: 0,
            },
            Candidate {
                path: path.join("other.exe"),
                score: 19,
                size: 100,
                depth: 0,
            },
        ];
        let mut state = WorkflowState::default();
        state.set_folder(path, "Title".into(), candidates);
        assert_eq!(state.draft.executable, selected.to_string_lossy());
    }

    #[test]
    fn cancellation_resets_import_presentation_and_invalidates_tasks() {
        let mut state = WorkflowState {
            import_presentation: ImportPresentation::Searching,
            busy: true,
            generation: 12,
            ..Default::default()
        };
        state.cancel();
        assert_eq!(state.import_presentation, ImportPresentation::None);
        assert!(!state.busy);
        assert_eq!(state.generation, 13);
    }

    #[test]
    fn scan_results_map_to_empty_or_list_presentation() {
        let mut state = WorkflowState::default();
        state.set_imports_from_scan(Vec::new());
        assert_eq!(state.import_presentation, ImportPresentation::Empty);
        let row = ScanRow {
            suggested_name: "Game".into(),
            install_dir: PathBuf::from("/games/game"),
            candidates: Vec::new(),
            selected_by_default: true,
            reason: None,
        };
        state.set_imports_from_scan(vec![row]);
        assert_eq!(state.import_presentation, ImportPresentation::List);
    }
}
