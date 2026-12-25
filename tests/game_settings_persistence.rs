use cervus_launcher::application::ports::LibraryStore;
use cervus_launcher::domain::ids::GameId;
use cervus_launcher::infra::library_store::TomlLibraryStore;
use cervus_launcher::infra::paths::AppDirs;
use cervus_launcher::ui::game_form::GameForm;

#[test]
fn loads_legacy_library_without_new_game_fields() {
    let dir = tempfile::tempdir().unwrap();
    let dirs = AppDirs::for_root(dir.path().to_path_buf());
    std::fs::create_dir_all(&dirs.data_dir).unwrap();
    let executable = dir.path().join("older-game.exe");
    std::fs::write(&executable, b"game").unwrap();
    let fixture = format!(
        "id = \"legacy-library\"\nname = \"Legacy library\"\n\n[[games]]\nid = \"old-game\"\nname = \"Older game\"\nexecutable = {:?}\n",
        executable.to_string_lossy()
    );
    std::fs::write(dirs.data_dir.join("library.toml"), fixture).unwrap();

    let library = TomlLibraryStore::new(dirs).load_library().unwrap();
    let game = &library.games[0];
    assert_eq!(game.id, GameId::new("old-game").unwrap());
    assert_eq!(game.name, "Older game");
    assert!(!game.favorite);
    assert!(!game.open_steam_before_launch);
    assert!(game.notes.is_empty());
    assert!(game.args.is_empty());
    assert_eq!(
        game.process_priority,
        cervus_launcher::domain::game::ProcessPriority::Normal
    );
}

#[test]
fn invalid_working_directory_and_arguments_do_not_validate() {
    let dir = tempfile::tempdir().unwrap();
    let executable = dir.path().join("game.exe");
    std::fs::write(&executable, b"game").unwrap();
    let mut form = GameForm {
        name: "Example".into(),
        executable: executable.to_string_lossy().into_owned(),
        working_dir: dir.path().join("missing").to_string_lossy().into_owned(),
        args: "\"unclosed".into(),
        ..GameForm::default()
    };
    assert!(form.validate(&[]).is_err());
    let mut workflow = cervus_launcher::ui::workflows::WorkflowState {
        draft: form.clone(),
        ..Default::default()
    };
    workflow.validate(&[]);
    assert!(!workflow.working_directory_error.is_empty());
    assert!(!workflow.arguments_error.is_empty());
    assert!(workflow.executable_error.is_empty());
    form.args.clear();
    assert!(form.validate(&[]).is_err());
    form.working_dir = dir.path().to_string_lossy().into_owned();
    form.args = "\"unclosed".into();
    assert!(form.validate(&[]).is_err());
    form.args.clear();
    assert!(form.validate(&[]).is_ok());
    workflow.draft = form;
    workflow.validate(&[]);
    assert!(workflow.working_directory_error.is_empty());
    assert!(workflow.arguments_error.is_empty());
}

#[test]
fn editing_game_settings_preserves_unedited_game_data_when_saved() {
    let dir = tempfile::tempdir().unwrap();
    let dirs = AppDirs::for_root(dir.path().to_path_buf());
    std::fs::create_dir_all(&dirs.data_dir).unwrap();
    let executable = dir.path().join("legacy.exe");
    std::fs::write(&executable, b"game").unwrap();
    let fixture = format!(
        "schema_version = 1\nid = \"legacy-library\"\nname = \"Legacy library\"\ncustom_library_field = \"preserve-root\"\n\n[[games]]\nid = \"old-game\"\nname = \"Older game\"\nexecutable = {:?}\nlaunch_args = '--safe \"two words\"'\nfavorite = true\nplaytime_seconds = 91\nlast_played_unix = 1234\ncustom_game_field = \"preserve-game\"\n",
        executable.to_string_lossy()
    );
    let library_path = dirs.data_dir.join("library.toml");
    std::fs::write(&library_path, fixture).unwrap();
    let store = TomlLibraryStore::new(dirs);
    let mut library = store.load_library().unwrap();
    let before = library.games[0].clone();

    let mut form = GameForm::from_game(&before);
    form.name = "Edited name".into();
    form.notes = "New note".into();
    form.working_dir = dir.path().to_string_lossy().into_owned();
    let edited = form.validate(&library.games).unwrap();
    library.update(edited).unwrap();
    store.save_library(&library).unwrap();

    let reloaded = store.load_library().unwrap();
    let game = &reloaded.games[0];
    assert_eq!(game.id, before.id);
    assert_eq!(game.name, "Edited name");
    assert_eq!(game.notes, "New note");
    assert_eq!(game.working_dir.as_deref(), Some(dir.path()));
    assert_eq!(game.executable, before.executable);
    assert_eq!(game.args, before.args);
    assert_eq!(game.favorite, before.favorite);
    assert_eq!(game.last_played, before.last_played);
    assert_eq!(game.playtime_secs, before.playtime_secs);
    assert_eq!(game.legacy_id, before.legacy_id);
    assert_eq!(game.legacy_launch_args, before.legacy_launch_args);
    assert_eq!(
        game.legacy_metadata
            .as_ref()
            .and_then(|fields| fields.get("custom_game_field"))
            .and_then(toml::Value::as_str),
        Some("preserve-game")
    );
    assert_eq!(
        reloaded
            .legacy_metadata
            .as_ref()
            .and_then(|fields| fields.get("custom_library_field"))
            .and_then(toml::Value::as_str),
        Some("preserve-root")
    );
}

