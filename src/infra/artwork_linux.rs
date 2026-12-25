//! Transporte HTTPS acotado para SteamGridDB en Linux.

use std::io::{Read, Write};
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use super::artwork::ArtworkError;
use super::artwork_winhttp_async::Cancellation;

const CURL: &str = "/usr/bin/curl";
const TIMEOUT: Duration = Duration::from_secs(15);
const POLL_INTERVAL: Duration = Duration::from_millis(25);
const STATUS_LENGTH: usize = 3;

pub(super) fn get(
    url: &str,
    key: Option<&str>,
    max_bytes: usize,
    cancellation: &Cancellation,
) -> Result<Vec<u8>, ArtworkError> {
    get_with_program(Path::new(CURL), url, key, max_bytes, TIMEOUT, cancellation)
}

fn validate(url: &str, key: Option<&str>) -> Result<(), ArtworkError> {
    let invalid = || ArtworkError::Http("Solicitud de imágenes no válida".into());
    if url.len() >= 4096
        || !url
            .bytes()
            .all(|b| (0x21..=0x7e).contains(&b) && b != b'\\' && b != b'#')
    {
        return Err(invalid());
    }
    let rest = url.strip_prefix("https://").ok_or_else(invalid)?;
    let (host, path) = rest.split_once('/').ok_or_else(invalid)?;
    if path.is_empty()
        || !matches!(
            host,
            "www.steamgriddb.com" | "cdn.steamgriddb.com" | "cdn2.steamgriddb.com"
        )
    {
        return Err(invalid());
    }
    let mut decoded = Vec::with_capacity(url.len());
    let mut bytes = url.bytes();
    while let Some(byte) = bytes.next() {
        let byte = if byte == b'%' {
            let hi = bytes
                .next()
                .and_then(|b| char::from(b).to_digit(16))
                .ok_or_else(invalid)?;
            let lo = bytes
                .next()
                .and_then(|b| char::from(b).to_digit(16))
                .ok_or_else(invalid)?;
            ((hi << 4) | lo) as u8
        } else {
            byte
        };
        if byte < 0x20 || byte == 0x7f {
            return Err(invalid());
        }
        decoded.push(byte);
    }
    if let Some(key) = key {
        if key.is_empty()
            || key.len() > 512
            || !key.bytes().all(|b| {
                b.is_ascii_alphanumeric()
                    || matches!(b, b'-' | b'.' | b'_' | b'~' | b'+' | b'/' | b'=')
            })
            || host != "www.steamgriddb.com"
            || !path.starts_with("api/v2/")
            || decoded
                .windows(key.len())
                .any(|window| window == key.as_bytes())
        {
            return Err(invalid());
        }
    }
    Ok(())
}

