use crate::domain::errors::DomainError;
use crate::domain::game::{normalized_path, Game};
use crate::domain::ids::{GameId, LibraryId};
use crate::domain::query::{LibraryQuery, SortOrder};

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Library {
    #[serde(default = "default_version")]
    pub version: u32,
    #[serde(default = "default_schema_version")]
    pub schema_version: u32,
    pub id: LibraryId,
    pub name: String,
    pub games: Vec<Game>,
    #[serde(default)]
    pub legacy_metadata: Option<toml::Table>,
}
fn default_version() -> u32 {
    2
}
fn default_schema_version() -> u32 {
    1
}
impl Library {
    pub fn new(id: LibraryId, name: impl Into<String>) -> Self {
        Self {
            version: 2,
            schema_version: 1,
            id,
            name: name.into(),
            games: Vec::new(),
            legacy_metadata: None,
        }
    }
    pub fn find(&self, id: &GameId) -> Option<&Game> {
        self.games.iter().find(|g| g.id == *id)
    }
    pub fn find_mut(&mut self, id: &GameId) -> Option<&mut Game> {
        self.games.iter_mut().find(|g| g.id == *id)
    }
    pub fn add(&mut self, game: Game) -> Result<GameId, DomainError> {
        if self.find(&game.id).is_some()
            || self
                .games
                .iter()
                .any(|g| normalized_path(&g.executable) == normalized_path(&game.executable))
        {
            return Err(DomainError::DuplicateGame(game.id));
        }
        let id = game.id;
        self.games.push(game);
        Ok(id)
    }
    pub fn update(&mut self, game: Game) -> Result<(), DomainError> {
        let index = self
            .games
            .iter()
            .position(|g| g.id == game.id)
            .ok_or(DomainError::GameNotFound(game.id))?;
        if self.games.iter().enumerate().any(|(i, other)| {
            i != index && normalized_path(&other.executable) == normalized_path(&game.executable)
        }) {
            return Err(DomainError::DuplicateGame(game.id));
        }
        self.games[index] = game;
        Ok(())
    }
    pub fn remove(&mut self, id: &GameId) -> Result<Game, DomainError> {
        let index = self
            .games
            .iter()
            .position(|g| g.id == *id)
            .ok_or(DomainError::GameNotFound(*id))?;
        Ok(self.games.remove(index))
    }
    pub fn toggle_favorite(&mut self, id: &GameId) -> Result<bool, DomainError> {
        let game = self.find_mut(id).ok_or(DomainError::GameNotFound(*id))?;
        game.favorite = !game.favorite;
        Ok(game.favorite)
    }
    pub fn filtered(&self, query: &LibraryQuery) -> Vec<Game> {
        let needle = query.search.trim().to_lowercase();
        let mut out: Vec<Game> = self
            .games
            .iter()
            .filter(|g| {
                (!query.favorites_only || g.favorite)
                    && (needle.is_empty() || g.name.to_lowercase().contains(&needle))
            })
            .cloned()
            .collect();
        match query.sort {
            SortOrder::Name => out.sort_by_key(|g| g.name.to_lowercase()),
            SortOrder::LastPlayed => {
                out.sort_by_key(|g| std::cmp::Reverse(g.last_played.unwrap_or(0)))
            }
            SortOrder::Playtime => out.sort_by_key(|g| std::cmp::Reverse(g.playtime_secs)),
            SortOrder::AddedAt => out.sort_by_key(|g| std::cmp::Reverse(g.added_at)),
        }
        out
    }
}
