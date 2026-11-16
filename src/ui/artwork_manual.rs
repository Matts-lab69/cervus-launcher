use crate::infra::artwork::{self, Artwork, ArtworkError, ArtworkGameCandidate, ArtworkKind};
use crate::infra::artwork_winhttp_async::Cancellation;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, SyncSender, TrySendError};
use std::sync::{Arc, Mutex};
use std::thread;

const MAX_PREVIEW_BYTES: usize = 16 * 1024 * 1024;
const MAX_PREVIEW_DIMENSION: u32 = 8192;
const MAX_PREVIEW_DECODE_BYTES: u64 = 64 * 1024 * 1024;
const MAX_CACHE_BYTES: u64 = 128 * 1024 * 1024;
const MAX_CACHE_ENTRIES: usize = 10_000;
const QUEUE_CAPACITY: usize = 8;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Candidate {
    pub index: usize,
    pub artwork: Artwork,
}

#[derive(Debug)]
pub struct CachedPreview {
    pub path: PathBuf,
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

#[derive(Debug)]
pub enum Event {
    Games {
        operation: u64,
        result: Result<Vec<ArtworkGameCandidate>, String>,
    },
    Results {
        operation: u64,
        game_id: u64,
        result: Result<Vec<Candidate>, String>,
    },
    FallbackResults {
        operation: u64,
        result: Result<Vec<Candidate>, String>,
    },
    Preview {
        operation: u64,
        result: Result<CachedPreview, String>,
    },
    Cancelled {
        operation: u64,
    },
}

#[derive(Clone)]
struct Operation {
    id: u64,
    token: Cancellation,
}

enum Request {
    SearchGames {
        query: String,
        key: Option<String>,
        operation: Operation,
    },
    SelectGame {
        game_id: u64,
        key: Option<String>,
        operation: Operation,
    },
    Preview {
        candidate: Candidate,
        operation: Operation,
    },
}

#[derive(Clone)]
pub struct ArtworkManual {
    requests: SyncSender<Request>,
    current: Arc<Mutex<Operation>>,
    next_id: Arc<AtomicU64>,
}

impl ArtworkManual {
    /// Starts idle. Network access only follows explicit search, game selection, or preview.
    pub fn start(cache_dir: PathBuf) -> (Self, Receiver<Event>) {
        Self::start_using(cache_dir, NetworkTransport)
    }

    fn start_using<T: Transport>(cache_dir: PathBuf, transport: T) -> (Self, Receiver<Event>) {
        let (request_tx, request_rx) = mpsc::sync_channel(QUEUE_CAPACITY);
        let (event_tx, event_rx) = mpsc::channel();
        let initial = Operation {
            id: 0,
            token: Cancellation::default(),
        };
        let current = Arc::new(Mutex::new(Operation {
            id: 0,
            token: initial.token.clone(),
        }));
        let worker_current = current.clone();
        let _ = thread::Builder::new()
            .name("cervus-artwork-manual".into())
            .spawn(move || {
                run_with_transport(request_rx, event_tx, worker_current, cache_dir, transport);
            });
        (
            Self {
                requests: request_tx,
                current,
                next_id: Arc::new(AtomicU64::new(1)),
            },
            event_rx,
        )
    }

    pub fn search(&self, query: String, key: Option<String>) -> Result<u64, String> {
        self.enqueue(|operation| Request::SearchGames {
            query,
            key,
            operation,
        })
    }

    pub fn select_game(&self, game_id: u64, key: Option<String>) -> Result<u64, String> {
        self.enqueue(|operation| Request::SelectGame {
            game_id,
            key,
            operation,
        })
    }

    pub fn preview(&self, candidate: Candidate) -> Result<u64, String> {
        self.enqueue(|operation| Request::Preview {
            candidate,
            operation,
        })
    }

    pub fn cancel(&self) -> Option<u64> {
        let Ok(current) = self.current.lock() else {
            return None;
        };
        current.token.cancel();
        Some(current.id)
    }

