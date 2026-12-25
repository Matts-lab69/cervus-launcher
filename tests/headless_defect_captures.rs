use cervus_launcher::ui::{GameRow, MainWindow};
use i_slint_backend_testing::ElementHandle;
use image::{ImageBuffer, Rgb};
use slint::platform::software_renderer::{
    MinimalSoftwareWindow, PremultipliedRgbaColor, RepaintBufferType, TargetPixel,
};
use slint::platform::{Platform, PlatformError, WindowAdapter, WindowEvent};
use slint::{LogicalPosition, ModelRc, PhysicalSize, VecModel};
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

fn capture(window: &Rc<MinimalSoftwareWindow>, width: u32, height: u32, name: &str) -> Vec<u8> {
    let mut pixels = vec![Pixel::default(); (width * height) as usize];
    window.request_redraw();
    window.draw_if_needed(|renderer| {
        renderer.render(&mut pixels, width as usize);
    });
    let bytes: Vec<u8> = pixels.iter().flat_map(|p| [p.0, p.1, p.2]).collect();
    let image: ImageBuffer<Rgb<u8>, _> = ImageBuffer::from_raw(width, height, bytes.clone())
        .expect("construct software-rendered image");
    let directory = std::env::var_os("CERVUS_DEFECT_CAPTURE_DIR")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| std::env::temp_dir().join("cervus-defect-captures"));
    std::fs::create_dir_all(&directory).expect("create capture directory");
    image
        .save(directory.join(format!("{name}.png")))
        .expect("save screenshot");
    bytes
}

fn resize(window: &Rc<MinimalSoftwareWindow>, width: u32, height: u32) {
    window.set_size(PhysicalSize::new(width, height));
    window.window().dispatch_event(WindowEvent::Resized {
        size: slint::LogicalSize::new(width as f32, height as f32),
    });
}

fn scroll(window: &Rc<MinimalSoftwareWindow>, element: &ElementHandle, delta_y: f32) {
    let position = element.absolute_position();
    let size = element.size();
    window
        .window()
        .dispatch_event(WindowEvent::PointerScrolled {
            position: LogicalPosition::new(
                position.x + size.width / 2.0,
                position.y + size.height / 2.0,
            ),
            delta_x: 0.0,
            delta_y,
        });
}

fn game() -> GameRow {
    GameRow {
        id: "fictional-defect-capture".into(),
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
    }
}

