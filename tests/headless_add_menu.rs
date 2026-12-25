use cervus_launcher::ui::MainWindow;
use i_slint_backend_testing::ElementHandle;
use image::{ImageBuffer, Rgb};
use slint::platform::software_renderer::{
    MinimalSoftwareWindow, PremultipliedRgbaColor, RepaintBufferType, TargetPixel,
};
use slint::platform::{Platform, PlatformError, WindowAdapter, WindowEvent};
use slint::{LogicalPosition, PhysicalSize};
use std::rc::Rc;

#[derive(Clone, Copy, Default)]
struct Pixel(u8, u8, u8);

impl TargetPixel for Pixel {
    fn blend(&mut self, color: PremultipliedRgbaColor) {
        let inverse_alpha = 255 - color.alpha as u32;
        self.0 = (color.red as u32 + self.0 as u32 * inverse_alpha / 255).min(255) as u8;
        self.1 = (color.green as u32 + self.1 as u32 * inverse_alpha / 255).min(255) as u8;
        self.2 = (color.blue as u32 + self.2 as u32 * inverse_alpha / 255).min(255) as u8;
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

fn click(window: &MinimalSoftwareWindow, position: LogicalPosition) {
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

fn capture(window: &MinimalSoftwareWindow, width: u32, height: u32) -> Vec<u8> {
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
    let output = std::env::var_os("CERVUS_MENU_CAPTURE_DIR")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| std::path::PathBuf::from("target/menu-captures"));
    std::fs::create_dir_all(&output).expect("create capture directory");
    image
        .save(output.join("add-menu-open.png"))
        .expect("save menu capture");
    image.into_raw()
}

#[test]
fn plus_menu_has_accessible_actions_and_is_captured_headlessly() {
    let window = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
    slint::platform::set_platform(Box::new(HeadlessPlatform(window.clone())))
        .expect("install software-rendering platform");
    let ui = MainWindow::new().expect("create main window");
    let size = PhysicalSize::new(1100, 760);
    window.set_size(size);
    window.window().dispatch_event(WindowEvent::Resized {
        size: slint::LogicalSize::new(size.width as f32, size.height as f32),
    });

    let add_button = ElementHandle::find_by_accessible_label(&ui, "Añadir juego")
        .next()
        .expect("plus button is accessible as Añadir juego");
    let point = add_button.absolute_position();
    let button_size = add_button.size();
    click(
        &window,
        LogicalPosition::new(
            point.x + button_size.width / 2.0,
            point.y + button_size.height / 2.0,
        ),
    );

    for label in ["Añadir juego", "Importar carpeta", "Importar desde Steam"] {
        ElementHandle::find_by_accessible_label(&ui, label)
            .next()
            .unwrap_or_else(|| panic!("open add menu exposes accessible action: {label}"));
    }

    let pixels = capture(&window, size.width, size.height);
    assert!(
        pixels.iter().any(|pixel| *pixel != 0),
        "capture contains rendered pixels"
    );
}
