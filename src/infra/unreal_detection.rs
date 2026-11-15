use std::fs;
use std::io;
use std::path::{Path, PathBuf};

const MAX_ENTRIES: usize = 10_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UnrealSignal {
    EngineDirectory,
    ShippingExecutable,
    ContentPaks,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AntiCheat {
    EasyAntiCheat,
    BattlEye,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct UnrealDetection {
    pub signals: Vec<UnrealSignal>,
    pub anti_cheats: Vec<AntiCheat>,
}

impl UnrealDetection {
    pub fn is_unreal(&self) -> bool {
        self.signals.iter().any(|signal| {
            matches!(
                signal,
                UnrealSignal::ShippingExecutable | UnrealSignal::ContentPaks
            )
        })
    }
}

/// Classifies installation-relative paths; it does not infer an engine version.
pub fn detect_unreal<'a>(paths: impl IntoIterator<Item = &'a str>) -> UnrealDetection {
    let mut result = UnrealDetection::default();
    for value in paths {
        let normalized = value.replace('\\', "/");
        let components: Vec<_> = normalized
            .split('/')
            .filter(|part| !part.is_empty() && *part != ".")
            .collect();
        let lower: Vec<_> = components.iter().map(|s| s.to_ascii_lowercase()).collect();
        if lower
            .iter()
            .enumerate()
            .any(|(index, part)| *part == "engine" && index <= 1)
        {
            add_signal(&mut result, UnrealSignal::EngineDirectory);
        }
        if lower.len() >= 3
            && lower[lower.len() - 3] == "binaries"
            && lower[lower.len() - 2] == "win64"
            && lower
                .last()
                .is_some_and(|name| name.ends_with("-shipping.exe"))
        {
            add_signal(&mut result, UnrealSignal::ShippingExecutable);
        }
        if lower.len() >= 2 && lower[lower.len() - 2..] == ["content", "paks"] {
            add_signal(&mut result, UnrealSignal::ContentPaks);
        }
        if lower
            .iter()
            .any(|part| part == "easyanticheat" || part == "easyanticheat_eos")
            || lower
                .last()
                .is_some_and(|name| name.starts_with("easyanticheat"))
        {
            add_anticheat(&mut result, AntiCheat::EasyAntiCheat);
        }
        if lower
            .iter()
            .any(|part| part == "battleye" || part.starts_with("beservice"))
        {
            add_anticheat(&mut result, AntiCheat::BattlEye);
        }
    }
    result
}

/// Examines only the root and conventional game marker locations. Symlinks and
/// reparse points are ignored; total directory entries examined are bounded.
pub fn detect_unreal_in_directory(root: &Path) -> io::Result<UnrealDetection> {
    let root = fs::canonicalize(root)?;
    if !fs::metadata(&root)?.is_dir() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "path is not a directory",
        ));
    }
    let mut paths = Vec::<String>::new();
    let mut examined = 0;
    inspect_directory(&root, &root, 0, &mut examined, &mut paths)?;
    let mut games = immediate_directories(&root, &mut examined)?;
    games.insert(0, root.clone());
    for game in games {
        inspect_named_directory(
            &game,
            &game.join("Engine"),
            &root,
            &mut examined,
            &mut paths,
        )?;
        inspect_named_directory(
            &game,
            &game.join("Binaries/Win64"),
            &root,
            &mut examined,
            &mut paths,
        )?;
        inspect_named_directory(
            &game,
            &game.join("Content/Paks"),
            &root,
            &mut examined,
            &mut paths,
        )?;
    }
    Ok(detect_unreal(paths.iter().map(String::as_str)))
}

fn inspect_named_directory(
    game: &Path,
    target: &Path,
    root: &Path,
    examined: &mut usize,
    paths: &mut Vec<String>,
) -> io::Result<()> {
    let metadata = match fs::symlink_metadata(target) {
        Ok(metadata) if is_link_or_reparse(&metadata) || !metadata.is_dir() => return Ok(()),
        Ok(metadata) => metadata,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(error),
    };
    let _ = metadata;
    inspect_directory(root, target, 0, examined, paths)?;
    // Include the conventional directory itself even if it is empty.
    let relative = target.strip_prefix(game).unwrap_or(target);
    paths.push(relative.to_string_lossy().replace('\\', "/"));
    Ok(())
}

fn inspect_directory(
    root: &Path,
    directory: &Path,
    depth: usize,
    examined: &mut usize,
    paths: &mut Vec<String>,
) -> io::Result<()> {
    if depth > 2 {
        return Ok(());
    }
    for entry in fs::read_dir(directory)? {
        *examined += 1;
        if *examined > MAX_ENTRIES {
            return Err(io::Error::other("Unreal detection entry limit exceeded"));
        }
        let entry = entry?;
        let metadata = fs::symlink_metadata(entry.path())?;
        if is_link_or_reparse(&metadata) {
            continue;
        }
        let entry_path = entry.path();
        let rel = entry_path.strip_prefix(root).map_err(|_| {
            io::Error::new(io::ErrorKind::InvalidData, "entry escaped detection root")
        })?;
        paths.push(rel.to_string_lossy().replace('\\', "/"));
        // Do not recurse into arbitrary trees; markers are in the path itself.
    }
    Ok(())
}

