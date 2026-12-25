use cervus_launcher::ui::{GameRow, MainWindow};
use i_slint_backend_testing::ElementHandle;
use slint::platform::software_renderer::{MinimalSoftwareWindow, RepaintBufferType};
use slint::platform::{Platform, PlatformError, WindowAdapter, WindowEvent};
use slint::{LogicalPosition, LogicalSize, PhysicalSize, VecModel};
use std::cell::RefCell;
use std::rc::Rc;

struct TestPlatform(Rc<MinimalSoftwareWindow>);
impl Platform for TestPlatform {
    fn create_window_adapter(&self) -> Result<Rc<dyn WindowAdapter>, PlatformError> {
        Ok(self.0.clone())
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
fn view_tab_keeps_form_and_routes_explorers_and_manual_search_for_selected_game() {
    let window = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
    slint::platform::set_platform(Box::new(TestPlatform(window.clone()))).unwrap();
    let ui = MainWindow::new().unwrap();
    let game = GameRow {
        id: "artwork-game".into(),
        name: "Artwork game".into(),
        initial: "A".into(),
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
    ui.set_selected_id(game.id.clone());
    ui.set_game_settings_open(true);
    window.set_size(PhysicalSize::new(1100, 760));
    window.window().dispatch_event(WindowEvent::Resized {
        size: LogicalSize::new(1100.0, 760.0),
    });

    let events = Rc::new(RefCell::new(Vec::new()));
    let seen = events.clone();
    ui.on_action(move |action, id| seen.borrow_mut().push((action.to_string(), id.to_string())));
    for (label, expected) in [
        ("Explorar portada", "pick-game-cover"),
        ("Explorar icono", "pick-game-icon"),
    ] {
        let control = ElementHandle::find_by_accessible_label(&ui, label)
            .next()
            .expect(label);
        click(&window, &control);
        assert_eq!(
            events.borrow().last().unwrap(),
            &(expected.into(), "artwork-game".into())
        );
    }
    let scroll = ElementHandle::find_by_element_id(&ui, "GameDetail::settings-scroll")
        .next()
        .expect("settings viewport exists");
    let pos = scroll.absolute_position();
    let size = scroll.size();
    for _ in 0..8 {
        window
            .window()
            .dispatch_event(WindowEvent::PointerScrolled {
                position: LogicalPosition::new(pos.x + size.width / 2.0, pos.y + size.height / 2.0),
                delta_x: 0.0,
                delta_y: -200.0,
            });
        slint::platform::update_timers_and_animations();
    }
    let edit = ElementHandle::find_by_accessible_label(&ui, "Editar detalles…")
        .next()
        .expect("legacy edit action remains reachable by scrolling");
    click(&window, &edit);
    assert_eq!(
        events.borrow().last().unwrap(),
        &("edit".into(), "artwork-game".into())
    );
}
