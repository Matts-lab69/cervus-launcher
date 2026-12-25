use crate::application::arguments::parse_arguments;
use crate::domain::game::normalized_path;
use crate::domain::ids::GameId;
use crate::domain::library::Library;
use std::path::PathBuf;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum GameField {
    Name,
    Executable,
    InstallDirectory,
    Arguments,
    WorkingDirectory,
    Cover,
    Icon,
    Notes,
    OpenSteamBeforeLaunch,
    Environment,
    ProcessPriority,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GameFieldValue {
    Text(String),
    Boolean(bool),
}

/// Validate one field and apply it to the latest game snapshot, preserving every other field.
pub fn apply(
    library: &mut Library,
    id: GameId,
    field: GameField,
    value: GameFieldValue,
) -> Result<(), String> {
    let current = library
        .find(&id)
        .cloned()
        .ok_or_else(|| format!("Juego no encontrado: {id}"))?;
    let mut updated = current;
    match (field, value) {
        (GameField::Name, GameFieldValue::Text(value)) => {
            if value.trim().is_empty() {
                return Err("El nombre no puede estar vacío".into());
            }
            updated.name = value.trim().to_owned();
        }
        (GameField::Executable, GameFieldValue::Text(value)) => {
            let path = PathBuf::from(value.trim());
            if !supported_executable(&path) || !path.is_file() {
                return Err(
                    "El ejecutable debe ser un archivo válido (.exe, .bat, .cmd o .lnk)".into(),
                );
            }
            let identity = normalized_path(&path);
            if library
                .games
                .iter()
                .any(|game| game.id != id && normalized_path(&game.executable) == identity)
            {
                return Err("El ejecutable ya pertenece a otro juego".into());
            }
            updated.executable = path;
        }
        (GameField::InstallDirectory, GameFieldValue::Text(value)) => {
            let path = PathBuf::from(value.trim());
            if !path.is_dir() {
                return Err("La carpeta de instalación no existe".into());
            }
            updated.install_dir = path;
        }
        (GameField::Arguments, GameFieldValue::Text(value)) => {
            updated.args = parse_arguments(&value).map_err(|error| error.message.to_owned())?;
        }
        (GameField::WorkingDirectory, GameFieldValue::Text(value)) => {
            let path = optional_path(&value);
            if path.as_ref().is_some_and(|path| !path.is_dir()) {
                return Err("La carpeta de trabajo no existe".into());
            }
            updated.working_dir = path;
        }
        (GameField::Cover, GameFieldValue::Text(value)) => updated.cover = optional_path(&value),
        (GameField::Icon, GameFieldValue::Text(value)) => updated.icon = optional_path(&value),
        (GameField::Notes, GameFieldValue::Text(value)) => updated.notes = value,
        (GameField::Environment, GameFieldValue::Text(value)) => {
            updated.environment = parse_environment(&value)?;
        }
        (GameField::OpenSteamBeforeLaunch, GameFieldValue::Boolean(value)) => {
            updated.open_steam_before_launch = value
        }
        (GameField::ProcessPriority, GameFieldValue::Text(value)) => {
            if !updated.supports_process_priority() {
                return Err("La prioridad solo se aplica a ejecutables .exe nativos".into());
            }
            updated.process_priority = match value.as_str() {
                "normal" => crate::domain::game::ProcessPriority::Normal,
                "low" => crate::domain::game::ProcessPriority::Low,
                "high" => crate::domain::game::ProcessPriority::High,
                _ => return Err("Prioridad no válida (normal, baja o alta)".into()),
            };
        }
        _ => return Err("El tipo de valor no coincide con el campo".into()),
    }
    library.update(updated).map_err(|error| error.to_string())
}

fn parse_environment(value: &str) -> Result<std::collections::BTreeMap<String, String>, String> {
    let mut environment = std::collections::BTreeMap::new();
    for row in value.lines() {
        let Some((key, value)) = row.split_once('=') else {
            return Err("Cada variable de entorno debe usar NOMBRE=valor".into());
        };
        let valid_name = (key.as_bytes().first().is_some_and(u8::is_ascii_alphabetic)
            || key.starts_with('_'))
            && key
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_');
        if !valid_name || value.contains('\0') {
            return Err("Nombre o valor de variable de entorno no válido".into());
        }
        if environment
            .keys()
            .any(|known: &String| known.eq_ignore_ascii_case(key))
        {
            return Err("No se permiten nombres de variable duplicados".into());
        }
        environment.insert(key.to_owned(), value.to_owned());
    }
    Ok(environment)
}

fn optional_path(value: &str) -> Option<PathBuf> {
    let value = value.trim();
    (!value.is_empty()).then(|| PathBuf::from(value))
}

fn supported_executable(path: &std::path::Path) -> bool {
    path.extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| {
            ["exe", "bat", "cmd", "lnk"]
                .iter()
                .any(|valid| ext.eq_ignore_ascii_case(valid))
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::{
        game::Game,
        ids::{GameId, LibraryId},
    };
    use tempfile::tempdir;

    fn library(exe: PathBuf) -> (Library, GameId) {
        let id = GameId::random();
        let mut library = Library::new(LibraryId::default_library(), "test");
        library.add(Game::new(id, "game", exe).unwrap()).unwrap();
        (library, id)
    }

    #[test]
    fn updates_only_requested_field_and_rejects_invalid_value_without_mutation() {
        let temp = tempdir().unwrap();
        let exe = temp.path().join("game.exe");
        std::fs::write(&exe, b"x").unwrap();
        let (mut library, id) = library(exe);
        library.find_mut(&id).unwrap().favorite = true;
        apply(
            &mut library,
            id,
            GameField::Notes,
            GameFieldValue::Text("note".into()),
        )
        .unwrap();
        assert!(library.find(&id).unwrap().favorite);
        assert_eq!(library.find(&id).unwrap().notes, "note");
        assert!(apply(
            &mut library,
            id,
            GameField::Name,
            GameFieldValue::Text(" ".into())
        )
        .is_err());
        assert_eq!(library.find(&id).unwrap().name, "game");
    }

    #[test]
    fn invalid_arguments_and_wrong_value_type_are_not_applied() {
        let temp = tempdir().unwrap();
        let exe = temp.path().join("game.exe");
        std::fs::write(&exe, b"x").unwrap();
        let (mut library, id) = library(exe);
        assert!(apply(
            &mut library,
            id,
            GameField::Arguments,
            GameFieldValue::Text("\"bad".into())
        )
        .is_err());
        assert!(apply(
            &mut library,
            id,
            GameField::Notes,
            GameFieldValue::Boolean(true)
        )
        .is_err());
        assert!(library.find(&id).unwrap().args.is_empty());
    }

    #[test]
    fn validates_and_persists_environment_without_mutating_on_error() {
        let temp = tempdir().unwrap();
        let exe = temp.path().join("game.exe");
        std::fs::write(&exe, b"x").unwrap();
        let (mut library, id) = library(exe);
        apply(
            &mut library,
            id,
            GameField::Environment,
            GameFieldValue::Text("A=one=two\nEMPTY=".into()),
        )
        .unwrap();
        assert_eq!(
            library.find(&id).unwrap().environment.get("A").unwrap(),
            "one=two"
        );
        assert_eq!(
            library.find(&id).unwrap().environment.get("EMPTY").unwrap(),
            ""
        );
        assert!(apply(
            &mut library,
            id,
            GameField::Environment,
            GameFieldValue::Text("Path=a\nPATH=b".into())
        )
        .is_err());
        assert_eq!(
            library.find(&id).unwrap().environment.get("A").unwrap(),
            "one=two"
        );
    }

    #[test]
    fn cover_and_icon_edits_are_independent_and_clearable() {
        let temp = tempdir().unwrap();
        let executable = temp.path().join("game.exe");
        std::fs::write(&executable, b"x").unwrap();
        let (mut library, id) = library(executable);
        let cover = temp.path().join("cover.webp");
        let icon = temp.path().join("icon.png");
        apply(
            &mut library,
            id,
            GameField::Cover,
            GameFieldValue::Text(cover.to_string_lossy().into_owned()),
        )
        .unwrap();
        apply(
            &mut library,
            id,
            GameField::Icon,
            GameFieldValue::Text(icon.to_string_lossy().into_owned()),
        )
        .unwrap();
        let game = library.find(&id).unwrap();
        assert_eq!(game.cover.as_deref(), Some(cover.as_path()));
        assert_eq!(game.icon.as_deref(), Some(icon.as_path()));
        apply(
            &mut library,
            id,
            GameField::Cover,
            GameFieldValue::Text(String::new()),
        )
        .unwrap();
        assert_eq!(library.find(&id).unwrap().cover, None);
        assert_eq!(
            library.find(&id).unwrap().icon.as_deref(),
            Some(icon.as_path())
        );
    }

    #[test]
    fn process_priority_accepts_only_closed_native_exe_values() {
        let temp = tempdir().unwrap();
        let executable = temp.path().join("game.exe");
        std::fs::write(&executable, b"x").unwrap();
        let (mut library, id) = library(executable);
        for (name, expected) in [
            ("normal", crate::domain::game::ProcessPriority::Normal),
            ("low", crate::domain::game::ProcessPriority::Low),
            ("high", crate::domain::game::ProcessPriority::High),
        ] {
            apply(
                &mut library,
                id,
                GameField::ProcessPriority,
                GameFieldValue::Text(name.into()),
            )
            .unwrap();
            assert_eq!(library.find(&id).unwrap().process_priority, expected);
        }
        assert!(apply(
            &mut library,
            id,
            GameField::ProcessPriority,
            GameFieldValue::Text("realtime".into())
        )
        .is_err());
        assert_eq!(
            library.find(&id).unwrap().process_priority,
            crate::domain::game::ProcessPriority::High
        );
    }

    #[test]
    fn process_priority_rejects_com_scripts_and_steam_entries() {
        let temp = tempdir().unwrap();
        for extension in ["com", "bat", "cmd", "lnk"] {
            let executable = temp.path().join(format!("game.{extension}"));
            std::fs::write(&executable, b"x").unwrap();
            let (mut library, id) = library(executable);
            assert!(
                apply(
                    &mut library,
                    id,
                    GameField::ProcessPriority,
                    GameFieldValue::Text("high".into())
                )
                .is_err(),
                "{extension} must not accept process priority"
            );
        }
        let executable = temp.path().join("steam-game.exe");
        std::fs::write(&executable, b"x").unwrap();
        let (mut library, id) = library(executable);
        let game = library.find_mut(&id).unwrap();
        game.source = crate::domain::game::GameSource::Steam { app_id: 42 };
        assert!(apply(
            &mut library,
            id,
            GameField::ProcessPriority,
            GameFieldValue::Text("high".into())
        )
        .is_err());
        let game = library.find_mut(&id).unwrap();
        game.source = crate::domain::game::GameSource::Manual;
        game.platform = crate::domain::game::Platform::Epic;
        assert!(apply(
            &mut library,
            id,
            GameField::ProcessPriority,
            GameFieldValue::Text("high".into())
        )
        .is_err());
    }
}
