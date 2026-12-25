use cervus_launcher::ui::MainWindow;
use i_slint_backend_testing::ElementHandle;
use slint::platform::software_renderer::{
    MinimalSoftwareWindow, PremultipliedRgbaColor, RepaintBufferType, TargetPixel,
};
use slint::platform::{Platform, PlatformError, WindowAdapter, WindowEvent};
use slint::PhysicalSize;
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

fn render(window: &MinimalSoftwareWindow) {
    let mut pixels = vec![Pixel::default(); 1100 * 760];
    window.request_redraw();
    window.draw_if_needed(|renderer| {
        renderer.render(&mut pixels, 1100);
    });
}

struct HeadlessPlatform(Rc<MinimalSoftwareWindow>);

impl Platform for HeadlessPlatform {
    fn create_window_adapter(&self) -> Result<Rc<dyn WindowAdapter>, PlatformError> {
        Ok(self.0.clone())
    }
}

#[test]
fn controles_de_registros_reflejan_las_capacidades() {
    let window = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
    slint::platform::set_platform(Box::new(HeadlessPlatform(window.clone()))).unwrap();
    let ui = MainWindow::new().unwrap();
    window.set_size(PhysicalSize::new(1100, 760));
    window.window().dispatch_event(WindowEvent::Resized {
        size: slint::LogicalSize::new(1100.0, 760.0),
    });
    ui.set_dialog("settings".into());
    ui.set_logs_available(true);
    ui.set_logs_platform_actions_available(false);
    render(&window);
    let settings = ElementHandle::find_by_accessible_label(&ui, "Apariencia")
        .next()
        .expect("El diálogo de ajustes debe estar abierto");
    let position = settings.absolute_position();
    let size = settings.size();
    window
        .window()
        .dispatch_event(WindowEvent::PointerScrolled {
            position: slint::LogicalPosition::new(
                position.x + size.width / 2.0,
                position.y + size.height / 2.0,
            ),
            delta_x: 0.0,
            delta_y: -1200.0,
        });
    render(&window);

    let exists = |label| {
        ElementHandle::find_by_accessible_label(&ui, label)
            .next()
            .is_some()
    };
    assert!(exists("Ver registros"));
    assert!(exists("Borrar registros"));
    assert!(!exists("Abrir carpeta de registros"));
    assert!(!exists("Copiar informe de errores"));

    ui.set_logs_platform_actions_available(true);
    render(&window);
    assert!(exists("Abrir carpeta de registros"));
    assert!(exists("Copiar informe de errores"));

    ui.set_logs_available(false);
    render(&window);
    assert!(!exists("Ver registros"));
    assert!(!exists("Borrar registros"));
    assert!(!exists("Abrir carpeta de registros"));
    assert!(!exists("Copiar informe de errores"));
}
