use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

#[derive(Clone, Debug)]
pub struct RemoteFile {
    pub name: String,
    pub href: String,
    pub size: Option<u64>,
    pub mtime: Option<u64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StepState {
    Pending,
    Running,
    Done,
    Fail,
}

#[derive(Debug)]
pub enum Command {
    StartCheck,
    Start,
    Pause,
    Resume,
    Cancel,
    Run,
    CloseAppContinue,
    #[allow(dead_code)]
    Exit,
    ReloadConfig(Config),
}

use crate::config::Config;

#[derive(Debug)]
#[allow(dead_code)]
pub enum Event {
    CheckStep { step: u8, state: StepState, value: Option<String> },
    CheckDone { plan: Vec<RemoteFile>, total_bytes: u64, skipped: u32, elapsed: f64 },
    NoUpdate { elapsed: f64 },
    CheckFailed { step: u8, msg: String, detail: String },
    CheckCancelled,
    NeedCloseApp { name: String },
    FileStarted { index: usize, name: String, size: u64 },
    FileProgress { index: usize, done: u64, size: u64 },
    FileDone { index: usize, name: String },
    FileFailed { index: usize, name: String, error: String },
    Progress { done_total: u64, total: u64, done_files: usize, total_files: usize },
    Speed { bps: f64, eta: Option<f64> },
    Paused,
    Resumed,
    Cancelled,
    Complete { downloaded: usize, bytes: u64, failed: Vec<String> },
    Log(String),
    Launching,
    Launched,
    LaunchFailed { error: String },
}

#[derive(Clone)]
pub struct Control {
    pub pause: Arc<AtomicBool>,
    pub cancel: Arc<AtomicBool>,
}

impl Control {
    pub fn new() -> Self {
        Self { pause: Arc::new(AtomicBool::new(false)), cancel: Arc::new(AtomicBool::new(false)) }
    }
    pub fn reset(&self) {
        self.pause.store(false, Ordering::SeqCst);
        self.cancel.store(false, Ordering::SeqCst);
    }
}
