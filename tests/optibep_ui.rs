use cervus_launcher::ui::MainWindow;
use i_slint_backend_testing::ElementHandle;
use slint::platform::software_renderer::{
    MinimalSoftwareWindow, PremultipliedRgbaColor, RepaintBufferType,
};
use slint::platform::{Platform, PlatformError, WindowAdapter, WindowEvent};
use slint::{ComponentHandle, LogicalPosition, LogicalSize, PhysicalSize};
use std::cell::RefCell;
use std::rc::Rc;

struct HeadlessPlatform(Rc<MinimalSoftwareWindow>);

impl Platform for HeadlessPlatform {
    fn create_window_adapter(&self) -> Result<Rc<dyn WindowAdapter>, PlatformError> {
        Ok(self.0.clone())
    }
}

fn click(ui: &MainWindow, window: &MinimalSoftwareWindow, label: &str) {
    click_matching(ui, window, label, 0);
}

fn click_matching(ui: &MainWindow, window: &MinimalSoftwareWindow, label: &str, index: usize) {
    let button = ElementHandle::find_by_accessible_label(ui, label)
        .nth(index)
        .unwrap_or_else(|| panic!("button {label:?} at index {index} exists"));
    let position = button.absolute_position();
    let size = button.size();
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
    slint::platform::update_timers_and_animations();
}

fn scroll_detail_to_bottom(ui: &MainWindow, window: &MinimalSoftwareWindow) {
    let scroll = ElementHandle::find_by_element_id(ui, "MainWindow::detail-scroll")
        .next()
        .expect("main game detail viewport exists");
    let position = scroll.absolute_position();
    let size = scroll.size();
    for _ in 0..12 {
        window
            .window()
            .dispatch_event(WindowEvent::PointerScrolled {
                position: LogicalPosition::new(
                    position.x + size.width / 2.0,
                    position.y + size.height / 2.0,
                ),
                delta_x: 0.0,
                delta_y: -200.0,
            });
        slint::platform::update_timers_and_animations();
        window.request_redraw();
        window.draw_if_needed(|renderer| {
            let mut pixels = vec![PremultipliedRgbaColor::default(); 1100 * 900];
            renderer.render(&mut pixels, 1100);
        });
    }
}

#[test]
fn optimization_category_is_guide_only() {
    let window = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
    slint::platform::set_platform(Box::new(HeadlessPlatform(window.clone()))).unwrap();
    let ui = MainWindow::new().unwrap();
    ui.set_selected_id("test-game".into());
    ui.set_game_settings_open(true);
    window.set_size(PhysicalSize::new(1100, 900));
    window.window().dispatch_event(WindowEvent::Resized {
        size: LogicalSize::new(1100.0, 900.0),
    });
    ui.show().unwrap(); // MinimalSoftwareWindow has no native window.
    click(&ui, &window, "Optimización");
    assert_eq!(ui.get_game_settings_category(), 2);
    let reason = "Juego protegido o competitivo: Cervus no modifica sus archivos.";
    ui.set_optimization_reason(reason.into());
    for text in [
        reason,
        "OptiBep / BepInEx",
        "Unreal Optimizer",
        "Ajustes oficiales",
    ] {
        assert!(
            ElementHandle::find_by_accessible_label(&ui, text)
                .next()
                .is_some(),
            "missing {text}"
        );
    }
    for action in [
        "Instalar",
        "Desinstalar",
        "Aplicar",
        "Restaurar",
        "Confirmar y aplicar",
    ] {
        assert!(
            ElementHandle::find_by_accessible_label(&ui, action)
                .next()
                .is_none(),
            "unexpected {action}"
        );
    }
}

