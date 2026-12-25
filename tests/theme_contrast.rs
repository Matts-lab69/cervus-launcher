//! WCAG contrast and source contracts for the real Slint theme and controls.
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};

slint::slint! {
    import { Theme } from "ui/theme.slint";
    export component ContrastProbe inherits Window {
        in property <color> accent-value;
        in property <color> background-value;
        out property <color> indicator-value: Theme.accent-indicator(root.accent-value, root.background-value);
    }
}

const THEME_SOURCE: &str = include_str!("../ui/theme.slint");
const TEXT_CONTRAST: f64 = 4.5;
const NON_TEXT_CONTRAST: f64 = 3.0;

fn source_colors() -> HashMap<String, [u8; 3]> {
    THEME_SOURCE
        .lines()
        .filter_map(|line| {
            let line = line.trim();
            let (name, value) = line
                .strip_prefix("out property <color> ")?
                .split_once(':')?;
            let hex = value.trim().strip_prefix('#')?.trim_end_matches(';');
            if hex.len() != 6 {
                return None;
            }
            let rgb = [0, 2, 4].map(|offset| u8::from_str_radix(&hex[offset..offset + 2], 16).ok());
            Some((name.trim().to_owned(), [rgb[0]?, rgb[1]?, rgb[2]?]))
        })
        .collect()
}

fn relative_luminance(rgb: [u8; 3]) -> f64 {
    let linear = rgb.map(|channel| {
        let value = f64::from(channel) / 255.0;
        if value <= 0.04045 {
            value / 12.92
        } else {
            ((value + 0.055) / 1.055).powf(2.4)
        }
    });
    0.2126 * linear[0] + 0.7152 * linear[1] + 0.0722 * linear[2]
}

fn contrast_ratio(foreground: [u8; 3], background: [u8; 3]) -> f64 {
    let (foreground, background) = (
        relative_luminance(foreground),
        relative_luminance(background),
    );
    (foreground.max(background) + 0.05) / (foreground.min(background) + 0.05)
}

#[test]
fn contrast_calculation_matches_wcag_black_and_white_reference() {
    assert!((contrast_ratio([0, 0, 0], [255, 255, 255]) - 21.0).abs() < 0.001);
}

