use crate::config::{self, Config};
use crate::ui::fonts::{mono, regular, semibold};
use crate::ui::icons::Icons;
use crate::ui::palette::{mix, Palette};
use crate::ui::widgets::{self, BtnKind};
use eframe::egui::{self, Align2, Color32, Rounding, Id, Pos2, Rect, Sense, Stroke, Ui, Vec2};
use std::time::Instant;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum DialogKind {
    Reset,
    CancelUnsaved,
}

pub struct ConfigUi {
    pub form: Config,
    pub port_text: String,
    pub saved_json: String,
    pub error: Option<(String, String)>,
    pub reveal_pass: bool,
    pub reveal_secret: bool,
    pub open_combo: Option<String>,
    pub toast: Option<(String, Instant, bool)>,
    pub dialog: Option<DialogKind>,
    pub scroll: f32,
    pub scroll_show_until: Option<Instant>,
    pub scroll_drag: Option<(f32, f32)>,
    pub focus_key: Option<String>,
}

impl ConfigUi {
    pub fn new(cfg: Config) -> Self {
        let cfg = cfg.canonicalized();
        let saved_json = serde_json::to_string(&cfg).unwrap_or_default();
        Self {
            port_text: cfg.port.to_string(),
            form: cfg,
            saved_json,
            error: None,
            reveal_pass: false,
            reveal_secret: false,
            open_combo: None,
            toast: None,
            dialog: None,
            scroll: 0.0,
            scroll_show_until: None,
            scroll_drag: None,
            focus_key: None,
        }
    }
    pub fn reload(&mut self, cfg: Config) {
        let cfg = cfg.canonicalized();
        self.saved_json = serde_json::to_string(&cfg).unwrap_or_default();
        self.port_text = cfg.port.to_string();
        self.form = cfg;
        self.error = None;
        self.open_combo = None;
        self.dialog = None;
        self.focus_key = None;
    }
    pub fn mark_saved(&mut self, cfg: Config) {
        let cfg = cfg.canonicalized();
        self.port_text = cfg.port.to_string();
        self.saved_json = serde_json::to_string(&cfg).unwrap_or_default();
        self.form = cfg;
        self.error = None;
    }
    pub fn current_cfg(&self) -> Config {
        let mut c = self.form.clone();
        c.port = self.port_text.trim().parse::<u32>().unwrap_or(0);
        c.canonicalized()
    }
    pub fn dirty(&self) -> bool {
        let cur = serde_json::to_string(&self.current_cfg()).unwrap_or_default();
        cur != self.saved_json
    }
    pub fn toast(&mut self, msg: impl Into<String>, ok: bool) {
        self.toast = Some((msg.into(), Instant::now(), ok));
    }
}

#[derive(Clone, PartialEq)]
pub enum ConfigAction {
    None,
    Save(Config),
    Cancel,
    BrowseExe,
    BrowseDir,
    BrowseCa,
}

