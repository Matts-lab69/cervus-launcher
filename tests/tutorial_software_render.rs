use cervus_launcher::ui::MainWindow;
use i_slint_backend_testing::ElementHandle;
use image::{ImageBuffer, Rgb};
use sha2::{Digest, Sha256};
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
        let inv = 255 - color.alpha as u32;
        self.0 = (color.red as u32 + self.0 as u32 * inv / 255).min(255) as u8;
        self.1 = (color.green as u32 + self.1 as u32 * inv / 255).min(255) as u8;
        self.2 = (color.blue as u32 + self.2 as u32 * inv / 255).min(255) as u8;
    }

    fn from_rgb(r: u8, g: u8, b: u8) -> Self {
        Self(r, g, b)
    }
}

struct HeadlessPlatform(Rc<MinimalSoftwareWindow>);

impl Platform for HeadlessPlatform {
    fn create_window_adapter(&self) -> Result<Rc<dyn WindowAdapter>, PlatformError> {
        Ok(self.0.clone())
    }
}

fn capture(window: &Rc<MinimalSoftwareWindow>, width: u32, height: u32, name: &str) -> [u8; 32] {
    let mut pixels = vec![Pixel::default(); (width * height) as usize];
    window.request_redraw();
    window.draw_if_needed(|renderer| {
        renderer.render(&mut pixels, width as usize);
    });
    let bytes: Vec<u8> = pixels.iter().flat_map(|p| [p.0, p.1, p.2]).collect();
    let image: ImageBuffer<Rgb<u8>, _> = ImageBuffer::from_raw(width, height, bytes).unwrap();
    let output = std::env::var_os("CERVUS_TUTORIAL_CAPTURE_DIR")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| std::path::PathBuf::from("target/tutorial-captures"));
    std::fs::create_dir_all(&output).unwrap();
    image.save(output.join(format!("{name}.png"))).unwrap();
    Sha256::digest(image.as_raw()).into()
}

