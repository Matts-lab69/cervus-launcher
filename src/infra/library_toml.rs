use crate::domain::game::{Game, GameSource};
use crate::domain::ids::{GameId, LibraryId};
use crate::domain::library::Library;
use std::collections::HashSet;
use std::path::PathBuf;

pub(crate) fn decode_library(value: toml::Value) -> Result<Library, String> {
    let mut root = value
        .as_table()
        .cloned()
        .ok_or("El documento de biblioteca no es una tabla")?;
    let version = match root.get("version") {
        None => 1,
        Some(value) => parse_version(value, "version")?,
    };
    if version > 2 {
        return Err(format!(
            "Versión futura de biblioteca no compatible: {version}"
        ));
    }
    if version == 2 {
        let library: Library = toml::Value::Table(root)
            .try_into()
            .map_err(|e: toml::de::Error| e.to_string())?;
        validate_library(&library)?;
        return Ok(library);
    }
    let schema_version = match root.get("schema_version") {
        None => 1,
        Some(value) => parse_version(value, "schema_version")?,
    };
    if schema_version > 1 {
        return Err(format!(
            "Versión futura de esquema no compatible: {schema_version}"
        ));
    }
    let id_text = required_string(&root, "id", "biblioteca")?.to_owned();
    let name = required_string(&root, "name", "biblioteca")?.to_owned();
    if name.trim().is_empty() {
        return Err("El nombre de biblioteca no puede estar vacío".into());
    }
    let games_value = match root.remove("games") {
        Some(value) => value
            .as_array()
            .cloned()
            .ok_or("El campo games debe ser un arreglo")?,
        None => return Err("Falta el campo obligatorio games".into()),
    };
    let mut lib = Library::new(
        LibraryId::new(id_text.clone()).map_err(|e| e.to_string())?,
        name,
    );
    lib.schema_version = schema_version;
    lib.legacy_metadata = Some(root);
    let mut ids = HashSet::new();
    let mut executables = HashSet::new();
    for row in games_value {
        let mut fields = row
            .as_table()
            .cloned()
            .ok_or("Juego heredado no es una tabla")?;
        let old_id = required_string(&fields, "id", "juego")?.to_owned();
        let name = required_string(&fields, "name", "juego")?.to_owned();
        if name.trim().is_empty() {
            return Err("El nombre del juego no puede estar vacío".into());
        }
        let executable = PathBuf::from(required_string(&fields, "executable", "juego")?);
        validate_legacy_optional_fields(&fields)?;
        let id = GameId::new(&old_id).map_err(|e| e.to_string())?;
        if !ids.insert(id) {
            return Err(format!("ID heredado ambiguo o duplicado: {old_id}"));
        }
        if !executables.insert(crate::domain::game::normalized_path(&executable)) {
            return Err(format!(
                "Ejecutable heredado duplicado: {}",
                executable.display()
            ));
        }
        let mut game = Game::new(id, name, executable).map_err(|e| e.to_string())?;
        game.legacy_id = Some(old_id);
        game.favorite = optional_bool(&fields, "favorite")?.unwrap_or(false);
        game.last_played = optional_u64(&fields, "last_played_unix")?.filter(|value| *value > 0);
        game.playtime_secs = optional_u64(&fields, "playtime_seconds")?.unwrap_or(0);
        let raw_args = optional_string(&fields, "launch_args")?
            .unwrap_or_default()
            .to_owned();
        game.args = parse_arguments(&raw_args)?;
        game.legacy_launch_args = Some(raw_args);
        game.legacy_metadata = Some(std::mem::take(&mut fields));
        game.source = GameSource::Manual;
        lib.games.push(game);
    }
    validate_library(&lib)?;
    Ok(lib)
}

fn parse_version(value: &toml::Value, field: &str) -> Result<u32, String> {
    let number = value
        .as_integer()
        .ok_or_else(|| format!("El campo {field} debe ser entero"))?;
    if number <= 0 {
        return Err(format!("El campo {field} debe ser positivo"));
    }
    u32::try_from(number).map_err(|_| format!("El campo {field} supera el límite permitido"))
}

