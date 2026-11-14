use super::disk_cache::DiskCache;
use super::processor::{decode_prepared, MediaKey, PreparedMedia, SourceIdentity};
use std::collections::{HashSet, VecDeque};
use std::sync::{mpsc, Arc, Condvar, Mutex};
use std::thread::{self, JoinHandle};

pub const MEDIA_QUEUE_CAPACITY: usize = 32;
const RESULT_QUEUE_CAPACITY: usize = 8;
const FAILURE_CACHE_CAPACITY: usize = 256;

#[derive(Clone, Hash, PartialEq, Eq)]
struct FailureKey {
    id: String,
    source: SourceIdentity,
    width: u32,
}

#[derive(Default)]
struct QueueState {
    jobs: VecDeque<QueuedJob>,
    outstanding: HashSet<MediaKey>,
    failed: HashSet<FailureKey>,
    failure_order: VecDeque<FailureKey>,
    generation: Option<u64>,
    stopping: bool,
}

struct QueuedJob {
    key: MediaKey,
    priority: bool,
}

pub struct MediaWorker {
    shared: Arc<(Mutex<QueueState>, Condvar)>,
    receiver: Option<mpsc::Receiver<PreparedMedia>>,
    join: Option<JoinHandle<()>>,
    available: bool,
}

impl MediaWorker {
    pub fn new(data_dir: std::path::PathBuf) -> Self {
        let shared = Arc::new((Mutex::new(QueueState::default()), Condvar::new()));
        let (result_sender, receiver) = mpsc::sync_channel(RESULT_QUEUE_CAPACITY);
        let worker_shared = Arc::clone(&shared);
        let cache = DiskCache::new(data_dir);
        let spawned = thread::Builder::new()
            .name("cervus-media".into())
            .spawn(move || loop {
                let key = {
                    let (lock, ready) = &*worker_shared;
                    let Ok(mut state) = lock.lock() else {
                        return;
                    };
                    let mut state = loop {
                        if let Some(job) = state.jobs.pop_front() {
                            break Some((state, job.key));
                        }
                        if state.stopping {
                            break None;
                        }
                        match ready.wait(state) {
                            Ok(next) => state = next,
                            Err(_) => return,
                        }
                    };
                    let Some((state, key)) = state.take() else {
                        return;
                    };
                    drop(state);
                    key
                };
                let image = cache.load(&key).or_else(|| {
                    let image = decode_prepared(&key.source, key.width);
                    if let Some(image) = &image {
                        let _ = cache.store(&key, image);
                    }
                    image
                });
                let image = if SourceIdentity::read(&key.source.path).as_ref() == Some(&key.source)
                {
                    image
                } else {
                    None
                };
                if image.is_none() {
                    tracing::warn!(
                        event = "media_load_failed",
                        media_kind = if key.width == 64 {
                            "cover_blur"
                        } else {
                            "cover_thumbnail"
                        },
                        width = key.width,
                        cause = "source_unavailable_changed_or_undecodable",
                        "Cover image could not be loaded"
                    );
                    if let Ok(mut state) = worker_shared.0.lock() {
                        let failed_key = FailureKey {
                            id: key.id.clone(),
                            source: key.source.clone(),
                            width: key.width,
                        };
                        if state.failed.insert(failed_key.clone()) {
                            state.failure_order.push_back(failed_key);
                            if state.failure_order.len() > FAILURE_CACHE_CAPACITY {
                                if let Some(expired) = state.failure_order.pop_front() {
                                    state.failed.remove(&expired);
                                }
                            }
                        }
                    }
                } else {
                    tracing::debug!(
                        event = "media_load_succeeded",
                        media_kind = if key.width == 64 {
                            "cover_blur"
                        } else {
                            "cover_thumbnail"
                        },
                        width = key.width,
                        "Cover image loaded"
                    );
                }
                if result_sender.send(PreparedMedia { key, image }).is_err() {
                    return;
                }
            });
        match spawned {
            Ok(join) => Self {
                shared,
                receiver: Some(receiver),
                join: Some(join),
                available: true,
            },
            Err(_) => Self {
                shared,
                receiver: Some(receiver),
                join: None,
                available: false,
            },
        }
    }

    pub fn request(&self, key: MediaKey, priority: bool) -> bool {
        if !self.available {
            return false;
        }
        let Ok(mut state) = self.shared.0.lock() else {
            return false;
        };
        if state
            .generation
            .is_some_and(|generation| key.generation < generation)
        {
            return false;
        }
        if state
            .generation
            .is_none_or(|generation| key.generation > generation)
        {
            state.generation = Some(key.generation);
            while let Some(stale) = state.jobs.pop_front() {
                state.outstanding.remove(&stale.key);
            }
        }
        let failure_key = FailureKey {
            id: key.id.clone(),
            source: key.source.clone(),
            width: key.width,
        };
        if state.failed.contains(&failure_key)
            || state.outstanding.contains(&key)
            || state.jobs.len() >= MEDIA_QUEUE_CAPACITY && !priority
        {
            return false;
        }
        state.outstanding.insert(key.clone());
        if priority {
            if state.jobs.len() >= MEDIA_QUEUE_CAPACITY {
                if let Some(position) = state.jobs.iter().rposition(|job| !job.priority) {
                    if let Some(discarded) = state.jobs.remove(position) {
                        state.outstanding.remove(&discarded.key);
                    }
                } else {
                    state.outstanding.remove(&key);
                    return false;
                }
            }
            state.jobs.push_front(QueuedJob { key, priority });
        } else {
            state.jobs.push_back(QueuedJob { key, priority });
        }
        self.shared.1.notify_one();
        true
    }

