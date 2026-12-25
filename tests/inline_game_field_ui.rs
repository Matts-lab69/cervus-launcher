use cervus_launcher::ui::{GameRow, MainWindow};
use i_slint_backend_testing::ElementHandle;
use slint::platform::software_renderer::{MinimalSoftwareWindow, RepaintBufferType};
use slint::platform::{Platform, PlatformError, WindowAdapter};
use slint::{LogicalSize, PhysicalSize, VecModel};
use std::rc::Rc;

struct TestPlatform(Rc<MinimalSoftwareWindow>);
impl Platform for TestPlatform {
    fn create_window_adapter(&self) -> Result<Rc<dyn WindowAdapter>, PlatformError> {
        Ok(self.0.clone())
    }
}

fn click(ui: &MainWindow, window: &MinimalSoftwareWindow, label: &str) {
    let button = ElementHandle::find_by_accessible_label(ui, label)
        .next()
        .unwrap();
    let position = button.absolute_position();
    let size = button.size();
    let position = slint::LogicalPosition::new(
        position.x + size.width / 2.0,
        position.y + size.height / 2.0,
    );
    window
        .window()
        .dispatch_event(slint::platform::WindowEvent::PointerPressed {
            position,
            button: slint::platform::PointerEventButton::Left,
        });
    window
        .window()
        .dispatch_event(slint::platform::WindowEvent::PointerReleased {
            position,
            button: slint::platform::PointerEventButton::Left,
        });
}

#[test]
fn launch_tab_exposes_fields_and_routes_inline_edits_with_selection_and_error_state() {
    let window = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
    slint::platform::set_platform(Box::new(TestPlatform(window.clone()))).unwrap();
    let ui = MainWindow::new().unwrap();
    let game = GameRow {
        id: "inline-ui".into(),
        name: "Game".into(),
        initial: "G".into(),
        tint: slint::Color::from_rgb_u8(40, 60, 80),
        cover: Default::default(),
        playtime: "".into(),
        last_played: "".into(),
        favorite: false,
        running: false,
        missing: false,
        error: "".into(),
        source: "".into(),
    };
    ui.set_games(Rc::new(VecModel::from(vec![game.clone()])).into());
    ui.set_detail(game.clone());
    ui.set_detail_process_priority_enabled(true);
    ui.set_selected_id(game.id);
    ui.set_game_settings_open(true);
    window.set_size(PhysicalSize::new(1100, 760));
    window
        .window()
        .dispatch_event(slint::platform::WindowEvent::Resized {
            size: LogicalSize::new(1100.0, 760.0),
        });
    let tab = ElementHandle::find_by_accessible_label(&ui, "Lanzamiento")
        .next()
        .expect("launch tab");
    let position = tab.absolute_position();
    let size = tab.size();
    let position = slint::LogicalPosition::new(
        position.x + size.width / 2.0,
        position.y + size.height / 2.0,
    );
    window
        .window()
        .dispatch_event(slint::platform::WindowEvent::PointerPressed {
            position,
            button: slint::platform::PointerEventButton::Left,
        });
    window
        .window()
        .dispatch_event(slint::platform::WindowEvent::PointerReleased {
            position,
            button: slint::platform::PointerEventButton::Left,
        });
    assert_eq!(ui.get_game_settings_category(), 1);
    assert!(
        ElementHandle::find_by_accessible_label(&ui, "Argumentos de lanzamiento")
            .next()
            .is_some()
    );
    assert!(
        ElementHandle::find_by_accessible_label(&ui, "Carpeta de trabajo")
            .next()
            .is_some()
    );
    assert!(
        ElementHandle::find_by_accessible_label(&ui, "Variables de entorno")
            .next()
            .is_some()
    );
    for label in ["Normal", "Baja", "Alta"] {
        assert!(ElementHandle::find_by_accessible_label(&ui, label)
            .next()
            .is_some());
    }

    let events = Rc::new(std::cell::RefCell::new(Vec::new()));
    let seen = events.clone();
    ui.on_inline_game_field_edited(move |id, field, value| {
        seen.borrow_mut()
            .push((id.to_string(), field, value.to_string()))
    });
    for (label, value) in [("Normal", "normal"), ("Baja", "low"), ("Alta", "high")] {
        click(&ui, &window, label);
        assert_eq!(
            events.borrow().last(),
            Some(&("inline-ui".into(), 5, value.into()))
        );
    }
    ui.invoke_inline_game_field_edited("inline-ui".into(), 1, "/tmp/work".into());
    ui.invoke_inline_game_field_edited("inline-ui".into(), 5, "high".into());
    let full_notes = "first line\nsecond line; TOKEN=never-render-this";
    ui.invoke_inline_game_field_edited("inline-ui".into(), 8, full_notes.into());
    ui.invoke_inline_game_field_edited("inline-ui".into(), 9, "true".into());
    assert_eq!(
        events.borrow().as_slice(),
        &[
            ("inline-ui".into(), 5, "normal".into()),
            ("inline-ui".into(), 5, "low".into()),
            ("inline-ui".into(), 5, "high".into()),
            ("inline-ui".into(), 1, "/tmp/work".into()),
            ("inline-ui".into(), 5, "high".into()),
            ("inline-ui".into(), 8, full_notes.into()),
            ("inline-ui".into(), 9, "true".into())
        ]
    );
    let retries = Rc::new(std::cell::RefCell::new(Vec::new()));
    let seen_retries = retries.clone();
    ui.on_inline_game_field_retry(move |id, field| {
        seen_retries.borrow_mut().push((id.to_string(), field));
    });
    ui.invoke_inline_game_field_retry("inline-ui".into(), 5);
    assert_eq!(retries.borrow().as_slice(), &[("inline-ui".into(), 5)]);
    ui.set_inline_field_error("La carpeta de trabajo no existe".into());
    assert_eq!(
        ui.get_inline_field_error().as_str(),
        "La carpeta de trabajo no existe"
    );

    let routed = Rc::new(std::cell::RefCell::new(Vec::new()));
    let seen = routed.clone();
    ui.on_action(move |action, id| seen.borrow_mut().push((action.to_string(), id.to_string())));
    click(&ui, &window, "Archivos");
    for label in [
        "Seleccionar ejecutable",
        "Seleccionar carpeta de instalación",
    ] {
        assert!(ElementHandle::find_by_accessible_label(&ui, label)
            .next()
            .is_some());
        click(&ui, &window, label);
    }
    click(&ui, &window, "Lanzamiento");
    click(&ui, &window, "Seleccionar carpeta de trabajo");
    assert_eq!(
        routed.borrow().as_slice(),
        &[
            ("pick-game-executable".into(), "inline-ui".into()),
            ("pick-game-install-folder".into(), "inline-ui".into()),
            ("pick-game-working-folder".into(), "inline-ui".into()),
        ]
    );
}
