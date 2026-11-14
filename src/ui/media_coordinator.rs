use crate::application::controller::ControllerSnapshot;
use crate::ui::media::{MediaKey, MediaWorker, SourceIdentity};
use crate::ui::{view, MainWindow};
use std::collections::HashSet;
use std::path::PathBuf;

pub const FORM_PREVIEW_ID: &str = "form-preview";
pub const FORM_ICON_PREVIEW_ID: &str = "form-icon-preview";

/// Coordinates media on the controller worker; never opens files on the UI thread.
pub struct MediaCoordinator {
    worker: MediaWorker,
    range: (i32, i32),
    signature: Vec<MediaKey>,
    selected: Option<String>,
    generation: u64,
    submitted: HashSet<MediaKey>,
    rejected: Vec<String>,
    form_preview: Option<PathBuf>,
    form_icon_preview: Option<PathBuf>,
}

impl MediaCoordinator {
    pub fn new(data_dir: PathBuf) -> Self {
        Self {
            worker: MediaWorker::new(data_dir),
            range: (0, 7),
            signature: Vec::new(),
            selected: None,
            generation: 0,
            submitted: HashSet::new(),
            rejected: Vec::new(),
            form_preview: None,
            form_icon_preview: None,
        }
    }

    pub fn set_range(&mut self, first: i32, last: i32) {
        self.range = (first, last);
    }

    pub fn set_form_preview(&mut self, workflow: &crate::ui::workflows::WorkflowState) {
        self.form_preview = matches!(workflow.dialog.as_str(), "add" | "edit")
            .then(|| PathBuf::from(&workflow.draft.cover))
            .filter(|path| !path.as_os_str().is_empty());
        self.form_icon_preview = matches!(workflow.dialog.as_str(), "add" | "edit")
            .then(|| PathBuf::from(&workflow.draft.icon))
            .filter(|path| !path.as_os_str().is_empty());
    }

    pub fn generation(&self) -> u64 {
        self.generation
    }

    pub fn keys(&self) -> Vec<MediaKey> {
        self.signature.clone()
    }

    pub fn rejected_ids(&self) -> Vec<String> {
        self.rejected.clone()
    }

    pub fn refresh(&mut self, snapshot: &ControllerSnapshot) {
        let visible = view::visible_games(snapshot);
        let width = [288, 352, 416][usize::from(snapshot.config.visual.card_size.min(2))];
        let mut keys = Vec::new();
        let mut rejected = Vec::new();
        if !append_keys(
            &mut keys,
            FORM_PREVIEW_ID.into(),
            self.form_preview.as_ref(),
            &[288],
        ) {
            rejected.push(FORM_PREVIEW_ID.into());
        }
        if !append_keys(
            &mut keys,
            FORM_ICON_PREVIEW_ID.into(),
            self.form_icon_preview.as_ref(),
            &[288],
        ) {
            rejected.push(FORM_ICON_PREVIEW_ID.into());
        }
        let selected = snapshot.config.selected_game.clone();
        let selected_has_thumbnail = snapshot
            .library
            .as_ref()
            .and_then(|library| {
                library
                    .games
                    .iter()
                    .find(|game| selected.as_deref() == Some(game.id.to_string().as_str()))
            })
            .is_some_and(|game| {
                game.cover
                    .as_ref()
                    .is_some_and(|path| SourceIdentity::read(path).is_some())
            });
        if let Some(game) = snapshot.library.as_ref().and_then(|library| {
            library
                .games
                .iter()
                .find(|game| selected.as_deref() == Some(game.id.to_string().as_str()))
        }) {
            if !append_keys(
                &mut keys,
                game.id.to_string(),
                game.cover.as_ref(),
                &[64, width],
            ) {
                rejected.push(game.id.to_string());
            }
        }
        if let Some((start, end)) = checked_range(self.range, visible.len(), selected_has_thumbnail)
        {
            for game in &visible[start..end] {
                if !append_keys(
                    &mut keys,
                    game.id.to_string(),
                    game.cover.as_ref(),
                    &[width],
                ) {
                    rejected.push(game.id.to_string());
                }
            }
        }
        if self.signature != keys || self.selected != selected || self.rejected != rejected {
            self.generation = self.generation.wrapping_add(1);
            self.submitted.clear();
            self.signature = keys;
            self.selected = selected;
            self.rejected = rejected;
        }
        for key in &self.signature {
            let mut key = key.clone();
            key.generation = self.generation;
            if !self.submitted.contains(&key) {
                let priority = key.id == FORM_PREVIEW_ID
                    || key.id == FORM_ICON_PREVIEW_ID
                    || self.selected.as_deref() == Some(key.id.as_str());
                if self.worker.request(key.clone(), priority) {
                    self.submitted.insert(key);
                }
            }
        }
    }

