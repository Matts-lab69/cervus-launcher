use crate::application::config::AppConfig;
use crate::application::ports::{GameLauncher, LibraryStore, RunningProcess};
use crate::domain::game::{Game, GameSource};
use crate::domain::ids::GameId;
use crate::domain::library::Library;
use crate::domain::query::{LibraryQuery, SortOrder};
use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

pub struct ControllerSnapshot {
    pub library: Option<Library>,
    pub config: AppConfig,
    pub library_error: Option<String>,
    pub config_error: Option<String>,
    pub status: Option<String>,
    pub running: Vec<GameId>,
    pub missing_executables: Vec<GameId>,
}

struct Session {
    process: Box<dyn RunningProcess>,
    started: Instant,
    accounted: Duration,
}

pub struct AppController {
    store: Arc<dyn LibraryStore>,
    launcher: Arc<dyn GameLauncher>,
    library: Option<Library>,
    config: AppConfig,
    library_error: Option<String>,
    config_error: Option<String>,
    status: Option<String>,
    dirty_library: bool,
    dirty_config: bool,
    sessions: HashMap<GameId, Session>,
    checkpoint_interval: Duration,
    last_checkpoint: Instant,
}

impl AppController {
    pub fn edit_field(
        &mut self,
        id: GameId,
        field: crate::application::inline_edit::GameField,
        value: crate::application::inline_edit::GameFieldValue,
    ) -> Result<(), String> {
        self.ensure_library()?;
        let library = self
            .library
            .as_mut()
            .ok_or_else(|| "Biblioteca no disponible".to_owned())?;
        crate::application::inline_edit::apply(library, id, field, value)?;
        self.persist_library()
    }

    pub fn new(store: Arc<dyn LibraryStore>, launcher: Arc<dyn GameLauncher>) -> Self {
        Self::with_checkpoint_interval(store, launcher, Duration::from_secs(60))
    }

    pub fn with_checkpoint_interval(
        store: Arc<dyn LibraryStore>,
        launcher: Arc<dyn GameLauncher>,
        interval: Duration,
    ) -> Self {
        Self {
            store,
            launcher,
            library: None,
            config: AppConfig::new(),
            library_error: None,
            config_error: None,
            status: None,
            dirty_library: false,
            dirty_config: false,
            sessions: HashMap::new(),
            checkpoint_interval: interval,
            last_checkpoint: Instant::now(),
        }
    }

    pub fn load(&mut self) {
        if self.dirty_library || self.dirty_config || !self.sessions.is_empty() {
            let reason = if self.dirty_library || self.dirty_config {
                "Guarda los cambios pendientes antes de volver a cargar"
            } else {
                "Detén los juegos en ejecución antes de volver a cargar"
            };
            self.status = Some(reason.into());
            return;
        }
        let mut failed = false;
        match self.store.load_library() {
            Ok(library) => {
                self.library = Some(library);
                self.library_error = None;
            }
            Err(error) => {
                self.library = None;
                self.library_error = Some(error.to_string());
                failed = true;
            }
        }
        match self.store.load_config() {
            Ok(config) => {
                self.config = config;
                self.config_error = None;
            }
            Err(error) => {
                self.config_error = Some(error.to_string());
                failed = true;
            }
        }
        if !failed {
            self.status = None;
        }
    }

    pub fn retry_load(&mut self) {
        self.load();
    }

    pub fn report_result(&mut self, result: Result<(), String>) {
        self.status = result.err();
    }

    pub fn snapshot(&self) -> ControllerSnapshot {
        ControllerSnapshot {
            library: self.library.clone(),
            config: self.config.clone(),
            library_error: self.library_error.clone(),
            config_error: self.config_error.clone(),
            status: self.status.clone(),
            running: self.sessions.keys().copied().collect(),
            missing_executables: self
                .library
                .as_ref()
                .map(|library| {
                    library
                        .games
                        .iter()
                        .filter(|game| {
                            !matches!(game.source, GameSource::Steam { .. })
                                && !game.executable.is_file()
                        })
                        .map(|game| game.id)
                        .collect()
                })
                .unwrap_or_default(),
        }
    }

    pub fn games(&self) -> Vec<Game> {
        let query = LibraryQuery {
            search: self.config.search_filter.clone(),
            favorites_only: false,
            sort: match self.config.sort {
                crate::application::config::SortMode::Name => SortOrder::Name,
                crate::application::config::SortMode::LastPlayed => SortOrder::LastPlayed,
                crate::application::config::SortMode::Playtime => SortOrder::Playtime,
                crate::application::config::SortMode::AddedAt => SortOrder::AddedAt,
            },
        };
        self.library
            .as_ref()
            .map(|library| library.filtered(&query))
            .unwrap_or_default()
    }

