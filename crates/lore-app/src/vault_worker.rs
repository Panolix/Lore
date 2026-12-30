//! One FIFO background writer for vault operations that must not block egui.
//!
//! This deliberately mirrors `CatalogWorker`: the UI submits a task, receives
//! id-scoped progress/finished events, and drops stale events after a reset.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};

use lore_core::{Store, Vault};

pub(crate) struct VaultOutcome {
    pub changed: usize,
    pub failed: usize,
    pub message: String,
    pub reload: bool,
    pub review_dirty: bool,
    pub catalog_dirty: bool,
    pub search_dirty: bool,
}

#[derive(Clone)]
pub(crate) struct TaskControl {
    generation_value: u64,
    generation: Arc<AtomicU64>,
}

impl TaskControl {
    pub fn is_current(&self) -> bool {
        self.generation.load(Ordering::Relaxed) == self.generation_value
    }
}

pub(crate) struct TaskContext<'a> {
    id: u64,
    generation: u64,
    generation_now: Arc<AtomicU64>,
    events: &'a Sender<VaultEvent>,
    ctx: &'a egui::Context,
}

impl TaskContext<'_> {
    pub fn control(&self) -> TaskControl {
        TaskControl {
            generation_value: self.generation,
            generation: Arc::clone(&self.generation_now),
        }
    }

    pub fn is_current(&self) -> bool {
        self.generation_now.load(Ordering::Relaxed) == self.generation
    }

    pub fn progress(&mut self, progress: Option<f32>, message: impl Into<String>) {
        let _ = self.events.send(VaultEvent::Progress {
            id: self.id,
            progress,
            message: message.into(),
        });
        self.ctx.request_repaint();
    }
}

pub(crate) type VaultTask =
    Box<dyn FnOnce(&Vault, &Store, &mut TaskContext<'_>) -> Result<VaultOutcome, String> + Send>;

struct VaultRequest {
    id: u64,
    generation: u64,
    vault: Vault,
    db: PathBuf,
    task: VaultTask,
}

pub(crate) enum VaultEvent {
    Progress {
        id: u64,
        progress: Option<f32>,
        message: String,
    },
    Finished {
        id: u64,
        result: Result<VaultOutcome, String>,
    },
}

pub(crate) struct VaultWorker {
    requests: Sender<VaultRequest>,
    events: Receiver<VaultEvent>,
    generation: Arc<AtomicU64>,
    next_id: u64,
}

impl VaultWorker {
    pub fn new(ctx: egui::Context) -> Self {
        let (requests, request_rx) = mpsc::channel();
        let (event_tx, events) = mpsc::channel();
        let generation = Arc::new(AtomicU64::new(0));
        let worker_generation = Arc::clone(&generation);
        std::thread::spawn(move || run(request_rx, event_tx, worker_generation, ctx));
        Self {
            requests,
            events,
            generation,
            next_id: 1,
        }
    }

    pub fn submit(&mut self, vault: Vault, db: PathBuf, task: VaultTask) -> Result<u64, String> {
        let id = self.next_id;
        self.next_id += 1;
        let generation = self.generation.load(Ordering::Relaxed);
        self.requests
            .send(VaultRequest {
                id,
                generation,
                vault,
                db,
                task,
            })
            .map_err(|_| "Vault worker stopped. Restart Lore.".to_string())?;
        Ok(id)
    }

    pub fn poll(&self) -> Vec<VaultEvent> {
        self.events.try_iter().collect()
    }

    /// Invalidate queued and running work. The worker checks between books,
    /// review items and commits; it is never joined on drop.
    pub fn reset(&self) {
        self.generation.fetch_add(1, Ordering::Relaxed);
    }
}

impl Drop for VaultWorker {
    fn drop(&mut self) {
        self.reset();
    }
}

fn run(
    requests: Receiver<VaultRequest>,
    events: Sender<VaultEvent>,
    generation: Arc<AtomicU64>,
    ctx: egui::Context,
) {
    while let Ok(request) = requests.recv() {
        if generation.load(Ordering::Relaxed) != request.generation {
            continue;
        }
        let store = match Store::open(&request.db) {
            Ok(store) => store,
            Err(error) => {
                let _ = events.send(VaultEvent::Finished {
                    id: request.id,
                    result: Err(format!("Could not open the vault cache: {error}")),
                });
                ctx.request_repaint();
                continue;
            }
        };
        let mut task_ctx = TaskContext {
            id: request.id,
            generation: request.generation,
            generation_now: Arc::clone(&generation),
            events: &events,
            ctx: &ctx,
        };
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            (request.task)(&request.vault, &store, &mut task_ctx)
        }))
        .unwrap_or_else(|_| Err("The vault write worker panicked".to_string()));
        if generation.load(Ordering::Relaxed) == request.generation {
            let _ = events.send(VaultEvent::Finished {
                id: request.id,
                result,
            });
            ctx.request_repaint();
        }
    }
}

#[derive(Default)]
pub(crate) struct VaultState {
    pub pending: Option<u64>,
    pub pending_since: Option<std::time::Instant>,
    pub progress: Option<f32>,
    pub message: String,
}

impl VaultState {
    pub fn begin(&mut self, id: u64, message: impl Into<String>) {
        self.pending = Some(id);
        self.pending_since = Some(std::time::Instant::now());
        self.progress = None;
        self.message = message.into();
    }

    pub fn is_slow(&self) -> bool {
        self.pending.is_some() && crate::app::is_slow(self.pending_since)
    }

    pub fn update(&mut self, id: u64, progress: Option<f32>, message: String) -> bool {
        if self.pending != Some(id) {
            return false;
        }
        self.progress = progress;
        self.message = message;
        true
    }

    pub fn finish(&mut self, id: u64) -> bool {
        if self.pending != Some(id) {
            return false;
        }
        self.pending = None;
        self.pending_since = None;
        self.progress = None;
        self.message.clear();
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stale_events_cannot_clear_a_new_pending_operation() {
        let mut state = VaultState::default();
        state.begin(9, "new");
        assert!(!state.update(8, Some(0.5), "old".into()));
        assert!(!state.finish(8));
        assert_eq!(state.pending, Some(9));
        assert!(state.finish(9));
        assert_eq!(state.pending, None);
    }

    #[test]
    fn worker_runs_a_task_and_reports_finished() {
        let dir = tempfile::tempdir().unwrap();
        let vault = Vault::open(dir.path().join("vault")).unwrap();
        let mut worker = VaultWorker::new(egui::Context::default());
        let id = worker
            .submit(
                vault.clone(),
                vault.db_path().to_path_buf(),
                Box::new(|_, _, _| {
                    Ok(VaultOutcome {
                        changed: 1,
                        failed: 0,
                        message: "done".into(),
                        reload: false,
                        review_dirty: false,
                        catalog_dirty: false,
                        search_dirty: false,
                    })
                }),
            )
            .unwrap();

        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
        loop {
            for event in worker.poll() {
                if let VaultEvent::Finished {
                    id: finished,
                    result,
                } = event
                {
                    assert_eq!(finished, id);
                    assert_eq!(result.unwrap().changed, 1);
                    return;
                }
            }
            assert!(
                std::time::Instant::now() < deadline,
                "worker did not finish"
            );
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
    }

    #[test]
    fn task_control_rejects_a_reset_generation() {
        let generation = Arc::new(AtomicU64::new(4));
        let control = TaskControl {
            generation_value: 4,
            generation: Arc::clone(&generation),
        };
        assert!(control.is_current());
        generation.fetch_add(1, Ordering::Relaxed);
        assert!(!control.is_current());
    }
}
