use crate::application::config::{AppConfig, VisualPreferences};

pub const DEFAULT_ACCENT: &str = "#e5484d";
pub const ACCENT_PRESETS: [&str; 8] = [
    "#e5484d", "#f06b5b", "#d99a2b", "#79a84a", "#35a889", "#329bb5", "#547bd1", "#9270c8",
];

pub fn normalize(preferences: &mut VisualPreferences) {
    if !is_valid_hex_color(&preferences.accent_color) {
        preferences.accent_color = DEFAULT_ACCENT.into();
    } else {
        preferences.accent_color.make_ascii_lowercase();
    }
    preferences.card_size = preferences.card_size.min(2);
}

pub fn update_config(
    current: &AppConfig,
    accent_color: String,
    use_system_accent: bool,
    reduced_effects: bool,
    card_size: i32,
) -> AppConfig {
    let mut next = current.clone();
    let accent_color = if is_valid_hex_color(&accent_color) {
        accent_color
    } else if is_valid_hex_color(&current.visual.accent_color) {
        current.visual.accent_color.clone()
    } else {
        DEFAULT_ACCENT.into()
    };
    next.visual = VisualPreferences {
        accent_color,
        use_system_accent,
        reduced_effects,
        card_size: card_size.clamp(0, 2) as u8,
    };
    normalize(&mut next.visual);
    next
}

pub fn is_valid_hex_color(value: &str) -> bool {
    value.len() == 7
        && value.starts_with('#')
        && value[1..].bytes().all(|byte| byte.is_ascii_hexdigit())
}

#[cfg(test)]
mod tests {
    use super::{normalize, update_config, ACCENT_PRESETS, DEFAULT_ACCENT};
    use crate::application::config::{AppConfig, VisualPreferences};

    #[test]
    fn deserializing_old_config_uses_visual_defaults() {
        let config: AppConfig = toml::from_str("schema_version = 1").unwrap();
        assert_eq!(config.visual, VisualPreferences::default());
    }

    #[test]
    fn visual_update_preserves_nonvisual_preferences_and_normalizes_inputs() {
        let mut config = AppConfig::new();
        config.search_filter = "keep search".into();
        config.section = 3;
        let next = update_config(&config, "not-a-color".into(), true, true, 20);
        assert_eq!(next.search_filter, "keep search");
        assert_eq!(next.section, 3);
        assert_eq!(next.visual.accent_color, DEFAULT_ACCENT);
        assert_eq!(next.visual.card_size, 2);
    }

    #[test]
    fn invalid_update_keeps_previous_valid_configured_accent() {
        let mut config = AppConfig::new();
        config.visual.accent_color = "#35a889".into();
        let next = update_config(&config, "invalid".into(), false, false, 1);
        assert_eq!(next.visual.accent_color, "#35a889");
    }

    #[test]
    fn normalization_accepts_hex_case_and_rejects_injection() {
        let mut visual = VisualPreferences {
            accent_color: "#ABCDEF".into(),
            card_size: 255,
            ..Default::default()
        };
        normalize(&mut visual);
        assert_eq!(visual.accent_color, "#abcdef");
        assert_eq!(visual.card_size, 2);
        visual.accent_color = "#fff;".into();
        normalize(&mut visual);
        assert_eq!(visual.accent_color, DEFAULT_ACCENT);
    }

    #[test]
    fn accent_presets_match_the_approved_contract() {
        assert_eq!(
            ACCENT_PRESETS,
            [
                "#e5484d", "#f06b5b", "#d99a2b", "#79a84a", "#35a889", "#329bb5", "#547bd1",
                "#9270c8"
            ]
        );
    }
}
