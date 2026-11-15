//! Conservative Unreal Engine scalability INI editing primitives.
//!
//! No paths are inferred: callers must supply the exact INI path and journal
//! directory. This module does not claim that the settings reduce memory use.
//! File-mutating entry points remain test-only until Windows replacement and
//! concurrent-writer/journal guarantees are implemented and validated.

use sha2::{Digest, Sha256};
use std::fs;
#[cfg(test)]
use std::fs::OpenOptions;
#[cfg(test)]
use std::io::Write;
use std::path::{Path, PathBuf};

const JOURNAL_NAME: &str = "unreal-optimizer.journal";
const BACKUP_NAME: &str = "unreal-optimizer.original";
#[cfg(test)]
const STAGE_NAME: &str = "unreal-optimizer.staged";

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ScalabilityProfile {
    pub view_distance_quality: u8,
    pub shadow_quality: u8,
}

impl ScalabilityProfile {
    pub const LOW: Self = Self {
        view_distance_quality: 0,
        shadow_quality: 0,
    };
    pub const BALANCED: Self = Self {
        view_distance_quality: 1,
        shadow_quality: 1,
    };
    pub const HIGH: Self = Self {
        view_distance_quality: 2,
        shadow_quality: 2,
    };

    fn validate(self) -> Result<Self, String> {
        if self.view_distance_quality <= 2 && self.shadow_quality <= 2 {
            Ok(self)
        } else {
            Err("calidad fuera del rango permitido 0..=2".into())
        }
    }
}

/// Updates only the two owned keys inside `[ScalabilityGroups]`; other lines
/// and sections are retained verbatim. If the section is absent, it is added.
pub fn merge_scalability_ini(input: &str, profile: ScalabilityProfile) -> Result<String, String> {
    let profile = profile.validate()?;
    let lines: Vec<String> = input.split_inclusive('\n').map(str::to_owned).collect();
    let mut in_section = false;
    let mut found = false;
    let mut view_done = false;
    let mut shadow_done = false;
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
                    &mut view_done,
                    &mut shadow_done,
                    line_ending(&line),
                );
                output.extend(trailing_blanks);
            }
            in_section = trimmed == "[ScalabilityGroups]";
            found |= in_section;
            output.push(line);
            continue;
        }
        if in_section {
            let key = trimmed.split_once('=').map(|(key, _)| key.trim());
            if key == Some("sg.ViewDistanceQuality") {
                if !view_done {
                    output.push(format!(
                        "sg.ViewDistanceQuality={}{}",
                        profile.view_distance_quality,
                        line_ending(&line)
                    ));
                    view_done = true;
                }
                continue;
            }
            if key == Some("sg.ShadowQuality") {
                if !shadow_done {
                    output.push(format!(
                        "sg.ShadowQuality={}{}",
                        profile.shadow_quality,
                        line_ending(&line)
                    ));
                    shadow_done = true;
                }
                continue;
            }
        }
        output.push(line);
    }
    if in_section {
        ensure_line_boundary(&mut output);
        append_missing(&mut output, profile, &mut view_done, &mut shadow_done, "\n");
    }
    if !found {
        if !output.is_empty() && !output.last().is_some_and(|line| line.ends_with('\n')) {
            output.push("\n".into());
        }
        output.push(format!(
            "[ScalabilityGroups]\nsg.ViewDistanceQuality={}\nsg.ShadowQuality={}\n",
            profile.view_distance_quality, profile.shadow_quality
        ));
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
    view: &mut bool,
    shadow: &mut bool,
    ending: &str,
) {
    if !*view {
        out.push(format!(
            "sg.ViewDistanceQuality={}{}",
            p.view_distance_quality, ending
        ));
        *view = true;
    }
    if !*shadow {
        out.push(format!("sg.ShadowQuality={}{}", p.shadow_quality, ending));
        *shadow = true;
    }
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

fn io(path: &Path, source: std::io::Error) -> OptimizerError {
    OptimizerError::Io {
        path: path.to_path_buf(),
        source,
    }
}

fn regular_non_link(path: &Path) -> Result<(), OptimizerError> {
    let meta = fs::symlink_metadata(path).map_err(|e| io(path, e))?;
    if meta.file_type().is_symlink() || !meta.is_file() {
        return Err(OptimizerError::Unsafe(format!(
            "{} no es archivo regular sin enlace simbólico",
            path.display()
        )));
    }
    Ok(())
}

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
) -> Result<(), OptimizerError> {
    regular_non_link(target)?;
    fs::create_dir_all(journal_dir).map_err(|e| io(journal_dir, e))?;
    let journal = journal_dir.join(JOURNAL_NAME);
    if journal.exists() {
        return Err(OptimizerError::Unsafe(
            "existe una operación pendiente; ejecutar recover".into(),
        ));
    }
    let original = fs::read(target).map_err(|e| io(target, e))?;
    let text = std::str::from_utf8(&original)
        .map_err(|_| OptimizerError::Unsafe("INI no es UTF-8".into()))?;
    let merged = merge_scalability_ini(text, profile).map_err(OptimizerError::Unsafe)?;
    let backup = journal_dir.join(BACKUP_NAME);
    let stage = journal_dir.join(STAGE_NAME);
    write_new(&backup, &original)?;
    write_new(&stage, merged.as_bytes())?;
    let record = format!(
        "{}\n{}\n{}\n",
        target.to_string_lossy(),
        digest(&original),
        digest(merged.as_bytes())
    );
    write_new(&journal, record.as_bytes())?;
    regular_non_link(target)?;
    if digest(&fs::read(target).map_err(|e| io(target, e))?) != digest(&original) {
        return Err(OptimizerError::Unsafe(
            "el INI cambió durante la preparación".into(),
        ));
    }
    fs::rename(&stage, target).map_err(|e| io(target, e))?;
    Ok(())
}