#[test]
fn inline_launch_fields_persist_independently_and_invalid_values_preserve_saved_data() {
    use cervus_launcher::application::inline_edit::{self, GameField, GameFieldValue};
    use cervus_launcher::domain::library::Library;

    let dir = tempfile::tempdir().unwrap();
    let executable = dir.path().join("launch.exe");
    std::fs::write(&executable, b"game").unwrap();
    let dirs = AppDirs::for_root(dir.path().to_path_buf());
    std::fs::create_dir_all(&dirs.data_dir).unwrap();
    let store = TomlLibraryStore::new(dirs);
    let mut library = Library::new(
        cervus_launcher::domain::ids::LibraryId::default_library(),
        "test",
    );
    let game = cervus_launcher::domain::game::Game::new(
        GameId::new("launch-fields").unwrap(),
        "Launch",
        executable,
    )
    .unwrap();
    library.add(game).unwrap();
    let id = GameId::new("launch-fields").unwrap();
    inline_edit::apply(
        &mut library,
        id,
        GameField::Arguments,
        GameFieldValue::Text("--safe \"two words\"".into()),
    )
    .unwrap();
    inline_edit::apply(
        &mut library,
        id,
        GameField::WorkingDirectory,
        GameFieldValue::Text(dir.path().to_string_lossy().into_owned()),
    )
    .unwrap();
    let before = library.find(&id).unwrap().clone();
    assert!(inline_edit::apply(
        &mut library,
        id,
        GameField::Arguments,
        GameFieldValue::Text("\"unclosed".into())
    )
    .is_err());
    assert!(inline_edit::apply(
        &mut library,
        id,
        GameField::WorkingDirectory,
        GameFieldValue::Text(dir.path().join("missing").to_string_lossy().into_owned())
    )
    .is_err());
    assert_eq!(library.find(&id).unwrap(), &before);
    store.save_library(&library).unwrap();
    let reloaded = store.load_library().unwrap();
    let saved = reloaded.find(&id).unwrap();
    assert_eq!(saved.args, ["--safe", "two words"]);
    assert_eq!(saved.working_dir.as_deref(), Some(dir.path()));
    inline_edit::apply(
        &mut library,
        id,
        GameField::ProcessPriority,
        GameFieldValue::Text("high".into()),
    )
    .unwrap();
    store.save_library(&library).unwrap();
    assert_eq!(
        store
            .load_library()
            .unwrap()
            .find(&id)
            .unwrap()
            .process_priority,
        cervus_launcher::domain::game::ProcessPriority::High
    );
    assert_eq!(saved.name, before.name);
}

#[test]
fn inline_notes_and_steam_preference_persist_as_independent_complete_values() {
    use cervus_launcher::application::inline_edit::{self, GameField, GameFieldValue};
    use cervus_launcher::domain::library::Library;

    let dir = tempfile::tempdir().unwrap();
    let executable = dir.path().join("notes-game.exe");
    std::fs::write(&executable, b"game").unwrap();
    let dirs = AppDirs::for_root(dir.path().to_path_buf());
    std::fs::create_dir_all(&dirs.data_dir).unwrap();
    let store = TomlLibraryStore::new(dirs);
    let mut library = Library::new(
        cervus_launcher::domain::ids::LibraryId::default_library(),
        "test",
    );
    let id = GameId::new("notes-game").unwrap();
    library
        .add(cervus_launcher::domain::game::Game::new(id, "Notes", executable).unwrap())
        .unwrap();

    let notes = "first complete line\nsecond line: --launch='two words'";
    inline_edit::apply(
        &mut library,
        id,
        GameField::Notes,
        GameFieldValue::Text(notes.into()),
    )
    .unwrap();
    inline_edit::apply(
        &mut library,
        id,
        GameField::OpenSteamBeforeLaunch,
        GameFieldValue::Boolean(true),
    )
    .unwrap();
    store.save_library(&library).unwrap();
    let restored = store.load_library().unwrap();
    let game = restored.find(&id).unwrap();
    assert_eq!(game.notes, notes);
    assert!(game.open_steam_before_launch);
}