fn get_with_program(
    program: &Path,
    url: &str,
    key: Option<&str>,
    max_bytes: usize,
    timeout: Duration,
    cancellation: &Cancellation,
) -> Result<Vec<u8>, ArtworkError> {
    if cancellation.is_cancelled() {
        return Err(ArtworkError::Cancelled);
    }
    validate(url, key)?;
    let cap = max_bytes
        .checked_add(STATUS_LENGTH + 1)
        .ok_or_else(|| ArtworkError::Http("Límite de respuesta no válido".into()))?;
    let deadline = Instant::now() + timeout;
    let mut child = Command::new(program)
        .env_clear()
        .args([
            "--disable",
            "--silent",
            "--globoff",
            "--proto",
            "=https",
            "--max-redirs",
            "0",
            "--connect-timeout",
            "5",
            "--max-time",
            "15",
            "--output",
            "-",
            "--write-out",
            "%{http_code}",
            "--config",
            "-",
            "--",
            url,
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|_| ArtworkError::Http("No se pudo iniciar el transporte HTTPS".into()))?;

    let mut stdin = child.stdin.take().expect("stdin configurado");
    let write_result = match key {
        Some(key) => writeln!(stdin, "header = \"Authorization: Bearer {key}\""),
        None => Ok(()),
    };
    drop(stdin);
    if write_result.is_err() {
        let _ = child.kill();
        let _ = child.wait();
        return Err(ArtworkError::Http(
            "No se pudo preparar el transporte HTTPS".into(),
        ));
    }

    let stdout = child.stdout.take().expect("stdout configurado");
    let (sender, receiver) = mpsc::channel();
    let reader = std::thread::spawn(move || {
        let mut output = Vec::new();
        let result = stdout
            .take(cap as u64)
            .read_to_end(&mut output)
            .map(|_| output);
        let _ = sender.send(result);
    });
    let mut output = None;
    let mut status = None;
    let result = loop {
        if cancellation.is_cancelled() {
            break Err(ArtworkError::Cancelled);
        }
        if Instant::now() >= deadline {
            break Err(ArtworkError::Http("Tiempo de espera HTTPS agotado".into()));
        }
        if output.is_none() {
            match receiver.try_recv() {
                Ok(Ok(bytes)) if bytes.len() >= cap => {
                    break Err(ArtworkError::Http(
                        "Respuesta HTTPS demasiado grande".into(),
                    ))
                }
                Ok(Ok(bytes)) => output = Some(bytes),
                Ok(Err(_)) | Err(mpsc::TryRecvError::Disconnected) => {
                    break Err(ArtworkError::Http(
                        "No se pudo leer la respuesta HTTPS".into(),
                    ))
                }
                Err(mpsc::TryRecvError::Empty) => {}
            }
        }
        if status.is_none() {
            match child.try_wait() {
                Ok(value) => status = value,
                Err(_) => {
                    break Err(ArtworkError::Http(
                        "No se pudo esperar el transporte HTTPS".into(),
                    ))
                }
            }
        }
        if let (Some(bytes), Some(exit)) = (output.as_ref(), status) {
            if !exit.success() || bytes.len() < STATUS_LENGTH {
                break Err(ArtworkError::Http("Falló el transporte HTTPS".into()));
            }
            let split = bytes.len() - STATUS_LENGTH;
            let code = &bytes[split..];
            if code == b"429" {
                break Err(ArtworkError::RateLimited);
            }
            if code[0] != b'2' || !code[1..].iter().all(u8::is_ascii_digit) {
                break Err(ArtworkError::Http(
                    "El servidor rechazó la solicitud HTTPS".into(),
                ));
            }
            break Ok(bytes[..split].to_vec());
        }
        std::thread::sleep(POLL_INTERVAL);
    };
    if status.is_none() {
        let _ = child.kill();
        let _ = child.wait();
    }
    let _ = reader.join();
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    const URL: &str = "https://www.steamgriddb.com/api/v2/test";

    fn fake() -> &'static Path {
        Path::new(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/fixtures/artwork_curl.py"
        ))
    }

    #[test]
    fn programa_ausente_y_validacion_estricta() {
        let token = Cancellation::default();
        assert!(matches!(
            get_with_program(
                Path::new("/no-existe-cervus-curl"),
                URL,
                None,
                16,
                TIMEOUT,
                &token
            ),
            Err(ArtworkError::Http(message)) if message == "No se pudo iniciar el transporte HTTPS"
        ));
        for url in [
            "http://www.steamgriddb.com/api/v2/test",
            "https://www.steamgriddb.com.evil.test/a",
            "https://cdn.steamgriddb.com/a%0dX",
            "https://www.steamgriddb.com/api/v2/a\n",
        ] {
            assert!(validate(url, None).is_err());
        }
        assert!(validate(URL, Some("clave\r\nX: valor")).is_err());
        assert!(validate("https://cdn.steamgriddb.com/a", Some("clave")).is_err());
        assert!(validate("https://www.steamgriddb.com/api/v2/clave", Some("clave")).is_err());
    }

    #[test]
    fn secreto_solo_por_stdin_y_limite_de_recepcion() {
        let token = Cancellation::default();
        let result = get_with_program(
            fake(),
            "https://www.steamgriddb.com/api/v2/secreto",
            Some("clave-secreta"),
            16,
            TIMEOUT,
            &token,
        )
        .unwrap();
        assert_eq!(result, b"bien");
        assert!(matches!(
            get_with_program(
                fake(),
                "https://www.steamgriddb.com/api/v2/grande",
                None,
                32,
                TIMEOUT,
                &token
            ),
            Err(ArtworkError::Http(message)) if message == "Respuesta HTTPS demasiado grande"
        ));
        assert!(matches!(
            get_with_program(
                fake(),
                "https://www.steamgriddb.com/api/v2/limitado",
                None,
                32,
                TIMEOUT,
                &token
            ),
            Err(ArtworkError::RateLimited)
        ));
        assert!(matches!(
            get_with_program(
                fake(),
                "https://www.steamgriddb.com/api/v2/redireccion",
                None,
                32,
                TIMEOUT,
                &token
            ),
            Err(ArtworkError::Http(message)) if message == "El servidor rechazó la solicitud HTTPS"
        ));
    }

    #[test]
    fn fixture_estable_con_invocaciones_concurrentes() {
        let barrier = std::sync::Arc::new(std::sync::Barrier::new(8));
        let threads: Vec<_> = (0..8)
            .map(|_| {
                let barrier = barrier.clone();
                std::thread::spawn(move || {
                    barrier.wait();
                    get_with_program(
                        fake(),
                        "https://www.steamgriddb.com/api/v2/secreto",
                        Some("clave-secreta"),
                        16,
                        TIMEOUT,
                        &Cancellation::default(),
                    )
                    .unwrap()
                })
            })
            .collect();
        for thread in threads {
            assert_eq!(thread.join().unwrap(), b"bien");
        }
    }

    #[test]
    fn tiempo_y_cancelacion_durante_recepcion() {
        let program = fake();
        let url = "https://www.steamgriddb.com/api/v2/espera";
        let token = Cancellation::default();
        let start = Instant::now();
        assert!(matches!(
            get_with_program(program, url, None, 32, Duration::from_millis(150), &token),
            Err(ArtworkError::Http(message)) if message == "Tiempo de espera HTTPS agotado"
        ));
        assert!(start.elapsed() < Duration::from_secs(3));
        let canceller = token.clone();
        let thread = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(150));
            canceller.cancel();
        });
        let start = Instant::now();
        assert!(matches!(
            get_with_program(program, url, None, 32, TIMEOUT, &token),
            Err(ArtworkError::Cancelled)
        ));
        assert!(start.elapsed() < Duration::from_secs(3));
        thread.join().unwrap();
    }
}
