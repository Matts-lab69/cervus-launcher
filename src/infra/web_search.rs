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

pub fn open_search(_store: SearchStore, _name: &str) -> Result<(), String> {
    Err("La búsqueda web en tiendas está deshabilitada por la política de privacidad".into())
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

    #[test]
    fn store_search_is_always_blocked() {
        for store in [
            SearchStore::Steam,
            SearchStore::Epic,
            SearchStore::Gog,
            SearchStore::Amazon,
            SearchStore::Itch,
        ] {
            for name in ["Juego", "", "  "] {
                assert_eq!(
                    open_search(store, name),
                    Err("La búsqueda web en tiendas está deshabilitada por la política de privacidad".into())
                );
            }
        }
    }
}
