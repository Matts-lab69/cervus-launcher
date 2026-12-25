use crate::application::config::{AppConfig, SearchStore, Theme};
use crate::application::controller::ControllerSnapshot;
use crate::domain::game::{Game, GameSource};
use crate::domain::ids::GameId;
use crate::ui::{GameRow, MainWindow};
use slint::{Image, Model, ModelRc, VecModel};
use std::cell::RefCell;
use std::collections::{HashMap, VecDeque};
use std::path::Path;
use std::rc::Rc;
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Default)]
pub struct ViewCache {
    covers: HashMap<String, (crate::ui::media::SourceIdentity, Image)>,
    cover_order: VecDeque<String>,
    pub media_generation: u64,
    banner_id: String,
    banner_source: Option<crate::ui::media::SourceIdentity>,
    preview_source: Option<crate::ui::media::SourceIdentity>,
    icon_preview_source: Option<crate::ui::media::SourceIdentity>,
    detail_icon_source: Option<crate::ui::media::SourceIdentity>,
    expected_detail_icon_source: Option<crate::ui::media::SourceIdentity>,
    pub game_errors: HashMap<String, String>,
    game_rows: Vec<GameRow>,
}

thread_local! {
    static VIEW_CACHE: RefCell<ViewCache> = RefCell::new(ViewCache::default());
}

pub fn with_cache<R>(apply: impl FnOnce(&mut ViewCache) -> R) -> R {
    VIEW_CACHE.with(|cache| apply(&mut cache.borrow_mut()))
}