#[test]
fn shortcut_switches_confirm_removal_and_cancel_when_game_changes() {
    let window = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
    slint::platform::set_platform(Box::new(HeadlessPlatform(window.clone()))).unwrap();
    let ui = MainWindow::new().unwrap();
    ui.set_selected_id("first-game".into());
    ui.set_shortcuts_known(true);
    ui.set_is_windows(true);
    ui.set_start_menu_shortcut(true);
    ui.set_desktop_shortcut(false);
    let actions = Rc::new(RefCell::new(Vec::<(String, String)>::new()));
    let seen = actions.clone();
    ui.on_action(move |action, id| seen.borrow_mut().push((action.to_string(), id.to_string())));
    window.set_size(PhysicalSize::new(1100, 900));
    window.window().dispatch_event(WindowEvent::Resized {
        size: LogicalSize::new(1100.0, 900.0),
    });
    ui.show().unwrap();

    scroll_detail_to_bottom(&ui, &window);

    assert!(
        ElementHandle::find_by_accessible_label(&ui, "Menú de inicio")
            .next()
            .is_some()
    );
    assert!(ElementHandle::find_by_accessible_label(&ui, "Escritorio")
        .next()
        .is_some());
    click(&ui, &window, "Escritorio");
    assert_eq!(
        actions.borrow().as_slice(),
        &[("shortcut-desktop-on".into(), "first-game".into())]
    );
    actions.borrow_mut().clear();

    click(&ui, &window, "Menú de inicio");
    assert!(actions.borrow().is_empty());
    assert!(
        ElementHandle::find_by_accessible_label(&ui, "¿Quitar este acceso directo?")
            .next()
            .is_some()
    );
    click(&ui, &window, "Cancelar");
    assert!(actions.borrow().is_empty());

    click(&ui, &window, "Menú de inicio");
    assert!(
        ElementHandle::find_by_accessible_label(&ui, "¿Quitar este acceso directo?")
            .next()
            .is_some()
    );
    ui.set_selected_id("second-game".into());
    slint::platform::update_timers_and_animations();
    assert!(
        ElementHandle::find_by_accessible_label(&ui, "¿Quitar este acceso directo?")
            .next()
            .is_none()
    );
    assert!(actions.borrow().is_empty());
    ui.set_selected_id("first-game".into());
    scroll_detail_to_bottom(&ui, &window);
    click(&ui, &window, "Menú de inicio");
    click(&ui, &window, "Confirmar quitar acceso directo");
    assert_eq!(
        actions.borrow().as_slice(),
        &[("shortcut-start-menu-off".into(), "first-game".into())]
    );
}

#[test]
fn statistics_reset_requires_confirmation_and_is_scoped_to_game() {
    let window = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
    slint::platform::set_platform(Box::new(HeadlessPlatform(window.clone()))).unwrap();
    let ui = MainWindow::new().unwrap();
    ui.set_selected_id("first-game".into());
    ui.set_game_settings_open(true);
    ui.set_game_settings_category(3);
    let calls = Rc::new(RefCell::new(Vec::<(String, String)>::new()));
    let seen = calls.clone();
    ui.on_action(move |action, id| seen.borrow_mut().push((action.to_string(), id.to_string())));
    window.set_size(PhysicalSize::new(1100, 900));
    window.window().dispatch_event(WindowEvent::Resized {
        size: LogicalSize::new(1100.0, 900.0),
    });
    ui.show().unwrap();

    click(&ui, &window, "Reiniciar estadísticas…");
    assert!(calls.borrow().is_empty());
    click(&ui, &window, "Cancelar");
    assert!(calls.borrow().is_empty());

    click(&ui, &window, "Reiniciar estadísticas…");
    ui.set_selected_id("second-game".into());
    slint::platform::update_timers_and_animations();
    assert!(
        ElementHandle::find_by_accessible_label(&ui, "Confirmar reinicio")
            .next()
            .is_none()
    );
    assert!(calls.borrow().is_empty());

    click(&ui, &window, "Reiniciar estadísticas…");
    ui.set_detail({
        let mut detail = ui.get_detail();
        detail.running = true;
        detail
    });
    slint::platform::update_timers_and_animations();
    click(&ui, &window, "Confirmar reinicio");
    assert!(calls.borrow().is_empty());

    ui.set_detail({
        let mut detail = ui.get_detail();
        detail.running = false;
        detail
    });
    slint::platform::update_timers_and_animations();
    click(&ui, &window, "Cancelar");
    click(&ui, &window, "Reiniciar estadísticas…");
    click(&ui, &window, "Confirmar reinicio");
    assert_eq!(
        calls.borrow().as_slice(),
        &[("reset-statistics".into(), "second-game".into())]
    );
}

#[test]
fn enter_does_not_launch_game_while_settings_are_open() {
    let window = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
    slint::platform::set_platform(Box::new(HeadlessPlatform(window.clone()))).unwrap();
    let ui = MainWindow::new().unwrap();
    ui.set_selected_id("test-game".into());
    ui.set_game_settings_open(true);
    let actions = Rc::new(RefCell::new(Vec::<String>::new()));
    let seen = actions.clone();
    ui.on_action(move |action, _| seen.borrow_mut().push(action.to_string()));
    ui.show().unwrap();
    window.window().dispatch_event(WindowEvent::KeyPressed {
        text: slint::platform::Key::Return.into(),
    });
    assert!(!actions
        .borrow()
        .iter()
        .any(|action| action == "play" || action == "stop"));
}

