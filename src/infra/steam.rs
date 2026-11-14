use crate::application::scanner::detect_executables;
use crate::domain::game::{Game, GameSource, InstallStatus, Platform};
use crate::domain::ids::GameId;
use crate::infra::errors::InfraError;
use std::collections::HashSet;
use std::fs;
use std::io::Read;
#[cfg(windows)]
use std::os::windows::fs::MetadataExt;
use std::path::{Path, PathBuf};

const MAX_VDF_BYTES: usize = 4 * 1024 * 1024;
const MAX_VDF_DEPTH: usize = 64;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SteamGame {
    pub app_id: u32,
    pub name: String,
    pub install_dir: PathBuf,
    pub executable: Option<PathBuf>,
    pub candidates: Vec<PathBuf>,
}

impl SteamGame {
    pub fn into_game(self) -> Result<Game, InfraError> {
        let executable = self.executable.unwrap_or_else(|| {
            self.install_dir.join(format!(
                ".cervus-steam-{}-select-executable.exe",
                self.app_id
            ))
        });
        let mut game = Game::new(GameId::random(), self.name, executable)
            .map_err(|error| InfraError::Parse(error.to_string()))?;
        game.install_dir = self.install_dir.clone();
        game.working_dir = Some(self.install_dir);
        game.source = GameSource::Steam {
            app_id: self.app_id,
        };
        game.platform = Platform::Steam;
        game.install_status = InstallStatus::Installed;
        Ok(game)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Value {
    Text(String),
    Object(Vec<(String, Value)>),
}

pub fn parse_vdf(input: &str) -> Result<Vec<(String, Value)>, InfraError> {
    if input.len() > MAX_VDF_BYTES {
        return Err(InfraError::Parse(
            "El documento VDF supera el límite permitido".into(),
        ));
    }
    let mut parser = Parser { input, cursor: 0 };
    let values = parser.object(0, false)?;
    parser.whitespace()?;
    if parser.cursor != input.len() {
        return Err(parser.error("contenido inesperado al final"));
    }
    Ok(values)
}

struct Parser<'a> {
    input: &'a str,
    cursor: usize,
}

impl Parser<'_> {
    fn object(&mut self, depth: usize, nested: bool) -> Result<Vec<(String, Value)>, InfraError> {
        if depth > MAX_VDF_DEPTH {
            return Err(self.error("profundidad máxima excedida"));
        }
        let mut values = Vec::new();
        loop {
            self.whitespace()?;
            if self.cursor == self.input.len() {
                if nested {
                    return Err(self.error("falta llave de cierre"));
                }
                return Ok(values);
            }
            if self.peek() == Some('}') {
                if !nested {
                    return Err(self.error("llave de cierre inesperada"));
                }
                self.cursor += 1;
                return Ok(values);
            }
            let key = self.string()?;
            self.whitespace()?;
            let value = match self.peek() {
                Some('{') => {
                    self.cursor += 1;
                    Value::Object(self.object(depth + 1, true)?)
                }
                Some('"') => Value::Text(self.string()?),
                _ => return Err(self.error("se esperaba una cadena o un objeto")),
            };
            values.push((key, value));
        }
    }

    fn string(&mut self) -> Result<String, InfraError> {
        if self.peek() != Some('"') {
            return Err(self.error("se esperaba una cadena entre comillas"));
        }
        self.cursor += 1;
        let mut out = String::new();
        while let Some(ch) = self.peek() {
            self.cursor += ch.len_utf8();
            match ch {
                '"' => return Ok(out),
                '\\' => match self.peek() {
                    Some(next @ ('\\' | '"')) => {
                        self.cursor += next.len_utf8();
                        out.push(next);
                    }
                    Some(next) => {
                        out.push('\\');
                        out.push(next);
                        self.cursor += next.len_utf8();
                    }
                    None => return Err(self.error("escape incompleto")),
                },
                _ => out.push(ch),
            }
        }
        Err(self.error("cadena sin cerrar"))
    }

    fn whitespace(&mut self) -> Result<(), InfraError> {
        loop {
            while self.peek().is_some_and(char::is_whitespace) {
                self.cursor += self.peek().unwrap_or(' ').len_utf8();
            }
            if self.input[self.cursor..].starts_with("//") {
                while self.peek().is_some_and(|c| c != '\n') {
                    self.cursor += self.peek().unwrap_or(' ').len_utf8();
                }
            } else {
                return Ok(());
            }
        }
    }
    fn peek(&self) -> Option<char> {
        self.input[self.cursor..].chars().next()
    }
    fn error(&self, message: &str) -> InfraError {
        InfraError::Parse(format!("VDF en byte {}: {message}", self.cursor))
    }
}

