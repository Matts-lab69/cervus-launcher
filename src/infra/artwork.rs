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

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArtworkGameCandidate {
    pub id: u64,
    pub name: String,
}

#[derive(Debug)]
pub enum ArtworkError {
    Cancelled,
    RateLimited,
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

type ArtworkRequester<'a> = dyn Fn(
        &str,
        Option<&str>,
        &crate::infra::artwork_winhttp_async::Cancellation,
    ) -> Result<Vec<u8>, ArtworkError>
    + 'a;

/// Searches SGDB when a key is available, then fills missing kinds from Lutris.
/// API keys are resolved in order: explicit argument, key file, environment,
/// then the process environment. Keys are never embedded into the executable.
pub fn search(game_name: &str, key: Option<&str>) -> Result<Vec<Artwork>, ArtworkError> {
    search_with_key_file(game_name, key, None)
}

/// Searches artwork using a caller-owned cancellation token.
pub fn search_with_cancellation(
    game_name: &str,
    key: Option<&str>,
    cancellation: &crate::infra::artwork_winhttp_async::Cancellation,
) -> Result<Vec<Artwork>, ArtworkError> {
    search_with_key_file_and_cancellation(game_name, key, None, cancellation)
}

/// Returns every valid SGDB autocomplete game match for an explicit manual selection flow.
pub fn search_games_with_cancellation(
    game_name: &str,
    key: Option<&str>,
    cancellation: &crate::infra::artwork_winhttp_async::Cancellation,
) -> Result<Vec<ArtworkGameCandidate>, ArtworkError> {
    let Some(key) = resolve_key(key, None) else {
        return Err(ArtworkError::MissingApiKey);
    };
    search_games_using(game_name, &key, cancellation, &request)
}

/// Returns all safe grid images for the explicitly selected SGDB game id.
pub fn search_grids_for_game_with_cancellation(
    game_id: u64,
    key: Option<&str>,
    cancellation: &crate::infra::artwork_winhttp_async::Cancellation,
) -> Result<Vec<Artwork>, ArtworkError> {
    let Some(key) = resolve_key(key, None) else {
        return Err(ArtworkError::MissingApiKey);
    };
    search_grids_using(game_id, &key, cancellation, &request)
}

fn resolve_key(key: Option<&str>, key_file: Option<&Path>) -> Option<String> {
    key.filter(|value| !value.trim().is_empty())
        .map(str::to_owned)
        .or_else(|| key_file.and_then(read_key_file))
        .or_else(default_key_file)
        .or_else(|| {
            env::var("CERVUS_SGDB_KEY")
                .ok()
                .filter(|value| !value.trim().is_empty())
        })
}

fn search_games_using(
    name: &str,
    key: &str,
    cancellation: &crate::infra::artwork_winhttp_async::Cancellation,
    requester: &ArtworkRequester<'_>,
) -> Result<Vec<ArtworkGameCandidate>, ArtworkError> {
    if cancellation.is_cancelled() {
        return Err(ArtworkError::Cancelled);
    }
    let name = name.trim();
    if name.is_empty() {
        return Ok(Vec::new());
    }
    let bytes = invoke_request(
        requester,
        &format!("{API_ROOT}/search/autocomplete/{}", encode_component(name)),
        Some(key),
        cancellation,
    )?;
    let response: Envelope<Vec<Game>> = parse(&bytes)?;
    if !response.success {
        return Err(ArtworkError::Api("SteamGridDB rejected the search".into()));
    }
    Ok(response
        .data
        .into_iter()
        .map(|game| ArtworkGameCandidate {
            id: game.id,
            name: game.name,
        })
        .collect())
}

fn search_grids_using(
    game_id: u64,
    key: &str,
    cancellation: &crate::infra::artwork_winhttp_async::Cancellation,
    requester: &ArtworkRequester<'_>,
) -> Result<Vec<Artwork>, ArtworkError> {
    if cancellation.is_cancelled() {
        return Err(ArtworkError::Cancelled);
    }
    let bytes = invoke_request(
        requester,
        &format!("{API_ROOT}/grids/game/{game_id}"),
        Some(key),
        cancellation,
    )?;
    let response: Envelope<Vec<Image>> = parse(&bytes)?;
    if !response.success {
        return Err(ArtworkError::Api(
            "SteamGridDB rejected the grid lookup".into(),
        ));
    }
    let mut images: Vec<Image> = response
        .data
        .into_iter()
        .filter(|image| !image.nsfw && !image.humor && is_sgdb_image_url(&image.url))
        .collect();
    images.sort_by_key(|image| std::cmp::Reverse(image_rank(image, ArtworkKind::Grid)));
    let mut urls = std::collections::HashSet::new();
    Ok(images
        .into_iter()
        .filter(|image| urls.insert(image.url.clone()))
        .map(|image| Artwork {
            kind: ArtworkKind::Grid,
            url: image.url,
            score: image.score,
            width: image.width,
            height: image.height,
        })
        .collect())
}

