use cervus_launcher::ui::{GameRow, MainWindow};
use i_slint_backend_testing::ElementHandle;
use image::{ImageBuffer, Rgb};
use sha2::{Digest, Sha256};
use slint::platform::software_renderer::{
    MinimalSoftwareWindow, PremultipliedRgbaColor, RepaintBufferType, TargetPixel,
};
use slint::platform::{Platform, PlatformError, WindowAdapter, WindowEvent};
use slint::{LogicalPosition, PhysicalSize};
use slint::{ModelRc, VecModel};
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::time::Instant;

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

fn capture(window: &Rc<MinimalSoftwareWindow>, width: u32, height: u32, name: &str) -> [u8; 32] {
    let mut pixels = vec![Pixel::default(); (width * height) as usize];
    window.request_redraw();
    window.draw_if_needed(|renderer| {
        renderer.render(&mut pixels, width as usize);
    });
    let bytes: Vec<u8> = pixels
        .iter()
        .flat_map(|pixel| [pixel.0, pixel.1, pixel.2])
        .collect();
    let hash = Sha256::digest(&bytes).into();
    if let Some(output) = std::env::var_os("CERVUS_GAME_SETTINGS_CAPTURE_DIR") {
        let output = std::path::PathBuf::from(output);
        std::fs::create_dir_all(&output).unwrap();
        let image: ImageBuffer<Rgb<u8>, _> = ImageBuffer::from_raw(width, height, bytes).unwrap();
        image.save(output.join(format!("{name}.png"))).unwrap();
    }
    hash
}

fn click(window: &Rc<MinimalSoftwareWindow>, element: &ElementHandle) {
    let position = element.absolute_position();
    let size = element.size();
    let position = LogicalPosition::new(
        position.x + size.width / 2.0,
        position.y + size.height / 2.0,
    );
    window.window().dispatch_event(WindowEvent::PointerPressed {
        position,
        button: slint::platform::PointerEventButton::Left,
    });
    window
        .window()
        .dispatch_event(WindowEvent::PointerReleased {
            position,
            button: slint::platform::PointerEventButton::Left,
        });
}

fn simulated_game() -> GameRow {
    let name = "The Elder Scrolls V: Skyrim Special Edition — Anniversary Edition";
    GameRow {
        id: "simulated-long-title-game".into(),
        name: name.into(),
        initial: "T".into(),
        tint: slint::Color::from_rgb_u8(0x55, 0x77, 0x99),
        cover: Default::default(),
        playtime: "12345 horas y 59 minutos".into(),
        last_played: "Hace mucho tiempo en una fecha de ejemplo".into(),
        favorite: true,
        running: true,
        missing: false,
        error: "No se pudo iniciar el juego porque el archivo configurado no está disponible; comprueba la ubicación y vuelve a intentarlo.".into(),
        source: "Biblioteca de ejemplo con un origen de nombre muy largo".into(),
    }
}

fn gallery_game(id: &str, name: &str, initial: &str, playtime: &str, last_played: &str) -> GameRow {
    GameRow {
        id: id.into(),
        name: name.into(),
        initial: initial.into(),
        tint: slint::Color::from_rgb_u8(0x55, 0x77, 0x99),
        cover: Default::default(),
        playtime: playtime.into(),
        last_played: last_played.into(),
        favorite: false,
        running: false,
        missing: false,
        error: String::new().into(),
        source: "Steam".into(),
    }
}

