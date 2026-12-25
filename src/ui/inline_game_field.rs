use crate::application::inline_edit::GameField;
use std::collections::HashMap;
use std::time::{Duration, Instant};

const DEBOUNCE: Duration = Duration::from_millis(450);

#[derive(Clone, PartialEq, Eq)]
pub enum Event {
    Waiting,
    Save {
        request_id: String,
        id: String,
        field: GameField,
        value: String,
    },
}

impl std::fmt::Debug for Event {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Waiting => formatter.write_str("Waiting"),
            Self::Save {
                request_id,
                id,
                field,
                ..
            } => formatter
                .debug_struct("Save")
                .field("request_id", request_id)
                .field("id", id)
                .field("field", field)
                .field("value", &"[redacted]")
                .finish(),
        }
    }
}

struct Queued {
    field: GameField,
    value: String,
    since: Instant,
}
struct Flight {
    request_id: String,
    id: String,
    field: GameField,
    value: String,
}
#[derive(Default)]
struct GameState {
    queued: HashMap<GameField, Queued>,
    failed: HashMap<GameField, Failed>,
    revisions: HashMap<GameField, u64>,
}
struct Failed {
    value: String,
    error: String,
}

#[derive(Default)]
pub struct InlineGameFieldAutosave {
    games: HashMap<String, GameState>,
    flight: Option<Flight>,
    next_request: u64,
    next_picker: u64,
    pickers: HashMap<u64, (String, GameField, u64)>,
}

impl InlineGameFieldAutosave {
    pub fn remove_game(&mut self, id: &str) {
        self.games.remove(id);
        self.pickers.retain(|_, (game, _, _)| game != id);
        if self.flight.as_ref().is_some_and(|flight| flight.id == id) {
            self.flight = None;
        }
    }

    pub fn edit(&mut self, id: String, field: GameField, value: String) {
        let state = self.games.entry(id).or_default();
        let revision = state.revisions.entry(field).or_default();
        *revision = revision.wrapping_add(1);
        state.failed.remove(&field);
        state.queued.insert(
            field,
            Queued {
                field,
                value,
                since: Instant::now(),
            },
        );
    }

    pub fn begin_picker(&mut self, id: &str, field: GameField) -> u64 {
        self.next_picker = self.next_picker.wrapping_add(1);
        let revision = *self
            .games
            .entry(id.to_owned())
            .or_default()
            .revisions
            .get(&field)
            .unwrap_or(&0);
        self.pickers
            .retain(|_, (game, pending_field, _)| game != id || *pending_field != field);
        self.pickers
            .insert(self.next_picker, (id.to_owned(), field, revision));
        self.next_picker
    }

    pub fn apply_picker(&mut self, token: u64, id: &str, field: GameField, value: String) -> bool {
        let Some((game, pending_field, revision)) = self.pickers.remove(&token) else {
            return false;
        };
        if game != id
            || pending_field != field
            || self
                .games
                .get(id)
                .and_then(|state| state.revisions.get(&field))
                .copied()
                .unwrap_or(0)
                != revision
        {
            return false;
        }
        self.edit(id.to_owned(), field, value);
        true
    }

    pub fn tick_any(&mut self, force: bool) -> Event {
        if self.flight.is_some() {
            return Event::Waiting;
        }
        let next = self
            .games
            .iter()
            .flat_map(|(id, state)| {
                state
                    .queued
                    .iter()
                    .map(move |(field, queued)| (id.clone(), *field, queued))
            })
            .filter(|(_, _, queued)| force || queued.since.elapsed() >= DEBOUNCE)
            .min_by_key(|(_, _, queued)| queued.since)
            .map(|(id, field, _)| (id, field));
        let Some((id, field)) = next else {
            return Event::Waiting;
        };
        let queued = self
            .games
            .get_mut(&id)
            .unwrap()
            .queued
            .remove(&field)
            .unwrap();
        self.next_request = self.next_request.wrapping_add(1);
        let request_id = format!("field:{}", self.next_request);
        self.flight = Some(Flight {
            request_id: request_id.clone(),
            id: id.clone(),
            field,
            value: queued.value.clone(),
        });
        Event::Save {
            request_id,
            id,
            field: queued.field,
            value: queued.value,
        }
    }

    pub fn acknowledge(&mut self, request_id: &str, id: &str, result: Result<(), String>) -> bool {
        let Some(flight) = self.flight.as_ref() else {
            return false;
        };
        if flight.request_id != request_id || flight.id != id {
            return false;
        }
        let flight = self.flight.take().expect("matching flight exists");
        let state = self.games.entry(id.to_owned()).or_default();
        match result {
            Ok(()) => {
                state.failed.remove(&flight.field);
            }
            Err(error) => {
                if !state.queued.contains_key(&flight.field) {
                    state.failed.insert(
                        flight.field,
                        Failed {
                            value: flight.value,
                            error,
                        },
                    );
                }
            }
        }
        true
    }

    pub fn send_failed(&mut self, request_id: &str, error: String) {
        let Some(flight) = self.flight.as_ref() else {
            return;
        };
        if flight.request_id != request_id {
            return;
        }
        let flight = self.flight.take().expect("matching flight exists");
        let state = self.games.entry(flight.id).or_default();
        if !state.queued.contains_key(&flight.field) {
            state.failed.insert(
                flight.field,
                Failed {
                    value: flight.value,
                    error,
                },
            );
        }
    }

