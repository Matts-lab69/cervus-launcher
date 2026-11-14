use cervus_launcher::application::ports::LibraryStore;
use cervus_launcher::domain::game::Game;
use cervus_launcher::domain::ids::{GameId, LibraryId};
use cervus_launcher::domain::library::Library;
use cervus_launcher::infra::library_store::TomlLibraryStore;
use cervus_launcher::infra::paths::AppDirs;

#[test]
fn toml_round_trip() {
    let dir = tempfile::tempdir().unwrap();
    let dirs = AppDirs::for_root(dir.path().to_path_buf());
    let repo = TomlLibraryStore::new(dirs);

    let mut lib = Library::new(LibraryId::new("l1").unwrap(), "Lib");
    lib.games.push(
        Game::new(
            GameId::new("g1").unwrap(),
            "Alpha",
            std::path::PathBuf::from("a.exe"),
        )
        .unwrap(),
    );
    repo.save_library(&lib).unwrap();

    let loaded = repo.load_library().unwrap();
    assert_eq!(loaded, lib);
}

#[test]
fn legacy_document_migrates_losslessly_and_keeps_uuid() {
    let dir = tempfile::tempdir().unwrap();
    let dirs = AppDirs::for_root(dir.path().to_path_buf());
    std::fs::create_dir_all(&dirs.data_dir).unwrap();
    let library_path = dirs.data_dir.join("library.toml");
    let fixture = r#"schema_version = 1
id = "library-old"
name = "Old library"
vendor_metadata = "root-extra"

[[games]]
id = "g1"
name = "Old game"
executable = 'C:\games\old.exe'
platform = "Steam"
install_status = "Installed"
favorite = true
last_played_unix = 123
playtime_seconds = 45
launch_args = '--profile "two words" --flag'
icon = 'C:\games\icon.png'
banner = 'C:\games\banner.png'
legacy_extra = "row-extra"
"#;
    std::fs::write(&library_path, fixture).unwrap();
    let repo = TomlLibraryStore::new(dirs);
    let mut library = repo.load_library().unwrap();
    let game = &library.games[0];
    assert_eq!(game.args, ["--profile", "two words", "--flag"]);
    assert_eq!(game.legacy_id.as_deref(), Some("g1"));
    assert_eq!(
        game.legacy_launch_args.as_deref(),
        Some("--profile \"two words\" --flag")
    );
    assert_eq!(
        game.legacy_metadata
            .as_ref()
            .and_then(|row| row.get("legacy_extra"))
            .and_then(toml::Value::as_str),
        Some("row-extra")
    );
    assert_eq!(
        library
            .legacy_metadata
            .as_ref()
            .and_then(|root| root.get("vendor_metadata"))
            .and_then(toml::Value::as_str),
        Some("root-extra")
    );
    assert!(game.favorite);
    assert_eq!(game.last_played, Some(123));
    assert_eq!(game.playtime_secs, 45);
    let id = game.id;
    library.games[0].name = "Updated".into();
    repo.save_library(&library).unwrap();
    let reloaded = repo.load_library().unwrap();
    assert_eq!(reloaded.games[0].id, id);
    assert_eq!(reloaded.games[0].name, "Updated");
    assert_eq!(reloaded.games[0].legacy_id.as_deref(), Some("g1"));
}

#[test]
fn future_library_version_is_rejected_without_rewrite() {
    let dir = tempfile::tempdir().unwrap();
    let dirs = AppDirs::for_root(dir.path().to_path_buf());
    std::fs::create_dir_all(&dirs.data_dir).unwrap();
    let path = dirs.data_dir.join("library.toml");
    let original = "version = 99\nid = \"x\"\nname = \"future\"\ngames = []\n";
    std::fs::write(&path, original).unwrap();
    let repo = TomlLibraryStore::new(dirs);
    assert!(repo.load_library().is_err());
    assert_eq!(std::fs::read_to_string(path).unwrap(), original);
}

#[test]
fn malformed_versions_and_schema_versions_are_rejected_without_rewrite() {
    let cases = [
        "version = \"2\"\nid = \"l\"\nname = \"L\"\ngames = []\n",
        "version = 0\nid = \"l\"\nname = \"L\"\ngames = []\n",
        "version = -1\nid = \"l\"\nname = \"L\"\ngames = []\n",
        "version = 4294967296\nid = \"l\"\nname = \"L\"\ngames = []\n",
        "schema_version = 2\nid = \"l\"\nname = \"L\"\ngames = []\n",
        "schema_version = \"1\"\nid = \"l\"\nname = \"L\"\ngames = []\n",
    ];
    for (index, original) in cases.iter().enumerate() {
        let dir = tempfile::tempdir().unwrap();
        let dirs = AppDirs::for_root(dir.path().join(index.to_string()));
        std::fs::create_dir_all(&dirs.data_dir).unwrap();
        let path = dirs.data_dir.join("library.toml");
        std::fs::write(&path, original).unwrap();
        let repo = TomlLibraryStore::new(dirs);
        assert!(
            repo.load_library().is_err(),
            "accepted malformed version: {original}"
        );
        assert_eq!(std::fs::read_to_string(path).unwrap(), *original);
    }
}

