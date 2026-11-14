use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::{mpsc, Arc, Mutex};

const SEGMENT_BYTES: u64 = 5 * 1024 * 1024;
pub(super) type ClearRequest = Arc<Mutex<Option<(Vec<u8>, mpsc::SyncSender<bool>)>>>;

pub(super) struct SessionWriter {
    directory: PathBuf,
    session: String,
    index: u32,
    path: PathBuf,
    file: File,
    bytes: u64,
    clear_request: ClearRequest,
}

impl SessionWriter {
    pub(super) fn new(directory: &Path, clear_request: ClearRequest) -> io::Result<Self> {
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
    let file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&path)?;
    Ok((path, file))
}

impl Write for SessionWriter {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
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
        if bytes.starts_with(b"cervus-clear-") {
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn session_rotates_before_a_segment_exceeds_the_limit() {
        let dir = tempfile::tempdir().unwrap();
        let mut writer = SessionWriter::new(dir.path(), Arc::new(Mutex::new(None))).unwrap();
        writer
            .write_all(&vec![b'x'; SEGMENT_BYTES as usize])
            .unwrap();
        writer.write_all(b"next").unwrap();
        writer.flush().unwrap();
        let mut sizes = fs::read_dir(dir.path())
            .unwrap()
            .map(|entry| entry.unwrap().metadata().unwrap().len())
            .collect::<Vec<_>>();
        sizes.sort_unstable();
        assert_eq!(sizes, vec![4, SEGMENT_BYTES]);
    }

    #[test]
    fn deletion_waits_for_queued_messages_before_marker() {
        let dir = tempfile::tempdir().unwrap();
        let request = Arc::new(Mutex::new(None));
        let mut writer = SessionWriter::new(dir.path(), request.clone()).unwrap();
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
}
