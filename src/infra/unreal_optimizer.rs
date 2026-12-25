//! Conservative Unreal Engine scalability INI editing primitives.
//!
//! Production exposes pure INI merging and rejects filesystem transactions.
//! The path-based transaction model below is only compiled for synthetic unit
//! tests. It does not establish journal provenance or prevent directory races.
//! No profile guarantees reduced RAM use.

#[cfg(test)]
use sha2::{Digest, Sha256};
#[cfg(test)]
use std::fs;
#[cfg(test)]
use std::fs::OpenOptions;
#[cfg(test)]
use std::io::Write;
use std::path::{Path, PathBuf};

#[cfg(test)]
const JOURNAL_NAME: &str = "unreal-optimizer.journal";
#[cfg(test)]
const BACKUP_NAME: &str = "unreal-optimizer.original";
#[cfg(test)]
const JOURNAL_TMP_NAME: &str = "unreal-optimizer.journal.tmp";

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ScalabilityProfile {
    pub resolution_quality: u8,
    pub view_distance_quality: u8,
    pub shadow_quality: u8,
    pub anti_aliasing_quality: u8,
    pub post_process_quality: u8,
    pub texture_quality: u8,
    pub effects_quality: u8,
}

impl ScalabilityProfile {
    pub const LOW: Self = Self {
        resolution_quality: 70,
        view_distance_quality: 0,
        shadow_quality: 0,
        anti_aliasing_quality: 0,
        post_process_quality: 0,
        texture_quality: 0,
        effects_quality: 0,
    };
    pub const BALANCED: Self = Self {
        resolution_quality: 85,
        view_distance_quality: 1,
        shadow_quality: 1,
        anti_aliasing_quality: 2,
        post_process_quality: 1,
        texture_quality: 2,
        effects_quality: 1,
    };
    pub const HIGH: Self = Self {
        resolution_quality: 70,
        view_distance_quality: 0,
        shadow_quality: 0,
        anti_aliasing_quality: 1,
        post_process_quality: 0,
        texture_quality: 1,
        effects_quality: 0,
    };

    pub fn validate(self) -> Result<Self, String> {
        if (70..=100).contains(&self.resolution_quality)
            && owned_values(self)[1..].iter().all(|v| *v <= 3)
        {
            Ok(self)
        } else {
            Err("calidad debe estar en rango 0..=3 y resolución en 70..=100".into())
        }
    }
}

/// Updates only the seven owned keys inside `[ScalabilityGroups]`; other lines
/// and sections are retained verbatim. If the section is absent, it is added.
pub fn merge_scalability_ini(input: &str, profile: ScalabilityProfile) -> Result<String, String> {
    let profile = profile.validate()?;
    let lines: Vec<String> = input.split_inclusive('\n').map(str::to_owned).collect();
    let mut in_section = false;
    let mut found = false;
    let mut done = [false; 7];
    let mut output: Vec<String> = Vec::with_capacity(lines.len() + 3);
    for line in lines {
        let body = line.trim_end_matches(['\r', '\n']);
        let trimmed = body.trim();
        if trimmed.starts_with('[') && trimmed.ends_with(']') {
            if in_section {
                let trailing_blank_start = output
                    .iter()
                    .rposition(|line| !line.trim().is_empty())
                    .map_or(0, |index| index + 1);
                let trailing_blanks = output.split_off(trailing_blank_start);
                append_missing(
                    &mut output,
                    profile,
                    &mut done,
                    if line_ending(&line).is_empty() {
                        "\n"
                    } else {
                        line_ending(&line)
                    },
                );
                output.extend(trailing_blanks);
            }
            in_section = trimmed == "[ScalabilityGroups]";
            found |= in_section;
            output.push(line);
            continue;
        }
        if in_section {
            if let Some(index) = owned_key_index(trimmed) {
                if !done[index] {
                    output.push(format!(
                        "{}={}{}",
                        OWNED_KEYS[index],
                        owned_values(profile)[index],
                        line_ending(&line)
                    ));
                    done[index] = true;
                }
                continue;
            }
        }
        output.push(line);
    }
    if in_section {
        ensure_line_boundary(&mut output);
        append_missing(&mut output, profile, &mut done, "\n");
    }
    if !found {
        if !output.is_empty() && !output.last().is_some_and(|line| line.ends_with('\n')) {
            output.push("\n".into());
        }
        output.push(format!("[ScalabilityGroups]\n{}", owned_lines(profile)));
    }
    Ok(output.concat())
}

fn ensure_line_boundary(out: &mut [String]) {
    if let Some(last) = out.last_mut() {
        if !last.ends_with('\n') {
            last.push('\n');
        }
    }
}

fn line_ending(line: &str) -> &'static str {
    if line.ends_with("\r\n") {
        "\r\n"
    } else if line.ends_with('\n') {
        "\n"
    } else {
        ""
    }
}

fn append_missing(
    out: &mut Vec<String>,
    p: ScalabilityProfile,
    done: &mut [bool; 7],
    ending: &str,
) {
    for (index, line) in owned_lines(p).lines().enumerate() {
        if !done[index] {
            out.push(format!("{line}{ending}"));
            done[index] = true;
        }
    }
}

const OWNED_KEYS: [&str; 7] = [
    "sg.ResolutionQuality",
    "sg.ViewDistanceQuality",
    "sg.AntiAliasingQuality",
    "sg.PostProcessQuality",
    "sg.ShadowQuality",
    "sg.TextureQuality",
    "sg.EffectsQuality",
];
fn owned_values(p: ScalabilityProfile) -> [u8; 7] {
    [
        p.resolution_quality,
        p.view_distance_quality,
        p.anti_aliasing_quality,
        p.post_process_quality,
        p.shadow_quality,
        p.texture_quality,
        p.effects_quality,
    ]
}
fn owned_lines(p: ScalabilityProfile) -> String {
    OWNED_KEYS
        .iter()
        .zip(owned_values(p))
        .map(|(key, value)| format!("{key}={value}\n"))
        .collect()
}
fn owned_key_index(line: &str) -> Option<usize> {
    let key = line.split_once('=')?.0.trim();
    OWNED_KEYS.iter().position(|item| *item == key)
}

