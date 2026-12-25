use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::{mpsc, Arc, Mutex};

const SEGMENT_BYTES: u64 = 5 * 1024 * 1024;
pub(super) type ClearRequest = Arc<Mutex<Option<(Vec<u8>, mpsc::SyncSender<bool>)>>>;
pub(super) type FlushRequest = Arc<Mutex<Vec<(Vec<u8>, mpsc::SyncSender<bool>)>>>;

pub(super) struct SessionWriter {
    directory: PathBuf,
    session: String,
    index: u32,
    path: PathBuf,
    file: File,
    bytes: u64,
    clear_request: ClearRequest,
    flush_request: FlushRequest,
}

impl SessionWriter {
    pub(super) fn record_panic(directory: &Path, record: &str) -> io::Result<()> {
        let mut writer = Self::new(
            directory,
            Arc::new(Mutex::new(None)),
            Arc::new(Mutex::new(Vec::new())),
        )?;
        writer.write_all(record.as_bytes())?;
        writer.flush()
    }

    pub(super) fn new(
        directory: &Path,
        clear_request: ClearRequest,
        flush_request: FlushRequest,
    ) -> io::Result<Self> {
        fs::create_dir_all(directory)?;
        let session = uuid::Uuid::new_v4().to_string();
        let (path, file) = create_segment(directory, &session, 0)?;
        let writer = Self {
            directory: directory.to_path_buf(),
            session,
            index: 0,
            path,
            file,
            bytes: 0,
            clear_request,
            flush_request,
        };
        let _ = super::retention::prune(&writer.directory, Some(&writer.path));
        Ok(writer)
    }

    fn rotate(&mut self) -> io::Result<()> {
        self.file.flush()?;
        let next = self
            .index
            .checked_add(1)
            .ok_or_else(|| io::Error::other("session log segment limit exceeded"))?;
        let (path, file) = create_segment(&self.directory, &self.session, next)?;
        self.index = next;
        self.path = path;
        self.file = file;
        self.bytes = 0;
        let _ = super::retention::prune(&self.directory, Some(&self.path));
        Ok(())
    }
}

fn create_segment(directory: &Path, session: &str, index: u32) -> io::Result<(PathBuf, File)> {
    let path = directory.join(format!("cervus-session-{session}-{index:06}.log"));
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let file = options.open(&path)?;
    Ok((path, file))
}

impl Write for SessionWriter {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        let flush = self.flush_request.lock().ok().and_then(|mut slot| {
            slot.iter()
                .position(|(marker, _)| marker == bytes)
                .map(|index| slot.remove(index))
        });
        if let Some((_, reply)) = flush {
            let result = self.file.flush();
            let _ = reply.send(result.is_ok());
            result?;
            return Ok(bytes.len());
        }
        let request = self.clear_request.lock().ok().and_then(|mut slot| {
            if slot.as_ref().is_some_and(|(marker, _)| marker == bytes) {
                slot.take()
            } else {
                None
            }
        });
        if let Some((_, reply)) = request {
            let result = self
                .rotate()
                .and_then(|()| super::retention::clear_sessions(&self.directory, &self.path));
            let _ = reply.send(result.is_ok());
            result?;
            return Ok(bytes.len());
        }
        if is_orphaned_clear_marker(bytes) {
            return Ok(bytes.len());
        }
        if bytes.is_empty() {
            return Ok(0);
        }
        if self.bytes > 0 && bytes.len() as u64 > SEGMENT_BYTES - self.bytes {
            self.rotate()?;
        }
        let remaining = (SEGMENT_BYTES - self.bytes) as usize;
        let written = self.file.write(&bytes[..bytes.len().min(remaining)])?;
        self.bytes += written as u64;
        Ok(written)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.file.flush()
    }
}