#[test]
fn all_contrasts_used_by_slint_controls_meet_their_thresholds() {
    let presets = cervus_launcher::ui::visual_preferences::ACCENT_PRESETS;
    let theme = THEME_SOURCE;
    assert!(theme.contains("public pure function foreground-on(value: color)"));
    assert!(theme.contains("Math.pow((value + 0.055) / 1.055, 2.4)"));
    assert!(theme.contains("0.2126 * self.linear-channel(value.red) + 0.7152 * self.linear-channel(value.green) + 0.0722 * self.linear-channel(value.blue)"));
    assert!(theme.contains("self.foreground-on(self.accent)"));
    assert!(theme.contains("self.resolved-accent.with-alpha(1.0).mix(#ffffff, 1.0 - amount)"));
    assert!(theme.contains("pressed ? 0.10 : hovered ? 0.05 : 0.0"));
    assert!(theme.contains(">= ((l + 0.05) / 0.05) ? #ffffff : #000000"));
    let button = fs::read_to_string(
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("ui/components/StyledButton.slint"),
    )
    .unwrap();
    assert!(button.contains("Theme.foreground-on(parent.background)"));
    assert!(button.contains("Theme.accent-pressed"));

    // Accent control labels use the selected foreground against the opaque,
    // effective state fill (not a separately alpha-composited accent token).
    for preset in presets.into_iter().chain(["#123456", "#abcdef"]) {
        let accent = parse_hex(preset).unwrap();
        for amount in [0.0, 0.05, 0.10] {
            let fill = mix_white(accent, amount);
            let black = contrast_ratio([0, 0, 0], fill);
            let white = contrast_ratio([255, 255, 255], fill);
            let chosen = if black >= white { black } else { white };
            assert!(
                chosen >= TEXT_CONTRAST,
                "{preset} state mix {amount}: {chosen:.2}:1"
            );
        }
    }
    let colors = source_colors();
    let text_pairs = [
        ("text", "background"),
        ("text", "surface"),
        ("text", "surface-raised"),
        ("input-text", "input"),
        ("button-text", "button"),
        ("button-text", "button-hover"),
        ("button-text", "button-pressed"),
        ("secondary", "background"),
        ("secondary", "surface"),
        ("secondary", "surface-raised"),
        ("secondary", "input"),
        ("secondary", "button"),
        ("secondary", "button-hover"),
        ("secondary", "button-pressed"),
        // Normal text remains checked on the raised surface in both modes.
        ("text", "surface-raised"),
        ("success", "surface"),
        ("success", "surface-raised"),
        ("warning", "surface"),
        ("warning", "surface-raised"),
        ("error", "surface"),
        ("error", "surface-raised"),
        ("on-error", "error"),
        ("on-error", "error-hover"),
        ("on-error", "error-pressed"),
        ("disabled-text", "button-disabled"),
        ("placeholder", "input"),
        ("placeholder", "background"),
        ("placeholder", "surface"),
        ("placeholder", "surface-raised"),
        ("text", "selection"),
        ("thumbnail-foreground", "thumbnail-background"),
        ("disabled-text", "input"),
        ("disabled-text", "background"),
        ("disabled-text", "surface"),
        ("disabled-text", "surface-raised"),
        // Destructive actions keep the neutral button fill and use the error
        // color as their discreet label, including interactive states.
        ("error", "button"),
        ("error", "button-hover"),
        ("error", "button-pressed"),
    ];
    let indicator_pairs = [
        ("border", "input"),
        ("border", "surface"),
        ("border", "surface-raised"),
    ];
    let mut lowest_text = (f64::INFINITY, String::new());
    let mut lowest_indicator = (f64::INFINITY, String::new());
    let mut failures = Vec::new();
    for mode in ["light", "dark"] {
        for &(fg, bg) in &text_pairs {
            measure_pair(
                &colors,
                mode,
                fg,
                bg,
                TEXT_CONTRAST,
                &mut lowest_text,
                &mut failures,
            );
        }
        for &(fg, bg) in &indicator_pairs {
            measure_pair(
                &colors,
                mode,
                fg,
                bg,
                NON_TEXT_CONTRAST,
                &mut lowest_indicator,
                &mut failures,
            );
        }
        check_composites(mode, &mut lowest_text, &mut failures);
        check_colored_focus(mode, &colors, &mut lowest_indicator, &mut failures);
    }
    println!(
        "Lowest text contrast: {:.2}:1 ({})",
        lowest_text.0, lowest_text.1
    );
    println!(
        "Lowest meaningful non-text contrast: {:.2}:1 ({})",
        lowest_indicator.0, lowest_indicator.1
    );
    assert!(
        failures.is_empty(),
        "Contrast failures:\n{}",
        failures.join("\n")
    );
}

fn check_colored_focus(
    mode: &str,
    colors: &HashMap<String, [u8; 3]>,
    lowest: &mut (f64, String),
    failures: &mut Vec<String>,
) {
    for (role, background_role) in [("focus-on-accent", "accent"), ("focus-on-error", "error")] {
        let base = if background_role == "accent" {
            parse_hex("#e5484d").unwrap()
        } else {
            resolved_theme_color(colors, mode, background_role).1
        };
        // Slint Color.mix applies `factor` to `self`, not to `other`.
        let darker = mix_black(base, 0.84);
        let lighter = mix_white(base, 0.84);
        let foreground = if contrast_ratio(darker, base) >= contrast_ratio(lighter, base) {
            darker
        } else {
            lighter
        };
        let states = if background_role == "accent" {
            vec![
                ("accent", base),
                ("accent-hover", mix_white(base, 0.05)),
                ("accent-pressed", mix_white(base, 0.10)),
            ]
        } else {
            ["error", "error-hover", "error-pressed"]
                .map(|state| (state, resolved_theme_color(colors, mode, state).1))
                .to_vec()
        };
        for (state, background) in states {
            let ratio = contrast_ratio(foreground, background);
            println!("Theme.{role} on Theme.{state} ({mode}): {ratio:.2}:1 (3.0:1)");
            record_ratio(
                ratio,
                &format!("Theme.{role} on Theme.{state} ({mode})"),
                NON_TEXT_CONTRAST,
                lowest,
                failures,
            );
        }
    }
}

