use std::path::PathBuf;

fn default_schema_version() -> u32 {
    1
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum Theme {
    #[default]
    System,
    Light,
    Dark,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum SortMode {
    #[default]
    Name,
    LastPlayed,
    Playtime,
    AddedAt,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum ViewMode {
    #[default]
    Grid,
    List,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum SearchStore {
    #[default]
    Steam,
    Epic,
    Gog,
    Amazon,
    Itch,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct VisualPreferences {
    pub accent_color: String,
    pub use_system_accent: bool,
    pub reduced_effects: bool,
    pub card_size: u8,
}

impl Default for VisualPreferences {
    fn default() -> Self {
        Self {
            accent_color: "#e5484d".into(),
            use_system_accent: false,
            reduced_effects: false,
            card_size: 1,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct AppConfig {
    #[serde(default = "default_schema_version")]
    pub schema_version: u32,
    #[serde(default)]
    pub library_roots: Vec<PathBuf>,
    #[serde(default)]
    pub selected_game: Option<String>,
    #[serde(default)]
    pub theme: Theme,
    #[serde(default = "default_width")]
    pub window_width: u32,
    #[serde(default = "default_height")]
    pub window_height: u32,
    #[serde(default)]
    pub sort: SortMode,
    #[serde(default)]
    pub search_filter: String,
    #[serde(default)]
    pub view_mode: ViewMode,
    #[serde(default)]
    pub section: u8,
    #[serde(default)]
    pub visual: VisualPreferences,
    #[serde(default)]
    pub search_store: SearchStore,
    #[serde(default)]
    pub tutorial_completed: bool,
}

fn default_width() -> u32 {
    1000
}
fn default_height() -> u32 {
    650
}

impl Default for AppConfig {
    fn default() -> Self {
        Self::new()
    }
}

impl AppConfig {
    pub fn new() -> Self {
        AppConfig {
            schema_version: 1,
            library_roots: Vec::new(),
            selected_game: None,
            theme: Theme::System,
            window_width: default_width(),
            window_height: default_height(),
            sort: SortMode::Name,
            search_filter: String::new(),
            view_mode: ViewMode::Grid,
            section: 0,
            visual: VisualPreferences::default(),
            search_store: SearchStore::default(),
            tutorial_completed: false,
        }
    }
}

#[cfg(test)]
mod web_search_preference_tests {
    use super::{AppConfig, SearchStore};

    #[test]
    fn old_config_defaults_search_store_and_new_choice_round_trips() {
        let old: AppConfig = toml::from_str("schema_version = 1").unwrap();
        assert_eq!(old.search_store, SearchStore::Steam);

        let mut config = old;
        config.search_store = SearchStore::Itch;
        let serialized = toml::to_string(&config).unwrap();
        let loaded: AppConfig = toml::from_str(&serialized).unwrap();
        assert_eq!(loaded.search_store, SearchStore::Itch);
    }
}
