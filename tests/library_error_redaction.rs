use cervus_launcher::application::ports::LibraryStore;
use cervus_launcher::infra::library_store::TomlLibraryStore;
use cervus_launcher::infra::paths::AppDirs;

#[test]
fn corrupt_library_error_does_not_expose_input_line() {
    let dir = tempfile::tempdir().unwrap();
    let dirs = AppDirs::for_root(dir.path().to_path_buf());
    std::fs::create_dir_all(&dirs.data_dir).unwrap();
    std::fs::write(
        dirs.data_dir.join("library.toml"),
        "environment = { FAKE_MARKER = \"example-value\" invalid }\n",
    )
    .unwrap();
    let error = TomlLibraryStore::new(dirs)
        .load_library()
        .unwrap_err()
        .to_string();
    assert!(!error.contains("FAKE_MARKER"));
    assert!(!error.contains("example-value"));
}

#[test]
fn invalid_library_error_does_not_expose_document_values() {
    let dir = tempfile::tempdir().unwrap();
    let dirs = AppDirs::for_root(dir.path().to_path_buf());
    std::fs::create_dir_all(&dirs.data_dir).unwrap();
    let document = r#"schema_version = 1
id = "library"
name = "Library"
[[games]]
id = "first"
name = "First"
executable = "/FAKE_MARKER/game.exe"
[[games]]
id = "second"
name = "Second"
executable = "/FAKE_MARKER/game.exe"
"#;
    std::fs::write(dirs.data_dir.join("library.toml"), document).unwrap();
    let error = TomlLibraryStore::new(dirs)
        .load_library()
        .unwrap_err()
        .to_string();
    assert!(!error.contains("FAKE_MARKER"));
}
