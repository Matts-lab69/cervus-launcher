use crate::application::config::AppConfig;
use crate::application::scanner::{Candidate, ScanRow};
use crate::domain::game::Game;
use crate::infra::steam::SteamGame;
use crate::ui::dialogs::DialogPurpose;
use crate::ui::game_form::GameForm;
use std::path::PathBuf;

pub enum ControllerCommand {
    RetryLoad,
    RetrySave,
    Select(Option<String>),
    Filter(String),
    Add(Game),
    Edit(Game),
    Remove(String),
    ToggleFavorite(String),
    UpdateConfig(AppConfig),
    UpdateSearchStore(i32),
    SetTutorialCompleted(bool),
    UpdatePreferences {
        section: i32,
        sort: i32,
        list_view: bool,
        theme: i32,
    },
    UpdateVisualPreferences {
        accent_color: String,
        use_system_accent: bool,
        reduced_effects: bool,
        card_size: i32,
    },
    VisibleRange {
        first: i32,
        last: i32,
    },
    BeginAdd,
    BeginEdit(String),
    FormChanged(GameForm),
    SubmitForm,
    CandidateSelected(String),
    RequestDialog {
        purpose: DialogPurpose,
        title: String,
        target: String,
    },
    TaskCompleted(u64, TaskResult),
    ImportToggled {
        id: String,
        selected: bool,
    },
    ConfirmImport,
    DiscoverSteam,
    CancelWorkflow,
    ShowDialog(String),
    Launch(String),
    CancelLaunch(String),
    LaunchCompleted(
        String,
        Result<Box<dyn crate::application::ports::RunningProcess>, String>,
    ),
    OptiBep {
        id: String,
        action: String,
        variant: i32,
    },
    OptiBepCompleted {
        id: String,
        action: String,
        result: Result<(), String>,
    },
    OptiBepDetectionCompleted {
        id: String,
        generation: u64,
        suggestion: String,
        installed: bool,
        detected_variant: Option<i32>,
        protected: bool,
        unity_detected: Option<bool>,
    },
    OptiBepVariantSelected {
        id: String,
        variant: i32,
    },
    UnrealOptimizer {
        id: String,
        action: String,
        profile: i32,
        read_only: bool,
        confirmed_anticheat: bool,
    },
    UnrealConfigPicked {
        id: String,
        action: String,
        profile: i32,
        read_only: bool,
        confirmed_anticheat: bool,
        path: PathBuf,
    },
    UnrealOptimizerCompleted {
        id: String,
        status: String,
        success: bool,
    },
    UnrealDetectionCompleted {
        id: String,
        anticheat: bool,
        status: String,
        unreal_detected: Option<bool>,
    },
    Stop(String),
    OpenFolder(Option<String>),
    OpenSearch(String),
    ShortcutAction {
        id: String,
        remove: bool,
    },
    Geometry(u32, u32),
    PrepareClose,
    Tick,
    ArtworkReady(
        crate::domain::ids::GameId,
        String,
        Vec<(crate::infra::artwork::ArtworkKind, PathBuf)>,
    ),
    ApplyManualArtwork {
        game_id: String,
        path: PathBuf,
    },
    Shutdown,
}

pub enum TaskResult {
    Picked(DialogPurpose, String, Result<Option<PathBuf>, String>),
    Folder(Result<(PathBuf, String, Vec<Candidate>), String>),
    Library(Result<Vec<ScanRow>, String>),
    Steam(Result<Vec<SteamGame>, String>),
    SteamNotInstalled,
    WebSearch(Result<(), String>),
}
