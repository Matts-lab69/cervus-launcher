#[cfg(not(windows))]
use cervus_launcher::infra::steam::discover;
use cervus_launcher::infra::steam::{discover_from_root, library_roots, parse_vdf};
use std::fs;
use tempfile::tempdir;

#[test]
fn parses_escaped_values_comments_and_rejects_malformed_input() {
    let parsed = parse_vdf(
        r#"// comment
        "root" { "quoted" "a\\b \"c\"" }"#,
    )
    .unwrap();
    assert_eq!(parsed.len(), 1);
    assert!(parse_vdf("\"key\" { \"value\" \"truncated\"").is_err());
    assert!(parse_vdf("}").is_err());
}

#[test]
fn rejects_oversized_library_and_manifest_before_utf8_parsing() {
    let temp = tempdir().unwrap();
    let apps = temp.path().join("steamapps");
    fs::create_dir_all(&apps).unwrap();
    let oversized = vec![0xff; 4 * 1024 * 1024 + 1];
    let library = apps.join("libraryfolders.vdf");
    fs::write(&library, &oversized).unwrap();
    assert!(discover_from_root(temp.path())
        .unwrap_err()
        .to_string()
        .contains("supera el límite"));

    fs::write(&library, b"\"libraryfolders\" {}").unwrap();
    fs::write(apps.join("appmanifest_10.acf"), &oversized).unwrap();
    assert!(discover_from_root(temp.path())
        .unwrap_err()
        .to_string()
        .contains("supera el límite"));
}

fn vdf_path(path: &std::path::Path) -> String {
    path.to_string_lossy()
        .replace('\\', r"\\")
        .replace('"', r#"\""#)
}

#[test]
fn old_and_new_library_formats_deduplicate_roots() {
    let temp = tempdir().unwrap();
    let base = temp.path().join("base");
    let external = temp.path().join("external");
    let old = format!(
        "\"libraryfolders\" {{ \"0\" \"{}\" \"1\" \"{}\" }}",
        vdf_path(&base),
        vdf_path(&external)
    );
    let roots = library_roots(&base, &old).unwrap();
    assert_eq!(roots, vec![base.clone(), external.clone()]);
    let newer = format!(
        "\"libraryfolders\" {{ \"1\" {{ \"path\" \"{}\" }} }}",
        vdf_path(&external)
    );
    assert_eq!(library_roots(&base, &newer).unwrap(), vec![base, external]);
}

#[test]
fn discovers_installed_manifests_and_scans_games_only() {
    let temp = tempdir().unwrap();
    let root = temp.path().join("steam");
    let apps = root.join("steamapps");
    fs::create_dir_all(&apps).unwrap();
    fs::write(
        apps.join("libraryfolders.vdf"),
        "\"libraryfolders\" { \"0\" { \"path\" \"ignored\" } }",
    )
    .unwrap();
    let common = apps.join("common");
    fs::create_dir_all(common.join("Café Game").join("bin")).unwrap();
    fs::write(
        common.join("Café Game").join("bin").join("game.exe"),
        b"fixture",
    )
    .unwrap();
    fs::create_dir_all(common.join("Café Game").join("_CommonRedist")).unwrap();
    fs::write(
        common
            .join("Café Game")
            .join("_CommonRedist")
            .join("setup.exe"),
        b"fixture",
    )
    .unwrap();
    let manifest = |id: u32, name: &str, dir: &str, state: u32| {
        format!("\"AppState\" {{ \"appid\" \"{id}\" \"name\" \"{name}\" \"StateFlags\" \"{state}\" \"installdir\" \"{dir}\" }}")
    };
    fs::write(
        apps.join("appmanifest_10.acf"),
        manifest(10, "Café Ω", "Café Game", 4),
    )
    .unwrap();
    fs::write(
        apps.join("appmanifest_11.acf"),
        manifest(11, "Not installed", "Other", 0),
    )
    .unwrap();
    fs::write(
        apps.join("appmanifest_228980.acf"),
        manifest(
            228980,
            "Steamworks Common Redistributables",
            "Redistributables",
            4,
        ),
    )
    .unwrap();
    let games = discover_from_root(&root).unwrap();
    assert_eq!(games.len(), 1);
    assert_eq!(games[0].app_id, 10);
    assert_eq!(games[0].name, "Café Ω");
    assert!(games[0].executable.as_ref().unwrap().ends_with("game.exe"));
    assert_eq!(games[0].candidates.len(), 1);
    let game = games.into_iter().next().unwrap().into_game().unwrap();
    assert!(matches!(
        game.source,
        cervus_launcher::domain::game::GameSource::Steam { app_id: 10 }
    ));
    assert_eq!(
        game.install_dir,
        common.join("Café Game").canonicalize().unwrap()
    );
}

#[cfg(unix)]
#[test]
fn rejects_manifest_paths_that_escape_common_or_use_linked_install_roots() {
    use std::os::unix::fs::symlink;

    let temp = tempdir().unwrap();
    let root = temp.path().join("steam");
    let apps = root.join("steamapps");
    let common = apps.join("common");
    let outside = temp.path().join("outside");
    fs::create_dir_all(&common).unwrap();
    fs::create_dir_all(&outside).unwrap();
    fs::write(outside.join("escape.exe"), b"fixture").unwrap();
    symlink(&outside, common.join("Linked")).unwrap();

    let manifest = |id: u32, path: &str| {
        format!("\"AppState\" {{ \"appid\" \"{id}\" \"name\" \"Game {id}\" \"StateFlags\" \"4\" \"installdir\" \"{path}\" }}")
    };
    for (id, path) in [
        (20, "../outside".to_owned()),
        (21, outside.display().to_string()),
        (22, r"C:\outside".to_owned()),
        (23, "Linked".to_owned()),
    ] {
        fs::write(
            apps.join(format!("appmanifest_{id}.acf")),
            manifest(id, &path),
        )
        .unwrap();
    }

    assert!(discover_from_root(&root).unwrap().is_empty());
}

#[cfg(not(windows))]
#[test]
fn absent_platform_detection_is_descriptive_not_an_error_state() {
    assert!(discover()
        .unwrap_err()
        .to_string()
        .contains("solo en Windows"));
}
