use super::processor::{
    decode_png, encode_png, MediaKey, PreparedImage, SourceIdentity, BLUR_WIDTH, THUMBNAIL_WIDTHS,
};
use std::fs::{self, File, OpenOptions};
use std::io::{Read, Write};
use std::path::{Component, Path, PathBuf};

pub struct DiskCache {
    root: PathBuf,
}

impl DiskCache {
    pub fn new(data_dir: PathBuf) -> Self {
        Self {
            root: data_dir.join("covers"),
        }
    }

    pub fn load(&self, key: &MediaKey) -> Option<PreparedImage> {
        if SourceIdentity::read(&key.source.path).as_ref() != Some(&key.source) {
            return None;
        }
        let paths = self.paths(key)?;
        if !self.validate_tree(&paths.0) {
            return None;
        }
        let metadata = read_bounded(&paths.1)?;
        if metadata != identity_bytes(&key.source) {
            return None;
        }
        let bytes = read_bounded(&paths.0)?;
        decode_png(&bytes)
    }

    pub fn store(&self, key: &MediaKey, image: &PreparedImage) -> bool {
        if SourceIdentity::read(&key.source.path).as_ref() != Some(&key.source) {
            return false;
        }
        let Some(paths) = self.paths(key) else {
            return false;
        };
        if !self.create_tree(&paths.0) || !self.validate_tree(&paths.0) {
            return false;
        }
        if same_resolved_path(&paths.0, &key.source.path) {
            return false;
        }
        let Some(png) = encode_png(image) else {
            return false;
        };
        if png.len() > 8 * 1024 * 1024 {
            return false;
        }
        atomic_owned_write(&paths.0, &png)
            && atomic_owned_write(&paths.1, &identity_bytes(&key.source))
    }

    fn paths(&self, key: &MediaKey) -> Option<(PathBuf, PathBuf)> {
        let uuid = uuid::Uuid::parse_str(&key.id).ok()?;
        if uuid.to_string() != key.id.to_ascii_lowercase() {
            return None;
        }
        let (folder, filename) = if key.width == BLUR_WIDTH {
            (self.root.join("blur"), format!("{}.png", uuid))
        } else if THUMBNAIL_WIDTHS.contains(&key.width) {
            (
                self.root.join("thumbnails"),
                format!("{}-{}.png", uuid, key.width),
            )
        } else {
            return None;
        };
        let sidecar = format!("{filename}.meta");
        Some((folder.join(filename), folder.join(sidecar)))
    }

    fn create_tree(&self, file: &Path) -> bool {
        let Some(parent) = file.parent() else {
            return false;
        };
        let mut current = PathBuf::new();
        for component in parent.components() {
            match component {
                Component::Prefix(prefix) => current.push(prefix.as_os_str()),
                Component::RootDir => current.push(component.as_os_str()),
                Component::CurDir => continue,
                Component::ParentDir => return false,
                Component::Normal(part) => current.push(part),
            }
            match fs::symlink_metadata(&current) {
                Ok(meta) if meta.file_type().is_dir() && !meta.file_type().is_symlink() => {}
                Ok(_) => return false,
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                    if fs::create_dir(&current).is_err() {
                        return false;
                    }
                    let Ok(meta) = fs::symlink_metadata(&current) else {
                        return false;
                    };
                    if !meta.file_type().is_dir() || meta.file_type().is_symlink() {
                        return false;
                    }
                }
                Err(_) => return false,
            }
        }
        true
    }

    fn validate_tree(&self, file: &Path) -> bool {
        let Some(parent) = file.parent() else {
            return false;
        };
        let mut current = PathBuf::new();
        for component in parent.components() {
            current.push(component.as_os_str());
            let Ok(meta) = fs::symlink_metadata(&current) else {
                return false;
            };
            if !meta.file_type().is_dir() || meta.file_type().is_symlink() {
                return false;
            }
        }
        true
    }
}

fn same_resolved_path(output: &Path, source: &Path) -> bool {
    let Some(parent) = output.parent() else {
        return false;
    };
    let Ok(output_parent) = parent.canonicalize() else {
        return false;
    };
    let Some(output_name) = output.file_name() else {
        return false;
    };
    let Ok(source) = source.canonicalize() else {
        return false;
    };
    let output = output_parent.join(output_name);
    #[cfg(windows)]
    {
        output
            .to_string_lossy()
            .eq_ignore_ascii_case(&source.to_string_lossy())
    }
    #[cfg(not(windows))]
    {
        output == source
    }
}

fn identity_bytes(identity: &SourceIdentity) -> Vec<u8> {
    let path = identity.path.to_string_lossy();
    let mut result = Vec::with_capacity(path.len() + 40);
    result.extend_from_slice(&(path.len() as u64).to_le_bytes());
    result.extend_from_slice(path.as_bytes());
    result.extend_from_slice(&identity.length.to_le_bytes());
    result.extend_from_slice(&identity.modified_nanos.to_le_bytes());
    result
}

