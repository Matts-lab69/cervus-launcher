use cervus_launcher::ui::{GameRow, MainWindow};
use i_slint_backend_testing::ElementHandle;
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
        let inverse = 255 - color.alpha as u32;
        self.0 = (color.red as u32 + self.0 as u32 * inverse / 255).min(255) as u8;
        self.1 = (color.green as u32 + self.1 as u32 * inverse / 255).min(255) as u8;
        self.2 = (color.blue as u32 + self.2 as u32 * inverse / 255).min(255) as u8;
    }

    fn from_rgb(red: u8, green: u8, blue: u8) -> Self {
        Self(red, green, blue)
    }
}

fn capture(window: &Rc<MinimalSoftwareWindow>, width: u32, height: u32, name: &str) -> Vec<u8> {
    let mut pixels = vec![Pixel::default(); (width * height) as usize];
    window.request_redraw();
    window.draw_if_needed(|renderer| {
        renderer.render(&mut pixels, width as usize);
    });
    let bytes: Vec<u8> = pixels
        .iter()
        .flat_map(|pixel| [pixel.0, pixel.1, pixel.2])
        .collect();
    let output = std::env::var_os("CERVUS_FOCUS_CAPTURE_DIR")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| std::path::PathBuf::from("/tmp/opencode/cervus-focus-captures"));
    std::fs::create_dir_all(&output).unwrap();
    image::save_buffer(
        output.join(format!("{name}.png")),
        &bytes,
        width,
        height,
        image::ColorType::Rgb8,
    )
    .unwrap();
    bytes
}

fn popup_size(ui: &MainWindow, text: &str) -> Option<(u32, u32)> {
    ElementHandle::find_by_accessible_label(ui, text)
        .filter_map(|element| {
            let size = element.size();
            (size.width > 0.0 && size.height > 0.0 && size.width <= 220.0 && size.height <= 32.0)
                .then_some((size.width as u32, size.height as u32))
        })
        .max_by_key(|(width, _)| *width)
}

fn tooltip_border_visible(
    pixels: &[u8],
    width: u32,
    height: u32,
    x: u32,
    y: u32,
    popup_width: u32,
    popup_height: u32,
) -> bool {
    if popup_width == 0 || popup_height == 0 || x + popup_width > width || y + popup_height > height
    {
        return false;
    }
    let accent_at = |x: u32, y: u32| {
        let offset = ((y * width + x) * 3) as usize;
        let red = pixels[offset];
        let green = pixels[offset + 1];
        let blue = pixels[offset + 2];
        red > green.saturating_add(20) && red > blue.saturating_add(20)
    };
    accent_at(x + popup_width / 2, y)
        && accent_at(x, y + popup_height / 2)
        && accent_at(x + popup_width / 2, y + popup_height - 1)
        && accent_at(x + popup_width - 1, y + popup_height / 2)
}

struct HeadlessPlatform(Rc<MinimalSoftwareWindow>);

impl Platform for HeadlessPlatform {
    fn create_window_adapter(&self) -> Result<Rc<dyn WindowAdapter>, PlatformError> {
        Ok(self.0.clone())
    }
}

