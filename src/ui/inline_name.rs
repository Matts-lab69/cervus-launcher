use std::collections::HashMap;
use std::time::{Duration, Instant};

const DEBOUNCE: Duration = Duration::from_millis(450);

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InlineNameEvent {
    Waiting,
    Save {
        request_id: String,
        id: String,
        value: String,
    },
}

#[derive(Debug)]
struct Queued {
    value: String,
    since: Instant,
}

#[derive(Debug)]
struct Flight {
    request_id: String,
    id: String,
    value: String,
}

#[derive(Debug, Default)]
struct GameState {
    queued: Option<Queued>,
    retry_value: Option<String>,
    pending: bool,
    error: String,
}

#[derive(Debug, Default)]
pub struct InlineNameAutosave {
    games: HashMap<String, GameState>,
    flight: Option<Flight>,
    next_request: u64,
}

impl InlineNameAutosave {
    pub fn remove_game(&mut self, id: &str) {
        self.games.remove(id);
        if self.flight.as_ref().is_some_and(|flight| flight.id == id) {
            self.flight = None;
        }
    }

    pub fn edit(&mut self, id: String, value: String) -> Result<(), &'static str> {
        let state = self.games.entry(id.clone()).or_default();
        if id.is_empty() || value.trim().is_empty() {
            state.queued = None;
            state.pending = self.flight.as_ref().is_some_and(|flight| flight.id == id);
            state.error = "El nombre no puede estar vacío.".into();
            return Err("El nombre no puede estar vacío.");
        }
        state.error.clear();
        state.retry_value = None;
        state.pending = true;
        state.queued = Some(Queued {
            value,
            since: Instant::now(),
        });
        Ok(())
    }

    pub fn tick_any(&mut self, force: bool) -> InlineNameEvent {
        if self.flight.is_some() {
            return InlineNameEvent::Waiting;
        }
        let next = self
            .games
            .iter()
            .filter_map(|(id, state)| state.queued.as_ref().map(|queued| (id.clone(), queued)))
            .min_by_key(|(_, queued)| queued.since);
        let Some((id, queued)) = next else {
            return InlineNameEvent::Waiting;
        };
        if !force && queued.since.elapsed() < DEBOUNCE {
            return InlineNameEvent::Waiting;
        }
        let value = self
            .games
            .get_mut(&id)
            .unwrap()
            .queued
            .take()
            .unwrap()
            .value;
        self.next_request = self.next_request.wrapping_add(1);
        let request_id = format!("name:{}", self.next_request);
        self.flight = Some(Flight {
            request_id: request_id.clone(),
            id: id.clone(),
            value: value.clone(),
        });
        InlineNameEvent::Save {
            request_id,
            id,
            value,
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
                state.pending = state.queued.is_some();
                state.retry_value = None;
            }
            Err(_) if state.queued.is_some() => {
                // A newer user edit supersedes this failed value; let it run next.
                state.pending = true;
            }
            Err(error) => {
                state.pending = false;
                state.error = error;
                state.retry_value = Some(flight.value);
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
        if state.queued.is_some() {
            state.pending = true;
        } else {
            state.pending = false;
            state.error = error;
            state.retry_value = Some(flight.value);
        }
    }

    pub fn retry(&mut self, id: &str, fallback_value: String) -> Result<(), &'static str> {
        let value = self
            .games
            .get_mut(id)
            .and_then(|state| state.retry_value.take())
            .unwrap_or(fallback_value);
        self.edit(id.to_owned(), value)
    }

    pub fn has_work(&self) -> bool {
        self.flight.is_some() || self.games.values().any(|state| state.queued.is_some())
    }

    pub fn has_error(&self) -> bool {
        self.games.values().any(|state| !state.error.is_empty())
    }

    pub fn view(&self, id: &str) -> (bool, String) {
        self.games
            .get(id)
            .map(|state| (state.pending, state.error.clone()))
            .unwrap_or_default()
    }
}
