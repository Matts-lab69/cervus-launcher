use cervus_launcher::ui::MainWindow;
use i_slint_backend_testing::ElementHandle;
use slint::platform::software_renderer::{
    MinimalSoftwareWindow, PremultipliedRgbaColor, RepaintBufferType, TargetPixel,
};
use slint::platform::{Platform, PlatformError, WindowAdapter};
use slint::PhysicalSize;
use std::rc::Rc;
use std::thread;
use std::time::Duration;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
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

fn capture(window: &MinimalSoftwareWindow, width: u32, height: u32) -> Vec<Pixel> {
    let mut pixels = vec![Pixel::default(); (width * height) as usize];
    window.request_redraw();
    window.draw_if_needed(|renderer| {
        renderer.render(&mut pixels, width as usize);
    });
    pixels
}

struct HeadlessPlatform(Rc<MinimalSoftwareWindow>);

impl Platform for HeadlessPlatform {
    fn create_window_adapter(&self) -> Result<Rc<dyn WindowAdapter>, PlatformError> {
        Ok(self.0.clone())
    }
}

#[test]
fn closed_dialog_has_no_accessible_controls_and_opening_still_works() {
    let window = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
    slint::platform::set_platform(Box::new(HeadlessPlatform(window.clone())))
        .expect("install software-rendering platform");
    let ui = MainWindow::new().expect("create main window");
    let size = PhysicalSize::new(1000, 700);
    window.set_size(size);
    window
        .window()
        .dispatch_event(slint::platform::WindowEvent::Resized {
            size: slint::LogicalSize::new(size.width as f32, size.height as f32),
        });

    assert!(
        ElementHandle::find_by_element_id(&ui, "MainWindow::floating-label-overlay")
            .next()
            .is_none(),
        "closed dialog must not leave its focused dismiss-button floating label"
    );
    assert!(
        capture(&window, size.width, size.height)
            .iter()
            .any(|pixel| pixel.0 != 0 || pixel.1 != 0 || pixel.2 != 0),
        "closed main window renders a headless capture"
    );

    let closed_capture = capture(&window, size.width, size.height);
    ui.set_dialog("settings".into());
    thread::sleep(Duration::from_millis(550));
    slint::platform::update_timers_and_animations();
    assert!(
        ElementHandle::find_by_accessible_label(&ui, "Cerrar diálogo")
            .next()
            .is_some(),
        "opening a dialog must expose its dismiss button"
    );
    let open_capture = capture(&window, size.width, size.height);
    assert_ne!(
        open_capture, closed_capture,
        "dialog must be visible in the rendered capture"
    );
    ui.set_dialog("".into());
    thread::sleep(Duration::from_millis(550));
    slint::platform::update_timers_and_animations();
    assert!(
        ElementHandle::find_by_element_id(&ui, "MainWindow::floating-label-overlay")
            .next()
            .is_none(),
        "closing the dialog removes its floating label overlay"
    );
    let restored_capture = capture(&window, size.width, size.height);
    assert!(
        restored_capture != closed_capture,
        "closing the dialog transfers focus back to search, so its focused rendering differs from the initial unfocused capture"
    );
    assert!(
        capture(&window, size.width, size.height) == restored_capture,
        "the closed dialog and restored focus must remain visually stable"
    );
}
