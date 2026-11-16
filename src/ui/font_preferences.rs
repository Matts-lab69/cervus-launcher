use std::sync::OnceLock;

static UI_FONT_FAMILY: OnceLock<String> = OnceLock::new();

pub fn ui_font_family() -> &'static str {
    UI_FONT_FAMILY.get_or_init(resolve_font_family)
}

#[cfg(windows)]
fn resolve_font_family() -> String {
    use winreg::enums::HKEY_LOCAL_MACHINE;
    use winreg::RegKey;

    let fonts = RegKey::predef(HKEY_LOCAL_MACHINE)
        .open_subkey("SOFTWARE\\Microsoft\\Windows NT\\CurrentVersion\\Fonts");
    let Ok(fonts) = fonts else {
        return "Segoe UI".into();
    };
    let has_font = |prefix: &str| {
        fonts
            .enum_values()
            .flatten()
            .any(|(name, _)| name.to_lowercase().starts_with(&prefix.to_lowercase()))
    };
    if has_font("Segoe UI Variable") {
        "Segoe UI Variable".into()
    } else {
        "Segoe UI".into()
    }
}

#[cfg(not(windows))]
fn resolve_font_family() -> String {
    String::new()
}

#[cfg(test)]
mod tests {
    #[cfg(not(windows))]
    use super::resolve_font_family;

    #[cfg(not(windows))]
    #[test]
    fn native_platform_uses_default_font_binding() {
        assert!(resolve_font_family().is_empty());
    }
}
