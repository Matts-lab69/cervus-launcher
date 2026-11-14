use crate::domain::game::Game;
use crate::infra::shortcuts::{ShortcutLocation, ShortcutManager, ShortcutRequest};

pub fn execute(game: &Game, remove: bool) -> Result<String, String> {
    let dirs = crate::infra::paths::AppDirs::resolve().map_err(|error| error.to_string())?;
    let manager = ShortcutManager::system(dirs.data_dir.join("shortcuts.json"))
        .map_err(|error| error.to_string())?;
    if remove {
        manager
            .remove_for_game(&game.executable)
            .map_err(|error| error.to_string())?;
        return Ok("Accesos directos retirados".into());
    }
    let request = ShortcutRequest {
        name: game.name.clone(),
        game_path: game.executable.clone(),
        icon_path: game.icon.clone(),
        description: "Creado por Cervus".into(),
    };
    manager
        .create(ShortcutLocation::Desktop, &request)
        .map_err(|error| error.to_string())?;
    manager
        .create(ShortcutLocation::StartMenu, &request)
        .map_err(|error| error.to_string())?;
    Ok("Accesos directos creados".into())
}
