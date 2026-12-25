//! OptiBep package discovery and validation. Mutations are unavailable without
//! trusted journal provenance and a handle-relative, no-follow backend.
//! Legacy journals are untrusted and must not authorize recovery or removal.

#[cfg(test)]
use sha2::Digest;
use std::fs;
use std::io;
#[cfg(test)]
use std::io::{Read, Write};
use std::path::{Component, Path, PathBuf};

pub const MAX_VARIANT_BYTES: u64 = 1024 * 1024 * 1024;
pub const MAX_FILES_PER_VARIANT: usize = 10_000;
pub const MAX_DIRECTORY_ENTRIES: usize = 20_000;
pub const MAX_DIRECTORY_DEPTH: usize = 64;
#[cfg(test)]
const MAX_JOURNAL_BYTES: u64 = 16 * 1024 * 1024;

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
    UntrustedJournal,
    HashMismatch,
    GameRunning,
    InvalidDestination,
    ModifiedFile,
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

/// Import is disabled until a secure transactional backend is available.
pub fn import_folder(
    _source: &Path,
    _cache_root: &Path,
) -> Result<Vec<(Variant, PathBuf)>, ImportError> {
    Err(ImportError::SecureCopyUnavailable)
}

/// No production release authorizes OptiBep installation.
pub fn install_variant(
    _executable: &Path,
    _assets_root: &Path,
    _variant: Variant,
    _game_running: bool,
) -> Result<PathBuf, ImportError> {
    Err(ImportError::SecureCopyUnavailable)
}

/// The legacy on-disk journal is never accepted as proof of file ownership.
pub fn uninstall(_executable: &Path, _game_running: bool) -> Result<(), ImportError> {
    Err(ImportError::UntrustedJournal)
}

/// Do not read or act on an untrusted journal, even for interrupted installs.
pub fn recover_installation(
    _executable: &Path,
    _game_running: bool,
) -> Result<RecoveryStatus, ImportError> {
    Err(ImportError::UntrustedJournal)
}

#[cfg(test)]
fn install_with_manifest(
    executable: &Path,
    assets_root: &Path,
    variant: Variant,
    game_running: bool,
    manifest: &str,
) -> Result<PathBuf, ImportError> {
    let game_root = validate_unity_executable(executable)?;
    if game_running {
        return Err(ImportError::GameRunning);
    }
    let source = assets_root.join(variant_name(variant));
    if !safe_directory(&fs::symlink_metadata(&source)?) {
        return Err(ImportError::InvalidFolder);
    }
    let files = collect_files(&source)?;
    validate_contents(variant, &files)?;
    let entries = parse_manifest(manifest)?;
    verify_manifest(&source, variant, &files, &entries)?;
    let expected = expected_hashes(variant, &entries)?;
    let target = game_root.to_path_buf();
    transactional_copy(&source, &target, &files, &expected)?;
    Ok(target)
}

#[cfg(test)]
fn legacy_uninstall(executable: &Path, game_running: bool) -> Result<(), ImportError> {
    let root = validate_unity_executable(executable)?;
    if game_running {
        return Err(ImportError::GameRunning);
    }
    resume_uninstall(&root)
}