fn click(window: &Rc<MinimalSoftwareWindow>, element: &ElementHandle) {
    let point = element.absolute_position();
    let size = element.size();
    let position = LogicalPosition::new(point.x + size.width / 2.0, point.y + size.height / 2.0);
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
fn captures_headless_defect_review_states() {
    let window = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
    slint::platform::set_platform(Box::new(HeadlessPlatform(window.clone())))
        .expect("install headless software platform");
    let ui = MainWindow::new().expect("create main window");
    let (width, height) = (1100, 760);
    resize(&window, width, height);
    let game = game();
    ui.set_games(ModelRc::new(VecModel::from(vec![game.clone()])));
    ui.set_detail(game.clone());
    ui.set_selected_id(game.id.clone());
    ui.set_loading(false);
    ui.set_dialog("".into());
    ui.set_game_settings_open(false);
    ui.set_is_windows(false);
    ui.set_shortcuts_known(false);
    ui.set_desktop_shortcut(false);
    ui.set_start_menu_shortcut(false);
    capture(&window, width, height, "main-no-dialog");

    ui.set_configured_accent("#547bd1".into());
    ui.set_resolved_accent(slint::Color::from_rgb_u8(0x54, 0x7b, 0xd1));
    let detail = ElementHandle::find_by_element_id(&ui, "MainWindow::detail-scroll")
        .next()
        .expect("detail scroll exists");
    detail.scroll(0.0, 1200.0);
    let panel_blue = capture(&window, width, height, "main-panel-accent-blue");
    ui.set_configured_accent("#35a889".into());
    ui.set_resolved_accent(slint::Color::from_rgb_u8(0x35, 0xa8, 0x89));
    let panel_green = capture(&window, width, height, "main-panel-accent-green");
    assert_ne!(
        panel_blue, panel_green,
        "main panel renders resolved blue and green accents differently"
    );

    ui.set_game_settings_open(true);
    for category in 0..5 {
        ui.set_game_settings_category(category);
        capture(
            &window,
            width,
            height,
            &format!("game-settings-category-{category}"),
        );
    }
    ui.set_game_settings_category(2);
    let detail = ElementHandle::find_by_element_id(&ui, "MainWindow::detail-scroll")
        .next()
        .expect("detail scroll exists");
    scroll(&window, &detail, -600.0);
    capture(&window, width, height, "game-settings-panel-scrolled");

    ui.set_game_settings_open(false);
    ui.set_dialog("settings".into());
    ui.set_theme_mode(1);
    ui.set_configured_accent("#547bd1".into());
    ui.set_resolved_accent(slint::Color::from_rgb_u8(0x54, 0x7b, 0xd1));
    ui.set_system_accent_available(false);
    ui.set_use_system_accent(false);
    ui.set_reduced_effects(false);
    let blue = capture(&window, width, height, "global-settings-top-accent-blue");
    ui.set_configured_accent("#35a889".into());
    ui.set_resolved_accent(slint::Color::from_rgb_u8(0x35, 0xa8, 0x89));
    let green = capture(&window, width, height, "global-settings-top-accent-green");
    assert_ne!(
        blue, green,
        "resolved blue and green accents render differently"
    );
    ui.set_reduced_effects(true);
    let effects_on = capture(&window, width, height, "global-settings-switch-on");
    ui.set_reduced_effects(false);
    let effects_off = capture(&window, width, height, "global-settings-switch-off");
    assert_ne!(effects_on, effects_off, "switch states render differently");
    ui.set_use_system_accent(true);
    ui.set_system_accent_available(false);
    let disabled = capture(
        &window,
        width,
        height,
        "global-settings-system-accent-disabled",
    );
    assert_ne!(
        effects_off, disabled,
        "disabled system-accent state is visible"
    );
    ui.set_use_system_accent(false);
    ui.set_system_accent_available(true);
    capture(
        &window,
        width,
        height,
        "global-settings-system-accent-enabled",
    );
    let settings = ElementHandle::find_by_accessible_label(&ui, "Apariencia")
        .next()
        .expect("settings dialog has accessible appearance section");
    let settings_pos = settings.absolute_position();
    let settings_size = settings.size();
    let before_global_scroll = capture(&window, width, height, "global-settings-before-scroll");
    window
        .window()
        .dispatch_event(WindowEvent::PointerScrolled {
            position: LogicalPosition::new(
                settings_pos.x + settings_size.width / 2.0,
                settings_pos.y + settings_size.height / 2.0,
            ),
            delta_x: 0.0,
            delta_y: -1200.0,
        });
    let after_global_scroll = capture(&window, width, height, "global-settings-bottom");
    assert_ne!(
        before_global_scroll, after_global_scroll,
        "real settings scroll changes rendered content"
    );

    ui.set_dialog("".into());
    let add_menu_button = ElementHandle::find_by_accessible_label(&ui, "Añadir juego")
        .find(|element| element.size().width < 80.0)
        .expect("header add-menu button is accessible");
    click(&window, &add_menu_button);
    capture(&window, width, height, "add-menu-top");
    click(&window, &add_menu_button);

    ui.set_dialog("add".into());
    assert_eq!(ui.get_dialog(), "add", "add-game dialog is active");
    let form_top = capture(&window, width, height, "add-game-dialog-top");
    let form = ElementHandle::find_by_element_type_name(&ui, "ScrollView")
        .find(|element| {
            let position = element.absolute_position();
            let size = element.size();
            position.x > 200.0 && position.x < 700.0 && position.y > 150.0 && size.width > 600.0
        })
        .expect("add-game form ScrollView exists");
    form.scroll(0.0, -1200.0);
    let form_bottom = capture(&window, width, height, "add-game-dialog-bottom");
    assert_ne!(
        form_top, form_bottom,
        "scrolling the add-game popup form changes rendered content"
    );

    ui.set_dialog("".into());
    ui.set_selected_id(game.id.clone());
    ui.set_game_settings_open(false);
    let detail = ElementHandle::find_by_element_id(&ui, "MainWindow::detail-scroll")
        .next()
        .expect("detail scroll exists");
    detail.scroll(0.0, -1200.0);
    ui.set_is_windows(false);
    capture(&window, width, height, "shortcuts-non-windows");
    ui.set_is_windows(true);
    ui.set_shortcuts_known(false);
    let disabled = capture(&window, width, height, "shortcuts-state-disabled");
    ui.set_shortcuts_known(true);
    ui.set_desktop_shortcut(true);
    let shortcut_on = capture(&window, width, height, "shortcuts-state-on");
    ui.set_desktop_shortcut(false);
    let shortcut_off = capture(&window, width, height, "shortcuts-state-off");
    assert_ne!(
        disabled, shortcut_on,
        "disabled and enabled shortcut states render differently"
    );
    assert_ne!(
        shortcut_on, shortcut_off,
        "on and off shortcut states render differently"
    );
    detail.scroll(0.0, -800.0);
    let shortcut_scrolled = capture(&window, width, height, "shortcuts-panel-scrolled");
    assert_ne!(
        shortcut_off, shortcut_scrolled,
        "detail scroll reveals actual shortcut section"
    );
}
