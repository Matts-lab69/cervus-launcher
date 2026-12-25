use cervus_launcher::application::config::AppConfig;
use cervus_launcher::application::controller::AppController;
use cervus_launcher::application::inline_edit::{GameField, GameFieldValue};
use cervus_launcher::application::ports::{GameLauncher, LibraryStore, RunningProcess};
use cervus_launcher::domain::game::Game;
use cervus_launcher::domain::ids::{GameId, LibraryId};
use cervus_launcher::domain::library::Library;
use cervus_launcher::infra::errors::InfraError;
use cervus_launcher::ui::controller_worker::ControllerCommand;
use cervus_launcher::ui::engine::UiEngine;
use cervus_launcher::ui::inline_game_field::{Event as FieldEvent, InlineGameFieldAutosave};
use cervus_launcher::ui::inline_name::{InlineNameAutosave, InlineNameEvent};
use std::path::{Path, PathBuf};
use std::process::ExitStatus;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::thread;
use std::time::Duration;

struct TestStore {
    library: Mutex<Library>,
    fail_next_save: AtomicBool,
}

impl LibraryStore for TestStore {
    fn load_library(&self) -> Result<Library, InfraError> {
        Ok(self.library.lock().unwrap().clone())
    }

    fn save_library(&self, library: &Library) -> Result<(), InfraError> {
        if self.fail_next_save.swap(false, Ordering::SeqCst) {
            return Err(InfraError::Unsupported(
                "injected disk write failure".into(),
            ));
        }
        *self.library.lock().unwrap() = library.clone();
        Ok(())
    }

    fn load_config(&self) -> Result<AppConfig, InfraError> {
        Ok(AppConfig::new())
    }

    fn save_config(&self, _: &AppConfig) -> Result<(), InfraError> {
        Ok(())
    }

    fn import_cover(&self, _: &str, _: &Path) -> Result<PathBuf, InfraError> {
        unreachable!("name editing does not import artwork")
    }
}

struct NoopLauncher;
struct NoopProcess;

impl GameLauncher for NoopLauncher {
    fn launch(&self, _: &Game) -> Result<Box<dyn RunningProcess>, InfraError> {
        Ok(Box::new(NoopProcess))
    }
}

impl RunningProcess for NoopProcess {
    fn try_wait(&mut self) -> Result<Option<ExitStatus>, InfraError> {
        Ok(None)
    }

    fn stop(&mut self) -> Result<(), InfraError> {
        Ok(())
    }
}

fn engine(
    fail_next_save: bool,
) -> (
    UiEngine,
    mpsc::Receiver<ControllerCommand>,
    Arc<TestStore>,
    String,
    String,
) {
    let id_a = GameId::random();
    let id_b = GameId::random();
    let mut library = Library::new(LibraryId::default_library(), "test");
    library
        .add(Game::new(id_a, "Game A", "/games/a.exe".into()).unwrap())
        .unwrap();
    library
        .add(Game::new(id_b, "Game B", "/games/b.exe".into()).unwrap())
        .unwrap();
    let store = Arc::new(TestStore {
        library: Mutex::new(library),
        fail_next_save: AtomicBool::new(fail_next_save),
    });
    let store_port: Arc<dyn LibraryStore> = store.clone();
    let mut controller = AppController::new(store_port.clone(), Arc::new(NoopLauncher));
    controller.load();
    let (sender, receiver) = mpsc::channel();
    let engine = UiEngine::new(controller, store_port, std::env::temp_dir(), sender);
    (engine, receiver, store, id_a.to_string(), id_b.to_string())
}

fn flush_after_debounce(state: &mut InlineNameAutosave, selected_id: &str) -> InlineNameEvent {
    let _ = selected_id;
    thread::sleep(Duration::from_millis(470));
    state.tick_any(false)
}

#[test]
fn non_name_edits_return_correlated_field_acknowledgments() {
    let (mut engine, receiver, store, game_id, _) = engine(false);
    for (request, value) in [("one", "--first"), ("two", "--second")] {
        engine.handle(ControllerCommand::EditGameField {
            request_id: request.into(),
            id: game_id.clone(),
            field: GameField::Arguments,
            value: GameFieldValue::Text(value.into()),
        });
        match receiver.recv_timeout(Duration::from_secs(1)).unwrap() {
            ControllerCommand::InlineGameFieldCompleted {
                request_id,
                id,
                result,
            } => {
                assert_eq!(request_id, request);
                assert_eq!(id, game_id);
                assert!(result.is_ok());
            }
            _ => panic!("expected field acknowledgment"),
        }
    }
    assert_eq!(store.library.lock().unwrap().games[0].args, ["--second"]);
}

