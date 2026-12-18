use crate::config::{self, Config};
use crate::events::{Command, Event, StepState};
use crate::state::{AppState, FileEntry, FileState, HeadState, Stage};
use crate::ui::check_view::{self, CheckAction};
use crate::ui::config_view::{self, ConfigAction, ConfigUi};
use crate::ui::fonts;
use crate::ui::icons::Icons;
use crate::ui::main_view::{self, MainAction};
use crate::ui::palette::{Palette, ThemePref};
use crate::ui::widgets::{self, TitleAction};
use crate::util;
use crate::worker::WorkerHandle;
use eframe::egui::{self, Pos2, Rect, Vec2};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use std::path::PathBuf;
use std::time::{Duration, Instant};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Transition {
    Handoff,
    OpenConfig,
    SwitchTo(Mode),
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Mode {
    Check,
    Main,
    Config,
}

fn ui_store_path() -> PathBuf {
    crate::platform::local_app_data_dir().join("ui.json")
}

fn save_theme_pref(p: ThemePref) {
    let path = ui_store_path();
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let _ = std::fs::write(path, serde_json::json!({"theme": p.as_str()}).to_string());
}

pub fn size_for(mode: Mode) -> Vec2 {
    match mode {
        Mode::Check => Vec2::new(480.0, 312.0),
        // 高度 660（较原 700 减少 40px），避免低分辨率屏幕显示不全
        Mode::Main => Vec2::new(540.0, 660.0),
        Mode::Config => Vec2::new(560.0, 720.0),
    }
}

pub struct App {
    mode: Mode,
    return_mode: Option<Mode>,
    cfg: Config,
    state: AppState,
    worker: WorkerHandle,
    icons: Icons,
    pal: Palette,
    theme_pref: ThemePref,
    show_theme_menu: bool,
    theme_btn_rect: Rect,
    config_ui: ConfigUi,
    hwnd: isize,
    window_setup_done: bool,
    pending_center: u32,
    pending_transition: Option<Transition>,
    #[cfg(feature = "review")]
    driver_actions: Vec<(u64, String)>,
    #[cfg(feature = "review")]
    driver_idx: usize,
    #[cfg(feature = "review")]
    driver_start: Option<Instant>,
    #[cfg(feature = "review")]
    shot_dir: String,
    #[cfg(feature = "review")]
    driver_pending_shot: Option<PathBuf>,
}

impl App {
    pub fn new(cc: &eframe::CreationContext<'_>, cfg: Config, worker: WorkerHandle, mode: Mode, config_only: bool, pre_centered: bool) -> Self {
        fonts::setup(&cc.egui_ctx);
        // 主题以 exe 内嵌配置中的默认主题为准（light / dark / system）
        let theme_pref = ThemePref::from_str(cfg.theme.trim());
        let pal = Palette::resolve(theme_pref);
        apply_egui_theme(&cc.egui_ctx, theme_pref);
        let icons = Icons::load(&cc.egui_ctx);
        let state = AppState::new();
        let config_ui = ConfigUi::new(cfg.clone());
        let _ = config_only;
        Self {
            mode,
            return_mode: None,
            cfg,
            state,
            worker,
            icons,
            pal,
            theme_pref,
            show_theme_menu: false,
            theme_btn_rect: Rect::NOTHING,
            config_ui,
            hwnd: 0,
            window_setup_done: false,
            pending_center: if pre_centered { 0 } else { 2 },
            pending_transition: None,
            #[cfg(feature = "review")]
            driver_actions: parse_driver_env(),
            #[cfg(feature = "review")]
            driver_idx: 0,
            #[cfg(feature = "review")]
            driver_start: None,
            #[cfg(feature = "review")]
            shot_dir: std::env::var("W11UPGRADE_SHOT_DIR").unwrap_or_else(|_| ".".into()),
            #[cfg(feature = "review")]
            driver_pending_shot: None,
        }
    }

    #[cfg(feature = "review")]
    fn driver_tick(&mut self, ctx: &egui::Context) {
        let start = *self.driver_start.get_or_insert_with(Instant::now);
        let el = start.elapsed().as_millis() as u64;
        let mut next_due: Option<u64> = None;
        while self.driver_idx < self.driver_actions.len() {
            let (due, cmd) = self.driver_actions[self.driver_idx].clone();
            if due > el {
                next_due = Some(due);
                break;
            }
            self.driver_idx += 1;
            self.run_driver_cmd(ctx, &cmd);
        }
        if self.driver_idx < self.driver_actions.len() {
            if next_due.is_none() {
                next_due = self.driver_actions.get(self.driver_idx).map(|x| x.0);
            }
            if let Some(d) = next_due {
                let wait = d.saturating_sub(el).min(100);
                ctx.request_repaint_after(Duration::from_millis(wait.max(10)));
            }
        }
    }

    /// egui 0.27：截图通过 ViewportCommand::Screenshot 请求，结果作为 Event::Screenshot 返回。
    #[cfg(feature = "review")]
    fn poll_pending_shot(&mut self, ctx: &egui::Context) {
        if self.driver_pending_shot.is_none() {
            return;
        }
        ctx.request_repaint();
        let mut got: Option<std::sync::Arc<egui::ColorImage>> = None;
        ctx.input(|i| {
            for ev in &i.events {
                if let egui::Event::Screenshot { image, .. } = ev {
                    got = Some(image.clone());
                }
            }
        });
        if let Some(img) = got {
            if let Some(path) = self.driver_pending_shot.take() {
                let w = img.size[0] as u32;
                let h = img.size[1] as u32;
                let mut raw = Vec::with_capacity((w * h * 4) as usize);
                for p in &img.pixels {
                    let [r, g, b, a] = p.to_srgba_unmultiplied();
                    raw.extend_from_slice(&[r, g, b, a]);
                }
                let _ = image::save_buffer(&path, &raw, w, h, image::ExtendedColorType::Rgba8);
            }
        }
    }

    #[cfg(feature = "review")]
    fn run_driver_cmd(&mut self, ctx: &egui::Context, cmd: &str) {
        if let Some(name) = cmd.strip_prefix("shot:") {
            let path = PathBuf::from(&self.shot_dir).join(format!("{name}.png"));
            let _ = std::fs::create_dir_all(&self.shot_dir);
            self.driver_pending_shot = Some(path);
            ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot);
            ctx.request_repaint();
            return;
        }
        match cmd {
            "start" => self.handle_main_action(ctx, MainAction::Start),
            "pause" => self.handle_main_action(ctx, MainAction::Pause),
            "resume" => self.handle_main_action(ctx, MainAction::Resume),
            "run" => self.handle_main_action(ctx, MainAction::Run),
            "cancelreq" => self.handle_main_action(ctx, MainAction::CancelRequest),
            "confirmcancel" => self.handle_main_action(ctx, MainAction::ConfirmCancel),
            "keepdialog" => self.handle_main_action(ctx, MainAction::KeepDialog),
            "needclosecontinue" => self.handle_main_action(ctx, MainAction::NeedCloseContinue),
            "needclosecancel" => self.handle_main_action(ctx, MainAction::NeedCloseCancel),
            "logtoggle" => self.handle_main_action(ctx, MainAction::ToggleLog),
            "openconfig" => self.open_config(ctx),
            "cancelconfig" => self.cancel_config(ctx),
            "cfg_reset_dialog" => self.config_ui.dialog = Some(config_view::DialogKind::Reset),
            "cfg_cancel_dialog" => self.config_ui.dialog = Some(config_view::DialogKind::CancelUnsaved),
            "cfg_close_dialog" => self.config_ui.dialog = None,
            "cfg_dlg_cancel" => self.config_ui.dialog = None,
            "cfg_save" => {
                let cfg = self.config_ui.current_cfg();
                match config::validate(&cfg) {
                    Ok(()) => self.handle_config_action(ctx, ConfigAction::Save(cfg)),
                    Err((k, msg)) => {
                        let visible = matches!(
                            k,
                            "host" | "port" | "bucket" | "accessKey" | "secretKey" | "region" | "prefix" | "caFile" | "pathStyle" | "theme" | "user" | "dir" | "exe" | "path" | "proto"
                        );
                        if visible {
                            self.config_ui.error = Some((k.to_string(), msg));
                            self.config_ui.focus_key = Some(k.to_string());
                        } else {
                            self.config_ui.toast(msg, false);
                        }
                    }
                }
            }
            "cfg_reset_apply" => {
                let old_saved = self.config_ui.saved_json.clone();
                let d = Config::default();
                self.config_ui.reload(d);
                self.config_ui.saved_json = old_saved;
                self.config_ui.toast("已填入默认值，保存后生效", true);
            }
            "theme_open" => self.show_theme_menu = true,
            "theme_close" => self.show_theme_menu = false,
            "theme_light" => self.preview_theme(ctx, ThemePref::Light),
            "theme_dark" => self.preview_theme(ctx, ThemePref::Dark),
            "theme_system" => self.preview_theme(ctx, ThemePref::System),
            "minimize" => crate::platform::minimize_window(self.hwnd),
            "quit" => self.close_app(ctx),
            other => {
                if let Some(kv) = other.strip_prefix("cfg_set:") {
                    if let Some((k, v)) = kv.split_once('=') {
                        set_form_field(&mut self.config_ui, k, v);
                    }
                } else if let Some(sv) = other.strip_prefix("cfg_scroll:") {
                    if let Ok(v) = sv.parse::<f32>() {
                        self.config_ui.scroll = v;
                    }
                }
            }
        }
        ctx.request_repaint();
    }

    fn cmd(&self, c: Command) {
        let _ = self.worker.cmd_tx.send(c);
    }

    fn resize_centered(&mut self, ctx: &egui::Context) {
        let sz = size_for(self.mode);
        self.show_theme_menu = false;
        if self.hwnd != 0 {
            // 先隐藏重绘的旧内容？直接原子移动+缩放，随后立即重绘新界面，避免“先缩放再移动”带来的跳动
            let ppp = ctx.pixels_per_point();
            crate::platform::resize_and_center(self.hwnd, sz.x, sz.y, ppp);
        } else {
            ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(sz));
            self.pending_center = 2;
        }
        ctx.request_repaint();
    }

    fn open_config(&mut self, _ctx: &egui::Context) {
        if self.mode == Mode::Config || matches!(self.pending_transition, Some(Transition::OpenConfig)) {
            return;
        }
        self.pending_transition = Some(Transition::OpenConfig);
    }

    fn cancel_config(&mut self, ctx: &egui::Context) {
        if let Some(rm) = self.return_mode.take() {
            self.pending_transition = Some(Transition::SwitchTo(rm));
            ctx.request_repaint();
        } else {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
    }

    fn apply_transition(&mut self, ctx: &egui::Context) {
        let Some(t) = self.pending_transition.take() else { return };
        match t {
            Transition::Handoff => {
                if self.state.stage != Stage::CheckDone || self.mode != Mode::Check {
                    return;
                }
                self.enter_main(ctx);
            }
            Transition::OpenConfig => {
                if self.mode == Mode::Config {
                    return;
                }
                self.return_mode = Some(self.mode);
                self.config_ui.reload(self.cfg.clone());
                self.mode = Mode::Config;
                self.resize_centered(ctx);
            }
            Transition::SwitchTo(m) => {
                self.mode = m;
                self.resize_centered(ctx);
            }
        }
    }

    fn close_app(&mut self, ctx: &egui::Context) {
        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
    }

    /// 仅切换当前运行界面的主题（复核驱动/临时预览，不改配置）。
    fn preview_theme(&mut self, ctx: &egui::Context, tp: ThemePref) {
        self.theme_pref = tp;
        self.pal = Palette::resolve(tp);
        apply_egui_theme(ctx, tp);
        self.show_theme_menu = false;
        ctx.request_repaint();
    }

    /// 标题栏主题菜单：切换并写回 exe 内嵌配置的默认主题，保证下次启动按配置显示。
    fn set_theme(&mut self, ctx: &egui::Context, tp: ThemePref) {
        self.preview_theme(ctx, tp);
        save_theme_pref(tp);
        let mut new_cfg = self.cfg.clone();
        new_cfg.theme = tp.as_str().to_string();
        if config::save(&new_cfg).is_ok() {
            self.cfg = new_cfg;
            if self.mode == Mode::Config {
                self.config_ui.form.theme = tp.as_str().to_string();
                self.config_ui.saved_json = serde_json::to_string(&self.cfg).unwrap_or_default();
            }
        }
    }

    fn handle_title_action(&mut self, ctx: &egui::Context, act: TitleAction, _frame: &mut eframe::Frame) {
        match act {
            TitleAction::None => {}
            TitleAction::Settings => self.open_config(ctx),
            TitleAction::Theme => self.show_theme_menu = !self.show_theme_menu,
            TitleAction::Minimize => {
                crate::platform::minimize_window(self.hwnd);
            }
            TitleAction::Close => match self.mode {
                Mode::Check => {
                    if self.state.stage == Stage::CheckRunning {
                        self.do_check_cancel();
                    } else {
                        self.close_app(ctx);
                    }
                }
                Mode::Main => {
                    if matches!(self.state.stage, Stage::Connecting | Stage::Downloading | Stage::Paused) {
                        self.state.ask_cancel = true;
                    } else {
                        self.close_app(ctx);
                    }
                }
                Mode::Config => {
                    if self.config_ui.dialog.is_some() {
                        self.config_ui.dialog = None;
                    } else if self.config_ui.dirty() {
                        self.config_ui.dialog = Some(config_view::DialogKind::CancelUnsaved);
                    } else {
                        self.cancel_config(ctx);
                    }
                }
            },
        }
    }

    fn do_check_cancel(&mut self) {
        self.cmd(Command::Cancel);
        self.state.stage = Stage::CheckCancelled;
        self.state.head_state = HeadState::Idle;
        self.state.check_title = "已取消检查".into();
        self.state.check_sub = "本次未对本地文件做任何更改".into();
        self.state.check_pct = 0.0;
        self.state.check_indet = false;
        self.state.check_done = false;
        self.state.check_error = false;
        self.state.check_done_at = None;
        self.state.no_update_at = None;
        self.state.no_update_close_at = None;
        self.state.close_at = None;
    }

    fn do_handoff(&mut self, ctx: &egui::Context) {
        if self.state.stage != Stage::CheckDone || self.mode != Mode::Check {
            return;
        }
        if !matches!(self.pending_transition, Some(Transition::Handoff)) {
            self.pending_transition = Some(Transition::Handoff);
        }
        ctx.request_repaint();
    }

    fn enter_main(&mut self, ctx: &egui::Context) {
        if self.state.stage != Stage::CheckDone || self.mode != Mode::Check {
            return;
        }
        self.state.files_done = 0;
        self.state.done_bytes = 0;
        self.state.speed = 0.0;
        self.state.eta = None;
        self.state.current_file = None;
        self.state.failed.clear();
        self.state.logs.clear();
        self.state.list_scroll = 0.0;
        self.state.log_open = false;
        self.state.auto_launch_at = None;
        self.state.auto_close_at = None;
        self.state.launched = false;
        self.state.check_done_at = None;
        self.state.main_opened = true;
        for f in self.state.files.iter_mut() {
            f.state = FileState::Wait;
            f.done = 0;
            f.done_at = None;
        }
        if self.cfg.is_auto() {
            self.state.stage = Stage::Connecting;
            self.state.add_log("正在连接 Windows 更新服务器…");
            self.cmd(Command::Start);
        } else {
            self.state.stage = Stage::Ready;
            let total = self.state.total;
            self.state.add_log(format!("检测到 {} 个更新文件，共 {}，等待确认。", self.state.files.len(), util::fmt_mb(total)));
        }
        self.mode = Mode::Main;
        self.resize_centered(ctx);
    }

    fn pump_events(&mut self, ctx: &egui::Context) {
        let mut got = false;
        while let Ok(ev) = self.worker.evt_rx.try_recv() {
            got = true;
            self.handle_event(ctx, ev);
        }
        if got {
            ctx.request_repaint();
        }
    }

    fn handle_event(&mut self, ctx: &egui::Context, ev: Event) {
        let now = Instant::now();
        match ev {
            Event::CheckStep { step, state, value } => {
                let idx = (step as usize).saturating_sub(1);
                if idx < 4 {
                    if let Some(v) = value {
                        self.state.steps[idx].value = v;
                    }
                    self.state.steps[idx].state = state;
                }
                match state {
                    StepState::Running => {
                        self.state.current_step = step;
                        self.state.check_sub = match step {
                            1 => "正在连接更新服务器…".into(),
                            2 => "正在获取服务器文件清单…".into(),
                            3 => "正在比对本地文件…".into(),
                            _ => "正在生成更新文件列表…".into(),
                        };
                    }
                    StepState::Done => {
                        self.state.check_indet = false;
                        match step {
                            1 => self.state.check_pct = 28.0,
                            2 => self.state.check_pct = 52.0,
                            3 => self.state.check_pct = 78.0,
                            4 => {
                                self.state.check_pct = 100.0;
                                self.state.check_done = true;
                            }
                            _ => {}
                        }
                    }
                    StepState::Fail => {
                        self.state.check_indet = false;
                        self.state.check_error = true;
                        self.state.check_pct = 0.0;
                    }
                    StepState::Pending => {}
                }
            }
            Event::CheckDone { plan, total_bytes, skipped: _, elapsed } => {
                self.state.stage = Stage::CheckDone;
                self.state.head_state = HeadState::Done;
                self.state.check_title = format!("发现 {} 个更新文件", plan.len());
                self.state.check_sub = format!("共 {} · 检查用时 {:.1} 秒", util::fmt_mb(total_bytes), elapsed);
                self.state.check_elapsed = elapsed;
                self.state.total = total_bytes;
                self.state.check_plan_total = total_bytes;
                self.state.check_pct = 100.0;
                self.state.check_indet = false;
                self.state.check_done = true;
                self.state.files = plan
                    .iter()
                    .map(|f| FileEntry { name: f.name.clone(), size: f.size.unwrap_or(0), done: 0, state: FileState::Wait, done_at: None })
                    .collect();
                self.state.check_done_at = Some(now);
                self.state.check_sub_updated = false;
                self.state.add_log(format!("检查完成，准备打开更新窗口（{}）。", if self.cfg.is_auto() { "自动执行更新" } else { "手动确认更新" }));
            }
            Event::NoUpdate { elapsed } => {
                self.state.stage = Stage::NoUpdate;
                self.state.head_state = HeadState::Done;
                self.state.check_title = "当前已是最新版本".into();
                self.state.check_pct = 100.0;
                self.state.check_indet = false;
                self.state.check_done = true;
                self.state.check_sub = format!("检查完成 · 用时 {:.1} 秒", elapsed);
                self.state.steps[3].state = StepState::Done;
                self.state.steps[3].value = "无需更新".into();
                let can_run = self.cfg.no_update_run && !self.cfg.exe.trim().is_empty();
                self.state.no_update_can_run = can_run;
                self.state.no_update_at = Some(now);
                self.state.no_update_run_sent = false;
                if can_run {
                    self.state.check_sub = format!("检查完成 · 用时 {:.1} 秒 · 正在启动程序…", elapsed);
                    self.state.no_update_close_at = Some(now + Duration::from_millis(2100));
                    self.state.add_log(format!("无可用更新，准备启动 {}", self.cfg.exe));
                } else {
                    if self.cfg.no_update_run && self.cfg.exe.trim().is_empty() {
                        self.state.check_sub = format!("检查完成 · 用时 {:.1} 秒 · 未配置程序路径，未启动程序", elapsed);
                    }
                    self.state.no_update_close_at = Some(now + Duration::from_millis(1800));
                    self.state.add_log("无可用更新，等待窗口结束。");
                }
                self.state.check_done_at = None;
            }
            Event::CheckFailed { step, msg, detail } => {
                self.state.stage = Stage::CheckFailed;
                self.state.head_state = HeadState::Error;
                self.state.check_error = true;
                self.state.check_indet = false;
                self.state.check_pct = 0.0;
                self.state.check_done = false;
                let idx = (step as usize).saturating_sub(1);
                if idx < 4 {
                    self.state.steps[idx].state = StepState::Fail;
                    self.state.steps[idx].value = msg.clone();
                }
                let list_err = msg.contains("列表")
                    || msg.contains("更新目录")
                    || msg.contains("格式")
                    || msg.contains("认证失败")
                    || msg.contains("存储桶")
                    || msg.contains("对象")
                    || msg.contains("签名");
                let s3_err = msg.contains("存储桶")
                    || msg.contains("Access Key")
                    || msg.contains("签名")
                    || msg.contains("对象");
                self.state.check_title = if list_err { "无法获取更新文件列表".into() } else { "无法连接更新服务器".into() };
                self.state.check_sub = if msg.contains("暂不支持") {
                    msg.clone()
                } else if msg.contains("认证失败") && s3_err {
                    "请检查 Access Key、Secret Key 及存储桶读取权限".into()
                } else if msg.contains("认证失败") {
                    "请检查用户名或密码".into()
                } else if s3_err {
                    "请检查服务端点、存储桶、路径前缀与访问权限".into()
                } else if list_err {
                    "请确认地址正确且服务器已启用 WebDAV 或目录浏览".into()
                } else {
                    "请检查网络或代理设置，然后重试".into()
                };
                self.state.check_done_at = None;
                self.state.add_log(format!("检查失败：{} {}", msg, detail));
            }
            Event::CheckCancelled => {
                if self.mode == Mode::Check && matches!(self.state.stage, Stage::CheckRunning | Stage::CheckFailed | Stage::CheckDone) {
                    self.state.stage = Stage::CheckCancelled;
                    self.state.head_state = HeadState::Idle;
                    self.state.check_title = "已取消检查".into();
                    self.state.check_sub = "本次未对本地文件做任何更改".into();
                    self.state.check_pct = 0.0;
                    self.state.check_indet = false;
                    self.state.check_done = false;
                    self.state.check_error = false;
                }
            }
            Event::NeedCloseApp { name } => {
                self.state.need_close = Some(name);
            }
            Event::FileStarted { index, name, size } => {
                if index < self.state.files.len() {
                    let f = &mut self.state.files[index];
                    f.state = FileState::Down;
                    if size > 0 {
                        f.size = size;
                    }
                }
                if matches!(self.state.stage, Stage::Connecting | Stage::Ready) {
                    self.state.stage = Stage::Downloading;
                }
                self.state.current_file = Some(name.clone());
                self.state.add_log(format!("开始下载 {}", name));
            }
            Event::FileProgress { index, done, size } => {
                if index < self.state.files.len() {
                    let f = &mut self.state.files[index];
                    f.done = done;
                    if size > 0 {
                        f.size = size;
                    }
                }
            }
            Event::FileDone { index, name } => {
                if index < self.state.files.len() {
                    let f = &mut self.state.files[index];
                    f.state = FileState::Done;
                    f.done = f.size;
                    f.done_at = Some(now);
                }
                self.state.add_log(format!("✓ {} 下载完成", name));
            }
            Event::FileFailed { index, name, error } => {
                if index < self.state.files.len() {
                    self.state.files[index].state = FileState::Fail;
                }
                self.state.add_log(format!("✗ {} 下载失败：{}", name, error));
            }
            Event::Progress { done_total, total, done_files, total_files: _ } => {
                self.state.done_bytes = done_total;
                if total > 0 {
                    self.state.total = self.state.total.max(total);
                }
                self.state.files_done = done_files;
            }
            Event::Speed { bps, eta } => {
                if self.state.stage != Stage::Paused {
                    self.state.speed = bps;
                    self.state.eta = eta;
                }
            }
            Event::Paused => {
                self.state.stage = Stage::Paused;
                for f in self.state.files.iter_mut() {
                    if f.state == FileState::Down {
                        f.state = FileState::Hold;
                    }
                }
                self.state.speed = 0.0;
                self.state.eta = None;
                self.state.add_log("已暂停下载。");
            }
            Event::Resumed => {
                if self.state.stage == Stage::Paused {
                    self.state.stage = Stage::Downloading;
                    for f in self.state.files.iter_mut() {
                        if f.state == FileState::Hold {
                            f.state = FileState::Down;
                        }
                    }
                    self.state.add_log("已恢复下载。");
                }
            }
            Event::Cancelled => {
                if self.mode == Mode::Main && matches!(self.state.stage, Stage::Connecting | Stage::Downloading | Stage::Paused | Stage::Cancelled) {
                    let was = self.state.stage;
                    self.state.stage = Stage::Cancelled;
                    for f in self.state.files.iter_mut() {
                        if matches!(f.state, FileState::Down | FileState::Hold) {
                            f.state = FileState::Hold;
                        }
                    }
                    self.state.current_file = None;
                    self.state.speed = 0.0;
                    self.state.eta = None;
                    self.state.auto_launch_at = None;
                    self.state.auto_close_at = None;
                    if was != Stage::Cancelled {
                        self.state.add_log("用户取消了更新，已完成的文件已保留。");
                    }
                }
                self.state.need_close = None;
            }
            Event::Complete { downloaded, bytes, failed } => {
                self.state.stage = Stage::Done;
                self.state.files_done = downloaded;
                self.state.done_bytes = if bytes > 0 { bytes } else { self.state.total };
                self.state.failed = failed.clone();
                self.state.speed = 0.0;
                self.state.eta = None;
                self.state.current_file = None;
                if failed.is_empty() {
                    self.state.add_log("所有文件下载完成。");
                } else {
                    self.state.add_log(format!("下载完成，但有 {} 个文件失败：{}", failed.len(), failed.join("、")));
                }
                if self.cfg.auto_launch {
                    self.state.add_log("即将启动程序。");
                    self.state.auto_launch_at = Some(now + Duration::from_millis(800));
                } else {
                    self.state.add_log("可启动程序。");
                }
                self.state.done_bytes = self.state.total.max(self.state.done_bytes);
            }
            Event::Log(msg) => {
                self.state.add_log(msg);
            }
            Event::Launching => {
                if self.mode == Mode::Main {
                    self.state.stage = Stage::Launching;
                }
                self.state.add_log("正在启动程序…");
            }
            Event::Launched => {
                if self.mode == Mode::Check {
                    if self.state.stage == Stage::CheckRunning {
                        self.state.close_at = Some(now + Duration::from_millis(1200));
                    }
                    self.state.launched = true;
                } else {
                    self.state.stage = Stage::Launched;
                    self.state.launched = true;
                    self.state.add_log("✓ 程序已启动");
                    if self.cfg.is_auto() && self.cfg.auto_close {
                        self.state.auto_close_at = Some(now + Duration::from_millis(900));
                    }
                }
            }
            Event::LaunchFailed { error } => {
                if self.mode == Mode::Check {
                    self.state.add_log(format!("启动程序失败：{}", error));
                    self.state.check_sub = "启动程序失败".into();
                } else {
                    self.state.stage = Stage::LaunchFailed;
                    self.state.add_log(format!("启动程序失败：{}", error));
                }
            }
        }
        ctx.request_repaint();
    }

    fn update_timers(&mut self, ctx: &egui::Context) {
        let now = Instant::now();
        // CheckDone handoff
        if self.mode == Mode::Check && self.state.stage == Stage::CheckDone {
            if let Some(t0) = self.state.check_done_at {
                let el = now.duration_since(t0).as_secs_f32();
                if el >= 0.7 && !self.state.check_sub_updated {
                    self.state.check_sub = format!("共 {} · 正在打开更新窗口…", util::fmt_mb(self.state.check_plan_total));
                    self.state.check_sub_updated = true;
                }
                if el >= 1.4 {
                    self.do_handoff(ctx);
                }
            }
        }
        // NoUpdate timers
        if self.mode == Mode::Check && self.state.stage == Stage::NoUpdate {
            if let Some(t0) = self.state.no_update_at {
                let el = now.duration_since(t0).as_millis();
                if self.state.no_update_can_run && !self.state.no_update_run_sent && el >= 1100 {
                    self.state.no_update_run_sent = true;
                    self.cmd(Command::Run);
                }
            }
        }
        // auto launch
        if self.mode == Mode::Main && self.state.stage == Stage::Done {
            if let Some(t) = self.state.auto_launch_at {
                if now >= t {
                    self.state.auto_launch_at = None;
                    self.state.stage = Stage::Launching;
                    self.state.add_log("正在启动程序…");
                    self.cmd(Command::Run);
                }
            }
        }
        // auto close
        if self.mode == Mode::Main {
            if let Some(t) = self.state.auto_close_at {
                if now >= t && self.cfg.is_auto() && self.cfg.auto_close {
                    self.state.auto_close_at = None;
                    self.close_app(ctx);
                }
            }
        }
        // generic close timers
        if self.state.stage == Stage::NoUpdate {
            if let Some(t) = self.state.no_update_close_at {
                if now >= t {
                    self.close_app(ctx);
                }
            }
        }
        if let Some(t) = self.state.close_at {
            if now >= t {
                self.state.close_at = None;
                self.close_app(ctx);
            }
        }
        // animations & timers keep-alive
        let animating = match self.mode {
            Mode::Check => matches!(self.state.stage, Stage::CheckRunning),
            Mode::Main => {
                matches!(self.state.stage, Stage::Ready | Stage::Connecting | Stage::Downloading | Stage::Paused)
                    || self.state.files.iter().any(|f| f.state == FileState::Down || {
                        if let Some(dt) = f.done_at { now.duration_since(dt).as_secs_f32() < 0.9 } else { false }
                    })
            }
            Mode::Config => self.config_ui.toast.as_ref().map(|(_, t, _)| now.duration_since(*t).as_secs_f32() < 1.9).unwrap_or(false),
        };
        let has_timers = self.state.auto_launch_at.is_some()
            || self.state.auto_close_at.is_some()
            || self.state.close_at.is_some()
            || (self.mode == Mode::Check && self.state.stage == Stage::CheckDone && self.state.check_done_at.is_some())
            || (self.mode == Mode::Check && self.state.stage == Stage::NoUpdate && self.state.no_update_at.is_some())
            || self.pending_center > 0;
        if animating || has_timers {
            ctx.request_repaint_after(Duration::from_millis(16));
        }
    }

    fn handle_check_action(&mut self, ctx: &egui::Context, act: CheckAction) {
        match act {
            CheckAction::None => {}
            CheckAction::Cancel => {
                self.do_check_cancel();
            }
            CheckAction::Retry => {
                self.state.reset_check();
                self.state.no_update_can_run = false;
                self.cmd(Command::StartCheck);
            }
            CheckAction::Close => self.close_app(ctx),
            CheckAction::Continue => {
                if self.state.stage == Stage::CheckDone {
                    self.do_handoff(ctx);
                }
            }
            CheckAction::RunNow => {
                self.cmd(Command::Run);
                self.state.no_update_run_sent = true;
                self.state.no_update_close_at = None;
                self.state.close_at = Some(Instant::now() + Duration::from_millis(500));
            }
        }
    }

    fn handle_main_action(&mut self, ctx: &egui::Context, act: MainAction) {
        match act {
            MainAction::None => {}
            MainAction::Start => {
                if self.state.stage == Stage::Cancelled {
                    for f in self.state.files.iter_mut() {
                        if f.state != FileState::Done {
                            f.state = FileState::Wait;
                            f.done = 0;
                            f.done_at = None;
                        }
                    }
                    self.state.files_done = self.state.files.iter().filter(|f| f.state == FileState::Done).count();
                    self.state.done_bytes = self.state.files.iter().filter(|f| f.state == FileState::Done).map(|f| f.size).sum();
                    self.state.failed.clear();
                    self.state.add_log("正在重新开始更新…");
                } else if self.state.stage == Stage::Ready {
                    self.state.add_log("正在连接 Windows 更新服务器…");
                }
                self.state.stage = Stage::Connecting;
                self.state.auto_launch_at = None;
                self.state.auto_close_at = None;
                self.state.speed = 0.0;
                self.state.eta = None;
                self.cmd(Command::Start);
            }
            MainAction::Pause => {
                self.cmd(Command::Pause);
            }
            MainAction::Resume => {
                self.cmd(Command::Resume);
            }
            MainAction::CancelRequest => {
                self.state.ask_cancel = true;
            }
            MainAction::Run => {
                self.state.stage = Stage::Launching;
                self.state.add_log("正在启动程序…");
                self.state.auto_launch_at = None;
                self.cmd(Command::Run);
            }
            MainAction::KeepDialog => {
                self.state.ask_cancel = false;
            }
            MainAction::ConfirmCancel => {
                self.state.ask_cancel = false;
                self.cmd(Command::Cancel);
                let was = self.state.stage;
                self.state.stage = Stage::Cancelled;
                for f in self.state.files.iter_mut() {
                    if matches!(f.state, FileState::Down | FileState::Hold) {
                        f.state = FileState::Hold;
                    }
                }
                self.state.current_file = None;
                self.state.speed = 0.0;
                self.state.eta = None;
                self.state.auto_launch_at = None;
                self.state.auto_close_at = None;
                if was != Stage::Cancelled {
                    self.state.add_log("用户取消了更新，已完成的文件已保留。");
                }
            }
            MainAction::NeedCloseContinue => {
                self.state.need_close = None;
                self.cmd(Command::CloseAppContinue);
            }
            MainAction::NeedCloseCancel => {
                self.state.need_close = None;
                self.cmd(Command::Cancel);
                self.state.stage = Stage::Cancelled;
            }
            MainAction::ToggleLog => {
                self.state.log_open = !self.state.log_open;
                self.state.log_scroll = f32::MAX;
            }
            MainAction::Close => self.close_app(ctx),
        }
    }

    fn handle_config_action(&mut self, ctx: &egui::Context, act: ConfigAction) {
        match act {
            ConfigAction::None => {}
            ConfigAction::Save(cfg) => match config::save(&cfg) {
                Ok(()) => {
                    self.cfg = cfg.clone();
                    self.config_ui.mark_saved(cfg.clone());
                    let tp = ThemePref::from_str(cfg.theme.trim());
                    if tp != self.theme_pref {
                        self.theme_pref = tp;
                        self.pal = Palette::resolve(tp);
                        apply_egui_theme(ctx, tp);
                        save_theme_pref(tp);
                        ctx.request_repaint();
                    }
                    self.config_ui.toast("设置已保存到程序文件", true);
                    self.cmd(Command::ReloadConfig(cfg));
                }
                Err(e) => {
                    self.config_ui.toast(e, false);
                }
            },
            ConfigAction::Cancel => {
                self.cancel_config(ctx);
            }
            ConfigAction::BrowseExe => {
                if let Some(p) = rfd::FileDialog::new().add_filter("可执行文件", &["exe"]).set_title("选择要运行的程序").pick_file() {
                    self.config_ui.form.exe = p.to_string_lossy().into_owned();
                    if self.config_ui.error.as_ref().map(|(k, _)| k == "exe").unwrap_or(false) {
                        self.config_ui.error = None;
                    }
                }
            }
            ConfigAction::BrowseDir => {
                if let Some(p) = rfd::FileDialog::new().set_title("选择下载目录").pick_folder() {
                    self.config_ui.form.dir = p.to_string_lossy().into_owned();
                    if self.config_ui.error.as_ref().map(|(k, _)| k == "dir").unwrap_or(false) {
                        self.config_ui.error = None;
                    }
                }
            }
            ConfigAction::BrowseCa => {
                if let Some(p) = rfd::FileDialog::new().add_filter("CA 证书", &["pem", "crt", "cer"]).set_title("选择 CA 证书").pick_file() {
                    self.config_ui.form.ca_file = p.to_string_lossy().into_owned();
                    if self.config_ui.error.as_ref().map(|(k, _)| k == "caFile").unwrap_or(false) {
                        self.config_ui.error = None;
                    }
                }
            }
        }
    }
}


