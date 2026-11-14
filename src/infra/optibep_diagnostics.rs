//! Bounded, privacy-preserving diagnostics for BepInEx `LogOutput.log`.

use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};
use std::path::Path;

pub const MAX_LOG_BYTES: u64 = 256 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LogStatus {
    Missing,
    Error,
    Ok,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProbableCause {
    Variant,
    Antivirus,
    AntiCheat,
    IncompatibleUnity,
    Permissions,
    Unknown,
}

/// Deliberately contains no path, raw log text, or OS error details.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Diagnostics {
    pub status: LogStatus,
    pub probable_cause: ProbableCause,
}

/// Reads at most [`MAX_LOG_BYTES`] from the end of a log and returns only
/// coarse diagnostic classifications. Missing files and all read failures are
/// distinguished without exposing filesystem paths or error strings.
pub fn diagnose_log(path: &Path) -> Diagnostics {
    let mut file = match File::open(path) {
        Ok(file) => file,
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            return result(LogStatus::Missing, ProbableCause::Unknown);
        }
        Err(_) => return result(LogStatus::Error, ProbableCause::Unknown),
    };

    let length = match file.metadata() {
        Ok(metadata) => metadata.len(),
        Err(_) => return result(LogStatus::Error, ProbableCause::Unknown),
    };
    let start = length.saturating_sub(MAX_LOG_BYTES);
    if file.seek(SeekFrom::Start(start)).is_err() {
        return result(LogStatus::Error, ProbableCause::Unknown);
    }

    let mut bytes = Vec::with_capacity((length - start) as usize);
    if file.take(MAX_LOG_BYTES).read_to_end(&mut bytes).is_err() {
        return result(LogStatus::Error, ProbableCause::Unknown);
    }
    let text = String::from_utf8_lossy(&bytes);
    let cause = classify_cause(&text);
    let lower = text.to_ascii_lowercase();
    let error = cause != ProbableCause::Unknown
        || ["[error", "[fatal", "exception", "fatal error"]
            .iter()
            .any(|marker| lower.contains(marker));
    result(
        if error {
            LogStatus::Error
        } else {
            LogStatus::Ok
        },
        cause,
    )
}

fn result(status: LogStatus, probable_cause: ProbableCause) -> Diagnostics {
    Diagnostics {
        status,
        probable_cause,
    }
}

fn classify_cause(text: &str) -> ProbableCause {
    let lower = text.to_ascii_lowercase();
    let indicators: &[(&[&str], ProbableCause)] = &[
        (
            &[
                "wrong game version",
                "unsupported game version",
                "game variant",
            ],
            ProbableCause::Variant,
        ),
        (
            &[
                "antivirus",
                "quarantined",
                "blocked by defender",
                "access denied by security",
            ],
            ProbableCause::Antivirus,
        ),
        (
            &["anti-cheat", "anticheat", "easy anti-cheat", "eac blocked"],
            ProbableCause::AntiCheat,
        ),
        (
            &[
                "unsupported unity version",
                "unity version is not supported",
                "incompatible unity",
            ],
            ProbableCause::IncompatibleUnity,
        ),
        (
            &[
                "unauthorizedaccess",
                "permission denied",
                "access is denied",
                "insufficient permissions",
            ],
            ProbableCause::Permissions,
        ),
    ];
    indicators
        .iter()
        .find(|(needles, _)| needles.iter().any(|needle| lower.contains(needle)))
        .map_or(ProbableCause::Unknown, |(_, cause)| *cause)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn reports_errors_in_readable_log() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("LogOutput.log");
        fs::write(&path, "[Error : Loader] incompatible Unity version").unwrap();
        let result = diagnose_log(&path);
        assert_eq!(result.status, LogStatus::Error);
        assert_eq!(result.probable_cause, ProbableCause::IncompatibleUnity);
    }

    #[test]
    fn classifies_fictitious_log_indicators() {
        for (text, cause) in [
            ("FATAL: unsupported game version", ProbableCause::Variant),
            ("File quarantined by antivirus", ProbableCause::Antivirus),
            ("Easy Anti-Cheat blocked plugin", ProbableCause::AntiCheat),
            (
                "Incompatible Unity version",
                ProbableCause::IncompatibleUnity,
            ),
            ("UnauthorizedAccessException", ProbableCause::Permissions),
            ("BepInEx started successfully", ProbableCause::Unknown),
        ] {
            assert_eq!(classify_cause(text), cause);
        }
    }

    #[test]
    fn reports_missing_and_success_without_returning_log_content() {
        let dir = tempfile::tempdir().unwrap();
        let missing = diagnose_log(&dir.path().join("missing.log"));
        assert_eq!(missing.status, LogStatus::Missing);
        assert_eq!(missing.probable_cause, ProbableCause::Unknown);

        let path = dir.path().join("LogOutput.log");
        fs::write(&path, "Permission denied; private-token=do-not-return").unwrap();
        let found = diagnose_log(&path);
        assert_eq!(found.status, LogStatus::Error);
        assert_eq!(found.probable_cause, ProbableCause::Permissions);
        assert!(!format!("{found:?}").contains("private-token"));
    }

    #[test]
    fn reads_only_the_bounded_tail() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("LogOutput.log");
        let mut contents = vec![b'x'; MAX_LOG_BYTES as usize + 64];
        contents.extend_from_slice(b" unsupported game version");
        fs::write(&path, contents).unwrap();
        assert_eq!(diagnose_log(&path).probable_cause, ProbableCause::Variant);
    }
}