fn submit(
    engine: &mut UiEngine,
    receiver: &mpsc::Receiver<ControllerCommand>,
    event: InlineNameEvent,
) -> (String, String, Result<(), String>) {
    let InlineNameEvent::Save {
        request_id,
        id,
        value,
    } = event
    else {
        panic!("expected a debounced save")
    };
    engine.handle(ControllerCommand::EditGameField {
        request_id: request_id.clone(),
        id: id.clone(),
        field: GameField::Name,
        value: GameFieldValue::Text(value),
    });
    let ControllerCommand::InlineNameCompleted {
        request_id: ack_id,
        id: ack_game,
        result,
    } = receiver.recv_timeout(Duration::from_secs(1)).unwrap()
    else {
        panic!("expected inline-name acknowledgment")
    };
    assert_eq!(ack_id, request_id);
    assert_eq!(ack_game, id);
    (request_id, id, result)
}

#[test]
fn correlated_ack_handles_real_write_failure_and_explicit_retry() {
    let (mut engine, receiver, store, id_a, _) = engine(true);
    engine
        .controller
        .report_result(Err("unrelated earlier error".into()));
    let mut state = InlineNameAutosave::default();
    state.edit(id_a.clone(), "Renamed A".into()).unwrap();
    let first = flush_after_debounce(&mut state, &id_a);
    let (request, id, result) = submit(&mut engine, &receiver, first);
    assert!(result
        .as_ref()
        .unwrap_err()
        .contains("injected disk write failure"));
    assert!(state.acknowledge(&request, &id, result));
    let (pending, error) = state.view(&id_a);
    assert!(!pending);
    assert!(error.contains("injected disk write failure"));

    store.fail_next_save.store(true, Ordering::SeqCst);
    state.retry(&id_a, "Renamed A".into()).unwrap();
    let retry = flush_after_debounce(&mut state, &id_a);
    let (request, id, result) = submit(&mut engine, &receiver, retry);
    assert!(result
        .as_ref()
        .unwrap_err()
        .contains("injected disk write failure"));
    assert!(state.acknowledge(&request, &id, result));
    assert!(state.view(&id_a).1.contains("injected disk write failure"));

    state.retry(&id_a, "Renamed A".into()).unwrap();
    let retry = flush_after_debounce(&mut state, &id_a);
    let (request, id, result) = submit(&mut engine, &receiver, retry);
    assert!(result.is_ok());
    assert!(state.acknowledge(&request, &id, result));
    assert_eq!(
        store
            .library
            .lock()
            .unwrap()
            .find(&GameId::parse(&id_a).unwrap())
            .unwrap()
            .name,
        "Renamed A"
    );
    assert_eq!(state.view(&id_a), (false, String::new()));
}

#[test]
fn queues_latest_value_and_holds_other_game_edits_across_a_to_b_to_a() {
    let (mut engine, receiver, store, id_a, id_b) = engine(false);
    let mut state = InlineNameAutosave::default();
    state.edit(id_a.clone(), "A first".into()).unwrap();
    let first_a = flush_after_debounce(&mut state, &id_a);
    let InlineNameEvent::Save {
        request_id: first_request,
        ..
    } = &first_a
    else {
        panic!()
    };
    let first_request = first_request.clone();
    let (_, _, first_result) = submit(&mut engine, &receiver, first_a);
    state.edit(id_a.clone(), "A obsolete".into()).unwrap();
    state.edit(id_a.clone(), "A newest".into()).unwrap();
    state.edit(id_b.clone(), "B newest".into()).unwrap();
    assert_eq!(state.tick_any(false), InlineNameEvent::Waiting);
    assert!(state.acknowledge(&first_request, &id_a, first_result));
    assert_eq!(state.tick_any(false), InlineNameEvent::Waiting);
    let next_a = flush_after_debounce(&mut state, &id_a);
    let (request, id, result) = submit(&mut engine, &receiver, next_a);
    assert!(result.is_ok());
    assert!(state.acknowledge(&request, &id, result));

    let next_b = flush_after_debounce(&mut state, &id_b);
    let (request, id, result) = submit(&mut engine, &receiver, next_b);
    assert!(result.is_ok());
    assert!(state.acknowledge(&request, &id, result));
    let library = store.library.lock().unwrap();
    assert_eq!(
        library.find(&GameId::parse(&id_a).unwrap()).unwrap().name,
        "A newest"
    );
    assert_eq!(
        library.find(&GameId::parse(&id_b).unwrap()).unwrap().name,
        "B newest"
    );
    assert_eq!(state.view(&id_a), (false, String::new()));
    assert_eq!(state.view(&id_b), (false, String::new()));
}

