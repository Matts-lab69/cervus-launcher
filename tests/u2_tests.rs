use cervus_launcher::application::library_service::LibraryService;
use cervus_launcher::application::ports::LibraryStore;
use cervus_launcher::domain::game::Game;
use cervus_launcher::domain::ids::{GameId, LibraryId};
use cervus_launcher::domain::library::Library;
use cervus_launcher::domain::query::{LibraryQuery, SortOrder};
use cervus_launcher::infra::library_store::TomlLibraryStore;
use cervus_launcher::infra::paths::AppDirs;
use cervus_launcher::ui::bridge::game_to_row;

#[test]
fn appdirs_for_root() {
    let root = tempfile::tempdir().unwrap();
    let dirs = AppDirs::for_root(root.path().to_path_buf());
    assert_eq!(dirs.config_dir, root.path());
    assert_eq!(dirs.data_dir, root.path());
    assert_eq!(dirs.cache_dir, root.path().join("cache"));
    assert_eq!(dirs.logs_dir, root.path().join("logs"));
}

#[test]
fn config_repo_round_trip() {
    let dir = tempfile::tempdir().unwrap();
    let dirs = AppDirs::for_root(dir.path().to_path_buf());
    let repo = TomlLibraryStore::new(dirs);
    let mut cfg = cervus_launcher::application::config::AppConfig::new();
    cfg.library_roots
        .push(std::path::PathBuf::from("C:\\games"));
    cfg.selected_game = Some("g1".into());
    repo.save_config(&cfg).unwrap();
    let loaded = repo.load_config().unwrap();
    assert_eq!(loaded, cfg);
}

#[test]
fn config_defaults_are_complete_and_legacy_selection_is_string_compatible() {
    let config = cervus_launcher::application::config::AppConfig::new();
    assert_eq!(config.window_width, 1000);
    assert_eq!(config.window_height, 650);
    assert_eq!(config.selected_game, None);
    let decoded: cervus_launcher::application::config::AppConfig =
        toml::from_str("selected_game = \"g1\"").unwrap();
    assert_eq!(decoded.selected_game.as_deref(), Some("g1"));
}

#[test]
fn library_service_crud() {
    let dir = tempfile::tempdir().unwrap();
    let dirs = AppDirs::for_root(dir.path().to_path_buf());
    let repo = TomlLibraryStore::new(dirs);
    let mut svc = LibraryService::new(repo).unwrap();
    let g = Game::new(
        GameId::new("g1").unwrap(),
        "Alpha",
        std::path::PathBuf::from("a.exe"),
    )
    .unwrap();
    let id = svc.add(g.clone()).unwrap();
    assert_eq!(id, GameId::new("g1").unwrap());
    assert_eq!(svc.games(&LibraryQuery::default()).len(), 1);
    svc.set_favorite(&id, true).unwrap();
    assert!(svc.games(&LibraryQuery::default())[0].favorite);
    svc.touch_last_played(&id, 42).unwrap();
    svc.add_playtime(&id, 10).unwrap();
    let g2 = svc.games(&LibraryQuery::default())[0].clone();
    assert_eq!(g2.last_played, Some(42));
    assert_eq!(g2.playtime_secs, 10);
    svc.remove(&id).unwrap();
    assert_eq!(svc.games(&LibraryQuery::default()).len(), 0);
    assert!(svc.remove(&id).is_err());
}

#[test]
fn sort_order_all() {
    let mut lib = Library::new(LibraryId::new("l1").unwrap(), "Lib");
    let mut g1 = Game::new(
        GameId::new("g1").unwrap(),
        "beta",
        std::path::PathBuf::from("b.exe"),
    )
    .unwrap();
    let mut g2 = Game::new(
        GameId::new("g2").unwrap(),
        "Alpha",
        std::path::PathBuf::from("a.exe"),
    )
    .unwrap();
    g1.last_played = Some(10);
    g2.last_played = Some(5);
    g1.playtime_secs = 3;
    g2.playtime_secs = 7;
    lib.games.push(g1);
    lib.games.push(g2);

    let q = LibraryQuery {
        sort: SortOrder::Name,
        ..Default::default()
    };
    let res = lib.filtered(&q);
    assert_eq!(res[0].name, "Alpha");

    let q = LibraryQuery {
        sort: SortOrder::LastPlayed,
        ..Default::default()
    };
    let res = lib.filtered(&q);
    assert_eq!(res[0].name, "beta");

    let q = LibraryQuery {
        sort: SortOrder::Playtime,
        ..Default::default()
    };
    let res = lib.filtered(&q);
    assert_eq!(res[0].name, "Alpha");
}

#[test]
fn toml_malformed_and_empty_id() {
    let dir = tempfile::tempdir().unwrap();
    let dirs = AppDirs::for_root(dir.path().to_path_buf());
    let repo = TomlLibraryStore::new(dirs.clone());
    // malformed
    std::fs::create_dir_all(&dirs.data_dir).unwrap();
    std::fs::write(dirs.data_dir.join("library.toml"), "not = [toml").unwrap();
    assert!(repo.load_library().is_err());
    // empty id
    std::fs::write(
        dirs.data_dir.join("library.toml"),
        "schema_version = 1\nid = \"l1\"\nname = \"Lib\"\n[[games]]\nid = \"\"\nname = \"X\"\nexecutable = \"x.exe\"\n",
    )
    .unwrap();
    assert!(repo.load_library().is_err());
}

#[test]
fn search_trims() {
    let mut lib = Library::new(LibraryId::new("l1").unwrap(), "Lib");
    lib.games.push(
        Game::new(
            GameId::new("g1").unwrap(),
            "Alpha",
            std::path::PathBuf::from("a.exe"),
        )
        .unwrap(),
    );
    let q = LibraryQuery {
        search: "  al  ".into(),
        ..Default::default()
    };
    assert_eq!(lib.filtered(&q).len(), 1);
    let q = LibraryQuery {
        search: "   ".into(),
        ..Default::default()
    };
    assert_eq!(lib.filtered(&q).len(), 1);
}
#[test]
fn game_to_row_maps() {
    let g = Game::new(
        GameId::new("g9").unwrap(),
        "Zed",
        std::path::PathBuf::from("z.exe"),
    )
    .unwrap();
    let row = game_to_row(&g);
    assert_eq!(row.id, GameId::new("g9").unwrap().to_string());
    assert_eq!(row.name, "Zed");
}

#[test]
fn duplicate_game_rejected() {
    let dir = tempfile::tempdir().unwrap();
    let dirs = AppDirs::for_root(dir.path().to_path_buf());
    let repo = TomlLibraryStore::new(dirs);
    let mut svc = LibraryService::new(repo).unwrap();
    let g = Game::new(
        GameId::new("g1").unwrap(),
        "Alpha",
        std::path::PathBuf::from("a.exe"),
    )
    .unwrap();
    svc.add(g.clone()).unwrap();
    assert!(svc.add(g).is_err());
}

#[test]
fn update_missing_game_errors() {
    let dir = tempfile::tempdir().unwrap();
    let dirs = AppDirs::for_root(dir.path().to_path_buf());
    let repo = TomlLibraryStore::new(dirs);
    let mut svc = LibraryService::new(repo).unwrap();
    let g = Game::new(
        GameId::new("nope").unwrap(),
        "X",
        std::path::PathBuf::from("x.exe"),
    )
    .unwrap();
    assert!(svc.update(g).is_err());
    assert!(svc
        .set_favorite(&GameId::new("nope").unwrap(), true)
        .is_err());
}