pub fn apply_snapshot(
    ui: &MainWindow,
    snapshot: &ControllerSnapshot,
    data_path: &str,
    cache: &mut ViewCache,
    initialize_search: bool,
    pending_writes: bool,
) {
    let mut visual = snapshot.config.visual.clone();
    crate::ui::visual_preferences::normalize(&mut visual);
    let config = &snapshot.config;
    let games = snapshot.library.as_ref().map(|library| &library.games);
    let selected = resolve_selection(config.selected_game.as_deref(), games.map(Vec::as_slice));
    let running: std::collections::HashSet<String> =
        snapshot.running.iter().map(ToString::to_string).collect();
    let missing: std::collections::HashSet<String> = snapshot
        .missing_executables
        .iter()
        .map(ToString::to_string)
        .collect();

    let visible = visible_games(snapshot);
    let rows: Vec<GameRow> = visible
        .iter()
        .map(|game| game_row(game, &running, &missing, cache))
        .collect();
    if !game_rows_equal(&cache.game_rows, &rows) {
        cache.game_rows.clone_from(&rows);
        ui.set_games(Rc::new(VecModel::from(rows)).into());
    }
    ui.set_total_games(
        snapshot
            .library
            .as_ref()
            .map(|library| library.games.len())
            .unwrap_or(0) as i32,
    );
    ui.set_selected_id(
        selected
            .map(|game| game.id.to_string())
            .unwrap_or_default()
            .into(),
    );
    let selected_id = selected.map(|game| game.id.to_string()).unwrap_or_default();
    if cache.banner_id != selected_id {
        cache.banner_id = selected_id;
        ui.set_sidebar_banner(Image::default());
    }
    ui.set_detail(
        selected
            .map(|game| game_row(game, &running, &missing, cache))
            .unwrap_or_default(),
    );
    ui.set_detail_install_path(
        selected
            .map(|game| game.install_dir.to_string_lossy().into_owned())
            .unwrap_or_default()
            .into(),
    );
    ui.set_detail_executable_path(
        selected
            .map(|game| game.executable.to_string_lossy().into_owned())
            .unwrap_or_default()
            .into(),
    );
    ui.set_detail_notes(
        selected
            .map(|game| game.notes.clone())
            .unwrap_or_default()
            .into(),
    );
    ui.set_detail_open_steam_before_launch(
        selected.is_some_and(|game| game.open_steam_before_launch),
    );
    ui.set_detail_install_id(
        selected
            .map(|game| game.id.to_string())
            .unwrap_or_default()
            .into(),
    );
    ui.set_detail_arguments(
        selected
            .map(|game| crate::application::arguments::format_arguments(&game.args))
            .unwrap_or_default()
            .into(),
    );
    ui.set_detail_working_directory(
        selected
            .and_then(|game| game.working_dir.as_ref())
            .map(|path| path.to_string_lossy().into_owned())
            .unwrap_or_default()
            .into(),
    );
    ui.set_detail_cover_path(
        selected
            .and_then(|game| game.cover.as_ref())
            .map(|path| path.to_string_lossy().into_owned())
            .unwrap_or_default()
            .into(),
    );
    ui.set_detail_icon_path(
        selected
            .and_then(|game| game.icon.as_ref())
            .map(|path| path.to_string_lossy().into_owned())
            .unwrap_or_default()
            .into(),
    );
    ui.set_detail_environment(
        selected
            .map(|game| {
                game.environment
                    .iter()
                    .map(|(k, v)| format!("{k}={v}"))
                    .collect::<Vec<_>>()
                    .join("\n")
            })
            .unwrap_or_default()
            .into(),
    );
    ui.set_detail_process_priority_index(
        selected
            .map(|game| match game.process_priority {
                crate::domain::game::ProcessPriority::Normal => 0,
                crate::domain::game::ProcessPriority::Low => 1,
                crate::domain::game::ProcessPriority::High => 2,
            })
            .unwrap_or(0),
    );
    ui.set_detail_process_priority_enabled(
        selected.is_some_and(crate::domain::game::Game::supports_process_priority),
    );
    ui.set_loading(snapshot.library.is_none() && snapshot.library_error.is_none());
    ui.set_busy(false);
    ui.set_load_error(
        load_error_text(
            snapshot.config_error.as_deref(),
            snapshot.library_error.as_deref(),
        )
        .into(),
    );
    ui.set_status(single_line(&status_text(snapshot)).into());
    ui.set_status_error(
        snapshot.library_error.is_some()
            || snapshot.config_error.is_some()
            || snapshot.status.is_some(),
    );
    ui.set_save_pending(pending_writes);
    ui.set_data_path(data_path.into());
    if initialize_search {
        ui.set_search(config.search_filter.clone().into());
        ui.set_tutorial_visible(!config.tutorial_completed);
    }
    ui.set_theme_mode(theme_index(config.theme));
    ui.set_section(config.section.min(3) as i32);
    ui.set_configured_accent(visual.accent_color.clone().into());
    ui.set_use_system_accent(visual.use_system_accent);
    ui.set_reduced_effects(visual.reduced_effects);
    ui.set_card_size(visual.card_size as i32);
    ui.set_search_store_index(search_store_index(config.search_store));
    let system_accent = crate::ui::system_accent::read_system_accent();
    ui.set_system_accent_available(system_accent.is_some());
    let accent = system_accent
        .filter(|_| visual.use_system_accent)
        .unwrap_or_else(|| visual.accent_color.clone());
    ui.set_resolved_accent(parse_accent(&accent));
    ui.set_navigation_counts(
        navigation_counts(games.map(|games| games.as_slice()).unwrap_or_default()).into(),
    );
    ui.set_ui_font_family(crate::ui::font_preferences::ui_font_family().into());
}

fn search_store_index(store: SearchStore) -> i32 {
    match store {
        SearchStore::Steam => 0,
        SearchStore::Epic => 1,
        SearchStore::Gog => 2,
        SearchStore::Amazon => 3,
        SearchStore::Itch => 4,
    }
}