#[cfg(test)]
fn write_new(path: &Path, bytes: &[u8]) -> Result<(), OptimizerError> {
    let mut f = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
        .map_err(|e| io(path, e))?;
    f.write_all(bytes)
        .and_then(|()| f.sync_all())
        .map_err(|e| io(path, e))
}

/// Restores only when the current bytes still match the hash recorded as applied.
#[cfg(test)]
fn restore(target: &Path, journal_dir: &Path) -> Result<(), OptimizerError> {
    let (recorded_target, before, applied) = read_journal(journal_dir)?;
    if recorded_target != target {
        return Err(OptimizerError::Unsafe(
            "la ruta no coincide con el journal".into(),
        ));
    }
    regular_non_link(target)?;
    let current = fs::read(target).map_err(|e| io(target, e))?;
    if digest(&current) != applied {
        return Err(OptimizerError::Unsafe(
            "el archivo fue alterado; no se restaura".into(),
        ));
    }
    let original_path = journal_dir.join(BACKUP_NAME);
    let original = fs::read(&original_path).map_err(|e| io(&original_path, e))?;
    if digest(&original) != before {
        return Err(OptimizerError::Recovery(
            "hash del respaldo no coincide".into(),
        ));
    }
    let temp = journal_dir.join(STAGE_NAME);
    write_new(&temp, &original)?;
    fs::rename(&temp, target).map_err(|e| io(target, e))?;
    Ok(())
}

