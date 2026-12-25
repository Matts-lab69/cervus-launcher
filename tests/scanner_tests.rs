use cervus_launcher::application::scanner::{
    best_candidate, detect_executables, scan_library_folder, suggest_name,
};
use std::fs;
use std::path::Path;
use tempfile::tempdir;

fn write_file(path: &Path, size: usize) {
    fs::create_dir_all(path.parent().unwrap_or_else(|| Path::new("."))).unwrap();
    fs::write(path, vec![b'x'; size]).unwrap();
}

#[test]
fn scans_unicode_paths_spaces_and_uppercase_extension() {
    let temp = tempdir().unwrap();
    let folder = temp.path().join("Café Ñ");
    let executable = folder.join("Café Ñ.EXE");
    write_file(&executable, 12);
    let found = detect_executables(&folder).unwrap();
    assert_eq!(found[0].path, executable);
    assert_eq!(suggest_name(&folder), "Café Ñ");
}

#[test]
fn deeper_matching_candidates_and_size_rank_deterministically() {
    let temp = tempdir().unwrap();
    let folder = temp.path().join("Game");
    write_file(&folder.join("nested").join("Game.exe"), 1);
    write_file(&folder.join("Game.cmd"), 1);
    write_file(&folder.join("unrelated.exe"), 200);
    let found = detect_executables(&folder).unwrap();
    assert_eq!(found[0].path, folder.join("Game.cmd"));
    assert_eq!(found[1].path, folder.join("nested").join("Game.exe"));
    assert!(!best_candidate(&found).unwrap().clear_best);
}

#[test]
fn punctuation_only_stems_do_not_outrank_a_shared_name_token() {
    let temp = tempdir().unwrap();
    let folder = temp.path().join("Café Racer");
    let executable = folder.join("Café Launcher.exe");
    write_file(&executable, 1);
    write_file(&folder.join("---.exe"), 1);

    let found = detect_executables(&folder).unwrap();
    let best = best_candidate(&found).unwrap();
    assert_eq!(best.candidate.path, executable);
    assert!(best.clear_best);
}

#[test]
fn noise_only_and_depth_four_are_not_candidates() {
    let temp = tempdir().unwrap();
    let folder = temp.path().join("Install");
    write_file(&folder.join("setup.exe"), 10);
    write_file(&folder.join("support").join("app.exe"), 10);
    write_file(
        &folder
            .join("a")
            .join("b")
            .join("c")
            .join("d")
            .join("game.exe"),
        10,
    );
    assert!(detect_executables(&folder).unwrap().is_empty());
}

#[test]
fn bulk_scan_keeps_empty_subdirectories_for_manual_resolution() {
    let temp = tempdir().unwrap();
    let library = temp.path();
    fs::create_dir(library.join("No Game")).unwrap();
    write_file(&library.join("Has Game").join("game.bAt"), 1);
    let rows = scan_library_folder(library).unwrap();
    assert_eq!(rows.len(), 2);
    assert!(rows
        .iter()
        .any(|row| !row.selected_by_default && row.reason.is_some()));
    assert!(rows
        .iter()
        .any(|row| row.selected_by_default && row.candidates[0].depth == 0));
}

#[cfg(unix)]
#[test]
fn symlink_root_and_child_do_not_escape_scan_root() {
    use std::os::unix::fs::symlink;
    let temp = tempdir().unwrap();
    let root = temp.path().join("root");
    let outside = temp.path().join("outside");
    fs::create_dir_all(&root).unwrap();
    write_file(&outside.join("escape.exe"), 1);
    symlink(&outside, root.join("linked")).unwrap();
    assert!(detect_executables(&root).unwrap().is_empty());
    let alias = temp.path().join("alias");
    symlink(&outside, &alias).unwrap();
    assert!(detect_executables(&alias).unwrap().is_empty());
}