fn game_rows_equal(first: &[GameRow], second: &[GameRow]) -> bool {
    first.len() == second.len()
        && first.iter().zip(second).all(|(left, right)| {
            let left_size = left.cover.size();
            let right_size = right.cover.size();
            let covers_equal = (left_size.width == 0
                && left_size.height == 0
                && right_size.width == 0
                && right_size.height == 0)
                || left.cover == right.cover;
            covers_equal
                && left.id == right.id
                && left.name == right.name
                && left.initial == right.initial
                && left.tint == right.tint
                && left.playtime == right.playtime
                && left.last_played == right.last_played
                && left.favorite == right.favorite
                && left.running == right.running
                && left.missing == right.missing
                && left.error == right.error
                && left.source == right.source
        })
}

fn parse_accent(value: &str) -> slint::Color {
    if !crate::ui::visual_preferences::is_valid_hex_color(value) {
        return slint::Color::from_rgb_u8(229, 72, 77);
    }
    let parse = |range| u8::from_str_radix(value.get(range).unwrap_or_default(), 16).ok();
    match (parse(1..3), parse(3..5), parse(5..7)) {
        (Some(red), Some(green), Some(blue)) => slint::Color::from_rgb_u8(red, green, blue),
        _ => slint::Color::from_rgb_u8(229, 72, 77),
    }
}

pub fn apply_workflow(ui: &MainWindow, state: &crate::ui::workflows::WorkflowState) {
    use crate::ui::{CandidateRow, FormData, ImportRow};
    ui.set_busy(state.busy);
    ui.set_import_state(state.import_presentation as i32);
    ui.set_form_valid(state.form_valid && !state.busy);
    ui.set_form_error(state.form_error.clone().into());
    ui.set_form_executable_error(state.executable_error.clone().into());
    ui.set_form_working_directory_error(state.working_directory_error.clone().into());
    ui.set_form_arguments_error(state.arguments_error.clone().into());
    ui.set_import_summary(state.import_summary.clone().into());
    ui.set_dialog(state.dialog.clone().into());
    let form = &state.draft;
    let data = FormData {
        name: form.name.clone().into(),
        install_dir: form.install_dir.clone().into(),
        executable: form.executable.clone().into(),
        arguments: form.args.clone().into(),
        working_dir: form.working_dir.clone().into(),
        cover: form.cover.clone().into(),
        icon: form.icon.clone().into(),
        notes: form.notes.clone().into(),
        open_steam_before_launch: form.open_steam_before_launch,
        environment: form.environment.clone().into(),
    };
    if ui.get_form_data() != data {
        ui.set_form_data(data);
    }
    let candidates: Vec<CandidateRow> = state
        .candidates
        .iter()
        .map(|row| CandidateRow {
            path: row.path.to_string_lossy().into_owned().into(),
            label: row
                .path
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned()
                .into(),
            score: row.score.to_string().into(),
            selected: row.path.to_string_lossy() == form.executable,
        })
        .collect();
    if let Some(model) = sync_model(&ui.get_candidates(), candidates) {
        ui.set_candidates(model);
    }
    let imports: Vec<ImportRow> = state
        .imports
        .iter()
        .map(|row| ImportRow {
            id: row.id.clone().into(),
            name: row.name.clone().into(),
            detail: row.detail.clone().into(),
            selected: row.selected,
            enabled: row.enabled && !state.busy,
            warning: row.warning.clone().into(),
        })
        .collect();
    if let Some(model) = sync_model(&ui.get_imports(), imports) {
        ui.set_imports(model);
    }
    ui.set_import_selected(
        state
            .imports
            .iter()
            .any(|entry| entry.selected && entry.enabled),
    );
}

pub fn navigation_counts(games: &[Game]) -> [i32; 4] {
    [
        games.len(),
        games.iter().filter(|game| game.favorite).count(),
        games
            .iter()
            .filter(|game| game.last_played.is_some())
            .count(),
        games.iter().filter(|game| game.playtime_secs > 0).count(),
    ]
    .map(|count| count.min(i32::MAX as usize) as i32)
}