#[cfg(feature = "review")]
fn parse_driver_env() -> Vec<(u64, String)> {
    let mut out = Vec::new();
    if let Ok(s) = std::env::var("W11UPGRADE_DRIVER") {
        for part in s.split('|') {
            let part = part.trim();
            if part.is_empty() {
                continue;
            }
            if let Some((t, c)) = part.split_once(':') {
                if let Ok(ms) = t.trim().parse::<u64>() {
                    out.push((ms, c.trim().to_string()));
                }
            }
        }
    }
    out.sort_by_key(|x| x.0);
    out
}

#[cfg(feature = "review")]
fn set_form_field(cu: &mut ConfigUi, k: &str, v: &str) {
    if k == "serverType" {
        if let Ok(p) = cu.port_text.trim().parse::<u32>() {
            cu.form.port = p;
        }
        cu.form.switch_server_type(v);
        cu.port_text = cu.form.port.to_string();
        return;
    }
    let c = &mut cu.form;
    match k {
        "port" => cu.port_text = v.to_string(),
        "host" => c.host = v.to_string(),
        "path" => c.path = v.to_string(),
        "proto" => c.proto = v.to_string(),
        "auth" => c.auth = v == "true",
        "updateMode" => c.update_mode = v.to_string(),
        "autoLaunch" => c.auto_launch = v == "true",
        "autoClose" => c.auto_close = v == "true",
        "noUpdateRun" => c.no_update_run = v == "true",
        "exe" => c.exe = v.to_string(),
        "dir" => c.dir = v.to_string(),
        "user" => c.user = v.to_string(),
        "pass" => c.pass = v.to_string(),
        "bucket" => c.bucket = v.to_string(),
        "region" => c.region = v.to_string(),
        "prefix" => c.prefix = v.to_string(),
        "accessKey" => c.access_key = v.to_string(),
        "secretKey" => c.secret_key = v.to_string(),
        "pathStyle" => c.path_style = v == "true" || v == "path",
        "caFile" => c.ca_file = v.to_string(),
        "timeout" => c.timeout = v.parse().unwrap_or(30),
        "retry" => c.retry = v.parse().unwrap_or(3),
        "listingMode" => c.listing_mode = v.to_string(),
        "theme" => c.theme = v.to_string(),
        "verify" => c.verify = v == "true",
        "autoCheck" => c.auto_check = v == "true",
        "promptReboot" => c.prompt_reboot = v == "true",
        _ => {}
    }
}

