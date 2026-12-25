use crate::domain::game::Game;
use crate::infra::shortcuts::{ShortcutLocation, ShortcutManager, ShortcutRequest};

pub fn execute(game: &Game, remove: bool) -> Result<String, String> {
    if remove {
        execute_at(game, ShortcutLocation::Desktop, false)?;
        execute_at(game, ShortcutLocation::StartMenu, false).map_err(|error| {
            format!("El acceso de Escritorio ya fue procesado; falló Menú de inicio: {error}")
        })?;
        return Ok("Accesos directos retirados".into());
    }
    execute_at(game, ShortcutLocation::Desktop, true)?;
    execute_at(game, ShortcutLocation::StartMenu, true).map_err(|error| {
        format!("El acceso de Escritorio ya fue procesado; falló Menú de inicio: {error}")
    })?;
    Ok("Accesos directos creados".into())
}

pub fn is_created(game: &Game, location: ShortcutLocation) -> Result<bool, String> {
    let dirs = crate::infra::paths::AppDirs::resolve().map_err(|error| error.to_string())?;
    let manager = ShortcutManager::system(dirs.data_dir.join("shortcuts.json"))
        .map_err(|error| error.to_string())?;
    manager
        .is_created(location, &game.executable)
        .map_err(|error| error.to_string())
}

pub fn execute_at(game: &Game, location: ShortcutLocation, create: bool) -> Result<String, String> {
    let dirs = crate::infra::paths::AppDirs::resolve().map_err(|error| error.to_string())?;
    let manager = ShortcutManager::system(dirs.data_dir.join("shortcuts.json"))
        .map_err(|error| error.to_string())?;
    if !create {
        manager
            .remove_at(location, &game.executable)
            .map_err(|error| error.to_string())?;
        return Ok("Acceso directo retirado".into());
    }
    let request = ShortcutRequest {
        name: game.name.clone(),
        game_path: game.executable.clone(),
        icon_path: game.icon.clone(),
        description: "Creado por Cervus".into(),
    };
    manager
        .create(location, &request)
        .map_err(|error| error.to_string())?;
    Ok("Acceso directo creado".into())
}