fn sync_model<T>(current: &ModelRc<T>, rows: Vec<T>) -> Option<ModelRc<T>>
where
    T: Clone + PartialEq + 'static,
{
    let Some(existing) = current.as_any().downcast_ref::<VecModel<T>>() else {
        return Some(ModelRc::new(VecModel::from(rows)));
    };
    if existing.row_count() != rows.len() {
        return Some(ModelRc::new(VecModel::from(rows)));
    }
    for (index, row) in rows.into_iter().enumerate() {
        if existing.row_data(index).as_ref() != Some(&row) {
            existing.set_row_data(index, row);
        }
    }
    None
}

pub fn config_from_preferences(
    current: &AppConfig,
    section: i32,
    _sort: i32,
    _list_view: bool,
    theme: i32,
) -> AppConfig {
    let mut next = current.clone();
    next.theme = match theme {
        1 => Theme::Light,
        2 => Theme::Dark,
        _ => Theme::System,
    };
    next.section = section.clamp(0, 3) as u8;
    next
}

pub fn game_row(
    game: &Game,
    running: &std::collections::HashSet<String>,
    missing: &std::collections::HashSet<String>,
    cache: &mut ViewCache,
) -> GameRow {
    let id = game.id.to_string();
    let cover = game
        .cover
        .as_ref()
        .map(|path| cached_cover(&id, path, cache))
        .unwrap_or_default();
    GameRow {
        id: id.clone().into(),
        name: game.name.clone().into(),
        initial: game
            .name
            .chars()
            .find(|character| character.is_alphanumeric())
            .map(|character| character.to_uppercase().to_string())
            .unwrap_or_else(|| "?".into())
            .into(),
        tint: tint(&game.name),
        cover,
        playtime: format_playtime(game.playtime_secs).into(),
        last_played: game
            .last_played
            .map(format_unix_time)
            .unwrap_or_else(|| crate::ui::copy::NEVER.into())
            .into(),
        favorite: game.favorite,
        running: running.contains(&id),
        missing: missing.contains(&id),
        error: cache
            .game_errors
            .get(&id)
            .cloned()
            .unwrap_or_default()
            .into(),
        source: match game.source {
            GameSource::Manual => crate::ui::copy::SOURCE_MANUAL,
            GameSource::Folder => crate::ui::copy::SOURCE_FOLDER,
            GameSource::Steam { .. } => crate::ui::copy::SOURCE_STEAM,
        }
        .into(),
    }
}

fn cached_cover(id: &str, path: &Path, cache: &mut ViewCache) -> Image {
    if let Some((cached_source, image)) = cache.covers.get(id) {
        if cached_source.path.as_path() == path {
            return image.clone();
        }
    }
    Image::default()
}

/// The coordinator and view must agree on the filtered/sorted model indices.
pub fn visible_games(snapshot: &ControllerSnapshot) -> Vec<&Game> {
    let mut games: Vec<&Game> = snapshot
        .library
        .iter()
        .flat_map(|library| &library.games)
        .collect();
    let needle = snapshot.config.search_filter.trim().to_lowercase();
    games.retain(|game| {
        (needle.is_empty() || game.name.to_lowercase().contains(&needle))
            && match snapshot.config.section {
                1 => game.favorite,
                2 => game.last_played.is_some(),
                3 => game.playtime_secs > 0,
                _ => true,
            }
    });
    games.sort_by_key(|game| game.name.to_lowercase());
    games
}