    pub fn try_recv(&self) -> Option<PreparedMedia> {
        let result = self.receiver.as_ref()?.try_recv().ok()?;
        if let Ok(mut state) = self.shared.0.lock() {
            state.outstanding.remove(&result.key);
        }
        Some(result)
    }
}

impl Drop for MediaWorker {
    fn drop(&mut self) {
        drop(self.receiver.take());
        if let Ok(mut state) = self.shared.0.lock() {
            state.stopping = true;
            state.jobs.clear();
        }
        self.shared.1.notify_all();
        if let Some(join) = self.join.take() {
            let _ = join.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::media::processor::SourceIdentity;
    use std::path::PathBuf;

    #[test]
    fn queue_is_bounded_and_deduplicates_keys() {
        let worker = MediaWorker::new(std::env::temp_dir().join(uuid::Uuid::new_v4().to_string()));
        let source = SourceIdentity {
            path: PathBuf::new(),
            length: 0,
            modified_nanos: 0,
        };
        let key = MediaKey {
            id: uuid::Uuid::new_v4().to_string(),
            source,
            width: 288,
            generation: 1,
        };
        assert!(worker.request(key.clone(), false));
        assert!(!worker.request(key, true));
    }

    #[test]
    fn priority_request_is_placed_ahead_of_visible_requests() {
        let shared = Arc::new((Mutex::new(QueueState::default()), Condvar::new()));
        let receiver = mpsc::sync_channel(RESULT_QUEUE_CAPACITY).1;
        let worker = MediaWorker {
            shared,
            receiver: Some(receiver),
            join: None,
            available: true,
        };
        let source = SourceIdentity {
            path: PathBuf::new(),
            length: 0,
            modified_nanos: 0,
        };
        let low = MediaKey {
            id: "a".into(),
            source: source.clone(),
            width: 288,
            generation: 1,
        };
        let high = MediaKey {
            id: "b".into(),
            source,
            width: 288,
            generation: 1,
        };
        assert!(worker.request(low.clone(), false));
        assert!(worker.request(high.clone(), true));
        assert_eq!(
            worker
                .shared
                .0
                .lock()
                .unwrap()
                .jobs
                .front()
                .map(|job| &job.key),
            Some(&high)
        );
        assert_eq!(
            worker
                .shared
                .0
                .lock()
                .unwrap()
                .jobs
                .back()
                .map(|job| &job.key),
            Some(&low)
        );
    }

    #[test]
    fn queue_capacity_and_generation_flush_are_bounded() {
        let shared = Arc::new((Mutex::new(QueueState::default()), Condvar::new()));
        let receiver = mpsc::sync_channel(RESULT_QUEUE_CAPACITY).1;
        let worker = MediaWorker {
            shared,
            receiver: Some(receiver),
            join: None,
            available: true,
        };
        let source = SourceIdentity {
            path: PathBuf::new(),
            length: 0,
            modified_nanos: 0,
        };
        let make_key = |index: usize, generation| MediaKey {
            id: uuid::Uuid::from_u128(index as u128 + 1).to_string(),
            source: source.clone(),
            width: 288,
            generation,
        };
        for index in 0..MEDIA_QUEUE_CAPACITY {
            assert!(worker.request(make_key(index, 1), false));
        }
        assert_eq!(
            worker.shared.0.lock().unwrap().jobs.len(),
            MEDIA_QUEUE_CAPACITY
        );
        assert!(!worker.request(make_key(100, 1), false));
        assert!(worker.request(make_key(100, 1), true));
        assert_eq!(
            worker.shared.0.lock().unwrap().jobs.len(),
            MEDIA_QUEUE_CAPACITY
        );
        assert!(worker.request(make_key(101, 2), false));
        let state = worker.shared.0.lock().unwrap();
        assert_eq!(state.jobs.len(), 1);
        assert_eq!(state.outstanding.len(), 1);
        drop(state);
        assert!(!worker.request(make_key(102, 1), true));
    }

    #[test]
    fn dropping_with_full_result_channel_unblocks_worker_shutdown() {
        let (sender, receiver) = mpsc::sync_channel(RESULT_QUEUE_CAPACITY);
        let key = MediaKey {
            id: uuid::Uuid::new_v4().to_string(),
            source: SourceIdentity {
                path: PathBuf::new(),
                length: 0,
                modified_nanos: 0,
            },
            width: 288,
            generation: 0,
        };
        for _ in 0..RESULT_QUEUE_CAPACITY {
            sender
                .send(PreparedMedia {
                    key: key.clone(),
                    image: None,
                })
                .unwrap();
        }
        let (started_tx, started_rx) = mpsc::channel();
        let join = thread::spawn(move || {
            started_tx.send(()).unwrap();
            let _ = sender.send(PreparedMedia { key, image: None });
        });
        started_rx.recv().unwrap();
        let worker = MediaWorker {
            shared: Arc::new((Mutex::new(QueueState::default()), Condvar::new())),
            receiver: Some(receiver),
            join: Some(join),
            available: true,
        };
        drop(worker);
    }
}