    pub fn publish_ready(&mut self, ui: &slint::Weak<MainWindow>) {
        while let Some(prepared) = self.worker.try_recv() {
            if prepared.key.generation != self.generation || !self.submitted.contains(&prepared.key)
            {
                continue;
            }
            let _ = ui.upgrade_in_event_loop(move |ui| {
                view::with_cache(|cache| view::apply_prepared_media(&ui, prepared, cache));
            });
        }
    }
}

fn append_keys(
    keys: &mut Vec<MediaKey>,
    id: String,
    path: Option<&PathBuf>,
    widths: &[u32],
) -> bool {
    let Some(source) = path.and_then(|path| SourceIdentity::read(path)) else {
        return false;
    };
    for width in widths {
        let key = MediaKey {
            id: id.clone(),
            source: source.clone(),
            width: *width,
            generation: 0,
        };
        if !keys.contains(&key) {
            keys.push(key);
        }
    }
    true
}

/// Returns an exclusive end, bounded by the prepared-image working set.
fn checked_range(
    range: (i32, i32),
    len: usize,
    selected_has_thumbnail: bool,
) -> Option<(usize, usize)> {
    if range.0 > range.1 || range.1 < 0 || len == 0 {
        return None;
    }
    let first = usize::try_from(range.0.max(0)).ok()?.min(len);
    let last = usize::try_from(range.1).ok()?.saturating_add(1).min(len);
    let capacity = if selected_has_thumbnail { 47 } else { 48 };
    let last = last.min(first.saturating_add(capacity));
    (first < last).then_some((first, last))
}

#[cfg(test)]
mod tests {
    use super::{checked_range, MediaCoordinator};

    #[test]
    fn visible_ranges_reject_inversion_and_bound_prefetch() {
        assert_eq!(checked_range((5, 2), 10, false), None);
        assert_eq!(checked_range((-10, -1), 10, false), None);
        assert_eq!(checked_range((10, 11), 10, false), None);
        assert_eq!(checked_range((0, i32::MAX), 500, false), Some((0, 48)));
        assert_eq!(checked_range((0, i32::MAX), 500, true), Some((0, 47)));
        assert_eq!(checked_range((-1, 5), 10, false), Some((0, 6)));
        assert_eq!(checked_range((0, 1), 0, false), None);
    }

    #[test]
    fn selected_thumbnail_reserves_capacity_and_range_change_advances_generation() {
        assert_eq!(checked_range((0, i32::MAX), 500, true), Some((0, 47)));

        let directory = tempfile::tempdir().unwrap();
        let cover = directory.path().join("cover.png");
        std::fs::write(&cover, b"not decoded by coordinator").unwrap();
        let mut first = crate::domain::game::Game::new(
            crate::domain::ids::GameId::random(),
            "first",
            directory.path().join("first.exe"),
        )
        .unwrap();
        first.cover = Some(cover.clone());
        let mut second = crate::domain::game::Game::new(
            crate::domain::ids::GameId::random(),
            "second",
            directory.path().join("second.exe"),
        )
        .unwrap();
        second.cover = Some(cover);
        let mut third = crate::domain::game::Game::new(
            crate::domain::ids::GameId::random(),
            "third",
            directory.path().join("third.exe"),
        )
        .unwrap();
        third.cover = first.cover.clone();
        let mut config = crate::application::config::AppConfig::new();
        config.selected_game = Some(third.id.to_string());
        let snapshot = crate::application::controller::ControllerSnapshot {
            library: Some(crate::domain::library::Library::new(
                crate::domain::ids::LibraryId::default_library(),
                "test",
            )),
            config,
            library_error: None,
            config_error: None,
            status: None,
            running: Vec::new(),
            missing_executables: Vec::new(),
        };
        let mut snapshot = snapshot;
        snapshot.library.as_mut().unwrap().games = vec![first, second, third];

        let mut coordinator = MediaCoordinator::new(directory.path().to_path_buf());
        coordinator.set_range(0, 0);
        coordinator.refresh(&snapshot);
        let first_generation = coordinator.generation();
        coordinator.set_range(1, 1);
        coordinator.refresh(&snapshot);
        assert!(coordinator.generation() > first_generation);
    }
}