pub fn library_roots(steam_root: &Path, vdf: &str) -> Result<Vec<PathBuf>, InfraError> {
    let mut roots = vec![steam_root.to_path_buf()];
    let mut seen = HashSet::new();
    seen.insert(normalized(steam_root));
    let parsed = parse_vdf(vdf)?;
    fn collect(
        values: &[(String, Value)],
        roots: &mut Vec<PathBuf>,
        seen: &mut HashSet<String>,
        root: &Path,
    ) {
        for (key, value) in values {
            if key.eq_ignore_ascii_case("path") || key.parse::<u32>().is_ok() {
                if let Value::Text(path) = value {
                    let path = PathBuf::from(path);
                    let path = if path.is_absolute() {
                        path
                    } else {
                        root.join(path)
                    };
                    if seen.insert(normalized(&path)) {
                        roots.push(path);
                    }
                }
            }
            if let Value::Object(children) = value {
                collect(children, roots, seen, root);
            }
        }
    }
    collect(&parsed, &mut roots, &mut seen, steam_root);
    Ok(roots)
}

pub fn discover_from_root(steam_root: &Path) -> Result<Vec<SteamGame>, InfraError> {
    let libraries_file = steam_root.join("steamapps").join("libraryfolders.vdf");
    let roots = match read_vdf(&libraries_file) {
        Ok(text) => library_roots(steam_root, &text)?,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            vec![steam_root.to_path_buf()]
        }
        Err(error) => return Err(io_error(&libraries_file, error)),
    };
    let mut games = Vec::new();
    let mut app_ids = HashSet::new();
    for root in roots {
        let apps = root.join("steamapps");
        let entries = match fs::read_dir(&apps) {
            Ok(entries) => entries,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
            Err(error) => return Err(io_error(&apps, error)),
        };
        for entry in entries {
            let entry = entry.map_err(|error| io_error(&apps, error))?;
            let name = entry.file_name().to_string_lossy().into_owned();
            let Some(id) = name
                .strip_prefix("appmanifest_")
                .and_then(|v| v.strip_suffix(".acf"))
                .and_then(|v| v.parse::<u32>().ok())
            else {
                continue;
            };
            if !app_ids.insert(id) {
                continue;
            }
            let content =
                read_vdf(&entry.path()).map_err(|error| io_error(&entry.path(), error))?;
            let data = parse_vdf(&content)?;
            let Some((_, Value::Object(manifest))) = data
                .iter()
                .find(|(key, _)| key.eq_ignore_ascii_case("AppState"))
            else {
                continue;
            };
            let field = |field: &str| {
                manifest
                    .iter()
                    .find(|(key, _)| key.eq_ignore_ascii_case(field))
                    .and_then(|(_, value)| match value {
                        Value::Text(v) => Some(v.as_str()),
                        _ => None,
                    })
            };
            if field("StateFlags").is_none_or(|state| state.parse::<u32>().unwrap_or(0) & 4 == 0) {
                continue;
            }
            let game_name = field("name").unwrap_or("Juego de Steam");
            if excluded(id, game_name) {
                continue;
            }
            let Some(install_name) = field("installdir").and_then(safe_install_path) else {
                continue;
            };
            let common_dir = apps.join("common");
            let Ok(canonical_common) = common_dir.canonicalize() else {
                continue;
            };
            let install_dir = common_dir.join(install_name);
            let metadata = match fs::symlink_metadata(&install_dir) {
                Ok(metadata) => metadata,
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
                Err(error) => return Err(io_error(&install_dir, error)),
            };
            if !metadata.is_dir() || is_link_or_reparse(&metadata) {
                continue;
            }
            let canonical_install = match install_dir.canonicalize() {
                Ok(path) if path_within(&path, &canonical_common) => path,
                _ => continue,
            };
            let candidates = scan_executables(&canonical_install)?;
            games.push(SteamGame {
                app_id: id,
                name: game_name.to_owned(),
                install_dir: canonical_install,
                executable: candidates.first().cloned(),
                candidates,
            });
        }
    }
    games.sort_by_key(|game| (game.name.to_lowercase(), game.app_id));
    Ok(games)
}

pub fn discover() -> Result<Vec<SteamGame>, InfraError> {
    #[cfg(windows)]
    {
        match steam_path() {
            Ok(root) => discover_from_root(&root),
            Err(InfraError::NotFound(_)) => Ok(Vec::new()),
            Err(error) => Err(error),
        }
    }
    #[cfg(not(windows))]
    {
        Err(InfraError::Unsupported("La detección de Steam está disponible solo en Windows; se puede analizar una biblioteca de prueba".into()))
    }
}