#[test]
fn realistic_gallery_captures_categories_and_compact_scale() {
    let window = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
    slint::platform::set_platform(Box::new(HeadlessPlatform(window.clone()))).unwrap();
    let ui = MainWindow::new().unwrap();
    let games = vec![
        gallery_game(
            "gallery-hollow-knight",
            "Hollow Knight",
            "H",
            "28 h 14 min",
            "Hace 2 días",
        ),
        gallery_game(
            "gallery-celeste",
            "Celeste",
            "C",
            "12 h 36 min",
            "Hace 1 semana",
        ),
        gallery_game(
            "gallery-stardew-valley",
            "Stardew Valley",
            "S",
            "46 h 08 min",
            "Hace 3 días",
        ),
    ];
    let selected = games[0].clone();
    ui.set_games(ModelRc::new(VecModel::from(games)));
    ui.set_detail(selected.clone());
    ui.set_selected_id(selected.id.clone());
    ui.set_game_settings_open(true);
    ui.set_detail_size("2.8 GiB".into());
    ui.set_detail_install_path("/games/Hollow Knight".into());
    ui.set_total_games(3);
    ui.set_navigation_counts([3, 0, 3, 3].into());
    ui.set_status("Biblioteca lista · 3 juegos".into());
    ui.set_loading(false);
    ui.set_load_error("".into());

    for (theme, mode) in [("light", 1), ("dark", 2)] {
        ui.set_theme_mode(mode);
        window.set_size(PhysicalSize::new(1100, 760));
        window
            .window()
            .dispatch_event(WindowEvent::ScaleFactorChanged { scale_factor: 1.0 });
        window.window().dispatch_event(WindowEvent::Resized {
            size: slint::LogicalSize::new(1100.0, 760.0),
        });
        for category in 0..5 {
            ui.set_game_settings_category(category);
            let name = format!("realistic-wide-{theme}-category-{category}");
            capture(&window, 1100, 760, &name);
        }
    }

    window
        .window()
        .dispatch_event(WindowEvent::ScaleFactorChanged { scale_factor: 1.5 });
    window.set_size(PhysicalSize::new(1230, 975));
    window.window().dispatch_event(WindowEvent::Resized {
        size: slint::LogicalSize::new(820.0, 650.0),
    });
    ui.set_theme_mode(1);
    for (category, name) in [(0, "vista"), (2, "optimizacion"), (3, "estadisticas")] {
        ui.set_game_settings_category(category);
        capture(
            &window,
            1230,
            975,
            &format!("realistic-compact-dpi-1.50-{name}"),
        );
    }

    ui.set_theme_mode(1);
    ui.set_game_settings_category(0);
    ui.set_game_settings_open(false);
    window
        .window()
        .dispatch_event(WindowEvent::ScaleFactorChanged { scale_factor: 1.0 });
    window.set_size(PhysicalSize::new(1100, 760));
    window.window().dispatch_event(WindowEvent::Resized {
        size: slint::LogicalSize::new(1100.0, 760.0),
    });
    ui.set_sidebar_collapsed(false);
    capture(&window, 1100, 760, "realistic-sidebar-expanded-detail");
    ui.set_sidebar_collapsed(true);
    capture(&window, 1100, 760, "realistic-sidebar-collapsed-detail");
    ui.set_sidebar_collapsed(false);
    ui.set_selected_id("".into());
    capture(&window, 1100, 760, "realistic-library-no-detail");

    ui.set_selected_id(selected.id.clone());
    ui.set_game_settings_open(true);
    ui.set_game_settings_category(2);
    let detail_scroll = ElementHandle::find_by_element_id(&ui, "MainWindow::detail-scroll")
        .next()
        .expect("detail scroll container exists");
    let position = detail_scroll.absolute_position();
    let size = detail_scroll.size();
    window
        .window()
        .dispatch_event(WindowEvent::PointerScrolled {
            position: LogicalPosition::new(
                position.x + size.width / 2.0,
                position.y + size.height / 2.0,
            ),
            delta_x: 0.0,
            delta_y: -520.0,
        });
    capture(&window, 1100, 760, "realistic-optimization-panel-scrolled");
}

#[test]
fn compact_game_card_stays_inside_library_viewport() {
    let window = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
    slint::platform::set_platform(Box::new(HeadlessPlatform(window.clone()))).unwrap();
    let ui = MainWindow::new().unwrap();
    let game = simulated_game();
    ui.set_games(ModelRc::new(VecModel::from(vec![game.clone()])));
    ui.set_detail(game.clone());
    ui.set_selected_id(game.id);
    ui.set_game_settings_open(true);
    window.set_size(PhysicalSize::new(820, 650));
    window.window().dispatch_event(WindowEvent::Resized {
        size: slint::LogicalSize::new(820.0, 650.0),
    });
    capture(&window, 820, 650, "compact-card-geometry");
    let scroll = ElementHandle::find_by_element_id(&ui, "MainWindow::library-scroll")
        .next()
        .expect("library viewport exists");
    let card = ElementHandle::find_by_element_id(&ui, "GameGrid::game-card")
        .next()
        .expect("fixture game card exists");
    assert!(card.absolute_position().x >= scroll.absolute_position().x - 0.1);
    assert!(
        card.absolute_position().x + card.size().width
            <= scroll.absolute_position().x + scroll.size().width + 0.1
    );
    ui.set_game_settings_category(3);
    capture(&window, 820, 650, "compact-statistics-long");
}

