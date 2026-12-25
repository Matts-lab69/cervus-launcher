use cervus_launcher::ui::{GameRow, MainWindow};
use i_slint_backend_testing::ElementHandle;
use slint::platform::software_renderer::{MinimalSoftwareWindow, RepaintBufferType};
use slint::platform::{Platform, PlatformError, WindowAdapter, WindowEvent};
use slint::{ModelRc, PhysicalSize, VecModel};
use std::rc::Rc;

struct HeadlessPlatform(Rc<MinimalSoftwareWindow>);

impl Platform for HeadlessPlatform {
    fn create_window_adapter(&self) -> Result<Rc<dyn WindowAdapter>, PlatformError> {
        Ok(self.0.clone())
    }
}

fn game(index: usize) -> GameRow {
    GameRow {
        id: format!("game-{index}").into(),
        name: format!("A very long game title {index} — with additional descriptive text").into(),
        initial: "G".into(),
        tint: slint::Color::from_rgb_u8(80, 100, 130),
        cover: Default::default(),
        playtime: "2h".into(),
        last_played: "Today".into(),
        favorite: false,
        running: false,
        missing: false,
        error: "".into(),
        source: "".into(),
    }
}

#[test]
fn library_reflows_without_horizontal_overflow_or_column_overlap() {
    let window = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
    slint::platform::set_platform(Box::new(HeadlessPlatform(window.clone()))).unwrap();
    let ui = MainWindow::new().unwrap();
    for (width, height) in [(640, 500), (800, 600), (1280, 800)] {
        for card_size in 0..=2 {
            ui.set_card_size(card_size);
            for count in [1, 3, 15, 100] {
                ui.set_games(ModelRc::new(VecModel::from(
                    (0..count).map(game).collect::<Vec<_>>(),
                )));
                window.set_size(PhysicalSize::new(width, height));
                window.window().dispatch_event(WindowEvent::Resized {
                    size: slint::LogicalSize::new(width as f32, height as f32),
                });
                let sidebar = ElementHandle::find_by_element_id(&ui, "MainWindow::sidebar")
                    .next()
                    .unwrap();
                let library = ElementHandle::find_by_element_id(&ui, "MainWindow::library-scroll")
                    .next()
                    .unwrap();
                assert!(
                    sidebar.absolute_position().x + sidebar.size().width
                        <= library.absolute_position().x + 1.0
                );
                assert_eq!(sidebar.size().width, 220.0);
                assert!(library.absolute_position().x + library.size().width <= width as f32 + 1.0);
                let cards: Vec<_> =
                    ElementHandle::find_by_element_id(&ui, "GameGrid::game-card").collect();
                for card in &cards {
                    assert!(card.absolute_position().x >= library.absolute_position().x - 1.0);
                    assert!(
                        card.absolute_position().x + card.size().width
                            <= library.absolute_position().x + library.size().width + 1.0
                    );
                    assert_eq!(card.size().width, [144.0, 176.0, 208.0][card_size as usize]);
                }
                if count > 0 {
                    assert!(!cards.is_empty());
                }
            }
        }
        let selected = game(0);
        ui.set_detail(selected.clone());
        ui.set_selected_id(selected.id);
        ui.set_game_settings_open(false);
        for _ in 0..6 {
            slint::platform::update_timers_and_animations();
            std::thread::sleep(std::time::Duration::from_millis(20));
            let center = ElementHandle::find_by_element_id(&ui, "MainWindow::library-scroll")
                .next()
                .unwrap();
            let panel = ElementHandle::find_by_element_id(&ui, "MainWindow::detail-panel")
                .next()
                .unwrap();
            assert!(
                center.absolute_position().x + center.size().width
                    <= panel.absolute_position().x + 1.0
            );
        }
        ui.set_game_settings_open(true);
        window.window().dispatch_event(WindowEvent::Resized {
            size: slint::LogicalSize::new(width as f32, height as f32),
        });
        let library = ElementHandle::find_by_element_id(&ui, "MainWindow::library-scroll")
            .next()
            .unwrap();
        let detail = ElementHandle::find_by_element_id(&ui, "MainWindow::detail-panel")
            .next()
            .unwrap();
        assert!(
            library.absolute_position().x + library.size().width
                <= detail.absolute_position().x + 1.0
        );
        assert!(detail.absolute_position().x + detail.size().width <= width as f32 + 1.0);
        ui.set_game_settings_open(false);
        window.window().dispatch_event(WindowEvent::Resized {
            size: slint::LogicalSize::new(width as f32, height as f32),
        });
        let library = ElementHandle::find_by_element_id(&ui, "MainWindow::library-scroll")
            .next()
            .unwrap();
        let detail = ElementHandle::find_by_element_id(&ui, "MainWindow::detail-panel")
            .next()
            .unwrap();
        assert!(
            library.absolute_position().x + library.size().width
                <= detail.absolute_position().x + 1.0
        );
    }
}
