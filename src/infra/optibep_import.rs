//! OptiBep package discovery and validation. Copying is fail-closed until a
//! handle-relative, no-follow backend is available on the target platform.

use std::fs;
use std::io;
use std::path::{Component, Path, PathBuf};

pub const MAX_VARIANT_BYTES: u64 = 1024 * 1024 * 1024;
pub const MAX_FILES_PER_VARIANT: usize = 10_000;
pub const MAX_DIRECTORY_ENTRIES: usize = 20_000;
pub const MAX_DIRECTORY_DEPTH: usize = 64;

#[derive(Debug)]
pub enum ImportError {
    Io(io::Error),
    InvalidFolder,
    InvalidVariant,
    SizeLimit,
    TooManyFiles,
    TooManyEntries,
    TooDeep,
    SecureCopyUnavailable,
}

impl From<io::Error> for ImportError {
    fn from(error: io::Error) -> Self {
        Self::Io(error)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Variant {
    Mono32,
    Mono64,
    Il2Cpp32,
    Il2Cpp64,
}

impl Variant {
    fn folder(self) -> &'static str {
        match self {
            Self::Mono32 => "MONO/32 Bits",
            Self::Mono64 => "MONO/64 Bits",
            Self::Il2Cpp32 => "IL2CPP/32 Bits",
            Self::Il2Cpp64 => "IL2CPP/64 Bits",
        }
    }

    fn required_file(self) -> &'static str {
        match self {
            Self::Mono32 | Self::Mono64 => "BepInEx/core/BepInEx.Unity.Mono.Preloader.dll",
            Self::Il2Cpp32 | Self::Il2Cpp64 => "BepInEx/core/BepInEx.Unity.IL2CPP.dll",
        }
    }
}

#[derive(Default)]
struct ScanLimits {
    bytes: u64,
    files: usize,
    entries: usize,
}

/// Refuses to copy until a secure backend is implemented. Call `inspect_package`
/// separately to validate a source; this function does not inspect either path.
pub fn import_folder(
    source: &Path,
    cache_root: &Path,
) -> Result<Vec<(Variant, PathBuf)>, ImportError> {
    let _ = (source, cache_root);
    Err(ImportError::SecureCopyUnavailable)
}

/// Inspect supported variants without copying or modifying any files.
pub fn inspect_package(source: &Path) -> Result<Vec<Variant>, ImportError> {
    let metadata = fs::symlink_metadata(source)?;
    if !safe_directory(&metadata) {
        return Err(ImportError::InvalidFolder);
    }
    let selected = selected_variants(source)?;
    let mut result = Vec::new();
    for (variant, path) in selected {
        let mut files = Vec::new();
        inspect(&path, &path, 0, &mut files, &mut ScanLimits::default())?;
        validate_contents(variant, &files)?;
        result.push(variant);
    }
    Ok(result)
}

fn selected_variants(source: &Path) -> Result<Vec<(Variant, PathBuf)>, ImportError> {
    for variant in all_variants() {
        if source.ends_with(Path::new(variant.folder())) {
            return Ok(vec![(variant, source.to_path_buf())]);
        }
    }
    let mut found = Vec::new();
    for variant in all_variants() {
        let runtime = source.join(match variant {
            Variant::Mono32 | Variant::Mono64 => "MONO",
            Variant::Il2Cpp32 | Variant::Il2Cpp64 => "IL2CPP",
        });
        match fs::symlink_metadata(&runtime) {
            Ok(metadata) if safe_directory(&metadata) => {}
            Ok(_) => return Err(ImportError::InvalidFolder),
            Err(error) if error.kind() == io::ErrorKind::NotFound => continue,
            Err(error) => return Err(ImportError::Io(error)),
        }
        let candidate = source.join(variant.folder());
        match fs::symlink_metadata(&candidate) {
            Ok(metadata) if safe_directory(&metadata) => found.push((variant, candidate)),
            Ok(_) => return Err(ImportError::InvalidFolder),
            Err(error) if error.kind() == io::ErrorKind::NotFound => (),
            Err(error) => return Err(ImportError::Io(error)),
        }
    }
    if found.is_empty() {
        return Err(ImportError::InvalidFolder);
    }
    Ok(found)
}

