use std::{
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Condvar, Mutex,
    },
    time::{Duration, Instant},
};

#[derive(Default)]
struct State {
    since: Option<Instant>,
    paused: Duration,
    saving: bool,
}

/// One gate shared by the directory reader, the SQLite writer and the UI.
/// Running is the fast path (two atomic loads). Waiting consumes no CPU.
#[derive(Clone)]
pub struct Control {
    pub(super) gentle: bool,
    pub(super) exclusions: Arc<Vec<String>>,
    gate: Arc<Gate>,
}

#[derive(Default)]
struct Gate {
    cancelled: AtomicBool,
    paused: AtomicBool,
    state: Mutex<State>,
    wake: Condvar,
}

impl Control {
    pub fn new(gentle: bool) -> Self {
        Self {
            gentle,
            exclusions: Arc::default(),
            gate: Arc::default(),
        }
    }

    pub fn configure(mut self, paths: Vec<String>, adaptive: bool, root: &std::path::Path) -> Self {
        self.exclusions = Arc::new(paths);
        #[cfg(windows)]
        if adaptive {
            self.gentle = root
                .canonicalize()
                .ok()
                .and_then(|path| crate::platform::usn::seek_penalty(&path))
                .unwrap_or(false);
        }
        #[cfg(not(windows))]
        let _ = (adaptive, root);
        self
    }

    pub(super) fn cancelled(&self) -> &AtomicBool {
        &self.gate.cancelled
    }

    pub fn pause(&self, paused: bool) -> bool {
        let mut state = self.gate.state.lock().unwrap();
        if state.saving || self.gate.cancelled.load(Ordering::Acquire) {
            return false;
        }
        if paused {
            state.since.get_or_insert_with(Instant::now);
        } else if let Some(start) = state.since.take() {
            state.paused += start.elapsed();
        }
        self.gate.paused.store(paused, Ordering::Release);
        if !paused {
            self.gate.wake.notify_all();
        }
        true
    }

    pub fn cancel(&self) {
        let _lock = self.gate.state.lock().unwrap();
        self.gate.cancelled.store(true, Ordering::Release);
        self.gate.wake.notify_all();
    }

    #[inline]
    pub(super) fn ready(&self) -> bool {
        if self.gate.paused.load(Ordering::Acquire) {
            let state = self.gate.state.lock().unwrap();
            drop(
                self.gate
                    .wake
                    .wait_while(state, |s| {
                        s.since.is_some() && !self.gate.cancelled.load(Ordering::Acquire)
                    })
                    .unwrap(),
            );
        }
        !self.gate.cancelled.load(Ordering::Acquire)
    }

    // Atomically close the pause window before the final database commit.
    pub(super) fn saving(&self) -> bool {
        let state = self.gate.state.lock().unwrap();
        let mut state = self
            .gate
            .wake
            .wait_while(state, |s| {
                s.since.is_some() && !self.gate.cancelled.load(Ordering::Acquire)
            })
            .unwrap();
        state.saving = true;
        !self.gate.cancelled.load(Ordering::Acquire)
    }

    pub(super) fn paused_time(&self) -> Duration {
        let state = self.gate.state.lock().unwrap();
        state.paused + state.since.map_or(Duration::ZERO, |start| start.elapsed())
    }

    pub(super) fn elapsed_ms(&self, start: Instant) -> u64 {
        start
            .elapsed()
            .saturating_sub(self.paused_time())
            .as_millis() as u64
    }
}