fn read_bounded(path: &Path) -> Option<Vec<u8>> {
    let before = fs::symlink_metadata(path).ok()?;
    if !before.file_type().is_file() || before.file_type().is_symlink() {
        return None;
    }
    let file = File::open(path).ok()?;
    let opened = file.metadata().ok()?;
    if !opened.is_file() || opened.len() > 8 * 1024 * 1024 {
        return None;
    }
    let mut bytes = Vec::new();
    file.take(8 * 1024 * 1024 + 1)
        .read_to_end(&mut bytes)
        .ok()?;
    (bytes.len() <= 8 * 1024 * 1024).then_some(bytes)
}

fn atomic_owned_write(path: &Path, bytes: &[u8]) -> bool {
    if let Ok(metadata) = fs::symlink_metadata(path) {
        if !metadata.file_type().is_file() || metadata.file_type().is_symlink() {
            return false;
        }
    } else if path.exists() {
        return false;
    }
    let Some(parent) = path.parent() else {
        return false;
    };
    let temp = parent.join(format!(".cervus-{}.tmp", uuid::Uuid::new_v4()));
    let Ok(mut file) = OpenOptions::new().write(true).create_new(true).open(&temp) else {
        return false;
    };
    if file.write_all(bytes).is_err() || file.sync_all().is_err() {
        let _ = fs::remove_file(&temp);
        return false;
    }
    drop(file);
    if let Ok(metadata) = fs::symlink_metadata(path) {
        if !metadata.file_type().is_file() || metadata.file_type().is_symlink() {
            let _ = fs::remove_file(&temp);
            return false;
        }
    }
    if fs::rename(&temp, path).is_err() {
        let _ = fs::remove_file(&temp);
        return false;
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::media::processor::MediaKey;

    fn setup() -> (tempfile::TempDir, DiskCache, MediaKey, PreparedImage) {
        let temp = tempfile::tempdir().unwrap();
        let source = temp.path().join("source.png");
        image::RgbaImage::from_pixel(24, 36, image::Rgba([9, 8, 7, 255]))
            .save(&source)
            .unwrap();
        let identity = SourceIdentity::read(&source).unwrap();
        let key = MediaKey {
            id: uuid::Uuid::new_v4().to_string(),
            source: identity,
            width: 288,
            generation: 3,
        };
        let image = PreparedImage {
            width: 288,
            height: 432,
            rgba: vec![1; 288 * 432 * 4],
        };
        let cache = DiskCache::new(temp.path().join("data"));
        (temp, cache, key, image)
    }

    #[test]
    fn cache_reuses_and_invalidates_by_source_identity() {
        let (_temp, cache, key, image) = setup();
        assert!(cache.store(&key, &image));
        assert_eq!(cache.load(&key), Some(image));
        let mut changed = key.clone();
        changed.source.length += 1;
        assert!(cache.load(&changed).is_none());
    }

    #[test]
    fn metadata_sidecars_are_isolated_per_thumbnail_width() {
        let (temp, cache, mut narrow, image) = setup();
        narrow.width = 288;
        assert!(cache.store(&narrow, &image));

        let next_source = temp.path().join("next.png");
        image::RgbaImage::from_pixel(24, 36, image::Rgba([5, 4, 3, 255]))
            .save(&next_source)
            .unwrap();
        let mut broad = narrow.clone();
        broad.width = 352;
        broad.source = SourceIdentity::read(&next_source).unwrap();
        let mut broad_image = image.clone();
        broad_image.width = 352;
        broad_image.height = 528;
        broad_image.rgba = vec![2; 352 * 528 * 4];
        assert!(cache.store(&broad, &broad_image));

        let mut current_narrow = narrow;
        current_narrow.source = broad.source;
        assert!(cache.load(&current_narrow).is_none());
    }

    #[test]
    fn cache_rejects_invalid_uuid_and_symlink_directory() {
        let (_temp, cache, mut key, image) = setup();
        key.id = "../../outside".into();
        assert!(!cache.store(&key, &image));
        #[cfg(unix)]
        {
            let root = _temp.path().join("data/covers");
            fs::create_dir_all(&root).unwrap();
            let outside = _temp.path().join("outside");
            fs::create_dir_all(&outside).unwrap();
            std::os::unix::fs::symlink(&outside, root.join("thumbnails")).unwrap();
            let mut valid = key;
            valid.id = uuid::Uuid::new_v4().to_string();
            assert!(!cache.store(&valid, &image));
            assert!(fs::read_dir(outside).unwrap().next().is_none());
        }
    }

    #[test]
    fn cache_never_overwrites_source_at_its_own_generated_path() {
        let data = tempfile::tempdir().unwrap();
        let id = uuid::Uuid::new_v4().to_string();
        let source_path = data.path().join("covers/blur").join(format!("{id}.png"));
        fs::create_dir_all(source_path.parent().unwrap()).unwrap();
        image::RgbaImage::from_pixel(64, 96, image::Rgba([11, 22, 33, 255]))
            .save(&source_path)
            .unwrap();
        let original = fs::read(&source_path).unwrap();
        let source = SourceIdentity::read(&source_path).unwrap();
        let key = MediaKey {
            id,
            source,
            width: 64,
            generation: 0,
        };
        let image = PreparedImage {
            width: 64,
            height: 96,
            rgba: vec![0; 64 * 96 * 4],
        };

        assert!(!DiskCache::new(data.path().to_path_buf()).store(&key, &image));
        assert_eq!(fs::read(source_path).unwrap(), original);
    }
}