fn required_string<'a>(table: &'a toml::Table, key: &str, owner: &str) -> Result<&'a str, String> {
    let value = table
        .get(key)
        .ok_or_else(|| format!("Falta {key} obligatorio en {owner}"))?;
    let text = value
        .as_str()
        .ok_or_else(|| format!("El campo {key} en {owner} debe ser texto"))?;
    if text.trim().is_empty() {
        return Err(format!("El campo {key} en {owner} no puede estar vacío"));
    }
    Ok(text)
}

fn optional_string<'a>(table: &'a toml::Table, key: &str) -> Result<Option<&'a str>, String> {
    table
        .get(key)
        .map(|value| {
            value
                .as_str()
                .ok_or_else(|| format!("El campo {key} debe ser texto"))
        })
        .transpose()
}

fn optional_bool(table: &toml::Table, key: &str) -> Result<Option<bool>, String> {
    table
        .get(key)
        .map(|value| {
            value
                .as_bool()
                .ok_or_else(|| format!("El campo {key} debe ser booleano"))
        })
        .transpose()
}

fn optional_u64(table: &toml::Table, key: &str) -> Result<Option<u64>, String> {
    table
        .get(key)
        .map(|value| {
            let number = value
                .as_integer()
                .ok_or_else(|| format!("El campo {key} debe ser entero"))?;
            u64::try_from(number).map_err(|_| format!("El campo {key} no puede ser negativo"))
        })
        .transpose()
}

fn validate_legacy_optional_fields(fields: &toml::Table) -> Result<(), String> {
    optional_bool(fields, "favorite")?;
    optional_u64(fields, "last_played_unix")?;
    optional_u64(fields, "playtime_seconds")?;
    optional_string(fields, "launch_args")?;
    Ok(())
}

fn validate_library(library: &Library) -> Result<(), String> {
    if library.id.is_empty() {
        return Err("El ID de biblioteca no puede estar vacío".into());
    }
    if library.name.trim().is_empty() {
        return Err("El nombre de biblioteca no puede estar vacío".into());
    }
    if library.version != 2 {
        return Err(format!(
            "Versión de biblioteca no compatible: {}",
            library.version
        ));
    }
    if library.schema_version > 1 {
        return Err(format!(
            "Versión futura de esquema no compatible: {}",
            library.schema_version
        ));
    }
    let mut ids = HashSet::new();
    let mut executables = HashSet::new();
    for game in &library.games {
        if game.name.trim().is_empty() {
            return Err("El nombre del juego no puede estar vacío".into());
        }
        if game.id.as_uuid().is_nil() {
            return Err("El UUID del juego no puede ser nil".into());
        }
        if game.install_dir.as_os_str().is_empty() || game.executable.as_os_str().is_empty() {
            return Err(format!("Juego {} contiene una ruta vacía", game.id));
        }
        if !ids.insert(game.id) {
            return Err(format!("ID UUID de juego duplicado: {}", game.id));
        }
        if !executables.insert(crate::domain::game::normalized_path(&game.executable)) {
            return Err(format!(
                "Ejecutable duplicado: {}",
                game.executable.display()
            ));
        }
    }
    Ok(())
}

fn parse_arguments(input: &str) -> Result<Vec<String>, String> {
    let mut args = Vec::new();
    let mut arg = String::new();
    let mut chars = input.chars().peekable();
    let mut quote = None;
    let mut started = false;
    while let Some(ch) = chars.next() {
        if let Some(q) = quote {
            if ch == q {
                quote = None;
                started = true;
            } else if ch == '\\' && chars.peek().is_some_and(|next| *next == q || *next == '\\') {
                arg.push(chars.next().unwrap_or_default());
                started = true;
            } else {
                arg.push(ch);
                started = true;
            }
        } else if ch == '"' || ch == '\'' {
            quote = Some(ch);
            started = true;
        } else if ch.is_whitespace() {
            if started {
                args.push(std::mem::take(&mut arg));
                started = false;
            }
        } else {
            arg.push(ch);
            started = true;
        }
    }
    if quote.is_some() {
        return Err("Comillas sin cerrar en argumentos heredados".into());
    }
    if started {
        args.push(arg);
    }
    Ok(args)
}