/// Searches using an optional private local key file before environment and build keys.
/// The file is expected to contain only the key; its contents are never logged.
pub fn search_with_key_file(
    game_name: &str,
    key: Option<&str>,
    key_file: Option<&Path>,
) -> Result<Vec<Artwork>, ArtworkError> {
    search_with_key_file_and_cancellation(
        game_name,
        key,
        key_file,
        &crate::infra::artwork_winhttp_async::Cancellation::default(),
    )
}

/// Searches using a private key file and propagates cancellation to every request.
pub fn search_with_key_file_and_cancellation(
    game_name: &str,
    key: Option<&str>,
    key_file: Option<&Path>,
    cancellation: &crate::infra::artwork_winhttp_async::Cancellation,
) -> Result<Vec<Artwork>, ArtworkError> {
    search_using(game_name, key, key_file, cancellation, &request)
}

fn search_using(
    game_name: &str,
    key: Option<&str>,
    key_file: Option<&Path>,
    cancellation: &crate::infra::artwork_winhttp_async::Cancellation,
    requester: &ArtworkRequester<'_>,
) -> Result<Vec<Artwork>, ArtworkError> {
    if cancellation.is_cancelled() {
        return Err(ArtworkError::Cancelled);
    }
    let name = game_name.trim();
    if name.is_empty() {
        return Ok(Vec::new());
    }
    let key = resolve_key(key, key_file);
    let (mut found, sgdb_error) = match key {
        Some(key) => match search_with_using(name, &key, cancellation, requester) {
            Ok(found) => (found, None),
            Err(error @ ArtworkError::Cancelled) => return Err(error),
            Err(error) => (Vec::new(), Some(error)),
        },
        None => (Vec::new(), None),
    };
    let missing = missing_kinds(&found);
    if !missing.is_empty() {
        match lutris_fallback_using(name, &missing, cancellation, requester) {
            Ok(lutris) => {
                found.extend(lutris);
                if found.is_empty() {
                    if let Some(error) = sgdb_error {
                        return Err(error);
                    }
                }
            }
            Err(error @ ArtworkError::Cancelled) => return Err(error),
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

fn lutris_fallback_using(
    name: &str,
    missing: &[ArtworkKind],
    cancellation: &crate::infra::artwork_winhttp_async::Cancellation,
    requester: &ArtworkRequester<'_>,
) -> Result<Vec<Artwork>, ArtworkError> {
    let bytes = invoke_request(
        requester,
        &format!("{LUTRIS_API_ROOT}{}", encode_component(name)),
        None,
        cancellation,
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

/// Downloads artwork to a new file and propagates the caller's cancellation token.
pub fn download_with_cancellation(
    artwork: &Artwork,
    destination: &Path,
    cancellation: &crate::infra::artwork_winhttp_async::Cancellation,
) -> Result<(), ArtworkError> {
    let bytes = download_bytes_with_cancellation(artwork, cancellation)?;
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
    download_bytes_with_cancellation(
        artwork,
        &crate::infra::artwork_winhttp_async::Cancellation::default(),
    )
}

/// Fetches bounded image bytes with caller-controlled cancellation.
pub fn download_bytes_with_cancellation(
    artwork: &Artwork,
    cancellation: &crate::infra::artwork_winhttp_async::Cancellation,
) -> Result<Vec<u8>, ArtworkError> {
    download_bytes_using(artwork, cancellation, &request)
}

fn download_bytes_using(
    artwork: &Artwork,
    cancellation: &crate::infra::artwork_winhttp_async::Cancellation,
    requester: &ArtworkRequester<'_>,
) -> Result<Vec<u8>, ArtworkError> {
    if cancellation.is_cancelled() {
        return Err(ArtworkError::Cancelled);
    }
    if !is_lutris_art_url(&artwork.url) && !is_sgdb_image_url(&artwork.url) {
        return Err(ArtworkError::Http("Untrusted artwork URL".into()));
    }
    let bytes = invoke_request(requester, &artwork.url, None, cancellation)?;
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

fn search_with_using(
    name: &str,
    key: &str,
    cancellation: &crate::infra::artwork_winhttp_async::Cancellation,
    requester: &ArtworkRequester<'_>,
) -> Result<Vec<Artwork>, ArtworkError> {
    let response = invoke_request(
        requester,
        &format!("{API_ROOT}/search/autocomplete/{}", encode_component(name)),
        Some(key),
        cancellation,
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
        let bytes = match invoke_request(
            requester,
            &format!("{API_ROOT}/{endpoint}/game/{}", game.id),
            Some(key),
            cancellation,
        ) {
            Ok(bytes) => bytes,
            Err(error @ ArtworkError::Cancelled) => return Err(error),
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
            .filter(|i| !i.nsfw && !i.humor && is_sgdb_image_url(&i.url))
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

fn invoke_request(
    requester: &ArtworkRequester<'_>,
    url: &str,
    key: Option<&str>,
    cancellation: &crate::infra::artwork_winhttp_async::Cancellation,
) -> Result<Vec<u8>, ArtworkError> {
    if cancellation.is_cancelled() {
        return Err(ArtworkError::Cancelled);
    }
    let response = requester(url, key, cancellation)?;
    if cancellation.is_cancelled() {
        return Err(ArtworkError::Cancelled);
    }
    Ok(response)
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

fn request(
    url: &str,
    key: Option<&str>,
    cancellation: &crate::infra::artwork_winhttp_async::Cancellation,
) -> Result<Vec<u8>, ArtworkError> {
    #[cfg(windows)]
    {
        let api = url.strip_prefix(API_ROOT).is_some();
        let limit = if api {
            MAX_RESPONSE_BYTES
        } else {
            MAX_ARTWORK_BYTES
        };
        let authorization = key.map(|value| value.to_owned());
        let result = crate::infra::artwork_winhttp_async::get(
            url.to_owned(),
            authorization,
            limit,
            std::time::Duration::from_millis((CONNECT_TIMEOUT_MS + RECEIVE_TIMEOUT_MS) as u64),
            cancellation.clone(),
        )
        .recv()
        .map_err(|_| ArtworkError::Http("Artwork transport worker stopped".into()))?
        .map_err(|error| match error {
            crate::infra::artwork_winhttp_async::Error::HttpStatus(429) => {
                ArtworkError::RateLimited
            }
            other => ArtworkError::Http(format!("Artwork transport failed: {other:?}")),
        })?;
        Ok(result.1)
    }
    #[cfg(not(windows))]
    {
        let _ = (url, key, cancellation);
        Err(ArtworkError::Http(
            "SteamGridDB artwork lookup is supported on Windows only".into(),
        ))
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
    fn image_candidates_are_limited_to_approved_https_hosts() {
        assert!(is_sgdb_image_url("https://cdn2.steamgriddb.com/grid/1.png"));
        assert!(!is_sgdb_image_url("https://evil.example/grid/1.png"));
        assert!(!is_sgdb_image_url(
            "https://cdn2.steamgriddb.com.evil.example/a"
        ));
        assert!(!is_sgdb_image_url("http://cdn2.steamgriddb.com/a"));
    }

    #[test]
    fn mocked_search_runs_sgdb_then_lutris_without_network() {
        use std::sync::Mutex;

        let calls = Mutex::new(Vec::new());
        let cancellation = crate::infra::artwork_winhttp_async::Cancellation::default();
        let mock = |url: &str,
                    key: Option<&str>,
                    _: &crate::infra::artwork_winhttp_async::Cancellation|
         -> Result<Vec<u8>, ArtworkError> {
            calls
                .lock()
                .unwrap()
                .push((url.to_owned(), key.map(str::to_owned)));
            let body = if url.ends_with("/search/autocomplete/Example") {
                br#"{"success":true,"data":[{"id":7,"name":"Example"}]}"#.as_slice()
            } else if url.ends_with("/grids/game/7") {
                br#"{"success":true,"data":[{"url":"https://cdn2.steamgriddb.com/grid.png","width":600,"height":900,"score":5}]}"#.as_slice()
            } else if url.contains("/heroes/game/7") || url.contains("/icons/game/7") {
                br#"{"success":true,"data":[]}"#.as_slice()
            } else if url.starts_with(LUTRIS_API_ROOT) {
                br#"{"results":[{"name":"Example","coverart":"https://lutris.net/games/grid.png","banner_url":"https://lutris.net/games/hero.png","icon_url":"https://lutris.net/games/icon.png"}]}"#.as_slice()
            } else {
                return Err(ArtworkError::Http("unexpected mock URL".into()));
            };
            Ok(body.to_vec())
        };

        let results =
            search_using("Example", Some("mock-secret"), None, &cancellation, &mock).unwrap();
        assert_eq!(results.len(), 3);
        let calls = calls.lock().unwrap().clone();
        assert_eq!(calls.len(), 5);
        assert!(calls[..4]
            .iter()
            .all(|(_, key)| key.as_deref() == Some("mock-secret")));
        assert_eq!(calls[4].1, None);
        assert!(calls[..4].iter().all(|(url, _)| url.starts_with(API_ROOT)));
        assert!(calls[4].0.starts_with(LUTRIS_API_ROOT));
    }

    #[test]
    fn cancellation_is_propagated_and_stops_followup_requests() {
        use std::cell::Cell;

        let cancellation = crate::infra::artwork_winhttp_async::Cancellation::default();
        let calls = Cell::new(0);
        let mock = |_: &str,
                    _: Option<&str>,
                    token: &crate::infra::artwork_winhttp_async::Cancellation|
         -> Result<Vec<u8>, ArtworkError> {
            calls.set(calls.get() + 1);
            token.cancel();
            Ok(br#"{"success":true,"data":[{"id":7,"name":"Example"}]}"#.to_vec())
        };
        assert!(matches!(
            search_using("Example", Some("key"), None, &cancellation, &mock),
            Err(ArtworkError::Cancelled)
        ));
        assert_eq!(
            calls.get(),
            1,
            "cancelled SGDB lookup must not fall back to Lutris"
        );
    }

    #[test]
    fn mocked_download_uses_allowlisted_url_and_caller_token() {
        let token = crate::infra::artwork_winhttp_async::Cancellation::default();
        let art = Artwork {
            kind: ArtworkKind::Grid,
            url: "https://cdn.steamgriddb.com/grid.png".into(),
            score: 0,
            width: 0,
            height: 0,
        };
        let mock = |url: &str,
                    key: Option<&str>,
                    received: &crate::infra::artwork_winhttp_async::Cancellation|
         -> Result<Vec<u8>, ArtworkError> {
            assert_eq!(url, art.url);
            assert!(key.is_none());
            assert!(!received.is_cancelled());
            Ok(vec![1, 2, 3])
        };
        assert_eq!(
            download_bytes_using(&art, &token, &mock).unwrap(),
            vec![1, 2, 3]
        );
    }

    #[test]
    fn manual_search_selects_game_id_and_returns_multiple_safe_grids() {
        let token = crate::infra::artwork_winhttp_async::Cancellation::default();
        let mock = |url: &str,
                    key: Option<&str>,
                    _: &crate::infra::artwork_winhttp_async::Cancellation| {
            assert_eq!(key, Some("test-key"));
            if url.ends_with("/search/autocomplete/Example") {
                Ok(br#"{"success":true,"data":[{"id":7,"name":"Example"},{"id":8,"name":"Example 2"}]}"#.to_vec())
            } else if url.ends_with("/grids/game/8") {
                Ok(br#"{"success":true,"data":[{"url":"https://cdn2.steamgriddb.com/a.png","width":600,"height":900,"score":8},{"url":"https://cdn2.steamgriddb.com/b.png","width":600,"height":900,"score":7},{"url":"https://evil.example/x.png","score":99},{"url":"https://cdn2.steamgriddb.com/nsfw.png","nsfw":true}]}"#.to_vec())
            } else {
                panic!("unexpected endpoint {url}");
            }
        };
        let games = search_games_using("Example", "test-key", &token, &mock).unwrap();
        assert_eq!(games.iter().map(|g| g.id).collect::<Vec<_>>(), vec![7, 8]);
        let grids = search_grids_using(8, "test-key", &token, &mock).unwrap();
        assert_eq!(grids.len(), 2);
        assert!(grids.iter().all(|grid| grid.kind == ArtworkKind::Grid));
        assert_eq!(grids[0].url, "https://cdn2.steamgriddb.com/a.png");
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
