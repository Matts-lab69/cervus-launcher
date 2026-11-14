use crate::domain::ids::GameId;

#[derive(Debug, thiserror::Error)]
pub enum DomainError {
    #[error("Juego no encontrado: {0}")]
    GameNotFound(GameId),
    #[error("Ejecutable duplicado: {0}")]
    DuplicateGame(GameId),
    #[error("Nombre inválido")]
    InvalidName,
    #[error("Ruta de ejecutable inválida: {0}")]
    InvalidExecutable(std::path::PathBuf),
    #[error("Biblioteca inválida")]
    InvalidLibrary,
    #[error("Ruta inválida: {0}")]
    InvalidPath(std::path::PathBuf),
}
