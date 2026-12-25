use cervus_launcher::ui::{FormData, GameRow, MainWindow};
use i_slint_backend_testing::ElementHandle;
use slint::platform::WindowEvent;
use slint::{ComponentHandle, LogicalSize};
use std::cell::RefCell;
use std::rc::Rc;

fn setup() -> MainWindow {
    i_slint_backend_testing::init_no_event_loop();
    let ui = MainWindow::new().unwrap();
    ui.set_loading(false);
    ui.window().set_size(LogicalSize::new(1100.0, 760.0));
    ui.show().unwrap();
    ui
}

fn element(ui: &MainWindow, label: &str) -> ElementHandle {
    ElementHandle::find_by_accessible_label(ui, label)
        .next()
        .unwrap_or_else(|| panic!("missing accessible switch {label}"))
}

fn click(element: &ElementHandle) {
    element.mock_single_click(slint::platform::PointerEventButton::Left);
}

fn key(ui: &MainWindow, text: slint::platform::Key) {
    ui.window()
        .dispatch_event(WindowEvent::KeyPressed { text: text.into() });
}

#[test]
fn main_window_switches_interact_once_and_preserve_form_callback() {
    let ui = setup();
    ui.set_dialog("settings".into());
    i_slint_backend_testing::mock_elapsed_time(std::time::Duration::from_millis(1));
    let visual_changes = Rc::new(RefCell::new(0));
    let changes = visual_changes.clone();
    ui.on_visual_preferences_changed(move |_, _, _, _| *changes.borrow_mut() += 1);
    let reduced = element(&ui, "Efectos reducidos");
    assert!(!ui.get_reduced_effects());
    click(&reduced);
    assert!(ui.get_reduced_effects());
    assert_eq!(
        *visual_changes.borrow(),
        1,
        "pointer click emits one callback"
    );
    click(&reduced);
    key(&ui, slint::platform::Key::Space);
    assert!(ui.get_reduced_effects(), "Space toggles the focused switch");
    assert_eq!(*visual_changes.borrow(), 3);
    key(&ui, slint::platform::Key::Return);
    assert!(
        !ui.get_reduced_effects(),
        "Enter toggles the focused switch"
    );
    assert_eq!(*visual_changes.borrow(), 4);

    ui.set_system_accent_available(false);
    let system_accent = element(&ui, "Usar color de acento del sistema");
    let before = *visual_changes.borrow();
    click(&system_accent);
    assert!(!ui.get_use_system_accent());
    assert_eq!(
        *visual_changes.borrow(),
        before,
        "disabled switch has no callback"
    );

    ui.set_dialog("".into());
    i_slint_backend_testing::mock_elapsed_time(std::time::Duration::from_millis(1));
    ui.set_form_data(FormData {
        name: "Example".into(),
        install_dir: "".into(),
        executable: "".into(),
        arguments: "".into(),
        working_dir: "".into(),
        cover: "".into(),
        icon: "".into(),
        notes: "".into(),
        open_steam_before_launch: false,
        environment: "".into(),
    });
    ui.set_dialog("add".into());
    i_slint_backend_testing::mock_elapsed_time(std::time::Duration::from_millis(1));
    for scroll in ElementHandle::find_by_element_type_name(&ui, "ScrollView") {
        scroll.scroll(0.0, -900.0);
    }
    i_slint_backend_testing::mock_elapsed_time(std::time::Duration::from_millis(1));
    let forms = Rc::new(RefCell::new(0));
    let emitted = forms.clone();
    ui.on_form_changed(move |_| *emitted.borrow_mut() += 1);
    click(&element(&ui, "Abrir Steam antes de ejecutar"));
    assert!(ui.get_form_data().open_steam_before_launch);
    assert_eq!(
        *forms.borrow(),
        1,
        "switch retains the form-changed callback"
    );
    ui.set_dialog("".into());
    let game = GameRow {
        id: "switch-fixture".into(),
        name: "Fixture".into(),
        initial: "F".into(),
        tint: slint::Color::from_rgb_u8(0x55, 0x77, 0x99),
        cover: Default::default(),
        playtime: "".into(),
        last_played: "".into(),
        favorite: false,
        running: false,
        missing: false,
        error: "".into(),
        source: "Steam".into(),
    };
    ui.set_detail(game.clone());
    ui.set_selected_id(game.id);
    ui.set_game_settings_open(true);
    i_slint_backend_testing::mock_elapsed_time(std::time::Duration::from_millis(1));
    let edits = Rc::new(RefCell::new(Vec::new()));
    let observed = edits.clone();
    ui.on_inline_game_field_edited(move |id, field, value| {
        observed
            .borrow_mut()
            .push((id.to_string(), field, value.to_string()))
    });
    let switch = element(&ui, "Abrir Steam antes de lanzar");
    assert!(switch.size().width > 0.0 && switch.size().height > 0.0);
    click(&switch);
    assert_eq!(
        edits.borrow().as_slice(),
        &[("switch-fixture".into(), 9, "true".into())]
    );
}