pub fn prepare_media_generation(
    ui: &MainWindow,
    generation: u64,
    keys: &[crate::ui::media::MediaKey],
    rejected: &[String],
    cache: &mut ViewCache,
) {
    cache.media_generation = generation;
    let preview = keys
        .iter()
        .find(|key| key.id == crate::ui::media_coordinator::FORM_PREVIEW_ID)
        .map(|key| &key.source);
    let icon_preview = keys
        .iter()
        .find(|key| key.id == crate::ui::media_coordinator::FORM_ICON_PREVIEW_ID)
        .map(|key| &key.source);
    if cache.preview_source.as_ref() != preview {
        ui.set_form_cover_preview(Image::default());
        cache.preview_source = None;
    }
    if cache.icon_preview_source.as_ref() != icon_preview {
        ui.set_form_icon_preview(Image::default());
        cache.icon_preview_source = None;
    }
    let detail_icon = keys
        .iter()
        .find(|key| key.id == crate::ui::media_coordinator::DETAIL_ICON_PREVIEW_ID)
        .map(|key| key.source.clone());
    if cache.detail_icon_source.as_ref() != detail_icon.as_ref() {
        ui.set_detail_icon_preview(Image::default());
        cache.detail_icon_source = None;
    }
    cache.expected_detail_icon_source = detail_icon;
    for id in rejected {
        cache.covers.remove(id);
        cache.cover_order.retain(|cached| cached != id);
    }
    for key in keys {
        if cache
            .covers
            .get(&key.id)
            .is_some_and(|(source, _)| source != &key.source)
        {
            cache.covers.remove(&key.id);
            cache.cover_order.retain(|id| id != &key.id);
        }
        if cache.covers.contains_key(&key.id) {
            cache.cover_order.retain(|id| id != &key.id);
            cache.cover_order.push_back(key.id.clone());
        }
    }
    let banner = keys
        .iter()
        .find(|key| {
            key.width == 64
                && key.id != crate::ui::media_coordinator::FORM_ICON_PREVIEW_ID
                && key.id != crate::ui::media_coordinator::FORM_PREVIEW_ID
        })
        .map(|key| &key.source);
    if cache.banner_source.as_ref() != banner {
        ui.set_sidebar_banner(Image::default());
        cache.banner_source = None;
    }
}

pub fn apply_prepared_media(
    ui: &MainWindow,
    prepared: crate::ui::media::PreparedMedia,
    cache: &mut ViewCache,
) {
    if prepared.key.generation != cache.media_generation {
        return;
    }
    let Some(prepared_image) = prepared.image else {
        return;
    };
    let expected = u64::from(prepared_image.width) * u64::from(prepared_image.height) * 4;
    if expected != prepared_image.rgba.len() as u64 || expected > 4 * 1024 * 1024 {
        return;
    }
    let pixels = slint::SharedPixelBuffer::<slint::Rgba8Pixel>::clone_from_slice(
        &prepared_image.rgba,
        prepared_image.width,
        prepared_image.height,
    );
    let image = Image::from_rgba8(pixels);
    if prepared.key.id == crate::ui::media_coordinator::FORM_PREVIEW_ID {
        cache.preview_source = Some(prepared.key.source);
        ui.set_form_cover_preview(image);
        return;
    }
    if prepared.key.id == crate::ui::media_coordinator::FORM_ICON_PREVIEW_ID {
        cache.icon_preview_source = Some(prepared.key.source);
        ui.set_form_icon_preview(image);
        return;
    }
    if prepared.key.id == crate::ui::media_coordinator::DETAIL_ICON_PREVIEW_ID {
        if !detail_icon_result_is_current(
            prepared.key.generation,
            cache.media_generation,
            cache.expected_detail_icon_source.as_ref(),
            &prepared.key.source,
        ) {
            return;
        }
        cache.detail_icon_source = Some(prepared.key.source);
        ui.set_detail_icon_preview(image);
        return;
    }
    if prepared.key.width == 64 {
        if ui.get_selected_id().as_str() == prepared.key.id {
            cache.banner_source = Some(prepared.key.source);
            ui.set_sidebar_banner(image);
        }
        return;
    }
    cache.cover_order.retain(|id| id != &prepared.key.id);
    cache.cover_order.push_back(prepared.key.id.clone());
    cache.covers.insert(
        prepared.key.id.clone(),
        (prepared.key.source, image.clone()),
    );
    for row in &mut cache.game_rows {
        if row.id.as_str() == prepared.key.id {
            row.cover = image.clone();
        }
    }
    while cache.cover_order.len() > 48 {
        if let Some(id) = cache.cover_order.pop_front() {
            cache.covers.remove(&id);
            for row in &mut cache.game_rows {
                if row.id.as_str() == id {
                    row.cover = Image::default();
                }
            }
        }
    }
    let model = ui.get_games();
    if let Some(rows) = model.as_any().downcast_ref::<VecModel<GameRow>>() {
        for (index, row) in cache.game_rows.iter().enumerate() {
            if rows.row_data(index).as_ref() != Some(row) {
                rows.set_row_data(index, row.clone());
            }
        }
    }
    let mut detail = ui.get_detail();
    if detail.id.as_str() == prepared.key.id {
        detail.cover = image;
        ui.set_detail(detail);
    }
}

