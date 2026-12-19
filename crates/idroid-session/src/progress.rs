// SPDX-License-Identifier: GPL-3.0-or-later

//! Progress the UI shows for long jobs (downloads, firmware preparation, boot), shared between
//! the worker thread and the UI.

use std::sync::{Arc, Mutex};

#[derive(Clone, Debug, Default, PartialEq)]
pub enum Phase {
    #[default]
    Idle,
    Running,
    Done,
    Failed(String),
}

#[derive(Clone, Debug, Default)]
pub struct Status {
    pub phase: Phase,
    pub step: String,
    pub done: u64,
    pub total: u64,
    pub log: Vec<String>,
}

impl Status {
    pub fn fraction(&self) -> f32 {
        if self.total == 0 {
            0.0
        } else {
            (self.done as f64 / self.total as f64).clamp(0.0, 1.0) as f32
        }
    }
}

#[derive(Clone, Default)]
pub struct Shared(pub Arc<Mutex<Status>>);

impl Shared {
    pub fn get(&self) -> Status {
        self.0.lock().unwrap().clone()
    }
    pub fn update(&self, f: impl FnOnce(&mut Status)) {
        f(&mut self.0.lock().unwrap())
    }
    pub fn line(&self, line: impl Into<String>) {
        let line = line.into();
        log::info!("{line}");
        let mut s = self.0.lock().unwrap();
        s.log.push(line);
        if s.log.len() > 200 {
            s.log.remove(0);
        }
    }
    pub fn fail(&self, msg: impl Into<String>) {
        let msg = msg.into();
        self.line(format!("error: {msg}"));
        self.update(|s| s.phase = Phase::Failed(msg));
    }
}