#[derive(Debug, thiserror::Error)]
pub enum OptimizerError {
    #[error("I/O en {path}: {source}")]
    Io {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
    #[error("operación insegura: {0}")]
    Unsafe(String),
    #[error("journal inválido o requiere recuperación manual: {0}")]
    Recovery(String),
}

// Production has no authorized target and does not open the supplied paths.
#[cfg(not(test))]
fn unsupported_transaction() -> OptimizerError {
    OptimizerError::Unsafe(
        "Unreal Optimizer solo ofrece guía manual; no se modificarán los archivos".into(),
    )
}

#[cfg(not(test))]
pub fn apply(
    _target: &Path,
    _journal_dir: &Path,
    _profile: ScalabilityProfile,
    _game_is_running: bool,
    _preserve_read_only: bool,
) -> Result<(), OptimizerError> {
    Err(unsupported_transaction())
}

#[cfg(not(test))]
pub fn apply_with_read_only(
    _target: &Path,
    _journal_dir: &Path,
    _profile: ScalabilityProfile,
    _game_is_running: bool,
    _allow_read_only_source: bool,
    _set_read_only_after_apply: bool,
) -> Result<(), OptimizerError> {
    Err(unsupported_transaction())
}

#[cfg(not(test))]
pub fn restore_profile(
    _target: &Path,
    _journal_dir: &Path,
    _game_is_running: bool,
) -> Result<(), OptimizerError> {
    Err(unsupported_transaction())
}

#[cfg(not(test))]
pub fn check_recovery_state(_target: &Path, _journal_dir: &Path) -> Result<(), OptimizerError> {
    Err(unsupported_transaction())
}

#[cfg(test)]
fn io(path: &Path, source: std::io::Error) -> OptimizerError {
    OptimizerError::Io {
        path: path.to_path_buf(),
        source,
    }
}

#[cfg(all(test, windows))]
#[allow(clippy::permissions_set_readonly_false)]
fn clear_windows_readonly(permissions: &mut fs::Permissions) {
    // On Windows this clears FILE_ATTRIBUTE_READONLY; Unix modes are unaffected.
    permissions.set_readonly(false);
}

#[cfg(test)]
fn regular_non_link(path: &Path) -> Result<(), OptimizerError> {
    let meta = fs::symlink_metadata(path).map_err(|e| io(path, e))?;
    if meta.file_type().is_symlink() || !meta.is_file() {
        return Err(OptimizerError::Unsafe(format!(
            "{} no es archivo regular sin enlace simbólico",
            path.display()
        )));
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if meta.nlink() != 1 {
            return Err(OptimizerError::Unsafe(format!(
                "{} tiene enlaces físicos",
                path.display()
            )));
        }
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if meta.file_attributes() & 0x400 != 0 {
            return Err(OptimizerError::Unsafe(format!(
                "{} es un reparse point",
                path.display()
            )));
        }
    }
    Ok(())
}

#[cfg(test)]
fn reject_existing_link(path: &Path) -> Result<(), OptimizerError> {
    match fs::symlink_metadata(path) {
        Ok(meta) if meta.file_type().is_symlink() => Err(OptimizerError::Unsafe(format!(
            "{} es un enlace/reparse point",
            path.display()
        ))),
        Ok(meta) if !meta.is_file() => Err(OptimizerError::Unsafe(format!(
            "{} no es archivo regular",
            path.display()
        ))),
        Ok(_) => regular_non_link(path),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(io(path, error)),
    }
}

#[cfg(test)]
fn digest(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

/// Installs a merged configuration, preserving a non-overwriting original
/// backup and writing a recovery journal before touching the target.
#[cfg(test)]
fn apply_profile(
    target: &Path,
    journal_dir: &Path,
    profile: ScalabilityProfile,
    game_is_running: bool,
    preserve_read_only: bool,
) -> Result<(), OptimizerError> {
    if game_is_running {
        return Err(OptimizerError::Unsafe("el juego está activo".into()));
    }
    regular_non_link(target)?;
    fs::create_dir_all(journal_dir).map_err(|e| io(journal_dir, e))?;
    let journal = journal_dir.join(JOURNAL_NAME);
    reject_existing_link(&journal)?;
    if journal.exists() {
        let (phase, recorded, before, applied, readonly) = read_journal(journal_dir)?;
        if readonly && !preserve_read_only {
            return Err(OptimizerError::Unsafe(
                "archivo de solo lectura requiere opt-in".into(),
            ));
        }
        if recorded != target || !phase.starts_with("APPLY_") {
            return Err(OptimizerError::Recovery(
                "journal incompatible con apply".into(),
            ));
        }
        let current = fs::read(target).map_err(|e| io(target, e))?;
        let base_bytes = if digest(&current) == before {
            current
        } else {
            regular_non_link(&journal_dir.join(BACKUP_NAME))?;
            fs::read(journal_dir.join(BACKUP_NAME))
                .map_err(|e| io(&journal_dir.join(BACKUP_NAME), e))?
        };
        if digest(&base_bytes) != before {
            return Err(OptimizerError::Recovery("backup hash mismatch".into()));
        }
        let base = std::str::from_utf8(&base_bytes)
            .map_err(|_| OptimizerError::Recovery("backup no UTF-8".into()))?;
        let requested = merge_scalability_ini(base, profile).map_err(OptimizerError::Unsafe)?;
        if digest(requested.as_bytes()) != applied {
            return Err(OptimizerError::Unsafe(
                "el perfil solicitado no coincide con la operación journaled".into(),
            ));
        }
        resume_apply(target, journal_dir, profile)?;
        return Ok(());
    }
    let original = fs::read(target).map_err(|e| io(target, e))?;
    let original_permissions = fs::metadata(target)
        .map_err(|e| io(target, e))?
        .permissions();
    let was_read_only = original_permissions.readonly();
    if was_read_only && !preserve_read_only {
        return Err(OptimizerError::Unsafe(
            "archivo de solo lectura requiere opt-in".into(),
        ));
    }
    let text = std::str::from_utf8(&original)
        .map_err(|_| OptimizerError::Unsafe("INI no es UTF-8".into()))?;
    let merged = merge_scalability_ini(text, profile).map_err(OptimizerError::Unsafe)?;
    let backup = journal_dir.join(BACKUP_NAME);
    let stage = target_stage(target)?;
    reject_existing_link(&backup)?;
    reject_existing_link(&stage)?;
    persist_record(
        journal_dir,
        "APPLY_PREPARED",
        target,
        &original,
        merged.as_bytes(),
        was_read_only,
    )?;
    write_new(&backup, &original)?;
    fs::set_permissions(&backup, original_permissions.clone()).map_err(|e| io(&backup, e))?;
    regular_non_link(&backup)?;
    if digest(&fs::read(&backup).map_err(|e| io(&backup, e))?) != digest(&original) {
        return Err(OptimizerError::Recovery("backup hash mismatch".into()));
    }
    write_new(&stage, merged.as_bytes())?;
    let staged_permissions = original_permissions.clone();
    #[cfg(windows)]
    let staged_permissions = {
        let mut permissions = staged_permissions;
        clear_windows_readonly(&mut permissions);
        permissions
    };
    fs::set_permissions(&stage, staged_permissions).map_err(|e| io(&stage, e))?;
    regular_non_link(target)?;
    if digest(&fs::read(target).map_err(|e| io(target, e))?) != digest(&original) {
        return Err(OptimizerError::Unsafe(
            "el INI cambió durante la preparación".into(),
        ));
    }
    replace_test_target(&stage, target, was_read_only)?;
    persist_record(
        journal_dir,
        "APPLY_RENAMED",
        target,
        &original,
        merged.as_bytes(),
        was_read_only,
    )?;
    let mut permissions = fs::metadata(target)
        .map_err(|e| io(target, e))?
        .permissions();
    permissions.set_readonly(was_read_only);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        permissions.set_mode(original_permissions.mode());
    }
    fs::set_permissions(target, permissions).map_err(|e| io(target, e))?;
    Ok(())
}

#[cfg(test)]
fn target_stage(target: &Path) -> Result<PathBuf, OptimizerError> {
    let parent = target
        .parent()
        .ok_or_else(|| OptimizerError::Unsafe("ruta objetivo sin padre".into()))?;
    let name = target
        .file_name()
        .ok_or_else(|| OptimizerError::Unsafe("ruta objetivo sin nombre".into()))?
        .to_string_lossy();
    Ok(parent.join(format!(".{name}.cervus-stage")))
}

#[cfg(test)]
fn persist_record(
    dir: &Path,
    phase: &str,
    target: &Path,
    original: &[u8],
    applied: &[u8],
    readonly: bool,
) -> Result<(), OptimizerError> {
    let path = dir.join(JOURNAL_NAME);
    let tmp = dir.join(JOURNAL_TMP_NAME);
    let record = format!(
        "{phase}\n{}\n{}\n{}\n{}\n",
        target.to_string_lossy(),
        digest(original),
        digest(applied),
        u8::from(readonly)
    );
    if tmp.exists() {
        regular_non_link(&tmp)?;
        if fs::read(&tmp).map_err(|e| io(&tmp, e))? != record.as_bytes() {
            return Err(OptimizerError::Recovery(
                "journal temporal parcial o incompatible".into(),
            ));
        }
        return atomic_replace(&tmp, &path);
    }
    write_new(&tmp, record.as_bytes())?;
    atomic_replace(&tmp, &path)
}

#[cfg(test)]
fn resume_apply(
    target: &Path,
    dir: &Path,
    profile: ScalabilityProfile,
) -> Result<(), OptimizerError> {
    let (phase, recorded, before, applied, readonly) = read_journal(dir)?;
    if recorded != target {
        return Err(OptimizerError::Recovery("ruta distinta al journal".into()));
    }
    regular_non_link(target)?;
    let backup_path = dir.join(BACKUP_NAME);
    let current = fs::read(target).map_err(|e| io(target, e))?;
    reject_existing_link(&backup_path)?;
    let backup = match fs::read(&backup_path) {
        Ok(bytes) => bytes,
        Err(error)
            if error.kind() == std::io::ErrorKind::NotFound && digest(&current) == before =>
        {
            write_new(&backup_path, &current)?;
            fs::set_permissions(
                &backup_path,
                fs::metadata(target)
                    .map_err(|e| io(target, e))?
                    .permissions(),
            )
            .map_err(|e| io(&backup_path, e))?;
            current.clone()
        }
        Err(error) => return Err(io(&backup_path, error)),
    };
    if digest(&backup) != before {
        return Err(OptimizerError::Recovery("backup hash mismatch".into()));
    }
    if digest(&current) == applied {
        return finish_apply_permissions(target, dir, readonly);
    }
    if digest(&current) != before || phase != "APPLY_PREPARED" {
        return Err(OptimizerError::Recovery(
            "estado no reanudable o modificación externa".into(),
        ));
    }
    let stage = target_stage(target)?;
    reject_existing_link(&stage)?;
    let bytes = match fs::read(&stage) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            let original = std::str::from_utf8(&backup)
                .map_err(|_| OptimizerError::Recovery("backup no UTF-8".into()))?;
            let merged =
                merge_scalability_ini(original, profile).map_err(OptimizerError::Unsafe)?;
            if digest(merged.as_bytes()) != applied {
                return Err(OptimizerError::Recovery(
                    "stage ausente y perfil no reconstruible".into(),
                ));
            }
            write_new(&stage, merged.as_bytes())?;
            let stage_permissions = fs::metadata(&backup_path)
                .map_err(|e| io(&backup_path, e))?
                .permissions();
            #[cfg(windows)]
            let stage_permissions = {
                let mut permissions = stage_permissions;
                clear_windows_readonly(&mut permissions);
                permissions
            };
            fs::set_permissions(&stage, stage_permissions).map_err(|e| io(&stage, e))?;
            merged.into_bytes()
        }
        Err(error) => return Err(io(&stage, error)),
    };
    if digest(&bytes) != applied {
        return Err(OptimizerError::Recovery("stage hash mismatch".into()));
    }
    if digest(&fs::read(target).map_err(|e| io(target, e))?) != before {
        return Err(OptimizerError::Recovery("cambio externo".into()));
    }
    replace_test_target(&stage, target, readonly)?;
    persist_record(dir, "APPLY_RENAMED", target, &backup, &bytes, readonly)?;
    finish_apply_permissions(target, dir, readonly)
}