#[test]
fn selection_change_does_not_cancel_debounced_name_or_other_field_write() {
    let (mut engine, receiver, store, id_a, _) = engine(false);
    let mut names = InlineNameAutosave::default();
    let mut fields = InlineGameFieldAutosave::default();
    names
        .edit(id_a.clone(), "A changed before switching".into())
        .unwrap();
    fields.edit(
        id_a.clone(),
        GameField::Arguments,
        "--changed-before-switch".into(),
    );
    thread::sleep(Duration::from_millis(470));

    let name_event = names.tick_any(false);
    let (request, id, result) = submit(&mut engine, &receiver, name_event);
    assert_eq!(id, id_a);
    assert!(names.acknowledge(&request, &id, result));
    let FieldEvent::Save {
        request_id,
        id,
        field,
        value,
    } = fields.tick_any(false)
    else {
        panic!("selection-independent field queue must drain")
    };
    assert_eq!(id, id_a);
    engine.handle(ControllerCommand::EditGameField {
        request_id: request_id.clone(),
        id: id.clone(),
        field,
        value: GameFieldValue::Text(value),
    });
    let ControllerCommand::InlineGameFieldCompleted {
        request_id: ack_id,
        id: ack_game,
        result,
    } = receiver.recv_timeout(Duration::from_secs(1)).unwrap()
    else {
        panic!("expected field acknowledgment")
    };
    assert_eq!(ack_id, request_id);
    assert_eq!(ack_game, id);
    assert!(fields.acknowledge(&ack_id, &ack_game, result));
    let game = store
        .library
        .lock()
        .unwrap()
        .find(&GameId::parse(&id_a).unwrap())
        .unwrap()
        .clone();
    assert_eq!(game.name, "A changed before switching");
    assert_eq!(game.args, ["--changed-before-switch"]);
}

#[test]
fn close_before_debounce_forces_both_queues_to_persist_before_prepare_close() {
    let (mut engine, receiver, store, id_a, _) = engine(false);
    let mut names = InlineNameAutosave::default();
    let mut fields = InlineGameFieldAutosave::default();
    names.edit(id_a.clone(), "Close-safe name".into()).unwrap();
    fields.edit(id_a.clone(), GameField::Arguments, "--close-safe".into());

    let (request, id, result) = submit(&mut engine, &receiver, names.tick_any(true));
    assert!(names.acknowledge(&request, &id, result));
    let FieldEvent::Save {
        request_id,
        id,
        field,
        value,
    } = fields.tick_any(true)
    else {
        panic!("close drain must force queued fields immediately")
    };
    engine.handle(ControllerCommand::EditGameField {
        request_id: request_id.clone(),
        id: id.clone(),
        field,
        value: GameFieldValue::Text(value),
    });
    let ControllerCommand::InlineGameFieldCompleted {
        request_id: ack_id,
        id: ack_game,
        result,
    } = receiver.recv_timeout(Duration::from_secs(1)).unwrap()
    else {
        panic!("expected field acknowledgment before close")
    };
    assert!(fields.acknowledge(&ack_id, &ack_game, result));
    assert!(!names.has_work() && !fields.has_work());
    assert!(!names.has_error() && !fields.has_error());
    assert!(engine.handle(ControllerCommand::PrepareClose));
    let game = store
        .library
        .lock()
        .unwrap()
        .find(&GameId::parse(&id_a).unwrap())
        .unwrap()
        .clone();
    assert_eq!(game.name, "Close-safe name");
    assert_eq!(game.args, ["--close-safe"]);
}