fn is_orphaned_clear_marker(bytes: &[u8]) -> bool {
    let Ok(value) = std::str::from_utf8(bytes) else {
        return false;
    };
    let Some(id) = value.strip_prefix("cervus-clear-") else {
        return false;
    };
    uuid::Uuid::parse_str(id).is_ok() && uuid::Uuid::parse_str(id).unwrap().to_string() == id
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn session_rotates_before_a_segment_exceeds_the_limit() {
        let dir = tempfile::tempdir().unwrap();
        let mut writer = SessionWriter::new(
            dir.path(),
            Arc::new(Mutex::new(None)),
            Arc::new(Mutex::new(Vec::new())),
        )
        .unwrap();
        writer
            .write_all(&vec![b'x'; SEGMENT_BYTES as usize])
            .unwrap();
        writer.write_all(b"next").unwrap();
        writer.flush().unwrap();
        // Windows directory enumeration can report a stale size for an open
        // file. Measure the actual handle, then close it before reading both
        // complete segments to verify size and content directly.
        assert_eq!(writer.file.metadata().unwrap().len(), 4);
        let active_path = writer.path.clone();
        drop(writer);
        assert_eq!(fs::read(&active_path).unwrap(), b"next");
        let mut segments = fs::read_dir(dir.path())
            .unwrap()
            .map(|entry| fs::read(entry.unwrap().path()).unwrap())
            .collect::<Vec<_>>();
        segments.sort_unstable_by_key(Vec::len);
        assert_eq!(segments.len(), 2);
        assert_eq!(segments[0], b"next");
        assert_eq!(segments[1], vec![b'x'; SEGMENT_BYTES as usize]);
    }

    #[test]
    fn deletion_waits_for_queued_messages_before_marker() {
        let dir = tempfile::tempdir().unwrap();
        let request = Arc::new(Mutex::new(None));
        let mut writer = SessionWriter::new(
            dir.path(),
            request.clone(),
            Arc::new(Mutex::new(Vec::new())),
        )
        .unwrap();
        let (sender, receiver) = mpsc::sync_channel(1);
        *request.lock().unwrap() = Some((b"clear-marker".to_vec(), sender));
        writer.write_all(b"old message\n").unwrap();
        assert!(receiver.try_recv().is_err());
        writer.write_all(b"clear-marker").unwrap();
        assert!(receiver.recv().unwrap());
        writer.write_all(b"new message\n").unwrap();
        writer.flush().unwrap();
        let content = fs::read_to_string(&writer.path).unwrap();
        assert_eq!(content, "new message\n");
    }

    #[test]
    fn nonblocking_flush_marker_acknowledges_persisted_prior_messages() {
        let dir = tempfile::tempdir().unwrap();
        let flush_request = Arc::new(Mutex::new(Vec::new()));
        let output = SessionWriter::new(
            dir.path(),
            Arc::new(Mutex::new(None)),
            flush_request.clone(),
        )
        .unwrap();
        let (writer, _guard) = tracing_appender::non_blocking::NonBlockingBuilder::default()
            .buffered_lines_limit(8)
            .lossy(false)
            .finish(output);
        let mut sender = writer.clone();
        sender.write_all(b"message before barrier\n").unwrap();
        let marker = b"flush-test-marker".to_vec();
        let (reply, ack) = mpsc::sync_channel(1);
        flush_request.lock().unwrap().push((marker.clone(), reply));
        sender.write_all(&marker).unwrap();
        assert!(ack.recv_timeout(std::time::Duration::from_secs(2)).unwrap());
        let log = fs::read_dir(dir.path())
            .unwrap()
            .next()
            .unwrap()
            .unwrap()
            .path();
        assert_eq!(fs::read_to_string(log).unwrap(), "message before barrier\n");
    }

    #[test]
    fn only_uuid_shaped_orphan_clear_markers_are_discarded() {
        let dir = tempfile::tempdir().unwrap();
        let mut writer = SessionWriter::new(
            dir.path(),
            Arc::new(Mutex::new(None)),
            Arc::new(Mutex::new(Vec::new())),
        )
        .unwrap();
        writer
            .write_all(b"cervus-clear-this-is-user-text\n")
            .unwrap();
        writer
            .write_all(format!("cervus-clear-{}", uuid::Uuid::new_v4()).as_bytes())
            .unwrap();
        writer.flush().unwrap();
        assert_eq!(
            fs::read_to_string(writer.path).unwrap(),
            "cervus-clear-this-is-user-text\n"
        );
    }

    #[test]
    fn concurrent_flush_markers_are_acknowledged_independently() {
        let dir = tempfile::tempdir().unwrap();
        let requests = Arc::new(Mutex::new(Vec::new()));
        let mut writer =
            SessionWriter::new(dir.path(), Arc::new(Mutex::new(None)), requests.clone()).unwrap();
        let (first_tx, first_rx) = mpsc::sync_channel(1);
        let (second_tx, second_rx) = mpsc::sync_channel(1);
        *requests.lock().unwrap() = vec![
            (b"flush-one".to_vec(), first_tx),
            (b"flush-two".to_vec(), second_tx),
        ];
        writer.write_all(b"before\n").unwrap();
        writer.write_all(b"flush-one").unwrap();
        writer.write_all(b"flush-two").unwrap();
        assert!(first_rx
            .recv_timeout(std::time::Duration::from_secs(1))
            .unwrap());
        assert!(second_rx
            .recv_timeout(std::time::Duration::from_secs(1))
            .unwrap());
        assert_eq!(fs::read_to_string(writer.path).unwrap(), "before\n");
    }
}