fn render_matrix_partition(size_name: &str, logical_width: u32, logical_height: u32, scale: f32) {
    let window = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
    slint::platform::set_platform(Box::new(HeadlessPlatform(window.clone()))).unwrap();
    let ui = MainWindow::new().unwrap();
    ui.set_selected_id("simulated-long-title-game".into());
    ui.set_game_settings_open(true);

    let categories = [
        "Vista",
        "Lanzamiento",
        "Optimización",
        "Estadísticas",
        "Archivos",
    ];
    let empty_game = GameRow {
        id: "empty-fixture".into(),
        name: "Empty fixture".into(),
        initial: "E".into(),
        tint: slint::Color::from_rgb_u8(0x55, 0x77, 0x99),
        cover: Default::default(),
        playtime: "".into(),
        last_played: "".into(),
        favorite: false,
        running: false,
        missing: false,
        error: "".into(),
        source: "".into(),
    };
    let long_game = simulated_game();
    let mut names = HashSet::new();
    let mut all_hashes = HashMap::new();
    let started = Instant::now();
    let mut capture_count = 0;
    {
        let width = (logical_width as f32 * scale).round() as u32;
        let height = (logical_height as f32 * scale).round() as u32;
        window
            .window()
            .dispatch_event(WindowEvent::ScaleFactorChanged {
                scale_factor: scale,
            });
        window.set_size(PhysicalSize::new(width, height));
        window.window().dispatch_event(WindowEvent::Resized {
            size: slint::LogicalSize::new(logical_width as f32, logical_height as f32),
        });
        for (theme, mode) in [("light", 1), ("dark", 2)] {
            ui.set_theme_mode(mode);
            for collapsed in [false, true] {
                ui.set_sidebar_collapsed(collapsed);
                for (data_name, game) in [("empty", &empty_game), ("long", &long_game)] {
                    ui.set_games(ModelRc::new(VecModel::from(vec![game.clone()])));
                    ui.set_detail(game.clone());
                    ui.set_detail_size(if data_name == "long" {
                        "123456789 MiB de tamaño aproximado".into()
                    } else {
                        "".into()
                    });
                    ui.set_selected_id(game.id.clone());
                    let mut category_hashes = HashSet::new();
                    for (category, _) in categories.iter().enumerate() {
                        ui.set_game_settings_category(category as i32);
                        assert_eq!(ui.get_game_settings_category(), category as i32);
                        let panel =
                            ElementHandle::find_by_element_id(&ui, "MainWindow::detail-scroll")
                                .next()
                                .expect("game detail panel exists");
                        let position = panel.absolute_position();
                        let geometry = panel.size();
                        assert!(position.x.is_finite() && position.y.is_finite());
                        assert!(geometry.width.is_finite() && geometry.height.is_finite());
                        assert!(geometry.width > 0.0 && geometry.height > 0.0);
                        assert!(position.x >= 0.0 && position.y >= 0.0);
                        assert!(position.x + geometry.width <= logical_width as f32 + 1.0);
                        assert!(position.y + geometry.height <= logical_height as f32 + 1.0);
                        let scroll =
                            ElementHandle::find_by_element_id(&ui, "MainWindow::library-scroll")
                                .next()
                                .expect("library viewport exists");
                        let cards: Vec<_> =
                            ElementHandle::find_by_element_id(&ui, "GameGrid::game-card").collect();
                        assert!(!cards.is_empty(), "expected the fixture game card");
                        for card in cards {
                            let card_pos = card.absolute_position();
                            let viewport_pos = scroll.absolute_position();
                            assert!(
                                card_pos.x >= viewport_pos.x - 0.1,
                                "card left edge escapes viewport"
                            );
                            assert!(
                                card_pos.x + card.size().width
                                    <= viewport_pos.x + scroll.size().width + 0.1,
                                "card right edge escapes viewport"
                            );
                        }
                        let name = format!("{size_name}-{logical_width}x{logical_height}-dpi-{scale:.2}-{theme}-sidebar-{collapsed}-{data_name}-category-{category}");
                        assert!(names.insert(name.clone()), "capture name reused: {name}");
                        let hash = capture(&window, width, height, &name);
                        let normalized = name.replace("sidebar-true", "sidebar-false");
                        if let Some(previous) = all_hashes.insert(hash, name.clone()) {
                            assert!(
                                previous != name
                                    && previous.replace("sidebar-true", "sidebar-false")
                                        == normalized,
                                "unexpected render collision: {previous} and {name}"
                            );
                        }
                        category_hashes.insert(hash);
                        capture_count += 1;
                    }
                    assert_eq!(category_hashes.len(), categories.len(), "category rendering collision for {size_name}/{scale}/{theme}/{collapsed}/{data_name}");
                }
            }
        }
    }
    assert_eq!(capture_count, 40);
    eprintln!(
        "Rendered {capture_count} deterministic game-settings captures in {:.2?}",
        started.elapsed()
    );
}

