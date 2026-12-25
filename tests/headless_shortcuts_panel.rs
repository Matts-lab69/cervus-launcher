use cervus_launcher::ui::{GameRow, MainWindow};
use i_slint_backend_testing::ElementHandle;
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

#[test]
fn shortcuts_panel_exposes_both_controls_and_captures_headlessly() {
    let window = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
    slint::platform::set_platform(Box::new(HeadlessPlatform(window.clone())))
        .expect("install software-rendering platform");
    let ui = MainWindow::new().expect("create main window");
    let size = PhysicalSize::new(1100, 760);
    window.set_size(size);
    window.window().dispatch_event(WindowEvent::Resized {
        size: slint::LogicalSize::new(size.width as f32, size.height as f32),
    });

    let game = GameRow {
        id: "shortcuts-fixture-game".into(),
        name: "Fixture Game".into(),
        initial: "F".into(),
        tint: slint::Color::from_rgb_u8(0x55, 0x77, 0x99),
        cover: Default::default(),
        playtime: "2 h 30 min".into(),
        last_played: "Ayer".into(),
        favorite: false,
        running: false,
        missing: false,
        error: String::new().into(),
        source: "Fixture".into(),
    };
    ui.set_games(ModelRc::new(VecModel::from(vec![game.clone()])));
    ui.set_detail(game.clone());
    ui.set_selected_id(game.id.clone());
    ui.set_game_settings_open(false);
    ui.set_shortcuts_known(true);
    ui.set_is_windows(true);
    ui.set_start_menu_shortcut(true);
    ui.set_desktop_shortcut(false);

    let detail_scroll = ElementHandle::find_by_element_id(&ui, "MainWindow::detail-scroll")
        .next()
        .expect("main detail scroll container exists");
    let position = detail_scroll.absolute_position();
    let scroll_size = detail_scroll.size();
    window
        .window()
        .dispatch_event(WindowEvent::PointerScrolled {
            position: slint::LogicalPosition::new(
                position.x + scroll_size.width / 2.0,
                position.y + scroll_size.height / 2.0,
            ),
            delta_x: 0.0,
            delta_y: -900.0,
        });

    for label in ["Menú de inicio", "Escritorio"] {
        ElementHandle::find_by_accessible_label(&ui, label)
            .next()
            .unwrap_or_else(|| panic!("shortcut control is accessible as {label}"));
    }

    let mut pixels = vec![Pixel::default(); (size.width * size.height) as usize];
    window.request_redraw();
    window.draw_if_needed(|renderer| {
        renderer.render(&mut pixels, size.width as usize);
    });
    let bytes: Vec<u8> = pixels
        .iter()
        .flat_map(|pixel| [pixel.0, pixel.1, pixel.2])
        .collect();
    assert!(
        bytes.iter().any(|pixel| *pixel != 0),
        "capture has rendered pixels"
    );

    let output = std::env::var_os("CERVUS_SHORTCUTS_CAPTURE_DIR")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| std::path::PathBuf::from("target/shortcuts-panel-captures"));
    std::fs::create_dir_all(&output).expect("create capture directory");
    let image: ImageBuffer<Rgb<u8>, _> =
        ImageBuffer::from_raw(size.width, size.height, bytes).expect("build capture image");
    image
        .save(output.join("shortcuts-panel-main-detail.png"))
        .expect("save shortcuts panel capture");
}
