//! Artwork discovery for Windows games.
//!
//! Call [`search`] from a worker thread. Artwork is discovered from SteamGridDB and Lutris;
//! downloads are HTTPS-only and never replace an existing destination.

use serde::Deserialize;
#[cfg(test)]
use std::cmp::Ordering;
use std::env;
use std::path::Path;

const API_ROOT: &str = "https://www.steamgriddb.com/api/v2";
const LUTRIS_API_ROOT: &str = "https://lutris.net/api/games?search=";
const MAX_ARTWORK_BYTES: usize = 16 * 1024 * 1024;
#[cfg(windows)]
const SGDB_HOST: &str = "www.steamgriddb.com";
#[cfg(windows)]
const MAX_RESPONSE_BYTES: usize = 4 * 1024 * 1024;
#[cfg(windows)]
const CONNECT_TIMEOUT_MS: u32 = 5_000;
#[cfg(windows)]
const RECEIVE_TIMEOUT_MS: u32 = 10_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ArtworkKind {
    Grid,
    Hero,
    Icon,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Artwork {
    pub kind: ArtworkKind,
    pub url: String,
    pub score: i32,
    pub width: u32,
    pub height: u32,
}

#[derive(Debug)]
pub enum ArtworkError {
    MissingApiKey,
    InvalidResponse,
    Http(String),
    Api(String),
}

#[derive(Deserialize)]
struct Envelope<T> {
    success: bool,
    data: T,
}
#[derive(Deserialize)]
struct Game {
    id: u64,
    name: String,
}
#[derive(Deserialize)]
struct Image {
    url: String,
    #[serde(default)]
    width: u32,
    #[serde(default)]
    height: u32,
    #[serde(default)]
    score: i32,
    #[serde(default)]
    nsfw: bool,
    #[serde(default)]
    humor: bool,
}
#[derive(Deserialize)]
struct LutrisGame {
    name: String,
    coverart: Option<String>,
    banner_url: Option<String>,
    icon_url: Option<String>,
}
#[derive(Deserialize)]
struct LutrisResponse {
    results: Vec<LutrisGame>,
}

/// Searches SGDB when a key is available, then fills missing kinds from Lutris.
/// API keys are resolved in order: explicit argument, key file, environment,
/// then compile-time environment.
pub fn search(game_name: &str, key: Option<&str>) -> Result<Vec<Artwork>, ArtworkError> {
    search_with_key_file(game_name, key, None)
}

/// Searches using an optional private local key file before environment and build keys.
/// The file is expected to contain only the key; its contents are never logged.
pub fn search_with_key_file(
    game_name: &str,
    key: Option<&str>,
    key_file: Option<&Path>,
) -> Result<Vec<Artwork>, ArtworkError> {
    let name = game_name.trim();
    if name.is_empty() {
        return Ok(Vec::new());
    }
    let key = key
        .filter(|v| !v.trim().is_empty())
        .map(str::to_owned)
        .or_else(|| key_file.and_then(read_key_file))
        .or_else(default_key_file)
        .or_else(|| {
            env::var("CERVUS_SGDB_KEY")
                .ok()
                .filter(|v| !v.trim().is_empty())
        })
        .or_else(|| {
            option_env!("CERVUS_SGDB_KEY")
                .filter(|v| !v.trim().is_empty())
                .map(str::to_owned)
        });
    let (mut found, sgdb_error) = match key {
        Some(key) => match search_with(name, &key) {
            Ok(found) => (found, None),
            Err(error) => (Vec::new(), Some(error)),
        },
        None => (Vec::new(), None),
    };
    let missing = missing_kinds(&found);
    if !missing.is_empty() {
        match lutris_fallback(name, &missing) {
            Ok(lutris) => {
                found.extend(lutris);
                if found.is_empty() {
                    if let Some(error) = sgdb_error {
                        return Err(error);
                    }
                }
            }
            Err(error) if found.is_empty() => return Err(error),
            Err(_) => {}
        }
    }
    Ok(found)
}

fn missing_kinds(found: &[Artwork]) -> Vec<ArtworkKind> {
    [ArtworkKind::Grid, ArtworkKind::Hero, ArtworkKind::Icon]
        .into_iter()
        .filter(|kind| !found.iter().any(|item| item.kind == *kind))
        .collect()
}

fn lutris_fallback(name: &str, missing: &[ArtworkKind]) -> Result<Vec<Artwork>, ArtworkError> {
    let bytes = request(
        &format!("{LUTRIS_API_ROOT}{}", encode_component(name)),
        None,
    )?;
    let response: LutrisResponse = parse(&bytes)?;
    let Some(game) = response.results.into_iter().max_by(|a, b| {
        exact_name(&a.name, name)
            .cmp(&exact_name(&b.name, name))
            .then_with(|| b.name.len().cmp(&a.name.len()))
    }) else {
        return Ok(Vec::new());
    };
    Ok(missing
        .iter()
        .filter_map(|kind| {
            let url = match kind {
                ArtworkKind::Grid => game.coverart.as_deref(),
                ArtworkKind::Hero => game.banner_url.as_deref(),
                ArtworkKind::Icon => game.icon_url.as_deref(),
            }?;
            is_lutris_art_url(url).then(|| Artwork {
                kind: *kind,
                url: url.to_owned(),
                score: 0,
                width: 0,
                height: 0,
            })
        })
        .collect())
}

fn is_lutris_art_url(url: &str) -> bool {
    url.strip_prefix("https://")
        .and_then(|rest| rest.split_once('/'))
        .is_some_and(|(host, path)| host == "lutris.net" && !path.is_empty() && url.len() < 4096)
}

/// Downloads a discovered image to a new file. Existing files are never overwritten.
pub fn download(artwork: &Artwork, destination: &Path) -> Result<(), ArtworkError> {
    let bytes = download_bytes(artwork)?;
    use std::io::Write;
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(destination)
        .map_err(|error| ArtworkError::Http(error.to_string()))?;
    file.write_all(&bytes)
        .map_err(|error| ArtworkError::Http(error.to_string()))
}

/// Fetches bounded image bytes without writing to a caller-chosen path.
pub fn download_bytes(artwork: &Artwork) -> Result<Vec<u8>, ArtworkError> {
    if !is_lutris_art_url(&artwork.url) && !is_sgdb_image_url(&artwork.url) {
        return Err(ArtworkError::Http("Untrusted artwork URL".into()));
    }
    let bytes = request(&artwork.url, None)?;
    if bytes.is_empty() || bytes.len() > MAX_ARTWORK_BYTES {
        return Err(ArtworkError::Http("Artwork image size is invalid".into()));
    }
    Ok(bytes)
}

fn is_sgdb_image_url(url: &str) -> bool {
    url.strip_prefix("https://")
        .and_then(|rest| rest.split_once('/'))
        .is_some_and(|(host, path)| {
            matches!(
                host,
                "www.steamgriddb.com" | "cdn2.steamgriddb.com" | "cdn.steamgriddb.com"
            ) && !path.is_empty()
                && url.len() < 4096
        })
}

#[cfg(windows)]
fn default_key_file() -> Option<String> {
    let dirs = directories::BaseDirs::new()?;
    read_key_file(&dirs.config_dir().join("cervus").join("steamgriddb.key"))
}

#[cfg(not(windows))]
fn default_key_file() -> Option<String> {
    None
}

fn read_key_file(path: &Path) -> Option<String> {
    use std::io::Read;
    let mut value = String::new();
    std::fs::File::open(path)
        .ok()?
        .take(514)
        .read_to_string(&mut value)
        .ok()?;
    let value = value.trim();
    (!value.is_empty() && value.len() <= 512 && !value.chars().any(|c| matches!(c, '\r' | '\n')))
        .then(|| value.to_owned())
}

fn search_with(name: &str, key: &str) -> Result<Vec<Artwork>, ArtworkError> {
    let response = request(
        &format!("{API_ROOT}/search/autocomplete/{}", encode_component(name)),
        Some(key),
    )?;
    let games: Envelope<Vec<Game>> = parse(&response)?;
    if !games.success {
        return Err(ArtworkError::Api("SteamGridDB rejected the search".into()));
    }
    let Some(game) = games.data.into_iter().max_by(|a, b| {
        exact_name(&a.name, name)
            .cmp(&exact_name(&b.name, name))
            .then_with(|| b.name.len().cmp(&a.name.len()))
    }) else {
        return Ok(Vec::new());
    };
    let mut result = Vec::new();
    let mut endpoint_error = None;
    for (kind, endpoint) in [
        (ArtworkKind::Grid, "grids"),
        (ArtworkKind::Hero, "heroes"),
        (ArtworkKind::Icon, "icons"),
    ] {
        let bytes = match request(
            &format!("{API_ROOT}/{endpoint}/game/{}", game.id),
            Some(key),
        ) {
            Ok(bytes) => bytes,
            Err(error) => {
                endpoint_error = Some(error);
                continue;
            }
        };
        let envelope: Envelope<Vec<Image>> = match parse(&bytes) {
            Ok(envelope) => envelope,
            Err(error) => {
                endpoint_error = Some(error);
                continue;
            }
        };
        if !envelope.success {
            continue;
        }
        if let Some(image) = envelope
            .data
            .into_iter()
            .filter(|i| !i.nsfw && !i.humor && i.url.starts_with("https://") && i.url.len() < 4096)
            .max_by(|a, b| image_rank(a, kind).cmp(&image_rank(b, kind)))
        {
            result.push(Artwork {
                kind,
                url: image.url,
                score: image.score,
                width: image.width,
                height: image.height,
            });
        }
    }
    if result.is_empty() {
        if let Some(error) = endpoint_error {
            return Err(error);
        }
    }
    Ok(result)
}

fn exact_name(a: &str, b: &str) -> bool {
    a.trim().eq_ignore_ascii_case(b.trim())
}
fn image_rank(i: &Image, kind: ArtworkKind) -> (bool, i32, u64) {
    let shape = match kind {
        ArtworkKind::Grid => i.width == 600 && i.height == 900,
        ArtworkKind::Hero => i.width > i.height,
        ArtworkKind::Icon => i.width == i.height,
    };
    (shape, i.score, u64::from(i.width) * u64::from(i.height))
}
fn parse<T: for<'de> Deserialize<'de>>(bytes: &[u8]) -> Result<T, ArtworkError> {
    serde_json::from_slice(bytes).map_err(|_| ArtworkError::InvalidResponse)
}
fn encode_component(value: &str) -> String {
    let mut out = String::new();
    for b in value.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(char::from(b));
        } else {
            use std::fmt::Write;
            let _ = write!(out, "%{b:02X}");
        }
    }
    out
}

