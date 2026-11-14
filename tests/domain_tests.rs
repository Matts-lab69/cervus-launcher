use cervus_launcher::domain::errors::DomainError;
use cervus_launcher::domain::game::Game;
use cervus_launcher::domain::ids::GameId;
use cervus_launcher::domain::library::Library;
use cervus_launcher::domain::query::{LibraryQuery, SortOrder};

#[test]
fn game_id_rejects_empty() {
    assert!(GameId::new("").is_err());
    assert!(GameId::new("  ").is_err());
    assert!(GameId::new("g1").is_ok());
}

#[test]
fn library_crud_duplicate_and_missing_errors() {
    let mut library = Library::new(
        cervus_launcher::domain::ids::LibraryId::new("l").unwrap(),
        "L",
    );
    let first = Game::new(
        GameId::new("first").unwrap(),
        "Uno",
        std::path::PathBuf::from("games").join("..").join("one.exe"),
    )
    .unwrap();
    let id = library.add(first.clone()).unwrap();
    let duplicate_path = Game::new(
        GameId::new("second").unwrap(),
        "Dos",
        std::path::PathBuf::from("one.exe"),
    )
    .unwrap();
    assert!(matches!(
        library.add(duplicate_path),
        Err(DomainError::DuplicateGame(_))
    ));
    assert!(library.toggle_favorite(&id).unwrap());
    let removed = library.remove(&id).unwrap();
    assert_eq!(removed.id, id);
    assert!(matches!(
        library.remove(&id),
        Err(DomainError::GameNotFound(_))
    ));
    assert!(matches!(
        library.update(first),
        Err(DomainError::GameNotFound(_))
    ));
}

#[test]
fn sorting_covers_all_requested_keys_and_unicode_search() {
    let mut library = Library::new(
        cervus_launcher::domain::ids::LibraryId::new("l").unwrap(),
        "L",
    );
    let mut z = Game::new(
        GameId::new("z").unwrap(),
        "Éclair",
        std::path::PathBuf::from("z.exe"),
    )
    .unwrap();
    z.added_at = 10;
    z.last_played = Some(5);
    z.playtime_secs = 2;
    let mut a = Game::new(
        GameId::new("a").unwrap(),
        "Árbol",
        std::path::PathBuf::from("a.exe"),
    )
    .unwrap();
    a.added_at = 20;
    a.last_played = Some(9);
    a.playtime_secs = 8;
    library.games.extend([z, a]);
    for (sort, first) in [
        (SortOrder::Name, "Árbol"),
        (SortOrder::LastPlayed, "Árbol"),
        (SortOrder::Playtime, "Árbol"),
        (SortOrder::AddedAt, "Árbol"),
    ] {
        assert_eq!(
            library.filtered(&LibraryQuery {
                sort,
                ..Default::default()
            })[0]
                .name,
            first
        );
    }
    assert_eq!(
        library
            .filtered(&LibraryQuery {
                search: "árB".into(),
                ..Default::default()
            })
            .len(),
        1
    );
}

#[test]
fn executable_normalization_uses_platform_case_policy() {
    use cervus_launcher::domain::game::normalized_path;
    let left = normalized_path(std::path::Path::new("folder/./game.exe"));
    let cleaned = normalized_path(std::path::Path::new("folder/game.exe"));
    assert_eq!(left, cleaned);
    let upper = normalized_path(std::path::Path::new("FOLDER/GAME.EXE"));
    if cfg!(windows) {
        assert_eq!(cleaned, upper);
    } else {
        assert_ne!(cleaned, upper);
    }
}

#[test]
fn library_filter_and_sort() {
    let mut lib = Library::new(
        cervus_launcher::domain::ids::LibraryId::new("l1").unwrap(),
        "Lib",
    );
    let g1 = Game::new(
        GameId::new("g1").unwrap(),
        "Beta",
        std::path::PathBuf::from("b.exe"),
    )
    .unwrap();
    let mut g2 = Game::new(
        GameId::new("g2").unwrap(),
        "Alpha",
        std::path::PathBuf::from("a.exe"),
    )
    .unwrap();
    g2.favorite = true;
    lib.games.push(g1);
    lib.games.push(g2);

    let q = LibraryQuery {
        search: String::new(),
        favorites_only: true,
        sort: SortOrder::Name,
    };
    let res = lib.filtered(&q);
    assert_eq!(res.len(), 1);
    assert_eq!(res[0].name, "Alpha");

    let q2 = LibraryQuery {
        search: "lph".into(),
        favorites_only: false,
        sort: SortOrder::Name,
    };
    let res2 = lib.filtered(&q2);
    assert_eq!(res2.len(), 1);
}
