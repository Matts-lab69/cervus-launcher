use cervus_launcher::ui::{GameRow, MainWindow};
use image::{ImageBuffer, Rgb};
use slint::platform::software_renderer::{
    MinimalSoftwareWindow, PremultipliedRgbaColor, RepaintBufferType, TargetPixel,
};
use slint::platform::{Platform, PlatformError, WindowAdapter, WindowEvent};
use slint::{ModelRc, PhysicalSize, VecModel};
use std::rc::Rc;

#[derive(Clone, Copy, Default)]
struct Pixel(u8, u8, u8);

impl TargetPixel for Pixel {
    fn blend(&mut self, color: PremultipliedRgbaColor) {
        let inverse = 255 - color.alpha as u32;
        self.0 = (color.red as u32 + self.0 as u32 * inverse / 255).min(255) as u8;
        self.1 = (color.green as u32 + self.1 as u32 * inverse / 255).min(255) as u8;
        self.2 = (color.blue as u32 + self.2 as u32 * inverse / 255).min(255) as u8;
    }

    fn from_rgb(red: u8, green: u8, blue: u8) -> Self {
        Self(red, green, blue)
    }
}

struct HeadlessPlatform(Rc<MinimalSoftwareWindow>);

impl Platform for HeadlessPlatform {
    fn create_window_adapter(&self) -> Result<Rc<dyn WindowAdapter>, PlatformError> {
        Ok(self.0.clone())
    }
}

fn game(index: usize) -> GameRow {
    let title = if index == 0 {
        "The Completely Fictional Chronicles of an Unreasonably Long Subtitle — Definitive Collector’s Edition with Extra Words"
    } else {
        "Fictional Adventure"
    };
    GameRow {
        id: format!("fixture-game-{index:03}").into(),
        name: format!("{title} {index}").into(),
        initial: "F".into(),
        tint: slint::Color::from_rgb_u8(0x55, 0x77, 0x99),
        cover: Default::default(),
        playtime: "123 h 45 min".into(),
        last_played: "Hace 2 días".into(),
        favorite: index == 0,
        running: false,
        missing: false,
        error: if index == 0 {
            "Error ficticio expandido: no se pudo iniciar el juego de ejemplo. La configuración simulada contiene una descripción extensa para comprobar el ajuste del texto, el salto de línea y la presentación de errores largos sin revelar rutas locales ni información personal. Revisa los parámetros de demostración y vuelve a intentarlo.".into()
        } else {
            String::new()
        }.into(),
        source: "Biblioteca de demostración".into(),
    }
}

fn save(window: &Rc<MinimalSoftwareWindow>, width: u32, height: u32, name: &str) {
    let mut pixels = vec![Pixel::default(); (width * height) as usize];
    window.request_redraw();
    window.draw_if_needed(|renderer| {
        renderer.render(&mut pixels, width as usize);
    });
    let bytes: Vec<u8> = pixels.iter().flat_map(|p| [p.0, p.1, p.2]).collect();
    let image: ImageBuffer<Rgb<u8>, _> = ImageBuffer::from_raw(width, height, bytes).unwrap();
    let output = std::env::var_os("CERVUS_FINAL_GALLERY_DIR")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| std::env::temp_dir().join("cervus-final-extra"));
    std::fs::create_dir_all(&output).unwrap();
    image.save(output.join(format!("{name}.png"))).unwrap();
}

#[test]
fn capture_final_gallery() {
    let window = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
    slint::platform::set_platform(Box::new(HeadlessPlatform(window.clone()))).unwrap();
    let ui = MainWindow::new().unwrap();
    if let Ok(accent) = std::env::var("CERVUS_GALLERY_ACCENT") {
        if accent == "#547bd1" {
            ui.set_resolved_accent(slint::Color::from_rgb_u8(0x54, 0x7b, 0xd1));
        } else if accent == "#35a889" {
            ui.set_resolved_accent(slint::Color::from_rgb_u8(0x35, 0xa8, 0x89));
        }
        ui.set_configured_accent(accent.into());
    }

    for count in [1, 15, 100] {
        let games: Vec<_> = (0..count).map(game).collect();
        ui.set_detail(games[0].clone());
        ui.set_games(ModelRc::new(VecModel::from(games)));
        ui.set_reduced_effects(true);
        for (theme_name, theme) in [("light", 1), ("dark", 2)] {
            ui.set_theme_mode(theme);
            for (scale_name, scale) in [("100", 1.0_f32), ("150", 1.5_f32)] {
                ui.set_card_size(1);
                for (panel_name, settings) in
                    [("closed", false), ("open", false), ("settings", true)]
                {
                    let selected = panel_name != "closed";
                    ui.set_selected_id(if selected { "fixture-game-000" } else { "" }.into());
                    ui.set_game_settings_open(settings);
                    let (width, height) = ((1280.0 * scale) as u32, (820.0 * scale) as u32);
                    window
                        .window()
                        .dispatch_event(WindowEvent::ScaleFactorChanged {
                            scale_factor: scale,
                        });
                    window.set_size(PhysicalSize::new(width, height));
                    window.window().dispatch_event(WindowEvent::Resized {
                        size: slint::LogicalSize::new(1280.0, 820.0),
                    });
                    save(
                        &window,
                        width,
                        height,
                        &format!("{count}-{theme_name}-{scale_name}-{panel_name}"),
                    );
                }
            }
        }
    }
}