fn apply_egui_theme(ctx: &egui::Context, tp: ThemePref) {
    // egui 0.27 使用 Visuals 明暗（System 由 Palette::resolve 读取系统主题后转换）
    let dark = Palette::resolve(tp).dark;
    ctx.set_visuals(if dark { egui::Visuals::dark() } else { egui::Visuals::light() });
}

impl eframe::App for App {
    fn update(&mut self, ctx: &egui::Context, frame: &mut eframe::Frame) {
        let ctx = ctx.clone();
        // HWND
        if self.hwnd == 0 {
            if let Ok(wh) = frame.window_handle() {
                if let RawWindowHandle::Win32(h) = wh.as_raw() {
                    self.hwnd = h.hwnd.get() as isize;
                }
            }
        }
        self.pump_events(&ctx);
        self.update_timers(&ctx);
        #[cfg(feature = "review")]
        self.driver_tick(&ctx);
        #[cfg(feature = "review")]
        self.poll_pending_shot(&ctx);

        egui::CentralPanel::default().frame(egui::Frame::none()).show(&ctx, |ui| {
        let win = ui.max_rect();
        // backdrop
        widgets::backdrop(ui, win, &self.pal);

        // theme icon name for titlebar
        let icon_name = match self.theme_pref {
            ThemePref::Light => "sun",
            ThemePref::Dark => "moon",
            ThemePref::System => "half",
        };
        ctx.data_mut(|d| d.insert_temp(egui::Id::new("theme-icon-name"), icon_name.to_string()));

        let title = match self.mode {
            Mode::Check => "检查更新",
            Mode::Main => "自动更新",
            Mode::Config => "更新设置",
        };
        let pal = self.pal;
        let tb = widgets::titlebar(ui, win, title, self.mode != Mode::Config, &pal, &self.icons, self.show_theme_menu);
        self.theme_btn_rect = tb.theme_rect;
        self.handle_title_action(&ctx, tb.action, frame);

        // If mode changed during titlebar handling (gear), don't render old view this frame
        match self.mode {
            Mode::Check => {
                let act = check_view::render(ui, win, &self.state, &pal, &self.icons);
                self.handle_check_action(&ctx, act);
            }
            Mode::Main => {
                let act = main_view::render(ui, win, &mut self.state, &pal, &self.icons);
                self.handle_main_action(&ctx, act);
            }
            Mode::Config => {
                let act = config_view::render(ui, win, &mut self.config_ui, &pal, &self.icons);
                self.handle_config_action(&ctx, act);
            }
        }

        // Theme menu
        if self.show_theme_menu {
            let pos = Pos2::new((self.theme_btn_rect.right() - 186.0).max(win.left() + 4.0), self.theme_btn_rect.bottom());
            if let Some(tp) = widgets::theme_menu(ui, pos, self.theme_pref, &pal, &self.icons, self.mode == Mode::Main, self.theme_btn_rect) {
                self.set_theme(&ctx, tp);
            }
            let close_flag = ctx.data(|d| d.get_temp::<bool>(egui::Id::new("close-theme-menu"))).unwrap_or(false);
            if close_flag {
                self.show_theme_menu = false;
                ctx.data_mut(|d| d.remove::<bool>(egui::Id::new("close-theme-menu")));
            }
        }

        // window setup / centering
        if self.hwnd != 0 {
            if !self.window_setup_done {
                crate::platform::setup_window(self.hwnd);
                self.window_setup_done = true;
                // 在窗口首次显示前（eframe 于首帧渲染后 set_visible）强制按当前显示器工作区居中，
                // 避免系统默认级联位置先显示一帧再跳转
                let sz = size_for(self.mode);
                let ppp = ctx.pixels_per_point();
                crate::platform::resize_and_center(self.hwnd, sz.x, sz.y, ppp);
                self.pending_center = 0;
            }
            if self.pending_center > 0 {
                self.pending_center -= 1;
                if self.pending_center == 0 && self.pending_transition.is_none() {
                    crate::platform::center_window(self.hwnd);
                } else {
                    ctx.request_repaint();
                }
            }
        }
        // 模式切换延迟到本帧绘制结束：原子调整窗口尺寸与位置，下一帧以新尺寸渲染新界面
        self.apply_transition(&ctx);
        });
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {}
}
