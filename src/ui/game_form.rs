use crate::application::arguments::parse_arguments;
use crate::domain::game::{normalized_path, Game, GameSource};
use crate::domain::ids::GameId;
use std::collections::BTreeMap;
use std::fs::File;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct GameForm {
    pub existing_id: Option<GameId>,
    pub name: String,
    pub executable: String,
    pub install_dir: String,
    pub args: String,
    pub environment: String,
    pub working_dir: String,
    pub cover: String,
    pub icon: String,
    pub notes: String,
    pub favorite: bool,
    pub open_steam_before_launch: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct FormValidationError {
    pub reasons: Vec<String>,
}

impl GameForm {
    pub fn from_game(game: &Game) -> Self {
        Self {
            existing_id: Some(game.id),
            name: game.name.clone(),
            executable: game.executable.to_string_lossy().into_owned(),
            install_dir: game.install_dir.to_string_lossy().into_owned(),
            args: crate::application::arguments::format_arguments(&game.args),
            environment: game
                .environment
                .iter()
                .map(|(key, value)| format!("{key}={value}"))
                .collect::<Vec<_>>()
                .join("\n"),
            working_dir: game
                .working_dir
                .as_deref()
                .map(path_text)
                .unwrap_or_default(),
            cover: game.cover.as_deref().map(path_text).unwrap_or_default(),
            icon: game.icon.as_deref().map(path_text).unwrap_or_default(),
            notes: game.notes.clone(),
            favorite: game.favorite,
            open_steam_before_launch: game.open_steam_before_launch,
        }
    }

    pub fn validate(&self, library: &[Game]) -> Result<Game, FormValidationError> {
        let mut reasons = Vec::new();
        let name = self.name.trim();
        if name.is_empty() {
            reasons.push(crate::ui::copy::ENTER_GAME_NAME.into());
        }
        let executable = PathBuf::from(self.executable.trim());
        if executable.as_os_str().is_empty() {
            reasons.push(crate::ui::copy::SELECT_GAME_EXECUTABLE.into());
        } else {
            if !supported_executable(&executable) {
                reasons.push(crate::ui::copy::SUPPORTED_EXECUTABLE_TYPES.into());
            }
            match executable_metadata(&executable) {
                Ok(metadata) if metadata.is_file() => {
                    if File::open(&executable).is_err() {
                        reasons.push(crate::ui::copy::EXECUTABLE_UNREADABLE.into());
                    }
                }
                _ => reasons.push(crate::ui::copy::EXECUTABLE_NOT_FILE.into()),
            }
            let identity = normalized_path(&executable);
            if library.iter().any(|game| {
                Some(game.id) != self.existing_id && normalized_path(&game.executable) == identity
            }) {
                reasons.push(crate::ui::copy::EXECUTABLE_ALREADY_IN_LIBRARY.into());
            }
        }
        let working_dir = optional_path(&self.working_dir);
        if let Some(path) = working_dir.as_ref() {
            if !path.is_dir() {
                reasons.push(crate::ui::copy::WORKING_FOLDER_NOT_FOUND.into());
            }
        }
        let args = match parse_arguments(&self.args) {
            Ok(args) => args,
            Err(error) => {
                reasons.push(error.message.into());
                Vec::new()
            }
        };
        let mut environment: BTreeMap<String, String> = BTreeMap::new();
        for row in self.environment.lines() {
            let Some((key, value)) = row.split_once('=') else {
                reasons.push("Cada variable de entorno debe usar NOMBRE=valor".into());
                continue;
            };
            let valid_name = (key.as_bytes().first().is_some_and(u8::is_ascii_alphabetic)
                || key.starts_with('_'))
                && key
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_');
            if !valid_name || value.contains('\0') {
                reasons.push("Nombre o valor de variable de entorno no válido".into());
            } else if environment
                .keys()
                .any(|known| known.eq_ignore_ascii_case(key))
            {
                reasons.push("No se permiten nombres de variable duplicados".into());
            } else {
                environment.insert(key.to_owned(), value.to_owned());
            }
        }
        if !reasons.is_empty() {
            return Err(FormValidationError { reasons });
        }

        let install_dir = optional_path(&self.install_dir)
            .or_else(|| executable.parent().map(Path::to_path_buf))
            .unwrap_or_default();
        let existing = self
            .existing_id
            .and_then(|id| library.iter().find(|game| game.id == id));
        Ok(Game {
            id: self.existing_id.unwrap_or_else(GameId::random),
            name: name.to_owned(),
            install_dir,
            executable,
            process_priority: existing
                .map(|game| game.process_priority)
                .unwrap_or_default(),
            args,
            environment,
            working_dir,
            cover: optional_path(&self.cover),
            source: existing
                .map(|game| game.source.clone())
                .unwrap_or(GameSource::Manual),
            added_at: existing.map(|game| game.added_at).unwrap_or_else(now_unix),
            last_played: existing.and_then(|game| game.last_played),
            playtime_secs: existing.map(|game| game.playtime_secs).unwrap_or_default(),
            favorite: self.favorite,
            open_steam_before_launch: self.open_steam_before_launch,
            notes: self.notes.clone(),
            platform: existing.map(|game| game.platform).unwrap_or_default(),
            install_status: existing
                .map(|game| game.install_status.clone())
                .unwrap_or_default(),
            icon: optional_path(&self.icon).or_else(|| existing.and_then(|game| game.icon.clone())),
            banner: existing.and_then(|game| game.banner.clone()),
            legacy_id: existing.and_then(|game| game.legacy_id.clone()),
            legacy_launch_args: existing.and_then(|game| game.legacy_launch_args.clone()),
            legacy_metadata: existing.and_then(|game| game.legacy_metadata.clone()),
        })
    }
}

fn optional_path(value: &str) -> Option<PathBuf> {
    let value = value.trim();
    (!value.is_empty()).then(|| PathBuf::from(value))
}

fn path_text(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

fn supported_executable(path: &Path) -> bool {
    path.extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| {
            ["exe", "bat", "cmd", "lnk"]
                .iter()
                .any(|supported| extension.eq_ignore_ascii_case(supported))
        })
}

fn executable_metadata(path: &Path) -> std::io::Result<std::fs::Metadata> {
    std::fs::metadata(path)
}

fn now_unix() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_secs())
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    fn valid_form(path: &Path) -> GameForm {
        GameForm {
            name: "Juego Ñ".into(),
            executable: path.to_string_lossy().into(),
            install_dir: path.parent().map(path_text).unwrap_or_default(),
            args: "--flag \"two words\" \"\"".into(),
            ..GameForm::default()
        }
    }

    #[test]
    fn validates_game_and_arguments_without_native_ui() {
        let temp = tempdir().unwrap();
        let exe = temp.path().join("juego.EXE");
        std::fs::write(&exe, b"x").unwrap();
        let game = valid_form(&exe).validate(&[]).unwrap();
        assert_eq!(game.name, "Juego Ñ");
        assert_eq!(game.args, vec!["--flag", "two words", ""]);
        assert!(game.added_at > 0);
    }

    #[test]
    fn reports_missing_executable_duplicate_and_unclosed_quotes() {
        let temp = tempdir().unwrap();
        let exe = temp.path().join("juego.exe");
        std::fs::write(&exe, b"x").unwrap();
        let existing = valid_form(&exe).validate(&[]).unwrap();
        let mut form = valid_form(&exe);
        form.args = "\"broken".into();
        let errors = form.validate(std::slice::from_ref(&existing)).unwrap_err();
        assert!(errors
            .reasons
            .iter()
            .any(|reason| reason.contains("ya está")));
        assert!(errors
            .reasons
            .iter()
            .any(|reason| reason.contains("comillas")));
        form.executable = temp.path().join("missing.exe").to_string_lossy().into();
        assert!(form
            .validate(&[])
            .unwrap_err()
            .reasons
            .iter()
            .any(|reason| reason.contains("no existe")));
    }

    #[test]
    fn edits_keep_id_and_ignore_self_duplicate() {
        let temp = tempdir().unwrap();
        let exe = temp.path().join("game.exe");
        std::fs::write(&exe, b"x").unwrap();
        let original = valid_form(&exe).validate(&[]).unwrap();
        let edited = GameForm::from_game(&original)
            .validate(std::slice::from_ref(&original))
            .unwrap();
        assert_eq!(edited.id, original.id);
        assert_eq!(edited.added_at, original.added_at);
    }

    #[test]
    fn icon_selection_is_saved_and_existing_icon_survives_editing() {
        let temp = tempdir().unwrap();
        let exe = temp.path().join("game.exe");
        let icon = temp.path().join("game-icon.png");
        std::fs::write(&exe, b"x").unwrap();
        std::fs::write(&icon, b"image").unwrap();
        let mut form = valid_form(&exe);
        form.icon = icon.to_string_lossy().into_owned();
        let game = form.validate(&[]).unwrap();
        assert_eq!(game.icon.as_deref(), Some(icon.as_path()));

        let edited = GameForm::from_game(&game)
            .validate(std::slice::from_ref(&game))
            .unwrap();
        assert_eq!(edited.icon, game.icon);
    }

    #[test]
    fn steam_preference_survives_form_round_trip() {
        let temp = tempdir().unwrap();
        let exe = temp.path().join("game.exe");
        std::fs::write(&exe, b"x").unwrap();
        let mut form = valid_form(&exe);
        form.open_steam_before_launch = true;
        let game = form.validate(&[]).unwrap();
        let edited = GameForm::from_game(&game)
            .validate(std::slice::from_ref(&game))
            .unwrap();
        assert!(edited.open_steam_before_launch);
    }

    #[test]
    fn environment_names_are_validated_and_persist_through_form() {
        let temp = tempdir().unwrap();
        let exe = temp.path().join("game.exe");
        std::fs::write(&exe, b"x").unwrap();
        let mut form = valid_form(&exe);
        form.environment = "GAME_HOME=C:\\Games\\X\nEMPTY=".into();
        let game = form.validate(&[]).unwrap();
        assert_eq!(game.environment.get("EMPTY").map(String::as_str), Some(""));
        assert_eq!(
            GameForm::from_game(&game)
                .validate(std::slice::from_ref(&game))
                .unwrap()
                .environment,
            game.environment
        );
        form.environment = "BAD-NAME=value".into();
        assert!(form.validate(&[]).is_err());
        form.environment = "Path=one\nPATH=two".into();
        assert!(form.validate(&[]).is_err());
    }

    #[test]
    fn missing_environment_deserializes_to_empty_for_old_library_records() {
        let game = Game::new(GameId::random(), "Game", PathBuf::from("game.exe")).unwrap();
        let mut value = toml::Value::try_from(game).unwrap();
        value.as_table_mut().unwrap().remove("environment");
        let restored: Game = value.try_into().unwrap();
        assert!(restored.environment.is_empty());
    }
}