    pub fn add(&mut self, game: Game) -> Result<GameId, String> {
        self.ensure_library()?;
        let id = self
            .library
            .as_mut()
            .ok_or_else(|| "Biblioteca no disponible".to_owned())?
            .add(game)
            .map_err(|error| error.to_string())?;
        self.persist_library()?;
        Ok(id)
    }
    pub fn edit(&mut self, game: Game) -> Result<(), String> {
        self.ensure_library()?;
        self.library
            .as_mut()
            .ok_or_else(|| "Biblioteca no disponible".to_owned())?
            .update(game)
            .map_err(|error| error.to_string())?;
        self.persist_library()
    }
    pub fn remove(&mut self, id: &GameId) -> Result<(), String> {
        self.ensure_library()?;
        if self.sessions.contains_key(id) {
            return Err("Detén el juego antes de eliminarlo".into());
        }
        self.library
            .as_mut()
            .ok_or_else(|| "Biblioteca no disponible".to_owned())?
            .remove(id)
            .map_err(|error| error.to_string())?;
        self.persist_library()
    }
    pub fn toggle_favorite(&mut self, id: &GameId) -> Result<bool, String> {
        self.ensure_library()?;
        let value = self
            .library
            .as_mut()
            .ok_or_else(|| "Biblioteca no disponible".to_owned())?
            .toggle_favorite(id)
            .map_err(|error| error.to_string())?;
        self.persist_library()?;
        Ok(value)
    }
    pub fn reset_statistics(&mut self, id: &GameId) -> Result<(), String> {
        self.ensure_library()?;
        if self.sessions.contains_key(id) {
            return Err("Detén el juego antes de reiniciar sus estadísticas".into());
        }
        let game = self
            .library
            .as_mut()
            .and_then(|library| library.find_mut(id))
            .ok_or_else(|| "Juego no encontrado".to_owned())?;
        game.last_played = None;
        game.playtime_secs = 0;
        self.persist_library()
    }
    pub fn select(&mut self, selected: Option<String>) -> Result<(), String> {
        self.ensure_config()?;
        self.config.selected_game = selected;
        self.persist_config()
    }
    pub fn set_filter(&mut self, value: String) -> Result<(), String> {
        self.ensure_config()?;
        self.config.search_filter = value;
        self.persist_config()
    }
    pub fn update_config(&mut self, config: AppConfig) -> Result<(), String> {
        self.ensure_config()?;
        self.config = config;
        self.persist_config()
    }

    pub fn launch(&mut self, id: &GameId) -> Result<(), String> {
        self.ensure_library()?;
        if self.sessions.contains_key(id) {
            return Err("Este juego ya está en ejecución".into());
        }
        let game = self
            .library
            .as_ref()
            .and_then(|library| library.find(id))
            .cloned()
            .ok_or_else(|| "Juego no encontrado".to_owned())?;
        if !matches!(game.source, GameSource::Steam { .. }) && !game.executable.is_file() {
            return Err(format!(
                "No se encontró el ejecutable: {}",
                game.executable.display()
            ));
        }
        let process = self
            .launcher
            .launch(&game)
            .map_err(|error| error.to_string())?;
        if let Some(library) = self.library.as_mut() {
            if let Some(game) = library.find_mut(id) {
                game.last_played = Some(unix_now());
            }
        }
        self.dirty_library = true;
        self.sessions.insert(
            *id,
            Session {
                process,
                started: Instant::now(),
                accounted: Duration::ZERO,
            },
        );
        let warning = self
            .sessions
            .get(id)
            .and_then(|session| session.process.launch_warning());
        let result = self.persist_library();
        if result.is_ok() {
            if let Some(warning) = warning {
                self.status = Some(warning);
            }
        }
        result
    }

    pub fn launch_job(&self, id: &GameId) -> Result<(Game, Arc<dyn GameLauncher>), String> {
        self.ensure_library()?;
        if self.sessions.contains_key(id) {
            return Err("Este juego ya está en ejecución".into());
        }
        self.library
            .as_ref()
            .and_then(|library| library.find(id))
            .cloned()
            .map(|game| (game, self.launcher.clone()))
            .ok_or_else(|| "Juego no encontrado".into())
    }

    pub fn complete_launch(
        &mut self,
        id: &GameId,
        result: Result<Box<dyn RunningProcess>, String>,
    ) -> Result<(), String> {
        let process = result?;
        if self.sessions.contains_key(id) {
            return Err("Este juego ya está en ejecución".into());
        }
        let warning = process.launch_warning();
        if let Some(library) = self.library.as_mut() {
            if let Some(game) = library.find_mut(id) {
                game.last_played = Some(unix_now());
            }
        }
        self.dirty_library = true;
        self.sessions.insert(
            *id,
            Session {
                process,
                started: Instant::now(),
                accounted: Duration::ZERO,
            },
        );
        let result = self.persist_library();
        if result.is_ok() {
            if let Some(warning) = warning {
                self.status = Some(warning);
            }
        }
        result
    }

