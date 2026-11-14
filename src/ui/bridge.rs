use crate::domain::game::Game;
use crate::ui::GameRow;
use std::collections::HashSet;

pub fn game_to_row(game: &Game) -> GameRow {
    crate::ui::view::with_cache(|cache| {
        crate::ui::view::game_row(game, &HashSet::new(), &HashSet::new(), cache)
    })
}
