use cervus_launcher::ui::{GameRow, MainWindow};
use i_slint_backend_testing::ElementHandle;
use slint::platform::software_renderer::{MinimalSoftwareWindow, RepaintBufferType};
use slint::platform::{Platform, PlatformError, WindowAdapter, WindowEvent};
use slint::{LogicalPosition, LogicalSize, ModelRc, PhysicalSize, VecModel};
use std::cell::RefCell;
use std::rc::Rc;

struct TestPlatform(Rc<MinimalSoftwareWindow>);

impl Platform for TestPlatform {
    fn create_window_adapter(&self) -> Result<Rc<dyn WindowAdapter>, PlatformError> {
        Ok(self.0.clone())
    }
}

fn fixture_game() -> GameRow {
    GameRow {
        id: "layout-fixture".into(),
        name: "Fixture game with a deliberately long title that should elide".into(),
        initial: "F".into(),
        tint: slint::Color::from_rgb_u8(0x55, 0x77, 0x99),
        cover: Default::default(),
        playtime: "12 h".into(),
        last_played: "Ayer".into(),
        favorite: false,
        running: false,
        missing: false,
        error: String::new().into(),
        source: "Steam".into(),
    }
}

fn click(window: &Rc<MinimalSoftwareWindow>, element: &ElementHandle) {
    let position = element.absolute_position();
    let size = element.size();
    let position = LogicalPosition::new(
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
}

fn resize(window: &Rc<MinimalSoftwareWindow>, width: u32, height: u32, scale: f32) {
    window
        .window()
        .dispatch_event(WindowEvent::ScaleFactorChanged {
            scale_factor: scale,
        });
    window.set_size(PhysicalSize::new(
        (width as f32 * scale) as u32,
        (height as f32 * scale) as u32,
    ));
    window.window().dispatch_event(WindowEvent::Resized {
        size: LogicalSize::new(width as f32, height as f32),
    });
}

fn element(ui: &MainWindow, label: &str) -> ElementHandle {
    ElementHandle::find_by_accessible_label(ui, label)
        .next()
        .unwrap_or_else(|| panic!("missing accessible element {label}"))
}

#[test]
fn favorite_switch_emits_existing_action() {
    let window = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
    slint::platform::set_platform(Box::new(TestPlatform(window.clone()))).unwrap();
    let ui = MainWindow::new().unwrap();
    let game = fixture_game();
    ui.set_detail(game.clone());
    ui.set_selected_id(game.id);
    ui.set_game_settings_open(true);
    resize(&window, 1100, 760, 1.0);
    let actions = Rc::new(RefCell::new(Vec::new()));
    let seen = actions.clone();
    ui.on_action(move |action, id| seen.borrow_mut().push((action.to_string(), id.to_string())));
    click(&window, &element(&ui, "Favorito"));
    assert_eq!(
        actions.borrow().as_slice(),
        &[("favorite".into(), "layout-fixture".into())]
    );
}

#[test]
fn settings_tabs_arrow_back_close_and_fixed_header_work_at_compact_widths() {
    let window = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
    slint::platform::set_platform(Box::new(TestPlatform(window.clone()))).unwrap();
    let ui = MainWindow::new().unwrap();
    ui.set_reduced_effects(true);
    let game = fixture_game();
    ui.set_games(ModelRc::new(VecModel::from(vec![game.clone()])));
    ui.set_detail(game.clone());
    ui.set_selected_id(game.id.clone());
    ui.set_game_settings_open(true);
    ui.set_loading(false);
    ui.set_sidebar_collapsed(true);

    let labels = [
        "Vista",
        "Lanzamiento",
        "Optimización",
        "Estadísticas",
        "Archivos",
    ];
    for (width, scale) in [(800, 1.0), (800, 1.5), (1100, 1.0), (1100, 2.0)] {
        resize(&window, width, 760, scale);
        let panel = ElementHandle::find_by_element_id(&ui, "MainWindow::detail-layout")
            .next()
            .expect("fixed detail layout exists");
        let bounds = panel.absolute_position();
        let extent = panel.size();
        let expected_width = if width == 800 { 300.0 } else { 360.0 };
        assert_eq!(extent.width, expected_width, "panel width at {width}px");
        assert!(bounds.x >= 0.0 && bounds.x + extent.width <= width as f32 + 1.0);

        ui.set_game_settings_open(false);
        let detail_width = ElementHandle::find_by_element_id(&ui, "MainWindow::detail-layout")
            .next()
            .unwrap()
            .size()
            .width;
        ui.set_game_settings_open(true);
        assert_eq!(
            ElementHandle::find_by_element_id(&ui, "MainWindow::detail-layout")
                .next()
                .unwrap()
                .size()
                .width,
            detail_width,
            "settings and detail panel widths match at {width}px"
        );

        let tabs: Vec<_> = labels
            .iter()
            .map(|label| {
                ElementHandle::find_by_accessible_label(&ui, label)
                    .find(|item| item.size().height >= 40.0)
                    .unwrap_or_else(|| panic!("missing tab {label}"))
            })
            .collect();
        let first = tabs[0].absolute_position();
        let last = tabs[4].absolute_position();
        assert!(first.x >= bounds.x - 1.0);
        assert!(
            last.x + tabs[4].size().width <= bounds.x + extent.width + 1.0,
            "bottom tabs must fit the panel at {width}px / scale {scale}"
        );
        for pair in tabs.windows(2) {
            assert!(
                pair[0].absolute_position().x + pair[0].size().width
                    <= pair[1].absolute_position().x + 1.0,
                "tab bounds overlap"
            );
        }

        for (index, label) in labels.iter().enumerate() {
            click(&window, &tabs[index]);
            assert_eq!(
                ui.get_game_settings_category(),
                index as i32,
                "tab activation: {label}"
            );
        }

        click(&window, &tabs[2]);
        let header = ElementHandle::find_by_element_id(&ui, "MainWindow::detail-layout")
            .next()
            .unwrap();
        let header_y = header.absolute_position().y;
        let content = ElementHandle::find_by_element_id(&ui, "GameDetail::settings-scroll")
            .next()
            .expect("settings content scroll exists");
        let pos = content.absolute_position();
        let size = content.size();
        window
            .window()
            .dispatch_event(WindowEvent::PointerScrolled {
                position: LogicalPosition::new(pos.x + size.width / 2.0, pos.y + size.height / 2.0),
                delta_x: 0.0,
                delta_y: -420.0,
            });
        assert_eq!(
            header.absolute_position().y,
            header_y,
            "header remains fixed while settings scroll"
        );
    }

    click(&window, &element(&ui, "Volver al detalle"));
    assert!(!ui.get_game_settings_open());
    ui.set_game_settings_open(true);
    click(&window, &element(&ui, "Cerrar diálogo"));
    assert!(ui.get_selected_id().is_empty(), "X closes the detail panel");
}

#[test]
fn settings_tabs_respond_to_arrow_keys_after_focus() {
    let window = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
    slint::platform::set_platform(Box::new(TestPlatform(window.clone()))).unwrap();
    let ui = MainWindow::new().unwrap();
    let game = fixture_game();
    ui.set_games(ModelRc::new(VecModel::from(vec![game.clone()])));
    ui.set_detail(game.clone());
    ui.set_selected_id(game.id.clone());
    ui.set_game_settings_open(true);
    ui.set_sidebar_collapsed(true);
    resize(&window, 800, 760, 1.0);
    let tab = ElementHandle::find_by_accessible_label(&ui, "Vista")
        .find(|item| item.size().height >= 40.0)
        .expect("Vista tab exists");
    click(&window, &tab);
    window.window().dispatch_event(WindowEvent::KeyPressed {
        text: slint::platform::Key::RightArrow.into(),
    });
    assert_eq!(ui.get_game_settings_category(), 1);
    window.window().dispatch_event(WindowEvent::KeyPressed {
        text: slint::platform::Key::LeftArrow.into(),
    });
    assert_eq!(ui.get_game_settings_category(), 0);
}

#[test]
fn compact_scaled_detail_header_actions_fit_with_expanded_sidebar() {
    let window = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
    slint::platform::set_platform(Box::new(TestPlatform(window.clone()))).unwrap();
    let ui = MainWindow::new().unwrap();
    let mut game = fixture_game();
    game.name =
        "A deliberately very long game title that must not push header actions off-screen".into();
    ui.set_games(ModelRc::new(VecModel::from(vec![game.clone()])));
    ui.set_detail(game.clone());
    ui.set_selected_id(game.id);
    ui.set_game_settings_open(true);
    ui.set_sidebar_collapsed(false);
    resize(&window, 820, 650, 1.5);

    let panel = ElementHandle::find_by_element_id(&ui, "MainWindow::detail-layout")
        .next()
        .expect("detail panel exists");
    let panel_x = panel.absolute_position().x;
    let panel_right = panel_x + panel.size().width;
    for label in ["Volver al detalle", "Cerrar diálogo"] {
        let action = element(&ui, label);
        let position = action.absolute_position();
        let size = action.size();
        assert!(
            size.width > 0.0 && size.height > 0.0,
            "{label} has nonzero geometry"
        );
        assert!(position.x >= panel_x, "{label} begins inside detail panel");
        assert!(
            position.x + size.width <= panel_right + 1.0,
            "{label} is not clipped by panel"
        );
        assert!(
            position.x + size.width <= 820.0 + 1.0,
            "{label} is inside window bounds"
        );
    }
}

#[test]
fn edit_details_button_is_fully_visible_above_settings_bar_after_scrolling() {
    assert_edit_details_reachable(None);
}

#[test]
fn edit_details_remains_reachable_with_ubuntu_font_metrics() {
    assert_edit_details_reachable(Some("Liberation Sans"));
}

fn assert_edit_details_reachable(font: Option<&str>) {
    let window = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
    slint::platform::set_platform(Box::new(TestPlatform(window.clone()))).unwrap();
    let ui = MainWindow::new().unwrap();
    if let Some(font) = font {
        ui.set_ui_font_family(font.into());
    }
    let game = fixture_game();
    ui.set_games(ModelRc::new(VecModel::from(vec![game.clone()])));
    ui.set_detail(game.clone());
    ui.set_selected_id(game.id);
    ui.set_game_settings_open(true);
    ui.set_sidebar_collapsed(true);
    ui.set_loading(false);
    resize(&window, 800, 600, 1.5);

    let scroll = ElementHandle::find_by_element_id(&ui, "GameDetail::settings-scroll")
        .next()
        .expect("settings scroll exists");
    let scroll_pos = scroll.absolute_position();
    let scroll_size = scroll.size();
    let mut fully_visible = false;
    // Scroll in realistic increments. A synthetic 500px jump can skip past
    // the button entirely when font metrics change its position.
    for _ in 0..60 {
        window
            .window()
            .dispatch_event(WindowEvent::PointerScrolled {
                position: LogicalPosition::new(
                    scroll_pos.x + 3.0, // gutter outside nested notes editor
                    scroll_pos.y + scroll_size.height / 2.0,
                ),
                delta_x: 0.0,
                delta_y: -48.0,
            });
        slint::platform::update_timers_and_animations();
        let Some(edit) = ElementHandle::find_by_accessible_label(&ui, "Editar detalles…").next()
        else {
            // The accessible tree excludes controls still clipped outside
            // the viewport. Continue scrolling and require a visible one.
            continue;
        };
        let edit_pos = edit.absolute_position();
        let edit_size = edit.size();
        let viewport_top = scroll.absolute_position().y;
        let viewport_bottom = viewport_top + scroll.size().height;
        let bar_top = ElementHandle::find_by_element_id(&ui, "GameDetail::settings-icon-bar")
            .next()
            .expect("settings icon bar exists")
            .absolute_position()
            .y;
        if edit_size.width > 0.0
            && edit_size.height > 0.0
            && edit_pos.y >= viewport_top - 1.0
            && edit_pos.y + edit_size.height <= viewport_bottom + 1.0
            && edit_pos.y + edit_size.height <= bar_top + 1.0
        {
            fully_visible = true;
            break;
        }
    }
    assert!(
        fully_visible,
        "Editar detalles must be reachable fully visible above the fixed bar (font: {font:?})"
    );
    let edit = ElementHandle::find_by_accessible_label(&ui, "Editar detalles…")
        .next()
        .expect("edit details action exists after scrolling");
    let edit_pos = edit.absolute_position();
    let edit_size = edit.size();
    let bar = ElementHandle::find_by_element_id(&ui, "GameDetail::settings-icon-bar")
        .next()
        .expect("settings icon bar exists");
    let bar_top = bar.absolute_position().y;
    let scroll_bottom = scroll.absolute_position().y + scroll.size().height;
    assert!(edit_size.width > 0.0 && edit_size.height > 0.0);
    assert!(edit_pos.y >= scroll.absolute_position().y - 1.0);
    assert!(
        edit_pos.y + edit_size.height <= scroll_bottom + 1.0,
        "Editar detalles must be wholly inside the scroll viewport: button=({edit_pos:?}, {edit_size:?}), scroll_bottom={scroll_bottom}"
    );
    assert!(
        edit_pos.y + edit_size.height <= bar_top + 1.0,
        "Editar detalles must not be covered by settings-icon-bar: button_bottom={}, bar_top={bar_top}",
        edit_pos.y + edit_size.height
    );
    let action = Rc::new(RefCell::new(Vec::new()));
    let observed = action.clone();
    ui.on_action(move |name, id| {
        observed
            .borrow_mut()
            .push((name.to_string(), id.to_string()))
    });
    click(&window, &edit);
    assert_eq!(
        action.borrow().as_slice(),
        &[("edit".to_string(), "layout-fixture".to_string())],
        "the fully visible control must be clickable"
    );
}

#[test]
fn working_directory_input_remains_visible_at_category_widths() {
    let window = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
    slint::platform::set_platform(Box::new(TestPlatform(window.clone()))).unwrap();
    let ui = MainWindow::new().unwrap();
    let game = fixture_game();
    ui.set_games(ModelRc::new(VecModel::from(vec![game.clone()])));
    ui.set_detail(game.clone());
    ui.set_selected_id(game.id);
    ui.set_game_settings_open(true);
    ui.set_game_settings_category(1);
    ui.set_sidebar_collapsed(true);
    ui.set_loading(false);

    for width in [1100, 800] {
        resize(&window, width, 760, 1.0);
        let folder = element(&ui, "Carpeta de trabajo");
        let position = folder.absolute_position();
        let size = folder.size();
        let scroll = ElementHandle::find_by_element_id(&ui, "GameDetail::settings-scroll")
            .next()
            .expect("settings viewport exists");
        let scroll_position = scroll.absolute_position();
        let scroll_size = scroll.size();
        assert!(
            size.width >= 120.0,
            "folder field collapsed at {width}px: {size:?}"
        );
        assert!(
            size.height > 0.0,
            "folder field is visible at {width}px: {size:?}"
        );
        assert!(position.x >= scroll_position.x - 1.0);
        assert!(
            position.x + size.width <= scroll_position.x + scroll_size.width + 1.0,
            "folder field extends beyond the visible settings area at {width}px"
        );
    }
}