#[cfg(test)]
fn finish_apply_permissions(
    target: &Path,
    dir: &Path,
    readonly: bool,
) -> Result<(), OptimizerError> {
    #[cfg(not(unix))]
    let _ = dir;
    let mut permissions = fs::metadata(target)
        .map_err(|e| io(target, e))?
        .permissions();
    permissions.set_readonly(readonly);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let backup = dir.join(BACKUP_NAME);
        permissions.set_mode(
            fs::metadata(&backup)
                .map_err(|e| io(&backup, e))?
                .permissions()
                .mode(),
        );
    }
    fs::set_permissions(target, permissions).map_err(|e| io(target, e))
}

#[cfg(test)]
pub fn apply(
    target: &Path,
    journal_dir: &Path,
    profile: ScalabilityProfile,
    game_is_running: bool,
    preserve_read_only: bool,
) -> Result<(), OptimizerError> {
    apply_profile(
        target,
        journal_dir,
        profile,
        game_is_running,
        preserve_read_only,
    )
}

/// Applies a profile and, only when opted in, marks the resulting INI read-only.
/// The journal backup retains original permissions, so restore removes this
/// optimizer-applied attribute and restores the original permission set.
#[cfg(test)]
pub fn apply_with_read_only(
    target: &Path,
    journal_dir: &Path,
    profile: ScalabilityProfile,
    game_is_running: bool,
    allow_read_only_source: bool,
    set_read_only_after_apply: bool,
) -> Result<(), OptimizerError> {
    apply(
        target,
        journal_dir,
        profile,
        game_is_running,
        allow_read_only_source,
    )?;
    if set_read_only_after_apply {
        regular_non_link(target)?;
        let mut permissions = fs::metadata(target)
            .map_err(|e| io(target, e))?
            .permissions();
        permissions.set_readonly(true);
        fs::set_permissions(target, permissions).map_err(|e| io(target, e))?;
    }
    Ok(())
}