    pub fn retry(&mut self, id: &str, field: GameField) -> bool {
        let Some(failed) = self
            .games
            .get_mut(id)
            .and_then(|state| state.failed.remove(&field))
        else {
            return false;
        };
        self.edit(id.to_owned(), field, failed.value);
        true
    }

    pub fn has_work(&self) -> bool {
        self.flight.is_some() || self.games.values().any(|state| !state.queued.is_empty())
    }

    pub fn has_error(&self) -> bool {
        self.games.values().any(|state| !state.failed.is_empty())
    }

    pub fn view(&self, id: &str) -> (bool, String) {
        let Some(state) = self.games.get(id) else {
            return (false, String::new());
        };
        let pending =
            !state.queued.is_empty() || self.flight.as_ref().is_some_and(|flight| flight.id == id);
        let error = state
            .failed
            .values()
            .map(|failed| failed.error.as_str())
            .collect::<Vec<_>>()
            .join(" · ");
        (pending, error)
    }

    pub fn field_error(&self, id: &str, field: GameField) -> String {
        self.games
            .get(id)
            .and_then(|state| state.failed.get(&field))
            .map(|failed| failed.error.clone())
            .unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn holds_other_selection_and_correlates_ack_and_validation_error() {
        let mut state = InlineGameFieldAutosave::default();
        state.edit("a".into(), GameField::Arguments, "--safe".into());
        assert_eq!(state.tick_any(false), Event::Waiting);
        std::thread::sleep(Duration::from_millis(460));
        let Event::Save {
            request_id,
            id,
            field,
            value,
        } = state.tick_any(false)
        else {
            panic!()
        };
        assert_eq!(field, GameField::Arguments);
        assert_eq!(value, "--safe");
        assert!(!state.acknowledge("stale", &id, Ok(())));
        assert!(state.acknowledge(&request_id, &id, Err("invalid arguments".into())));
        assert_eq!(state.view("a"), (false, "invalid arguments".into()));
    }

    #[test]
    fn environment_edit_is_isolated_per_game_and_acknowledged_by_request() {
        let mut state = InlineGameFieldAutosave::default();
        state.edit(
            "game-a".into(),
            GameField::Environment,
            "TOKEN=secret".into(),
        );
        state.edit("game-b".into(), GameField::Environment, "MODE=test".into());
        let Event::Save {
            request_id,
            id,
            field,
            value,
        } = state.tick_any(true)
        else {
            panic!()
        };
        assert_eq!(field, GameField::Environment);
        assert_eq!(value, "TOKEN=secret");
        assert!(!state.acknowledge("stale", &id, Ok(())));
        assert!(state.acknowledge(&request_id, &id, Ok(())));
        assert!(state.has_work());
        assert!(matches!(state.tick_any(true), Event::Save { id, .. } if id == "game-b"));
    }

    #[test]
    fn priority_save_reports_failure_and_retries_the_same_value() {
        let mut state = InlineGameFieldAutosave::default();
        state.edit(
            "native-game".into(),
            GameField::ProcessPriority,
            "high".into(),
        );
        let Event::Save {
            request_id,
            id,
            field,
            value,
        } = state.tick_any(true)
        else {
            panic!()
        };
        assert_eq!(field, GameField::ProcessPriority);
        assert_eq!(value, "high");
        assert!(state.acknowledge(&request_id, &id, Err("disk full".into())));
        assert_eq!(
            state.field_error("native-game", GameField::ProcessPriority),
            "disk full"
        );
        assert!(state.retry("native-game", GameField::ProcessPriority));
        let Event::Save {
            request_id,
            id,
            field,
            value,
        } = state.tick_any(true)
        else {
            panic!()
        };
        assert_eq!(field, GameField::ProcessPriority);
        assert_eq!(value, "high");
        assert!(state.acknowledge(&request_id, &id, Ok(())));
        assert!(state
            .field_error("native-game", GameField::ProcessPriority)
            .is_empty());
    }

    #[test]
    fn retry_preserves_full_notes_and_environment_payload_without_rendering_it_in_errors() {
        let mut state = InlineGameFieldAutosave::default();
        let notes = "line one\nline two — full text";
        state.edit("game".into(), GameField::Notes, notes.into());
        let Event::Save {
            request_id,
            id,
            value,
            ..
        } = state.tick_any(true)
        else {
            panic!()
        };
        assert_eq!(value, notes);
        assert!(state.acknowledge(&request_id, &id, Err("disk write failed".into())));
        assert_eq!(state.view("game").1, "disk write failed");
        assert!(!state.view("game").1.contains(notes));
        assert!(state.retry("game", GameField::Notes));
        let Event::Save {
            request_id,
            id,
            value,
            ..
        } = state.tick_any(true)
        else {
            panic!()
        };
        assert_eq!(value, notes);
        assert!(state.acknowledge(&request_id, &id, Ok(())));

        let secret = "TOKEN=do-not-log\nMULTI=complete=value";
        state.edit("game".into(), GameField::Environment, secret.into());
        let event = state.tick_any(true);
        assert!(!format!("{event:?}").contains("do-not-log"));
        let Event::Save { value, .. } = event else {
            panic!()
        };
        assert_eq!(value, secret);
    }
}