    pub fn stop(&mut self, id: &GameId) -> Result<(), String> {
        let mut session = self
            .sessions
            .remove(id)
            .ok_or_else(|| "Juego no está en ejecución".to_owned())?;
        if let Err(error) = session.process.stop() {
            self.sessions.insert(*id, session);
            return Err(error.to_string());
        }
        Self::account(&mut self.library, &mut self.dirty_library, id, &mut session)?;
        self.persist_library()
    }

    pub fn tick(&mut self) {
        let ids: Vec<GameId> = self.sessions.keys().copied().collect();
        for id in ids {
            let exited = match self
                .sessions
                .get_mut(&id)
                .map(|session| session.process.try_wait())
            {
                Some(Ok(status)) => status.is_some(),
                Some(Err(error)) => {
                    self.status = Some(error.to_string());
                    false
                }
                None => false,
            };
            if exited {
                let tracking_error = self
                    .sessions
                    .get(&id)
                    .and_then(|session| session.process.tracking_lost());
                if let Some(mut session) = self.sessions.remove(&id) {
                    if tracking_error.is_none() {
                        let _ = Self::account(
                            &mut self.library,
                            &mut self.dirty_library,
                            &id,
                            &mut session,
                        );
                    }
                    let _ = self.persist_library();
                    if let Some(error) = tracking_error {
                        self.status = Some(error);
                    }
                }
            }
        }
        if self.last_checkpoint.elapsed() >= self.checkpoint_interval {
            let ids: Vec<GameId> = self.sessions.keys().copied().collect();
            for id in ids {
                if let Some(session) = self.sessions.get_mut(&id) {
                    let _ = Self::account(&mut self.library, &mut self.dirty_library, &id, session);
                }
            }
            let _ = self.persist_library();
            self.last_checkpoint = Instant::now();
        }
    }

    pub fn checkpoint(&mut self) {
        let ids: Vec<GameId> = self.sessions.keys().copied().collect();
        for id in ids {
            if let Some(session) = self.sessions.get_mut(&id) {
                let _ = Self::account(&mut self.library, &mut self.dirty_library, &id, session);
            }
        }
        let _ = self.persist_library();
        if self.dirty_config {
            let _ = self.persist_config();
        }
    }
    pub fn shutdown(&mut self) {
        self.checkpoint();
    }

    pub fn has_pending_writes(&self) -> bool {
        self.dirty_library || self.dirty_config
    }

    fn account(
        library: &mut Option<Library>,
        dirty_library: &mut bool,
        id: &GameId,
        session: &mut Session,
    ) -> Result<(), String> {
        if !session.process.is_started() {
            return Ok(());
        }
        let elapsed = session
            .process
            .tracked_elapsed()
            .unwrap_or_else(|| session.started.elapsed());
        let delta = elapsed.saturating_sub(session.accounted).as_secs();
        if delta == 0 {
            return Ok(());
        }
        session.accounted += Duration::from_secs(delta);
        if let Some(library) = library.as_mut() {
            if let Some(game) = library.find_mut(id) {
                game.playtime_secs = game.playtime_secs.saturating_add(delta);
            }
        }
        *dirty_library = true;
        Ok(())
    }
    fn ensure_library(&self) -> Result<(), String> {
        if let Some(error) = &self.library_error {
            return Err(format!("Biblioteca bloqueada: {error}"));
        }
        if self.library.is_none() {
            return Err("Biblioteca aún no cargada".into());
        }
        Ok(())
    }
    fn ensure_config(&self) -> Result<(), String> {
        self.config_error
            .as_ref()
            .map(|error| Err(format!("Configuración bloqueada: {error}")))
            .unwrap_or(Ok(()))
    }
    fn persist_library(&mut self) -> Result<(), String> {
        self.ensure_library()?;
        if let Some(library) = &self.library {
            match self.store.save_library(library) {
                Ok(()) => {
                    self.dirty_library = false;
                    self.status = None;
                    Ok(())
                }
                Err(error) => {
                    self.dirty_library = true;
                    self.status = Some(error.to_string());
                    Err(error.to_string())
                }
            }
        } else {
            Err("Biblioteca no disponible".into())
        }
    }
    fn persist_config(&mut self) -> Result<(), String> {
        self.ensure_config()?;
        match self.store.save_config(&self.config) {
            Ok(()) => {
                self.dirty_config = false;
                self.status = None;
                Ok(())
            }
            Err(error) => {
                self.dirty_config = true;
                self.status = Some(error.to_string());
                Err(error.to_string())
            }
        }
    }
}

fn unix_now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|time| time.as_secs())
        .unwrap_or(0)
}
