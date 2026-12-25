use crate::application::errors::AppError;
use crate::infra::errors::InfraError;
use std::cmp::Ordering;
use std::fs;
#[cfg(windows)]
use std::os::windows::fs::MetadataExt;
use std::path::{Path, PathBuf};

const MAX_DEPTH: usize = 3;
const MAX_ENTRIES: usize = 20_000;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Candidate {
    pub path: PathBuf,
    pub score: i64,
    pub size: u64,
    pub depth: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BestCandidate {
    pub candidate: Candidate,
    pub clear_best: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScanRow {
    pub install_dir: PathBuf,
    pub suggested_name: String,
    pub candidates: Vec<Candidate>,
    pub selected_by_default: bool,
    pub reason: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ImportSummary {
    pub added: usize,
    pub duplicates: usize,
    pub no_executable: usize,
}

pub fn detect_executables(dir: &Path) -> Result<Vec<Candidate>, AppError> {
    let root_metadata = fs::symlink_metadata(dir).map_err(|error| io_error(dir, error))?;
    if is_link_or_reparse(&root_metadata) {
        return Ok(Vec::new());
    }
    let folder_name = dir
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or_default();
    let mut pending = vec![(dir.to_path_buf(), 0usize)];
    let mut candidates = Vec::new();
    let mut entries_seen = 0usize;

    while let Some((current, depth)) = pending.pop() {
        let entries = fs::read_dir(&current).map_err(|error| io_error(&current, error))?;
        for entry in entries {
            let entry = entry.map_err(|error| io_error(&current, error))?;
            entries_seen += 1;
            if entries_seen > MAX_ENTRIES {
                return Err(InfraError::Unsupported(format!(
                    "La carpeta supera el límite de {MAX_ENTRIES} elementos"
                ))
                .into());
            }
            let path = entry.path();
            let file_type = entry.file_type().map_err(|error| io_error(&path, error))?;
            let metadata = entry.metadata().map_err(|error| io_error(&path, error))?;
            if file_type.is_symlink() || is_reparse(&metadata) {
                continue;
            }
            if file_type.is_dir() {
                if depth < MAX_DEPTH && !is_noise_dir(entry.file_name().to_string_lossy().as_ref())
                {
                    pending.push((path, depth + 1));
                }
                continue;
            }
            if !file_type.is_file() || is_noise_file(&path) || !supported_executable(&path) {
                continue;
            }
            let mut candidate = Candidate {
                path,
                score: 0,
                size: metadata.len(),
                depth,
            };
            candidate.score = name_similarity(
                folder_name,
                candidate
                    .path
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .unwrap_or_default(),
            ) * 100
                - depth as i64 * 20;
            candidates.push(candidate);
        }
    }
    candidates.sort_by(candidate_order);
    Ok(candidates)
}

pub fn best_candidate(candidates: &[Candidate]) -> Option<BestCandidate> {
    let best = candidates.first()?.clone();
    let clear_best = candidates
        .get(1)
        .is_none_or(|second| best.score - second.score >= 30);
    Some(BestCandidate {
        candidate: best,
        clear_best,
    })
}

pub fn suggest_name(folder: &Path) -> String {
    let raw = folder
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or_default();
    let cleaned = raw.replace('_', " ");
    let tokens: Vec<&str> = cleaned.split_whitespace().collect();
    let mut kept = Vec::new();
    for (index, token) in tokens.iter().enumerate() {
        if is_version_token(token) || is_gog_setup_suffix(token, index, &tokens) {
            break;
        }
        kept.push(*token);
    }
    let name = kept.join(" ");
    if name.trim().is_empty() {
        cleaned.trim().to_owned()
    } else {
        name
    }
}

pub fn scan_library_folder(folder: &Path) -> Result<Vec<ScanRow>, AppError> {
    let metadata = fs::symlink_metadata(folder).map_err(|error| io_error(folder, error))?;
    if is_link_or_reparse(&metadata) {
        return Ok(Vec::new());
    }
    let mut rows = Vec::new();
    let entries = fs::read_dir(folder).map_err(|error| io_error(folder, error))?;
    for entry in entries {
        let entry = entry.map_err(|error| io_error(folder, error))?;
        let path = entry.path();
        let file_type = entry.file_type().map_err(|error| io_error(&path, error))?;
        let metadata = entry.metadata().map_err(|error| io_error(&path, error))?;
        if !file_type.is_dir() || file_type.is_symlink() || is_reparse(&metadata) {
            continue;
        }
        let candidates = detect_executables(&path)?;
        let has_candidates = !candidates.is_empty();
        rows.push(ScanRow {
            suggested_name: suggest_name(&path),
            install_dir: path,
            candidates,
            selected_by_default: has_candidates,
            reason: if has_candidates {
                None
            } else {
                Some("No se encontró un ejecutable compatible; selecciónelo manualmente.".into())
            },
        });
    }
    rows.sort_by(|a, b| {
        a.suggested_name
            .to_lowercase()
            .cmp(&b.suggested_name.to_lowercase())
            .then_with(|| a.install_dir.cmp(&b.install_dir))
    });
    Ok(rows)
}

fn candidate_order(a: &Candidate, b: &Candidate) -> Ordering {
    b.score
        .cmp(&a.score)
        .then_with(|| a.depth.cmp(&b.depth))
        .then_with(|| b.size.cmp(&a.size))
        .then_with(|| a.path.cmp(&b.path))
}

fn name_similarity(folder: &str, executable: &str) -> i64 {
    let folder = normalize_name(folder);
    let executable = normalize_name(executable);
    if folder.is_empty() || executable.is_empty() {
        return 0;
    }
    if folder == executable {
        return 10;
    }
    if executable.contains(&folder) || folder.contains(&executable) {
        return 7;
    }
    let folder_tokens: Vec<_> = folder.split_whitespace().collect();
    let executable_tokens: Vec<_> = executable.split_whitespace().collect();
    let shared = folder_tokens
        .iter()
        .filter(|token| executable_tokens.contains(token))
        .count();
    if shared == 0 {
        0
    } else {
        2 + shared as i64
    }
}

fn normalize_name(value: &str) -> String {
    value
        .chars()
        .flat_map(char::to_lowercase)
        .map(|c| if c.is_alphanumeric() { c } else { ' ' })
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

fn supported_executable(path: &Path) -> bool {
    path.extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| {
            ["exe", "bat", "cmd", "lnk"]
                .iter()
                .any(|supported| ext.eq_ignore_ascii_case(supported))
        })
}

fn is_noise_file(path: &Path) -> bool {
    let name = path
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or_default()
        .to_lowercase();
    name.starts_with("unins")
        || name.starts_with("uninstall")
        || name.starts_with("setup")
        || name.starts_with("vcredist")
        || name.starts_with("vc_redist")
        || name.starts_with("dxsetup")
        || name.starts_with("dotnet")
        || name.starts_with("crashhandler")
        || name.starts_with("unitycrashhandler")
        || name.starts_with("crashpad")
        || name.contains("redist")
        || name.contains("installer")
        || name == "notification_helper.exe"
}

fn is_noise_dir(name: &str) -> bool {
    ["_commonredist", "redist", "support", "__installer"]
        .iter()
        .any(|blocked| name.eq_ignore_ascii_case(blocked))
}

fn is_version_token(token: &str) -> bool {
    let lower = token.to_lowercase();
    let version = lower.strip_prefix('v').unwrap_or(&lower);
    version.chars().next().is_some_and(|c| c.is_ascii_digit())
        && version.contains('.')
        && version.chars().all(|c| c.is_ascii_digit() || c == '.')
}

fn is_gog_setup_suffix(token: &str, index: usize, tokens: &[&str]) -> bool {
    let tail = &tokens[index..];
    (tail.len() == 1 && (token.eq_ignore_ascii_case("gog") || token.eq_ignore_ascii_case("setup")))
        || (tail.len() == 2
            && token.eq_ignore_ascii_case("gog")
            && tail[1].eq_ignore_ascii_case("setup"))
}

fn is_link_or_reparse(metadata: &fs::Metadata) -> bool {
    metadata.file_type().is_symlink() || is_reparse(metadata)
}

#[cfg(windows)]
fn is_reparse(metadata: &fs::Metadata) -> bool {
    metadata.file_attributes() & 0x400 != 0
}

#[cfg(not(windows))]
fn is_reparse(_metadata: &fs::Metadata) -> bool {
    false
}

fn io_error(path: &Path, error: std::io::Error) -> InfraError {
    InfraError::Io {
        path: path.to_path_buf(),
        message: error.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    fn file(path: &Path) {
        fs::create_dir_all(path.parent().unwrap_or_else(|| Path::new("."))).unwrap();
        fs::write(path, b"binary").unwrap();
    }

    #[test]
    fn scans_depth_boundary_extensions_and_noise() {
        let temp = tempdir().unwrap();
        let root = temp.path().join("Niño Game 2");
        file(&root.join("a").join("b").join("c").join("deep.EXE"));
        file(
            &root
                .join("a")
                .join("b")
                .join("c")
                .join("d")
                .join("too-deep.exe"),
        );
        file(&root.join("setup.exe"));
        file(&root.join("_CommonRedist").join("ok.exe"));
        file(&root.join("game.CmD"));
        let found = detect_executables(&root).unwrap();
        assert!(found.iter().any(|item| item.path.ends_with("deep.EXE")));
        assert!(found.iter().any(|item| item.path.ends_with("game.CmD")));
        assert!(!found.iter().any(|item| item.path.ends_with("too-deep.exe")
            || item.path.ends_with("setup.exe")
            || item.path.ends_with("ok.exe")));
    }

    #[test]
    fn ranks_match_and_only_clear_gap_selects_automatically() {
        let temp = tempdir().unwrap();
        let root = temp.path().join("Space Ñ");
        file(&root.join("other.exe"));
        file(&root.join("Space Ñ.exe"));
        let found = detect_executables(&root).unwrap();
        assert!(found[0].path.ends_with("Space Ñ.exe"));
        assert!(best_candidate(&found).unwrap().clear_best);
        file(&root.join("Space Ñ.cmd"));
        let found = detect_executables(&root).unwrap();
        assert!(!best_candidate(&found).unwrap().clear_best);
    }

    #[test]
    fn name_cleanup_keeps_unicode_and_game_number() {
        assert_eq!(suggest_name(Path::new("Café_Game_2_v1.2")), "Café Game 2");
        assert_eq!(suggest_name(Path::new("The_Game_GOG_Setup")), "The Game");
    }

    #[test]
    fn bulk_scan_includes_manual_resolution_rows() {
        let temp = tempdir().unwrap();
        let root = temp.path();
        file(&root.join("One").join("one.exe"));
        fs::create_dir(root.join("Empty")).unwrap();
        let rows = scan_library_folder(root).unwrap();
        assert_eq!(rows.len(), 2);
        let empty = rows
            .iter()
            .find(|row| row.suggested_name == "Empty")
            .unwrap();
        assert!(!empty.selected_by_default);
        assert!(empty.reason.is_some());
    }

    #[cfg(unix)]
    #[test]
    fn does_not_follow_symlink_directories() {
        use std::os::unix::fs::symlink;
        let temp = tempdir().unwrap();
        let root = temp.path().join("root");
        let outside = temp.path().join("outside");
        fs::create_dir_all(&root).unwrap();
        file(&outside.join("escape.exe"));
        symlink(&outside, root.join("link")).unwrap();
        assert!(detect_executables(&root).unwrap().is_empty());
    }
}