#[test]
fn failed_save_blocks_close_and_retry_uses_the_failed_draft() {
    let (mut engine, receiver, _, id_a, _) = engine(true);
    let mut names = InlineNameAutosave::default();
    names
        .edit(id_a.clone(), "Must survive failure".into())
        .unwrap();
    let (request, id, result) = submit(&mut engine, &receiver, names.tick_any(true));
    assert!(result.is_err());
    assert!(names.acknowledge(&request, &id, result));
    assert!(names.has_error());
    assert!(!names.has_work());
    let close_sent = !names.has_error();
    assert!(!close_sent, "failed, unacknowledged draft must block close");

    names.retry(&id_a, "stale UI snapshot".into()).unwrap();
    let InlineNameEvent::Save { value, .. } = names.tick_any(true) else {
        panic!("retry should drain the preserved value")
    };
    assert_eq!(value, "Must survive failure");
}

#[test]
fn field_failures_stay_independent_while_other_field_persists_and_retry_unblocks_close() {
    let (mut engine, receiver, store, id_a, _) = engine(true);
    let workdir = tempfile::tempdir().unwrap();
    let workdir_value = workdir.path().to_string_lossy().into_owned();
    let mut fields = InlineGameFieldAutosave::default();
    fields.edit(id_a.clone(), GameField::Arguments, "--persist-me".into());
    fields.edit(
        id_a.clone(),
        GameField::WorkingDirectory,
        workdir_value.clone(),
    );

    let FieldEvent::Save {
        request_id,
        id,
        field,
        value,
    } = fields.tick_any(true)
    else {
        panic!("first field should dispatch")
    };
    assert_eq!(field, GameField::Arguments);
    engine.handle(ControllerCommand::EditGameField {
        request_id: request_id.clone(),
        id: id.clone(),
        field,
        value: GameFieldValue::Text(value),
    });
    let ControllerCommand::InlineGameFieldCompleted {
        request_id: ack,
        id: ack_id,
        result,
    } = receiver.recv_timeout(Duration::from_secs(1)).unwrap()
    else {
        panic!("first field should receive its correlated failure")
    };
    assert!(result.is_err());
    assert!(fields.acknowledge(&ack, &ack_id, result));
    assert!(!fields.field_error(&id_a, GameField::Arguments).is_empty());

    let FieldEvent::Save {
        request_id,
        id,
        field,
        value,
    } = fields.tick_any(true)
    else {
        panic!("the valid working-directory field must still drain")
    };
    assert_eq!(field, GameField::WorkingDirectory);
    engine.handle(ControllerCommand::EditGameField {
        request_id: request_id.clone(),
        id: id.clone(),
        field,
        value: GameFieldValue::Text(value),
    });
    let ControllerCommand::InlineGameFieldCompleted {
        request_id: ack,
        id: ack_id,
        result,
    } = receiver.recv_timeout(Duration::from_secs(1)).unwrap()
    else {
        panic!("working-directory save should be acknowledged")
    };
    assert!(result.is_ok());
    assert!(fields.acknowledge(&ack, &ack_id, result));
    assert!(!fields.has_work());
    assert!(fields.has_error(), "failed arguments still block close");
    assert!(!fields.retry(&id_a, GameField::WorkingDirectory));
    assert!(fields.retry(&id_a, GameField::Arguments));

    let FieldEvent::Save {
        request_id,
        id,
        field,
        value,
    } = fields.tick_any(true)
    else {
        panic!("retry should requeue only the failed arguments field")
    };
    assert_eq!(field, GameField::Arguments);
    assert_eq!(value, "--persist-me");
    engine.handle(ControllerCommand::EditGameField {
        request_id: request_id.clone(),
        id: id.clone(),
        field,
        value: GameFieldValue::Text(value),
    });
    let ControllerCommand::InlineGameFieldCompleted {
        request_id: ack,
        id: ack_id,
        result,
    } = receiver.recv_timeout(Duration::from_secs(1)).unwrap()
    else {
        panic!("retry should receive a success acknowledgment")
    };
    assert!(result.is_ok());
    assert!(fields.acknowledge(&ack, &ack_id, result));
    assert!(!fields.has_error());

    let game = store
        .library
        .lock()
        .unwrap()
        .find(&GameId::parse(&id_a).unwrap())
        .unwrap()
        .clone();
    assert_eq!(game.args, ["--persist-me"]);
    assert_eq!(game.working_dir.as_deref(), Some(workdir.path()));
}

