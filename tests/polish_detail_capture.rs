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

fn save(window: &Rc<MinimalSoftwareWindow>, width: u32, height: u32, name: &str) {
    let mut pixels = vec![Pixel::default(); (width * height) as usize];
    window.request_redraw();
    window.draw_if_needed(|renderer| {
        renderer.render(&mut pixels, width as usize);
    });
    let bytes: Vec<u8> = pixels.iter().flat_map(|p| [p.0, p.1, p.2]).collect();
    let image: ImageBuffer<Rgb<u8>, _> = ImageBuffer::from_raw(width, height, bytes).unwrap();
    let output = std::env::var_os("CERVUS_POLISH_CAPTURE_DIR")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| std::env::temp_dir().join("cervus-polish-detail"));
    std::fs::create_dir_all(&output).unwrap();
    image.save(output.join(format!("{name}.png"))).unwrap();
}

#[test]
fn capture_detail_top_and_actions() {
    let window = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
    slint::platform::set_platform(Box::new(HeadlessPlatform(window.clone()))).unwrap();
    let ui = MainWindow::new().unwrap();
    let game = GameRow {
        id: "fixture-polish-detail".into(),
        name: "The Fictional Observatory: Collector's Edition".into(),
        initial: "O".into(),
        tint: slint::Color::from_rgb_u8(0x65, 0x78, 0x91),
        cover: Default::default(),
        playtime: "42 h 18 min".into(),
        last_played: "Hace 3 días".into(),
        favorite: true,
        running: false,
        missing: false,
        error: String::new().into(),
        source: "Biblioteca ficticia".into(),
    };
    ui.set_games(ModelRc::new(VecModel::from(vec![game.clone()])));
    ui.set_detail(game);
    ui.set_selected_id("fixture-polish-detail".into());
    ui.set_reduced_effects(true);

    let (width, height) = (1280, 820);
    window.set_size(PhysicalSize::new(width, height));
    window.window().dispatch_event(WindowEvent::Resized {
        size: slint::LogicalSize::new(width as f32, height as f32),
    });
    save(&window, width, height, "detail-top");

    let scroll = i_slint_backend_testing::ElementHandle::find_by_element_id(
        &ui,
        "MainWindow::detail-scroll",
    )
    .next()
    .expect("detail scroll container exists");
    let position = scroll.absolute_position();
    let size = scroll.size();
    let cover =
        i_slint_backend_testing::ElementHandle::find_by_element_id(&ui, "GameDetail::cover-frame")
            .next()
            .expect("cover frame exists");
    let cover_position = cover.absolute_position();
    let cover_size = cover.size();
    assert!(
        cover_position.x >= position.x - 1.0,
        "cover exceeds left viewport edge"
    );
    assert!(
        cover_position.x + cover_size.width <= position.x + size.width + 1.0,
        "cover exceeds right viewport edge"
    );
    window
        .window()
        .dispatch_event(WindowEvent::PointerScrolled {
            position: slint::LogicalPosition::new(
                position.x + size.width / 2.0,
                position.y + size.height / 2.0,
            ),
            delta_x: 0.0,
            delta_y: -900.0,
        });
    save(&window, width, height, "detail-actions-scrolled");
    let mut action_widths = Vec::new();
    for label in ["Ajustes", "Registros", "Carpeta", "Quitar"] {
        let action = i_slint_backend_testing::ElementHandle::find_by_accessible_label(&ui, label)
            .find(|item| (item.size().height - 64.0).abs() < 0.1)
            .unwrap_or_else(|| panic!("detail action {label} exists"));
        action_widths.push(action.size().width);
    }
    for width in &action_widths[1..] {
        assert!(
            (*width - action_widths[0]).abs() < 0.1,
            "detail action widths differ: {action_widths:?}"
        );
    }
}
