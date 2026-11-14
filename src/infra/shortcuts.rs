//! Desktop and Start Menu shortcut management.
//!
//! Integration: expose this module from `infra/mod.rs`. Windows bindings need
//! `Win32_System_Com`, `Win32_UI_Shell`, `Win32_Foundation`, and
//! `Win32_System_Ole` enabled on the existing `windows-sys` dependency.

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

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
                    if !entry.fingerprint.is_empty() && fingerprint(&bytes) == entry.fingerprint {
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
        self.creator.write(&temp, request)?;
        let fingerprint =
            fingerprint(&std::fs::read(&temp).map_err(|source| ioe(temp.clone(), source))?);
        // rename is same-volume and does not replace an existing destination on Windows.
        if let Err(source) = std::fs::rename(&temp, &path) {
            let _ = std::fs::remove_file(&temp);
            return Err(ioe(path, source));
        }
        manifest.entries.retain(|entry| entry.path != path);
        manifest.entries.push(ManifestEntry {
            path: path.clone(),
            game_path: request.game_path.clone(),
            fingerprint,
        });
        if let Err(error) = self.write_manifest(&manifest) {
            let _ = std::fs::remove_file(&path);
            return Err(error);
        }
        Ok(path)
    }

    /// Removes only paths recorded in the ownership manifest.
    pub fn remove_managed(&self) -> Result<(), ShortcutError> {
        let mut manifest = self.read_manifest()?;
        let mut retained = Vec::new();
        for entry in manifest.entries {
            if entry.path.starts_with(&self.desktop) || entry.path.starts_with(&self.start_menu) {
                match std::fs::read(&entry.path) {
                    Ok(bytes)
                        if !entry.fingerprint.is_empty()
                            && fingerprint(&bytes) == entry.fingerprint => {}
                    Ok(_) => {
                        retained.push(entry);
                        continue;
                    }
                    Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
                    Err(source) => return Err(ioe(entry.path, source)),
                }
                match std::fs::remove_file(&entry.path) {
                    Ok(()) => (),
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
        let mut manifest = self.read_manifest()?;
        let mut retained = Vec::new();
        for entry in manifest.entries {
            if entry.game_path == game_path
                && (entry.path.starts_with(&self.desktop)
                    || entry.path.starts_with(&self.start_menu))
            {
                match std::fs::read(&entry.path) {
                    Ok(bytes)
                        if !entry.fingerprint.is_empty()
                            && fingerprint(&bytes) == entry.fingerprint => {}
                    Ok(_) => {
                        retained.push(entry);
                        continue;
                    }
                    Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
                    Err(source) => return Err(ioe(entry.path, source)),
                }
                match std::fs::remove_file(&entry.path) {
                    Ok(()) => (),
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

#[cfg(windows)]
mod windows {
    use super::*;
    use std::{ffi::c_void, os::windows::ffi::OsStrExt, ptr};
    use windows_sys::core::HRESULT;
    use windows_sys::Win32::{Foundation::*, System::Com::*, UI::Shell::*};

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
}