#[test]
fn settings_tab_text_icons_and_focus_use_their_rendered_theme_combinations() {
    let settings = fs::read_to_string(
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("ui/components/GameDetail.slint"),
    )
    .unwrap();
    let tab = settings
        .split_once("component SettingsTab inherits FocusScope {")
        .expect("Falta el componente SettingsTab")
        .1
        .split_once("component ")
        .expect("Falta el componente posterior a SettingsTab")
        .0;
    assert!(tab.contains("icon-color: root.selected ? Theme.accent-indicator(Theme.accent, Theme.surface) : Theme.button-text;"));
    assert!(tab.contains("Text { text: root.label; color: root.selected ? Theme.accent-indicator(Theme.accent, Theme.surface) : Theme.button-text;"));
    assert!(tab.contains("border-color: Theme.accent-indicator(Theme.accent, Theme.surface);"));
    assert!(tab.contains("background: root.selected ? Theme.accent-indicator(Theme.accent, Theme.surface) : transparent;"));
    let bar = settings
        .split_once("settings-icon-bar := Rectangle {")
        .expect("Falta la barra de pestañas de ajustes")
        .1
        .split_once("SettingsTab {")
        .expect("La barra de ajustes no contiene pestañas")
        .0;
    assert!(bar.contains("background: Theme.surface;"));

    let colors = source_colors();
    let accent = parse_hex("#e5484d").unwrap(); // Theme.resolved-accent source default.
    for mode in ["light", "dark"] {
        let surface = resolved_theme_color(&colors, mode, "surface").1;
        let button_text = resolved_theme_color(&colors, mode, "button-text").1;
        for (state, foreground, background) in [
            ("unselected tab icon", button_text, surface),
            ("selected tab icon", accent, surface),
            ("selected tab indicator", accent, surface),
        ] {
            let ratio = contrast_ratio(foreground, background);
            println!("Settings tab {mode} {state} on Theme.surface: {ratio:.2}:1 (3.0:1 non-text)");
            assert!(ratio >= NON_TEXT_CONTRAST, "{mode} {state}: {ratio:.2}:1");
        }

        // Follow Theme.focus-tone() for the source-default accent and mode's
        // actual opaque neutral fills, then check the focus ring against all
        // relevant rendered surfaces. Runtime-custom accents are not covered.
        let neutral = ["input", "button", "button-hover", "button-pressed"]
            .map(|role| resolved_theme_color(&colors, mode, role).1);
        let darker = mix_black(accent, 0.6);
        let lighter = mix_white(accent, 0.6);
        let min_candidate = |candidate| {
            neutral
                .iter()
                .map(|background| contrast_ratio(candidate, *background))
                .fold(f64::INFINITY, f64::min)
        };
        let focus = if min_candidate(accent) >= 3.0 {
            accent
        } else if min_candidate(darker) >= 3.0 {
            darker
        } else if min_candidate(lighter) >= 3.0 {
            lighter
        } else {
            mix_white(accent, 0.84)
        };
        for role in [
            "input",
            "surface",
            "surface-raised",
            "button",
            "button-hover",
            "button-pressed",
        ] {
            let background = resolved_theme_color(&colors, mode, role).1;
            let ratio = contrast_ratio(focus, background);
            println!("Theme.focus {mode} on Theme.{role}: {ratio:.2}:1 (3.0:1)");
            assert!(
                ratio >= NON_TEXT_CONTRAST,
                "Theme.focus {mode} on {role}: {ratio:.2}:1"
            );
        }
    }
    println!("Not computed: custom runtime accents and system-palette mode 0; Theme.resolved-accent / SystemPalette are runtime inputs.");
}