#[cfg(test)]
fn atomic_replace(source: &Path, destination: &Path) -> Result<(), OptimizerError> {
    regular_non_link(source)?;
    reject_existing_link(destination)?;
    let destination_exists = destination.exists();
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let source_meta = fs::metadata(source).map_err(|e| io(source, e))?;
        if destination_exists {
            let destination_meta = fs::metadata(destination).map_err(|e| io(destination, e))?;
            if source_meta.uid() != destination_meta.uid()
                || source_meta.gid() != destination_meta.gid()
            {
                return Err(OptimizerError::Unsafe(
                    "no se puede preservar propietario/grupo de forma segura".into(),
                ));
            }
        }
    }
    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStrExt;
        use windows_sys::Win32::Storage::FileSystem::{
            MoveFileExW, ReplaceFileW, MOVEFILE_WRITE_THROUGH,
        };
        let src: Vec<u16> = source.as_os_str().encode_wide().chain(Some(0)).collect();
        let dst: Vec<u16> = destination
            .as_os_str()
            .encode_wide()
            .chain(Some(0))
            .collect();
        let result = unsafe {
            if destination_exists {
                ReplaceFileW(
                    dst.as_ptr(),
                    src.as_ptr(),
                    std::ptr::null(),
                    0,
                    std::ptr::null(),
                    std::ptr::null(),
                )
            } else {
                MoveFileExW(src.as_ptr(), dst.as_ptr(), MOVEFILE_WRITE_THROUGH)
            }
        };
        if result == 0 {
            return Err(io(destination, std::io::Error::last_os_error()));
        }
        Ok(())
    }
    #[cfg(not(windows))]
    {
        replace_non_windows(source, destination, cfg!(test))
    }
}

#[cfg(test)]
fn replace_non_windows(
    source: &Path,
    destination: &Path,
    test_mode: bool,
) -> Result<(), OptimizerError> {
    if !test_mode {
        return Err(OptimizerError::Unsafe(
            "reemplazo de producción deshabilitado fuera de Windows: rename no preserva ACL extendidas".into(),
        ));
    }
    fs::rename(source, destination).map_err(|e| io(destination, e))
}

#[cfg(test)]
fn write_new(path: &Path, bytes: &[u8]) -> Result<(), OptimizerError> {
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut f = options.open(path).map_err(|e| io(path, e))?;
    f.write_all(bytes)
        .and_then(|()| f.sync_all())
        .map_err(|e| io(path, e))
}

/// Restores only when the current bytes still match the hash recorded as applied.
#[cfg(test)]
fn restore(target: &Path, journal_dir: &Path) -> Result<(), OptimizerError> {
    let (phase, recorded_target, before, applied, readonly) = read_journal(journal_dir)?;
    if recorded_target != target {
        return Err(OptimizerError::Unsafe(
            "la ruta no coincide con el journal".into(),
        ));
    }
    regular_non_link(target)?;
    let current = fs::read(target).map_err(|e| io(target, e))?;
    if digest(&current) != applied && !(phase == "RESTORE_PREPARED" && digest(&current) == before) {
        return Err(OptimizerError::Unsafe(
            "el archivo fue alterado; no se restaura".into(),
        ));
    }
    let original_path = journal_dir.join(BACKUP_NAME);
    regular_non_link(&original_path)?;
    let original = fs::read(&original_path).map_err(|e| io(&original_path, e))?;
    if digest(&original) != before {
        return Err(OptimizerError::Recovery(
            "hash del respaldo no coincide".into(),
        ));
    }
    if digest(&current) == applied {
        persist_record(
            journal_dir,
            "RESTORE_PREPARED",
            target,
            &original,
            &current,
            readonly,
        )?;
    }
    let temp = target_stage(target)?;
    reject_existing_link(&temp)?;
    if !temp.exists() {
        write_new(&temp, &original)?;
    }
    if digest(&fs::read(&temp).map_err(|e| io(&temp, e))?) != before {
        return Err(OptimizerError::Recovery(
            "restore stage hash mismatch".into(),
        ));
    }
    regular_non_link(target)?;
    let revalidated = digest(&fs::read(target).map_err(|e| io(target, e))?);
    if revalidated != applied && !(phase == "RESTORE_PREPARED" && revalidated == before) {
        return Err(OptimizerError::Recovery("cambio externo".into()));
    }
    if revalidated == applied {
        replace_test_target(&temp, target, true)?;
    }
    let mut permissions = fs::metadata(&original_path)
        .map_err(|e| io(&original_path, e))?
        .permissions();
    #[cfg(windows)]
    clear_windows_readonly(&mut permissions);
    fs::set_permissions(target, permissions.clone()).map_err(|e| io(target, e))?;
    permissions.set_readonly(
        fs::metadata(&original_path)
            .map_err(|e| io(&original_path, e))?
            .permissions()
            .readonly(),
    );
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        permissions.set_mode(
            fs::metadata(&original_path)
                .map_err(|e| io(&original_path, e))?
                .permissions()
                .mode(),
        );
    }
    fs::set_permissions(target, permissions).map_err(|e| io(target, e))?;
    if digest(&fs::read(target).map_err(|e| io(target, e))?) != before {
        return Err(OptimizerError::Recovery("restore no confirmado".into()));
    }
    if temp.exists() {
        fs::remove_file(&temp).map_err(|e| io(&temp, e))?;
    }
    fs::remove_file(journal_dir.join(JOURNAL_NAME))
        .map_err(|e| io(&journal_dir.join(JOURNAL_NAME), e))?;
    remove_test_backup(&original_path)?;
    Ok(())
}

