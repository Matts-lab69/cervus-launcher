use cervus_launcher::ui::MainWindow;
use i_slint_backend_testing::ElementHandle;
use image::{ImageBuffer, Rgb};
use sha2::{Digest, Sha256};
use slint::platform::software_renderer::{
    MinimalSoftwareWindow, PremultipliedRgbaColor, RepaintBufferType, TargetPixel,
};
use slint::platform::{Platform, PlatformError, WindowAdapter, WindowEvent};
use slint::{LogicalPosition, PhysicalSize};
use std::collections::HashSet;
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
    let image: ImageBuffer<Rgb<u8>, _> = ImageBuffer::from_raw(width, height, bytes).unwrap();
    let output = std::env::var_os("CERVUS_GAME_SETTINGS_CAPTURE_DIR")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| std::path::PathBuf::from("target/game-settings-captures"));
    std::fs::create_dir_all(&output).unwrap();
    image.save(output.join(format!("{name}.png"))).unwrap();
    Sha256::digest(image.as_raw()).into()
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

#[test]
fn game_settings_categories_render_distinctly_and_navigate() {
    let window = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
    slint::platform::set_platform(Box::new(HeadlessPlatform(window.clone()))).unwrap();
    let ui = MainWindow::new().unwrap();
    ui.set_selected_id("game-settings-render-test".into());
    ui.set_game_settings_open(true);

    let categories = [
        "General",
        "Optimización",
        "Arte",
        "Accesos",
        "Estadísticas",
        "Archivos",
    ];
    for (width, height) in [(820, 650), (1100, 760)] {
        window.set_size(PhysicalSize::new(width, height));
        window.window().dispatch_event(WindowEvent::Resized {
            size: slint::LogicalSize::new(width as f32, height as f32),
        });
        for (theme, mode) in [("light", 1), ("dark", 2)] {
            ui.set_theme_mode(mode);
            for collapsed in [false, true] {
                ui.set_sidebar_collapsed(collapsed);
                let mut hashes = HashSet::new();
                for (category, _) in categories.iter().enumerate() {
                    ui.set_game_settings_category(category as i32);
                    assert_eq!(ui.get_game_settings_category(), category as i32);
                    let name = format!(
                        "{theme}-{width}x{height}-collapsed-{collapsed}-category-{category}"
                    );
                    hashes.insert(capture(&window, width, height, &name));
                }
                assert_eq!(hashes.len(), categories.len(), "category rendering collision: {theme}, {width}x{height}, sidebar collapsed={collapsed}");
            }
        }
    }

    window.set_size(PhysicalSize::new(1100, 760));
    window.window().dispatch_event(WindowEvent::Resized {
        size: slint::LogicalSize::new(1100.0, 760.0),
    });
    ui.set_theme_mode(1);
    ui.set_sidebar_collapsed(false);
    ui.set_game_settings_category(0);
    for (category, label) in categories.iter().enumerate() {
        let button = ElementHandle::find_by_accessible_label(&ui, label)
            .next()
            .unwrap_or_else(|| panic!("settings category button missing: {label}"));
        click(&window, &button);
        assert_eq!(
            ui.get_game_settings_category(),
            category as i32,
            "navigation failed for {label}"
        );
    }
    window.window().dispatch_event(WindowEvent::KeyPressed {
        text: slint::platform::Key::Escape.into(),
    });
    assert!(!ui.get_game_settings_open());
    assert_eq!(ui.get_selected_id(), "game-settings-render-test");
}