enum CtlDef {
    Switch,
    Select(Vec<(&'static str, &'static str)>),
    Text { placeholder: &'static str, password: bool },
    Stack,
}

struct RowDef {
    key: &'static str,
    title: String,
    desc: String,
    ctl: CtlDef,
    disabled: bool,
    ctl_w: f32,
}

struct ComboRect {
    key: String,
    rect: Rect,
    options: Vec<(&'static str, &'static str)>,
}

fn wrap_h(ui: &Ui, text: &str, font: egui::FontId, width: f32) -> f32 {
    ui.painter().layout(text.to_string(), font, Color32::WHITE, width.max(10.0)).size().y
}

fn select_value(key: &str, ui: &ConfigUi) -> String {
    let c = &ui.form;
    match key {
        "updateMode" => c.update_mode.clone(),
        "serverType" => c.server_type.clone(),
        "proto" => c.proto.clone(),
        "timeout" => c.timeout.to_string(),
        "parallel" => c.parallel.to_string(),
        "limit" => c.limit.to_string(),
        "retry" => c.retry.to_string(),
        "interval" => c.interval.clone(),
        "theme" => c.theme.clone(),
        "pathStyle" => {
            if c.path_style {
                "path".to_string()
            } else {
                "virtual".to_string()
            }
        }
        _ => String::new(),
    }
}

fn apply_select(key: &str, val: &str, cfg: &mut Config, port_text: &mut String) {
    match key {
        "updateMode" => cfg.update_mode = val.to_string(),
        "serverType" => {
            if let Ok(p) = port_text.trim().parse::<u32>() {
                cfg.port = p;
            }
            // 切换类型：当前类型的字段保存到自己的配置块，再载入目标类型自己的配置，互不覆盖
            cfg.switch_server_type(val);
            *port_text = cfg.port.to_string();
        }
        "proto" => cfg.proto = val.to_string(),
        "timeout" => cfg.timeout = val.parse().unwrap_or(30),
        "parallel" => cfg.parallel = val.parse().unwrap_or(1),
        "limit" => cfg.limit = val.parse().unwrap_or(0),
        "retry" => cfg.retry = val.parse().unwrap_or(3),
        "interval" => cfg.interval = val.to_string(),
        "theme" => cfg.theme = val.to_string(),
        "pathStyle" => cfg.path_style = val == "path",
        _ => {}
    }
}

fn select_display(key: &str, val: &str, options: &[(&'static str, &'static str)]) -> String {
    let _ = key;
    options.iter().find(|(v, _)| *v == val).map(|(_, l)| l.to_string()).unwrap_or_else(|| val.to_string())
}

fn group_rows(group: usize, ui: &ConfigUi) -> Vec<RowDef> {
    let c = &ui.form;
    let s3 = c.is_s3();
    let mut rows = Vec::new();
    let push = |rows: &mut Vec<RowDef>, key: &'static str, title: &str, desc: &str, ctl: CtlDef, disabled: bool| {
        let ctl_w = match &ctl {
            CtlDef::Switch => 40.0,
            CtlDef::Stack => 0.0,
            _ => {
                if key == "pass" {
                    236.0
                } else {
                    196.0
                }
            }
        };
        rows.push(RowDef { key, title: title.to_string(), desc: desc.to_string(), ctl, disabled, ctl_w });
    };
    match group {
        0 => {
            push(&mut rows, "noUpdateRun", "① 无更新时直接运行程序", "检查窗口比对完成后，若无文件需要更新则不打开更新窗口，直接关闭检查窗口并运行下方指定的程序", CtlDef::Switch, false);
            push(&mut rows, "updateMode", "② 有更新时的更新方式", "打开更新窗口后：手动确认由用户决定是否更新，或自动执行立即开始更新", CtlDef::Select(vec![("manual", "手动确认后更新"), ("auto", "自动执行更新")]), false);
            push(&mut rows, "autoLaunch", "③ 更新完成后自动运行程序", "全部文件就绪后直接拉起目标程序，无需再点「启动程序」", CtlDef::Switch, false);
            if c.update_mode == "auto" {
                push(&mut rows, "autoClose", "③ 更新完成后关闭更新窗口", "自动执行模式下，全部文件完成后关闭更新窗口，配合上一项实现无人值守更新", CtlDef::Switch, !c.auto_launch);
            }
            let exe_disabled = !(c.no_update_run || c.auto_launch);
            push(&mut rows, "exe", "运行的程序", "无更新时运行、或更新完成后运行，都使用此路径；默认留空，启用相关选项时需填写", CtlDef::Stack, exe_disabled);
        }
        1 => {
            push(&mut rows, "serverType", "文件服务器类型", "决定清单与更新包的获取方式，切换后下方连接参数随之变化", CtlDef::Select(vec![("webdav", "WebDAV 文件服务器"), ("s3", "S3 对象存储")]), false);
            if s3 {
                push(&mut rows, "host", "服务端点", "MinIO/S3 服务地址，如 10.0.3.190 或 minio.local（不含 http:// 与路径）", CtlDef::Text { placeholder: "minio.local", password: false }, false);
                push(&mut rows, "port", "端口", "MinIO API 默认 9000；HTTPS 常用 443", CtlDef::Text { placeholder: "", password: false }, false);
                push(&mut rows, "proto", "连接协议", "MinIO 默认 HTTP:9000；启用 TLS 时选 HTTPS", CtlDef::Select(vec![("https", "HTTPS"), ("http", "HTTP")]), false);
                push(&mut rows, "bucket", "存储桶", "更新包所在的 Bucket 名称（需已创建）", CtlDef::Text { placeholder: "w11updates", password: false }, false);
                push(&mut rows, "prefix", "路径前缀", "桶内更新目录，例如 packages/；留空表示桶根目录", CtlDef::Text { placeholder: "packages/", password: false }, false);
                push(&mut rows, "region", "区域（Region）", "MinIO 默认 us-east-1，可留空", CtlDef::Text { placeholder: "us-east-1", password: false }, false);
                push(&mut rows, "accessKey", "访问密钥 ID", "MinIO 用户或服务账号的 Access Key，需具备该桶只读权限", CtlDef::Text { placeholder: "minioadmin", password: false }, false);
                push(&mut rows, "secretKey", "私有密钥", "MinIO Secret Key，随配置保存在程序文件内", CtlDef::Text { placeholder: "••••••••", password: true }, false);
                push(&mut rows, "pathStyle", "寻址方式", "MinIO 默认 Path-style；仅已配置域名解析时可改用虚拟主机方式", CtlDef::Select(vec![("path", "Path-style"), ("virtual", "Virtual-hosted")]), false);
                push(&mut rows, "caFile", "自定义 CA 证书", "HTTPS 自签名证书（PEM 文件路径）；使用 HTTP 或公开证书时留空", CtlDef::Stack, false);
            } else {
                push(&mut rows, "host", "服务器地址", "更新包所在的主机名或 IP 地址", CtlDef::Text { placeholder: "upd.contoso.local", password: false }, false);
                push(&mut rows, "path", "路径", "更新目录路径，例如 /updata（以 / 开头，与服务器地址、端口组成完整访问地址）", CtlDef::Text { placeholder: "/updata", password: false }, false);
                push(&mut rows, "port", "端口", "HTTPS 常用 8443，FTP 为 21", CtlDef::Text { placeholder: "", password: false }, false);
                push(&mut rows, "proto", "连接协议", "决定清单与更新包的传输方式", CtlDef::Select(vec![("https", "HTTPS"), ("http", "HTTP"), ("ftp", "FTP")]), false);
                push(&mut rows, "auth", "需要身份验证", "使用账号密码连接更新服务器", CtlDef::Switch, false);
                if c.auth {
                    push(&mut rows, "user", "用户名", "用于服务器认证的账户", CtlDef::Text { placeholder: "svc-update", password: false }, false);
                    push(&mut rows, "pass", "密码", "仅保存在本机配置文件", CtlDef::Text { placeholder: "••••••••", password: true }, false);
                }
            }
            push(&mut rows, "timeout", "连接超时", "超过该时长仍未响应则判定连接失败", CtlDef::Select(vec![("10", "10 秒"), ("15", "15 秒"), ("30", "30 秒"), ("60", "60 秒"), ("120", "120 秒")]), false);
        }
        2 => {
            push(&mut rows, "dir", "下载目录", "留空时默认下载到程序所在目录，填写时需可写", CtlDef::Stack, false);
            push(&mut rows, "parallel", "同时下载文件数", "并发过高可能被服务器限流", CtlDef::Select(vec![("1", "1 个"), ("2", "2 个"), ("3", "3 个"), ("4", "4 个")]), false);
            push(&mut rows, "limit", "下载限速", "限制总带宽占用，避免影响其他业务", CtlDef::Select(vec![("0", "不限速"), ("2", "2 MB/s"), ("5", "5 MB/s"), ("10", "10 MB/s")]), false);
            push(&mut rows, "verify", "下载后校验完整性", "按清单中的哈希值校验，失败自动重新下载", CtlDef::Switch, false);
            push(&mut rows, "retry", "失败重试次数", "单个文件下载失败后的重试上限", CtlDef::Select(vec![("0", "不重试"), ("1", "1 次"), ("3", "3 次"), ("5", "5 次")]), false);
        }
        _ => {
            push(&mut rows, "theme", "默认主题", "程序启动时使用的主题：浅色/深色固定使用，跟随系统随 Windows 系统主题自动切换", CtlDef::Select(vec![("light", "浅色"), ("dark", "深色"), ("system", "跟随系统")]), false);
            push(&mut rows, "autoCheck", "启动时检查更新", "程序启动后先弹出检查窗口比对文件", CtlDef::Switch, false);
            push(&mut rows, "interval", "自动检查间隔", "后台定时检查的周期", CtlDef::Select(vec![("startup", "每次启动"), ("hourly", "每小时"), ("daily", "每天"), ("weekly", "每周")]), false);
            push(&mut rows, "promptReboot", "安装完成后提示重启", "存在需要重启的组件时弹出提示", CtlDef::Switch, false);
        }
    }
    rows
}