fn click(window: &Rc<MinimalSoftwareWindow>, x: f32, y: f32) {
    let position = LogicalPosition::new(x, y);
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

fn click_element(window: &Rc<MinimalSoftwareWindow>, ui: &MainWindow, id: &str) {
    let element = ElementHandle::find_by_element_id(ui, id)
        .next()
        .unwrap_or_else(|| panic!("element {id} exists"));
    let point = element.absolute_position();
    let size = element.size();
    click(
        window,
        point.x + size.width / 2.0,
        point.y + size.height / 2.0,
    );
}

fn assert_same_bounds(first: &ElementHandle, second: &ElementHandle) {
    let first_position = first.absolute_position();
    let second_position = second.absolute_position();
    let first_size = first.size();
    let second_size = second.size();
    assert!(
        (first_position.x - second_position.x).abs() < 0.1,
        "highlight {first_position:?} {first_size:?}; target {second_position:?} {second_size:?}"
    );
    assert!((first_position.y - second_position.y).abs() < 0.1);
    assert!((first_size.width - second_size.width).abs() < 0.1);
    assert!((first_size.height - second_size.height).abs() < 0.1);
}

fn assert_no_overlap(first: &ElementHandle, second: &ElementHandle) {
    let first_position = first.absolute_position();
    let second_position = second.absolute_position();
    let first_size = first.size();
    let second_size = second.size();
    assert!(
        first_position.x + first_size.width <= second_position.x
            || second_position.x + second_size.width <= first_position.x
            || first_position.y + first_size.height <= second_position.y
            || second_position.y + second_size.height <= first_position.y,
        "tutorial card overlaps its highlighted target"
    );
}

fn assert_contains(container: &ElementHandle, target: &ElementHandle) {
    let container_position = container.absolute_position();
    let container_size = container.size();
    let target_position = target.absolute_position();
    let target_size = target.size();
    assert!(target_position.x >= container_position.x - 0.1);
    assert!(target_position.y >= container_position.y - 0.1, "container {container_position:?} {container_size:?}; target {target_position:?} {target_size:?}");
    assert!(
        target_position.x + target_size.width <= container_position.x + container_size.width + 0.1
    );
    assert!(
        target_position.y + target_size.height
            <= container_position.y + container_size.height + 0.1
    );
}

#[test]
fn tutorial_steps_render_distinct_pngs_across_themes_sizes_and_sidebar_detail() {
    let window = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
    slint::platform::set_platform(Box::new(HeadlessPlatform(window.clone()))).unwrap();
    let ui = MainWindow::new().unwrap();
    let mut digests = Vec::new();
    for (width, height) in [(820, 650), (1100, 760)] {
        window.set_size(PhysicalSize::new(width, height));
        window.window().dispatch_event(WindowEvent::Resized {
            size: slint::LogicalSize::new(width as f32, height as f32),
        });
        for (theme, mode) in [("light", 1), ("dark", 2)] {
            ui.set_theme_mode(mode);
            for collapsed in [false, true] {
                for detail in [false, true] {
                    ui.set_sidebar_collapsed(collapsed);
                    ui.set_selected_id(if detail { "tutorial-demo-game" } else { "" }.into());
                    ui.set_game_settings_open(false);
                    ui.set_tutorial_visible(true);
                    ui.set_tutorial_step(0);
                    let config = format!(
                        "{theme}-{width}x{height}-sidebar-{}-detail-{}",
                        if collapsed { "collapsed" } else { "expanded" },
                        if detail { "shown" } else { "hidden" }
                    );
                    let mut step_hashes = Vec::new();
                    for step in 0..5 {
                        if step == 1 {
                            let card =
                                ElementHandle::find_by_element_id(&ui, "MainWindow::tutorial-card")
                                    .next()
                                    .expect("tutorial card exists");
                            let target = ElementHandle::find_by_element_id(
                                &ui,
                                "MainWindow::sidebar-tutorial-highlight",
                            )
                            .next()
                            .expect("sidebar highlight exists");
                            assert_no_overlap(&card, &target);
                        }
                        if step == 2 && detail {
                            let card =
                                ElementHandle::find_by_element_id(&ui, "MainWindow::tutorial-card")
                                    .next()
                                    .expect("tutorial card exists");
                            let highlight = ElementHandle::find_by_element_id(
                                &ui,
                                "MainWindow::detail-tutorial-highlight",
                            )
                            .next()
                            .expect("detail step highlight exists");
                            let panel =
                                ElementHandle::find_by_element_id(&ui, "MainWindow::detail-panel")
                                    .next()
                                    .expect("visible detail panel exists");
                            assert_same_bounds(&highlight, &panel);
                            assert_no_overlap(&card, &highlight);
                        }
                        if step == 2 && !detail {
                            let highlight = ElementHandle::find_by_element_id(
                                &ui,
                                "MainWindow::library-tutorial-highlight",
                            )
                            .next()
                            .expect("library step highlight exists");
                            assert!(highlight.size().width > 0.0);
                            assert!(highlight.size().height > 0.0);
                        }
                        if step == 3 {
                            assert_eq!(ui.get_game_settings_open(), detail);
                            let card =
                                ElementHandle::find_by_element_id(&ui, "MainWindow::tutorial-card")
                                    .next()
                                    .expect("tutorial card exists");
                            if detail {
                                let bar = ElementHandle::find_by_element_id(
                                    &ui,
                                    "GameDetail::settings-icon-bar",
                                )
                                .next()
                                .expect("real game settings icon bar exists");
                                assert_no_overlap(&card, &bar);
                                assert!((bar.size().height - 60.0).abs() < 0.1);
                                assert!(bar.size().width > 0.0);
                                for label in [
                                    "Vista",
                                    "Lanzamiento",
                                    "Optimización",
                                    "Estadísticas",
                                    "Archivos",
                                ] {
                                    let bar_position = bar.absolute_position();
                                    let bar_size = bar.size();
                                    let tab = ElementHandle::find_by_accessible_label(&ui, label)
                                        .find(|candidate| {
                                            let position = candidate.absolute_position();
                                            position.x >= bar_position.x - 0.1
                                                && position.y >= bar_position.y - 0.1
                                                && position.x + candidate.size().width
                                                    <= bar_position.x + bar_size.width + 0.1
                                                && position.y + candidate.size().height
                                                    <= bar_position.y + bar_size.height + 0.1
                                        })
                                        .unwrap_or_else(|| {
                                            panic!("game settings tab {label} is within real bar")
                                        });
                                    assert_contains(&bar, &tab);
                                }
                            } else {
                                let highlight = ElementHandle::find_by_element_id(
                                    &ui,
                                    "MainWindow::global-settings-tutorial-highlight",
                                )
                                .next()
                                .expect("global settings highlight exists");
                                assert_no_overlap(&card, &highlight);
                                let settings_button =
                                    ElementHandle::find_by_accessible_label(&ui, "Ajustes")
                                        .next()
                                        .expect("global settings control exists");
                                assert_same_bounds(&highlight, &settings_button);
                            }
                        }
                        let name = format!("{config}-step-{step}");
                        let digest = capture(&window, width, height, &name);
                        step_hashes.push(digest);
                        digests.push((name, digest));
                        if step < 4 {
                            let button = ElementHandle::find_by_element_id(
                                &ui,
                                "MainWindow::next-tutorial-step",
                            )
                            .next()
                            .expect("tutorial next button exists");
                            let point = button.absolute_position();
                            let size = button.size();
                            click(
                                &window,
                                point.x + size.width / 2.0,
                                point.y + size.height / 2.0,
                            );
                            assert_eq!(
                                ui.get_tutorial_step(),
                                step + 1,
                                "next click failed at {step} in {config}"
                            );
                            if step == 2 && detail {
                                assert!(
                                    ui.get_game_settings_open(),
                                    "tutorial opens game settings"
                                );
                            }
                            if step == 3 && detail {
                                assert!(
                                    !ui.get_game_settings_open(),
                                    "leaving step 3 restores settings state"
                                );
                            }
                        }
                    }
                    let distinct_steps: std::collections::HashSet<_> = step_hashes.iter().collect();
                    assert_eq!(
                        distinct_steps.len(),
                        5,
                        "tutorial steps must render differently in {config}"
                    );
                }
            }
        }
    }
    ui.set_selected_id("tutorial-demo-game".into());
    slint::platform::update_timers_and_animations();
    ui.set_game_settings_open(false);
    ui.set_tutorial_step(0);
    ui.set_tutorial_visible(true);
    for _ in 0..3 {
        click_element(&window, &ui, "MainWindow::next-tutorial-step");
    }
    assert_eq!(ui.get_tutorial_step(), 3);
    assert!(ui.get_game_settings_open());
    click_element(&window, &ui, "MainWindow::previous-tutorial-step");
    assert_eq!(ui.get_tutorial_step(), 2);
    assert!(!ui.get_game_settings_open(), "back restores settings state");
    click_element(&window, &ui, "MainWindow::next-tutorial-step");
    click_element(&window, &ui, "MainWindow::skip-tutorial");
    assert!(!ui.get_tutorial_visible());
    assert!(!ui.get_game_settings_open(), "skip restores settings state");

    ui.set_tutorial_step(0);
    ui.set_tutorial_visible(true);
    for _ in 0..3 {
        click_element(&window, &ui, "MainWindow::next-tutorial-step");
    }
    window.window().dispatch_event(WindowEvent::KeyPressed {
        text: slint::platform::Key::Escape.into(),
    });
    assert!(!ui.get_tutorial_visible());
    assert!(
        !ui.get_game_settings_open(),
        "Escape restores settings state"
    );

    ui.set_tutorial_step(0);
    ui.set_tutorial_visible(true);
    for _ in 0..3 {
        click_element(&window, &ui, "MainWindow::next-tutorial-step");
    }
    ui.set_selected_id("another-game".into());
    assert!(
        ui.get_game_settings_open(),
        "selection change preserves tutorial panel"
    );
    ui.set_selected_id("".into());
    slint::platform::update_timers_and_animations();
    assert!(
        !ui.get_game_settings_open(),
        "empty selection falls back globally"
    );
    ui.set_selected_id("tutorial-demo-game".into());
    slint::platform::update_timers_and_animations();
    assert!(ui.get_tutorial_visible());
    assert_eq!(ui.get_tutorial_step(), 3);
    assert!(
        ui.get_game_settings_open(),
        "selection restores game settings target"
    );
    ui.set_tutorial_visible(false);
    slint::platform::update_timers_and_animations();
    assert!(!ui.get_game_settings_open());

    ui.set_selected_id("tutorial-demo-game".into());
    ui.set_game_settings_open(true);
    ui.set_tutorial_step(0);
    ui.set_tutorial_visible(true);
    for _ in 0..3 {
        click_element(&window, &ui, "MainWindow::next-tutorial-step");
    }
    ui.set_selected_id("another-game".into());
    ui.set_tutorial_visible(false);
    slint::platform::update_timers_and_animations();
    assert!(
        ui.get_game_settings_open(),
        "changing tutorial target restores the new selection's prior open state"
    );
    ui.set_game_settings_open(false);
    for (index, (name, hash)) in digests.iter().enumerate() {
        for (other_name, other_hash) in &digests[index + 1..] {
            if hash == other_hash {
                let collapsed = name.replace("sidebar-expanded", "sidebar-collapsed");
                let reverse = other_name.replace("sidebar-expanded", "sidebar-collapsed");
                assert!(
                    collapsed == reverse && name != other_name,
                    "unexpected identical captures: {name} and {other_name}"
                );
            }
        }
    }
    for (name, hash) in digests {
        let encoded = hash
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect::<String>();
        println!("{name} {encoded}");
    }
}
