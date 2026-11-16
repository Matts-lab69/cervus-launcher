use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DialogPurpose {
    GameFolder,
    Executable,
    WorkingFolder,
    Cover,
    Icon,
    LibraryFolder,
    UnrealConfig,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DialogError {
    Busy,
    WorkerStart(String),
}

pub type DialogResult = Result<Option<PathBuf>, DialogError>;

pub struct DialogTask {
    pub receiver: mpsc::Receiver<DialogResult>,
}

#[derive(Clone, Default)]
pub struct DialogAdapter {
    active: Arc<AtomicBool>,
}

struct DialogPermit(Arc<AtomicBool>);

impl Drop for DialogPermit {
    fn drop(&mut self) {
        self.0.store(false, Ordering::Release);
    }
}

impl DialogAdapter {
    fn reserve(&self) -> Result<DialogPermit, DialogError> {
        self.active
            .compare_exchange(false, true, Ordering::Acquire, Ordering::Relaxed)
            .map_err(|_| DialogError::Busy)?;
        Ok(DialogPermit(Arc::clone(&self.active)))
    }

    pub fn request(
        &self,
        purpose: DialogPurpose,
        title: String,
    ) -> Result<DialogTask, DialogError> {
        let (sender, receiver) = mpsc::channel();
        // A cancelled workflow cannot close an OS picker. Refuse another
        // picker until the existing one closes instead of silently queuing it.
        let permit = self.reserve()?;
        std::thread::Builder::new()
            .name("cervus-native-dialog".into())
            .spawn(move || {
                let _permit = permit;
                let result = run_dialog(purpose, &title);
                let _ = sender.send(Ok(result));
            })
            .map_err(|error| DialogError::WorkerStart(error.to_string()))?;
        Ok(DialogTask { receiver })
    }
}

fn run_dialog(purpose: DialogPurpose, title: &str) -> Option<PathBuf> {
    let dialog = rfd::FileDialog::new().set_title(title);
    match purpose {
        DialogPurpose::GameFolder | DialogPurpose::WorkingFolder | DialogPurpose::LibraryFolder => {
            dialog.pick_folder()
        }
        DialogPurpose::Executable => dialog
            .add_filter(
                crate::ui::copy::EXECUTABLES_FILTER,
                &["exe", "bat", "cmd", "lnk"],
            )
            .pick_file(),
        DialogPurpose::Cover => dialog
            .add_filter(
                crate::ui::copy::IMAGES_FILTER,
                &["png", "jpg", "jpeg", "svg"],
            )
            .pick_file(),
        DialogPurpose::Icon => dialog
            .add_filter(
                crate::ui::copy::IMAGES_FILTER,
                &["png", "jpg", "jpeg", "ico"],
            )
            .pick_file(),
        DialogPurpose::UnrealConfig => dialog
            .add_filter("GameUserSettings.ini", &["ini"])
            .pick_file(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn picker_reservation_is_shared_and_released_without_opening_a_dialog() {
        let adapter = DialogAdapter::default();
        let permit = adapter.reserve().unwrap();
        let other = adapter.clone();
        assert!(matches!(
            other.request(DialogPurpose::GameFolder, String::new()),
            Err(DialogError::Busy)
        ));
        drop(permit);
        assert!(other.reserve().is_ok());
    }
}