fn detail_icon_result_is_current(
    result_generation: u64,
    current_generation: u64,
    expected: Option<&crate::ui::media::SourceIdentity>,
    result: &crate::ui::media::SourceIdentity,
) -> bool {
    result_generation == current_generation && expected == Some(result)
}

fn resolve_selection<'a>(selected: Option<&str>, games: Option<&'a [Game]>) -> Option<&'a Game> {
    let games = games?;
    selected.and_then(|value| {
        GameId::parse(value)
            .ok()
            .and_then(|id| games.iter().find(|game| game.id == id))
            .or_else(|| {
                games
                    .iter()
                    .find(|game| game.legacy_id.as_deref() == Some(value))
            })
    })
}

fn theme_index(theme: Theme) -> i32 {
    match theme {
        Theme::System => 0,
        Theme::Light => 1,
        Theme::Dark => 2,
    }
}

fn tint(value: &str) -> slint::Color {
    let hash = value.chars().fold(0x811c9dc5u32, |hash, character| {
        (hash ^ character as u32).wrapping_mul(0x01000193)
    });
    let colors = [
        (53, 132, 228),
        (46, 125, 99),
        (159, 93, 170),
        (190, 112, 55),
        (81, 119, 160),
    ];
    let (red, green, blue) = colors[hash as usize % colors.len()];
    slint::Color::from_rgb_u8(red, green, blue)
}

fn format_playtime(seconds: u64) -> String {
    let hours = seconds / 3600;
    let minutes = seconds % 3600 / 60;
    if hours > 0 {
        crate::ui::copy::PLAYTIME_HOURS_MINUTES
            .replace("{hours}", &hours.to_string())
            .replace("{minutes}", &minutes.to_string())
    } else {
        crate::ui::copy::PLAYTIME_MINUTES.replace("{minutes}", &minutes.to_string())
    }
}

fn format_unix_time(seconds: u64) -> String {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_secs())
        .unwrap_or_default();
    let elapsed = now.saturating_sub(seconds);
    if elapsed < 60 {
        crate::ui::copy::TIME_NOW.into()
    } else if elapsed < 3600 {
        crate::ui::copy::TIME_MINUTES_AGO.replace("{count}", &(elapsed / 60).to_string())
    } else if elapsed < 86_400 {
        crate::ui::copy::TIME_HOURS_AGO.replace("{count}", &(elapsed / 3600).to_string())
    } else {
        crate::ui::copy::TIME_DAYS_AGO.replace("{count}", &(elapsed / 86_400).to_string())
    }
}

fn status_text(snapshot: &ControllerSnapshot) -> String {
    if let Some(error) = &snapshot.config_error {
        return crate::ui::copy::CONFIG_LOAD_ERROR.replace("{error}", error);
    }
    if let Some(status) = &snapshot.status {
        return status.clone();
    }
    if !snapshot.missing_executables.is_empty() {
        return crate::ui::copy::MISSING_EXECUTABLES
            .replace("{count}", &snapshot.missing_executables.len().to_string());
    }
    crate::ui::copy::LIBRARY_READY.replace("{count}", &snapshot.running.len().to_string())
}

fn load_error_text(config_error: Option<&str>, library_error: Option<&str>) -> String {
    if let Some(error) = config_error {
        return single_line(&crate::ui::copy::CONFIG_LOAD_ERROR.replace("{error}", error));
    }
    library_error
        .map(|error| single_line(&crate::ui::copy::LIBRARY_LOAD_ERROR.replace("{error}", error)))
        .unwrap_or_default()
}