#[test]
fn runtime_accent_labels_tabs_and_focus_meet_contrast_in_both_modes() {
    let colors = source_colors();
    let presets = cervus_launcher::ui::visual_preferences::ACCENT_PRESETS;
    let accents = presets
        .into_iter()
        .chain([
            "#123456", "#abcdef", "#d99a2b", "#000000", "#ffffff", "#808080", "#00ff00", "#0000ff",
        ])
        .map(|hex| (hex, parse_hex(hex).unwrap()));

    for mode in ["light", "dark"] {
        let neutral_surfaces = ["background", "surface", "surface-raised"]
            .map(|role| resolved_theme_color(&colors, mode, role).1);
        let focus_surfaces = ["input", "button", "button-hover", "button-pressed"]
            .map(|role| resolved_theme_color(&colors, mode, role).1);

        for (hex, accent) in accents.clone() {
            for (state, fill) in [
                ("normal", accent),
                ("hover", mix_white(accent, 0.05)),
                ("pressed", mix_white(accent, 0.10)),
            ] {
                // Theme.foreground-on() is resolved against each effective state fill.
                let text =
                    if contrast_ratio([0, 0, 0], fill) >= contrast_ratio([255, 255, 255], fill) {
                        [0, 0, 0]
                    } else {
                        [255, 255, 255]
                    };
                let ratio = contrast_ratio(text, fill);
                assert!(
                    ratio >= TEXT_CONTRAST,
                    "runtime accent {hex} {mode} {state} label: {ratio:.2}:1"
                );
            }

            // Mirror Theme.accent-indicator(): preserve the accent where it
            // passes, otherwise move toward the higher-contrast endpoint.
            let surface = neutral_surfaces[1];
            let target =
                if contrast_ratio([255, 255, 255], surface) >= contrast_ratio([0, 0, 0], surface) {
                    [255, 255, 255]
                } else {
                    [0, 0, 0]
                };
            let selected_indicator = if contrast_ratio(accent, surface) >= NON_TEXT_CONTRAST {
                accent
            } else {
                (1..=10)
                    .map(|step| mix_toward(accent, target, 1.0 - f64::from(step) / 10.0))
                    .find(|candidate| contrast_ratio(*candidate, surface) >= NON_TEXT_CONTRAST)
                    .unwrap_or(target)
            };
            assert!(
                contrast_ratio(selected_indicator, surface) >= NON_TEXT_CONTRAST,
                "runtime accent {hex} {mode} selected-tab indicator: {:.2}:1",
                contrast_ratio(selected_indicator, surface)
            );

            // Slint mix() weights self by its factor: 0.4 self means 0.6 black/
            // white, and the 0.16-self fallback means 0.84 white.
            let darker = mix_black(accent, 0.6);
            let lighter = mix_white(accent, 0.6);
            let minimum = |candidate| {
                focus_surfaces
                    .iter()
                    .map(|background| contrast_ratio(candidate, *background))
                    .fold(f64::INFINITY, f64::min)
            };
            let focus = if minimum(accent) >= NON_TEXT_CONTRAST {
                accent
            } else if minimum(darker) >= NON_TEXT_CONTRAST {
                darker
            } else if minimum(lighter) >= NON_TEXT_CONTRAST {
                lighter
            } else {
                mix_white(accent, 0.84)
            };
            for (index, background) in focus_surfaces.iter().enumerate() {
                let ratio = contrast_ratio(focus, *background);
                assert!(
                    ratio >= NON_TEXT_CONTRAST,
                    "runtime accent {hex} {mode} focus surface {index}: {ratio:.2}:1"
                );
            }

            // Normal/muted labels must remain legible on each principal neutral surface.
            for label in [
                resolved_theme_color(&colors, mode, "text").1,
                resolved_theme_color(&colors, mode, "secondary").1,
            ] {
                for background in neutral_surfaces {
                    assert!(contrast_ratio(label, background) >= TEXT_CONTRAST);
                }
            }
        }
    }

    assert!(THEME_SOURCE.contains("out property <color> focus: self.focus-tone();"));
    assert!(THEME_SOURCE.contains(
        "public pure function accent-indicator(value: color, background: color) -> color"
    ));
    assert!(
        THEME_SOURCE.contains("out property <color> accent-text: self.foreground-on(self.accent);")
    );
    assert!(THEME_SOURCE.contains("self.accent-fill(true, false)"));
    println!("Scope: source-default neutral surfaces plus listed preset/test accents. Runtime system palettes and arbitrary runtime-generated accent values are not exhaustively covered.");
}

