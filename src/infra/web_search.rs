use crate::application::config::SearchStore;

pub fn search_url(store: SearchStore, name: &str) -> Option<String> {
    let query = name.trim();
    if query.is_empty() {
        return None;
    }
    let encoded = encode_query(query);
    let (base, suffix) = match store {
        SearchStore::Steam => ("https://store.steampowered.com/search/?term=", ""),
        SearchStore::Epic => (
            "https://store.epicgames.com/browse?q=",
            "&sortBy=relevancy&sortDir=DESC",
        ),
        SearchStore::Gog => ("https://www.gog.com/en/games?query=", ""),
        SearchStore::Amazon => ("https://www.amazon.com/s?k=", "&i=videogames"),
        SearchStore::Itch => ("https://itch.io/search?q=", ""),
    };
    Some(format!("{base}{encoded}{suffix}"))
}

fn encode_query(query: &str) -> String {
    let mut encoded = String::new();
    for byte in query.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~') {
            encoded.push(char::from(byte));
        } else {
            use std::fmt::Write;
            let _ = write!(encoded, "%{byte:02X}");
        }
    }
    encoded
}

#[cfg(windows)]
pub fn open_search(store: SearchStore, name: &str) -> Result<(), String> {
    let url = search_url(store, name).ok_or_else(|| "El nombre del juego está vacío".to_owned())?;
    let executable = crate::diagnostics::platform::system_directory()
        .map_err(str::to_owned)?
        .join("rundll32.exe");
    std::process::Command::new(executable)
        .args(["url.dll,FileProtocolHandler", &url])
        .spawn()
        .map(|_| ())
        .map_err(|error| format!("No se pudo abrir el navegador: {error}"))
}

#[cfg(not(windows))]
pub fn open_search(_store: SearchStore, _name: &str) -> Result<(), String> {
    Err("La apertura de búsquedas web está disponible solo en Windows".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_store_search_urls_with_encoded_names() {
        assert_eq!(
            search_url(SearchStore::Steam, "A B & C").unwrap(),
            "https://store.steampowered.com/search/?term=A%20B%20%26%20C"
        );
        assert_eq!(
            search_url(SearchStore::Itch, "Café").unwrap(),
            "https://itch.io/search?q=Caf%C3%A9"
        );
    }

    #[test]
    fn rejects_blank_names() {
        assert_eq!(search_url(SearchStore::Gog, "  "), None);
    }
}