#[cfg(windows)]
pub fn steam_path() -> Result<PathBuf, InfraError> {
    use winreg::enums::HKEY_CURRENT_USER;
    use winreg::RegKey;
    let current_user = RegKey::predef(HKEY_CURRENT_USER);
    let software = current_user
        .open_subkey("Software")
        .map_err(registry_error)?;
    let valve = software.open_subkey("Valve").map_err(registry_error)?;
    let steam = valve.open_subkey("Steam").map_err(registry_error)?;
    let path: String = steam.get_value("SteamPath").map_err(registry_error)?;
    Ok(PathBuf::from(path))
}

#[cfg(windows)]
fn registry_error(error: std::io::Error) -> InfraError {
    if error.kind() == std::io::ErrorKind::NotFound || error.raw_os_error() == Some(2) {
        InfraError::NotFound("No se encontró Steam en HKCU\\Software\\Valve\\Steam".into())
    } else {
        InfraError::LaunchFailed(format!(
            "No se pudo consultar el registro de Steam: {error}"
        ))
    }
}

fn scan_executables(root: &Path) -> Result<Vec<PathBuf>, InfraError> {
    detect_executables(root)
        .map(|candidates| {
            candidates
                .into_iter()
                .map(|candidate| candidate.path)
                .collect()
        })
        .map_err(|error| InfraError::Unsupported(error.to_string()))
}

fn safe_install_path(value: &str) -> Option<PathBuf> {
    if value.is_empty() || value.contains('\0') {
        return None;
    }
    let parts: Vec<_> = value.split(['/', '\\']).collect();
    if parts.is_empty()
        || parts
            .iter()
            .any(|part| part.is_empty() || *part == "." || *part == ".." || part.contains(':'))
    {
        return None;
    }
    let mut path = PathBuf::new();
    for part in parts {
        path.push(part);
    }
    if path.is_absolute()
        || path
            .components()
            .any(|component| !matches!(component, std::path::Component::Normal(_)))
    {
        return None;
    }
    Some(path)
}

fn is_link_or_reparse(metadata: &fs::Metadata) -> bool {
    metadata.file_type().is_symlink() || is_reparse(metadata)
}

#[cfg(windows)]
fn is_reparse(metadata: &fs::Metadata) -> bool {
    metadata.file_attributes() & 0x400 != 0
}

#[cfg(not(windows))]
fn is_reparse(_metadata: &fs::Metadata) -> bool {
    false
}

fn path_within(path: &Path, root: &Path) -> bool {
    let mut path = path.components();
    for expected in root.components() {
        let Some(actual) = path.next() else {
            return false;
        };
        if !actual
            .as_os_str()
            .to_string_lossy()
            .eq_ignore_ascii_case(&expected.as_os_str().to_string_lossy())
        {
            return false;
        }
    }
    true
}

fn excluded(id: u32, name: &str) -> bool {
    id == 228980
        || [
            "redistributable",
            "runtime",
            "steamworks common",
            "proton",
            "sdk",
            "server tools",
        ]
        .iter()
        .any(|word| name.to_lowercase().contains(word))
}
fn normalized(path: &Path) -> String {
    path.to_string_lossy().replace('\\', "/").to_lowercase()
}
fn read_vdf(path: &Path) -> std::io::Result<String> {
    let file = fs::File::open(path)?;
    let mut bytes = Vec::new();
    file.take((MAX_VDF_BYTES + 1) as u64)
        .read_to_end(&mut bytes)?;
    if bytes.len() > MAX_VDF_BYTES {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "El documento VDF supera el límite permitido",
        ));
    }
    String::from_utf8(bytes)
        .map_err(|error| std::io::Error::new(std::io::ErrorKind::InvalidData, error))
}

fn io_error(path: &Path, error: std::io::Error) -> InfraError {
    let probable_cause = match error.kind() {
        std::io::ErrorKind::NotFound => "requested item does not exist",
        std::io::ErrorKind::PermissionDenied => "insufficient permissions",
        std::io::ErrorKind::InvalidData => "file data is invalid or exceeds the limit",
        std::io::ErrorKind::StorageFull => "storage may be full",
        _ => "filesystem error; cause undetermined",
    };
    tracing::error!(
        operation = "steam_data_read",
        os_code = error.raw_os_error(),
        error = %error,
        probable_cause,
        "Steam data read failed"
    );
    InfraError::Io {
        path: path.to_path_buf(),
        message: error.to_string(),
    }
}