// This transaction backend exists only in unit tests. Windows ReplaceFileW
// requires a writable destination. Clear the blocking attribute only for an
// already authorized read-only transaction and restore it if replacement fails.
#[cfg(test)]
fn replace_test_target(
    stage: &Path,
    target: &Path,
    allow_read_only: bool,
) -> Result<(), OptimizerError> {
    regular_non_link(target)?;
    let previous = fs::metadata(target)
        .map_err(|e| io(target, e))?
        .permissions();
    if previous.readonly() && !allow_read_only {
        return Err(OptimizerError::Unsafe(
            "archivo de solo lectura requiere opt-in".into(),
        ));
    }
    #[cfg(windows)]
    if previous.readonly() {
        return restore_replace_transaction(
            previous.clone(),
            || {
                let mut writable = previous;
                clear_windows_readonly(&mut writable);
                fs::set_permissions(target, writable).map_err(|e| io(target, e))
            },
            |old| fs::set_permissions(target, old).map_err(|e| io(target, e)),
            || atomic_replace(stage, target),
        );
    }
    atomic_replace(stage, target)
}

#[cfg(test)]
fn remove_test_backup(path: &Path) -> Result<(), OptimizerError> {
    regular_non_link(path)?;
    #[cfg(windows)]
    {
        let previous = fs::metadata(path).map_err(|e| io(path, e))?.permissions();
        if previous.readonly() {
            // The backup's original permission state has already been
            // restored to the target and its digest verified.
            return restore_replace_transaction(
                previous.clone(),
                || {
                    let mut writable = previous;
                    clear_windows_readonly(&mut writable);
                    fs::set_permissions(path, writable).map_err(|e| io(path, e))
                },
                |old| fs::set_permissions(path, old).map_err(|e| io(path, e)),
                || fs::remove_file(path).map_err(|e| io(path, e)),
            );
        }
    }
    fs::remove_file(path).map_err(|e| io(path, e))
}

#[cfg(test)]
fn restore_replace_transaction<A>(
    previous_attributes: A,
    clear_blocking_attribute: impl FnOnce() -> Result<(), OptimizerError>,
    restore_attributes: impl FnOnce(A) -> Result<(), OptimizerError>,
    replace: impl FnOnce() -> Result<(), OptimizerError>,
) -> Result<(), OptimizerError> {
    clear_blocking_attribute()?;
    if let Err(replace_error) = replace() {
        if let Err(restore_error) = restore_attributes(previous_attributes) {
            return Err(OptimizerError::Recovery(format!("reemplazo fallido ({replace_error}); no se pudo restaurar atributo temporal ({restore_error})")));
        }
        return Err(replace_error);
    }
    Ok(())
}

#[cfg(test)]
pub fn restore_profile(
    target: &Path,
    journal_dir: &Path,
    game_is_running: bool,
) -> Result<(), OptimizerError> {
    if game_is_running {
        return Err(OptimizerError::Unsafe("el juego está activo".into()));
    }
    restore(target, journal_dir)
}

/// Leaves the journal and backup in place for explicit inspection/retry.
#[cfg(test)]
pub fn check_recovery_state(target: &Path, journal_dir: &Path) -> Result<(), OptimizerError> {
    let (_, recorded_target, before, applied, _) = read_journal(journal_dir)?;
    if recorded_target != target {
        return Err(OptimizerError::Unsafe(
            "la ruta no coincide con el journal".into(),
        ));
    }
    regular_non_link(target)?;
    let current = fs::read(target).map_err(|e| io(target, e))?;
    let backup_path = journal_dir.join(BACKUP_NAME);
    regular_non_link(&backup_path)?;
    let original = fs::read(&backup_path).map_err(|e| io(&backup_path, e))?;
    if digest(&original) != before {
        return Err(OptimizerError::Recovery(
            "hash del respaldo no coincide".into(),
        ));
    }
    if digest(&current) == applied {
        return Ok(());
    }
    if digest(&current) == before {
        return Ok(());
    }
    Err(OptimizerError::Recovery(
        "el archivo no coincide con el estado anterior ni el aplicado".into(),
    ))
}