    fn enqueue(&self, make: impl FnOnce(Operation) -> Request) -> Result<u64, String> {
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        let operation = Operation {
            id,
            token: Cancellation::default(),
        };
        {
            let mut current = self
                .current
                .lock()
                .map_err(|_| "Artwork worker state unavailable".to_owned())?;
            current.token.cancel();
            *current = Operation {
                id,
                token: operation.token.clone(),
            };
        }
        match self.requests.try_send(make(operation)) {
            Ok(()) => Ok(id),
            Err(TrySendError::Full(_)) => Err("Artwork request queue is full".into()),
            Err(TrySendError::Disconnected(_)) => Err("Artwork worker stopped".into()),
        }
    }
}

trait Transport: Send + Sync + 'static {
    fn search_games(
        &self,
        query: &str,
        key: Option<&str>,
        token: &Cancellation,
    ) -> Result<Vec<ArtworkGameCandidate>, ArtworkError>;
    fn fallback(&self, query: &str, token: &Cancellation) -> Result<Vec<Artwork>, ArtworkError>;
    fn search_grids(
        &self,
        game_id: u64,
        key: Option<&str>,
        token: &Cancellation,
    ) -> Result<Vec<Artwork>, ArtworkError>;
    fn download(&self, candidate: &Artwork, token: &Cancellation) -> Result<Vec<u8>, ArtworkError>;
}

struct NetworkTransport;
impl Transport for NetworkTransport {
    fn search_games(
        &self,
        query: &str,
        key: Option<&str>,
        token: &Cancellation,
    ) -> Result<Vec<ArtworkGameCandidate>, ArtworkError> {
        artwork::search_games_with_cancellation(query, key, token)
    }
    fn fallback(&self, query: &str, token: &Cancellation) -> Result<Vec<Artwork>, ArtworkError> {
        artwork::search_with_cancellation(query, None, token)
    }
    fn search_grids(
        &self,
        game_id: u64,
        key: Option<&str>,
        token: &Cancellation,
    ) -> Result<Vec<Artwork>, ArtworkError> {
        artwork::search_grids_for_game_with_cancellation(game_id, key, token)
    }
    fn download(&self, candidate: &Artwork, token: &Cancellation) -> Result<Vec<u8>, ArtworkError> {
        artwork::download_bytes_with_cancellation(candidate, token)
    }
}

fn run_with_transport<T: Transport>(
    rx: Receiver<Request>,
    tx: mpsc::Sender<Event>,
    current: Arc<Mutex<Operation>>,
    cache: PathBuf,
    transport: T,
) {
    for request in rx {
        match request {
            Request::SearchGames {
                query,
                key,
                operation,
            } => match transport.search_games(query.trim(), key.as_deref(), &operation.token) {
                Ok(games) => publish(&tx, &current, &operation, |id| Event::Games {
                    operation: id,
                    result: Ok(games),
                }),
                Err(ArtworkError::MissingApiKey) => {
                    let fallback = transport
                        .fallback(query.trim(), &operation.token)
                        .map(|items| {
                            items
                                .into_iter()
                                .filter(|item| item.kind == ArtworkKind::Grid)
                                .enumerate()
                                .map(|(index, artwork)| Candidate { index, artwork })
                                .collect()
                        })
                        .map_err(artwork_error);
                    publish(&tx, &current, &operation, |id| Event::FallbackResults {
                        operation: id,
                        result: fallback,
                    });
                }
                Err(error) => {
                    let result = Err(artwork_error(error));
                    publish(&tx, &current, &operation, |id| Event::Games {
                        operation: id,
                        result,
                    });
                }
            },
            Request::SelectGame {
                game_id,
                key,
                operation,
            } => {
                let result = transport
                    .search_grids(game_id, key.as_deref(), &operation.token)
                    .map(|items| {
                        items
                            .into_iter()
                            .enumerate()
                            .map(|(index, artwork)| Candidate { index, artwork })
                            .collect()
                    })
                    .map_err(artwork_error);
                publish(&tx, &current, &operation, |id| Event::Results {
                    operation: id,
                    game_id,
                    result,
                });
            }
            Request::Preview {
                candidate,
                operation,
            } => {
                let result = transport
                    .download(&candidate.artwork, &operation.token)
                    .map_err(artwork_error)
                    .and_then(|bytes| cache_preview(&cache, candidate.artwork.kind, &bytes));
                publish(&tx, &current, &operation, |id| Event::Preview {
                    operation: id,
                    result,
                });
            }
        }
    }
}

