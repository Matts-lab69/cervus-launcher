//! Desktop and Start Menu shortcut management.
//!
//! Integration: expose this module from `infra/mod.rs`. Windows bindings need
//! `Win32_System_Com`, `Win32_UI_Shell`, `Win32_Foundation`, and
//! `Win32_System_Ole` enabled on the existing `windows-sys` dependency.

use serde::{Deserialize, Serialize};
use std::fs::File;
use std::path::{Path, PathBuf};

fn manifest_lock(path: &Path) -> Result<File, ShortcutError> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|source| ioe(parent.to_path_buf(), source))?;
    }
    let mut lock_path = path.as_os_str().to_os_string();
    lock_path.push(".lock");
    let lock_path = PathBuf::from(lock_path);
    let file = std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(&lock_path)
        .map_err(|source| ioe(lock_path.clone(), source))?;
    file.lock().map_err(|source| ioe(lock_path, source))?;
    Ok(file)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShortcutLocation {
    Desktop,
    StartMenu,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShortcutRequest {
    pub name: String,
    pub game_path: PathBuf,
    pub icon_path: Option<PathBuf>,
    pub description: String,
}

#[derive(Debug, thiserror::Error)]
pub enum ShortcutError {
    #[error("invalid shortcut name")]
    InvalidName,
    #[error("shortcut path already exists: {0}")]
    AlreadyExists(PathBuf),
    #[error("I/O error at {path}: {source}")]
    Io {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
    #[error("shortcut platform operation failed: {0}")]
    Platform(String),
}

#[derive(Serialize, Deserialize, Default)]
struct Manifest {
    entries: Vec<ManifestEntry>,
}

#[derive(Serialize, Deserialize)]
struct ManifestEntry {
    path: PathBuf,
    #[serde(default)]
    game_path: PathBuf,
    #[serde(default)]
    fingerprint: String,
    #[serde(default)]
    identity: Option<String>,
}

/// Creates shortcuts in the current user's Desktop or Start Menu and tracks ownership.
pub struct ShortcutManager<C = SystemLinkCreator> {
    desktop: PathBuf,
    start_menu: PathBuf,
    manifest_path: PathBuf,
    creator: C,
}

pub struct SystemLinkCreator;

impl ShortcutManager<SystemLinkCreator> {
    /// Resolves the user's known folders on Windows. Unsupported platforms return an error.
    pub fn system(manifest_path: PathBuf) -> Result<Self, ShortcutError> {
        #[cfg(windows)]
        {
            Ok(Self {
                desktop: windows::known_folder(windows_sys::Win32::UI::Shell::FOLDERID_Desktop)?,
                start_menu: windows::known_folder(
                    windows_sys::Win32::UI::Shell::FOLDERID_StartMenu,
                )?,
                manifest_path,
                creator: SystemLinkCreator,
            })
        }
        #[cfg(not(windows))]
        {
            let _ = manifest_path;
            Err(ShortcutError::Platform(
                "Windows shortcuts are unavailable".into(),
            ))
        }
    }
}

impl<C> ShortcutManager<C> {
    /// Constructor for deterministic tests and custom platform integrations.
    pub fn with_creator(
        desktop: PathBuf,
        start_menu: PathBuf,
        manifest_path: PathBuf,
        creator: C,
    ) -> Self {
        Self {
            desktop,
            start_menu,
            manifest_path,
            creator,
        }
    }

    pub fn create(
        &self,
        location: ShortcutLocation,
        request: &ShortcutRequest,
    ) -> Result<PathBuf, ShortcutError>
    where
        C: LinkCreator,
    {
        let _guard = manifest_lock(&self.manifest_path)?;
        let name: String = request
            .name
            .chars()
            .map(|ch| {
                if ch.is_control() || "<>:\"/\\|?*".contains(ch) {
                    '_'
                } else {
                    ch
                }
            })
            .collect();
        let name = name.trim().trim_end_matches('.');
        if name.is_empty() {
            return Err(ShortcutError::InvalidName);
        }
        let mut manifest = self.read_manifest()?;
        let root = self.folder(location);
        std::fs::create_dir_all(root).map_err(|source| ioe(root.to_path_buf(), source))?;
        for entry in &manifest.entries {
            if entry.game_path == request.game_path && entry.path.parent() == Some(root) {
                if let Ok(bytes) = std::fs::read(&entry.path) {
                    if entry.identity.is_some()
                        && identity(&entry.path).as_ref() == entry.identity.as_ref()
                        && !entry.fingerprint.is_empty()
                        && fingerprint(&bytes) == entry.fingerprint
                    {
                        return Ok(entry.path.clone());
                    }
                }
            }
        }
        let path = (1..=1000)
            .map(|index| {
                let suffix = if index == 1 {
                    String::new()
                } else {
                    format!(" ({index})")
                };
                root.join(format!("{name}{suffix}.lnk"))
            })
            .find(|candidate| !candidate.exists())
            .ok_or_else(|| ShortcutError::AlreadyExists(root.join(format!("{name}.lnk"))))?;
        let temp = root.join(format!(".cervus-{}.tmp.lnk", uuid::Uuid::new_v4()));
        if let Err(error) = self.creator.write(&temp, request) {
            let _ = std::fs::remove_file(&temp);
            return Err(error);
        }
        let expected_fingerprint = match std::fs::read(&temp) {
            Ok(bytes) => fingerprint(&bytes),
            Err(source) => {
                let _ = std::fs::remove_file(&temp);
                return Err(ioe(temp, source));
            }
        };
        let expected_identity = match identity(&temp) {
            Some(identity) => identity,
            None => {
                let _ = std::fs::remove_file(&temp);
                return Err(ShortcutError::Platform(
                    "stable shortcut file identity is unavailable".into(),
                ));
            }
        };
        // hard_link is an atomic no-replace publication on the same filesystem;
        // the earlier exists check is only for choosing a friendly suffix.
        if let Err(source) = std::fs::hard_link(&temp, &path) {
            let _ = std::fs::remove_file(&temp);
            if source.kind() == std::io::ErrorKind::AlreadyExists {
                return Err(ShortcutError::AlreadyExists(path));
            }
            return Err(ioe(path, source));
        }
        if let Err(source) = std::fs::remove_file(&temp) {
            let _ = remove_verified(&path, &expected_fingerprint, &expected_identity);
            return Err(ioe(temp, source));
        }
        manifest.entries.retain(|entry| entry.path != path);
        manifest.entries.push(ManifestEntry {
            path: path.clone(),
            game_path: request.game_path.clone(),
            fingerprint: expected_fingerprint.clone(),
            identity: Some(expected_identity.clone()),
        });
        if let Err(error) = self.write_manifest(&manifest) {
            // Never remove a replacement: rollback only while bytes still match
            // the artifact we published.
            let _ = remove_verified(&path, &expected_fingerprint, &expected_identity);
            return Err(error);
        }
        Ok(path)
    }

    /// Reports whether a game has an intact shortcut at the requested location.
    pub fn is_created(
        &self,
        location: ShortcutLocation,
        game_path: &Path,
    ) -> Result<bool, ShortcutError> {
        let _guard = manifest_lock(&self.manifest_path)?;
        let manifest = self.read_manifest()?;
        let root = self.folder(location);
        for entry in manifest
            .entries
            .iter()
            .filter(|entry| entry.game_path == game_path && entry.path.parent() == Some(root))
        {
            let Some(expected_identity) = entry.identity.as_deref() else {
                continue;
            };
            match std::fs::read(&entry.path) {
                Ok(bytes)
                    if fingerprint(&bytes) == entry.fingerprint
                        && identity(&entry.path).as_deref() == Some(expected_identity) =>
                {
                    return Ok(true)
                }
                Ok(_) => continue,
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
                Err(source) => return Err(ioe(entry.path.clone(), source)),
            }
        }
        Ok(false)
    }

    /// Removes only the managed shortcut for a game at one location.
    pub fn remove_at(
        &self,
        location: ShortcutLocation,
        game_path: &Path,
    ) -> Result<(), ShortcutError> {
        let _guard = manifest_lock(&self.manifest_path)?;
        let root = self.folder(location);
        let mut manifest = self.read_manifest()?;
        let mut retained = Vec::new();
        for entry in manifest.entries {
            if entry.game_path != game_path || entry.path.parent() != Some(root) {
                retained.push(entry);
                continue;
            }
            let Some(expected_identity) = entry.identity.as_deref() else {
                retained.push(entry);
                continue;
            };
            match remove_verified(&entry.path, &entry.fingerprint, expected_identity) {
                Ok(true) => (),
                Ok(false) => retained.push(entry),
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => (),
                Err(source) => return Err(ioe(entry.path, source)),
            }
        }
        manifest.entries = retained;
        self.write_manifest(&manifest)
    }

    /// Removes only paths recorded in the ownership manifest.
    pub fn remove_managed(&self) -> Result<(), ShortcutError> {
        let _guard = manifest_lock(&self.manifest_path)?;
        let mut manifest = self.read_manifest()?;
        let mut retained = Vec::new();
        for entry in manifest.entries {
            if entry.path.starts_with(&self.desktop) || entry.path.starts_with(&self.start_menu) {
                let Some(identity) = entry.identity.as_deref() else {
                    retained.push(entry);
                    continue;
                };
                match remove_verified(&entry.path, &entry.fingerprint, identity) {
                    Ok(true) => (),
                    Ok(false) => retained.push(entry),
                    Err(error) if error.kind() == std::io::ErrorKind::NotFound => (),
                    Err(source) => return Err(ioe(entry.path, source)),
                }
            } else {
                retained.push(entry);
            }
        }
        manifest.entries = retained;
        self.write_manifest(&manifest)
    }

    /// Removes only shortcuts registered for this game.
    pub fn remove_for_game(&self, game_path: &Path) -> Result<(), ShortcutError> {
        let _guard = manifest_lock(&self.manifest_path)?;
        let mut manifest = self.read_manifest()?;
        let mut retained = Vec::new();
        for entry in manifest.entries {
            if entry.game_path == game_path
                && (entry.path.starts_with(&self.desktop)
                    || entry.path.starts_with(&self.start_menu))
            {
                let Some(identity) = entry.identity.as_deref() else {
                    retained.push(entry);
                    continue;
                };
                match remove_verified(&entry.path, &entry.fingerprint, identity) {
                    Ok(true) => (),
                    Ok(false) => retained.push(entry),
                    Err(error) if error.kind() == std::io::ErrorKind::NotFound => (),
                    Err(source) => return Err(ioe(entry.path, source)),
                }
            } else {
                retained.push(entry);
            }
        }
        manifest.entries = retained;
        self.write_manifest(&manifest)
    }

    fn folder(&self, location: ShortcutLocation) -> &Path {
        match location {
            ShortcutLocation::Desktop => &self.desktop,
            ShortcutLocation::StartMenu => &self.start_menu,
        }
    }
    fn read_manifest(&self) -> Result<Manifest, ShortcutError> {
        let bytes = match std::fs::read(&self.manifest_path) {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                return Ok(Manifest::default())
            }
            Err(source) => return Err(ioe(self.manifest_path.clone(), source)),
        };
        serde_json::from_slice(&bytes)
            .map_err(|error| ShortcutError::Platform(format!("invalid shortcut manifest: {error}")))
    }
    fn write_manifest(&self, manifest: &Manifest) -> Result<(), ShortcutError> {
        if let Some(parent) = self.manifest_path.parent() {
            std::fs::create_dir_all(parent).map_err(|source| ioe(parent.to_path_buf(), source))?;
        }
        let temp = self
            .manifest_path
            .with_extension(format!("{}.tmp", uuid::Uuid::new_v4()));
        let bytes = serde_json::to_vec_pretty(manifest)
            .map_err(|error| ShortcutError::Platform(error.to_string()))?;
        std::fs::write(&temp, bytes).map_err(|source| ioe(temp.clone(), source))?;
        std::fs::rename(&temp, &self.manifest_path)
            .map_err(|source| ioe(self.manifest_path.clone(), source))
    }
}

pub trait LinkCreator {
    fn write(&self, temp_path: &Path, request: &ShortcutRequest) -> Result<(), ShortcutError>;
}

impl LinkCreator for SystemLinkCreator {
    fn write(&self, temp_path: &Path, request: &ShortcutRequest) -> Result<(), ShortcutError> {
        #[cfg(windows)]
        {
            windows::write_link(temp_path, request)
        }
        #[cfg(not(windows))]
        {
            let _ = (temp_path, request);
            Err(ShortcutError::Platform(
                "Windows shortcuts are unavailable".into(),
            ))
        }
    }
}

fn ioe(path: PathBuf, source: std::io::Error) -> ShortcutError {
    ShortcutError::Io { path, source }
}

fn fingerprint(bytes: &[u8]) -> String {
    let hash = bytes.iter().fold(0xcbf29ce484222325u64, |hash, byte| {
        (hash ^ u64::from(*byte)).wrapping_mul(0x100000001b3)
    });
    format!("{hash:016x}")
}

/// Verifies and unlinks through one exclusively-open handle on Windows. On
/// other production platforms it fails closed; the test build has a filesystem
/// fixture because the real Windows handle API cannot be exercised there.
fn remove_verified(path: &Path, expected: &str, expected_identity: &str) -> std::io::Result<bool> {
    #[cfg(windows)]
    {
        windows::remove_verified(path, expected, expected_identity)
    }
    #[cfg(all(not(windows), test))]
    {
        let metadata = std::fs::metadata(path)?;
        if identity_from_metadata(&metadata).as_deref() != Some(expected_identity) {
            return Ok(false);
        }
        let bytes = std::fs::read(path)?;
        if fingerprint(&bytes) != expected {
            return Ok(false);
        }
        std::fs::remove_file(path)?;
        Ok(true)
    }
    #[cfg(all(not(windows), not(test)))]
    {
        let _ = (path, expected, expected_identity);
        Err(std::io::Error::new(
            std::io::ErrorKind::Unsupported,
            "safe same-handle deletion is unavailable on this platform",
        ))
    }
}

#[cfg(windows)]
fn identity(path: &Path) -> Option<String> {
    use std::os::windows::io::AsRawHandle;
    let file = std::fs::File::open(path).ok()?;
    windows::identity_from_handle(file.as_raw_handle() as windows_sys::Win32::Foundation::HANDLE)
        .ok()
}

#[cfg(all(unix, test))]
fn identity(path: &Path) -> Option<String> {
    let metadata = std::fs::metadata(path).ok()?;
    identity_from_metadata(&metadata)
}

#[cfg(all(unix, test))]
fn identity_from_metadata(metadata: &std::fs::Metadata) -> Option<String> {
    use std::os::unix::fs::MetadataExt;
    Some(format!("{}:{}", metadata.dev(), metadata.ino()))
}

#[cfg(all(not(windows), not(test)))]
fn identity(_path: &Path) -> Option<String> {
    None
}

#[cfg(windows)]
mod windows {
    use super::*;
    use std::{ffi::c_void, os::windows::ffi::OsStrExt, ptr};
    use windows_sys::core::HRESULT;
    use windows_sys::Win32::{Foundation::*, System::Com::*, UI::Shell::*};

    pub fn remove_verified(
        path: &Path,
        expected: &str,
        expected_identity: &str,
    ) -> std::io::Result<bool> {
        use std::io::Read;
        use std::os::windows::{
            fs::{MetadataExt, OpenOptionsExt},
            io::AsRawHandle,
        };
        use windows_sys::Win32::Storage::FileSystem::*;

        let mut file = std::fs::OpenOptions::new()
            .read(true)
            .access_mode(GENERIC_READ | DELETE)
            .share_mode(0)
            .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
            .open(path)?;
        let metadata = file.metadata()?;
        if identity_from_handle(file.as_raw_handle() as HANDLE)?.as_str() != expected_identity {
            return Ok(false);
        }
        if metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
            return Err(std::io::Error::new(
                std::io::ErrorKind::PermissionDenied,
                "refusing to delete a reparse point",
            ));
        }
        let mut bytes = Vec::new();
        file.read_to_end(&mut bytes)?;
        if fingerprint(&bytes) != expected {
            return Ok(false);
        }
        let disposition = FILE_DISPOSITION_INFO { DeleteFile: true };
        let ok = unsafe {
            SetFileInformationByHandle(
                file.as_raw_handle() as HANDLE,
                FileDispositionInfo,
                (&disposition as *const FILE_DISPOSITION_INFO).cast(),
                std::mem::size_of::<FILE_DISPOSITION_INFO>() as u32,
            )
        };
        if ok == 0 {
            return Err(std::io::Error::last_os_error());
        }
        Ok(true)
    }

    pub fn identity_from_handle(handle: HANDLE) -> std::io::Result<String> {
        use windows_sys::Win32::Storage::FileSystem::{
            GetFileInformationByHandle, BY_HANDLE_FILE_INFORMATION,
        };

        let mut info = std::mem::MaybeUninit::<BY_HANDLE_FILE_INFORMATION>::zeroed();
        let ok = unsafe { GetFileInformationByHandle(handle, info.as_mut_ptr()) };
        if ok == 0 {
            return Err(std::io::Error::last_os_error());
        }
        let info = unsafe { info.assume_init() };
        Ok(format!(
            "{}:{:08x}{:08x}",
            info.dwVolumeSerialNumber, info.nFileIndexHigh, info.nFileIndexLow
        ))
    }

    pub fn known_folder(id: windows_sys::core::GUID) -> Result<PathBuf, ShortcutError> {
        unsafe {
            let mut ptr = ptr::null_mut();
            let hr = SHGetKnownFolderPath(&id, 0, ptr::null_mut(), &mut ptr);
            if hr < 0 || ptr.is_null() {
                return Err(ShortcutError::Platform(format!(
                    "SHGetKnownFolderPath: {hr:#x}"
                )));
            }
            let mut len = 0;
            while *ptr.add(len) != 0 {
                len += 1;
            }
            let path = String::from_utf16_lossy(std::slice::from_raw_parts(ptr, len));
            CoTaskMemFree(ptr.cast());
            Ok(PathBuf::from(path))
        }
    }
    pub fn write_link(path: &Path, req: &ShortcutRequest) -> Result<(), ShortcutError> {
        unsafe {
            let hr = CoInitializeEx(ptr::null(), COINIT_APARTMENTTHREADED as u32);
            if hr < 0 && hr != RPC_E_CHANGED_MODE {
                return Err(ShortcutError::Platform(format!("CoInitializeEx: {hr:#x}")));
            }
            let uninitialize = hr >= 0;
            let mut link: *mut c_void = ptr::null_mut();
            let clsid = windows_sys::core::GUID {
                data1: 0x00021401,
                data2: 0,
                data3: 0,
                data4: [0xC0, 0, 0, 0, 0, 0, 0, 0x46],
            };
            let iid = windows_sys::core::GUID {
                data1: 0x000214F9,
                data2: 0,
                data3: 0,
                data4: [0xC0, 0, 0, 0, 0, 0, 0, 0x46],
            };
            let mut result = CoCreateInstance(
                &clsid,
                ptr::null_mut(),
                CLSCTX_INPROC_SERVER,
                &iid,
                &mut link,
            );
            if result >= 0 {
                let vtbl = *(link as *mut *const *const c_void);
                type SetPath = unsafe extern "system" fn(*mut c_void, *const u16) -> HRESULT;
                type SetDescription = unsafe extern "system" fn(*mut c_void, *const u16) -> HRESULT;
                type SetIcon = unsafe extern "system" fn(*mut c_void, *const u16, i32) -> HRESULT;
                let wide = |s: &std::ffi::OsStr| s.encode_wide().chain(Some(0)).collect::<Vec<_>>();
                let game = wide(req.game_path.as_os_str());
                result = std::mem::transmute::<*const c_void, SetPath>(*vtbl.add(20))(
                    link,
                    game.as_ptr(),
                );
                let desc = wide(std::ffi::OsStr::new(&format!(
                    "{} — Creado por Cervus",
                    req.description
                )));
                if result >= 0 {
                    result = std::mem::transmute::<*const c_void, SetDescription>(*vtbl.add(7))(
                        link,
                        desc.as_ptr(),
                    );
                }
                if result >= 0 {
                    if let Some(icon) = &req.icon_path {
                        let icon = wide(icon.as_os_str());
                        result = std::mem::transmute::<*const c_void, SetIcon>(*vtbl.add(17))(
                            link,
                            icon.as_ptr(),
                            0,
                        );
                    }
                }
                if result >= 0 {
                    let persist_iid = windows_sys::core::GUID {
                        data1: 0x0000010B,
                        data2: 0,
                        data3: 0,
                        data4: [0xC0, 0, 0, 0, 0, 0, 0, 0x46],
                    };
                    let mut persist: *mut c_void = ptr::null_mut();
                    result = std::mem::transmute::<
                        *const c_void,
                        unsafe extern "system" fn(
                            *mut c_void,
                            *const windows_sys::core::GUID,
                            *mut *mut c_void,
                        ) -> HRESULT,
                    >(*vtbl.add(0))(link, &persist_iid, &mut persist);
                    if result >= 0 {
                        let pv = *(persist as *mut *const *const c_void);
                        let save: unsafe extern "system" fn(
                            *mut c_void,
                            *const u16,
                            i32,
                        ) -> HRESULT = std::mem::transmute(*pv.add(6));
                        let p = wide(path.as_os_str());
                        result = save(persist, p.as_ptr(), 1);
                        std::mem::transmute::<
                            *const c_void,
                            unsafe extern "system" fn(*mut c_void) -> u32,
                        >(*pv.add(2))(persist);
                    }
                }
                std::mem::transmute::<*const c_void, unsafe extern "system" fn(*mut c_void) -> u32>(
                    *vtbl.add(2),
                )(link);
            }
            if uninitialize {
                CoUninitialize();
            }
            if result < 0 {
                return Err(ShortcutError::Platform(format!(
                    "IShellLink/IPersistFile: {result:#x}"
                )));
            }
            Ok(())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(unix)]
    use std::sync::{
        atomic::{AtomicUsize, Ordering},
        Arc,
    };

    struct FakeCreator;
    impl LinkCreator for FakeCreator {
        fn write(&self, path: &Path, request: &ShortcutRequest) -> Result<(), ShortcutError> {
            std::fs::write(
                path,
                format!("{}|{}", request.game_path.display(), request.description),
            )
            .map_err(|source| ioe(path.to_path_buf(), source))
        }
    }

    #[cfg(unix)]
    struct CountingCreator(Arc<AtomicUsize>);
    #[cfg(unix)]
    impl LinkCreator for CountingCreator {
        fn write(&self, path: &Path, request: &ShortcutRequest) -> Result<(), ShortcutError> {
            self.0.fetch_add(1, Ordering::SeqCst);
            FakeCreator.write(path, request)
        }
    }

    #[cfg(unix)]
    fn request_for(game_path: PathBuf) -> ShortcutRequest {
        ShortcutRequest {
            name: "Game".into(),
            game_path,
            icon_path: None,
            description: "test".into(),
        }
    }

    #[cfg(unix)]
    #[test]
    fn rapid_double_click_creates_only_one_shortcut() {
        let temp = tempfile::tempdir().unwrap();
        let writes = Arc::new(AtomicUsize::new(0));
        let manager = ShortcutManager::with_creator(
            temp.path().join("Desktop"),
            temp.path().join("Menu"),
            temp.path().join("managed.json"),
            CountingCreator(writes.clone()),
        );
        let request = request_for(temp.path().join("game.exe"));

        let first = manager.create(ShortcutLocation::Desktop, &request).unwrap();
        let second = manager.create(ShortcutLocation::Desktop, &request).unwrap();

        assert_eq!(first, second);
        assert_eq!(writes.load(Ordering::SeqCst), 1);
        assert_eq!(
            std::fs::read_dir(temp.path().join("Desktop"))
                .unwrap()
                .count(),
            1
        );
        assert!(manager
            .is_created(ShortcutLocation::Desktop, &request.game_path)
            .unwrap());
    }

    #[cfg(unix)]
    #[test]
    fn concurrent_creates_for_same_game_publish_one_shortcut() {
        let temp = tempfile::tempdir().unwrap();
        let desktop = temp.path().join("Desktop");
        let manifest = temp.path().join("managed.json");
        let writes = Arc::new(AtomicUsize::new(0));
        let barrier = Arc::new(std::sync::Barrier::new(8));
        let request = request_for(temp.path().join("game.exe"));
        let mut workers = Vec::new();

        for _ in 0..8 {
            let (desktop, manifest, barrier, writes, request) = (
                desktop.clone(),
                manifest.clone(),
                barrier.clone(),
                writes.clone(),
                request.clone(),
            );
            workers.push(std::thread::spawn(move || {
                let manager = ShortcutManager::with_creator(
                    desktop,
                    PathBuf::new(),
                    manifest,
                    CountingCreator(writes),
                );
                barrier.wait();
                manager.create(ShortcutLocation::Desktop, &request).unwrap()
            }));
        }

        let paths: Vec<_> = workers
            .into_iter()
            .map(|worker| worker.join().unwrap())
            .collect();
        assert!(paths.iter().all(|path| path == &paths[0]));
        assert_eq!(writes.load(Ordering::SeqCst), 1);
        assert_eq!(std::fs::read_dir(desktop).unwrap().count(), 1);
        let data: Manifest = serde_json::from_slice(&std::fs::read(manifest).unwrap()).unwrap();
        assert_eq!(data.entries.len(), 1);
    }

    #[test]
    fn creates_tracks_and_removes_only_owned_shortcuts() {
        let temp = tempfile::tempdir().unwrap();
        let desktop = temp.path().join("Desktop");
        let menu = temp.path().join("Menu");
        std::fs::create_dir_all(&desktop).unwrap();
        let foreign = desktop.join("Foreign.lnk");
        std::fs::write(&foreign, "foreign").unwrap();
        let manager = ShortcutManager::with_creator(
            desktop.clone(),
            menu,
            temp.path().join("managed.json"),
            FakeCreator,
        );
        let request = ShortcutRequest {
            name: "Game".into(),
            game_path: temp.path().join("game.exe"),
            icon_path: None,
            description: "Creado por Cervus".into(),
        };
        let created = manager.create(ShortcutLocation::Desktop, &request).unwrap();
        assert!(created.is_file());
        let second = manager.create(ShortcutLocation::Desktop, &request).unwrap();
        assert_eq!(created, second);
        manager.remove_for_game(&request.game_path).unwrap();
        assert!(!created.exists());
        assert!(!second.exists());
        assert_eq!(std::fs::read_to_string(foreign).unwrap(), "foreign");
    }

    #[test]
    fn reports_and_removes_locations_independently() {
        let temp = tempfile::tempdir().unwrap();
        let desktop = temp.path().join("Desktop");
        let menu = temp.path().join("Menu");
        let manager = ShortcutManager::with_creator(
            desktop,
            menu,
            temp.path().join("managed.json"),
            FakeCreator,
        );
        let request = ShortcutRequest {
            name: "Game".into(),
            game_path: temp.path().join("game.exe"),
            icon_path: None,
            description: "test".into(),
        };
        manager.create(ShortcutLocation::Desktop, &request).unwrap();
        manager
            .create(ShortcutLocation::StartMenu, &request)
            .unwrap();
        assert!(manager
            .is_created(ShortcutLocation::Desktop, &request.game_path)
            .unwrap());
        assert!(manager
            .is_created(ShortcutLocation::StartMenu, &request.game_path)
            .unwrap());
        manager
            .remove_at(ShortcutLocation::Desktop, &request.game_path)
            .unwrap();
        assert!(!manager
            .is_created(ShortcutLocation::Desktop, &request.game_path)
            .unwrap());
        assert!(manager
            .is_created(ShortcutLocation::StartMenu, &request.game_path)
            .unwrap());
    }

    #[test]
    fn preserves_a_shortcut_replaced_by_the_user() {
        let temp = tempfile::tempdir().unwrap();
        let manager = ShortcutManager::with_creator(
            temp.path().join("Desktop"),
            temp.path().join("Menu"),
            temp.path().join("managed.json"),
            FakeCreator,
        );
        let request = ShortcutRequest {
            name: "Game".into(),
            game_path: temp.path().join("game.exe"),
            icon_path: None,
            description: "Creado por Cervus".into(),
        };
        let path = manager.create(ShortcutLocation::Desktop, &request).unwrap();
        std::fs::write(&path, b"replacement").unwrap();
        manager.remove_for_game(&request.game_path).unwrap();
        assert_eq!(std::fs::read(path).unwrap(), b"replacement");
    }

    #[test]
    fn preserves_identical_replacement_with_different_file_identity() {
        let temp = tempfile::tempdir().unwrap();
        let desktop = temp.path().join("Desktop");
        let manager = ShortcutManager::with_creator(
            desktop.clone(),
            temp.path().join("Menu"),
            temp.path().join("managed.json"),
            FakeCreator,
        );
        let request = ShortcutRequest {
            name: "Game".into(),
            game_path: temp.path().join("game.exe"),
            icon_path: None,
            description: "Creado por Cervus".into(),
        };
        let path = manager.create(ShortcutLocation::Desktop, &request).unwrap();
        let original_identity = identity(&path).unwrap();
        let bytes = std::fs::read(&path).unwrap();
        // Keep the original allocated so this test does not depend on inode reuse.
        std::fs::rename(&path, temp.path().join("original.lnk")).unwrap();
        std::fs::write(&path, &bytes).unwrap();
        assert_ne!(identity(&path).unwrap(), original_identity);

        manager.remove_for_game(&request.game_path).unwrap();
        assert_eq!(std::fs::read(path).unwrap(), bytes);
    }

    #[test]
    fn legacy_manifest_entry_without_identity_is_retained() {
        let temp = tempfile::tempdir().unwrap();
        let desktop = temp.path().join("Desktop");
        std::fs::create_dir_all(&desktop).unwrap();
        let path = desktop.join("Legacy.lnk");
        std::fs::write(&path, b"old shortcut").unwrap();
        let manifest_path = temp.path().join("managed.json");
        std::fs::write(
            &manifest_path,
            serde_json::json!({
                "entries": [{
                    "path": path,
                    "game_path": temp.path().join("game.exe"),
                    "fingerprint": fingerprint(b"old shortcut")
                }]
            })
            .to_string(),
        )
        .unwrap();
        let manager = ShortcutManager::with_creator(
            desktop,
            temp.path().join("Menu"),
            manifest_path,
            FakeCreator,
        );

        manager.remove_managed().unwrap();
        assert_eq!(std::fs::read(path).unwrap(), b"old shortcut");
    }

    #[test]
    fn chooses_another_name_for_foreign_shortcut() {
        let temp = tempfile::tempdir().unwrap();
        let desktop = temp.path().join("Desktop");
        std::fs::create_dir_all(&desktop).unwrap();
        let foreign = desktop.join("Game.lnk");
        std::fs::write(&foreign, b"foreign").unwrap();
        let manager = ShortcutManager::with_creator(
            desktop,
            temp.path().join("Menu"),
            temp.path().join("managed.json"),
            FakeCreator,
        );
        let request = ShortcutRequest {
            name: "Game".into(),
            game_path: temp.path().join("game.exe"),
            icon_path: None,
            description: "Creado por Cervus".into(),
        };
        let created = manager.create(ShortcutLocation::Desktop, &request).unwrap();
        assert_ne!(created, foreign);
        assert_eq!(std::fs::read(foreign).unwrap(), b"foreign");
    }

    #[test]
    fn concurrent_creates_preserve_all_manifest_entries() {
        let temp = tempfile::tempdir().unwrap();
        let desktop = temp.path().join("Desktop");
        let manifest = temp.path().join("managed.json");
        let barrier = std::sync::Arc::new(std::sync::Barrier::new(8));
        let mut workers = Vec::new();
        for index in 0..8 {
            let (desktop, manifest, barrier) = (desktop.clone(), manifest.clone(), barrier.clone());
            let game_path = temp.path().join(format!("game-{index}.exe"));
            workers.push(std::thread::spawn(move || {
                let manager =
                    ShortcutManager::with_creator(desktop, PathBuf::new(), manifest, FakeCreator);
                let request = ShortcutRequest {
                    name: format!("Game {index}"),
                    game_path,
                    icon_path: None,
                    description: "test".into(),
                };
                barrier.wait();
                manager.create(ShortcutLocation::Desktop, &request).unwrap()
            }));
        }
        for worker in workers {
            assert!(worker.join().unwrap().exists());
        }
        let data: Manifest = serde_json::from_slice(&std::fs::read(manifest).unwrap()).unwrap();
        assert_eq!(data.entries.len(), 8);
    }

    struct FailingCreator;
    impl LinkCreator for FailingCreator {
        fn write(&self, path: &Path, _request: &ShortcutRequest) -> Result<(), ShortcutError> {
            std::fs::write(path, b"partial").map_err(|source| ioe(path.to_path_buf(), source))?;
            Err(ShortcutError::Platform("fixture failure".into()))
        }
    }

    #[test]
    fn creator_failure_does_not_publish_or_change_manifest() {
        let temp = tempfile::tempdir().unwrap();
        let desktop = temp.path().join("Desktop");
        std::fs::create_dir_all(&desktop).unwrap();
        let manager = ShortcutManager::with_creator(
            desktop.clone(),
            temp.path().join("Menu"),
            temp.path().join("managed.json"),
            FailingCreator,
        );
        let request = ShortcutRequest {
            name: "Failed".into(),
            game_path: temp.path().join("game.exe"),
            icon_path: None,
            description: "test".into(),
        };
        assert!(manager.create(ShortcutLocation::Desktop, &request).is_err());
        assert_eq!(std::fs::read_dir(desktop).unwrap().count(), 0);
        assert!(!temp.path().join("managed.json").exists());
    }
}
