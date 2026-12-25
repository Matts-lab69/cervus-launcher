use std::collections::VecDeque;

const MAX_LINES: usize = 500;
#[cfg(any(windows, target_os = "linux"))]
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

#[cfg(any(windows, target_os = "linux"))]
pub(super) fn read_logs(filter: i32) -> std::io::Result<String> {
    read_directory(&super::logs_directory()?, filter)
}

#[cfg(any(windows, target_os = "linux"))]
fn read_directory(directory: &std::path::Path, filter: i32) -> std::io::Result<String> {
    use std::io::{Read, Seek, SeekFrom};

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
                if super::retention::is_session_name(name) && metadata.file_type().is_file() {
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

#[cfg(not(any(windows, target_os = "linux")))]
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

    #[cfg(target_os = "linux")]
    #[test]
    fn session_persistence_reading_and_clearing_preserve_unrelated_files() {
        use std::io::Write;
        use std::os::unix::fs::symlink;
        use std::sync::{mpsc, Arc, Mutex};
        use tracing_subscriber::layer::SubscriberExt;

        let dir = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        let target = outside.path().join("important");
        std::fs::write(&target, "intacto").unwrap();
        let link = dir.path().join(format!(
            "cervus-session-{}-000000.log",
            uuid::Uuid::new_v4()
        ));
        symlink(&target, &link).unwrap();
        let unrelated = dir.path().join("cervus-session-not-a-session.log");
        std::fs::write(&unrelated, "intacto").unwrap();

        let request = Arc::new(Mutex::new(None));
        let output = super::super::session::SessionWriter::new(
            dir.path(),
            request.clone(),
            Arc::new(Mutex::new(Vec::new())),
        )
        .unwrap();
        let (writer, guard) = tracing_appender::non_blocking::NonBlockingBuilder::default()
            .lossy(false)
            .finish(output);
        let subscriber = tracing_subscriber::registry().with(
            tracing_subscriber::fmt::layer()
                .with_writer(writer.clone())
                .event_format(super::super::formatter::RedactingFormatter::new(
                    None,
                    vec!["secreto-prueba".to_owned()],
                )),
        );
        tracing::subscriber::with_default(subscriber, || {
            tracing::warn!("valor secreto-prueba");
            tracing::info!("información visible");
        });
        let marker = format!("cervus-clear-{}", uuid::Uuid::new_v4()).into_bytes();
        let (reply, ack) = mpsc::sync_channel(1);
        drop(writer);
        drop(guard);
        let logs = super::read_directory(dir.path(), 2).unwrap();
        assert!(logs.contains("[WARN]"));
        assert!(logs.contains("[INFO]"));
        assert!(!logs.contains("secreto-prueba"));
        assert!(!super::read_directory(dir.path(), 1)
            .unwrap()
            .contains("[INFO]"));

        let mut output = super::super::session::SessionWriter::new(
            dir.path(),
            request.clone(),
            Arc::new(Mutex::new(Vec::new())),
        )
        .unwrap();
        *request.lock().unwrap() = Some((marker.clone(), reply));
        output.write_all(&marker).unwrap();
        assert!(ack.recv().unwrap());
        assert!(super::read_directory(dir.path(), 2).unwrap().is_empty());
        assert_eq!(std::fs::read_to_string(target).unwrap(), "intacto");
        assert_eq!(std::fs::read_to_string(unrelated).unwrap(), "intacto");
        assert!(std::fs::symlink_metadata(link)
            .unwrap()
            .file_type()
            .is_symlink());
    }
}