#[test]
fn settings_icon_tabs_remain_accessible_and_interactive() {
    let window = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
    slint::platform::set_platform(Box::new(HeadlessPlatform(window.clone()))).unwrap();
    let ui = MainWindow::new().unwrap();
    ui.set_reduced_effects(true);
    let game = GameRow {
        id: "icon-tabs".into(),
        name: "Icon tab fixture".into(),
        initial: "I".into(),
        tint: slint::Color::from_rgb_u8(0x55, 0x77, 0x99),
        cover: Default::default(),
        playtime: "1 h".into(),
        last_played: "Hoy".into(),
        favorite: false,
        running: false,
        missing: false,
        error: String::new().into(),
        source: "Steam".into(),
    };
    ui.set_games(slint::ModelRc::new(slint::VecModel::from(vec![
        game.clone()
    ])));
    ui.set_detail(game.clone());
    ui.set_selected_id(game.id);
    ui.set_game_settings_open(true);
    ui.set_theme_mode(1);
    window.set_size(PhysicalSize::new(1100, 760));
    window.window().dispatch_event(WindowEvent::Resized {
        size: slint::LogicalSize::new(1100.0, 760.0),
    });

    let tabs = [
        "Vista",
        "Lanzamiento",
        "Optimización",
        "Estadísticas",
        "Archivos",
    ];
    let tooltip_texts = ["Vista", "Lanzar", "Opt.", "Datos", "Archivos"];
    for (index, (label, tooltip_text)) in tabs.iter().zip(tooltip_texts).enumerate() {
        window.window().dispatch_event(WindowEvent::PointerMoved {
            position: LogicalPosition::new(5.0, 5.0),
        });
        slint::platform::update_timers_and_animations();
        let tab = ElementHandle::find_by_accessible_label(&ui, label)
            .find(|element| element.size().height >= 44.0 && element.size().width >= 44.0)
            .unwrap_or_else(|| panic!("missing accessible tab: {label}"));
        let position = tab.absolute_position();
        let size = tab.size();
        window.window().dispatch_event(WindowEvent::PointerMoved {
            position: LogicalPosition::new(
                position.x + size.width / 2.0,
                position.y + size.height / 2.0,
            ),
        });
        let before = capture(&window, 1100, 760, &format!("tooltip-{index}-before"));
        std::thread::sleep(std::time::Duration::from_millis(550));
        slint::platform::update_timers_and_animations();
        let after = capture(&window, 1100, 760, &format!("tooltip-{index}-after"));
        assert!(before != after, "hover tooltip becomes visible for {label}");
        let (popup_width, popup_height) = popup_size(&ui, tooltip_text)
            .unwrap_or_else(|| panic!("popup with exact text missing for {label}"));
        assert!(popup_width <= 1092 && popup_height <= 752);
        let expected_x = (position.x + (size.width - popup_width as f32) / 2.0)
            .clamp(4.0, 1100.0 - popup_width as f32 - 4.0);
        let expected_y = (position.y - popup_height as f32 - 6.0).max(4.0);
        let popup_x = expected_x.round() as u32;
        let popup_y = expected_y.round() as u32;
        assert!(
            tooltip_border_visible(
                &after,
                1100,
                760,
                popup_x,
                popup_y,
                popup_width,
                popup_height
            ),
            "the exact {label} popup border appears at its icon-relative position"
        );
        let tooltip = ElementHandle::find_by_accessible_label(&ui, tooltip_text)
            .find(|element| element.size().width > 0.0 && element.size().height < 40.0)
            .unwrap_or_else(|| panic!("visible tooltip element missing for {label}"));
        let location = tooltip.absolute_position();
        let size = tooltip.size();
        assert!(
            location.x >= 0.0 && location.y >= 0.0,
            "tooltip starts in window for {label}"
        );
        assert!(
            location.x + size.width <= 1100.0,
            "tooltip stays within right edge for {label}"
        );
        assert!(
            location.y + size.height <= 760.0,
            "tooltip stays within bottom edge for {label}"
        );
        window.window().dispatch_event(WindowEvent::PointerMoved {
            position: LogicalPosition::new(5.0, 5.0),
        });
        slint::platform::update_timers_and_animations();
        assert!(
            popup_size(&ui, tooltip_text).is_none(),
            "hover-only tooltip closes for {label}"
        );
    }
    for reduced_effects in [true, false] {
        ui.set_reduced_effects(reduced_effects);
        let first = ElementHandle::find_by_accessible_label(&ui, tabs[0])
            .find(|element| element.size().height >= 44.0 && element.size().width >= 44.0)
            .expect("first settings tab is focusable");
        let first_position = first.absolute_position();
        let first_size = first.size();
        let first_point = LogicalPosition::new(
            first_position.x + first_size.width / 2.0,
            first_position.y + first_size.height / 2.0,
        );
        window.window().dispatch_event(WindowEvent::PointerMoved {
            position: first_point,
        });
        window.window().dispatch_event(WindowEvent::PointerPressed {
            position: first_point,
            button: slint::platform::PointerEventButton::Left,
        });
        window
            .window()
            .dispatch_event(WindowEvent::PointerReleased {
                position: first_point,
                button: slint::platform::PointerEventButton::Left,
            });
        std::thread::sleep(std::time::Duration::from_millis(600));
        slint::platform::update_timers_and_animations();
        assert!(
            popup_size(&ui, tooltip_texts[0]).is_some(),
            "first tab tooltip appears"
        );
        window.window().dispatch_event(WindowEvent::PointerMoved {
            position: LogicalPosition::new(550.0, 500.0),
        });
        std::thread::sleep(std::time::Duration::from_millis(600));
        slint::platform::update_timers_and_animations();
        assert!(
            popup_size(&ui, tooltip_texts[0]).is_some(),
            "focus keeps first tooltip visible after hover ends"
        );

        for index in 1..tabs.len() {
            window.window().dispatch_event(WindowEvent::KeyPressed {
                text: slint::platform::Key::Tab.into(),
            });
            std::thread::sleep(std::time::Duration::from_millis(600));
            slint::platform::update_timers_and_animations();
            assert!(
                popup_size(&ui, tooltip_texts[index - 1]).is_none(),
                "Tab focus loss closes prior tooltip (reduced_effects={}, {})",
                reduced_effects,
                tabs[index - 1]
            );
            assert!(
                popup_size(&ui, tooltip_texts[index]).is_some(),
                "Tab focuses {} and shows its tooltip without hover",
                tabs[index]
            );
            assert_eq!(
                ui.get_game_settings_category(),
                0,
                "Tab navigation does not activate a tab"
            );
        }
    }

    let first = ElementHandle::find_by_accessible_label(&ui, tabs[0])
        .find(|element| element.size().height >= 44.0 && element.size().width >= 44.0)
        .expect("first settings tab is focusable");
    let first_pos = first.absolute_position();
    let first_size = first.size();
    let first_point = LogicalPosition::new(
        first_pos.x + first_size.width / 2.0,
        first_pos.y + first_size.height / 2.0,
    );
    window.window().dispatch_event(WindowEvent::PointerMoved {
        position: first_point,
    });
    window.window().dispatch_event(WindowEvent::PointerPressed {
        position: first_point,
        button: slint::platform::PointerEventButton::Left,
    });
    window
        .window()
        .dispatch_event(WindowEvent::PointerReleased {
            position: first_point,
            button: slint::platform::PointerEventButton::Left,
        });
    window.window().dispatch_event(WindowEvent::PointerMoved {
        position: LogicalPosition::new(550.0, 500.0),
    });
    std::thread::sleep(std::time::Duration::from_millis(600));
    slint::platform::update_timers_and_animations();
    assert!(
        popup_size(&ui, tooltip_texts[0]).is_some(),
        "focused A tooltip is visible"
    );

    let second = ElementHandle::find_by_accessible_label(&ui, tabs[1])
        .find(|element| element.size().height >= 44.0 && element.size().width >= 44.0)
        .expect("second settings tab is focusable");
    let second_pos = second.absolute_position();
    let second_size = second.size();
    let second_point = LogicalPosition::new(
        second_pos.x + second_size.width / 2.0,
        second_pos.y + second_size.height / 2.0,
    );
    window.window().dispatch_event(WindowEvent::PointerMoved {
        position: second_point,
    });
    std::thread::sleep(std::time::Duration::from_millis(1200));
    slint::platform::update_timers_and_animations();
    assert!(
        popup_size(&ui, tooltip_texts[1]).is_some(),
        "hovered B remains owner beyond competing timer intervals"
    );
    window.window().dispatch_event(WindowEvent::PointerMoved {
        position: LogicalPosition::new(550.0, 500.0),
    });
    std::thread::sleep(std::time::Duration::from_millis(600));
    slint::platform::update_timers_and_animations();
    assert!(
        popup_size(&ui, tooltip_texts[0]).is_some(),
        "leaving B restores focused A tooltip"
    );

    for (theme, theme_name) in [(1, "light"), (2, "dark")] {
        ui.set_theme_mode(theme);
        for (width, window_name) in [(1100, "1100"), (800, "800")] {
            window.set_size(PhysicalSize::new(width, 760));
            window.window().dispatch_event(WindowEvent::Resized {
                size: slint::LogicalSize::new(width as f32, 760.0),
            });
            for (target_index, target_name) in [(0, "first"), (tabs.len() - 1, "last")] {
                let first = ElementHandle::find_by_accessible_label(&ui, tabs[0])
                    .find(|element| element.size().height >= 44.0 && element.size().width >= 44.0)
                    .expect("first settings tab is focusable");
                let position = first.absolute_position();
                let size = first.size();
                let point = LogicalPosition::new(
                    position.x + size.width / 2.0,
                    position.y + size.height / 2.0,
                );
                window
                    .window()
                    .dispatch_event(WindowEvent::PointerMoved { position: point });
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
                window.window().dispatch_event(WindowEvent::PointerMoved {
                    position: LogicalPosition::new(5.0, 5.0),
                });
                for _ in 0..target_index {
                    window.window().dispatch_event(WindowEvent::KeyPressed {
                        text: slint::platform::Key::Tab.into(),
                    });
                }
                std::thread::sleep(std::time::Duration::from_millis(600));
                slint::platform::update_timers_and_animations();
                assert_eq!(
                    ui.get_game_settings_category(),
                    0,
                    "keyboard focus does not activate tabs"
                );
                assert!(popup_size(&ui, tooltip_texts[target_index]).is_some(),
                    "keyboard-focused {target_name} tab shows tooltip without hover ({theme_name}, {window_name})");
                capture(
                    &window,
                    width,
                    760,
                    &format!("keyboard-focus-{target_name}-{theme_name}-{window_name}"),
                );
            }
        }
    }

    ui.set_theme_mode(2);
    window.set_size(PhysicalSize::new(800, 760));
    window.window().dispatch_event(WindowEvent::Resized {
        size: slint::LogicalSize::new(800.0, 760.0),
    });
    std::thread::sleep(std::time::Duration::from_millis(250));
    slint::platform::update_timers_and_animations();
    let mut tab_bounds = Vec::new();
    for label in tabs {
        let tab = ElementHandle::find_by_accessible_label(&ui, label)
            .find(|element| element.size().width >= 44.0 && element.size().height >= 44.0)
            .unwrap_or_else(|| panic!("compact settings target below 44px: {label}"));
        let position = tab.absolute_position();
        let size = tab.size();
        assert!(position.x >= 0.0 && position.x + size.width <= 800.0);
        tab_bounds.push((position.x, position.x + size.width));
    }
    tab_bounds.sort_by(|a, b| a.0.total_cmp(&b.0));
    assert!(
        tab_bounds
            .windows(2)
            .all(|pair| pair[0].1 <= pair[1].0 + 1.0),
        "compact tabs overlap"
    );
    for (index, label) in ["Vista", "Archivos"].iter().enumerate() {
        let tab = ElementHandle::find_by_accessible_label(&ui, label)
            .find(|element| element.size().height >= 44.0)
            .unwrap_or_else(|| panic!("missing boundary tab: {label}"));
        let position = tab.absolute_position();
        let size = tab.size();
        window.window().dispatch_event(WindowEvent::PointerMoved {
            position: LogicalPosition::new(
                position.x + size.width / 2.0,
                position.y + size.height / 2.0,
            ),
        });
        std::thread::sleep(std::time::Duration::from_millis(550));
        slint::platform::update_timers_and_animations();
        let tooltip_text = if index == 0 { "Vista" } else { "Archivos" };
        let pixels = capture(&window, 800, 760, &format!("tooltip-dark-edge-{index}"));
        let (popup_width, popup_height) = popup_size(&ui, tooltip_text)
            .unwrap_or_else(|| panic!("dark popup with exact text missing for {label}"));
        let expected_x = (position.x + (size.width - popup_width as f32) / 2.0)
            .clamp(4.0, 800.0 - popup_width as f32 - 4.0);
        let expected_y = (position.y - popup_height as f32 - 6.0).max(4.0);
        let popup_x = expected_x.round() as u32;
        let popup_y = expected_y.round() as u32;
        assert!(tooltip_border_visible(&pixels, 800, 760, popup_x, popup_y, popup_width, popup_height),
            "dark {label} popup border absent at ({popup_x},{popup_y}) size ({popup_width},{popup_height}); anchor {position:?} {size:?}");
        let tooltip = ElementHandle::find_by_accessible_label(&ui, tooltip_text)
            .find(|element| element.size().width > 0.0 && element.size().height < 40.0)
            .unwrap_or_else(|| panic!("dark edge tooltip missing for {label}"));
        let location = tooltip.absolute_position();
        let size = tooltip.size();
        assert!(
            location.x >= 0.0 && location.y >= 0.0,
            "dark tooltip starts on-screen"
        );
        assert!(
            location.x + size.width <= 800.0,
            "dark tooltip stays within right edge"
        );
        assert!(
            location.y + size.height <= 760.0,
            "dark tooltip stays within bottom edge"
        );
        window.window().dispatch_event(WindowEvent::PointerMoved {
            position: LogicalPosition::new(5.0, 5.0),
        });
        slint::platform::update_timers_and_animations();
    }
    let close_button = ElementHandle::find_by_accessible_label(&ui, "Cerrar diálogo")
        .find(|element| element.size().width == 40.0 && element.size().height == 40.0)
        .expect("icon button remains available");
    let position = close_button.absolute_position();
    let size = close_button.size();
    window.window().dispatch_event(WindowEvent::PointerMoved {
        position: LogicalPosition::new(
            position.x + size.width / 2.0,
            position.y + size.height / 2.0,
        ),
    });
    std::thread::sleep(std::time::Duration::from_millis(550));
    slint::platform::update_timers_and_animations();
    let icon_pixels = capture(&window, 800, 760, "icon-button-tooltip-dark");
    let (icon_popup_width, icon_popup_height) =
        popup_size(&ui, "Cerrar diálogo").expect("icon tooltip has an accessible popup surface");
    let icon_x = (position.x + (size.width - icon_popup_width as f32) / 2.0)
        .clamp(4.0, 800.0 - icon_popup_width as f32 - 4.0)
        .round() as u32;
    let icon_y = (position.y + size.height + 6.0).round() as u32;
    assert!(
        tooltip_border_visible(
            &icon_pixels,
            800,
            760,
            icon_x,
            icon_y,
            icon_popup_width,
            icon_popup_height
        ),
        "icon popup is rendered at the expected anchor-relative position"
    );
    let icon_tooltip = ElementHandle::find_by_accessible_label(&ui, "Cerrar diálogo")
        .find(|element| element.size().width > 0.0 && element.size().height < 40.0)
        .expect("icon button tooltip appears");
    let location = icon_tooltip.absolute_position();
    let size = icon_tooltip.size();
    assert!(
        location.x + size.width <= 800.0,
        "icon tooltip stays within window width"
    );
    assert!(
        location.y + size.height <= 760.0,
        "icon tooltip stays within window height"
    );

    window.set_size(PhysicalSize::new(180, 100));
    window.window().dispatch_event(WindowEvent::Resized {
        size: slint::LogicalSize::new(180.0, 100.0),
    });
    window.window().dispatch_event(WindowEvent::PointerMoved {
        position: LogicalPosition::new(5.0, 5.0),
    });
    slint::platform::update_timers_and_animations();
    let sidebar_button = ElementHandle::find_by_accessible_label(&ui, "Ajustes")
        .find(|element| element.size().width == 40.0 && element.size().height == 40.0)
        .expect("header icon button remains at narrow window width");
    let position = sidebar_button.absolute_position();
    let size = sidebar_button.size();
    window.window().dispatch_event(WindowEvent::PointerMoved {
        position: LogicalPosition::new(
            position.x + size.width / 2.0,
            position.y + size.height / 2.0,
        ),
    });
    std::thread::sleep(std::time::Duration::from_millis(550));
    slint::platform::update_timers_and_animations();
    let narrow_pixels = capture(&window, 180, 100, "icon-button-tooltip-narrow");
    let (narrow_width, narrow_height) =
        popup_size(&ui, "Ajustes").expect("narrow icon tooltip is visible");
    assert!(narrow_width <= 172 && narrow_height <= 92);
    let narrow_x = (position.x + (size.width - narrow_width as f32) / 2.0)
        .clamp(4.0, 180.0 - narrow_width as f32 - 4.0)
        .round() as u32;
    let narrow_y = (position.y + size.height + 6.0)
        .min(100.0 - narrow_height as f32 - 4.0)
        .round() as u32;
    assert!(tooltip_border_visible(
        &narrow_pixels,
        180,
        100,
        narrow_x,
        narrow_y,
        narrow_width,
        narrow_height
    ));
}
