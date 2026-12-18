use crate::events::StepState;
use std::time::Instant;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Stage {
    CheckRunning,
    CheckDone,
    NoUpdate,
    CheckFailed,
    CheckCancelled,
    Ready,
    Connecting,
    Downloading,
    Paused,
    Cancelled,
    Done,
    Launching,
    Launched,
    LaunchFailed,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum FileState {
    Wait,
    Down,
    Hold,
    Done,
    Fail,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum HeadState {
    Running,
    Done,
    Error,
    Idle,
}

#[derive(Clone, Debug)]
pub struct StepInfo {
    pub state: StepState,
    pub value: String,
}

impl Default for StepInfo {
    fn default() -> Self {
        Self { state: StepState::Pending, value: String::new() }
    }
}

#[derive(Clone, Debug)]
pub struct FileEntry {
    pub name: String,
    pub size: u64,
    pub done: u64,
    pub state: FileState,
    pub done_at: Option<Instant>,
}

pub struct AppState {
    pub stage: Stage,
    pub steps: [StepInfo; 4],
    pub head_state: HeadState,
    pub check_title: String,
    pub check_sub: String,
    pub check_pct: f32,
    pub check_indet: bool,
    pub check_done: bool,
    pub check_error: bool,
    pub current_step: u8,
    pub total: u64,
    pub done_bytes: u64,
    pub files_done: usize,
    pub speed: f64,
    pub eta: Option<f64>,
    pub current_file: Option<String>,
    pub files: Vec<FileEntry>,
    pub logs: Vec<(String, String)>,
    pub log_open: bool,
    pub check_plan_total: u64,
    pub check_done_at: Option<Instant>,
    pub check_sub_updated: bool,
    pub check_elapsed: f64,
    pub no_update_at: Option<Instant>,
    pub no_update_run_sent: bool,
    pub no_update_close_at: Option<Instant>,
    pub auto_launch_at: Option<Instant>,
    pub auto_close_at: Option<Instant>,
    pub launched: bool,
    pub need_close: Option<String>,
    pub ask_cancel: bool,
    pub list_scroll: f32,
    pub list_scroll_show_until: Option<Instant>,
    pub list_scroll_drag: Option<(f32, f32)>,
    pub log_scroll: f32,
    pub failed: Vec<String>,
    pub close_at: Option<Instant>,
    pub check_started: Instant,
    pub main_opened: bool,
    #[allow(dead_code)]
    pub show_launch_btn_pulse: bool,
    pub no_update_can_run: bool,
}

impl AppState {
    pub fn new() -> Self {
        Self {
            stage: Stage::CheckRunning,
            steps: [StepInfo::default(), StepInfo::default(), StepInfo::default(), StepInfo::default()],
            head_state: HeadState::Running,
            check_title: "正在检查更新".into(),
            check_sub: "正在连接更新服务器…".into(),
            check_pct: 0.0,
            check_indet: true,
            check_done: false,
            check_error: false,
            current_step: 1,
            total: 0,
            done_bytes: 0,
            files_done: 0,
            speed: 0.0,
            eta: None,
            current_file: None,
            files: Vec::new(),
            logs: Vec::new(),
            log_open: false,
            check_plan_total: 0,
            check_done_at: None,
            check_sub_updated: false,
            check_elapsed: 0.0,
            no_update_at: None,
            no_update_run_sent: false,
            no_update_close_at: None,
            auto_launch_at: None,
            auto_close_at: None,
            launched: false,
            need_close: None,
            ask_cancel: false,
            list_scroll: 0.0,
            list_scroll_show_until: None,
            list_scroll_drag: None,
            log_scroll: 0.0,
            failed: Vec::new(),
            close_at: None,
            check_started: Instant::now(),
            main_opened: false,
            show_launch_btn_pulse: false,
            no_update_can_run: false,
        }
    }

    pub fn reset_check(&mut self) {
        self.stage = Stage::CheckRunning;
        for s in self.steps.iter_mut() {
            *s = StepInfo::default();
        }
        self.head_state = HeadState::Running;
        self.check_title = "正在检查更新".into();
        self.check_sub = "正在连接更新服务器…".into();
        self.check_pct = 0.0;
        self.check_indet = true;
        self.check_done = false;
        self.check_error = false;
        self.current_step = 1;
        self.check_done_at = None;
        self.check_sub_updated = false;
        self.no_update_at = None;
        self.no_update_run_sent = false;
        self.no_update_close_at = None;
        self.close_at = None;
        self.check_started = Instant::now();
    }

    pub fn add_log(&mut self, msg: impl Into<String>) {
        let t = crate::util::local_hms(crate::util::now_unix());
        self.logs.push((t, msg.into()));
        if self.logs.len() > 200 {
            let drop = self.logs.len() - 200;
            self.logs.drain(0..drop);
        }
        self.log_scroll = f32::MAX;
    }

    pub fn progress_ratio(&self) -> f32 {
        if self.total == 0 {
            return 0.0;
        }
        (self.done_bytes as f64 / self.total as f64).clamp(0.0, 1.0) as f32
    }
}