fn title_of_group(g: usize) -> &'static str {
    ["运行情形", "更新服务器", "下载与校验", "检查与安装"][g]
}

fn row_height(ui: &Ui, r: &RowDef, desc: &str, inner_w: f32, invalid: bool) -> f32 {
    let label_max = inner_w - 28.0;
    let title_h = wrap_h(ui, &r.title, semibold(13.0), label_max);
    match r.ctl {
        CtlDef::Stack => {
            let desc_h = wrap_h(ui, desc, regular(11.5), label_max);
            9.0 + title_h + 1.0 + desc_h + 7.0 + 30.0 + 9.0
        }
        _ => {
            let lw = (label_max - r.ctl_w - 16.0).max(40.0);
            let _ = invalid;
            let desc_h = wrap_h(ui, desc, regular(11.5), lw);
            (9.0 + title_h + 1.0 + desc_h + 9.0).max(52.0)
        }
    }
}

pub fn render(ui: &mut Ui, win: Rect, cu: &mut ConfigUi, pal: &Palette, icons: &Icons) -> ConfigAction {
    let mut action = ConfigAction::None;
    let now = Instant::now();
    let time = ui.input(|i| i.time) as f32;
    let animations = crate::platform::animations_enabled();
    let anim_mod = animations;
    let p = ui.painter().clone();

    // window backdrop painted by app; content area
    let footer_h = 54.0f32;
    let footer_rect = Rect::from_min_max(Pos2::new(win.left(), win.bottom() - footer_h), win.max);
    let scroll_rect = Rect::from_min_max(Pos2::new(win.left(), win.top() + 32.0), Pos2::new(win.right(), footer_rect.top()));
    let content_x = win.left() + 22.0;
    let content_w = win.width() - 44.0;
    let inner_w = content_w - 2.0;

    // sync combo open state and collect rects during draw
    let mut combo_rects: Vec<ComboRect> = Vec::new();
    let mut pending_action = ConfigAction::None;

    // Focus request from previous validation failure
    if let Some(fk) = cu.focus_key.take() {
        ui.memory_mut(|m| m.request_focus(Id::new(("inp", fk.as_str()))));
    }

    // ---------- measure header ----------
    let mut chip_layout: Vec<Vec<(String, f32)>> = Vec::new();
    let chips_text = {
        let c = &cu.form;
        let auto = c.update_mode == "auto";
        let c1 = if c.no_update_run { "① 无更新 → 直接运行程序".to_string() } else { "① 无更新 → 仅关闭检查窗口".to_string() };
        let c2 = if auto { "② 有更新 → 自动执行更新".to_string() } else { "② 有更新 → 手动确认后更新".to_string() };
        let c3 = if !c.auto_launch {
            "③ 完成后 → 保留窗口，手动启动".to_string()
        } else if auto && c.auto_close {
            "③ 完成后 → 运行程序并关闭窗口".to_string()
        } else {
            "③ 完成后 → 自动运行程序".to_string()
        };
        [c1, c2, c3]
    };
    {
        let mut line: Vec<(String, f32)> = Vec::new();
        let mut line_w = 0.0f32;
        for t in &chips_text {
            let tw = widgets::layout_width(ui, t, regular(11.0)) + 16.0;
            let add_w = if line.is_empty() { tw } else { 6.0 + tw };
            if !line.is_empty() && line_w + add_w > content_w {
                chip_layout.push(std::mem::take(&mut line));
                line_w = 0.0;
            }
            if !line.is_empty() {
                line_w += 6.0;
            }
            line_w += tw;
            line.push((t.clone(), tw));
        }
        if !line.is_empty() {
            chip_layout.push(line);
        }
    }
    let chips_h = chip_layout.len() as f32 * 18.0 + (chip_layout.len().saturating_sub(1)) as f32 * 6.0;
    let header_h = 2.0 + 26.0 + 3.0 + 16.0 + 8.0 + chips_h + 6.0 + 16.0 + 14.0;

    // ---------- measure groups ----------
    let groups: Vec<(Vec<RowDef>, Vec<f32>, f32)> = (0..4)
        .map(|g| {
            let rows = group_rows(g, cu);
            let mut heights = Vec::new();
            for r in &rows {
                let invalid = cu.error.as_ref().map(|(k, _)| k == r.key).unwrap_or(false);
                let desc_owned;
                let desc: &str = if invalid {
                    desc_owned = cu.error.as_ref().unwrap().1.clone();
                    &desc_owned
                } else {
                    &r.desc
                };
                heights.push(row_height(ui, r, desc, inner_w, invalid));
            }
            let card_h = heights.iter().sum::<f32>() + 2.0;
            (rows, heights, card_h)
        })
        .collect();

    let mut total_content_h = header_h;
    for (g, (_rows, _hs, card_h)) in groups.iter().enumerate() {
        total_content_h += if g == 0 { 0.0 } else { 16.0 } + 16.0 + 7.0 + *card_h;
    }
    total_content_h += 12.0 + 15.0 + 18.0; // foot note + bottom padding

    // ---------- scroll handling ----------
    let viewport_h = scroll_rect.height();
    let max_scroll = (total_content_h - viewport_h).max(0.0);
    let hovered_scroll = ui.rect_contains_pointer(scroll_rect) && cu.open_combo.is_none() && cu.dialog.is_none();
    if hovered_scroll {
        let sd = ui.input(|i| i.smooth_scroll_delta.y);
        if sd.abs() > 0.01 {
            cu.scroll = (cu.scroll - sd).clamp(0.0, max_scroll);
            cu.scroll_show_until = Some(now + std::time::Duration::from_secs(1));
        }
    }
    cu.scroll = cu.scroll.clamp(0.0, max_scroll);
    let y0 = scroll_rect.top() + 14.0 - cu.scroll;

    ui.allocate_ui_at_rect(scroll_rect, |ui| {
        // 裁剪区必须同时受滚动视口限制，避免滚动内容画到标题栏/底栏上
        let clip = ui.clip_rect().intersect(scroll_rect);
        ui.set_clip_rect(clip);
        let cp = ui.painter().with_clip_rect(clip);
        let mut y = y0;

        // ---------- header ----------
        cp.text(Pos2::new(content_x + 2.0, y + 2.0), Align2::LEFT_TOP, "更新设置", semibold(20.0), pal.text);
        y += 2.0 + 26.0 + 3.0;
        cp.text(Pos2::new(content_x + 2.0, y), Align2::LEFT_TOP, "配置三种运行情形：无更新时如何启动、有更新时手动还是自动更新", regular(12.0), pal.text2);
        y += 16.0 + 8.0;
        for line in &chip_layout {
            let mut cx = content_x + 2.0;
            for (t, tw) in line {
                let r = Rect::from_min_size(Pos2::new(cx, y), Vec2::new(*tw, 18.0));
                cp.rect_filled(r, Rounding::same(9.0), pal.layer);
                cp.rect_stroke(r, Rounding::same(9.0), Stroke::new(1.0, pal.card_stroke));
                cp.text(Pos2::new(r.center().x, r.center().y), Align2::CENTER_CENTER, t, regular(11.0), pal.text2);
                cx += tw + 6.0;
            }
            y += 18.0 + 6.0;
        }
        y -= 6.0;
        y += 6.0;
        let app_dir = crate::platform::app_dir_string();
        cp.text(Pos2::new(content_x + 2.0, y), Align2::LEFT_TOP, "程序所在目录：", regular(11.5), pal.text3);
        let pfx_w = widgets::layout_width(ui, "程序所在目录：", regular(11.5));
        let path_rect = Rect::from_min_size(Pos2::new(content_x + 2.0 + pfx_w, y - 1.0), Vec2::new((content_w - pfx_w - 4.0).max(10.0), 16.0));
        widgets::fit_text(ui, &app_dir, mono(11.0), pal.text2, path_rect, Align2::LEFT_CENTER);
        y = y0 + header_h;

        let mut browsed: Option<ConfigAction> = None;

        // ---------- groups ----------
        for (g, (rows, heights, card_h)) in groups.iter().enumerate() {
            if g > 0 {
                y += 16.0;
            }
            cp.text(Pos2::new(content_x + 2.0, y), Align2::LEFT_TOP, title_of_group(g), semibold(12.5), pal.text2);
            y += 16.0 + 7.0;
            let card = Rect::from_min_size(Pos2::new(content_x, y), Vec2::new(content_w, *card_h));
            if card.bottom() >= scroll_rect.top() - 10.0 && card.top() <= scroll_rect.bottom() + 10.0 {
                cp.rect(card, Rounding::same(8.0), pal.layer, Stroke::new(1.0, pal.card_stroke));
            }
            let mut ry = card.top() + 1.0;
            for (ri, r) in rows.iter().enumerate() {
                let rh = heights[ri];
                let row_rect = Rect::from_min_size(Pos2::new(card.left() + 1.0, ry), Vec2::new(content_w - 2.0, rh));
                let visible = row_rect.bottom() >= scroll_rect.top() - 2.0 && row_rect.top() <= scroll_rect.bottom() + 2.0;
                if ri > 0 {
                    cp.line_segment([Pos2::new(row_rect.left(), row_rect.top() + 0.5), Pos2::new(row_rect.right(), row_rect.top() + 0.5)], Stroke::new(1.0, pal.divider));
                }
                if visible {
                    let invalid = cu.error.as_ref().map(|(k, _)| k == r.key).unwrap_or(false);
                    let err_msg = if invalid { cu.error.as_ref().map(|(_, m)| m.clone()).unwrap_or_default() } else { String::new() };
                    let desc = if invalid { err_msg.as_str() } else { r.desc.as_str() };
                    let left = row_rect.left() + 14.0;
                    let right = row_rect.right() - 14.0;
                    let label_max = row_rect.width() - 28.0;
                    let (title_col, desc_col) = if r.disabled {
                        (pal.text_disabled, pal.text_disabled)
                    } else {
                        (pal.text, pal.text3)
                    };
                    let desc_col = if invalid { pal.critical } else { desc_col };
                    let label_w = match r.ctl {
                        CtlDef::Stack => label_max,
                        _ => (label_max - r.ctl_w - 16.0).max(40.0),
                    };
                    // Repaint title wrapped to its actual label width
                    let title_galley2 = ui.painter().layout(r.title.clone(), semibold(13.0), title_col, label_w);
                    let title_h = title_galley2.size().y;
                    let base_top = row_rect.top() + 9.0;
                    ui.painter().galley(Pos2::new(left, base_top), title_galley2, title_col);
                    let desc_font = regular(11.5);
                    let desc_galley = ui.painter().layout(desc.to_string(), desc_font, desc_col, label_w);
                    let desc_h = desc_galley.size().y;
                    ui.painter().galley(Pos2::new(left, base_top + title_h + 1.0), desc_galley, desc_col);

                    // control
                    match &r.ctl {
                        CtlDef::Switch => {
                            let center = Pos2::new(right - 20.0, row_rect.center().y);
                            let srect = Rect::from_center_size(center, Vec2::new(40.0, 20.0));
                            let mut val = field_bool_get(&cu.form, r.key);
                            let changed = widgets::switch(ui, srect, Id::new(("sw", r.key)), &mut val, !r.disabled, pal);
                            if changed {
                                field_bool_set(&mut cu.form, r.key, val);
                            }
                        }
                        CtlDef::Select(opts) => {
                            let rw = r.ctl_w;
                            let crect = Rect::from_min_size(Pos2::new(right - rw, row_rect.center().y - 15.0), Vec2::new(rw, 30.0));
                            let val = select_value(r.key, cu);
                            let disp = select_display(r.key, &val, opts);
                            let open = cu.open_combo.as_deref() == Some(r.key);
                            let resp = widgets::combo_box(ui, crect, r.key, &disp, pal, r.disabled, open);
                            if resp.clicked() && !r.disabled {
                                if open {
                                    cu.open_combo = None;
                                } else {
                                    cu.open_combo = Some(r.key.to_string());
                                }
                            }
                            combo_rects.push(ComboRect { key: r.key.to_string(), rect: crect, options: opts.clone() });
                        }
                        CtlDef::Text { placeholder, password } => {
                            let is_port = r.key == "port";
                            let fieldw = r.ctl_w;
                            let has_btn = *password;
                            let btn_w = 46.0f32;
                            let inp_w = if has_btn { fieldw - 6.0 - btn_w } else { fieldw };
                            let irect = Rect::from_min_size(Pos2::new(right - fieldw, row_rect.center().y - 15.0), Vec2::new(inp_w.max(20.0), 30.0));
                            let revealed = if r.key == "pass" { cu.reveal_pass } else if r.key == "secretKey" { cu.reveal_secret } else { false };
                            let text_mut: &mut String = if is_port {
                                &mut cu.port_text
                            } else {
                                field_text_mut(&mut cu.form, r.key)
                            };
                            widgets::input_at(ui, irect, r.key, text_mut, pal, invalid, r.disabled, *password && !revealed, placeholder);
                            if is_port {
                                // sync live port validation when already invalid
                                if invalid {
                                    let ok = cu.port_text.trim().parse::<u32>().map(|p| (1..=65535).contains(&p)).unwrap_or(false);
                                    if ok {
                                        cu.error = None;
                                    }
                                }
                            }
                            if has_btn {
                                let brect = Rect::from_min_size(Pos2::new(irect.right() + 6.0, row_rect.center().y - 15.0), Vec2::new(btn_w, 30.0));
                                let label = if revealed { "隐藏" } else { "显示" };
                                if widgets::button(ui, brect, Id::new(("eye", r.key)), label, BtnKind::Secondary, !r.disabled, pal, 12.5).clicked() {
                                    if r.key == "pass" {
                                        cu.reveal_pass = !cu.reveal_pass;
                                    } else {
                                        cu.reveal_secret = !cu.reveal_secret;
                                    }
                                }
                            }
                        }
                        CtlDef::Stack => {
                            let cy = base_top + title_h + 1.0 + desc_h + 7.0;
                            let total_w = label_max;
                            let btn_w = 46.0f32;
                            let inp_w = total_w - 6.0 - btn_w;
                            let irect = Rect::from_min_size(Pos2::new(left, cy), Vec2::new(inp_w, 30.0));
                            let text_mut = field_text_mut(&mut cu.form, r.key);
                            let hint = if r.key == "dir" {
                                "留空则使用程序所在目录"
                            } else if r.key == "caFile" {
                                "留空使用系统内置根证书"
                            } else {
                                ""
                            };
                            widgets::input_at(ui, irect, r.key, text_mut, pal, invalid, r.disabled, false, hint);
                            let brect = Rect::from_min_size(Pos2::new(left + inp_w + 6.0, cy), Vec2::new(btn_w, 30.0));
                            if widgets::button(ui, brect, Id::new(("browse", r.key)), "选择", BtnKind::Secondary, !r.disabled, pal, 12.5).clicked() {
                                browsed = Some(match r.key {
                                    "exe" => ConfigAction::BrowseExe,
                                    "caFile" => ConfigAction::BrowseCa,
                                    _ => ConfigAction::BrowseDir,
                                });
                            }
                        }
                    }
                }
                ry += rh;
            }
            y = card.bottom();
        }

        // ---------- footnote ----------
        y += 12.0;
        let note = "配置保存在程序文件 W11Upgrade.exe 内（随 exe 一起分发）";
        cp.text(Pos2::new(content_x + 2.0, y), Align2::LEFT_TOP, note, regular(11.0), pal.text3);

        if let Some(b) = browsed {
            pending_action = b;
        }
    });

    // ---------- fade masks ----------
    // 深色空白背景须精确保持 #202020，避免同色渐变的抖动产生 ±1 色差。
    if !pal.dark {
        if max_scroll > 0.0 && cu.scroll < max_scroll - 1.0 {
            let fade = Rect::from_min_size(Pos2::new(scroll_rect.left(), scroll_rect.bottom() - 26.0), Vec2::new(scroll_rect.width(), 26.0));
            widgets::vgradient(&p, fade, pal.with_alpha(pal.mica, 0.0), pal.mica);
        }
        if cu.scroll > 1.0 {
            let fade = Rect::from_min_size(scroll_rect.min, Vec2::new(scroll_rect.width(), 18.0));
            widgets::vgradient(&p, fade, pal.mica, pal.with_alpha(pal.mica, 0.0));
        }
    }

    // ---------- thin scrollbar ----------
    if max_scroll > 0.0 {
        let track = Rect::from_min_max(Pos2::new(scroll_rect.right() - 12.0, scroll_rect.top()), scroll_rect.max);
        let track_h = track.height();
        let thumb_h = (viewport_h / total_content_h * track_h).max(24.0).min(track_h);
        let thumb_y = track.top() + cu.scroll / max_scroll * (track_h - thumb_h);
        let hovered = ui.rect_contains_pointer(track) && cu.dialog.is_none();
        let resp = ui.interact(track, Id::new("cfg-scrollbar"), if cu.dialog.is_some() { Sense::hover() } else { Sense::click_and_drag() });
        if resp.clicked() {
            let py = ui.input(|i| i.pointer.interact_pos()).map(|p| p.y).unwrap_or(0.0);
            if py < thumb_y {
                cu.scroll = (cu.scroll - viewport_h * 0.9).clamp(0.0, max_scroll);
            } else if py > thumb_y + thumb_h {
                cu.scroll = (cu.scroll + viewport_h * 0.9).clamp(0.0, max_scroll);
            }
        }
        if resp.drag_started() {
            let py = ui.input(|i| i.pointer.interact_pos()).map(|p| p.y).unwrap_or(0.0);
            cu.scroll_drag = Some((cu.scroll, py));
        }
        if resp.dragged() {
            if let Some((s0, y0d)) = cu.scroll_drag {
                let py = ui.input(|i| i.pointer.interact_pos()).map(|p| p.y).unwrap_or(y0d);
                cu.scroll = (s0 + (py - y0d) * max_scroll / (track_h - thumb_h).max(1.0)).clamp(0.0, max_scroll);
            }
        }
        if resp.drag_stopped() {
            cu.scroll_drag = None;
            cu.scroll_show_until = Some(now + std::time::Duration::from_secs(1));
        }
        let show = hovered || cu.scroll_show_until.map(|t| now < t).unwrap_or(false) || cu.scroll_drag.is_some();
        let alpha = if show { 0.62 } else { 0.42 };
        let vis = Rect::from_min_size(Pos2::new(track.center().x - 2.0, thumb_y), Vec2::new(4.0, thumb_h));
        p.rect_filled(vis, Rounding::same(2.0), Color32::from_rgba_unmultiplied(128, 128, 128, (alpha * 255.0) as u8));
    }

    // ---------- footer ----------
    let footer_bg = if pal.dark { pal.mica } else { mix(pal.mica, pal.layer, 0.12) };
    p.rect_filled(footer_rect, Rounding::same(0.0), footer_bg);
    p.line_segment([Pos2::new(footer_rect.left(), footer_rect.top() + 0.5), Pos2::new(footer_rect.right(), footer_rect.top() + 0.5)], Stroke::new(1.0, pal.divider));
    let fy = footer_rect.center().y - 16.0;
    let mut fx = win.left() + 22.0;
    let reset_w = widgets::button_size(ui, "恢复默认", 13.5, 84.0, 14.0, 32.0).x;
    let r_reset = Rect::from_min_size(Pos2::new(fx, fy), Vec2::new(reset_w, 32.0));
    if widgets::button(ui, r_reset, Id::new("cfg-reset"), "恢复默认", BtnKind::Secondary, true, pal, 13.5).clicked() && cu.dialog.is_none() {
        cu.dialog = Some(DialogKind::Reset);
    }
    fx += reset_w + 8.0;
    let dirty = cu.dirty();
    if dirty {
        let cw = widgets::layout_width(ui, "未保存", regular(11.0)) + 14.0;
        let cr = Rect::from_min_size(Pos2::new(fx, footer_rect.center().y - 9.0), Vec2::new(cw, 18.0));
        let accent14 = pal.with_alpha(pal.accent, 0.14);
        let accent22 = pal.with_alpha(pal.accent, 0.22);
        p.rect(cr, Rounding::same(9.0), accent14, Stroke::new(1.0, accent22));
        p.text(cr.center(), Align2::CENTER_CENTER, "未保存", regular(11.0), pal.accent);
    }
    let save_w = widgets::button_size(ui, "保存", 13.5, 84.0, 14.0, 32.0).x;
    let cancel_w = widgets::button_size(ui, "取消", 13.5, 84.0, 14.0, 32.0).x;
    let r_save = Rect::from_min_size(Pos2::new(footer_rect.right() - 22.0 - save_w, fy), Vec2::new(save_w, 32.0));
    let r_cancel = Rect::from_min_size(Pos2::new(r_save.left() - 8.0 - cancel_w, fy), Vec2::new(cancel_w, 32.0));
    if widgets::button(ui, r_cancel, Id::new("cfg-cancel"), "取消", BtnKind::Secondary, true, pal, 13.5).clicked() && cu.dialog.is_none() {
        if dirty {
            cu.dialog = Some(DialogKind::CancelUnsaved);
        } else {
            action = ConfigAction::Cancel;
        }
    }
    if widgets::button(ui, r_save, Id::new("cfg-save"), "保存", BtnKind::Primary, dirty, pal, 13.5).clicked() && dirty && cu.dialog.is_none() {
        let cfg = cu.current_cfg();
        match config::validate(&cfg) {
            Ok(()) => {
                cu.error = None;
                action = ConfigAction::Save(cfg);
            }
            Err((k, msg)) => {
                let visible = matches!(
                    k,
                    "host" | "port" | "bucket" | "accessKey" | "secretKey" | "region" | "prefix" | "caFile" | "pathStyle" | "theme" | "user" | "dir" | "exe" | "path" | "proto"
                );
                if visible {
                    cu.error = Some((k.to_string(), msg));
                    cu.focus_key = Some(k.to_string());
                } else {
                    cu.toast(msg, false);
                }
            }
        }
    }
    if pending_action != ConfigAction::None {
        action = pending_action;
    }

    // Enter in inputs saves (when dirty & valid)
    if cu.dialog.is_none() && ui.input(|i| i.key_pressed(egui::Key::Enter)) && dirty {
        let cfg = cu.current_cfg();
        match config::validate(&cfg) {
            Ok(()) => {
                cu.error = None;
                action = ConfigAction::Save(cfg);
            }
            Err((k, msg)) => {
                cu.error = Some((k.to_string(), msg));
                cu.focus_key = Some(k.to_string());
            }
        }
    }
    // Esc
    if cu.dialog.is_none() && ui.input(|i| i.key_pressed(egui::Key::Escape)) && cu.open_combo.is_none() {
        if dirty {
            cu.dialog = Some(DialogKind::CancelUnsaved);
        } else {
            action = ConfigAction::Cancel;
        }
    }

    // ---------- combo popup ----------
    if let Some(open_key) = cu.open_combo.clone() {
        if let Some(cr) = combo_rects.iter().find(|c| c.key == open_key) {
            let opts = cr.options.clone();
            let rect_ref = cr.rect;
            let w = rect_ref.width().max(120.0);
            let item_h = 30.0f32;
            let ph = opts.len() as f32 * item_h + 8.0;
            let popup_pos = if rect_ref.bottom() + 2.0 + ph <= win.bottom() - 4.0 {
                Pos2::new(rect_ref.left(), rect_ref.bottom() + 2.0)
            } else {
                Pos2::new(rect_ref.left(), (rect_ref.top() - 2.0 - ph).max(win.top() + 4.0))
            };
            let mut chosen: Option<String> = None;
            let ctx = ui.ctx().clone();
            let current_val = select_value(&open_key, cu);
            let area = egui::Area::new(Id::new("combo-popup"))
                .order(egui::Order::Foreground)
                .fixed_pos(popup_pos)
                .show(&ctx, |ui| {
                    let (rect, _) = ui.allocate_exact_size(Vec2::new(w, ph), Sense::hover());
                    let p = ui.painter();
                    p.rect_filled(rect.translate(Vec2::new(0.0, 2.0)), Rounding::same(4.0), Color32::from_rgba_unmultiplied(0, 0, 0, 40));
                    p.rect(rect, Rounding::same(4.0), pal.layer, Stroke::new(1.0, pal.card_stroke));
                    let mut yy = rect.top() + 4.0;
                    for (i, (v, l)) in opts.iter().enumerate() {
                        let item = Rect::from_min_size(Pos2::new(rect.left() + 4.0, yy), Vec2::new(w - 8.0, item_h));
                        let resp = ui.interact(item, Id::new(("combo-opt", open_key.as_str(), i)), Sense::click());
                        if resp.hovered() {
                            p.rect_filled(item, Rounding::same(4.0), pal.fill_hover);
                        }
                        let col = if *v == current_val { pal.accent } else { pal.text };
                        p.text(Pos2::new(item.left() + 8.0, item.center().y), Align2::LEFT_CENTER, *l, regular(12.5), col);
                        if resp.clicked() {
                            chosen = Some(v.to_string());
                        }
                        yy += item_h;
                    }
                });
            let popup_rect = area.response.rect;
            let click = ui.input(|i| if i.pointer.any_click() { i.pointer.interact_pos() } else { None });
            if let Some(cp) = click {
                if !popup_rect.contains(cp) && !rect_ref.contains(cp) {
                    cu.open_combo = None;
                }
            }
            if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                cu.open_combo = None;
            }
            if let Some(v) = chosen {
                apply_select(&open_key, &v, &mut cu.form, &mut cu.port_text);
                cu.open_combo = None;
                // reset row errors that no longer apply? keep until next save except port handled live
            }
        }
    }

    // ---------- toast ----------
    if let Some((msg, t0, ok)) = cu.toast.clone() {
        let el = now.duration_since(t0).as_secs_f32();
        if el < 1.9 {
            let alpha = if el > 1.72 { ((1.9 - el) / 0.18).clamp(0.0, 1.0) } else { 1.0 };
            let font = regular(12.5);
            let tw = widgets::layout_width(ui, &msg, font.clone());
            let h = 34.0f32;
            let w = tw + 14.0 + 13.0 + 14.0 + 8.0 + 8.0;
            let slide = if anim_mod && el < 0.18 { (1.0 - el / 0.18) * 10.0 } else { 0.0 };
            let tr = Rect::from_min_size(Pos2::new(win.center().x - w / 2.0, win.bottom() - 62.0 - h + slide), Vec2::new(w, h));
            widgets::shadow_rect(&p, tr, 6, 0.35 * alpha);
            p.rect(tr, Rounding::same(6.0), widgets::fade_alpha(pal.layer, alpha), Stroke::new(1.0, widgets::fade_alpha(pal.card_stroke, alpha)));
            let ir = Rect::from_min_size(Pos2::new(tr.left() + 13.0, tr.center().y - 7.0), Vec2::splat(14.0));
            icons.paint(&p, if ok { "check" } else { "cross" }, ir, widgets::fade_alpha(if ok { pal.success } else { pal.critical }, alpha));
            p.text(Pos2::new(ir.right() + 8.0, tr.center().y), Align2::LEFT_CENTER, &msg, font, widgets::fade_alpha(pal.text, alpha));
        }
    }

    // ---------- dialog ----------
    if let Some(kind) = cu.dialog {
        let modal_alpha = if pal.dark { 0.46 } else { 0.28 };
        // scrim via foreground area to capture clicks above everything
        let ctx = ui.ctx().clone();
        let scrim_resp = egui::Area::new(Id::new("cfg-dlg-scrim"))
            .order(egui::Order::Foreground)
            .fixed_pos(win.min)
            .show(&ctx, |ui| {
                let (r, resp) = ui.allocate_exact_size(win.size(), Sense::click());
                ui.painter().rect_filled(r, Rounding::same(0.0), Color32::from_rgba_unmultiplied(0, 0, 0, (modal_alpha * 255.0) as u8));
                resp
            })
            .inner;
        if scrim_resp.clicked() {
            cu.dialog = None;
        }
        let (title, body, ok_text) = match kind {
            DialogKind::Reset => ("恢复默认设置？", "服务器地址、下载目录与启动选项将恢复为初始值，确认后仍需保存才会生效。", "恢复默认"),
            DialogKind::CancelUnsaved => ("放弃未保存的更改？", "已修改的设置不会被保存，窗口关闭后仍为上次保存的配置。", "放弃更改"),
        };
        let dw = 360.0f32.min(win.width() - 48.0);
        let body_galley = ui.painter().layout(body.to_string(), regular(12.5), pal.text2, dw - 40.0);
        let dh = 20.0 + 22.0 + 8.0 + body_galley.size().y + 18.0 + 32.0 + 16.0;
        let dr = Rect::from_center_size(win.center(), Vec2::new(dw, dh));
        let mut dlg_action: Option<DialogKind> = None;
        let mut cancel_clicked = false;
        let area = egui::Area::new(Id::new("cfg-dlg"))
            .order(egui::Order::Foreground)
            .fixed_pos(dr.min)
            .show(&ctx, |ui| {
                let (rect, _) = ui.allocate_exact_size(dr.size(), Sense::hover());
                let p = ui.painter();
                widgets::shadow_rect(p, rect, 8, if pal.dark { 0.9 } else { 0.55 });
                p.rect_filled(rect, Rounding::same(8.0), pal.mica);
                // noise overlay inside dialog
                let uv = Rect::from_min_max(Pos2::new(0.0, 0.0), Pos2::new(1.0, 1.0));
                let _ = uv;
                p.rect_stroke(rect, Rounding::same(8.0), Stroke::new(1.0, pal.card_stroke));
                p.text(Pos2::new(rect.left() + 20.0, rect.top() + 20.0), Align2::LEFT_TOP, title, semibold(17.0), pal.text);
                p.galley(Pos2::new(rect.left() + 20.0, rect.top() + 20.0 + 22.0 + 8.0), body_galley, pal.text2);
                let by = rect.bottom() - 16.0 - 32.0;
                let bw1 = 76.0f32.max(widgets::button_size(ui, "取消", 13.5, 76.0, 14.0, 32.0).x);
                let bw2 = 76.0f32.max(widgets::button_size(ui, ok_text, 13.5, 76.0, 14.0, 32.0).x);
                let r_ok = Rect::from_min_size(Pos2::new(rect.right() - 20.0 - bw2, by), Vec2::new(bw2, 32.0));
                let r_no = Rect::from_min_size(Pos2::new(r_ok.left() - 8.0 - bw1, by), Vec2::new(bw1, 32.0));
                // secondary inside dialog uses layer background
                p.rect_filled(r_no, Rounding::same(4.0), pal.layer);
                p.rect_stroke(r_no, Rounding::same(4.0), Stroke::new(1.0, pal.btn_border));
                p.text(r_no.center(), Align2::CENTER_CENTER, "取消", regular(13.5), pal.text);
                let resp_no = ui.interact(r_no, Id::new("cfg-dlg-no"), Sense::click());
                if resp_no.clicked() {
                    cancel_clicked = true;
                }
                if widgets::button(ui, r_ok, Id::new("cfg-dlg-ok"), ok_text, BtnKind::Primary, true, pal, 13.5).clicked() {
                    dlg_action = Some(kind);
                }
            });
        let _ = area.response.rect;
        if cancel_clicked || ui.input(|i| i.key_pressed(egui::Key::Escape)) {
            cu.dialog = None;
        }
        if let Some(k) = dlg_action {
            cu.dialog = None;
            match k {
                DialogKind::Reset => {
                    let d = Config::default();
                    let old_saved = cu.saved_json.clone();
                    cu.reload(d);
                    cu.saved_json = old_saved;
                    cu.port_text = cu.form.port.to_string();
                    cu.toast("已填入默认值，保存后生效", true);
                }
                DialogKind::CancelUnsaved => {
                    action = ConfigAction::Cancel;
                }
            }
        }
    }

    let _ = (time, icons, anim_mod);
    action
}

