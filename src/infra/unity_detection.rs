use std::fs;
use std::io::{self, Read, Seek, SeekFrom};
use std::path::{Component, Path};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UnityScriptingBackend {
    Mono,
    Il2Cpp,
    Unknown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PeMachine {
    X86,
    X64,
    Other(u16),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnityDetection {
    pub is_unity: bool,
    pub scripting_backend: UnityScriptingBackend,
    pub player_machine: Option<PeMachine>,
}

/// Classifies a supplied set of installation-relative paths without accessing the filesystem.
/// Paths may use either slash style; PE bytes, when available, are supplied separately.
pub fn detect_unity<'a>(
    paths: impl IntoIterator<Item = &'a str>,
    player_pe: Option<&[u8]>,
) -> UnityDetection {
    let mut is_unity = false;
    let mut has_mono = false;
    let mut has_il2cpp = false;
    let mut has_game_assembly = false;

    for value in paths {
        let normalized = value.replace('\\', "/");
        let path = Path::new(&normalized);
        let components: Vec<_> = path
            .components()
            .filter_map(|part| match part {
                Component::Normal(name) => name.to_str(),
                _ => None,
            })
            .collect();
        let lower: Vec<_> = components
            .iter()
            .map(|part| part.to_ascii_lowercase())
            .collect();

        if lower.last().is_some_and(|name| *name == "unityplayer.dll") {
            is_unity = true;
        }
        if lower.last().is_some_and(|name| *name == "gameassembly.dll") {
            has_game_assembly = true;
        }
        if lower.len() >= 2
            && lower[lower.len() - 2].ends_with("_data")
            && matches!(
                lower[lower.len() - 1].as_str(),
                "globalgamemanagers" | "data.unity3d"
            )
        {
            is_unity = true;
        }
        if lower.iter().any(|name| name.ends_with("_data")) {
            has_mono |= lower.len() >= 3
                && lower[lower.len() - 2] == "managed"
                && lower[lower.len() - 1] == "assembly-csharp.dll";
            has_il2cpp |= lower.iter().any(|name| name == "il2cpp_data");
        }
    }

    is_unity |= has_game_assembly && has_il2cpp;
    // Backend hints are meaningful only when a Unity marker was found.
    let scripting_backend = if !is_unity {
        UnityScriptingBackend::Unknown
    } else if has_il2cpp && has_game_assembly {
        UnityScriptingBackend::Il2Cpp
    } else if has_mono {
        UnityScriptingBackend::Mono
    } else {
        UnityScriptingBackend::Unknown
    };

    UnityDetection {
        is_unity,
        scripting_backend,
        player_machine: player_pe.and_then(parse_pe_machine),
    }
}

/// Reads the COFF machine field from a bounded PE image, returning `None` for malformed data.
pub fn parse_pe_machine(bytes: &[u8]) -> Option<PeMachine> {
    if bytes.get(0..2)? != b"MZ" {
        return None;
    }
    let pe_offset = u32::from_le_bytes(bytes.get(0x3c..0x40)?.try_into().ok()?) as usize;
    let signature_end = pe_offset.checked_add(4)?;
    let coff_start = signature_end.checked_add(0)?;
    if bytes.get(pe_offset..signature_end)? != b"PE\0\0" {
        return None;
    }
    let machine = u16::from_le_bytes(
        bytes
            .get(coff_start..coff_start.checked_add(2)?)?
            .try_into()
            .ok()?,
    );
    Some(match machine {
        0x014c => PeMachine::X86,
        0x8664 => PeMachine::X64,
        other => PeMachine::Other(other),
    })
}

/// Detects Unity markers beneath a game directory and reads the machine field
/// from the supplied player executable without loading the executable image.
pub fn detect_unity_in_directory(
    game_directory: &Path,
    player_executable: &Path,
) -> io::Result<UnityDetection> {
    let root = fs::canonicalize(game_directory)?;
    if !fs::metadata(&root)?.is_dir() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "game path is not a directory",
        ));
    }
    let executable = if player_executable.is_absolute() {
        player_executable.to_path_buf()
    } else {
        root.join(player_executable)
    };
    if is_reparse_or_symlink(&fs::symlink_metadata(&executable)?) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "player executable is a reparse point",
        ));
    }
    let paths = collect_game_paths(&root)?;
    let executable = fs::canonicalize(executable)?;
    if executable.strip_prefix(&root).is_err() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "player executable is outside the game directory",
        ));
    }
    let pe = read_pe_machine(&executable)?;
    let mut result = detect_unity(paths.iter().map(String::as_str), None);
    result.player_machine = pe;
    Ok(result)
}

fn collect_game_paths(root: &Path) -> io::Result<Vec<String>> {
    const MAX_ENTRIES: usize = 100_000;
    let mut pending = vec![root.to_path_buf()];
    let mut paths = Vec::new();
    let mut examined = 0usize;
    while let Some(directory) = pending.pop() {
        for entry in fs::read_dir(&directory)? {
            examined += 1;
            if examined > MAX_ENTRIES {
                return Err(io::Error::other("game directory exceeds detection limit"));
            }
            let entry = entry?;
            let metadata = fs::symlink_metadata(entry.path())?;
            if is_reparse_or_symlink(&metadata) {
                continue;
            }
            let relative = entry
                .path()
                .strip_prefix(root)
                .map_err(|_| {
                    io::Error::new(io::ErrorKind::InvalidData, "game entry escaped its root")
                })?
                .to_path_buf();
            if metadata.is_dir() {
                pending.push(entry.path());
            } else if metadata.is_file() {
                paths.push(relative.to_string_lossy().replace('\\', "/"));
            }
        }
    }
    Ok(paths)
}

