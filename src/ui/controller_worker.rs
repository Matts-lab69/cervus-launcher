use crate::application::config::AppConfig;
use crate::application::scanner::{Candidate, ScanRow};
use crate::domain::game::Game;
use crate::infra::steam::SteamGame;
use crate::ui::dialogs::DialogPurpose;
use crate::ui::game_form::GameForm;
use std::{path::PathBuf, sync::mpsc};

pub enum ControllerCommand {
    EditGameField {
        request_id: String,
        id: String,
        field: crate::application::inline_edit::GameField,
        value: crate::application::inline_edit::GameFieldValue,
    },
    InlineNameCompleted {
        request_id: String,
        id: String,
        result: Result<(), String>,
    },
    InlineGameFieldCompleted {
        request_id: String,
        id: String,
        result: Result<(), String>,
    },
    RetryLoad,
    RetrySave,
    Select(Option<String>),
    Filter(String),
    Add(Game),
    Edit(Game),
    Remove(String),
    ToggleFavorite(String),
    ResetStatistics(String),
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
    OptimizerMutation(String),
    Stop(String),
    OpenFolder(Option<String>),
    OpenSearch(String),
    ShortcutAction {
        id: String,
        remove: bool,
    },
    ShortcutLocationAction {
        id: String,
        location: crate::infra::shortcuts::ShortcutLocation,
        create: bool,
    },
    Geometry(u32, u32),
    InlineCloseBarrier(mpsc::Sender<()>),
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
