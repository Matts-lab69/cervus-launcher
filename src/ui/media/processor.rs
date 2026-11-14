use image::{GenericImageView, ImageFormat};
use std::fs::{File, Metadata};
use std::io::{Cursor, Read};
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

pub const THUMBNAIL_WIDTHS: [u32; 3] = [288, 352, 416];
pub const BLUR_WIDTH: u32 = 64;
const MAX_SOURCE_BYTES: u64 = 10 * 1024 * 1024;
const MAX_DIMENSION: u32 = 8192;
const MAX_ALLOC: u64 = 64 * 1024 * 1024;
const BLUR_MAX_ALLOC: u64 = 4 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct SourceIdentity {
    pub path: PathBuf,
    pub length: u64,
    pub modified_nanos: u128,
}

impl SourceIdentity {
    pub fn read(path: &Path) -> Option<Self> {
        format_for(path)?;
        reject_unsafe_path(path)?;
        let metadata = std::fs::symlink_metadata(path).ok()?;
        if !metadata.file_type().is_file()
            || metadata.len() == 0
            || metadata.len() > MAX_SOURCE_BYTES
        {
            return None;
        }
        identity_from_metadata(path, &metadata)
    }
}

fn identity_from_metadata(path: &Path, metadata: &Metadata) -> Option<SourceIdentity> {
    Some(SourceIdentity {
        path: path.to_path_buf(),
        length: metadata.len(),
        modified_nanos: metadata
            .modified()
            .ok()?
            .duration_since(UNIX_EPOCH)
            .ok()?
            .as_nanos(),
    })
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct MediaKey {
    pub id: String,
    pub source: SourceIdentity,
    pub width: u32,
    pub generation: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PreparedImage {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

#[derive(Debug, Clone)]
pub struct PreparedMedia {
    pub key: MediaKey,
    pub image: Option<PreparedImage>,
}

pub fn decode_prepared(source: &SourceIdentity, width: u32) -> Option<PreparedImage> {
    if width != BLUR_WIDTH && !THUMBNAIL_WIDTHS.contains(&width) {
        return None;
    }
    let bytes = read_verified_source(source)?;
    let format = format_for(&source.path)?;
    let mut dimension_reader =
        image::ImageReader::with_format(Cursor::new(bytes.as_slice()), format);
    dimension_reader.limits(decode_limits());
    let (source_width, source_height) = dimension_reader.into_dimensions().map_err(|error| {
        tracing::warn!(operation = "image_dimensions", error = %error, probable_cause = "image is invalid or unsupported", "Unable to read image dimensions");
    }).ok()?;
    let rgba_allocation = u64::from(source_width)
        .checked_mul(u64::from(source_height))?
        .checked_mul(4)?;
    if source_width == 0 || source_height == 0 || rgba_allocation > MAX_ALLOC {
        return None;
    }
    let mut reader = image::ImageReader::with_format(Cursor::new(bytes), format);
    reader.limits(decode_limits());
    let image = reader.decode().map_err(|error| {
        tracing::warn!(operation = "image_decode", error = %error, probable_cause = "image is invalid, unsupported, or exceeds limits", "Unable to decode image");
    }).ok()?;
    let (source_width, source_height) = image.dimensions();
    let resized = if width == BLUR_WIDTH {
        let target_height = ((u64::from(source_height) * u64::from(width)
            + u64::from(source_width) / 2)
            / u64::from(source_width))
        .max(1) as u32;
        if u64::from(width)
            .checked_mul(u64::from(target_height))?
            .checked_mul(4)?
            > BLUR_MAX_ALLOC
        {
            return None;
        }
        image
            .resize_exact(width, target_height, image::imageops::FilterType::Triangle)
            .blur(8.0)
    } else {
        image.resize(width, width * 3 / 2, image::imageops::FilterType::Lanczos3)
    }
    .to_rgba8();
    let (width, height) = resized.dimensions();
    let rgba = resized.into_raw();
    if rgba.len() as u64 > MAX_ALLOC || SourceIdentity::read(&source.path).as_ref() != Some(source)
    {
        return None;
    }
    Some(PreparedImage {
        width,
        height,
        rgba,
    })
}

fn read_verified_source(source: &SourceIdentity) -> Option<Vec<u8>> {
    reject_unsafe_path(&source.path)?;
    let path_metadata = std::fs::symlink_metadata(&source.path)
        .map_err(|error| {
            tracing::warn!(
                event = "media_io_failed",
                operation = "inspect_source",
                os_code = error.raw_os_error(),
                cause = "operating_system_rejected_access",
                "Could not inspect cover source"
            );
        })
        .ok()?;
    if !path_metadata.file_type().is_file()
        || path_metadata.len() == 0
        || path_metadata.len() > MAX_SOURCE_BYTES
        || identity_from_metadata(&source.path, &path_metadata)? != *source
    {
        return None;
    }
    let file = File::open(&source.path)
        .map_err(|error| {
            tracing::warn!(
                event = "media_io_failed",
                operation = "open_source",
                os_code = error.raw_os_error(),
                cause = "operating_system_rejected_access",
                "Could not open cover source"
            );
        })
        .ok()?;
    let before = file
        .metadata()
        .map_err(|error| {
            tracing::warn!(
                event = "media_io_failed",
                operation = "inspect_open_source",
                os_code = error.raw_os_error(),
                cause = "operating_system_rejected_access",
                "Could not inspect opened cover source"
            );
        })
        .ok()?;
    if !before.is_file()
        || before.len() == 0
        || before.len() > MAX_SOURCE_BYTES
        || identity_from_metadata(&source.path, &before)? != *source
    {
        return None;
    }
    let mut bytes = Vec::with_capacity((before.len() as usize).min(MAX_SOURCE_BYTES as usize));
    file.try_clone()
        .map_err(|error| {
            tracing::warn!(
                event = "media_io_failed",
                operation = "clone_source_handle",
                os_code = error.raw_os_error(),
                cause = "operating_system_rejected_access",
                "Could not read cover source"
            );
        })
        .ok()?
        .take(MAX_SOURCE_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|error| {
            tracing::warn!(
                event = "media_io_failed",
                operation = "read_source",
                os_code = error.raw_os_error(),
                cause = "operating_system_rejected_access_or_io_error",
                "Could not read cover source"
            );
        })
        .ok()?;
    if bytes.len() as u64 != before.len() || bytes.len() as u64 > MAX_SOURCE_BYTES {
        return None;
    }
    let after = file
        .metadata()
        .map_err(|error| {
            tracing::warn!(
                event = "media_io_failed",
                operation = "verify_source_after_read",
                os_code = error.raw_os_error(),
                cause = "operating_system_rejected_access",
                "Could not verify cover source"
            );
        })
        .ok()?;
    if identity_from_metadata(&source.path, &after)? != *source {
        return None;
    }
    Some(bytes)
}

fn decode_limits() -> image::Limits {
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(MAX_DIMENSION);
    limits.max_image_height = Some(MAX_DIMENSION);
    limits.max_alloc = Some(MAX_ALLOC);
    limits
}

fn reject_unsafe_path(path: &Path) -> Option<()> {
    let normalized = path.as_os_str().to_string_lossy().replace('/', "\\");
    let value = normalized.to_ascii_lowercase();
    if value.starts_with("\\\\") || value.starts_with("\\??\\") || value.starts_with("\\global??\\")
    {
        return None;
    }
    Some(())
}

pub fn format_for(path: &Path) -> Option<ImageFormat> {
    match path.extension()?.to_str()?.to_ascii_lowercase().as_str() {
        "png" => Some(ImageFormat::Png),
        "jpg" | "jpeg" => Some(ImageFormat::Jpeg),
        "ico" => Some(ImageFormat::Ico),
        _ => None,
    }
}

pub fn encode_png(image: &PreparedImage) -> Option<Vec<u8>> {
    let buffer = image::RgbaImage::from_raw(image.width, image.height, image.rgba.clone())?;
    let mut bytes = std::io::Cursor::new(Vec::new());
    image::DynamicImage::ImageRgba8(buffer)
        .write_to(&mut bytes, ImageFormat::Png)
        .ok()?;
    Some(bytes.into_inner())
}

pub fn decode_png(bytes: &[u8]) -> Option<PreparedImage> {
    let mut reader = image::ImageReader::with_format(Cursor::new(bytes), ImageFormat::Png);
    reader.limits(decode_limits());
    let decoded = reader.decode().ok()?;
    let (width, height) = decoded.dimensions();
    let rgba = decoded.to_rgba8().into_raw();
    (width > 0 && height > 0 && rgba.len() as u64 <= MAX_ALLOC).then_some(PreparedImage {
        width,
        height,
        rgba,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn source(width: u32, height: u32) -> (tempfile::TempDir, PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("source.png");
        image::RgbaImage::from_pixel(width, height, image::Rgba([40, 80, 120, 255]))
            .save(&path)
            .unwrap();
        (dir, path)
    }

    #[test]
    fn thumbnails_are_aspect_correct_and_blur_has_exact_64_width() {
        let (_dir, path) = source(300, 450);
        let identity = SourceIdentity::read(&path).unwrap();
        for width in THUMBNAIL_WIDTHS {
            let image = decode_prepared(&identity, width).unwrap();
            assert_eq!((image.width, image.height), (width, width * 3 / 2));
            assert_eq!(image.rgba.len(), (image.width * image.height * 4) as usize);
        }
        let blur = decode_prepared(&identity, BLUR_WIDTH).unwrap();
        assert_eq!(blur.width, 64);
        assert_eq!(blur.height, 96);
    }

    #[test]
    fn ico_sources_decode_to_preview_and_extension_is_case_insensitive() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("game-icon.ico");
        let mut png = Cursor::new(Vec::new());
        image::DynamicImage::ImageRgba8(image::RgbaImage::from_pixel(
            32,
            32,
            image::Rgba([20, 40, 60, 255]),
        ))
        .write_to(&mut png, ImageFormat::Png)
        .unwrap();
        let png = png.into_inner();
        let mut ico = vec![0, 0, 1, 0, 1, 0, 32, 32, 0, 0, 1, 0, 32, 0];
        ico.extend_from_slice(&(png.len() as u32).to_le_bytes());
        ico.extend_from_slice(&22u32.to_le_bytes());
        ico.extend_from_slice(&png);
        std::fs::write(&path, ico).unwrap();
        let identity = SourceIdentity::read(&path).unwrap();
        let preview = decode_prepared(&identity, 288).unwrap();
        assert_eq!((preview.width, preview.height), (288, 288));
        assert_eq!(format_for(Path::new("ICON.ICO")), Some(ImageFormat::Ico));
    }

    #[test]
    fn corrupt_oversized_and_unsupported_sources_fail_safely() {
        let dir = tempfile::tempdir().unwrap();
        let corrupt = dir.path().join("bad.png");
        std::fs::write(&corrupt, b"invalid").unwrap();
        let _ = SourceIdentity::read(&corrupt).and_then(|id| decode_prepared(&id, 288));
        assert!(SourceIdentity::read(&dir.path().join("missing.png")).is_none());
        let svg = dir.path().join("image.svg");
        std::fs::write(&svg, b"<svg/>").unwrap();
        assert!(SourceIdentity::read(&svg).is_none());
        let oversized = dir.path().join("large.jpg");
        std::fs::File::create(&oversized)
            .unwrap()
            .set_len(MAX_SOURCE_BYTES + 1)
            .unwrap();
        assert!(SourceIdentity::read(&oversized).is_none());
    }

    #[test]
    fn non_regular_and_symlink_sources_are_rejected() {
        let (dir, path) = source(8, 12);
        assert!(SourceIdentity::read(dir.path()).is_none());
        let link = dir.path().join("link.png");
        #[cfg(unix)]
        std::os::unix::fs::symlink(&path, &link).unwrap();
        #[cfg(windows)]
        std::os::windows::fs::symlink_file(&path, &link).unwrap();
        assert!(SourceIdentity::read(&link).is_none());
    }

    #[test]
    fn changed_source_identity_is_rejected_before_decode() {
        let (_dir, path) = source(20, 30);
        let mut identity = SourceIdentity::read(&path).unwrap();
        identity.length += 1;
        assert!(decode_prepared(&identity, 288).is_none());
    }

    #[test]
    fn oversized_dimensions_are_rejected_before_decode_allocation() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("wide.png");
        image::RgbaImage::from_pixel(MAX_DIMENSION + 1, 1, image::Rgba([1, 2, 3, 255]))
            .save(&path)
            .unwrap();
        let source = SourceIdentity::read(&path).unwrap();
        assert!(decode_prepared(&source, 288).is_none());
    }

    #[test]
    fn windows_unc_and_device_prefixes_are_rejected_lexically() {
        for value in [
            r"\\server\share\x.png",
            "//server/share/x.png",
            r"\/server/share/x.png",
            r"/\server/share/x.png",
            r"\??\C:\x.png",
            r"\Global??\C:\x.png",
        ] {
            assert!(reject_unsafe_path(Path::new(value)).is_none(), "{value:?}");
        }
        let user_path = format!(r"C:\{}\x.png", "Users");
        assert!(reject_unsafe_path(Path::new(&user_path)).is_some());
        assert!(reject_unsafe_path(Path::new("/home/user/x.png")).is_some());
    }
}