macro_rules! matrix_partition_test {
    ($name:ident, $size:literal, $width:literal, $height:literal, $scale:literal) => {
        #[test]
        fn $name() {
            render_matrix_partition($size, $width, $height, $scale);
        }
    };
}

matrix_partition_test!(game_settings_matrix_compact_100, "compact", 820, 650, 1.0);
matrix_partition_test!(game_settings_matrix_compact_125, "compact", 820, 650, 1.25);
matrix_partition_test!(game_settings_matrix_compact_150, "compact", 820, 650, 1.5);
matrix_partition_test!(game_settings_matrix_compact_200, "compact", 820, 650, 2.0);
matrix_partition_test!(game_settings_matrix_wide_100, "wide", 1100, 760, 1.0);
matrix_partition_test!(game_settings_matrix_wide_125, "wide", 1100, 760, 1.25);
matrix_partition_test!(game_settings_matrix_wide_150, "wide", 1100, 760, 1.5);
matrix_partition_test!(game_settings_matrix_wide_200, "wide", 1100, 760, 2.0);

#[test]
fn game_settings_navigation_supports_wide_and_narrow_layouts() {
    let window = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
    slint::platform::set_platform(Box::new(HeadlessPlatform(window.clone()))).unwrap();
    let ui = MainWindow::new().unwrap();
    let long_game = simulated_game();
    ui.set_games(ModelRc::new(VecModel::from(vec![long_game.clone()])));
    ui.set_detail(long_game.clone());
    ui.set_selected_id(long_game.id.clone());
    ui.set_game_settings_open(true);
    let categories = [
        "Vista",
        "Lanzamiento",
        "Optimización",
        "Estadísticas",
        "Archivos",
    ];
    ui.set_theme_mode(1);
    ui.set_sidebar_collapsed(false);
    ui.set_game_settings_category(0);
    window.set_size(PhysicalSize::new(1100, 760));
    window
        .window()
        .dispatch_event(WindowEvent::ScaleFactorChanged { scale_factor: 1.0 });
    window.window().dispatch_event(WindowEvent::Resized {
        size: slint::LogicalSize::new(1100.0, 760.0),
    });
    for (category, label) in categories.iter().enumerate() {
        let button = ElementHandle::find_by_accessible_label(&ui, label)
            .find(|element| element.size().height >= 40.0)
            .unwrap_or_else(|| panic!("settings category button missing: {label}"));
        click(&window, &button);
        assert_eq!(
            ui.get_game_settings_category(),
            category as i32,
            "navigation failed for {label}"
        );
    }

    ui.set_sidebar_collapsed(true);
    window.set_size(PhysicalSize::new(800, 760));
    window.window().dispatch_event(WindowEvent::Resized {
        size: slint::LogicalSize::new(800.0, 760.0),
    });
    let first = ElementHandle::find_by_accessible_label(&ui, "Vista")
        .find(|element| element.size().height >= 40.0)
        .expect("first category tab exists");
    click(&window, &first);
    for (category, label) in categories.iter().enumerate() {
        if category > 0 {
            window.window().dispatch_event(WindowEvent::KeyPressed {
                text: slint::platform::Key::RightArrow.into(),
            });
        }
        assert_eq!(
            ui.get_game_settings_category(),
            category as i32,
            "selector navigation failed for {label}"
        );
    }
    window.window().dispatch_event(WindowEvent::KeyPressed {
        text: slint::platform::Key::Escape.into(),
    });
    assert!(!ui.get_game_settings_open());
    assert_eq!(ui.get_selected_id(), long_game.id.as_str());
}