fn publish(
    tx: &mpsc::Sender<Event>,
    current: &Arc<Mutex<Operation>>,
    operation: &Operation,
    make: impl FnOnce(u64) -> Event,
) {
    let latest = current
        .lock()
        .map(|value| value.id == operation.id)
        .unwrap_or(false);
    if !latest {
        return;
    }
    if operation.token.is_cancelled() {
        let _ = tx.send(Event::Cancelled {
            operation: operation.id,
        });
        return;
    }
    let _ = tx.send(make(operation.id));
}

fn artwork_error(error: ArtworkError) -> String {
    match error {
        ArtworkError::Cancelled => "Búsqueda cancelada.".into(),
        ArtworkError::RateLimited => "El servicio de arte está limitando las solicitudes (HTTP 429). Espera un poco e inténtalo manualmente; no se harán reintentos automáticos.".into(),
        ArtworkError::MissingApiKey => "No hay una clave de SteamGridDB configurada.".into(),
        ArtworkError::InvalidResponse => {
            "El servicio de arte devolvió una respuesta inválida.".into()
        }
        ArtworkError::Http(_) => "No se pudo conectar con los servicios de arte.".into(),
        ArtworkError::Api(_) => "El servicio de arte rechazó la solicitud.".into(),
    }
}

fn cache_preview(root: &Path, kind: ArtworkKind, bytes: &[u8]) -> Result<CachedPreview, String> {
    let (extension, width, height, rgba) = decode_preview(bytes)?;
    ensure_safe_cache_root(root)?;
    make_cache_room(root, bytes.len() as u64)?;
    let destination = root.join(format!(
        "manual-{}-{}.{}",
        kind_name(kind),
        uuid::Uuid::new_v4(),
        extension
    ));
    let mut file = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&destination)
        .map_err(|_| "No se pudo crear el archivo de vista previa en el cache local.".to_owned())?;
    use std::io::Write;
    if let Err(_error) = file.write_all(bytes).and_then(|_| file.sync_all()) {
        let _ = fs::remove_file(&destination);
        return Err("No se pudo guardar la vista previa en el cache local.".into());
    }
    Ok(CachedPreview {
        path: destination,
        width,
        height,
        rgba,
    })
}

#[cfg(test)]
fn validate_preview_bytes(bytes: &[u8]) -> Result<&'static str, String> {
    decode_preview(bytes).map(|(extension, _, _, _)| extension)
}

fn decode_preview(bytes: &[u8]) -> Result<(&'static str, u32, u32, Vec<u8>), String> {
    if bytes.is_empty() || bytes.len() > MAX_PREVIEW_BYTES {
        return Err("La imagen de vista previa supera el límite de tamaño.".into());
    }
    let (format, extension) = match image_extension(bytes) {
        Some("png") => (image::ImageFormat::Png, "png"),
        Some("jpg") => (image::ImageFormat::Jpeg, "jpg"),
        _ => return Err("El formato de imagen no es compatible; se admite PNG o JPEG.".into()),
    };
    let mut reader = image::ImageReader::with_format(std::io::Cursor::new(bytes), format);
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(MAX_PREVIEW_DIMENSION);
    limits.max_image_height = Some(MAX_PREVIEW_DIMENSION);
    limits.max_alloc = Some(MAX_PREVIEW_DECODE_BYTES);
    reader.limits(limits.clone());
    let (width, height) = reader
        .into_dimensions()
        .map_err(|_| "No se pudieron leer las dimensiones de la imagen.".to_owned())?;
    let allocation = u64::from(width)
        .checked_mul(u64::from(height))
        .and_then(|n| n.checked_mul(4))
        .ok_or_else(|| "Las dimensiones de la imagen no son válidas.".to_owned())?;
    if width == 0
        || height == 0
        || width > MAX_PREVIEW_DIMENSION
        || height > MAX_PREVIEW_DIMENSION
        || allocation > MAX_PREVIEW_DECODE_BYTES
    {
        return Err("Las dimensiones de la imagen superan el límite seguro.".into());
    }
    let mut decoder = image::ImageReader::with_format(std::io::Cursor::new(bytes), format);
    decoder.limits(limits);
    let decoded = decoder
        .decode()
        .map_err(|_| "La imagen está dañada o supera los límites de decodificación.".to_owned())?;
    let (decoded_width, decoded_height) = image::GenericImageView::dimensions(&decoded);
    if decoded_width != width || decoded_height != height {
        return Err("Las dimensiones cambiaron durante la validación de la imagen.".into());
    }
    let rgba = decoded.to_rgba8();
    let (decoded_width, decoded_height) = rgba.dimensions();
    let rgba = rgba.into_raw();
    let expected = u64::from(decoded_width)
        .checked_mul(u64::from(decoded_height))
        .and_then(|size| size.checked_mul(4))
        .ok_or_else(|| "Las dimensiones de la imagen no son válidas.".to_owned())?;
    if decoded_width != width
        || decoded_height != height
        || expected != rgba.len() as u64
        || expected > MAX_PREVIEW_DECODE_BYTES
    {
        return Err("La imagen decodificada supera el límite seguro.".into());
    }
    Ok((extension, width, height, rgba))
}

