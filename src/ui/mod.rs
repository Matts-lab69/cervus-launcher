pub mod app;
pub mod artwork_worker;
pub mod bridge;
pub mod controller_worker;
pub mod copy;
pub mod dialogs;
pub mod engine;
pub mod font_preferences;
pub mod game_form;
pub mod media;
pub mod media_coordinator;
pub mod private_memory;
pub mod runtime;
pub mod system_accent;
pub mod view;
pub mod visual_preferences;
pub mod workflows;

slint::include_modules!();