#[test]
fn malformed_legacy_roots_and_rows_are_rejected() {
    let cases = [
        "id = \"l\"\nname = \"L\"\ngames = 7\n",
        "id = \"l\"\nname = \"L\"\ngames = [\"not a row\"]\n",
        "id = \"l\"\nname = \"L\"\ngames = [{ name = \"G\", executable = \"g.exe\" }]\n",
        "id = \"l\"\nname = \"L\"\ngames = [{ id = \"g\", name = 4, executable = \"g.exe\" }]\n",
        "id = \"l\"\nname = \"L\"\ngames = [{ id = \"g\", name = \"G\", executable = 4 }]\n",
        "id = \"l\"\nname = \"L\"\ngames = [{ id = \"g\", name = \"G\", executable = \"g.exe\", favorite = \"yes\" }]\n",
        "id = \"l\"\nname = \"L\"\ngames = [{ id = \"g\", name = \"G\", executable = \"g.exe\", playtime_seconds = -1 }]\n",
        "id = \"l\"\nname = \"L\"\ngames = [{ id = \"g\", name = \"G\", executable = \"g.exe\", launch_args = 1 }]\n",
        "id = \"l\"\nname = \"L\"\n",
    ];
    for (index, original) in cases.iter().enumerate() {
        let dir = tempfile::tempdir().unwrap();
        let dirs = AppDirs::for_root(dir.path().join(index.to_string()));
        std::fs::create_dir_all(&dirs.data_dir).unwrap();
        let path = dirs.data_dir.join("library.toml");
        std::fs::write(&path, original).unwrap();
        let repo = TomlLibraryStore::new(dirs);
        assert!(
            repo.load_library().is_err(),
            "accepted malformed document: {original}"
        );
        assert_eq!(std::fs::read_to_string(path).unwrap(), *original);
    }
}

#[test]
fn v2_rejects_invalid_domain_fields_and_duplicates() {
    let valid_id = uuid::Uuid::new_v4();
    let template = |name: &str, executable: &str, id: uuid::Uuid| {
        format!(
        "version = 2\nid = \"library\"\nname = \"Library\"\nschema_version = 1\n\n[[games]]\nid = \"{id}\"\nname = \"{name}\"\ninstall_dir = \"games\"\nexecutable = \"{executable}\"\n"
    )
    };
    let duplicate_id = format!("{}\n[[games]]\nid = \"{valid_id}\"\nname = \"Other\"\ninstall_dir = \"other\"\nexecutable = \"other.exe\"\n", template("Game", "game.exe", valid_id));
    let duplicate_executable = format!("{}\n[[games]]\nid = \"{}\"\nname = \"Other\"\ninstall_dir = \"other\"\nexecutable = \"game.exe\"\n", template("Game", "game.exe", valid_id), uuid::Uuid::new_v4());
    let cases = [
        template(" ", "game.exe", valid_id),
        template("Game", "", valid_id),
        template("Game", "game.exe", uuid::Uuid::nil()),
        duplicate_id,
        duplicate_executable,
        "version = 2\nid = \" \"\nname = \"Library\"\nschema_version = 1\ngames = []\n".to_owned(),
    ];
    for (index, original) in cases.iter().enumerate() {
        let dir = tempfile::tempdir().unwrap();
        let dirs = AppDirs::for_root(dir.path().join(index.to_string()));
        std::fs::create_dir_all(&dirs.data_dir).unwrap();
        let path = dirs.data_dir.join("library.toml");
        std::fs::write(&path, original).unwrap();
        assert!(
            TomlLibraryStore::new(dirs).load_library().is_err(),
            "accepted invalid v2 document: {original}"
        );
    }
}

#[test]
fn colliding_legacy_ids_are_rejected_without_losing_rows() {
    let uuid = "01234567-89ab-cdef-8123-456789abcdef";
    let ids = [
        (uuid, uuid.to_uppercase()),
        ("aaaaaaaaaaaaaaaaa", format!("b{}B", "a".repeat(15))),
    ];
    for (index, (first, second)) in ids.iter().enumerate() {
        let original = format!("schema_version = 1\nid = \"lib\"\nname = \"Library\"\n[[games]]\nid = \"{first}\"\nname = \"First\"\nexecutable = \"first.exe\"\n[[games]]\nid = \"{second}\"\nname = \"Second\"\nexecutable = \"second.exe\"\n");
        let dir = tempfile::tempdir().unwrap();
        let dirs = AppDirs::for_root(dir.path().join(index.to_string()));
        std::fs::create_dir_all(&dirs.data_dir).unwrap();
        let path = dirs.data_dir.join("library.toml");
        std::fs::write(&path, &original).unwrap();
        assert!(TomlLibraryStore::new(dirs).load_library().is_err());
        assert_eq!(std::fs::read_to_string(path).unwrap(), original);
    }
}
