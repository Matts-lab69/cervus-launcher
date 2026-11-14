use crate::application::errors::AppError;
use crate::application::ports::LibraryStore;
use crate::domain::game::Game;
use crate::domain::ids::GameId;
use crate::domain::library::Library;
use crate::domain::query::LibraryQuery;

pub struct LibraryService<R: LibraryStore> {
    repo: R,
    library: Library,
}

impl<R: LibraryStore> LibraryService<R> {
    pub fn new(repo: R) -> Result<Self, AppError> {
        let library = repo.load_library()?;
        Ok(LibraryService { repo, library })
    }

    pub fn reload(&mut self) -> Result<(), AppError> {
        self.library = self.repo.load_library()?;
        Ok(())
    }

    pub fn games(&self, query: &LibraryQuery) -> Vec<Game> {
        self.library.filtered(query)
    }

    pub fn add(&mut self, game: Game) -> Result<GameId, AppError> {
        let id = game.id;
        self.library.add(game).map_err(AppError::Domain)?;
        Ok(id)
    }

    pub fn update(&mut self, game: Game) -> Result<(), AppError> {
        self.library.update(game).map_err(AppError::Domain)
    }

    pub fn remove(&mut self, id: &GameId) -> Result<(), AppError> {
        self.library
            .remove(id)
            .map(|_| ())
            .map_err(AppError::Domain)
    }

    pub fn set_favorite(&mut self, id: &GameId, value: bool) -> Result<(), AppError> {
        let g = self.library.find_mut(id).ok_or(AppError::Domain(
            crate::domain::errors::DomainError::GameNotFound(*id),
        ))?;
        g.favorite = value;
        Ok(())
    }

    pub fn touch_last_played(&mut self, id: &GameId, now_unix: u64) -> Result<(), AppError> {
        let g = self.library.find_mut(id).ok_or(AppError::Domain(
            crate::domain::errors::DomainError::GameNotFound(*id),
        ))?;
        g.last_played = Some(now_unix);
        Ok(())
    }

    pub fn add_playtime(&mut self, id: &GameId, seconds: u64) -> Result<(), AppError> {
        let g = self.library.find_mut(id).ok_or(AppError::Domain(
            crate::domain::errors::DomainError::GameNotFound(*id),
        ))?;
        g.playtime_secs = g.playtime_secs.saturating_add(seconds);
        Ok(())
    }

    pub fn save(&self) -> Result<(), AppError> {
        self.repo.save_library(&self.library)?;
        Ok(())
    }
}
