//! Static, side-effect-free desktop fixtures for visual QA.
//!
//! Run one scenario at a time under a real display server. The example never
//! creates an AppController, reads the user's library, or launches games.
use cervus_launcher::ui::{CandidateRow, FormData, GameRow, ImportRow, MainWindow};
use slint::{ComponentHandle, ModelRc, Timer, VecModel};
use std::time::Duration;

const SCENARIOS: &[&str] = &[
    "empty",
    "demo",
    "add",
    "import-folder",
    "import-steam",
    "edit",
    "remove",
    "settings",
    "about",
    "error",
    "toast",
];

fn arg(name: &str, fallback: &str) -> String {
    let mut args = std::env::args().skip(1);
    while let Some(value) = args.next() {
        if value == name {
            return args.next().unwrap_or_else(|| fallback.to_owned());
        }
    }
    fallback.to_owned()
}

fn game(id: &str, name: &str, tint: slint::Color, missing: bool, running: bool) -> GameRow {
    GameRow {
        id: id.into(),
        name: name.into(),
        initial: name.chars().next().unwrap_or('?').to_string().into(),
        tint,
        cover: Default::default(),
        playtime: "12 h 34 min".into(),
        last_played: "Hace 2 días".into(),
        favorite: id == "demo-1",
        running,
        missing,
        error: if missing {
            "No se encuentra el ejecutable".into()
        } else {
            "".into()
        },
        source: if id == "demo-2" {
            "Steam".into()
        } else {
            "Manual".into()
        },
    }
}

fn main() -> Result<(), slint::PlatformError> {
    let scenario = arg("--scenario", "demo");
    if !SCENARIOS.contains(&scenario.as_str()) {
        eprintln!(
            "Escenario inválido: {scenario}. Opciones: {}",
            SCENARIOS.join(", ")
        );
        std::process::exit(2);
    }
    let theme = arg("--theme", "light");
    if !["system", "light", "dark"].contains(&theme.as_str()) {
        eprintln!("Invalid theme `{theme}`; expected system, light, or dark.");
        std::process::exit(2);
    }
    let width = arg("--width", "820").parse::<i32>().unwrap_or(820).max(800);
    let height = arg("--height", "650")
        .parse::<i32>()
        .unwrap_or(650)
        .max(500);
    let timeout = arg("--timeout", "30").parse::<u64>().unwrap_or(30);

    let ui = MainWindow::new()?;
    ui.set_app_version(env!("CARGO_PKG_VERSION").into());
    ui.set_theme_mode(match theme.as_str() {
        "light" => 1,
        "dark" => 2,
        _ => 0,
    });
    ui.window()
        .set_size(slint::PhysicalSize::new(width as u32, height as u32));
    ui.set_loading(false);
    ui.set_busy(false);
    ui.set_form_valid(true);
    ui.set_data_path(r"C:\Demo\AppData\Roaming\Cervus".into());
    ui.set_status("Biblioteca lista · 0 en ejecución".into());

    let rows = if scenario == "demo"
        || scenario == "edit"
        || scenario == "remove"
        || scenario == "toast"
    {
        vec![
            game(
                "demo-1",
                "Aventura del Bosque",
                slint::Color::from_rgb_u8(53, 132, 228),
                false,
                false,
            ),
            game(
                "demo-2",
                "Crónicas de la Niebla",
                slint::Color::from_rgb_u8(46, 125, 99),
                false,
                true,
            ),
            game(
                "demo-3",
                "Misión Ñandú",
                slint::Color::from_rgb_u8(159, 93, 170),
                true,
                false,
            ),
        ]
    } else {
        vec![]
    };
    if scenario == "edit" || scenario == "remove" {
        ui.set_selected_id("demo-3".into());
        ui.set_detail(game(
            "demo-3",
            "Misión Ñandú",
            slint::Color::from_rgb_u8(159, 93, 170),
            true,
            false,
        ));
    }
    let total_games = rows.len() as i32;
    ui.set_games(ModelRc::new(VecModel::from(rows)));
    ui.set_total_games(total_games);
    if scenario == "error" {
        ui.set_load_error(
            "No se pudo cargar la biblioteca. Revisa los permisos de la carpeta.".into(),
        );
        ui.set_status("No se pudo guardar la biblioteca.".into());
        ui.set_status_error(true);
        ui.set_save_pending(true);
    }
    if scenario == "toast" {
        ui.set_status("Se guardaron los cambios correctamente.".into());
    }
    let form = FormData {
        name: "Misión Ñandú".into(),
        install_dir: r"C:\Games\Misión Ñandú".into(),
        executable: r"C:\Games\Misión Ñandú\juego principal.exe".into(),
        arguments: "--modo ventana".into(),
        working_dir: r"C:\Games\Misión Ñandú".into(),
        cover: r"C:\Games\Misión Ñandú\portada ñandú.png".into(),
        icon: Default::default(),
        open_steam_before_launch: false,
        notes: "Partida de prueba".into(),
        environment: "".into(),
    };
    ui.set_form_data(form);
    ui.set_candidates(ModelRc::new(VecModel::from(vec![CandidateRow {
        path: r"C:\Games\Misión Ñandú\juego principal.exe".into(),
        label: "juego principal.exe".into(),
        score: "98".into(),
        selected: true,
    }])));
    ui.set_imports(ModelRc::new(VecModel::from(vec![
        ImportRow {
            id: "folder-1".into(),
            name: "Aventura del Bosque".into(),
            detail: r"C:\Games\Aventura".into(),
            selected: true,
            enabled: true,
            warning: "".into(),
        },
        ImportRow {
            id: "folder-2".into(),
            name: "Misión Ñandú".into(),
            detail: r"C:\Games\Misión Ñandú".into(),
            selected: false,
            enabled: true,
            warning: "Elige un ejecutable".into(),
        },
    ])));
    ui.set_import_selected(true);
    ui.set_import_summary("2 juegos encontrados. Revisa la selección antes de importar.".into());
    let dialog = match scenario.as_str() {
        "add" => "add",
        "import-folder" => "folder-import",
        "import-steam" => "steam-import",
        "edit" => "edit",
        "remove" => "remove",
        "settings" => "settings",
        "about" => "about",
        _ => "",
    };
    if !dialog.is_empty() {
        let root = ui.clone_strong();
        Timer::single_shot(Duration::from_millis(250), move || {
            root.set_dialog(dialog.into());
        });
    }
    ui.on_action(|action, value| {
        eprintln!("Visual action: action={action}, value={value}");
    });
    ui.on_form_changed(|_| {});
    ui.on_submit_form(|| {});
    ui.on_candidate_selected(|_| {});
    ui.on_import_toggled(|_, _| {});
    ui.on_confirm_import(|| {});
    ui.on_preferences_changed(|section, sort, list, theme| {
        eprintln!("Visual preferences: section={section}, sort={sort}, list={list}, theme={theme}");
    });
    if timeout > 0 {
        Timer::single_shot(Duration::from_secs(timeout), || {
            let _ = slint::quit_event_loop();
        });
    }
    ui.show()?;
    ui.run()
}
