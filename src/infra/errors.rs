use std::path::PathBuf;

#[derive(Debug, thiserror::Error)]
pub enum InfraError {
    #[error("Error de E/S en {path}: {message}")]
    Io { path: PathBuf, message: String },
    #[error("No se pudo interpretar {path}: {message}")]
    ConfigParse { path: PathBuf, message: String },
    #[error("No se pudo interpretar el documento: {0}")]
    Parse(String),
    #[error("No se pudo guardar {path}: {message}")]
    ConfigWrite { path: PathBuf, message: String },
    #[error("No se pudo iniciar {program}: {message}")]
    ProcessSpawn { program: String, message: String },
    #[error("Falta variable de entorno: {0}")]
    MissingEnvVar(&'static str),
    #[error("No encontrado: {0}")]
    NotFound(String),
    #[error("Duplicado: {0}")]
    Duplicate(String),
    #[error("Ruta inválida: {0}")]
    InvalidPath(PathBuf),
    #[error("Error de lanzamiento: {0}")]
    LaunchFailed(String),
    #[error("Operación no compatible: {0}")]
    Unsupported(String),
}
