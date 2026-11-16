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
    let edited = form.validate(&library.games).unwrap();
    library.update(edited).unwrap();
    store.save_library(&library).unwrap();

    let reloaded = store.load_library().unwrap();
    let game = &reloaded.games[0];
    assert_eq!(game.id, before.id);
    assert_eq!(game.name, "Edited name");
    assert_eq!(game.notes, "New note");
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