#[cfg(windows)]
fn request(url: &str, key: Option<&str>) -> Result<Vec<u8>, ArtworkError> {
    winhttp::request(url, key)
}
#[cfg(not(windows))]
fn request(_: &str, _: Option<&str>) -> Result<Vec<u8>, ArtworkError> {
    Err(ArtworkError::Http(
        "SteamGridDB artwork lookup is supported on Windows only".into(),
    ))
}

#[cfg(windows)]
mod winhttp {
    use super::*;
    use std::{ffi::c_void, ptr};
    use windows_sys::Win32::Foundation::GetLastError;
    use windows_sys::Win32::Networking::WinHttp::*;

    struct Handle(*mut c_void);
    impl Drop for Handle {
        fn drop(&mut self) {
            unsafe {
                WinHttpCloseHandle(self.0);
            }
        }
    }
    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(Some(0)).collect()
    }
    fn fail() -> ArtworkError {
        ArtworkError::Http(format!("WinHTTP request failed ({})", unsafe {
            GetLastError()
        }))
    }
    pub(super) fn request(url: &str, key: Option<&str>) -> Result<Vec<u8>, ArtworkError> {
        let parsed = url
            .strip_prefix("https://")
            .ok_or_else(|| ArtworkError::Http("HTTPS required".into()))?;
        let (host, path) = parsed
            .split_once('/')
            .ok_or_else(|| ArtworkError::Http("Invalid endpoint".into()))?;
        let response_limit = if path.starts_with("api/") {
            MAX_RESPONSE_BYTES
        } else {
            MAX_ARTWORK_BYTES
        };
        let trusted = matches!(
            host,
            SGDB_HOST | "cdn2.steamgriddb.com" | "cdn.steamgriddb.com" | "lutris.net"
        );
        if !trusted || (key.is_some() && host != SGDB_HOST) {
            return Err(ArtworkError::Http("Untrusted endpoint".into()));
        }
        let agent = wide("Cervus artwork lookup");
        let session = unsafe {
            WinHttpOpen(
                agent.as_ptr(),
                WINHTTP_ACCESS_TYPE_DEFAULT_PROXY,
                ptr::null(),
                ptr::null(),
                0,
            )
        };
        if session.is_null() {
            return Err(fail());
        }
        let session = Handle(session);
        unsafe {
            WinHttpSetTimeouts(
                session.0,
                CONNECT_TIMEOUT_MS as i32,
                CONNECT_TIMEOUT_MS as i32,
                RECEIVE_TIMEOUT_MS as i32,
                RECEIVE_TIMEOUT_MS as i32,
            );
        }
        let host = wide(host);
        let connection =
            unsafe { WinHttpConnect(session.0, host.as_ptr(), INTERNET_DEFAULT_HTTPS_PORT, 0) };
        if connection.is_null() {
            return Err(fail());
        }
        let connection = Handle(connection);
        let path = wide(&format!("/{path}"));
        let get = wide("GET");
        let request = unsafe {
            WinHttpOpenRequest(
                connection.0,
                get.as_ptr(),
                path.as_ptr(),
                ptr::null(),
                ptr::null(),
                ptr::null(),
                WINHTTP_FLAG_SECURE,
            )
        };
        if request.is_null() {
            return Err(fail());
        }
        let request = Handle(request);
        if unsafe {
            WinHttpSetOption(
                request.0,
                WINHTTP_OPTION_DISABLE_FEATURE,
                &(WINHTTP_DISABLE_REDIRECTS as u32) as *const _ as *const c_void,
                std::mem::size_of::<u32>() as u32,
            )
        } == 0
        {
            return Err(fail());
        }
        let header_text = match key {
            Some(key) => format!("Authorization: Bearer {key}\r\nAccept: application/json\r\n"),
            None => "Accept: */*\r\n".to_owned(),
        };
        let headers = wide(&header_text);
        if unsafe {
            WinHttpSendRequest(
                request.0,
                headers.as_ptr(),
                u32::MAX,
                ptr::null_mut(),
                0,
                0,
                0,
            )
        } == 0
            || unsafe { WinHttpReceiveResponse(request.0, ptr::null_mut()) } == 0
        {
            return Err(fail());
        }
        let mut status = 0u32;
        let mut size = std::mem::size_of::<u32>() as u32;
        if unsafe {
            WinHttpQueryHeaders(
                request.0,
                WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
                ptr::null(),
                &mut status as *mut _ as *mut c_void,
                &mut size,
                ptr::null_mut(),
            )
        } == 0
        {
            return Err(fail());
        }
        if !(200..300).contains(&status) {
            return Err(ArtworkError::Http(format!(
                "SteamGridDB returned HTTP {status}"
            )));
        }
        let mut out = Vec::new();
        loop {
            let mut available = 0u32;
            if unsafe { WinHttpQueryDataAvailable(request.0, &mut available) } == 0 {
                return Err(fail());
            }
            if available == 0 {
                break;
            }
            if out.len().saturating_add(available as usize) > response_limit {
                return Err(ArtworkError::Http(
                    "Artwork response exceeded size limit".into(),
                ));
            }
            let start = out.len();
            out.resize(start + available as usize, 0);
            let mut read = 0u32;
            if unsafe {
                WinHttpReadData(
                    request.0,
                    out[start..].as_mut_ptr() as *mut c_void,
                    available,
                    &mut read,
                )
            } == 0
            {
                return Err(fail());
            }
            out.truncate(start + read as usize);
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn url_component_is_encoded() {
        assert_eq!(encode_component("A B/C"), "A%20B%2FC");
    }
    #[test]
    fn blank_name_has_no_results() {
        assert!(search("  ", Some("key")).unwrap().is_empty());
    }
    #[test]
    fn exact_match_beats_fuzzy_name() {
        assert!(exact_name("Game", "game"));
        assert!(!exact_name("Game Deluxe", "game"));
    }

    #[test]
    fn lutris_results_map_only_requested_missing_kinds() {
        let response: LutrisResponse = parse(br#"{"results":[{"name":"Game","coverart":"https://lutris.net/games/cover.png","banner_url":"https://lutris.net/games/banner.jpg","icon_url":"https://lutris.net/games/icon.png"}]}"#).unwrap();
        let game = response.results.into_iter().next().unwrap();
        assert_eq!(game.name, "Game");
        assert!(is_lutris_art_url(game.coverart.as_deref().unwrap()));
        assert_eq!(
            missing_kinds(&[Artwork {
                kind: ArtworkKind::Grid,
                url: "https://example.invalid/cover.png".into(),
                score: 1,
                width: 600,
                height: 900,
            }]),
            vec![ArtworkKind::Hero, ArtworkKind::Icon]
        );
    }

    #[test]
    fn lutris_image_url_requires_exact_https_host() {
        assert!(is_lutris_art_url("https://lutris.net/art.png"));
        assert!(!is_lutris_art_url("http://lutris.net/art.png"));
        assert!(!is_lutris_art_url(
            "https://lutris.net.evil.invalid/art.png"
        ));
        assert!(!is_lutris_art_url(concat!(
            "https://lutris.net",
            "@",
            "evil.invalid/art.png"
        )));
    }

    #[test]
    fn local_key_file_is_trimmed_and_rejects_multiline_values() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("sgdb-key");
        std::fs::write(&path, "  secret-value\n").unwrap();
        assert_eq!(read_key_file(&path).as_deref(), Some("secret-value"));
        std::fs::write(&path, "one\ntwo").unwrap();
        assert_eq!(read_key_file(&path), None);
    }
    #[test]
    fn aspect_score_prefers_expected_art() {
        let grid = Image {
            url: "https://x".into(),
            width: 600,
            height: 900,
            score: 0,
            nsfw: false,
            humor: false,
        };
        assert_eq!(
            image_rank(&grid, ArtworkKind::Grid).cmp(&image_rank(&grid, ArtworkKind::Hero)),
            Ordering::Greater
        );
    }
}