fn ensure_safe_cache_root(root: &Path) -> Result<(), String> {
    let absolute = if root.is_absolute() {
        root.to_path_buf()
    } else {
        std::env::current_dir()
            .map_err(|_| "No se pudo determinar la carpeta de trabajo.".to_owned())?
            .join(root)
    };
    let ancestors: Vec<_> = absolute.ancestors().collect();
    for ancestor in ancestors.into_iter().rev() {
        match fs::symlink_metadata(ancestor) {
            Ok(metadata) if metadata.is_dir() && !is_link_or_reparse(&metadata) => {}
            Ok(_) => {
                return Err("La ruta del cache contiene un enlace o punto de reanálisis.".into());
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(_) => return Err("No se pudo inspeccionar la carpeta del cache.".into()),
        }
    }
    fs::create_dir_all(&absolute)
        .map_err(|_| "No se pudo preparar la carpeta del cache.".to_owned())?;
    let metadata = fs::symlink_metadata(&absolute)
        .map_err(|_| "No se pudo validar la carpeta del cache.".to_owned())?;
    if !metadata.is_dir() || is_link_or_reparse(&metadata) {
        return Err("La carpeta del cache no es segura.".into());
    }
    Ok(())
}

#[cfg(windows)]
fn is_link_or_reparse(metadata: &fs::Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;
    metadata.file_type().is_symlink() || metadata.file_attributes() & 0x400 != 0
}

#[cfg(not(windows))]
fn is_link_or_reparse(metadata: &fs::Metadata) -> bool {
    metadata.file_type().is_symlink()
}

fn make_cache_room(root: &Path, incoming: u64) -> Result<(), String> {
    let mut files = Vec::new();
    let mut total = 0u64;
    for entry in
        fs::read_dir(root).map_err(|_| "No se pudo leer el cache de portadas.".to_owned())?
    {
        let entry =
            entry.map_err(|_| "No se pudo inspeccionar el cache de portadas.".to_owned())?;
        let metadata = fs::symlink_metadata(entry.path())
            .map_err(|_| "No se pudo validar un archivo del cache.".to_owned())?;
        if metadata.file_type().is_symlink() || !metadata.is_file() {
            return Err("El cache contiene una entrada no segura.".into());
        }
        total = total
            .checked_add(metadata.len())
            .ok_or_else(|| "El tamaño del cache excede los límites.".to_owned())?;
        files.push((entry.path(), metadata.len(), metadata.modified().ok()));
        if files.len() > MAX_CACHE_ENTRIES {
            return Err("El cache contiene demasiados archivos.".into());
        }
    }
    if incoming > MAX_CACHE_BYTES {
        return Err("La vista previa supera la capacidad del cache.".into());
    }
    files.sort_by_key(|(_, _, modified)| *modified);
    for (path, length, _) in files {
        if total.saturating_add(incoming) <= MAX_CACHE_BYTES {
            break;
        }
        if path
            .file_name()
            .and_then(|name| name.to_str())
            .is_some_and(|name| name.starts_with("manual-"))
        {
            fs::remove_file(path)
                .map_err(|_| "No se pudo limpiar una vista previa antigua.".to_owned())?;
            total = total.saturating_sub(length);
        }
    }
    if total.saturating_add(incoming) > MAX_CACHE_BYTES {
        return Err("El cache de portadas está lleno.".into());
    }
    Ok(())
}

fn image_extension(bytes: &[u8]) -> Option<&'static str> {
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        Some("png")
    } else if bytes.starts_with(b"\xff\xd8\xff") {
        Some("jpg")
    } else {
        None
    }
}