// ----- field accessors -----
fn field_bool_get(c: &Config, key: &str) -> bool {
    match key {
        "noUpdateRun" => c.no_update_run,
        "autoLaunch" => c.auto_launch,
        "autoClose" => c.auto_close,
        "auth" => c.auth,
        "verify" => c.verify,
        "autoCheck" => c.auto_check,
        "promptReboot" => c.prompt_reboot,
        _ => false,
    }
}
fn field_bool_set(c: &mut Config, key: &str, v: bool) {
    match key {
        "noUpdateRun" => c.no_update_run = v,
        "autoLaunch" => c.auto_launch = v,
        "autoClose" => c.auto_close = v,
        "auth" => c.auth = v,
        "verify" => c.verify = v,
        "autoCheck" => c.auto_check = v,
        "promptReboot" => c.prompt_reboot = v,
        _ => {}
    }
}
fn field_text_mut<'a>(c: &'a mut Config, key: &str) -> &'a mut String {
    match key {
        "host" => &mut c.host,
        "path" => &mut c.path,
        "proto" => &mut c.proto,
        "user" => &mut c.user,
        "pass" => &mut c.pass,
        "bucket" => &mut c.bucket,
        "region" => &mut c.region,
        "prefix" => &mut c.prefix,
        "accessKey" => &mut c.access_key,
        "secretKey" => &mut c.secret_key,
        "caFile" => &mut c.ca_file,
        "dir" => &mut c.dir,
        "exe" => &mut c.exe,
        _ => &mut c.host,
    }
}