fn rgba_property(name: &str, mode: &str) -> ([u8; 3], f64) {
    let line = THEME_SOURCE
        .lines()
        .find(|line| {
            line.trim()
                .starts_with(&format!("out property <color> {name}:"))
        })
        .unwrap_or_else(|| panic!("Missing {name}"));
    let rhs = line.split_once(':').unwrap().1;
    let literals = rhs
        .split(|c: char| !c.is_ascii_hexdigit() && c != '#')
        .filter(|s| s.len() == 7 || s.len() == 9)
        .collect::<Vec<_>>();
    let index = if rhs.contains("dark ?") && mode == "dark" {
        0
    } else {
        literals.len().saturating_sub(1)
    };
    let literal = literals
        .get(index)
        .unwrap_or_else(|| panic!("No RGBA literal for {name}"));
    let hex = &literal[1..];
    let rgb = [0, 2, 4].map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap());
    let alpha = if hex.len() == 8 {
        u8::from_str_radix(&hex[6..8], 16).unwrap() as f64 / 255.0
    } else {
        1.0
    };
    (rgb, alpha)
}

fn composite(fg: [u8; 3], alpha: f64, bg: [u8; 3]) -> [u8; 3] {
    std::array::from_fn(|i| (fg[i] as f64 * alpha + bg[i] as f64 * (1.0 - alpha)).round() as u8)
}

fn check_composites(mode: &str, lowest: &mut (f64, String), failures: &mut Vec<String>) {
    let base_name = if mode == "dark" {
        "dark-background"
    } else {
        "light-background"
    };
    let base = source_colors()
        .get(base_name)
        .copied()
        .unwrap_or_else(|| parse_hex(if mode == "dark" { "#0d0a0c" } else { "#f6f2f3" }).unwrap());
    let mut aurora = base;
    for name in [
        "aurora-red",
        "aurora-maroon",
        "aurora-pink",
        "aurora-orange",
    ] {
        let (rgb, a) = rgba_property(name, mode);
        aurora = composite(rgb, a, aurora);
    }
    for glass in ["surface-glass", "surface-glass-hover"] {
        let (white, alpha) = rgba_property(glass, mode);
        let background = composite(white, alpha, aurora);
        for foreground in [
            if mode == "dark" {
                "dark-text"
            } else {
                "light-text"
            },
            "text-muted",
        ] {
            let (fg, _) = rgba_property(foreground, mode);
            let ratio = contrast_ratio(fg, background);
            record_ratio(
                ratio,
                &format!("{foreground} on {mode} {glass} over all aurora stops"),
                TEXT_CONTRAST,
                lowest,
                failures,
            );
        }
    }
    let (scrim, alpha) = rgba_property("scrim", mode);
    let covered = composite([255, 255, 255], 1.0 - alpha, [255, 255, 255]);
    let covered = composite(scrim, alpha, covered);
    let white = parse_hex("#ffffff").unwrap();
    let muted = parse_hex("#e8dbe0").unwrap();
    for fg in [white, muted] {
        let ratio = contrast_ratio(fg, covered);
        record_ratio(
            ratio,
            "cover text on white cover under source scrim",
            TEXT_CONTRAST,
            lowest,
            failures,
        );
    }
}

fn record_ratio(
    ratio: f64,
    pair: &str,
    threshold: f64,
    lowest: &mut (f64, String),
    failures: &mut Vec<String>,
) {
    if ratio < lowest.0 {
        *lowest = (ratio, pair.into());
    }
    if ratio < threshold {
        failures.push(format!(
            "Insufficient contrast for {pair}: {ratio:.2}:1; required {threshold:.1}:1"
        ));
    }
}

