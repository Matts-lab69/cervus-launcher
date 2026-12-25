pub mod app;
pub mod artwork_manual;
pub mod artwork_worker;
pub mod bridge;
pub mod controller_worker;
pub mod copy;
pub mod dialogs;
pub mod engine;
pub mod font_preferences;
pub mod game_form;
pub mod inline_game_field;
pub mod inline_name;
pub mod media;
pub mod media_coordinator;
pub mod private_memory;
pub mod runtime;
pub mod shortcut_actions;
pub mod system_accent;
pub mod view;
pub mod visual_preferences;
pub mod workflows;

slint::include_modules!();

#[cfg(test)]
mod tutorial_tests {
    use super::MainWindow;
    use i_slint_backend_testing::ElementHandle;
    use slint::platform::PointerEventButton;

    #[test]
    fn tutorial_buttons_advance_back_and_skip() {
        i_slint_backend_testing::init_integration_test_with_system_time();
        slint::spawn_local(async {
            let ui = MainWindow::new().unwrap();
            ui.set_tutorial_visible(true);
            ui.set_tutorial_step(0);

            let next = ElementHandle::find_by_element_id(&ui, "MainWindow::next-tutorial-step")
                .next()
                .expect("next button should exist");
            for step in 1..=4 {
                next.single_click(PointerEventButton::Left).await;
                assert_eq!(ui.get_tutorial_step(), step);
            }

            let previous =
                ElementHandle::find_by_element_id(&ui, "MainWindow::previous-tutorial-step")
                    .next()
                    .expect("previous button should exist");
            previous.single_click(PointerEventButton::Left).await;
            assert_eq!(ui.get_tutorial_step(), 3);

            let skip = ElementHandle::find_by_element_id(&ui, "MainWindow::skip-tutorial")
                .next()
                .expect("skip button should exist");
            skip.single_click(PointerEventButton::Left).await;
            assert!(!ui.get_tutorial_visible());
            slint::quit_event_loop().unwrap();
        })
        .unwrap();
        slint::run_event_loop().unwrap();
    }
}