fn all_variants() -> [Variant; 4] {
    [
        Variant::Mono32,
        Variant::Mono64,
        Variant::Il2Cpp32,
        Variant::Il2Cpp64,
    ]
}

fn validate_contents(variant: Variant, files: &[PathBuf]) -> Result<(), ImportError> {
    let has = |name: &str| files.iter().any(|path| path == Path::new(name));
    if !has("winhttp.dll")
        || !has("doorstop_config.ini")
        || !has(variant.required_file())
        || (matches!(variant, Variant::Il2Cpp32 | Variant::Il2Cpp64) && !has("dotnet/coreclr.dll"))
    {
        return Err(ImportError::InvalidVariant);
    }
    Ok(())
}

fn inspect(
    root: &Path,
    directory: &Path,
    depth: usize,
    files: &mut Vec<PathBuf>,
    limits: &mut ScanLimits,
) -> Result<(), ImportError> {
    if depth > MAX_DIRECTORY_DEPTH {
        return Err(ImportError::TooDeep);
    }
    for entry in fs::read_dir(directory)? {
        let entry = entry?;
        limits.entries += 1;
        if limits.entries > MAX_DIRECTORY_ENTRIES {
            return Err(ImportError::TooManyEntries);
        }
        let path = entry.path();
        let relative = path
            .strip_prefix(root)
            .map_err(|_| ImportError::InvalidFolder)?;
        if relative
            .components()
            .any(|component| !matches!(component, Component::Normal(_)))
        {
            return Err(ImportError::InvalidFolder);
        }
        let metadata = fs::symlink_metadata(&path)?;
        if metadata.file_type().is_symlink() || is_reparse(&metadata) {
            return Err(ImportError::InvalidFolder);
        }
        if metadata.is_dir() {
            inspect(root, &path, depth + 1, files, limits)?;
        } else if metadata.is_file() {
            limits.bytes = limits
                .bytes
                .checked_add(metadata.len())
                .ok_or(ImportError::SizeLimit)?;
            limits.files += 1;
            if limits.bytes > MAX_VARIANT_BYTES {
                return Err(ImportError::SizeLimit);
            }
            if limits.files > MAX_FILES_PER_VARIANT {
                return Err(ImportError::TooManyFiles);
            }
            files.push(relative.to_path_buf());
        } else {
            return Err(ImportError::InvalidFolder);
        }
    }
    Ok(())
}

fn safe_directory(metadata: &fs::Metadata) -> bool {
    metadata.is_dir() && !metadata.file_type().is_symlink() && !is_reparse(metadata)
}

#[cfg(windows)]
fn is_reparse(metadata: &fs::Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;
    const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
    metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0
}