fn parse_hex(hex: &str) -> Option<[u8; 3]> {
    let hex = hex.strip_prefix('#')?;
    if hex.len() != 6 {
        return None;
    }
    Some(
        [0, 2, 4]
            .map(|offset| u8::from_str_radix(&hex[offset..offset + 2], 16).ok())
            .map(|v| v.unwrap()),
    )
}

fn mix_white(rgb: [u8; 3], amount: f64) -> [u8; 3] {
    rgb.map(|channel| (f64::from(channel) * (1.0 - amount) + 255.0 * amount).round() as u8)
}

fn mix_black(rgb: [u8; 3], amount: f64) -> [u8; 3] {
    rgb.map(|channel| (f64::from(channel) * (1.0 - amount)).round() as u8)
}

fn mix_toward(rgb: [u8; 3], target: [u8; 3], target_amount: f64) -> [u8; 3] {
    std::array::from_fn(|index| {
        (f64::from(rgb[index]) * (1.0 - target_amount) + f64::from(target[index]) * target_amount)
            .round() as u8
    })
}

#[test]
fn input_and_sidebar_indicators_contrast_with_effective_opaque_fills() {
    i_slint_backend_testing::init_integration_test_with_system_time();
    let probe = ContrastProbe::new().unwrap();
    let input = include_str!("../ui/components/TextInput.slint");
    let sidebar = include_str!("../ui/components/Sidebar.slint");
    assert!(input.contains("icon-color: Theme.accent-indicator(Theme.accent, Theme.input)"));
    assert_eq!(
        sidebar
            .matches("Theme.accent.with-alpha(1.0).mix(Theme.surface, 0.18)")
            .count(),
        2
    );
    assert_eq!(
        sidebar
            .matches("Theme.accent-indicator(Theme.accent, parent.background)")
            .count(),
        3
    );

    let colors = source_colors();
    for mode in ["light", "dark"] {
        let surface = resolved_theme_color(&colors, mode, "surface").1;
        let input_background = resolved_theme_color(&colors, mode, "input").1;
        for hex in cervus_launcher::ui::visual_preferences::ACCENT_PRESETS
            .into_iter()
            .chain(["#ffffff", "#000000", "#808080", "#00ff00", "#123456"])
        {
            let accent = parse_hex(hex).unwrap();
            let selected_background = mix_toward(surface, accent, 0.18);
            for background in [input_background, selected_background] {
                probe.set_accent_value(slint::Color::from_rgb_u8(accent[0], accent[1], accent[2]));
                probe.set_background_value(slint::Color::from_rgb_u8(
                    background[0],
                    background[1],
                    background[2],
                ));
                let actual = probe.get_indicator_value();
                let indicator = [actual.red(), actual.green(), actual.blue()];
                assert!(
                    contrast_ratio(indicator, background) >= NON_TEXT_CONTRAST,
                    "{mode} {hex} {background:?}"
                );
            }
        }
    }
}

fn measure_pair(
    colors: &HashMap<String, [u8; 3]>,
    mode: &str,
    foreground_role: &str,
    background_role: &str,
    threshold: f64,
    lowest: &mut (f64, String),
    failures: &mut Vec<String>,
) {
    let (foreground_token, foreground) = resolved_theme_color(colors, mode, foreground_role);
    let (background_token, background) = resolved_theme_color(colors, mode, background_role);
    let ratio = contrast_ratio(foreground, background);
    let pair = format!("{foreground_token} on {background_token}");
    println!("Contrast {pair}: {ratio:.2}:1 (required {threshold:.1}:1)");
    if ratio < lowest.0 {
        *lowest = (ratio, pair.clone());
    }
    if ratio < threshold {
        failures.push(format!(
            "Insufficient contrast for {pair}: {ratio:.2}:1; required {threshold:.1}:1"
        ));
    }
}