fn kind_name(kind: ArtworkKind) -> &'static str {
    match kind {
        ArtworkKind::Grid => "grid",
        ArtworkKind::Hero => "hero",
        ArtworkKind::Icon => "icon",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    fn test_png() -> Vec<u8> {
        let image = image::RgbaImage::from_pixel(1, 1, image::Rgba([4, 8, 12, 255]));
        let mut output = std::io::Cursor::new(Vec::new());
        image::DynamicImage::ImageRgba8(image)
            .write_to(&mut output, image::ImageFormat::Png)
            .unwrap();
        output.into_inner()
    }

    struct Mock {
        calls: Arc<AtomicUsize>,
    }
    impl Transport for Mock {
        fn search_games(
            &self,
            query: &str,
            _: Option<&str>,
            token: &Cancellation,
        ) -> Result<Vec<ArtworkGameCandidate>, ArtworkError> {
            self.calls.fetch_add(1, Ordering::SeqCst);
            if query == "no-key" {
                return Err(ArtworkError::MissingApiKey);
            }
            if query == "stale" {
                while !token.is_cancelled() {
                    thread::yield_now();
                }
                return Err(ArtworkError::Cancelled);
            }
            assert!(!token.is_cancelled());
            Ok(vec![ArtworkGameCandidate {
                id: 8,
                name: "Game".into(),
            }])
        }
        fn fallback(&self, _: &str, _: &Cancellation) -> Result<Vec<Artwork>, ArtworkError> {
            Ok(vec![Artwork {
                kind: ArtworkKind::Grid,
                url: "https://lutris.net/covers/example.png".into(),
                score: 0,
                width: 600,
                height: 900,
            }])
        }
        fn search_grids(
            &self,
            game_id: u64,
            _: Option<&str>,
            _: &Cancellation,
        ) -> Result<Vec<Artwork>, ArtworkError> {
            assert_eq!(game_id, 8);
            Ok(vec!["one", "two"]
                .into_iter()
                .enumerate()
                .map(|(score, url)| Artwork {
                    kind: ArtworkKind::Grid,
                    url: format!("https://cdn.steamgriddb.com/{url}.png"),
                    score: score as i32,
                    width: 600,
                    height: 900,
                })
                .collect())
        }
        fn download(
            &self,
            candidate: &Artwork,
            token: &Cancellation,
        ) -> Result<Vec<u8>, ArtworkError> {
            assert!(!token.is_cancelled());
            assert!(candidate.url.ends_with("two.png"));
            Ok(test_png())
        }
    }

    fn worker(
        cache: PathBuf,
        mock: Mock,
    ) -> (
        SyncSender<Request>,
        Receiver<Event>,
        thread::JoinHandle<()>,
        Arc<Mutex<Operation>>,
    ) {
        let (requests, rx) = mpsc::sync_channel(QUEUE_CAPACITY);
        let (tx, events) = mpsc::channel();
        let current = Arc::new(Mutex::new(Operation {
            id: 0,
            token: Cancellation::default(),
        }));
        let shared = current.clone();
        let join = thread::spawn(move || run_with_transport(rx, tx, shared, cache, mock));
        (requests, events, join, current)
    }

    fn operation(id: u64) -> Operation {
        Operation {
            id,
            token: Cancellation::default(),
        }
    }

    #[test]
    fn selects_game_then_exposes_each_grid_candidate_and_previews_selected_one() {
        let dir = tempfile::tempdir().unwrap();
        let (requests, events, join, current) = worker(
            dir.path().join("cache"),
            Mock {
                calls: Arc::new(AtomicUsize::new(0)),
            },
        );
        let games_op = operation(1);
        *current.lock().unwrap() = operation(1);
        requests
            .send(Request::SearchGames {
                query: "Game".into(),
                key: Some("mock".into()),
                operation: games_op,
            })
            .unwrap();
        assert!(
            matches!(events.recv().unwrap(), Event::Games { result: Ok(ref list), .. } if list[0].id == 8)
        );
        let grids_op = operation(2);
        *current.lock().unwrap() = operation(2);
        requests
            .send(Request::SelectGame {
                game_id: 8,
                key: Some("mock".into()),
                operation: grids_op,
            })
            .unwrap();
        let Event::Results {
            result: Ok(candidates),
            ..
        } = events.recv().unwrap()
        else {
            panic!("expected candidate list")
        };
        assert_eq!(candidates.len(), 2);
        assert_eq!(candidates[1].index, 1);
        let preview_op = operation(3);
        *current.lock().unwrap() = operation(3);
        requests
            .send(Request::Preview {
                candidate: candidates[1].clone(),
                operation: preview_op,
            })
            .unwrap();
        let Event::Preview {
            result: Ok(path), ..
        } = events.recv().unwrap()
        else {
            panic!("expected preview")
        };
        assert!(path.path.exists());
        drop(requests);
        join.join().unwrap();
    }

    #[test]
    fn cancellation_is_per_operation_and_stale_results_are_suppressed() {
        let dir = tempfile::tempdir().unwrap();
        let (requests, events, join, current) = worker(
            dir.path().join("cache"),
            Mock {
                calls: Arc::new(AtomicUsize::new(0)),
            },
        );
        let stale = operation(1);
        *current.lock().unwrap() = operation(1);
        requests
            .send(Request::SearchGames {
                query: "stale".into(),
                key: None,
                operation: stale.clone(),
            })
            .unwrap();
        stale.token.cancel();
        let next = operation(2);
        *current.lock().unwrap() = operation(2);
        requests
            .send(Request::SearchGames {
                query: "Game".into(),
                key: None,
                operation: next,
            })
            .unwrap();
        assert!(matches!(
            events.recv().unwrap(),
            Event::Games {
                operation: 2,
                result: Ok(_)
            }
        ));
        assert!(events.try_recv().is_err());
        drop(requests);
        join.join().unwrap();
    }

    #[test]
    fn handle_can_search_again_after_cancel_and_suppresses_old_completion() {
        let dir = tempfile::tempdir().unwrap();
        let calls = Arc::new(AtomicUsize::new(0));
        let mock = Mock {
            calls: calls.clone(),
        };
        let (worker, events) = ArtworkManual::start_using(dir.path().join("cache"), mock);
        let stale_id = worker.search("stale".into(), None).unwrap();
        worker.cancel();
        let new_id = worker.search("Game".into(), None).unwrap();
        assert!(new_id > stale_id);
        assert!(
            matches!(events.recv().unwrap(), Event::Games { operation, result: Ok(_)} if operation == new_id)
        );
        assert!(events.try_recv().is_err());
        assert_eq!(calls.load(Ordering::SeqCst), 2);
    }

    #[test]
    fn missing_sgdb_key_uses_explicit_lutris_fallback() {
        let dir = tempfile::tempdir().unwrap();
        let calls = Arc::new(AtomicUsize::new(0));
        let (worker, events) = ArtworkManual::start_using(dir.path().join("cache"), Mock { calls });
        let operation = worker.search("no-key".into(), None).unwrap();
        assert!(
            matches!(events.recv().unwrap(), Event::FallbackResults { operation: result_op, result: Ok(items) }
            if result_op == operation && items.len() == 1 && items[0].artwork.url.starts_with("https://lutris.net/"))
        );
    }

    #[test]
    fn preview_validation_and_cache_limits_fail_closed() {
        let dir = tempfile::tempdir().unwrap();
        assert!(cache_preview(dir.path(), ArtworkKind::Grid, b"bad").is_err());
        assert!(make_cache_room(dir.path(), MAX_CACHE_BYTES + 1).is_err());
        assert!(validate_preview_bytes(&test_png()).is_ok());
        let mut oversized_dimensions = vec![0u8; 24];
        oversized_dimensions[..8].copy_from_slice(b"\x89PNG\r\n\x1a\n");
        oversized_dimensions[8..12].copy_from_slice(&13u32.to_be_bytes());
        oversized_dimensions[12..16].copy_from_slice(b"IHDR");
        oversized_dimensions[16..20].copy_from_slice(&(MAX_PREVIEW_DIMENSION + 1).to_be_bytes());
        oversized_dimensions[20..24].copy_from_slice(&1u32.to_be_bytes());
        assert!(validate_preview_bytes(&oversized_dimensions).is_err());
    }

    #[test]
    fn cache_root_rejects_symlink_or_reparse_directory() {
        let temp = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        let link = temp.path().join("link");
        #[cfg(unix)]
        std::os::unix::fs::symlink(outside.path(), &link).unwrap();
        #[cfg(windows)]
        std::os::windows::fs::symlink_dir(outside.path(), &link).unwrap();
        assert!(ensure_safe_cache_root(&link.join("child")).is_err());
        assert!(!outside.path().join("child").exists());
    }
}