/// Leaves the journal and backup in place for explicit inspection/retry.
pub fn check_recovery_state(target: &Path, journal_dir: &Path) -> Result<(), OptimizerError> {
    let (recorded_target, before, applied) = read_journal(journal_dir)?;
    if recorded_target != target {
        return Err(OptimizerError::Unsafe(
            "la ruta no coincide con el journal".into(),
        ));
    }
    regular_non_link(target)?;
    let current = fs::read(target).map_err(|e| io(target, e))?;
    let backup_path = journal_dir.join(BACKUP_NAME);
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

fn read_journal(dir: &Path) -> Result<(PathBuf, String, String), OptimizerError> {
    let path = dir.join(JOURNAL_NAME);
    let text = fs::read_to_string(&path).map_err(|e| io(&path, e))?;
    let mut lines = text.lines();
    let target = lines
        .next()
        .ok_or_else(|| OptimizerError::Recovery("journal incompleto".into()))?;
    let before = lines
        .next()
        .ok_or_else(|| OptimizerError::Recovery("journal incompleto".into()))?;
    let applied = lines
        .next()
        .ok_or_else(|| OptimizerError::Recovery("journal incompleto".into()))?;
    if lines.next().is_some() {
        return Err(OptimizerError::Recovery("journal malformado".into()));
    }
    Ok((PathBuf::from(target), before.to_owned(), applied.to_owned()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture() -> tempfile::TempDir {
        tempfile::tempdir().expect("tempdir")
    }

    #[test]
    fn merge_preserves_unowned_lines_and_limits_values() {
        let input =
            "; keep\n[ScalabilityGroups]\nsg.ViewDistanceQuality=3\nOther=ok\n\n[Other]\nx=y\n";
        let result = merge_scalability_ini(input, ScalabilityProfile::LOW).unwrap();
        assert_eq!(result, "; keep\n[ScalabilityGroups]\nsg.ViewDistanceQuality=0\nOther=ok\nsg.ShadowQuality=0\n\n[Other]\nx=y\n");
        assert!(merge_scalability_ini(
            input,
            ScalabilityProfile {
                view_distance_quality: 3,
                shadow_quality: 0
            }
        )
        .is_err());
    }

    #[test]
    fn merge_adds_missing_keys_on_separate_lines_without_final_newline() {
        let merged = merge_scalability_ini("[ScalabilityGroups]", ScalabilityProfile::LOW).unwrap();
        assert_eq!(
            merged,
            "[ScalabilityGroups]\nsg.ViewDistanceQuality=0\nsg.ShadowQuality=0\n"
        );
        let merged =
            merge_scalability_ini("[ScalabilityGroups]\nOther=value", ScalabilityProfile::LOW)
                .unwrap();
        assert_eq!(
            merged,
            "[ScalabilityGroups]\nOther=value\nsg.ViewDistanceQuality=0\nsg.ShadowQuality=0\n"
        );
        assert_eq!(
            merge_scalability_ini("plain=value", ScalabilityProfile::LOW).unwrap(),
            "plain=value\n[ScalabilityGroups]\nsg.ViewDistanceQuality=0\nsg.ShadowQuality=0\n"
        );
    }

    #[test]
    fn apply_backup_alteration_and_recovery_are_conservative() {
        let dir = fixture();
        let target = dir.path().join("Game.ini");
        let journal = dir.path().join("state");
        fs::write(&target, "[Other]\na=b\n").unwrap();
        let original = fs::read(&target).unwrap();
        apply_profile(&target, &journal, ScalabilityProfile::BALANCED).unwrap();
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
        apply_profile(&target, &journal, ScalabilityProfile::HIGH).unwrap();
        restore(&target, &journal).unwrap();
        assert_eq!(fs::read(&target).unwrap(), original);
        assert!(journal.join(JOURNAL_NAME).exists());
    }

    #[test]
    fn restore_refuses_modified_backup() {
        let dir = fixture();
        let target = dir.path().join("Game.ini");
        let journal = dir.path().join("state");
        fs::write(&target, "[Other]\na=b\n").unwrap();
        apply_profile(&target, &journal, ScalabilityProfile::HIGH).unwrap();
        fs::write(journal.join(BACKUP_NAME), b"tampered").unwrap();
        let applied = fs::read(&target).unwrap();
        assert!(matches!(
            restore(&target, &journal),
            Err(OptimizerError::Recovery(_))
        ));
        assert_eq!(fs::read(&target).unwrap(), applied);
    }
}