// Resolve only source-defined, mode-specific values. Dynamic colors that
// depend on runtime accent/system palette are reported as non-computable.
fn resolved_theme_color(
    colors: &HashMap<String, [u8; 3]>,
    mode: &str,
    role: &str,
) -> (String, [u8; 3]) {
    let property = match role {
        "secondary" => "text-muted",
        "input-text" => "input-text",
        "button-text" => "button-text",
        _ => role,
    };
    let token = format!("{mode}-{role}");
    if let Some(value) = colors.get(&token) {
        return (token, *value);
    }
    let (value, alpha) = rgba_property(property, mode);
    assert_eq!(alpha, 1.0, "Expected opaque resolved token {property}");
    (format!("Theme.{role} ({mode})"), value)
}

#[test]
fn ui_uses_theme_tokens_and_custom_controls_for_color_bearing_widgets() {
    assert!(
        THEME_SOURCE.contains("export global Theme"),
        "The UI theme must be exported as the Theme global"
    );
    assert!(
        THEME_SOURCE.contains("SystemPalette.color-scheme"),
        "System theme mode must follow Slint's system palette"
    );

    let ui_root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("ui");
    let mut slint_files = Vec::new();
    collect_slint_files(&ui_root, &mut slint_files);
    assert!(
        !slint_files.is_empty(),
        "Expected Slint source files under ui/"
    );

    for path in slint_files {
        let relative = path
            .strip_prefix(&ui_root)
            .unwrap_or(&path)
            .display()
            .to_string();
        let source = fs::read_to_string(&path)
            .unwrap_or_else(|error| panic!("Could not read {relative}: {error}"));
        if path != ui_root.join("theme.slint") {
            assert_no_inline_hex_colors(&source, &relative);
        }
        assert_no_std_color_widgets(&source, &relative);
    }
}

#[test]
fn search_focus_is_forwarded_to_the_native_text_input() {
    let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let main = fs::read_to_string(manifest_dir.join("ui/main.slint"))
        .expect("Could not read ui/main.slint");
    let text_input = fs::read_to_string(manifest_dir.join("ui/components/TextInput.slint"))
        .expect("Could not read TextInput.slint");
    let header = fs::read_to_string(manifest_dir.join("ui/components/HeaderBar.slint"))
        .expect("Could not read HeaderBar.slint");

    assert!(
        main.contains("forward-focus: window-focus;"),
        "MainWindow must forward focus to its window focus scope"
    );
    assert!(
        text_input.contains("forward-focus: input;"),
        "The themed text input must forward focus to its native input"
    );
    assert!(
        !text_input.contains("TouchArea"),
        "The text input must not place a touch overlay over the native input"
    );
    assert!(main.contains("event.modifiers.control && event.text == \"f\""));
    assert!(main.contains("focus-search-request += 1"));
    assert!(header.contains("TheTextInput as TextInput"));
    assert!(header.contains("search-input := TextInput"));
    assert!(header.contains("search-input.focus()"));
    assert!(header.contains("search-changed(root.search)"));
}

#[test]
fn semantic_controls_have_accessible_roles_and_labels() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let input = fs::read_to_string(root.join("ui/components/TextInput.slint")).unwrap();
    let selector = fs::read_to_string(root.join("ui/components/StyledSelector.slint")).unwrap();
    let mut main = fs::read_to_string(root.join("ui/main.slint")).unwrap();
    for component in [
        "GameFormDialog",
        "SettingsDialog",
        "LibraryToolbar",
        "Sidebar",
        "HeaderBar",
    ] {
        main.push_str(
            &fs::read_to_string(root.join(format!("ui/components/{component}.slint"))).unwrap(),
        );
    }
    assert!(
        input.contains("accessible-role: text-input;")
            && input.contains("accessible-label: root.accessible-name;")
    );
    assert!(
        selector.contains("accessible-role: combobox;")
            && selector.contains("accessible-label: root.accessible-name;")
    );
    for label in [
        "name",
        "install-dir",
        "executable",
        "arguments",
        "cover",
        "sort-order",
        "appearance",
        "grid-view",
        "list-view",
    ] {
        assert!(
            main.contains(&format!("accessible-name: Texts.{label};")),
            "Missing accessible label for {label}"
        );
    }
    let form = fs::read_to_string(root.join("ui/components/GameFormDialog.slint")).unwrap();
    assert!(!form.contains("accessible-name: Texts.working-dir;"));
    assert!(!form.contains("accessible-name: Texts.notes;"));
    let header = fs::read_to_string(root.join("ui/components/HeaderBar.slint")).unwrap();
    assert!(header.contains("accessible-name: Texts.search-placeholder;"));
}