#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn config_ui_switch_type_keeps_independent_profiles() {
        let mut cu = ConfigUi::new(Config::default());
        cu.form.host = "dav.local".into();
        cu.port_text = "8090".into();
        cu.form.port = 8090;
        cu.form.proto = "http".into();
        cu.form.path = "/dav".into();
        cu.form.auth = true;
        cu.form.user = "u".into();
        cu.form.pass = "p".into();

        apply_select("serverType", "s3", &mut cu.form, &mut cu.port_text);
        // S3 默认按 MinIO：HTTP 9000
        assert_eq!(cu.port_text, "9000");
        assert_eq!(cu.form.port, 9000);
        assert_eq!(cu.form.proto, "http");
        assert!(!cu.form.auth);
        cu.form.host = "minio.local".into();
        cu.port_text = "9001".into();
        cu.form.port = 9001;
        cu.form.proto = "https".into();
        cu.form.bucket = "bkt".into();
        cu.form.access_key = "ak".into();
        cu.form.secret_key = "sk".into();
        cu.form.path_style = false;

        apply_select("serverType", "webdav", &mut cu.form, &mut cu.port_text);
        assert_eq!(cu.form.host, "dav.local");
        assert_eq!(cu.port_text, "8090");
        assert_eq!(cu.form.path, "/dav");
        assert!(cu.form.auth);
        assert_eq!(cu.form.user, "u");
        assert_eq!(cu.form.pass, "p");

        apply_select("serverType", "s3", &mut cu.form, &mut cu.port_text);
        assert_eq!(cu.form.host, "minio.local");
        assert_eq!(cu.port_text, "9001");
        assert_eq!(cu.form.proto, "https");
        assert_eq!(cu.form.bucket, "bkt");
        assert_eq!(cu.form.access_key, "ak");
        assert!(!cu.form.path_style);

        let saved = serde_json::to_string(&cu.current_cfg()).unwrap();
        let parsed = crate::config::parse_config_str(&saved).unwrap();
        assert_eq!(parsed.server_type, "s3");
        assert_eq!(parsed.host, "minio.local");
        assert_eq!(parsed.webdav.host, "dav.local");
        assert_eq!(parsed.webdav.path, "/dav");
    }
}
