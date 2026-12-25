use crate::domain::errors::DomainError;
use crate::domain::ids::GameId;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
pub enum GameSource {
    #[default]
    Manual,
    Folder,
    Steam {
        app_id: u32,
    },
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
pub enum Platform {
    #[default]
    Native,
    Steam,
    Epic,
    Gog,
    #[serde(other)]
    Unknown,
}
#[derive(Debug, Clone, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
pub enum InstallStatus {
    #[default]
    NotInstalled,
    Installed,
    Installing {
        progress: u8,
    },
    Failed(String),
    #[serde(other)]
    Unknown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
pub enum ProcessPriority {
    #[default]
    Normal,
    Low,
    High,
}

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Game {
    pub id: GameId,
    pub name: String,
    pub install_dir: PathBuf,
    pub executable: PathBuf,
    #[serde(default)]
    pub process_priority: ProcessPriority,
    #[serde(default)]
    pub args: Vec<String>,
    #[serde(default)]
    pub environment: BTreeMap<String, String>,
    pub working_dir: Option<PathBuf>,
    pub cover: Option<PathBuf>,
    #[serde(default)]
    pub source: GameSource,
    #[serde(default)]
    pub added_at: u64,
    #[serde(default)]
    pub last_played: Option<u64>,
    #[serde(default)]
    pub playtime_secs: u64,
    #[serde(default)]
    pub favorite: bool,
    #[serde(default)]
    pub open_steam_before_launch: bool,
    #[serde(default)]
    pub notes: String,
    #[serde(default)]
    pub platform: Platform,
    #[serde(default)]
    pub install_status: InstallStatus,
    #[serde(default)]
    pub icon: Option<PathBuf>,
    #[serde(default)]
    pub banner: Option<PathBuf>,
    #[serde(default)]
    pub legacy_id: Option<String>,
    #[serde(default)]
    pub legacy_launch_args: Option<String>,
    #[serde(default)]
    pub legacy_metadata: Option<toml::Table>,
}
impl Game {
    pub fn new(
        id: GameId,
        name: impl Into<String>,
        executable: PathBuf,
    ) -> Result<Self, DomainError> {
        let name = name.into();
        if name.trim().is_empty() {
            return Err(DomainError::InvalidName);
        }
        if executable.as_os_str().is_empty() || executable.to_string_lossy().trim().is_empty() {
            return Err(DomainError::InvalidExecutable(executable));
        }
        let install_dir = executable
            .parent()
            .filter(|parent| !parent.as_os_str().is_empty())
            .unwrap_or_else(|| Path::new("."))
            .to_path_buf();
        Ok(Self {
            id,
            name,
            install_dir,
            executable,
            process_priority: ProcessPriority::Normal,
            args: Vec::new(),
            environment: BTreeMap::new(),
            working_dir: None,
            cover: None,
            source: GameSource::Manual,
            added_at: 0,
            last_played: None,
            playtime_secs: 0,
            favorite: false,
            open_steam_before_launch: false,
            notes: String::new(),
            platform: Platform::Native,
            install_status: InstallStatus::NotInstalled,
            icon: None,
            banner: None,
            legacy_id: None,
            legacy_launch_args: None,
            legacy_metadata: None,
        })
    }
    pub fn executable_identity(&self) -> String {
        normalized_path(&self.executable)
    }

    pub fn supports_process_priority(&self) -> bool {
        self.platform == Platform::Native
            && !matches!(self.source, GameSource::Steam { .. })
            && self
                .executable
                .extension()
                .is_some_and(|extension| extension.eq_ignore_ascii_case("exe"))
    }
}

pub fn normalized_path(path: &Path) -> String {
    let canonical = path
        .canonicalize()
        .unwrap_or_else(|_| lexical_normalize(path));
    let value = canonical.to_string_lossy().into_owned();
    if cfg!(windows) {
        value.to_lowercase()
    } else {
        value
    }
}

fn lexical_normalize(path: &Path) -> PathBuf {
    let mut output = PathBuf::new();
    for component in path.components() {
        match component {
            std::path::Component::CurDir => {}
            std::path::Component::ParentDir => match output.components().next_back() {
                Some(std::path::Component::Normal(_)) => {
                    output.pop();
                }
                _ if !path.is_absolute() => output.push(component.as_os_str()),
                _ => {}
            },
            other => output.push(other.as_os_str()),
        }
    }
    output
}