fn immediate_directories(root: &Path, examined: &mut usize) -> io::Result<Vec<PathBuf>> {
    let mut dirs = Vec::new();
    for entry in fs::read_dir(root)? {
        *examined += 1;
        if *examined > MAX_ENTRIES {
            return Err(io::Error::other("Unreal detection entry limit exceeded"));
        }
        let entry = entry?;
        let metadata = fs::symlink_metadata(entry.path())?;
        if metadata.is_dir() && !is_link_or_reparse(&metadata) {
            dirs.push(entry.path());
        }
    }
    Ok(dirs)
}

#[cfg(windows)]
fn is_link_or_reparse(metadata: &fs::Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;
    metadata.file_type().is_symlink() || metadata.file_attributes() & 0x400 != 0
}

#[cfg(not(windows))]
fn is_link_or_reparse(metadata: &fs::Metadata) -> bool {
    metadata.file_type().is_symlink()
}

fn add_signal(result: &mut UnrealDetection, signal: UnrealSignal) {
    if !result.signals.contains(&signal) {
        result.signals.push(signal);
    }
}
fn add_anticheat(result: &mut UnrealDetection, anticheat: AntiCheat) {
    if !result.anti_cheats.contains(&anticheat) {
        result.anti_cheats.push(anticheat);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classifies_markers_and_known_anticheat_without_version_guessing() {
        let result = detect_unreal([
            "Game/Engine/Config/Base.ini",
            "Game/Binaries/Win64/Game-Win64-Shipping.exe",
            "Game/Content/Paks",
            "Game/EasyAntiCheat/EasyAntiCheat_EOS_Setup.exe",
            "Game/Binaries/Win64/BEService.exe",
        ]);
        assert_eq!(
            result.signals,
            vec![
                UnrealSignal::EngineDirectory,
                UnrealSignal::ShippingExecutable,
                UnrealSignal::ContentPaks
            ]
        );
        assert_eq!(
            result.anti_cheats,
            vec![AntiCheat::EasyAntiCheat, AntiCheat::BattlEye]
        );
        assert!(result.is_unreal());
    }

    #[test]
    fn requires_shipping_executable_shape_and_pak_directory_shape() {
        let result = detect_unreal(["Game/Binaries/Win64/Game.exe", "Game/Content/Paks/file.pak"]);
        assert!(result.signals.is_empty());
        assert!(!result.is_unreal());
    }

    #[test]
    fn engine_marker_is_heuristic_and_not_sufficient_for_unreal_detection() {
        let result = detect_unreal([
            "Game/Engine/Config/Base.ini",
            "unrelated/Plugin/Engine/Config.ini",
        ]);
        assert_eq!(result.signals, vec![UnrealSignal::EngineDirectory]);
        assert!(!result.is_unreal());
        assert!(!detect_unreal(["unrelated/Plugin/Engine/Config.ini"])
            .signals
            .contains(&UnrealSignal::EngineDirectory));
    }

    #[test]
    fn filesystem_detection_checks_conventional_markers_at_root() {
        let tmp = tempfile::tempdir().unwrap();
        fs::create_dir_all(tmp.path().join("Engine")).unwrap();
        fs::create_dir_all(tmp.path().join("Binaries/Win64")).unwrap();
        fs::write(tmp.path().join("Binaries/Win64/Root-Shipping.exe"), b"").unwrap();
        fs::create_dir_all(tmp.path().join("Content/Paks")).unwrap();
        let found = detect_unreal_in_directory(tmp.path()).unwrap();
        assert!(found.signals.contains(&UnrealSignal::EngineDirectory));
        assert!(found.signals.contains(&UnrealSignal::ShippingExecutable));
        assert!(found.signals.contains(&UnrealSignal::ContentPaks));
    }

    #[test]
    fn filesystem_detection_uses_game_structure() {
        let tmp = tempfile::tempdir().unwrap();
        let game = tmp.path().join("Example");
        fs::create_dir_all(game.join("Engine/Config")).unwrap();
        fs::create_dir_all(game.join("Binaries/Win64")).unwrap();
        fs::write(game.join("Binaries/Win64/Example-Shipping.exe"), b"").unwrap();
        fs::create_dir_all(game.join("Content/Paks")).unwrap();
        let found = detect_unreal_in_directory(tmp.path()).unwrap();
        assert!(found.signals.contains(&UnrealSignal::EngineDirectory));
        assert!(found.signals.contains(&UnrealSignal::ShippingExecutable));
        assert!(found.signals.contains(&UnrealSignal::ContentPaks));
    }
}
