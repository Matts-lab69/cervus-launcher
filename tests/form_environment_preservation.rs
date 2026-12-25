use cervus_launcher::domain::{game::Game, ids::GameId};
use std::path::PathBuf;

#[test]
fn form_data_round_trip_keeps_environment_and_ui_rebuilds_preserve_it() {
    let mut game = Game::new(GameId::random(), "Test", PathBuf::from("game.exe")).unwrap();
    game.environment.insert("TOKEN".into(), "plain text".into());
    game.environment.insert("EMPTY".into(), String::new());
    let encoded = toml::to_string(&game).unwrap();
    let decoded: Game = toml::from_str(&encoded).unwrap();
    assert_eq!(decoded.environment, game.environment);

    let component = std::fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/ui/components/GameFormDialog.slint"
    ))
    .unwrap();
    for update in component.split("root.form-data = {").skip(1) {
        let reconstructed = update.split('}').next().unwrap();
        assert!(
            reconstructed.contains("environment:"),
            "form update dropped environment"
        );
    }
}
