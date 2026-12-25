use cervus_launcher::ui::{GameRow, MainWindow};
use i_slint_backend_testing::ElementHandle;
use slint::platform::software_renderer::MinimalSoftwareWindow;
use slint::platform::{Platform, PlatformError, WindowAdapter, WindowEvent};
use slint::{ComponentHandle, PhysicalSize, VecModel};
use std::cell::RefCell;
use std::rc::Rc;

struct HeadlessPlatform(Rc<MinimalSoftwareWindow>);

impl Platform for HeadlessPlatform {
    fn create_window_adapter(&self) -> Result<Rc<dyn WindowAdapter>, PlatformError> {
        Ok(self.0.clone())
    }
}

#[test]
fn sidebar_search_and_chips_replace_library_toolbar_and_route_preferences() {
    let window = MinimalSoftwareWindow::new(
        slint::platform::software_renderer::RepaintBufferType::NewBuffer,
    );
    slint::platform::set_platform(Box::new(HeadlessPlatform(window.clone()))).unwrap();
    let ui = MainWindow::new().unwrap();
    let preferences = Rc::new(RefCell::new(Vec::new()));
    let seen = preferences.clone();
    ui.on_preferences_changed(move |section, sort, list, theme| {
        seen.borrow_mut().push((section, sort, list, theme));
    });
    let actions = Rc::new(RefCell::new(Vec::new()));
    let seen = actions.clone();
    ui.on_action(move |action, value| {
        seen.borrow_mut()
            .push((action.to_string(), value.to_string()))
    });
    window.set_size(PhysicalSize::new(820, 700));
    ui.show().unwrap();

    for obsolete in [
        "Orden",
        "Vista de lista",
        "Vista de cuadrícula",
        "Pequeña",
        "Mediana",
        "Grande",
    ] {
        assert!(
            ElementHandle::find_by_accessible_label(&ui, obsolete)
                .next()
                .is_none(),
            "obsolete toolbar control {obsolete} is absent"
        );
    }

    let card = ElementHandle::find_by_element_id(&ui, "MainWindow::sidebar")
        .next()
        .expect("sidebar is present");
    let card_pos = card.absolute_position();
    let card_size = card.size();
    let mut chip_rects = Vec::new();
    for (label, expected_section) in [
        ("Todos", 0),
        ("Favoritos", 1),
        ("Recientes", 2),
        ("Más jugados", 3),
    ] {
        let control = ElementHandle::find_by_accessible_label(&ui, label)
            .next()
            .unwrap_or_else(|| panic!("sidebar chip {label} is accessible"));
        assert!(control.size().width > 0.0 && control.size().height > 0.0);
        let pos = control.absolute_position();
        let size = control.size();
        assert!(pos.x >= card_pos.x && pos.y >= card_pos.y);
        assert!(pos.x + size.width <= card_pos.x + card_size.width);
        assert!(pos.y + size.height <= card_pos.y + card_size.height);
        chip_rects.push((pos.x, pos.y, size.width, size.height));
        click(&window, &control);
        assert_eq!(
            ui.get_section(),
            expected_section,
            "{label} selects its filter"
        );
    }
    for a in 0..chip_rects.len() {
        for b in a + 1..chip_rects.len() {
            let (ax, ay, aw, ah) = chip_rects[a];
            let (bx, by, bw, bh) = chip_rects[b];
            assert!(
                ax + aw <= bx || bx + bw <= ax || ay + ah <= by || by + bh <= ay,
                "chip rectangles {a} and {b} do not overlap"
            );
        }
    }
    assert!(preferences
        .borrow()
        .iter()
        .any(|(section, _, _, _)| *section == 1));
    assert!(preferences
        .borrow()
        .iter()
        .any(|(section, _, _, _)| *section == 3));
    let recent = ElementHandle::find_by_accessible_label(&ui, "Recientes")
        .next()
        .unwrap();
    click(&window, &recent);
    window.window().dispatch_event(WindowEvent::KeyPressed {
        text: slint::platform::Key::Space.into(),
    });
    assert_eq!(ui.get_section(), 2, "focused chip selects recent games");

    let game = GameRow {
        id: "search-game".into(),
        name: "needle".into(),
        initial: "N".into(),
        tint: slint::Color::from_rgb_u8(40, 60, 80),
        cover: Default::default(),
        playtime: "".into(),
        last_played: "".into(),
        favorite: false,
        running: false,
        missing: false,
        error: "".into(),
        source: "Manual".into(),
    };
    ui.set_games(Rc::new(VecModel::from(vec![game.clone()])).into());
    ui.set_detail(game.clone());
    ui.set_selected_id(game.id);
    let search = ElementHandle::find_by_accessible_label(&ui, "Buscar juegos…")
        .next()
        .expect("search remains accessible");
    click(&window, &search);
    for character in "needle".chars() {
        window.window().dispatch_event(WindowEvent::KeyPressed {
            text: character.to_string().into(),
        });
    }
    assert_eq!(
        ui.get_search(),
        "needle",
        "focused search accepts keyboard input"
    );
    assert!(
        actions
            .borrow()
            .iter()
            .any(|(action, value)| action == "search" && value == "needle"),
        "search dispatches the entered filter"
    );
    actions.borrow_mut().clear();
    assert_eq!(ui.get_selected_id(), "search-game");
    window.window().dispatch_event(WindowEvent::KeyPressed {
        text: slint::platform::Key::Return.into(),
    });
    assert!(
        actions
            .borrow()
            .iter()
            .any(|(action, value)| action == "search" && value == "needle"),
        "Enter confirms the current search"
    );
    assert!(
        !actions
            .borrow()
            .iter()
            .any(|(action, _)| action == "play" || action == "stop"),
        "confirming search does not activate a game"
    );
}

fn click(window: &MinimalSoftwareWindow, control: &ElementHandle) {
    let position = control.absolute_position();
    let size = control.size();
    let point = slint::LogicalPosition::new(
        position.x + size.width / 2.0,
        position.y + size.height / 2.0,
    );
    window.window().dispatch_event(WindowEvent::PointerPressed {
        position: point,
        button: slint::platform::PointerEventButton::Left,
    });
    window
        .window()
        .dispatch_event(WindowEvent::PointerReleased {
            position: point,
            button: slint::platform::PointerEventButton::Left,
        });
}