#[cfg(test)]
fn resume_uninstall(root: &Path) -> Result<(), ImportError> {
    let journal = root.join(".optibep-install.json");
    let mut data = read_journal(&journal)?;
    if !matches!(
        data.phase,
        JournalPhase::Installed | JournalPhase::Uninstalling
    ) {
        return Err(ImportError::InvalidDestination);
    }
    preflight_recovery(root, &data.files)?;
    if data.phase == JournalPhase::Installed {
        data.phase = JournalPhase::Uninstalling;
        persist_journal(&journal, &data)?;
    }
    while let Some(item) = data.files.first().cloned() {
        revalidate_recovery_file(root, &item)?;
        let path = checked_join(root, Path::new(&item.path))?;
        if item.backup
            && !checked_join(&root.join(".optibep-backup"), Path::new(&item.path))?.exists()
        {
            if !path.is_file() || item.backup_sha256.as_deref() != Some(hash_file(&path)?.as_str())
            {
                return Err(ImportError::InvalidFolder);
            }
        } else if path.exists() && hash_file(&path)? == item.sha256 {
            fs::remove_file(&path)?;
        }
        if item.backup {
            let backup = checked_join(&root.join(".optibep-backup"), Path::new(&item.path))?;
            if backup.exists() {
                if path.exists() {
                    return Err(ImportError::ModifiedFile);
                }
                fs::rename(backup, path)?;
            }
        }
        data.files.remove(0);
        persist_journal(&journal, &data)?;
    }
    fs::remove_file(journal)?;
    Ok(())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RecoveryStatus {
    NoTransaction,
    RolledBack,
    Installed,
    Uninstalled,
}

#[cfg(test)]
fn legacy_recover_installation(
    executable: &Path,
    game_running: bool,
) -> Result<RecoveryStatus, ImportError> {
    let root = validate_unity_executable(executable)?;
    if game_running {
        return Err(ImportError::GameRunning);
    }
    let journal_path = root.join(".optibep-install.json");
    if !journal_present(&journal_path)? {
        return Ok(RecoveryStatus::NoTransaction);
    }
    let journal = read_journal(&journal_path)?;
    match journal.phase {
        JournalPhase::Installing => {
            recover_install(&root)?;
            Ok(RecoveryStatus::RolledBack)
        }
        JournalPhase::Installed => Ok(RecoveryStatus::Installed),
        JournalPhase::Uninstalling => {
            resume_uninstall(&root)?;
            Ok(RecoveryStatus::Uninstalled)
        }
    }
}

#[cfg(test)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
enum JournalPhase {
    Installing,
    Installed,
    Uninstalling,
}
#[cfg(test)]
#[derive(serde::Serialize, serde::Deserialize)]
struct Journal {
    phase: JournalPhase,
    stage_owned: bool,
    stage_files: Vec<StageFile>,
    files: Vec<JournalFile>,
}
#[cfg(test)]
#[derive(Clone, serde::Serialize, serde::Deserialize)]
struct StageFile {
    path: String,
    sha256: String,
    owned: bool,
}
#[cfg(test)]
#[derive(Clone, serde::Serialize, serde::Deserialize)]
struct JournalFile {
    path: String,
    sha256: String,
    backup: bool,
    backup_sha256: Option<String>,
}

#[cfg(test)]
fn variant_name(v: Variant) -> &'static str {
    match v {
        Variant::Mono32 => "mono-x86",
        Variant::Mono64 => "mono-x64",
        Variant::Il2Cpp32 => "il2cpp-x86",
        Variant::Il2Cpp64 => "il2cpp-x64",
    }
}
#[cfg(test)]
fn collect_files(root: &Path) -> Result<Vec<PathBuf>, ImportError> {
    let mut files = Vec::new();
    inspect(root, root, 0, &mut files, &mut ScanLimits::default())?;
    files.sort();
    Ok(files)
}
#[cfg(test)]
fn parse_manifest(text: &str) -> Result<Vec<(String, String)>, ImportError> {
    #[derive(serde::Deserialize)]
    struct Manifest {
        schema_version: u32,
        archive_sha256: String,
        variants: std::collections::HashMap<String, Vec<ManifestFile>>,
    }
    #[derive(serde::Deserialize)]
    struct ManifestFile {
        path: String,
        sha256: String,
    }
    let manifest: Manifest = serde_json::from_str(text).map_err(|_| ImportError::InvalidFolder)?;
    if manifest.schema_version != 1 || !valid_sha256(&manifest.archive_sha256) {
        return Err(ImportError::InvalidFolder);
    }
    let mut entries = Vec::new();
    for (variant, files) in manifest.variants {
        if !["mono-x86", "mono-x64", "il2cpp-x86", "il2cpp-x64"].contains(&variant.as_str()) {
            return Err(ImportError::InvalidFolder);
        }
        for file in files {
            let path = Path::new(&file.path);
            if path
                .components()
                .any(|c| !matches!(c, Component::Normal(_)))
                || !valid_sha256(&file.sha256)
            {
                return Err(ImportError::InvalidFolder);
            }
            entries.push((
                file.sha256.to_ascii_lowercase(),
                format!("{variant}/{}", file.path.replace('\\', "/")),
            ));
        }
    }
    Ok(entries)
}
#[cfg(test)]
fn valid_sha256(value: &str) -> bool {
    value.len() == 64 && value.bytes().all(|b| b.is_ascii_hexdigit())
}
#[cfg(test)]
fn expected_hashes(
    variant: Variant,
    entries: &[(String, String)],
) -> Result<std::collections::HashMap<String, String>, ImportError> {
    let prefix = format!("{}/", variant_name(variant));
    Ok(entries
        .iter()
        .filter_map(|(hash, path)| {
            path.strip_prefix(&prefix)
                .map(|rel| (rel.to_owned(), hash.clone()))
        })
        .collect())
}
#[cfg(test)]
fn verify_manifest(
    root: &Path,
    variant: Variant,
    files: &[PathBuf],
    entries: &[(String, String)],
) -> Result<(), ImportError> {
    let prefix = format!("{}/", variant_name(variant));
    let listed: Vec<_> = entries
        .iter()
        .filter(|(_, path)| path.starts_with(&prefix))
        .collect();
    let actual: std::collections::BTreeSet<_> = files
        .iter()
        .map(|p| p.to_string_lossy().replace('\\', "/"))
        .collect();
    let expected: std::collections::BTreeSet<_> = listed
        .iter()
        .map(|(_, p)| p[prefix.len()..].to_owned())
        .collect();
    if actual != expected || listed.len() != expected.len() {
        return Err(ImportError::HashMismatch);
    }
    for file in files {
        let rel = file.to_string_lossy().replace('\\', "/");
        let expected = entries
            .iter()
            .find(|(_, p)| p == &(prefix.clone() + &rel))
            .ok_or(ImportError::HashMismatch)?;
        if hash_file(&root.join(file))? != expected.0 {
            return Err(ImportError::HashMismatch);
        }
    }
    Ok(())
}
#[cfg(test)]
fn hash_file(path: &Path) -> Result<String, ImportError> {
    let mut f = fs::File::open(path)?;
    let mut h = sha2::Sha256::new();
    let mut buf = [0u8; 65536];
    loop {
        let n = f.read(&mut buf)?;
        if n == 0 {
            break;
        }
        sha2::Digest::update(&mut h, &buf[..n]);
    }
    Ok(format!("{:x}", sha2::Digest::finalize(h)))
}
#[cfg(test)]
fn checked_join(root: &Path, relative: &Path) -> Result<PathBuf, ImportError> {
    if relative.as_os_str().is_empty()
        || relative
            .components()
            .any(|c| !matches!(c, Component::Normal(_)))
    {
        return Err(ImportError::InvalidFolder);
    }
    Ok(root.join(relative))
}
#[cfg(test)]
fn validate_unity_executable(executable: &Path) -> Result<PathBuf, ImportError> {
    let meta = fs::symlink_metadata(executable)?;
    if !meta.is_file()
        || meta.file_type().is_symlink()
        || is_reparse(&meta)
        || !executable
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("exe"))
    {
        return Err(ImportError::InvalidDestination);
    }
    let root = executable.parent().ok_or(ImportError::InvalidDestination)?;
    let root_meta = fs::symlink_metadata(root)?;
    if !root_meta.is_dir() || root_meta.file_type().is_symlink() || is_reparse(&root_meta) {
        return Err(ImportError::InvalidDestination);
    }
    let canonical = fs::canonicalize(root)?;
    let unity = canonical.join("UnityPlayer.dll");
    let unity_meta = fs::symlink_metadata(unity)?;
    if !unity_meta.is_file() || unity_meta.file_type().is_symlink() || is_reparse(&unity_meta) {
        return Err(ImportError::InvalidDestination);
    }
    Ok(canonical)
}
#[cfg(test)]
fn check_safe_parents(root: &Path, path: &Path) -> Result<(), ImportError> {
    let relative = path
        .strip_prefix(root)
        .map_err(|_| ImportError::InvalidFolder)?;
    let mut current = root.to_path_buf();
    for part in relative.parent().unwrap_or(Path::new("")).components() {
        if let Component::Normal(name) = part {
            current.push(name);
            if let Ok(m) = fs::symlink_metadata(&current) {
                if !m.is_dir() || m.file_type().is_symlink() || is_reparse(&m) {
                    return Err(ImportError::InvalidFolder);
                }
            }
        } else {
            return Err(ImportError::InvalidFolder);
        }
    }
    Ok(())
}
#[cfg(test)]
fn check_backup_root(root: &Path) -> Result<(), ImportError> {
    let path = root.join(".optibep-backup");
    if let Ok(meta) = fs::symlink_metadata(path) {
        if !meta.is_dir() || meta.file_type().is_symlink() || is_reparse(&meta) {
            return Err(ImportError::InvalidFolder);
        }
    }
    Ok(())
}
#[cfg(test)]
fn transactional_copy(
    source: &Path,
    target: &Path,
    files: &[PathBuf],
    expected: &std::collections::HashMap<String, String>,
) -> Result<(), ImportError> {
    fs::create_dir_all(target)?;
    let journal_path = target.join(".optibep-install.json");
    if journal_present(&journal_path)? {
        return Err(ImportError::InvalidDestination);
    }
    let stage = target.join(".optibep-stage");
    if fs::symlink_metadata(&stage).is_ok() {
        return Err(ImportError::InvalidDestination);
    }
    let mut journal = Journal {
        phase: JournalPhase::Installing,
        stage_owned: true,
        stage_files: files
            .iter()
            .map(|rel| {
                let key = rel.to_string_lossy().replace('\\', "/");
                Ok(StageFile {
                    path: key.clone(),
                    sha256: expected.get(&key).ok_or(ImportError::HashMismatch)?.clone(),
                    owned: false,
                })
            })
            .collect::<Result<Vec<_>, ImportError>>()?,
        files: Vec::new(),
    };
    persist_journal(&journal_path, &journal)?;
    let operation = (|| -> Result<(), ImportError> {
        fs::create_dir(&stage)?;
        for rel in files {
            let staged_file = checked_join(&stage, rel)?;
            if let Some(parent) = staged_file.parent() {
                fs::create_dir_all(parent)?;
            }
            let mut input = fs::File::open(source.join(rel))?;
            let mut output = fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&staged_file)?;
            let stage_file = journal
                .stage_files
                .iter_mut()
                .find(|item| item.path == rel.to_string_lossy().replace('\\', "/"))
                .ok_or(ImportError::InvalidFolder)?;
            stage_file.owned = true;
            persist_journal(&journal_path, &journal)?;
            io::copy(&mut input, &mut output)?;
            output.flush()?;
            output.sync_all()?;
            let key = rel.to_string_lossy().replace('\\', "/");
            if expected.get(&key).is_none_or(|pinned| {
                hash_file(&staged_file)
                    .map(|actual| actual != *pinned)
                    .unwrap_or(true)
            }) {
                return Err(ImportError::HashMismatch);
            }
        }

        for rel in files {
            let dst = checked_join(target, rel)?;
            check_safe_parents(target, &dst)?;
            if let Some(p) = dst.parent() {
                fs::create_dir_all(p)?;
            }
            let backup = dst.exists();
            let staged_file = checked_join(&stage, rel)?;
            let hash = hash_file(&staged_file)?;
            let backup_sha256 = if backup {
                let metadata = fs::symlink_metadata(&dst)?;
                if !metadata.is_file() || metadata.file_type().is_symlink() || is_reparse(&metadata)
                {
                    return Err(ImportError::InvalidFolder);
                }
                Some(hash_file(&dst)?)
            } else {
                None
            };
            journal.files.push(JournalFile {
                path: rel.to_string_lossy().replace('\\', "/"),
                sha256: hash,
                backup,
                backup_sha256,
            });
            persist_journal(&journal_path, &journal)?;
            if backup {
                let metadata = fs::symlink_metadata(&dst)?;
                if !metadata.is_file() || metadata.file_type().is_symlink() || is_reparse(&metadata)
                {
                    return Err(ImportError::InvalidFolder);
                }
                let backup_root = target.join(".optibep-backup");
                check_backup_root(target)?;
                let saved = checked_join(&backup_root, rel)?;
                check_safe_parents(&backup_root, &saved)?;
                if let Some(parent) = saved.parent() {
                    fs::create_dir_all(parent)?;
                }
                if saved.exists() {
                    return Err(ImportError::InvalidDestination);
                }
                fs::rename(&dst, saved)?;
            }
            fs::rename(staged_file, &dst)?;
        }
        remove_owned_stage(&stage, &journal.stage_files)?;
        journal.phase = JournalPhase::Installed;
        journal.stage_owned = false;
        persist_journal(&journal_path, &journal)?;
        Ok(())
    })();
    if let Err(error) = operation {
        let _ = recover_install(target);
        return Err(error);
    }
    Ok(())
}
#[cfg(test)]
fn existing_file_hash(path: &Path) -> Result<Option<String>, ImportError> {
    let metadata = match fs::symlink_metadata(path) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error.into()),
    };
    if !metadata.is_file() || metadata.file_type().is_symlink() || is_reparse(&metadata) {
        return Err(ImportError::InvalidFolder);
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if metadata.nlink() != 1 {
            return Err(ImportError::InvalidFolder);
        }
    }
    hash_file(path).map(Some)
}