#[cfg(not(windows))]
fn is_reparse(_: &fs::Metadata) -> bool {
    false
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn fixture(root: &Path, variant: Variant) -> PathBuf {
        let folder = root.join(variant.folder());
        let core = folder.join("BepInEx/core");
        fs::create_dir_all(&core).unwrap();
        fs::write(folder.join("winhttp.dll"), b"test").unwrap();
        fs::write(folder.join("doorstop_config.ini"), b"test").unwrap();
        fs::write(
            core.join(variant.required_file().rsplit('/').next().unwrap()),
            b"test",
        )
        .unwrap();
        if matches!(variant, Variant::Il2Cpp32 | Variant::Il2Cpp64) {
            fs::create_dir_all(folder.join("dotnet")).unwrap();
            fs::write(folder.join("dotnet/coreclr.dll"), b"test").unwrap();
        }
        folder
    }

    #[test]
    fn refuses_import_without_touching_the_destination() {
        let temp = tempfile::tempdir().unwrap();
        let source = temp.path().join("source");
        let cache = temp.path().join("cache");
        fs::create_dir(&source).unwrap();
        fs::create_dir(&cache).unwrap();
        for variant in all_variants() {
            fixture(&source, variant);
        }
        assert!(matches!(
            import_folder(&source, &cache),
            Err(ImportError::SecureCopyUnavailable)
        ));
        assert_eq!(fs::read_dir(&cache).unwrap().count(), 0);
    }

    #[test]
    fn validates_direct_variant_and_rejects_missing_dotnet() {
        let temp = tempfile::tempdir().unwrap();
        let source = temp.path().join("source");
        let cache = temp.path().join("cache");
        fs::create_dir(&source).unwrap();
        fs::create_dir(&cache).unwrap();
        let folder = fixture(&source, Variant::Il2Cpp64);
        assert!(matches!(
            import_folder(&folder, &cache),
            Err(ImportError::SecureCopyUnavailable)
        ));
        fs::remove_file(folder.join("dotnet/coreclr.dll")).unwrap();
        assert!(matches!(
            inspect_package(&folder),
            Err(ImportError::InvalidVariant)
        ));
    }

    #[test]
    fn pure_validation_accepts_all_four_fixtures() {
        let temp = tempfile::tempdir().unwrap();
        for variant in all_variants() {
            let folder = fixture(temp.path(), variant);
            let mut files = Vec::new();
            inspect(&folder, &folder, 0, &mut files, &mut ScanLimits::default()).unwrap();
            validate_contents(variant, &files).unwrap();
        }
    }

    #[test]
    fn inspection_enforces_resource_limits() {
        let temp = tempfile::tempdir().unwrap();
        fs::write(temp.path().join("file"), b"test").unwrap();
        let mut files = Vec::new();
        let mut entries = ScanLimits {
            entries: MAX_DIRECTORY_ENTRIES,
            ..Default::default()
        };
        assert!(matches!(
            inspect(temp.path(), temp.path(), 0, &mut files, &mut entries),
            Err(ImportError::TooManyEntries)
        ));
        let mut files_count = ScanLimits {
            files: MAX_FILES_PER_VARIANT,
            ..Default::default()
        };
        assert!(matches!(
            inspect(temp.path(), temp.path(), 0, &mut files, &mut files_count),
            Err(ImportError::TooManyFiles)
        ));
        let mut bytes = ScanLimits {
            bytes: MAX_VARIANT_BYTES,
            ..Default::default()
        };
        assert!(matches!(
            inspect(temp.path(), temp.path(), 0, &mut files, &mut bytes),
            Err(ImportError::SizeLimit)
        ));
        assert!(matches!(
            inspect(
                temp.path(),
                temp.path(),
                MAX_DIRECTORY_DEPTH + 1,
                &mut files,
                &mut ScanLimits::default()
            ),
            Err(ImportError::TooDeep)
        ));
    }

    #[cfg(unix)]
    #[test]
    fn hostile_symlinks_are_rejected_and_import_leaves_targets_untouched() {
        use std::os::unix::fs::symlink;

        let temp = tempfile::tempdir().unwrap();
        let source = temp.path().join("source");
        let cache = temp.path().join("cache");
        let outside = temp.path().join("outside");
        fs::create_dir(&source).unwrap();
        fs::create_dir(&cache).unwrap();
        fs::create_dir(&outside).unwrap();
        let target = outside.join("sentinel");
        fs::write(&target, b"do not replace").unwrap();
        let variant = fixture(&source, Variant::Mono64);
        symlink(&outside, variant.join("external")).unwrap();

        assert!(matches!(
            inspect_package(&variant),
            Err(ImportError::InvalidFolder)
        ));
        assert!(matches!(
            import_folder(&source, &cache),
            Err(ImportError::SecureCopyUnavailable)
        ));
        assert_eq!(fs::read(&target).unwrap(), b"do not replace");
        assert_eq!(fs::read_dir(&cache).unwrap().count(), 0);
    }

    #[test]
    fn failed_import_does_not_replace_existing_cache_entries() {
        let temp = tempfile::tempdir().unwrap();
        let source = temp.path().join("source");
        let cache = temp.path().join("cache");
        fs::create_dir(&source).unwrap();
        fs::create_dir(&cache).unwrap();
        let sentinel = cache.join("existing");
        fs::write(&sentinel, b"user data").unwrap();

        assert!(matches!(
            import_folder(&source, &cache),
            Err(ImportError::SecureCopyUnavailable)
        ));
        assert_eq!(fs::read(&sentinel).unwrap(), b"user data");
        assert_eq!(fs::read_dir(&cache).unwrap().count(), 1);
    }
}