#[test]
fn game_settings_save_status_tracks_pending_and_errors() {
    let window = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
    slint::platform::set_platform(Box::new(HeadlessPlatform(window.clone()))).unwrap();
    let ui = MainWindow::new().unwrap();
    ui.set_selected_id("test-game".into());
    ui.set_game_settings_open(true);
    ui.set_game_settings_category(0);
    window.set_size(PhysicalSize::new(1100, 900));
    window.window().dispatch_event(WindowEvent::Resized {
        size: LogicalSize::new(1100.0, 900.0),
    });
    ui.show().unwrap();
    assert!(
        ElementHandle::find_by_accessible_label(&ui, "Guardado en reposo")
            .next()
            .is_none()
    );
    ui.set_save_pending(true);
    slint::platform::update_timers_and_animations();
    assert!(ElementHandle::find_by_accessible_label(&ui, "Guardando…")
        .next()
        .is_some());
    ui.set_status_error(true);
    slint::platform::update_timers_and_animations();
    assert!(
        ElementHandle::find_by_accessible_label(&ui, "Revisa el aviso de estado.")
            .next()
            .is_some()
    );
}

#[test]
fn long_game_error_can_be_expanded_and_resets_on_selection_change() {
    let window = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
    slint::platform::set_platform(Box::new(HeadlessPlatform(window.clone()))).unwrap();
    let ui = MainWindow::new().unwrap();
    ui.set_selected_id("first-game".into());
    ui.set_game_settings_open(true);
    let mut detail = ui.get_detail();
    let error =
        "Long diagnostic text that must remain accessible even when the summary is shortened.";
    detail.error = error.into();
    ui.set_detail(detail);
    window.set_size(PhysicalSize::new(820, 650));
    window.window().dispatch_event(WindowEvent::Resized {
        size: LogicalSize::new(820.0, 650.0),
    });
    ui.show().unwrap();
    let button = ElementHandle::find_by_accessible_label(&ui, "Ver error completo")
        .next()
        .expect("error details button exists");
    let position = button.absolute_position();
    let size = button.size();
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
    assert!(ElementHandle::find_by_accessible_label(&ui, error)
        .next()
        .is_some());
    let section_scroll = ElementHandle::find_by_element_id(&ui, "GameDetail::settings-scroll")
        .next()
        .expect("settings content remains available with error expanded");
    assert!(section_scroll.size().height >= 50.0);
    ui.set_selected_id("second-game".into());
    slint::platform::update_timers_and_animations();
    window.window().dispatch_event(WindowEvent::Resized {
        size: LogicalSize::new(820.0, 650.0),
    });
    assert!(
        ElementHandle::find_by_accessible_label(&ui, "Ocultar error completo")
            .next()
            .is_none()
    );
}

#[test]
fn very_long_expanded_game_error_scrolls_to_its_end() {
    let window = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
    slint::platform::set_platform(Box::new(HeadlessPlatform(window.clone()))).unwrap();
    let ui = MainWindow::new().unwrap();
    ui.set_selected_id("scroll-game".into());
    let mut detail = ui.get_detail();
    let error = (0..120)
        .map(|line| format!("Diagnostic line {line:03}: {}", "detail ".repeat(8)))
        .collect::<Vec<_>>()
        .join(" ");
    detail.error = error.clone().into();
    ui.set_detail(detail);
    window.set_size(PhysicalSize::new(820, 650));
    window.window().dispatch_event(WindowEvent::Resized {
        size: LogicalSize::new(820.0, 650.0),
    });
    ui.show().unwrap();
    let button = ElementHandle::find_by_accessible_label(&ui, "Ver error completo")
        .next()
        .expect("error details button exists");
    let position = button.absolute_position();
    let size = button.size();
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
    window.request_redraw();
    window.draw_if_needed(|renderer| {
        let mut pixels = vec![PremultipliedRgbaColor::default(); 820 * 650];
        renderer.render(&mut pixels, 820);
    });

    let viewport = ElementHandle::find_by_element_id(&ui, "GameDetail::error-scroll")
        .next()
        .expect("expanded error has a scroll viewport");
    let viewport_pos = viewport.absolute_position();
    let viewport_size = viewport.size();
    let text = ElementHandle::find_by_element_id(&ui, "GameDetail::error-copy")
        .next()
        .expect("expanded diagnostic text exists inside its scroll view");
    let initial_y = text.absolute_position().y;
    for _ in 0..40 {
        window
            .window()
            .dispatch_event(WindowEvent::PointerScrolled {
                position: LogicalPosition::new(
                    viewport_pos.x + viewport_size.width / 2.0,
                    viewport_pos.y + viewport_size.height / 2.0,
                ),
                delta_x: 0.0,
                delta_y: -200.0,
            });
        slint::platform::update_timers_and_animations();
        window.request_redraw();
        window.draw_if_needed(|renderer| {
            let mut pixels = vec![PremultipliedRgbaColor::default(); 820 * 650];
            renderer.render(&mut pixels, 820);
        });
    }
    let text_y = text.absolute_position().y;
    assert!(text_y < initial_y, "scrolling must move the diagnostic upward: initial={initial_y}, final={text_y}, viewport={viewport_pos:?} size={viewport_size:?}");
    assert!(
        text_y + text.size().height <= viewport_pos.y + viewport_size.height + 1.0,
        "scrolling must reach the final diagnostic line; text bottom={}, viewport bottom={}",
        text_y + text.size().height,
        viewport_pos.y + viewport_size.height
    );
}

