use std::collections::VecDeque;

const MAX_LINES: usize = 500;
#[cfg(windows)]
const READ_BYTES_PER_FILE: u64 = 512 * 1024;

fn level_visible(line: &str, filter: i32) -> bool {
    let Some((_, record)) = line.split_once(" [") else {
        return false;
    };
    let Some((level, _)) = record.split_once("] ") else {
        return false;
    };
    let level = if level == "ERROR" {
        0
    } else if level == "WARN" {
        1
    } else if level == "INFO" {
        2
    } else if level == "DEBUG" {
        3
    } else if level == "TRACE" {
        4
    } else {
        return false;
    };
    level <= filter.clamp(0, 4)
}

#[cfg(windows)]
pub(super) fn read_logs(filter: i32) -> std::io::Result<String> {
    use std::io::{Read, Seek, SeekFrom};

    let directory = super::logs_directory()?;
    let mut files = Vec::new();
    match std::fs::read_dir(directory) {
        Ok(entries) => {
            for entry in entries {
                let entry = entry?;
                let name = entry.file_name();
                let Some(name) = name.to_str() else {
                    continue;
                };
                let metadata = std::fs::symlink_metadata(entry.path())?;
                if name.starts_with("cervus-session-")
                    && name.ends_with(".log")
                    && metadata.file_type().is_file()
                {
                    files.push((metadata.modified().ok(), entry.path()));
                }
            }
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(String::new()),
        Err(error) => return Err(error),
    }
    files.sort();
    let profile =
        directories::BaseDirs::new().map(|dirs| dirs.home_dir().to_string_lossy().into_owned());
    let secrets = super::environment_secrets();
    let mut lines = VecDeque::new();
    for (_, path) in files.into_iter().rev().take(20).rev() {
        let mut file = std::fs::File::open(path)?;
        let size = file.metadata()?.len();
        let start = size.saturating_sub(READ_BYTES_PER_FILE);
        file.seek(SeekFrom::Start(start))?;
        let mut bytes = Vec::new();
        file.take(READ_BYTES_PER_FILE).read_to_end(&mut bytes)?;
        if start > 0 {
            if let Some(newline) = bytes.iter().position(|byte| *byte == b'\n') {
                bytes.drain(..=newline);
            } else {
                bytes.clear();
            }
        }
        let text = String::from_utf8_lossy(&bytes);
        for line in text.lines().filter(|line| level_visible(line, filter)) {
            let line = super::redaction::redact(line, profile.as_deref(), &secrets);
            if lines.len() == MAX_LINES {
                lines.pop_front();
            }
            lines.push_back(line);
        }
    }
    Ok(lines.into_iter().collect::<Vec<_>>().join("\n"))
}

#[cfg(not(windows))]
pub(super) fn read_logs(_filter: i32) -> std::io::Result<String> {
    Ok(String::new())
}

pub(super) fn report(logs: &str, version: &str, stamp: &str, windows: &str) -> String {
    let mut lines = VecDeque::new();
    for line in logs.lines().filter(|line| level_visible(line, 1)) {
        if lines.len() == MAX_LINES {
            lines.pop_front();
        }
        lines.push_back(line);
    }
    format!(
        "Cervus {version}\nBuild {stamp}\nWindows {windows}\n{}",
        lines.into_iter().collect::<Vec<_>>().join("\n")
    )
}

#[cfg(test)]
mod tests {
    use super::{level_visible, report};

    #[test]
    fn report_contains_only_warning_and_error_context() {
        let logs = "1 [INFO] start\n2 [WARN] warning\n3 [ERROR] failure\n4 [DEBUG] detail";
        let report = report(logs, "1.0", "build-id", "test-os");
        assert!(report.contains("Cervus 1.0"));
        assert!(report.contains("[WARN] warning"));
        assert!(report.contains("[ERROR] failure"));
        assert!(!report.contains("[INFO]"));
        assert!(!report.contains("[DEBUG]"));
    }

    #[test]
    fn filter_respects_level_order() {
        assert!(level_visible("1 [WARN] example", 1));
        assert!(!level_visible("1 [INFO] example", 1));
        assert!(!level_visible("unstructured line", 4));
    }

    #[test]
    fn filter_uses_level_field_not_message_substrings() {
        assert!(!level_visible("1 [INFO] message mentions [ERROR]", 1));
        assert!(level_visible("1 [ERROR] message mentions [TRACE]", 0));
        assert!(!level_visible("1 [WARNING] not a supported level", 4));
    }

    #[test]
    fn tail_start_discards_partial_first_record() {
        let mut bytes = b"partial suffix\n2 [WARN] intact\n".to_vec();
        let newline = bytes.iter().position(|byte| *byte == b'\n').unwrap();
        bytes.drain(..=newline);
        assert_eq!(String::from_utf8(bytes).unwrap(), "2 [WARN] intact\n");
    }
}
