use cervus_launcher::ui::{GameRow, MainWindow};
use i_slint_backend_testing::ElementHandle;
use slint::platform::software_renderer::{MinimalSoftwareWindow, RepaintBufferType};
use slint::platform::{Platform, PlatformError, WindowAdapter, WindowEvent};
use slint::{ComponentHandle, LogicalSize, PhysicalSize, VecModel};
use std::rc::Rc;

struct TestPlatform(Rc<MinimalSoftwareWindow>);

impl Platform for TestPlatform {
    fn create_window_adapter(&self) -> Result<Rc<dyn WindowAdapter>, PlatformError> {
        Ok(self.0.clone())
    }
}

fn game(id: &str, name: &str) -> GameRow {
    GameRow {
        id: id.into(),
        name: name.into(),
        initial: name.chars().next().unwrap_or('?').to_string().into(),
        tint: slint::Color::from_rgb_u8(40, 60, 80),
        cover: Default::default(),
        playtime: String::new().into(),
        last_played: String::new().into(),
        favorite: false,
        running: false,
        missing: false,
        error: String::new().into(),
        source: String::new().into(),
    }
}

#[test]
fn inline_notes_is_multiline_and_keeps_original_game_when_selection_changes() {
    let window = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
    slint::platform::set_platform(Box::new(TestPlatform(window.clone()))).unwrap();
    let ui = MainWindow::new().unwrap();
    let game_a = game("notes-a", "Game A");
    let game_b = game("notes-b", "Game B");
    ui.set_games(Rc::new(VecModel::from(vec![game_a.clone(), game_b.clone()])).into());
    ui.set_detail(game_a.clone());
    ui.set_selected_id(game_a.id.clone());
    ui.set_game_settings_open(true);
    ui.set_game_settings_category(0);
    window.set_size(PhysicalSize::new(1100, 900));
    window.window().dispatch_event(WindowEvent::Resized {
        size: LogicalSize::new(1100.0, 900.0),
    });
    ui.show().unwrap();

    let notes = ElementHandle::find_by_accessible_label(&ui, "Notas del juego")
        .next()
        .expect("inline notes editor is visible");
    assert!(
        notes.size().height >= 60.0,
        "notes editor height was {}",
        notes.size().height
    );
    let position = notes.absolute_position();
    let size = notes.size();
    let position = slint::LogicalPosition::new(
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

    let edits = Rc::new(std::cell::RefCell::new(Vec::new()));
    let seen = edits.clone();
    ui.on_inline_game_field_edited(move |id, field, value| {
        seen.borrow_mut()
            .push((id.to_string(), field, value.to_string()));
    });

    let typed = "First line\nSecond line\nComplete notes value";
    for character in typed.chars() {
        let text = if character == '\n' {
            "\n".into()
        } else {
            character.to_string().into()
        };
        window
            .window()
            .dispatch_event(WindowEvent::KeyPressed { text });
    }

    ui.set_detail(game_b);
    ui.set_selected_id("notes-b".into());
    assert_eq!(
        edits.borrow().last(),
        Some(&("notes-a".into(), 8, typed.into()))
    );
}