#[test]
fn error_banner_buttons_use_semantic_on_error_variant() {
    let main = fs::read_to_string(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("ui/main.slint"))
        .unwrap();
    let button = fs::read_to_string(
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("ui/components/StyledButton.slint"),
    )
    .unwrap();
    assert_eq!(main.matches("on-error: true;").count(), 2);
    assert!(button.contains("property <bool> danger: root.on-error || root.destructive;"));
    assert!(button.contains("root.danger ? Theme.error.with-alpha(0.55)"));
    assert!(button.contains("root.danger ? Theme.error : root.accent"));
}

#[test]
fn game_card_enter_and_space_dispatch_activation_callbacks() {
    let card = fs::read_to_string(
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("ui/components/GameCard.slint"),
    )
    .unwrap();
    assert!(card.contains("if event.text == \" \" { root.clicked(); root.activated(); accept }"));
    assert!(card
        .contains("else if event.text == Key.Return { root.clicked(); root.activated(); accept }"));
    assert!(card.contains("else { reject }"));
    assert!(card.contains("accessible-role: button;"));
    assert!(card.contains("accessible-label: root.name;"));
    assert!(card.contains("focus-scope.has-focus"));
    assert!(card.contains("accessible-action-default => { root.clicked(); root.activated(); }"));
}

#[test]
fn import_scroll_content_tracks_fixed_rows_and_viewport_width() {
    let main = fs::read_to_string(
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("ui/components/ImportDialog.slint"),
    )
    .unwrap();
    assert!(main.contains("inherits ScrollView"));
    assert!(main.contains("content-width: self.width;"));
    assert!(main.contains("for game in root.imports"));
    assert!(main.contains("min-height: 60px;"));
    assert!(main.contains("width: 36px; accessible-name: game.name;"));
    assert!(main.contains("horizontal-stretch: 1;"));
    assert!(main.contains("wrap: word-wrap;"));
}

fn collect_slint_files(directory: &Path, files: &mut Vec<PathBuf>) {
    for entry in fs::read_dir(directory).expect("Could not read UI source directory") {
        let path = entry.expect("Could not read UI directory entry").path();
        if path.is_dir() {
            collect_slint_files(&path, files);
        } else if path
            .extension()
            .is_some_and(|extension| extension == "slint")
        {
            files.push(path);
        }
    }
}

fn assert_no_inline_hex_colors(source: &str, path: &str) {
    let bytes = source.as_bytes();
    for (index, byte) in bytes.iter().enumerate() {
        if *byte != b'#' || index + 7 > bytes.len() {
            continue;
        }
        let candidate = &bytes[index + 1..index + 7];
        if candidate.iter().all(u8::is_ascii_hexdigit) {
            panic!("Inline color literal found outside ui/theme.slint in {path}");
        }
    }
}

fn assert_no_std_color_widgets(source: &str, path: &str) {
    const FORBIDDEN: &[&str] = &["Button", "LineEdit", "ComboBox", "CheckBox"];
    for line in source
        .lines()
        .filter(|line| line.contains("from \"std-widgets.slint\""))
    {
        let imports = line
            .split_once('{')
            .and_then(|(_, tail)| tail.split_once('}'))
            .map(|(names, _)| names.split(',').map(str::trim).collect::<Vec<_>>())
            .unwrap_or_default();
        for widget in FORBIDDEN {
            assert!(
                !imports.contains(widget),
                "Color-bearing std widget `{widget}` imported in {path}; use its themed custom control"
            );
        }
    }
}