#[test]
fn inline_executable_install_notes_and_steam_fields_validate_save_retry_and_preserve_siblings() {
    let (mut engine, receiver, store, id_a, _) = engine(false);
    let temp = tempfile::tempdir().unwrap();
    let executable = temp.path().join("replacement.exe");
    std::fs::write(&executable, b"game").unwrap();
    let install_dir = temp.path().join("install");
    std::fs::create_dir(&install_dir).unwrap();
    let mut fields = InlineGameFieldAutosave::default();

    for (field, desired_value, invalid) in [
        (
            GameField::Executable,
            executable.to_string_lossy().into_owned(),
            temp.path()
                .join("missing.exe")
                .to_string_lossy()
                .into_owned(),
        ),
        (
            GameField::InstallDirectory,
            install_dir.to_string_lossy().into_owned(),
            temp.path()
                .join("missing-dir")
                .to_string_lossy()
                .into_owned(),
        ),
    ] {
        fields.edit(id_a.clone(), field, invalid);
        let FieldEvent::Save {
            request_id,
            id,
            field,
            value,
        } = fields.tick_any(true)
        else {
            panic!("invalid draft should dispatch")
        };
        engine.handle(ControllerCommand::EditGameField {
            request_id: request_id.clone(),
            id: id.clone(),
            field,
            value: GameFieldValue::Text(value),
        });
        let ControllerCommand::InlineGameFieldCompleted {
            request_id: ack,
            id: ack_id,
            result,
        } = receiver.recv_timeout(Duration::from_secs(1)).unwrap()
        else {
            panic!("expected field acknowledgment")
        };
        assert!(result.is_err(), "invalid {field:?} must be rejected");
        assert!(fields.acknowledge(&ack, &ack_id, result));
        assert!(fields.retry(&id_a, field));
        fields.edit(id_a.clone(), field, desired_value);
        let FieldEvent::Save {
            request_id,
            id,
            field,
            value,
        } = fields.tick_any(true)
        else {
            panic!("retry draft should dispatch")
        };
        engine.handle(ControllerCommand::EditGameField {
            request_id: request_id.clone(),
            id: id.clone(),
            field,
            value: GameFieldValue::Text(value),
        });
        let ControllerCommand::InlineGameFieldCompleted {
            request_id: ack,
            id: ack_id,
            result,
        } = receiver.recv_timeout(Duration::from_secs(1)).unwrap()
        else {
            panic!("expected field acknowledgment")
        };
        assert!(result.is_ok(), "valid {field:?} should save");
        assert!(fields.acknowledge(&ack, &ack_id, result));
    }

    fields.edit(
        id_a.clone(),
        GameField::Notes,
        "first line\nsecond line".into(),
    );
    let FieldEvent::Save {
        request_id,
        id,
        field,
        value,
    } = fields.tick_any(true)
    else {
        panic!("notes should dispatch")
    };
    engine.handle(ControllerCommand::EditGameField {
        request_id: request_id.clone(),
        id: id.clone(),
        field,
        value: GameFieldValue::Text(value),
    });
    let ControllerCommand::InlineGameFieldCompleted {
        request_id: ack,
        id: ack_id,
        result,
    } = receiver.recv_timeout(Duration::from_secs(1)).unwrap()
    else {
        panic!("expected field acknowledgment")
    };
    assert!(result.is_ok());
    assert!(fields.acknowledge(&ack, &ack_id, result));

    fields.edit(
        id_a.clone(),
        GameField::OpenSteamBeforeLaunch,
        "true".into(),
    );
    let FieldEvent::Save {
        request_id,
        id,
        field,
        value,
    } = fields.tick_any(true)
    else {
        panic!("Steam preference should dispatch")
    };
    engine.handle(ControllerCommand::EditGameField {
        request_id: request_id.clone(),
        id: id.clone(),
        field,
        value: GameFieldValue::Text(value),
    });
    let ControllerCommand::InlineGameFieldCompleted {
        request_id: ack,
        id: ack_id,
        result,
    } = receiver.recv_timeout(Duration::from_secs(1)).unwrap()
    else {
        panic!("expected field acknowledgment")
    };
    assert!(result.is_ok());
    assert!(fields.acknowledge(&ack, &ack_id, result));

    let game = store
        .library
        .lock()
        .unwrap()
        .find(&GameId::parse(&id_a).unwrap())
        .unwrap()
        .clone();
    assert_eq!(game.executable, executable);
    assert_eq!(game.install_dir, install_dir);
    assert_eq!(game.notes, "first line\nsecond line");
    assert!(game.open_steam_before_launch);
    assert_eq!(game.name, "Game A");
}
