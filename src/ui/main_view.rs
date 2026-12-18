use crate::state::{AppState, FileState, Stage};
use crate::ui::fonts::{mono, regular, semibold};
use crate::ui::icons::Icons;
use crate::ui::palette::Palette;
use crate::ui::widgets::{self, arc, BtnKind};
use crate::util;
use eframe::egui::{self, Align2, Color32, Rounding, Id, Pos2, Rect, Sense, Stroke, Ui, Vec2};
use std::time::Instant;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum MainAction {
    None,
    Start,
    Pause,
    Resume,
    CancelRequest,
    Run,
    KeepDialog,
    ConfirmCancel,
    NeedCloseContinue,
    NeedCloseCancel,
    ToggleLog,
    #[allow(dead_code)]
    Close,
}

/// 更新文件列表显示顺序：未完成的行在前，已完成（Done）的行排到最后；组内保持原顺序。
pub fn done_last_order(states: &[FileState]) -> Vec<usize> {
    let mut order: Vec<usize> = (0..states.len()).filter(|&i| states[i] != FileState::Done).collect();
    order.extend((0..states.len()).filter(|&i| states[i] == FileState::Done));
    order
}

pub fn render(ui: &mut Ui, win: Rect, st: &mut AppState, pal: &Palette, icons: &Icons) -> MainAction {
    let mut action = MainAction::None;
    let p = ui.painter().clone();
    let now = Instant::now();
    let time = ui.input(|i| i.time) as f32;
    let animations = crate::platform::animations_enabled();
    let modal = st.ask_cancel || st.need_close.is_some();

    let x = win.left() + 24.0;
    let content_w = win.width() - 48.0;
    let mut y = win.top() + 32.0 + 14.0;

    // ---------- Stage copy ----------
    let done_visual = matches!(st.stage, Stage::Done | Stage::Launching | Stage::Launched | Stage::LaunchFailed);
    let (title, page_sub, status_main, status_sub): (String, String, String, String) = match st.stage {
        Stage::Ready => (
            "有可用更新".into(),
            format!("检测到 {} 个文件需要更新，共 {}，确认后开始下载。", st.files.len(), util::fmt_mb(st.total)),
            "待确认".into(),
            "点击“开始更新”以下载更新文件".into(),
        ),
        Stage::Connecting => (
            "正在更新".into(),
            "更新完成后将自动启动程序。".into(),
            "正在准备更新…".into(),
            "正在连接更新服务器".into(),
        ),
        Stage::Downloading => (
            "正在更新".into(),
            "更新完成后将自动启动程序。".into(),
            "正在下载更新…".into(),
            st.current_file.clone().unwrap_or_else(|| "正在下载更新文件".into()),
        ),
        Stage::Paused => (
            "正在更新".into(),
            "更新完成后将自动启动程序。".into(),
            "已暂停".into(),
            "点击“继续”恢复下载".into(),
        ),
        Stage::Cancelled => (
            "更新已取消".into(),
            "已完成的文件已保留，可重新开始更新。".into(),
            "已取消".into(),
            "更新已取消，已完成的文件已保留".into(),
        ),
        Stage::Done => (
            "更新完成".into(),
            "所有更新文件已下载完成，准备启动程序。".into(),
            "更新完成".into(),
            "全部文件已下载完成".into(),
        ),
        Stage::Launching => (
            "更新完成".into(),
            "所有更新文件已下载完成，准备启动程序。".into(),
            "正在启动程序…".into(),
            "正在启动程序".into(),
        ),
        Stage::Launched => (
            "更新完成".into(),
            "所有更新文件已下载完成，准备启动程序。".into(),
            "已启动".into(),
            "程序已启动".into(),
        ),
        Stage::LaunchFailed => (
            "更新完成".into(),
            "所有更新文件已下载完成，准备启动程序。".into(),
            "启动失败".into(),
            "无法启动程序，可重试".into(),
        ),
        _ => ("正在更新".into(), String::new(), String::new(), String::new()),
    };

    // ---------- Page title + subtitle ----------
    y += 4.0;
    let title_font = semibold(28.0);
    p.text(Pos2::new(x, y), Align2::LEFT_TOP, &title, title_font, pal.text);
    y += 36.0 + 2.0;
    widgets::fit_text(ui, &page_sub, regular(14.0), pal.text2, Rect::from_min_size(Pos2::new(x, y), Vec2::new(content_w, 20.0)), Align2::LEFT_CENTER);
    y += 20.0 + 16.0;

    // ---------- Hero ----------
    let hero_y = y;
    let ring_size = 100.0f32;
    let ring_rect = Rect::from_min_size(Pos2::new(x, hero_y + 4.0), Vec2::splat(ring_size));
    let center = ring_rect.center();
    let radius = 46.5f32;
    let ratio_target = if done_visual { 1.0 } else { st.progress_ratio() };
    let ratio = ui.ctx().animate_value_with_time(Id::new("main-ring"), ratio_target, 0.18);
    p.circle_stroke(center, radius, Stroke::new(3.5, pal.divider));
    if done_visual {
        p.circle_stroke(center, radius, Stroke::new(3.5, pal.success));
        let scale = if animations { ui.ctx().animate_value_with_time(Id::new("ring-check-scale"), 1.0, 0.24).clamp(0.7, 1.0) } else { 1.0 };
        let sz = 36.0 * scale;
        let ir = Rect::from_center_size(center, Vec2::splat(sz));
        icons.paint(&p, "check", ir, pal.success);
    } else {
        if ratio > 0.001 {
            let col = match st.stage {
                Stage::Paused | Stage::Cancelled => pal.text3,
                _ => pal.accent,
            };
            let a0 = -std::f32::consts::FRAC_PI_2;
            arc(&p, center, radius, a0, a0 + std::f32::consts::TAU * ratio, col, 3.5);
        }
        let pct = format!("{}%", (ratio * 100.0).round() as i32);
        p.text(center, Align2::CENTER_CENTER, pct, semibold(26.0), pal.text);
    }

    let info_x = x + ring_size + 24.0;
    let info_w = content_w - ring_size - 24.0;
    let dot_color = match st.stage {
        Stage::Cancelled => pal.text3,
        Stage::Done | Stage::Launching | Stage::Launched | Stage::LaunchFailed => pal.success,
        Stage::Paused => pal.accent,
        _ => pal.accent,
    };
    let pulse_on = animations && !matches!(st.stage, Stage::Paused | Stage::Done | Stage::Cancelled | Stage::Launching | Stage::Launched | Stage::LaunchFailed);
    let dot_alpha = if pulse_on { 0.675 + 0.325 * ((time * std::f32::consts::TAU / 1.5).cos()) } else { 1.0 };
    // cos at t=0 is 1 -> opacity 1, cycles 1 -> .35
    let dot_rect = Rect::from_min_size(Pos2::new(info_x, hero_y + 4.0 + 5.0), Vec2::splat(8.0));
    p.circle_filled(dot_rect.center(), 4.0, widgets::fade_alpha(dot_color, dot_alpha));
    let main_rect = Rect::from_min_size(Pos2::new(info_x + 16.0, hero_y + 4.0), Vec2::new(info_w - 16.0, 19.0));
    widgets::fit_text(ui, &status_main, semibold(14.0), pal.text, main_rect, Align2::LEFT_CENTER);
    let sub_rect = Rect::from_min_size(Pos2::new(info_x, hero_y + 4.0 + 24.0), Vec2::new(info_w, 16.0));
    widgets::fit_text(ui, &status_sub, regular(12.0), pal.text2, sub_rect, Align2::LEFT_CENTER);

    // meta grid
    let gy = hero_y + 4.0 + 24.0 + 16.0 + 14.0;
    let down_txt = format!("{} / {}", util::fmt_mb(st.done_bytes), util::fmt_mb(st.total));
    p.text(Pos2::new(info_x, gy), Align2::LEFT_TOP, "已下载", regular(12.0), pal.text3);
    let kw = widgets::layout_width(ui, "已下载", regular(12.0)) + 8.0;
    widgets::fit_text(ui, &down_txt, regular(12.0), pal.text2, Rect::from_min_size(Pos2::new(info_x + kw, gy), Vec2::new(info_w - kw, 16.0)), Align2::LEFT_CENTER);
    let gy2 = gy + 16.0 + 5.0;
    let col_w = (info_w - 20.0) / 2.0;
    let speed_txt = if st.stage == Stage::Paused || st.stage == Stage::Ready || done_visual || st.stage == Stage::Cancelled {
        "—".to_string()
    } else if st.speed > 0.0 {
        format!("{:.1} MB/s", st.speed / (1024.0 * 1024.0))
    } else {
        "—".to_string()
    };
    let eta_txt = if matches!(st.stage, Stage::Ready | Stage::Paused | Stage::Cancelled) || done_visual {
        "—".to_string()
    } else {
        match st.eta {
            Some(e) => util::fmt_dur(e),
            None => "计算中…".to_string(),
        }
    };
    for (i, (k, v)) in [("速度", speed_txt.as_str()), ("剩余时间", eta_txt.as_str())].iter().enumerate() {
        let cx = info_x + i as f32 * (col_w + 20.0);
        p.text(Pos2::new(cx, gy2), Align2::LEFT_TOP, *k, regular(12.0), pal.text3);
        let kk = widgets::layout_width(ui, k, regular(12.0)) + 8.0;
        widgets::fit_text(ui, v, regular(12.0), pal.text2, Rect::from_min_size(Pos2::new(cx + kk, gy2), Vec2::new(col_w - kk, 16.0)), Align2::LEFT_CENTER);
    }

    y = hero_y + 4.0 + 100.0 + 18.0;

    // ---------- List card ----------
    let viewport_h = win.height();
    let list_max = if viewport_h < 660.0 { 240.0f32.min(viewport_h * 0.32) } else { 320.0f32.min(viewport_h * 0.40) };
    // compute log panel height first (affects available list height)
    let log_panel_h = if st.log_open { (st.logs.len() as f32 * 17.0 + 16.0).clamp(34.0, 116.0) } else { 0.0 };
    let extra_log = if st.log_open { log_panel_h + 6.0 } else { 0.0 };
    let list_h = (list_max - extra_log).max(80.0);
    let head_h = 37.0;
    let card_h = head_h + list_h;
    let card_rect = Rect::from_min_size(Pos2::new(x, y), Vec2::new(content_w, card_h));
    p.rect(card_rect, Rounding::same(4.0), pal.layer, Stroke::new(1.0, pal.card_stroke));
    // list head
    let head_rect = Rect::from_min_size(card_rect.min, Vec2::new(content_w, head_h));
    p.text(Pos2::new(head_rect.left() + 14.0, head_rect.center().y), Align2::LEFT_CENTER, "更新文件", semibold(12.0), pal.text2);
    let cnt = format!("{} / {}", st.files_done, st.files.len());
    p.text(Pos2::new(head_rect.right() - 14.0, head_rect.center().y), Align2::RIGHT_CENTER, cnt, regular(12.0), pal.text3);
    p.line_segment([Pos2::new(head_rect.left(), head_rect.bottom() - 0.5), Pos2::new(head_rect.right(), head_rect.bottom() - 0.5)], Stroke::new(1.0, pal.divider));

    let list_rect = Rect::from_min_max(Pos2::new(card_rect.left() + 1.0, head_rect.bottom()), Pos2::new(card_rect.right() - 1.0, card_rect.bottom() - 1.0));
    let row_h = 66.0f32;
    let content_h = st.files.len() as f32 * row_h;
    let max_scroll = (content_h - list_h).max(0.0);
    // wheel scroll
    let hovered_list = ui.rect_contains_pointer(list_rect);
    if hovered_list && !modal {
        let scroll_delta = ui.input(|i| i.smooth_scroll_delta.y);
        if scroll_delta.abs() > 0.01 {
            st.list_scroll = (st.list_scroll - scroll_delta).clamp(0.0, max_scroll);
            st.list_scroll_show_until = Some(now + std::time::Duration::from_secs(1));
        }
    }
    st.list_scroll = st.list_scroll.clamp(0.0, max_scroll);

    // Draw rows clipped
    let clip_p = ui.painter().with_clip_rect(list_rect);
    let row_x = list_rect.left();
    let row_w = list_rect.width();
    // 显示顺序：未完成（等待/下载/暂停/失败）在上，已完成的行统一排到列表最下边，组内保持原顺序
    let states: Vec<FileState> = st.files.iter().map(|f| f.state).collect();
    let order = done_last_order(&states);
    for (pos, &idx) in order.iter().enumerate() {
        let f = &st.files[idx];
        let ry = list_rect.top() + pos as f32 * row_h - st.list_scroll;
        if ry + row_h < list_rect.top() - 2.0 || ry > list_rect.bottom() + 2.0 {
            continue;
        }
        let rr = Rect::from_min_size(Pos2::new(row_x, ry), Vec2::new(row_w, row_h));
        // done glow
        if f.state == FileState::Done {
            if let Some(dt) = f.done_at {
                let el = now.duration_since(dt).as_secs_f32();
                if el < 0.9 && animations {
                    let a = (1.0 - el / 0.9) * 0.14;
                    clip_p.rect_filled(rr, Rounding::same(0.0), widgets::fade_alpha(pal.success, a));
                }
            }
        }
        if pos + 1 < order.len() {
            clip_p.line_segment([Pos2::new(rr.left(), rr.bottom() - 0.5), Pos2::new(rr.right(), rr.bottom() - 0.5)], Stroke::new(1.0, pal.divider));
        }
        // icon
        let icon_center = Pos2::new(rr.left() + 14.0 + 8.0, rr.center().y);
        match f.state {
            FileState::Wait => {
                let ir = Rect::from_center_size(icon_center, Vec2::splat(13.0));
                icons.paint(&clip_p, "circle", ir, pal.text3);
            }
            FileState::Down => {
                let a = if animations { 0.75 + 0.25 * ((time * std::f32::consts::TAU / 1.6).cos()) } else { 1.0 };
                let ir = Rect::from_center_size(icon_center, Vec2::splat(16.0));
                icons.paint(&clip_p, "arrow", ir, widgets::fade_alpha(pal.accent, a));
            }
            FileState::Hold => {
                let ir = Rect::from_center_size(icon_center, Vec2::splat(16.0));
                icons.paint(&clip_p, "pause", ir, pal.text2);
            }
            FileState::Done => {
                let ir = Rect::from_center_size(icon_center, Vec2::splat(16.0));
                icons.paint(&clip_p, "check", ir, pal.success);
            }
            FileState::Fail => {
                let ir = Rect::from_center_size(icon_center, Vec2::splat(16.0));
                icons.paint(&clip_p, "cross", ir, pal.critical);
            }
        }
        let body_x = rr.left() + 14.0 + 16.0 + 12.0;
        let size_font = regular(12.0);
        let size_txt = util::fmt_mb(f.size);
        let size_w = widgets::layout_width(ui, &size_txt, size_font.clone()).min(110.0);
        let size_rect = Rect::from_min_size(Pos2::new(rr.right() - 14.0 - size_w, rr.center().y - 8.0), Vec2::new(size_w, 16.0));
        clip_p.text(Pos2::new(size_rect.right(), size_rect.center().y), Align2::RIGHT_CENTER, &size_txt, size_font, pal.text3);
        let body_right = size_rect.left() - 12.0;
        let body_w = (body_right - body_x).max(10.0);
        let name_rect = Rect::from_min_size(Pos2::new(body_x, rr.top() + 10.0), Vec2::new(body_w, 18.0));
        let name_font = regular(14.0);
        let name_shown = util::truncate_to_width(ui, &f.name, name_font.clone(), name_rect.width());
        clip_p.text(Pos2::new(name_rect.left(), name_rect.top()), Align2::LEFT_TOP, name_shown, name_font, pal.text);
        let pct = if f.size > 0 { (f.done as f64 / f.size as f64 * 100.0).min(100.0) as f32 } else { 0.0 };
        let stat = match f.state {
            FileState::Wait => "等待中".to_string(),
            FileState::Down => format!("正在下载 · {}%", pct.round() as i32),
            FileState::Hold => format!("已暂停 · {}%", pct.round() as i32),
            FileState::Done => "已完成".to_string(),
            FileState::Fail => "失败".to_string(),
        };
        let stat_rect = Rect::from_min_size(Pos2::new(body_x, rr.top() + 10.0 + 18.0 + 1.0), Vec2::new(body_w, 16.0));
        clip_p.text(Pos2::new(stat_rect.left(), stat_rect.top() + 8.0), Align2::LEFT_CENTER, &stat, regular(12.0), pal.text3);
        // progress bar
        if matches!(f.state, FileState::Down | FileState::Hold) {
            let bar_y = rr.top() + 10.0 + 18.0 + 1.0 + 16.0 + 7.0;
            let bar = Rect::from_min_size(Pos2::new(body_x, bar_y), Vec2::new(body_w, 3.0));
            clip_p.rect_filled(bar, Rounding::same(3.0), pal.divider);
            if pct > 0.0 {
                let fill = Rect::from_min_size(bar.min, Vec2::new(bar.width() * pct / 100.0, 3.0));
                clip_p.rect_filled(fill, Rounding::same(3.0), pal.accent);
            }
        }
    }

    // fades if scrollable
    if max_scroll > 0.0 {
        if st.list_scroll > 1.0 {
            let fade = Rect::from_min_size(list_rect.min, Vec2::new(list_rect.width(), 16.0));
            widgets::vgradient(&p, fade, pal.with_alpha(pal.layer, 0.0), pal.layer);
        }
        if st.list_scroll < max_scroll - 1.0 {
            let fade = Rect::from_min_size(Pos2::new(list_rect.left(), list_rect.bottom() - 18.0), Vec2::new(list_rect.width(), 18.0));
            widgets::vgradient(&p, fade, pal.with_alpha(pal.layer, 0.0), pal.layer);
        }
    }

    // overlay scrollbar
    if max_scroll > 0.0 && list_h > 20.0 {
        let track = Rect::from_min_max(Pos2::new(list_rect.right() - 12.0, list_rect.top() + 4.0), Pos2::new(list_rect.right(), list_rect.bottom() - 4.0));
        let track_h = track.height();
        let thumb_h = (list_h / content_h * track_h).max(20.0).min(track_h);
        let thumb_y = track.top() + if max_scroll > 0.0 { st.list_scroll / max_scroll * (track_h - thumb_h) } else { 0.0 };
        let hovered_track = !modal && ui.rect_contains_pointer(track);
        let show = hovered_track || st.list_scroll_show_until.map(|t| now < t).unwrap_or(false);
        let hot = hovered_track || st.list_scroll_drag.is_some();
        let sb_resp = ui.interact(track, Id::new("list-scrollbar"), if modal { Sense::hover() } else { Sense::click_and_drag() });
        if sb_resp.clicked() && !modal {
            let py = ui.input(|i| i.pointer.interact_pos()).map(|p| p.y).unwrap_or(0.0);
            if py < thumb_y {
                st.list_scroll = (st.list_scroll - list_h * 0.9).clamp(0.0, max_scroll);
            } else if py > thumb_y + thumb_h {
                st.list_scroll = (st.list_scroll + list_h * 0.9).clamp(0.0, max_scroll);
            }
            st.list_scroll_show_until = Some(now + std::time::Duration::from_secs(1));
        }
        if sb_resp.drag_started() {
            let py = ui.input(|i| i.pointer.interact_pos()).map(|p| p.y).unwrap_or(0.0);
            st.list_scroll_drag = Some((st.list_scroll, py));
        }
        if sb_resp.dragged() {
            if let Some((s0, y0)) = st.list_scroll_drag {
                let py = ui.input(|i| i.pointer.interact_pos()).map(|p| p.y).unwrap_or(y0);
                let ratio = max_scroll / (track_h - thumb_h).max(1.0);
                st.list_scroll = (s0 + (py - y0) * ratio).clamp(0.0, max_scroll);
            }
        }
        if sb_resp.drag_stopped() {
            st.list_scroll_drag = None;
            st.list_scroll_show_until = Some(now + std::time::Duration::from_secs(1));
        }
        let vis_w = if hot { 6.0 } else { 4.0 };
        let opacity = if hot { 1.0 } else if show { 0.92 } else { 0.32 };
        let color = if hot { pal.text3 } else { pal.ctrl_border_hov };
        let thumb = Rect::from_min_size(Pos2::new(track.right() - vis_w, thumb_y), Vec2::new(vis_w, thumb_h));
        p.rect_filled(thumb, Rounding::same(4.0), widgets::fade_alpha(color, opacity));
    }

    y = card_rect.bottom();

    // ---------- Details / log toggle ----------
    y += 12.0;
    let log_label = if st.log_open { "隐藏详细信息" } else { "显示详细信息" };
    let link_font = regular(14.0);
    let link_w = widgets::layout_width(ui, log_label, link_font.clone());
    let link_rect = Rect::from_min_size(Pos2::new(x, y), Vec2::new(link_w + 4.0, 25.0));
    let link_resp = ui.interact(link_rect, Id::new("log-toggle"), if modal { Sense::hover() } else { Sense::click() });
    let link_col = pal.accent;
    p.text(Pos2::new(link_rect.left() + 2.0, link_rect.center().y), Align2::LEFT_CENTER, log_label, link_font, link_col);
    if link_resp.hovered() {
        p.line_segment([Pos2::new(link_rect.left() + 2.0, link_rect.center().y + 9.0), Pos2::new(link_rect.left() + 2.0 + link_w, link_rect.center().y + 9.0)], Stroke::new(1.0, link_col));
    }
    if link_resp.clicked() && !modal {
        action = MainAction::ToggleLog;
    }
    y += 25.0;
    if st.log_open {
        y += 6.0;
        let panel = Rect::from_min_size(Pos2::new(x, y), Vec2::new(content_w, log_panel_h));
        p.rect(panel, Rounding::same(4.0), pal.layer_alt, Stroke::new(1.0, pal.card_stroke));
        let inner = panel.shrink2(Vec2::new(10.0, 8.0));
        let lines_h = st.logs.len() as f32 * 17.0;
        let max_ls = (lines_h - inner.height()).max(0.0);
        let hovered_log = ui.rect_contains_pointer(panel);
        if st.log_scroll == f32::MAX || hovered_log && ui.input(|i| i.smooth_scroll_delta.y).abs() > 0.01 {
            let sd = if st.log_scroll == f32::MAX { 0.0 } else { ui.input(|i| i.smooth_scroll_delta.y) };
            let cur = if st.log_scroll == f32::MAX { max_ls } else { st.log_scroll };
            st.log_scroll = (cur - sd).clamp(0.0, max_ls);
        } else {
            st.log_scroll = st.log_scroll.clamp(0.0, max_ls);
        }
        let cp = ui.painter().with_clip_rect(panel);
        for (i, (ts, msg)) in st.logs.iter().enumerate() {
            let ly = inner.top() + i as f32 * 17.0 - st.log_scroll;
            if ly + 17.0 < inner.top() - 2.0 || ly > inner.bottom() + 2.0 {
                continue;
            }
            cp.text(Pos2::new(inner.left(), ly), Align2::LEFT_TOP, ts, mono(11.0), pal.text3);
            let tsw = widgets::layout_width(ui, ts, mono(11.0)) + 6.0;
            let msg_max = inner.width() - tsw;
            let msg_shown = util::truncate_to_width(ui, msg, mono(11.0), msg_max.max(10.0));
            cp.text(Pos2::new(inner.left() + tsw, ly), Align2::LEFT_TOP, msg_shown, mono(11.0), pal.text2);
        }
        y += log_panel_h;
    }

    // ---------- Actions ----------
    y += 18.0;
    let btn_font = 14.0f32;
    let primary_text = match st.stage {
        Stage::Ready => "开始更新",
        Stage::Cancelled => "重试更新",
        Stage::Launched => "已启动",
        _ => "启动程序",
    };
    let primary_enabled = matches!(st.stage, Stage::Ready | Stage::Cancelled | Stage::Done | Stage::LaunchFailed);
    let pw = widgets::button_size(ui, primary_text, btn_font, 84.0, 14.0, 32.0).x;
    let pr = Rect::from_min_size(Pos2::new(win.right() - 24.0 - pw, y), Vec2::new(pw, 32.0));
    let p_resp = widgets::button(ui, pr, Id::new("main-primary"), primary_text, BtnKind::Primary, primary_enabled, pal, btn_font);
    if p_resp.clicked() && !modal {
        action = match st.stage {
            Stage::Ready | Stage::Cancelled => MainAction::Start,
            Stage::Done | Stage::LaunchFailed => MainAction::Run,
            _ => MainAction::None,
        };
    }
    let mut lx = x;
    if matches!(st.stage, Stage::Downloading | Stage::Paused) {
        let ptxt = if st.stage == Stage::Paused { "继续" } else { "暂停" };
        let bw = widgets::button_size(ui, ptxt, btn_font, 84.0, 14.0, 32.0).x;
        let r = Rect::from_min_size(Pos2::new(lx, y), Vec2::new(bw, 32.0));
        let resp = widgets::button(ui, r, Id::new("main-pause"), ptxt, BtnKind::Secondary, true, pal, btn_font);
        if resp.clicked() && !modal {
            action = if st.stage == Stage::Paused { MainAction::Resume } else { MainAction::Pause };
        }
        lx += bw + 8.0;
    }
    if matches!(st.stage, Stage::Connecting | Stage::Downloading | Stage::Paused) {
        let bw = widgets::button_size(ui, "取消", btn_font, 84.0, 14.0, 32.0).x;
        let r = Rect::from_min_size(Pos2::new(lx, y), Vec2::new(bw, 32.0));
        let resp = widgets::button(ui, r, Id::new("main-cancel"), "取消", BtnKind::Secondary, true, pal, btn_font);
        if resp.clicked() && !modal {
            action = MainAction::CancelRequest;
        }
    }

    // ---------- Keyboard ----------
    if !modal {
        if ui.input(|i| i.key_pressed(egui::Key::Enter)) && primary_enabled {
            action = match st.stage {
                Stage::Ready | Stage::Cancelled => MainAction::Start,
                Stage::Done | Stage::LaunchFailed => MainAction::Run,
                _ => action,
            };
        }
        if ui.input(|i| i.key_pressed(egui::Key::Escape)) && matches!(st.stage, Stage::Connecting | Stage::Downloading | Stage::Paused) {
            action = MainAction::CancelRequest;
        }
    }

    // ---------- Dialogs ----------
    if st.ask_cancel {
        let scrim = ui.interact(win, Id::new("cancel-scrim"), Sense::click());
        p.rect_filled(win, Rounding::same(0.0), if pal.dark { Color32::from_rgba_unmultiplied(0, 0, 0, 117) } else { Color32::from_rgba_unmultiplied(0, 0, 0, 71) });
        if scrim.clicked() {
            action = MainAction::KeepDialog;
        }
        let dw = 372.0f32.min(win.width() - 48.0);
        let body = "已完成的更新文件会保留，下次启动更新时可以继续下载未完成的部分。";
        let body_galley = p.layout(body.to_string(), regular(14.0), pal.text2, dw - 48.0);
        let dh = 22.0 + 26.0 + 10.0 + body_galley.size().y + 22.0 + 32.0 + 20.0;
        let dr = Rect::from_center_size(win.center(), Vec2::new(dw, dh));
        widgets::shadow_rect(&p, dr, 8, if pal.dark { 0.9 } else { 0.5 });
        p.rect(dr, Rounding::same(8.0), pal.layer, Stroke::new(1.0, if pal.dark { Color32::from_rgba_unmultiplied(255, 255, 255, 26) } else { pal.card_stroke }));
        p.text(Pos2::new(dr.left() + 24.0, dr.top() + 22.0), Align2::LEFT_TOP, "取消更新？", semibold(20.0), pal.text);
        p.galley(Pos2::new(dr.left() + 24.0, dr.top() + 22.0 + 26.0 + 10.0), body_galley, pal.text2);
        let bw = 96.0f32;
        let by = dr.bottom() - 20.0 - 32.0;
        let r_keep = Rect::from_min_size(Pos2::new(dr.right() - 24.0 - bw, by), Vec2::new(bw, 32.0));
        let r_cancel = Rect::from_min_size(Pos2::new(r_keep.left() - 8.0 - bw, by), Vec2::new(bw, 32.0));
        if widgets::button(ui, r_cancel, Id::new("dlg-cancel-update"), "取消更新", BtnKind::Secondary, true, pal, 14.0).clicked() {
            action = MainAction::ConfirmCancel;
        }
        if widgets::button(ui, r_keep, Id::new("dlg-keep-update"), "继续更新", BtnKind::Primary, true, pal, 14.0).clicked() {
            action = MainAction::KeepDialog;
        }
        if ui.input(|i| i.key_pressed(egui::Key::Escape)) || ui.input(|i| i.key_pressed(egui::Key::Enter)) {
            action = MainAction::KeepDialog;
        }
    }
    if let Some(name) = st.need_close.clone() {
        let scrim = ui.interact(win, Id::new("needclose-scrim"), Sense::click());
        p.rect_filled(win, Rounding::same(0.0), if pal.dark { Color32::from_rgba_unmultiplied(0, 0, 0, 117) } else { Color32::from_rgba_unmultiplied(0, 0, 0, 71) });
        let _ = scrim;
        let dw = 420.0f32.min(win.width() - 48.0);
        let body = format!("目标程序 {name} 正在运行，需要先关闭它才能继续更新。");
        let body_galley = p.layout(body, regular(14.0), pal.text2, dw - 48.0);
        let dh = 22.0 + 26.0 + 10.0 + body_galley.size().y + 22.0 + 32.0 + 20.0;
        let dr = Rect::from_center_size(win.center(), Vec2::new(dw, dh));
        widgets::shadow_rect(&p, dr, 8, if pal.dark { 0.9 } else { 0.5 });
        p.rect(dr, Rounding::same(8.0), pal.layer, Stroke::new(1.0, pal.card_stroke));
        p.text(Pos2::new(dr.left() + 24.0, dr.top() + 22.0), Align2::LEFT_TOP, "需要关闭正在运行的程序", semibold(20.0), pal.text);
        p.galley(Pos2::new(dr.left() + 24.0, dr.top() + 22.0 + 26.0 + 10.0), body_galley, pal.text2);
        let by = dr.bottom() - 20.0 - 32.0;
        let bw1 = 110.0f32;
        let bw2 = 110.0f32;
        let r_ok = Rect::from_min_size(Pos2::new(dr.right() - 24.0 - bw2, by), Vec2::new(bw2, 32.0));
        let r_no = Rect::from_min_size(Pos2::new(r_ok.left() - 8.0 - bw1, by), Vec2::new(bw1, 32.0));
        if widgets::button(ui, r_no, Id::new("dlg-needclose-cancel"), "取消", BtnKind::Secondary, true, pal, 14.0).clicked() {
            action = MainAction::NeedCloseCancel;
        }
        if widgets::button(ui, r_ok, Id::new("dlg-needclose-ok"), "关闭并继续", BtnKind::Primary, true, pal, 14.0).clicked() {
            action = MainAction::NeedCloseContinue;
        }
        if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
            action = MainAction::NeedCloseCancel;
        }
    }

    action
}

#[cfg(test)]
mod order_tests {
    use super::done_last_order;
    use crate::state::FileState;

    #[test]
    fn done_rows_move_to_bottom_stably() {
        use FileState::*;
        let states = vec![Done, Wait, Done, Down, Fail, Hold, Done];
        assert_eq!(done_last_order(&states), vec![1, 3, 4, 5, 0, 2, 6]);
        assert_eq!(done_last_order(&[Done, Done]), vec![0, 1]);
        assert_eq!(done_last_order(&[Wait, Down]), vec![0, 1]);
        assert!(done_last_order(&[]).is_empty());
    }
}