fn single_line(message: &str) -> String {
    message.split_whitespace().collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use super::{
        detail_icon_result_is_current, load_error_text, navigation_counts, parse_accent,
        single_line, sync_model, visible_games,
    };
    use crate::application::config::AppConfig;
    use crate::application::controller::ControllerSnapshot;
    use crate::domain::ids::GameId;
    use slint::{Model, ModelRc, VecModel};

    fn media_source(path: &str) -> crate::ui::media::SourceIdentity {
        crate::ui::media::SourceIdentity {
            path: path.into(),
            length: 32,
            modified_nanos: 1,
        }
    }

    #[test]
    fn selected_icon_preview_rejects_old_generation_and_other_games() {
        let first = media_source("/games/first.png");
        let second = media_source("/games/second.png");

        assert!(detail_icon_result_is_current(8, 8, Some(&first), &first));
        assert!(!detail_icon_result_is_current(7, 8, Some(&first), &first));
        assert!(!detail_icon_result_is_current(8, 8, Some(&second), &first));
        assert!(!detail_icon_result_is_current(8, 8, None, &first));
    }

    #[test]
    fn changing_selected_icon_invalidates_old_result_and_accepts_only_current_source() {
        let old = Some(media_source("/games/first.png"));
        let selected = Some(media_source("/games/second.png"));
        assert_ne!(old, selected);
        assert!(selected
            .as_ref()
            .is_some_and(|source| old.as_ref() != Some(source)));
        assert!(!detail_icon_result_is_current(
            9,
            9,
            selected.as_ref(),
            old.as_ref().unwrap()
        ));
        assert!(detail_icon_result_is_current(
            9,
            9,
            selected.as_ref(),
            selected.as_ref().unwrap()
        ));
    }

    #[test]
    fn sync_model_updates_rows_without_replacing_equal_length_model() {
        let model = ModelRc::new(VecModel::from(vec!["first".to_owned(), "old".to_owned()]));
        let before = model.clone();
        let replacement = sync_model(&model, vec!["first".to_owned(), "updated".to_owned()]);
        assert!(replacement.is_none());
        assert_eq!(model, before);
        assert_eq!(model.row_data(0).as_deref(), Some("first"));
        assert_eq!(model.row_data(1).as_deref(), Some("updated"));
    }

    #[test]
    fn load_error_prefers_config_error_then_library_error() {
        assert_eq!(
            load_error_text(Some("invalid config"), Some("library unavailable")),
            crate::ui::copy::CONFIG_LOAD_ERROR.replace("{error}", "invalid config")
        );
        assert_eq!(
            load_error_text(None, Some("library unavailable")),
            crate::ui::copy::LIBRARY_LOAD_ERROR.replace("{error}", "library unavailable")
        );
        assert!(load_error_text(None, None).is_empty());
    }

    #[test]
    fn diagnostic_display_removes_line_breaks_without_losing_words() {
        assert_eq!(
            single_line("invalid\n  config\r\npath"),
            "invalid config path"
        );
        let banner = load_error_text(Some("invalid\n config"), None);
        assert!(!banner.contains('\n'));
        assert!(!banner.contains('\r'));
        assert!(banner.contains("invalid config"));
    }

    #[test]
    fn accent_parser_requires_exact_hash_prefixed_hex() {
        assert_eq!(
            parse_accent("#112233"),
            slint::Color::from_rgb_u8(17, 34, 51)
        );
        assert_eq!(
            parse_accent("x112233"),
            slint::Color::from_rgb_u8(229, 72, 77)
        );
        assert_eq!(
            parse_accent("#112233junk"),
            slint::Color::from_rgb_u8(229, 72, 77)
        );
    }

    #[test]
    fn invalid_stored_visual_values_are_normalized_for_presentation() {
        let mut visual = crate::application::config::VisualPreferences {
            accent_color: "#112233junk".into(),
            card_size: 255,
            ..Default::default()
        };
        crate::ui::visual_preferences::normalize(&mut visual);
        assert_eq!(
            visual.accent_color,
            crate::ui::visual_preferences::DEFAULT_ACCENT
        );
        assert_eq!(visual.card_size, 2);
    }

    #[test]
    fn navigation_counts_use_unfiltered_library_sections() {
        let mut favorite = crate::domain::game::Game::new(
            GameId::random(),
            "Favorite",
            "/games/favorite.exe".into(),
        )
        .unwrap();
        favorite.favorite = true;
        favorite.last_played = Some(10);
        let mut played =
            crate::domain::game::Game::new(GameId::random(), "Played", "/games/played.exe".into())
                .unwrap();
        played.playtime_secs = 1;
        assert_eq!(navigation_counts(&[favorite, played]), [2, 1, 1, 1]);
    }

    #[test]
    fn all_games_are_sorted_by_name_regardless_of_saved_sort_preference() {
        let mut newest =
            crate::domain::game::Game::new(GameId::random(), "Newest", "/games/newest.exe".into())
                .unwrap();
        newest.added_at = 30;
        let mut unplayed = crate::domain::game::Game::new(
            GameId::random(),
            "Unplayed",
            "/games/unplayed.exe".into(),
        )
        .unwrap();
        unplayed.added_at = 20;
        let mut oldest =
            crate::domain::game::Game::new(GameId::random(), "Oldest", "/games/oldest.exe".into())
                .unwrap();
        oldest.added_at = 10;
        oldest.last_played = Some(100);
        let mut library = crate::domain::library::Library::new(
            crate::domain::ids::LibraryId::default_library(),
            "Test",
        );
        library.games = vec![oldest, newest, unplayed];
        let snapshot = ControllerSnapshot {
            library: Some(library),
            config: AppConfig {
                section: 0,
                sort: crate::application::config::SortMode::AddedAt,
                ..Default::default()
            },
            library_error: None,
            config_error: None,
            status: None,
            running: Vec::new(),
            missing_executables: Vec::new(),
        };

        let visible = visible_games(&snapshot);
        assert_eq!(
            visible
                .iter()
                .map(|game| game.name.as_str())
                .collect::<Vec<_>>(),
            ["Newest", "Oldest", "Unplayed"]
        );
        assert!(visible
            .iter()
            .any(|game| game.name == "Unplayed" && game.last_played.is_none()));
    }

    #[test]
    fn section_filters_keep_favorites_recent_and_most_played_distinct() {
        let mut favorite =
            crate::domain::game::Game::new(GameId::random(), "Zulu", "/games/zulu.exe".into())
                .unwrap();
        favorite.favorite = true;
        favorite.last_played = Some(10);
        favorite.playtime_secs = 1;
        let mut recent =
            crate::domain::game::Game::new(GameId::random(), "Alpha", "/games/alpha.exe".into())
                .unwrap();
        recent.last_played = Some(20);
        let other =
            crate::domain::game::Game::new(GameId::random(), "Beta", "/games/beta.exe".into())
                .unwrap();
        let mut library = crate::domain::library::Library::new(
            crate::domain::ids::LibraryId::default_library(),
            "Test",
        );
        library.games = vec![favorite, recent, other];

        for (section, expected) in [
            (1, vec!["Zulu"]),
            (2, vec!["Alpha", "Zulu"]),
            (3, vec!["Zulu"]),
        ] {
            let snapshot = ControllerSnapshot {
                library: Some(library.clone()),
                config: AppConfig {
                    section,
                    ..Default::default()
                },
                library_error: None,
                config_error: None,
                status: None,
                running: Vec::new(),
                missing_executables: Vec::new(),
            };
            assert_eq!(
                visible_games(&snapshot)
                    .iter()
                    .map(|game| game.name.as_str())
                    .collect::<Vec<_>>(),
                expected
            );
        }
    }
}