// These are test-only path checks, not a production answer to concurrent path replacement.
#[cfg(test)]
fn revalidate_recovery_file(root: &Path, item: &JournalFile) -> Result<(), ImportError> {
    let relative = Path::new(&item.path);
    let destination = checked_join(root, relative)?;
    check_safe_parents(root, &destination)?;
    check_backup_root(root)?;
    let backup_root = root.join(".optibep-backup");
    let backup = checked_join(&backup_root, relative)?;
    check_safe_parents(&backup_root, &backup)?;
    let current = existing_file_hash(&destination)?;
    let saved = existing_file_hash(&backup)?;
    let recorded_backup = item.backup_sha256.as_deref();
    if current
        .as_deref()
        .is_some_and(|hash| hash != item.sha256 && Some(hash) != recorded_backup)
        || saved
            .as_deref()
            .is_some_and(|hash| Some(hash) != recorded_backup)
    {
        return Err(ImportError::ModifiedFile);
    }
    if item.backup && saved.is_none() && current.as_deref() != recorded_backup {
        return Err(ImportError::InvalidFolder);
    }
    Ok(())
}

#[cfg(test)]
fn preflight_recovery(root: &Path, files: &[JournalFile]) -> Result<(), ImportError> {
    let mut seen = std::collections::HashSet::new();
    for item in files {
        let path = item.path.replace('\\', "/").to_ascii_lowercase();
        if !seen.insert(path)
            || !valid_sha256(&item.sha256)
            || item.backup != item.backup_sha256.is_some()
            || item
                .backup_sha256
                .as_deref()
                .is_some_and(|hash| !valid_sha256(hash))
        {
            return Err(ImportError::InvalidFolder);
        }
        revalidate_recovery_file(root, item)?;
    }
    Ok(())
}