#[test]
fn optimization_guide_is_reachable_in_compact_layout() {
    let window = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
    slint::platform::set_platform(Box::new(HeadlessPlatform(window.clone()))).unwrap();
    let ui = MainWindow::new().unwrap();
    ui.set_selected_id("test-game".into());
    ui.set_game_settings_open(true);
    ui.set_game_settings_category(2);
    window.set_size(PhysicalSize::new(820, 650));
    window.window().dispatch_event(WindowEvent::Resized {
        size: LogicalSize::new(820.0, 650.0),
    });
    ui.show().unwrap();
    window.request_redraw();
    window.draw_if_needed(|renderer| {
        let mut pixels = vec![PremultipliedRgbaColor::default(); 820 * 650];
        renderer.render(&mut pixels, 820);
    });
    let scroll = ElementHandle::find_by_element_id(&ui, "GameDetail::settings-scroll")
        .next()
        .expect("settings viewport exists");
    let viewport = scroll.absolute_position();
    let viewport_size = scroll.size();
    for _ in 0..10 {
        window
            .window()
            .dispatch_event(WindowEvent::PointerScrolled {
                position: LogicalPosition::new(
                    viewport.x + viewport_size.width / 2.0,
                    viewport.y + viewport_size.height / 2.0,
                ),
                delta_x: 0.0,
                delta_y: -200.0,
            });
        i_slint_backend_testing::mock_elapsed_time(std::time::Duration::from_millis(200));
        window.request_redraw();
        window.draw_if_needed(|renderer| {
            let mut pixels = vec![PremultipliedRgbaColor::default(); 820 * 650];
            renderer.render(&mut pixels, 820);
        });
    }
    if let Some(output) = std::env::var_os("CERVUS_SCROLL_CAPTURE") {
        window.request_redraw();
        window.draw_if_needed(|renderer| {
            let mut pixels = vec![PremultipliedRgbaColor::default(); 820 * 650];
            renderer.render(&mut pixels, 820);
            let bytes: Vec<u8> = pixels
                .iter()
                .flat_map(|p| [p.red, p.green, p.blue])
                .collect();
            image::save_buffer(output, &bytes, 820, 650, image::ColorType::Rgb8).unwrap();
        });
    }
    let guide = ElementHandle::find_by_accessible_label(&ui, "Ajustes oficiales")
        .next()
        .expect("official settings guide exists after scrolling");
    let pos = guide.absolute_position();
    assert!(pos.y >= viewport.y - 1.0);
    assert!(
        pos.y + guide.size().height <= viewport.y + viewport_size.height + 1.0,
        "guide top={}, height={}, viewport top={}, height={}",
        pos.y,
        guide.size().height,
        viewport.y,
        viewport_size.height,
    );
    let guidance = ElementHandle::find_by_accessible_label(
        &ui,
        "Usa solo el menú del juego y las opciones documentadas por el editor. En Fortnite, consulta el modo de renderizado y el límite de FPS disponibles en el menú de vídeo. No hay certificación ni garantía contra sanciones.",
    )
    .next()
    .expect("the last guidance paragraph is accessible");
    assert!(
        guidance.absolute_position().y + guidance.size().height
            <= viewport.y + viewport_size.height + 1.0,
        "the entire last guidance paragraph must be reachable"
    );
    ui.set_game_settings_category(0);
    slint::platform::update_timers_and_animations();
    window.request_redraw();
    window.draw_if_needed(|renderer| {
        let mut pixels = vec![PremultipliedRgbaColor::default(); 820 * 650];
        renderer.render(&mut pixels, 820);
    });
    let edit = ElementHandle::find_by_accessible_label(&ui, "Nombre del juego")
        .next()
        .expect("general section starts visible after switching categories");
    let edit_pos = edit.absolute_position();
    assert!(edit_pos.y >= viewport.y - 1.0);
    assert!(edit_pos.y + edit.size().height <= viewport.y + viewport_size.height + 1.0);
}