#[cfg(windows)]
fn is_reparse_or_symlink(metadata: &fs::Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;
    metadata.file_type().is_symlink() || metadata.file_attributes() & 0x400 != 0
}

#[cfg(not(windows))]
fn is_reparse_or_symlink(metadata: &fs::Metadata) -> bool {
    metadata.file_type().is_symlink()
}

fn read_pe_machine(path: &Path) -> io::Result<Option<PeMachine>> {
    let mut file = fs::File::open(path)?;
    let mut dos_header = [0u8; 64];
    if file.read_exact(&mut dos_header).is_err() || &dos_header[..2] != b"MZ" {
        return Ok(None);
    }
    let offset = u32::from_le_bytes(dos_header[0x3c..0x40].try_into().unwrap()) as u64;
    file.seek(SeekFrom::Start(offset))?;
    let mut header = [0u8; 6];
    if file.read_exact(&mut header).is_err() || &header[..4] != b"PE\0\0" {
        return Ok(None);
    }
    let machine = u16::from_le_bytes([header[4], header[5]]);
    Ok(Some(match machine {
        0x014c => PeMachine::X86,
        0x8664 => PeMachine::X64,
        other => PeMachine::Other(other),
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fake_pe(machine: u16) -> Vec<u8> {
        let mut bytes = vec![0; 0x80 + 6];
        bytes[..2].copy_from_slice(b"MZ");
        bytes[0x3c..0x40].copy_from_slice(&0x80u32.to_le_bytes());
        bytes[0x80..0x84].copy_from_slice(b"PE\0\0");
        bytes[0x84..0x86].copy_from_slice(&machine.to_le_bytes());
        bytes
    }

    #[test]
    fn detects_unity_markers_and_backend_hints() {
        let mono = detect_unity(
            ["Sample_Data/Managed/Assembly-CSharp.dll", "UnityPlayer.dll"],
            None,
        );
        assert!(mono.is_unity);
        assert_eq!(mono.scripting_backend, UnityScriptingBackend::Mono);

        let il2cpp = detect_unity(
            [
                "Sample_Data/il2cpp_data/Metadata/global-metadata.dat",
                "GameAssembly.dll",
            ],
            None,
        );
        assert!(il2cpp.is_unity);
        assert_eq!(il2cpp.scripting_backend, UnityScriptingBackend::Il2Cpp);

        let data_marker = detect_unity(["Sample_Data/globalgamemanagers"], None);
        assert!(data_marker.is_unity);
    }

    #[test]
    fn parses_supported_pe_machines_and_rejects_malformed_images() {
        assert_eq!(parse_pe_machine(&fake_pe(0x014c)), Some(PeMachine::X86));
        assert_eq!(parse_pe_machine(&fake_pe(0x8664)), Some(PeMachine::X64));
        assert_eq!(
            parse_pe_machine(&fake_pe(0xaa64)),
            Some(PeMachine::Other(0xaa64))
        );
        assert_eq!(parse_pe_machine(b"MZ"), None);
        assert_eq!(parse_pe_machine(&[0; 128]), None);
    }

    #[test]
    fn path_separator_variants_are_supported() {
        assert!(detect_unity([r"Game\UnityPlayer.dll"], None).is_unity);
        assert!(detect_unity([r"Game_Data\data.unity3d"], None).is_unity);
    }

    #[test]
    fn detects_fictitious_installations_and_executable_architectures() {
        for (machine, backend, expected) in [
            (0x8664, "mono", UnityScriptingBackend::Mono),
            (0x014c, "mono", UnityScriptingBackend::Mono),
            (0x8664, "il2cpp", UnityScriptingBackend::Il2Cpp),
            (0x014c, "none", UnityScriptingBackend::Unknown),
        ] {
            let dir = tempfile::tempdir().unwrap();
            let exe = dir.path().join("sample.exe");
            std::fs::write(&exe, fake_pe(machine)).unwrap();
            if backend != "none" {
                std::fs::create_dir(dir.path().join("Sample_Data")).unwrap();
                std::fs::write(dir.path().join("Sample_Data/globalgamemanagers"), b"").unwrap();
            }
            if backend == "mono" {
                std::fs::create_dir(dir.path().join("Sample_Data/Managed")).unwrap();
                std::fs::write(
                    dir.path().join("Sample_Data/Managed/Assembly-CSharp.dll"),
                    b"",
                )
                .unwrap();
            } else if backend == "il2cpp" {
                std::fs::create_dir(dir.path().join("Sample_Data/il2cpp_data")).unwrap();
                std::fs::write(dir.path().join("Sample_Data/il2cpp_data/marker"), b"").unwrap();
                std::fs::write(dir.path().join("GameAssembly.dll"), b"").unwrap();
            }
            let found = detect_unity_in_directory(dir.path(), &exe).unwrap();
            assert_eq!(found.is_unity, backend != "none");
            assert_eq!(found.scripting_backend, expected);
            assert_eq!(
                found.player_machine,
                Some(if machine == 0x8664 {
                    PeMachine::X64
                } else {
                    PeMachine::X86
                })
            );
        }
    }
}
