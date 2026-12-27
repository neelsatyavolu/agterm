//! Settings' view of the worker (`worker.rs`), whose slow steps (starting and stopping a process,
//! the registry) run off the UI thread.

use crate::worker;
use std::sync::{Arc, Mutex};

#[derive(Clone, Debug, Default, PartialEq)]
pub struct TasksState {
    pub busy: bool,
    pub running: bool,
    /// The separate agterm-worker.exe is installed here.
    pub separate: bool,
    pub code: Option<String>,
    pub error: Option<String>,
}

pub struct Tasks {
    state: Arc<Mutex<TasksState>>,
    repaint: Arc<dyn Fn() + Send + Sync>,
}

impl Tasks {
    pub fn start(on: bool, repaint: Arc<dyn Fn() + Send + Sync>) -> Tasks {
        let tasks = Tasks { state: Arc::default(), repaint };
        tasks.background(on, move || if on { worker::keep_current() } else { Ok(()) });
        tasks
    }

    pub fn state(&self) -> TasksState {
        self.state.lock().unwrap().clone()
    }

    pub fn turn(&self, on: bool) {
        self.background(on, move || {
            if on {
                return worker::enable();
            }
            worker::disable();
            Ok(())
        });
    }

    pub fn new_code(&self) {
        self.background(true, worker::new_code);
    }

    /// Runs `work`, then reads how things stand; the code is only shown (and made) when it's on.
    fn background(&self, on: bool, work: impl FnOnce() -> Result<(), String> + Send + 'static) {
        self.state.lock().unwrap().busy = true;
        let (state, repaint) = (self.state.clone(), self.repaint.clone());
        std::thread::spawn(move || {
            let result = work();
            let (code, code_error) = match on.then(worker::pairing_code).transpose() {
                Ok(code) => (code, None),
                Err(e) => (None, Some(e)),
            };
            *state.lock().unwrap() = TasksState {
                busy: false,
                running: worker::is_running(),
                separate: worker::has_separate_program(),
                code,
                error: result.err().or(code_error),
            };
            repaint();
        });
    }
}