#[cfg(test)]
fn recover_install(root: &Path) -> Result<(), ImportError> {
    let journal_path = root.join(".optibep-install.json");
    let journal = read_journal(&journal_path)?;
    if journal.phase != JournalPhase::Installing {
        return Err(ImportError::InvalidDestination);
    }
    preflight_recovery(root, &journal.files)?;
    for item in journal.files.iter().rev() {
        revalidate_recovery_file(root, item)?;
        let rel = Path::new(&item.path);
        let dst = checked_join(root, rel)?;
        check_safe_parents(root, &dst)?;
        check_backup_root(root)?;
        let saved = checked_join(&root.join(".optibep-backup"), rel)?;
        check_safe_parents(&root.join(".optibep-backup"), &saved)?;
        let dst_exists = dst.exists();
        let saved_exists = saved.exists();
        if dst_exists {
            let meta = fs::symlink_metadata(&dst)?;
            if !meta.is_file() || meta.file_type().is_symlink() || is_reparse(&meta) {
                return Err(ImportError::InvalidFolder);
            }
            let current_hash = hash_file(&dst)?;
            if item.backup
                && item.backup_sha256.as_deref() == Some(current_hash.as_str())
                && !saved_exists
            {
                continue;
            }
            if item.backup && !saved_exists {
                return Err(ImportError::InvalidFolder);
            }
            if current_hash != item.sha256 {
                return Err(ImportError::ModifiedFile);
            }
            fs::remove_file(&dst)?;
        }
        if item.backup && saved_exists {
            let backup_meta = fs::symlink_metadata(&saved)?;
            if !backup_meta.is_file()
                || backup_meta.file_type().is_symlink()
                || is_reparse(&backup_meta)
            {
                return Err(ImportError::InvalidFolder);
            }
            if item.backup_sha256.as_deref() != Some(hash_file(&saved)?.as_str()) {
                return Err(ImportError::ModifiedFile);
            }
            if dst.exists() {
                return Err(ImportError::InvalidDestination);
            }
            if let Some(parent) = dst.parent() {
                fs::create_dir_all(parent)?;
            }
            fs::rename(saved, dst)?;
        } else if item.backup && !dst_exists {
            return Err(ImportError::InvalidFolder);
        }
    }
    if journal.stage_owned {
        let stage = root.join(".optibep-stage");
        if let Ok(meta) = fs::symlink_metadata(&stage) {
            if !meta.is_dir() || meta.file_type().is_symlink() || is_reparse(&meta) {
                return Err(ImportError::InvalidFolder);
            }
            remove_owned_stage(&stage, &journal.stage_files)?;
        }
    }
    fs::remove_file(journal_path)?;
    Ok(())
}
#[cfg(test)]
fn journal_present(path: &Path) -> Result<bool, ImportError> {
    match fs::symlink_metadata(path) {
        Ok(_) => Ok(true),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(error) => Err(ImportError::Io(error)),
    }
}
#[cfg(test)]
fn read_journal(path: &Path) -> Result<Journal, ImportError> {
    let metadata = fs::symlink_metadata(path)?;
    if !metadata.is_file()
        || metadata.file_type().is_symlink()
        || is_reparse(&metadata)
        || metadata.len() > MAX_JOURNAL_BYTES
    {
        return Err(ImportError::InvalidFolder);
    }
    let bytes = fs::read(path)?;
    if bytes.len() as u64 > MAX_JOURNAL_BYTES {
        return Err(ImportError::InvalidFolder);
    }
    serde_json::from_slice(&bytes).map_err(|_| ImportError::InvalidFolder)
}
#[cfg(test)]
fn remove_owned_stage(stage: &Path, files: &[StageFile]) -> Result<(), ImportError> {
    let meta = fs::symlink_metadata(stage)?;
    if !meta.is_dir() || meta.file_type().is_symlink() || is_reparse(&meta) {
        return Err(ImportError::InvalidFolder);
    }
    let mut found_files = Vec::new();
    let mut directories = Vec::new();
    collect_stage_entries(stage, stage, &mut found_files, &mut directories)?;
    for relative in &found_files {
        let key = relative.to_string_lossy().replace('\\', "/");
        if !files.iter().any(|item| item.path == key && item.owned) {
            return Err(ImportError::InvalidFolder);
        }
    }
    for directory in &directories {
        let relative = directory
            .strip_prefix(stage)
            .map_err(|_| ImportError::InvalidFolder)?;
        if !files
            .iter()
            .any(|item| Path::new(&item.path).starts_with(relative))
        {
            return Err(ImportError::InvalidFolder);
        }
    }
    for relative in found_files.iter().rev() {
        fs::remove_file(stage.join(relative))?;
    }
    directories.sort_by_key(|path| std::cmp::Reverse(path.components().count()));
    for directory in directories {
        fs::remove_dir(directory)?;
    }
    fs::remove_dir(stage)?;
    Ok(())
}
#[cfg(test)]
fn collect_stage_entries(
    root: &Path,
    directory: &Path,
    files: &mut Vec<PathBuf>,
    dirs: &mut Vec<PathBuf>,
) -> Result<(), ImportError> {
    for entry in fs::read_dir(directory)? {
        let path = entry?.path();
        let metadata = fs::symlink_metadata(&path)?;
        if metadata.file_type().is_symlink() || is_reparse(&metadata) {
            return Err(ImportError::InvalidFolder);
        }
        if metadata.is_dir() {
            dirs.push(path.clone());
            collect_stage_entries(root, &path, files, dirs)?;
        } else if metadata.is_file() {
            files.push(
                path.strip_prefix(root)
                    .map_err(|_| ImportError::InvalidFolder)?
                    .to_path_buf(),
            );
        } else {
            return Err(ImportError::InvalidFolder);
        }
    }
    Ok(())
}
#[cfg(test)]
fn persist_journal(path: &Path, journal: &Journal) -> Result<(), ImportError> {
    let temp = path.with_file_name(format!(".optibep-journal-{}.tmp", uuid::Uuid::new_v4()));
    let bytes = serde_json::to_vec(journal).map_err(|_| ImportError::InvalidFolder)?;
    let mut file = fs::OpenOptions::new()
        .create_new(true)
        .write(true)
        .open(&temp)?;
    file.write_all(&bytes)?;
    file.sync_all()?;
    fs::rename(temp, path)?;
    Ok(())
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

    fn install_fixture(base: &Path) -> (PathBuf, PathBuf, String) {
        let game = base.join("game");
        let exe = game.join("Game.exe");
        fs::create_dir_all(&game).unwrap();
        fs::write(&exe, b"exe").unwrap();
        fs::write(game.join("UnityPlayer.dll"), b"unity").unwrap();
        let assets = base.join("assets").join("mono-x86");
        fs::create_dir_all(assets.join("BepInEx/core")).unwrap();
        fs::write(assets.join("winhttp.dll"), b"new dll").unwrap();
        fs::write(assets.join("doorstop_config.ini"), b"config").unwrap();
        fs::write(
            assets.join("BepInEx/core/BepInEx.Unity.Mono.Preloader.dll"),
            b"preloader",
        )
        .unwrap();
        let files = collect_files(&assets).unwrap();
        let listed: Vec<_> = files.iter().map(|p| serde_json::json!({"path":p.to_string_lossy(), "sha256":hash_file(&assets.join(p)).unwrap()})).collect();
        let manifest = serde_json::json!({"schema_version":1,"archive_sha256":"a".repeat(64),"variants":{"mono-x86":listed}}).to_string();
        (exe, base.join("assets"), manifest)
    }

    #[test]
    fn installs_and_uninstalls_owned_files_restoring_backup() {
        let temp = tempfile::tempdir().unwrap();
        let (exe, assets, manifest) = install_fixture(temp.path());
        let root = exe.parent().unwrap();
        fs::write(root.join("doorstop_config.ini"), b"original").unwrap();
        install_with_manifest(&exe, &assets, Variant::Mono32, false, &manifest).unwrap();
        assert_eq!(fs::read(root.join("winhttp.dll")).unwrap(), b"new dll");
        legacy_uninstall(&exe, false).unwrap();
        assert_eq!(
            fs::read(root.join("doorstop_config.ini")).unwrap(),
            b"original"
        );
        assert!(!root.join("winhttp.dll").exists());
    }

    #[test]
    fn bad_hash_fails_before_mutating_game() {
        let temp = tempfile::tempdir().unwrap();
        let (exe, assets, _) = install_fixture(temp.path());
        let root = exe.parent().unwrap();
        let bad = serde_json::json!({"schema_version":1,"archive_sha256":"a".repeat(64),"variants":{"mono-x86":[{"path":"winhttp.dll","sha256":"0".repeat(64)}]}}).to_string();
        assert!(matches!(
            install_with_manifest(&exe, &assets, Variant::Mono32, false, &bad),
            Err(ImportError::HashMismatch)
        ));
        assert!(!root.join("winhttp.dll").exists());
    }

    #[test]
    fn rollback_restores_backup_after_destination_conflict() {
        let temp = tempfile::tempdir().unwrap();
        let (exe, assets, manifest) = install_fixture(temp.path());
        let root = exe.parent().unwrap();
        fs::write(root.join("doorstop_config.ini"), b"original").unwrap();
        fs::create_dir(root.join("winhttp.dll")).unwrap();
        assert!(install_with_manifest(&exe, &assets, Variant::Mono32, false, &manifest).is_err());
        assert!(root.join("winhttp.dll").is_dir());
        assert_eq!(
            fs::read(root.join("doorstop_config.ini")).unwrap(),
            b"original"
        );
        assert!(!root.join(".optibep-install.json").exists());
    }

    #[test]
    fn interrupted_install_recovers_backup_without_destination_file() {
        let temp = tempfile::tempdir().unwrap();
        let (exe, assets, manifest) = install_fixture(temp.path());
        let root = exe.parent().unwrap();
        let rel = Path::new("doorstop_config.ini");
        fs::write(root.join(rel), b"original").unwrap();
        let staged = assets.join("mono-x86").join(rel);
        let installed_hash = hash_file(&staged).unwrap();
        let backup_hash = hash_file(&root.join(rel)).unwrap();
        let saved = root.join(".optibep-backup").join(rel);
        fs::create_dir_all(saved.parent().unwrap()).unwrap();
        fs::rename(root.join(rel), &saved).unwrap();
        let journal = Journal {
            phase: JournalPhase::Installing,
            stage_owned: true,
            stage_files: Vec::new(),
            files: vec![JournalFile {
                path: rel.to_string_lossy().into_owned(),
                sha256: installed_hash,
                backup: true,
                backup_sha256: Some(backup_hash),
            }],
        };
        persist_journal(&root.join(".optibep-install.json"), &journal).unwrap();
        assert!(install_with_manifest(&exe, &assets, Variant::Mono32, false, &manifest).is_err());
        legacy_recover_installation(&exe, false).unwrap();
        assert_eq!(fs::read(root.join(rel)).unwrap(), b"original");
        assert!(!root.join(".optibep-install.json").exists());
    }

    #[test]
    fn recovery_before_backup_move_keeps_original() {
        let temp = tempfile::tempdir().unwrap();
        let (exe, assets, _) = install_fixture(temp.path());
        let root = exe.parent().unwrap();
        let rel = Path::new("doorstop_config.ini");
        fs::write(root.join(rel), b"original").unwrap();
        let installed_hash = hash_file(&assets.join("mono-x86").join(rel)).unwrap();
        let backup_hash = hash_file(&root.join(rel)).unwrap();
        persist_journal(
            &root.join(".optibep-install.json"),
            &Journal {
                phase: JournalPhase::Installing,
                stage_owned: true,
                stage_files: Vec::new(),
                files: vec![JournalFile {
                    path: rel.to_string_lossy().into_owned(),
                    sha256: installed_hash,
                    backup: true,
                    backup_sha256: Some(backup_hash),
                }],
            },
        )
        .unwrap();
        assert_eq!(
            legacy_recover_installation(&exe, false).unwrap(),
            RecoveryStatus::RolledBack
        );
        assert_eq!(fs::read(root.join(rel)).unwrap(), b"original");
    }

    #[test]
    fn committed_install_recovery_does_not_rollback() {
        let temp = tempfile::tempdir().unwrap();
        let (exe, assets, manifest) = install_fixture(temp.path());
        install_with_manifest(&exe, &assets, Variant::Mono32, false, &manifest).unwrap();
        assert_eq!(
            legacy_recover_installation(&exe, false).unwrap(),
            RecoveryStatus::Installed
        );
        assert!(exe.parent().unwrap().join("winhttp.dll").exists());
    }

    #[test]
    fn uninstall_refuses_missing_backup_without_deleting_installed_file() {
        let temp = tempfile::tempdir().unwrap();
        let (exe, assets, manifest) = install_fixture(temp.path());
        let root = exe.parent().unwrap();
        fs::write(root.join("doorstop_config.ini"), b"original").unwrap();
        install_with_manifest(&exe, &assets, Variant::Mono32, false, &manifest).unwrap();
        fs::remove_file(root.join(".optibep-backup/doorstop_config.ini")).unwrap();
        assert!(matches!(
            legacy_uninstall(&exe, false),
            Err(ImportError::InvalidFolder)
        ));
        assert_eq!(
            fs::read(root.join("doorstop_config.ini")).unwrap(),
            b"config"
        );
        assert!(root.join(".optibep-install.json").exists());
    }

    #[test]
    fn rollback_refuses_tampered_backup_before_removing_any_installed_file() {
        let temp = tempfile::tempdir().unwrap();
        let (exe, assets, manifest) = install_fixture(temp.path());
        let root = exe.parent().unwrap();
        fs::write(root.join("doorstop_config.ini"), b"original").unwrap();
        install_with_manifest(&exe, &assets, Variant::Mono32, false, &manifest).unwrap();
        let journal_path = root.join(".optibep-install.json");
        let mut journal = read_journal(&journal_path).unwrap();
        journal.phase = JournalPhase::Installing;
        persist_journal(&journal_path, &journal).unwrap();
        let backup = root.join(".optibep-backup/doorstop_config.ini");
        fs::write(&backup, b"tampered").unwrap();
        let before: Vec<_> = journal
            .files
            .iter()
            .map(|entry| fs::read(root.join(&entry.path)).unwrap())
            .collect();
        assert!(matches!(
            legacy_recover_installation(&exe, false),
            Err(ImportError::ModifiedFile)
        ));
        for (entry, expected) in journal.files.iter().zip(before) {
            assert_eq!(fs::read(root.join(&entry.path)).unwrap(), expected);
        }
        assert!(journal_path.exists());
        assert_eq!(fs::read(backup).unwrap(), b"tampered");
    }

    #[test]
    fn interrupted_install_refuses_missing_backup_and_preserves_destination() {
        let temp = tempfile::tempdir().unwrap();
        let (exe, assets, _) = install_fixture(temp.path());
        let root = exe.parent().unwrap();
        let rel = Path::new("doorstop_config.ini");
        fs::write(root.join(rel), b"installed-but-backup-lost").unwrap();
        let journal = Journal {
            phase: JournalPhase::Installing,
            stage_owned: true,
            stage_files: Vec::new(),
            files: vec![JournalFile {
                path: rel.to_string_lossy().into_owned(),
                sha256: hash_file(&root.join(rel)).unwrap(),
                backup: true,
                backup_sha256: Some("a".repeat(64)),
            }],
        };
        persist_journal(&root.join(".optibep-install.json"), &journal).unwrap();
        assert!(matches!(
            legacy_recover_installation(&exe, false),
            Err(ImportError::InvalidFolder)
        ));
        assert_eq!(
            fs::read(root.join(rel)).unwrap(),
            b"installed-but-backup-lost"
        );
        assert!(root.join(".optibep-install.json").exists());
        let _ = assets;
    }

    #[cfg(unix)]
    #[test]
    fn symlinked_backup_parent_is_rejected_without_touching_outside_target() {
        use std::os::unix::fs::symlink;
        let temp = tempfile::tempdir().unwrap();
        let (exe, assets, manifest) = install_fixture(temp.path());
        let root = exe.parent().unwrap();
        let nested = Path::new("BepInEx/core/BepInEx.Unity.Mono.Preloader.dll");
        let destination = root.join(nested);
        fs::create_dir_all(destination.parent().unwrap()).unwrap();
        fs::write(&destination, b"original").unwrap();
        let outside = temp.path().join("outside");
        fs::create_dir(&outside).unwrap();
        fs::write(outside.join("sentinel"), b"untouched").unwrap();
        let backup_root = root.join(".optibep-backup");
        fs::create_dir(&backup_root).unwrap();
        symlink(&outside, backup_root.join("BepInEx")).unwrap();
        assert!(install_with_manifest(&exe, &assets, Variant::Mono32, false, &manifest).is_err());
        assert_eq!(fs::read(outside.join("sentinel")).unwrap(), b"untouched");
        assert_eq!(fs::read(destination).unwrap(), b"original");
    }

    #[test]
    fn interrupted_uninstall_retries_when_owned_file_was_already_removed() {
        let temp = tempfile::tempdir().unwrap();
        let (exe, assets, manifest) = install_fixture(temp.path());
        let root = exe.parent().unwrap();
        fs::write(root.join("doorstop_config.ini"), b"original").unwrap();
        install_with_manifest(&exe, &assets, Variant::Mono32, false, &manifest).unwrap();
        let journal_path = root.join(".optibep-install.json");
        let mut journal: Journal =
            serde_json::from_slice(&fs::read(&journal_path).unwrap()).unwrap();
        let item_path = journal
            .files
            .iter()
            .find(|f| f.path == "doorstop_config.ini")
            .unwrap()
            .path
            .clone();
        journal.phase = JournalPhase::Uninstalling;
        persist_journal(&journal_path, &journal).unwrap();
        fs::remove_file(root.join(&item_path)).unwrap();
        assert_eq!(
            legacy_recover_installation(&exe, false).unwrap(),
            RecoveryStatus::Uninstalled
        );
        assert_eq!(
            fs::read(root.join("doorstop_config.ini")).unwrap(),
            b"original"
        );
        assert!(!root.join(".optibep-install.json").exists());
    }

    #[test]
    fn existing_journal_is_never_removed_by_reinstall() {
        let temp = tempfile::tempdir().unwrap();
        let (exe, assets, manifest) = install_fixture(temp.path());
        let root = exe.parent().unwrap();
        let journal = root.join(".optibep-install.json");
        fs::write(&journal, b"foreign journal").unwrap();
        assert!(install_with_manifest(&exe, &assets, Variant::Mono32, false, &manifest).is_err());
        assert_eq!(fs::read(journal).unwrap(), b"foreign journal");
    }

    #[test]
    fn manifest_must_match_exact_selected_variant_file_set() {
        let temp = tempfile::tempdir().unwrap();
        let (exe, assets, _) = install_fixture(temp.path());
        let root = exe.parent().unwrap();
        let extra = serde_json::json!({"schema_version":1,"archive_sha256":"a".repeat(64),"variants":{"mono-x86":[{"path":"winhttp.dll","sha256":hash_file(&assets.join("mono-x86/winhttp.dll")).unwrap()}]}}).to_string();
        assert!(matches!(
            install_with_manifest(&exe, &assets, Variant::Mono32, false, &extra),
            Err(ImportError::HashMismatch)
        ));
        assert!(!root.join("winhttp.dll").exists());
    }

    #[test]
    fn staging_rechecks_pinned_hash_after_source_changes() {
        let temp = tempfile::tempdir().unwrap();
        let (exe, assets, manifest) = install_fixture(temp.path());
        let source = assets.join("mono-x86");
        let files = collect_files(&source).unwrap();
        let entries = parse_manifest(&manifest).unwrap();
        verify_manifest(&source, Variant::Mono32, &files, &entries).unwrap();
        let expected = expected_hashes(Variant::Mono32, &entries).unwrap();
        fs::write(source.join("winhttp.dll"), b"changed after verify").unwrap();
        let game = exe.parent().unwrap();
        assert!(matches!(
            transactional_copy(&source, game, &files, &expected),
            Err(ImportError::HashMismatch)
        ));
        assert!(!game.join("winhttp.dll").exists());
        assert!(!game.join(".optibep-install.json").exists());
    }

    #[test]
    fn recovers_owned_incomplete_stage_from_empty_install_journal() {
        let temp = tempfile::tempdir().unwrap();
        let (exe, assets, _) = install_fixture(temp.path());
        let root = exe.parent().unwrap();
        fs::write(root.join("user-file.txt"), b"preserve me").unwrap();
        let stage = root.join(".optibep-stage");
        fs::create_dir(&stage).unwrap();
        fs::write(stage.join("doorstop_config.ini"), b"partial staging data").unwrap();
        persist_journal(
            &root.join(".optibep-install.json"),
            &Journal {
                phase: JournalPhase::Installing,
                stage_owned: true,
                stage_files: vec![StageFile {
                    path: "doorstop_config.ini".into(),
                    sha256: hash_file(&assets.join("mono-x86/doorstop_config.ini")).unwrap(),
                    owned: true,
                }],
                files: Vec::new(),
            },
        )
        .unwrap();
        assert_eq!(
            legacy_recover_installation(&exe, false).unwrap(),
            RecoveryStatus::RolledBack
        );
        assert!(!stage.exists());
        assert_eq!(
            fs::read(root.join("user-file.txt")).unwrap(),
            b"preserve me"
        );
    }

    #[test]
    fn recovery_preserves_unknown_file_in_owned_stage() {
        let temp = tempfile::tempdir().unwrap();
        let (exe, assets, _) = install_fixture(temp.path());
        let root = exe.parent().unwrap();
        let stage = root.join(".optibep-stage");
        fs::create_dir(&stage).unwrap();
        fs::write(stage.join("doorstop_config.ini"), b"tracked partial").unwrap();
        fs::write(stage.join("user-added.txt"), b"user data").unwrap();
        let journal = Journal {
            phase: JournalPhase::Installing,
            stage_owned: true,
            stage_files: vec![StageFile {
                path: "doorstop_config.ini".into(),
                sha256: hash_file(&assets.join("mono-x86/doorstop_config.ini")).unwrap(),
                owned: true,
            }],
            files: Vec::new(),
        };
        persist_journal(&root.join(".optibep-install.json"), &journal).unwrap();
        assert!(legacy_recover_installation(&exe, false).is_err());
        assert_eq!(
            fs::read(stage.join("user-added.txt")).unwrap(),
            b"user data"
        );
        assert_eq!(
            fs::read(stage.join("doorstop_config.ini")).unwrap(),
            b"tracked partial"
        );
        assert!(root.join(".optibep-install.json").exists());
    }

    #[test]
    fn refuses_preexisting_foreign_stage_without_removing_it() {
        let temp = tempfile::tempdir().unwrap();
        let (exe, assets, manifest) = install_fixture(temp.path());
        let source = assets.join("mono-x86");
        let files = collect_files(&source).unwrap();
        let entries = parse_manifest(&manifest).unwrap();
        let expected = expected_hashes(Variant::Mono32, &entries).unwrap();
        let stage = exe.parent().unwrap().join(".optibep-stage");
        fs::create_dir(&stage).unwrap();
        fs::write(stage.join("foreign.txt"), b"do not delete").unwrap();
        assert!(matches!(
            transactional_copy(&source, exe.parent().unwrap(), &files, &expected),
            Err(ImportError::InvalidDestination)
        ));
        assert_eq!(
            fs::read(stage.join("foreign.txt")).unwrap(),
            b"do not delete"
        );
        assert!(!exe.parent().unwrap().join(".optibep-install.json").exists());
    }

    #[cfg(unix)]
    #[test]
    fn recovery_rejects_journal_symlink_without_reading_or_touching_target() {
        use std::os::unix::fs::symlink;
        let temp = tempfile::tempdir().unwrap();
        let (exe, _, _) = install_fixture(temp.path());
        let root = exe.parent().unwrap();
        let external = temp.path().join("outside-journal.json");
        fs::write(
            &external,
            br#"{"phase":"Installing","stage_owned":true,"files":[]}"#,
        )
        .unwrap();
        symlink(&external, root.join(".optibep-install.json")).unwrap();
        assert!(matches!(
            legacy_recover_installation(&exe, false),
            Err(ImportError::InvalidFolder)
        ));
        assert_eq!(
            fs::read(&external).unwrap(),
            br#"{"phase":"Installing","stage_owned":true,"files":[]}"#
        );
    }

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
    fn disabled_import_preserves_legacy_journal_and_files() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        let journal = root.join(".optibep-install.json");
        let data = root.join("user-data");
        fs::write(&journal, br#"{"phase":"Uninstalling","files":[]}"#).unwrap();
        fs::write(&data, b"preserve").unwrap();
        assert!(matches!(
            import_folder(root, root),
            Err(ImportError::SecureCopyUnavailable)
        ));
        assert_eq!(
            fs::read(&journal).unwrap(),
            br#"{"phase":"Uninstalling","files":[]}"#
        );
        assert_eq!(fs::read(&data).unwrap(), b"preserve");
    }

    #[test]
    fn validates_direct_variant_and_rejects_missing_dotnet() {
        let temp = tempfile::tempdir().unwrap();
        let source = temp.path().join("source");
        let cache = temp.path().join("cache");
        fs::create_dir(&source).unwrap();
        fs::create_dir(&cache).unwrap();
        let folder = fixture(&source, Variant::Il2Cpp64);
        assert!(import_folder(&folder, &cache).is_err());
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
        assert!(import_folder(&source, &cache).is_err());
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

        assert!(import_folder(&source, &cache).is_err());
        assert_eq!(fs::read(&sentinel).unwrap(), b"user data");
        assert_eq!(fs::read_dir(&cache).unwrap().count(), 1);
    }
}