#[cfg(test)]
fn read_journal(dir: &Path) -> Result<(String, PathBuf, String, String, bool), OptimizerError> {
    let path = dir.join(JOURNAL_NAME);
    regular_non_link(&path)?;
    let text = fs::read_to_string(&path).map_err(|e| io(&path, e))?;
    let mut lines = text.lines();
    let phase = lines
        .next()
        .ok_or_else(|| OptimizerError::Recovery("journal incompleto".into()))?;
    let target = lines
        .next()
        .ok_or_else(|| OptimizerError::Recovery("journal incompleto".into()))?;
    let before = lines
        .next()
        .ok_or_else(|| OptimizerError::Recovery("journal incompleto".into()))?;
    let applied = lines
        .next()
        .ok_or_else(|| OptimizerError::Recovery("journal incompleto".into()))?;
    let readonly = lines
        .next()
        .ok_or_else(|| OptimizerError::Recovery("journal incompleto".into()))?;
    if lines.next().is_some() || !["0", "1"].contains(&readonly) {
        return Err(OptimizerError::Recovery("journal malformado".into()));
    }
    Ok((
        phase.to_owned(),
        PathBuf::from(target),
        before.to_owned(),
        applied.to_owned(),
        readonly == "1",
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture() -> tempfile::TempDir {
        tempfile::tempdir().expect("tempdir")
    }

    #[test]
    fn high_fps_profile_never_exceeds_balanced_quality_levels() {
        let balanced = owned_values(ScalabilityProfile::BALANCED);
        let high_fps = owned_values(ScalabilityProfile::HIGH);
        assert!(high_fps
            .iter()
            .zip(balanced)
            .all(|(fps, balanced)| *fps <= balanced));
        assert!(high_fps.iter().any(|value| *value < 1));
    }

    #[test]
    fn merge_preserves_unowned_lines_and_limits_values() {
        let input =
            "; keep\n[ScalabilityGroups]\nsg.ViewDistanceQuality=3\nOther=ok\n\n[Other]\nx=y\n";
        let result = merge_scalability_ini(input, ScalabilityProfile::LOW).unwrap();
        assert_eq!(
            result,
            "; keep\n[ScalabilityGroups]\nsg.ViewDistanceQuality=0\nOther=ok\nsg.ResolutionQuality=70\nsg.AntiAliasingQuality=0\nsg.PostProcessQuality=0\nsg.ShadowQuality=0\nsg.TextureQuality=0\nsg.EffectsQuality=0\n\n[Other]\nx=y\n"
        );
        assert!(merge_scalability_ini(
            input,
            ScalabilityProfile {
                resolution_quality: 70,
                view_distance_quality: 4,
                shadow_quality: 0,
                anti_aliasing_quality: 0,
                post_process_quality: 0,
                texture_quality: 0,
                effects_quality: 0,
            }
        )
        .is_err());
    }

    #[test]
    fn merge_adds_missing_keys_on_separate_lines_without_final_newline() {
        let merged = merge_scalability_ini("[ScalabilityGroups]", ScalabilityProfile::LOW).unwrap();
        assert_eq!(
            merged,
            format!(
                "[ScalabilityGroups]\n{}",
                owned_lines(ScalabilityProfile::LOW)
            )
        );
        let merged =
            merge_scalability_ini("[ScalabilityGroups]\nOther=value", ScalabilityProfile::LOW)
                .unwrap();
        assert_eq!(
            merged,
            format!(
                "[ScalabilityGroups]\nOther=value\n{}",
                owned_lines(ScalabilityProfile::LOW)
            )
        );
        assert_eq!(
            merge_scalability_ini("plain=value", ScalabilityProfile::LOW).unwrap(),
            format!(
                "plain=value\n[ScalabilityGroups]\n{}",
                owned_lines(ScalabilityProfile::LOW)
            )
        );
    }

    #[test]
    fn merge_separates_missing_keys_before_final_header_without_newline() {
        let result = merge_scalability_ini(
            "[ScalabilityGroups]\nOther=x\n[Other]",
            ScalabilityProfile::LOW,
        )
        .unwrap();
        assert_eq!(
            result,
            format!(
                "[ScalabilityGroups]\nOther=x\n{}[Other]",
                owned_lines(ScalabilityProfile::LOW)
            )
        );
    }

    #[test]
    fn apply_backup_alteration_and_recovery_are_conservative() {
        let dir = fixture();
        let target = dir.path().join("Game.ini");
        let journal = dir.path().join("state");
        fs::write(&target, "[Other]\na=b\n").unwrap();
        let original = fs::read(&target).unwrap();
        apply_profile(
            &target,
            &journal,
            ScalabilityProfile::BALANCED,
            false,
            false,
        )
        .unwrap();
        assert!(journal.join(BACKUP_NAME).exists());
        assert_eq!(fs::read(journal.join(BACKUP_NAME)).unwrap(), original);
        check_recovery_state(&target, &journal).unwrap();
        fs::write(&target, "user edit").unwrap();
        assert!(check_recovery_state(&target, &journal).is_err());
        assert!(restore(&target, &journal).is_err());
        assert_eq!(fs::read(&target).unwrap(), b"user edit");
    }

    #[test]
    fn restore_applied_version() {
        let dir = fixture();
        let target = dir.path().join("Game.ini");
        let journal = dir.path().join("state");
        fs::write(&target, "[Other]\na=b\n").unwrap();
        let original = fs::read(&target).unwrap();
        apply_profile(&target, &journal, ScalabilityProfile::HIGH, false, false).unwrap();
        restore(&target, &journal).unwrap();
        assert_eq!(fs::read(&target).unwrap(), original);
        assert!(!journal.join(JOURNAL_NAME).exists());
    }

    #[test]
    fn opt_in_read_only_is_applied_and_restore_recovers_original_permissions() {
        let dir = fixture();
        let target = dir.path().join("GameUserSettings.ini");
        let journal = dir.path().join("state");
        fs::write(&target, "[ScalabilityGroups]\n").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&target, fs::Permissions::from_mode(0o640)).unwrap();
        }
        let original_permissions = fs::metadata(&target).unwrap().permissions();
        apply_with_read_only(
            &target,
            &journal,
            ScalabilityProfile::BALANCED,
            false,
            false,
            true,
        )
        .unwrap();
        assert!(fs::metadata(&target).unwrap().permissions().readonly());
        restore_profile(&target, &journal, false).unwrap();
        let restored = fs::metadata(&target).unwrap().permissions();
        assert_eq!(restored.readonly(), original_permissions.readonly());
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(restored.mode(), original_permissions.mode());
        }
    }

    #[test]
    fn restore_refuses_modified_backup() {
        let dir = fixture();
        let target = dir.path().join("Game.ini");
        let journal = dir.path().join("state");
        fs::write(&target, "[Other]\na=b\n").unwrap();
        apply_profile(&target, &journal, ScalabilityProfile::HIGH, false, false).unwrap();
        fs::write(journal.join(BACKUP_NAME), b"tampered").unwrap();
        let applied = fs::read(&target).unwrap();
        assert!(matches!(
            restore(&target, &journal),
            Err(OptimizerError::Recovery(_))
        ));
        assert_eq!(fs::read(&target).unwrap(), applied);
    }

    #[test]
    fn active_game_blocks_and_pending_journal_blocks_second_apply() {
        let dir = fixture();
        let target = dir.path().join("Game.ini");
        let journal = dir.path().join("state");
        fs::write(&target, "[Other]\na=b\n").unwrap();
        assert!(apply(&target, &journal, ScalabilityProfile::LOW, true, false).is_err());
        apply(&target, &journal, ScalabilityProfile::LOW, false, false).unwrap();
        assert!(apply(&target, &journal, ScalabilityProfile::HIGH, false, false).is_err());
        assert!(restore_profile(&target, &journal, true).is_err());
    }

    #[test]
    fn interrupted_stage_and_external_edit_are_not_overwritten() {
        let dir = fixture();
        let target = dir.path().join("Game.ini");
        let journal = dir.path().join("state");
        fs::create_dir_all(&journal).unwrap();
        fs::write(target_stage(&target).unwrap(), b"interrupted").unwrap();
        fs::write(&target, "before").unwrap();
        assert!(apply(&target, &journal, ScalabilityProfile::LOW, false, false).is_err());
        fs::remove_file(target_stage(&target).unwrap()).unwrap();
        assert!(apply(&target, &journal, ScalabilityProfile::LOW, false, false).is_ok());
        fs::write(&target, "external edit").unwrap();
        assert!(restore_profile(&target, &journal, false).is_err());
        assert_eq!(fs::read(&target).unwrap(), b"external edit");
    }

    #[test]
    fn read_only_requires_opt_in_and_is_restored() {
        let dir = fixture();
        let target = dir.path().join("Game.ini");
        let journal = dir.path().join("state");
        fs::write(&target, "[Other]\n").unwrap();
        let mut permissions = fs::metadata(&target).unwrap().permissions();
        permissions.set_readonly(true);
        fs::set_permissions(&target, permissions).unwrap();
        assert!(apply(&target, &journal, ScalabilityProfile::LOW, false, false).is_err());
        assert_eq!(fs::read(&target).unwrap(), b"[Other]\n");
        assert!(fs::metadata(&target).unwrap().permissions().readonly());
        assert!(!journal.join(JOURNAL_NAME).exists());
        apply(&target, &journal, ScalabilityProfile::LOW, false, true).unwrap();
        assert_ne!(fs::read(&target).unwrap(), b"[Other]\n");
        assert!(fs::metadata(&target).unwrap().permissions().readonly());
        assert!(apply(&target, &journal, ScalabilityProfile::LOW, false, false).is_err());
        restore_profile(&target, &journal, false).unwrap();
        assert_eq!(fs::read(&target).unwrap(), b"[Other]\n");
        assert!(fs::metadata(&target).unwrap().permissions().readonly());
        assert!(!journal.join(JOURNAL_NAME).exists());
        assert!(!journal.join(BACKUP_NAME).exists());
    }

    #[cfg(unix)]
    #[test]
    fn apply_and_restore_preserve_unix_mode_bits() {
        use std::os::unix::fs::PermissionsExt;
        let dir = fixture();
        let target = dir.path().join("Game.ini");
        let journal = dir.path().join("state");
        fs::write(&target, "[Other]\n").unwrap();
        fs::set_permissions(&target, fs::Permissions::from_mode(0o600)).unwrap();
        apply(&target, &journal, ScalabilityProfile::LOW, false, false).unwrap();
        assert_eq!(
            fs::metadata(&target).unwrap().permissions().mode() & 0o777,
            0o600
        );
        restore_profile(&target, &journal, false).unwrap();
        assert_eq!(
            fs::metadata(&target).unwrap().permissions().mode() & 0o777,
            0o600
        );
    }

    #[test]
    fn retry_resumes_prepared_apply_and_post_rename_apply() {
        for already_renamed in [false, true] {
            let dir = fixture();
            let target = dir.path().join("Game.ini");
            let journal = dir.path().join("state");
            fs::write(&target, b"original").unwrap();
            fs::create_dir_all(&journal).unwrap();
            let merged = merge_scalability_ini("original", ScalabilityProfile::BALANCED).unwrap();
            write_new(&journal.join(BACKUP_NAME), b"original").unwrap();
            write_new(&target_stage(&target).unwrap(), merged.as_bytes()).unwrap();
            persist_record(
                &journal,
                "APPLY_PREPARED",
                &target,
                b"original",
                merged.as_bytes(),
                false,
            )
            .unwrap();
            if already_renamed {
                atomic_replace(&target_stage(&target).unwrap(), &target).unwrap();
            }
            assert!(apply(
                &target,
                &journal,
                ScalabilityProfile::BALANCED,
                false,
                false
            )
            .is_ok());
            assert_eq!(fs::read(&target).unwrap(), merged.as_bytes());
            assert!(apply(
                &target,
                &journal,
                ScalabilityProfile::BALANCED,
                false,
                false
            )
            .is_ok());
        }
    }

    #[test]
    fn restore_retries_after_target_rename_and_never_reverts_external_edit() {
        let dir = fixture();
        let target = dir.path().join("Game.ini");
        let journal = dir.path().join("state");
        fs::write(&target, b"original").unwrap();
        apply(&target, &journal, ScalabilityProfile::HIGH, false, false).unwrap();
        let applied = fs::read(&target).unwrap();
        persist_record(
            &journal,
            "RESTORE_PREPARED",
            &target,
            b"original",
            &applied,
            false,
        )
        .unwrap();
        write_new(&target_stage(&target).unwrap(), b"original").unwrap();
        atomic_replace(&target_stage(&target).unwrap(), &target).unwrap();
        restore_profile(&target, &journal, false).unwrap();
        assert_eq!(fs::read(&target).unwrap(), b"original");

        apply(&target, &journal, ScalabilityProfile::LOW, false, false).unwrap();
        fs::write(&target, b"external").unwrap();
        assert!(restore_profile(&target, &journal, false).is_err());
        assert_eq!(fs::read(&target).unwrap(), b"external");
    }

    #[test]
    fn profiles_cover_exact_owned_keys_and_ranges() {
        for (profile, resolution, qualities) in [
            (ScalabilityProfile::LOW, 70, [0, 0, 0, 0, 0, 0]),
            (ScalabilityProfile::BALANCED, 85, [1, 2, 1, 1, 2, 1]),
            (ScalabilityProfile::HIGH, 70, [0, 1, 0, 0, 1, 0]),
        ] {
            profile.validate().unwrap();
            let merged = merge_scalability_ini("[ScalabilityGroups]\n", profile).unwrap();
            for key in OWNED_KEYS {
                assert!(merged.contains(&format!("{key}=")));
            }
            assert!(merged.contains(&format!("sg.ResolutionQuality={resolution}")));
            for (key, quality) in OWNED_KEYS[1..].iter().zip(qualities) {
                assert!(merged.contains(&format!("{key}={quality}")));
            }
        }
    }

    #[test]
    fn journal_before_auxiliaries_recovers_and_rejects_incompatible_profile_first() {
        let dir = fixture();
        let target = dir.path().join("Game.ini");
        let state = dir.path().join("state");
        fs::write(&target, b"[Other]\nx=y\n").unwrap();
        fs::create_dir_all(&state).unwrap();
        let original = fs::read(&target).unwrap();
        let merged = merge_scalability_ini(
            std::str::from_utf8(&original).unwrap(),
            ScalabilityProfile::BALANCED,
        )
        .unwrap();
        persist_record(
            &state,
            "APPLY_PREPARED",
            &target,
            &original,
            merged.as_bytes(),
            false,
        )
        .unwrap();
        assert!(apply(&target, &state, ScalabilityProfile::HIGH, false, false).is_err());
        assert_eq!(fs::read(&target).unwrap(), original);
        assert!(!state.join(BACKUP_NAME).exists());
        assert!(apply(&target, &state, ScalabilityProfile::BALANCED, false, false).is_ok());
        assert_eq!(fs::read(&target).unwrap(), merged.as_bytes());
    }

    #[test]
    fn complete_journal_temp_is_promoted_on_retry() {
        let dir = fixture();
        let target = dir.path().join("Game.ini");
        let state = dir.path().join("state");
        fs::create_dir_all(&state).unwrap();
        let before = b"before";
        let after = b"after";
        let contents = format!(
            "APPLY_PREPARED\n{}\n{}\n{}\n0\n",
            target.display(),
            digest(before),
            digest(after)
        );
        write_new(&state.join(JOURNAL_TMP_NAME), contents.as_bytes()).unwrap();
        persist_record(&state, "APPLY_PREPARED", &target, before, after, false).unwrap();
        assert_eq!(
            fs::read(state.join(JOURNAL_NAME)).unwrap(),
            contents.as_bytes()
        );
        assert!(!state.join(JOURNAL_TMP_NAME).exists());
    }

    #[test]
    fn non_windows_production_stub_fails_closed_without_replacing() {
        let dir = fixture();
        let staged = dir.path().join("staged");
        let target = dir.path().join("target");
        fs::write(&staged, b"new").unwrap();
        fs::write(&target, b"original").unwrap();
        assert!(replace_non_windows(&staged, &target, false).is_err());
        assert_eq!(fs::read(&target).unwrap(), b"original");
        assert_eq!(fs::read(&staged).unwrap(), b"new");
    }

    #[test]
    fn restore_readonly_transition_is_reversible_and_keeps_journal_on_replace_failure() {
        use std::cell::Cell;
        let dir = fixture();
        let journal = dir.path().join(JOURNAL_NAME);
        fs::write(&journal, b"RESTORE_PREPARED\n").unwrap();
        let readonly = Cell::new(true);
        let replace_called = Cell::new(false);
        let result = restore_replace_transaction(
            true,
            || {
                readonly.set(false);
                Ok(())
            },
            |old| {
                readonly.set(old);
                Ok(())
            },
            || {
                replace_called.set(true);
                Err(OptimizerError::Unsafe(
                    "simulated ReplaceFileW failure".into(),
                ))
            },
        );
        assert!(result.is_err());
        assert!(replace_called.get());
        assert!(readonly.get());
        assert!(journal.exists());

        let replace_called = Cell::new(false);
        let result = restore_replace_transaction(
            true,
            || Err(OptimizerError::Unsafe("simulated attribute failure".into())),
            |_| Ok(()),
            || {
                replace_called.set(true);
                Ok(())
            },
        );
        assert!(result.is_err());
        assert!(!replace_called.get());
        assert!(journal.exists());
    }

    #[cfg(unix)]
    #[test]
    fn write_new_uses_private_mode_under_any_umask() {
        use std::os::unix::fs::PermissionsExt;
        let dir = fixture();
        let path = dir.path().join("private-temp");
        write_new(&path, b"secret").unwrap();
        assert_eq!(
            fs::metadata(path).unwrap().permissions().mode() & 0o777,
            0o600
        );
    }

    #[cfg(unix)]
    #[test]
    fn stage_symlink_is_rejected_without_touching_link_target() {
        use std::os::unix::fs::symlink;
        let dir = fixture();
        let target = dir.path().join("Game.ini");
        let state = dir.path().join("state");
        let linked = dir.path().join("victim");
        fs::write(&target, b"ini").unwrap();
        fs::write(&linked, b"untouched").unwrap();
        symlink(&linked, target_stage(&target).unwrap()).unwrap();
        assert!(apply(&target, &state, ScalabilityProfile::LOW, false, false).is_err());
        assert_eq!(fs::read(linked).unwrap(), b"untouched");
    }

    #[cfg(unix)]
    #[test]
    fn hardlinked_target_and_backup_are_rejected() {
        let dir = fixture();
        let target = dir.path().join("Game.ini");
        let state = dir.path().join("state");
        let alias = dir.path().join("alias");
        fs::write(&target, b"original").unwrap();
        fs::hard_link(&target, &alias).unwrap();
        assert!(apply(&target, &state, ScalabilityProfile::LOW, false, false).is_err());
        assert_eq!(fs::read(&alias).unwrap(), b"original");
        fs::remove_file(&alias).unwrap();
        apply(&target, &state, ScalabilityProfile::LOW, false, false).unwrap();
        let backup = state.join(BACKUP_NAME);
        fs::hard_link(&backup, &alias).unwrap();
        let applied = fs::read(&target).unwrap();
        assert!(restore_profile(&target, &state, false).is_err());
        assert!(check_recovery_state(&target, &state).is_err());
        assert_eq!(fs::read(&target).unwrap(), applied);
    }
}
