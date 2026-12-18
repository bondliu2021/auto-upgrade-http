use crate::events::StepState;
use crate::state::{AppState, HeadState, Stage};
use crate::ui::fonts::{regular, semibold};
use crate::ui::icons::Icons;
use crate::ui::palette::Palette;
use crate::ui::widgets::{self, BtnKind};
use eframe::egui::{self, Align2, Rounding, Id, Pos2, Rect, Stroke, Ui, Vec2};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum CheckAction {
    None,
    Cancel,
    Retry,
    Close,
    Continue,
    RunNow,
}

pub fn render(ui: &mut Ui, win: Rect, st: &AppState, pal: &Palette, icons: &Icons) -> CheckAction {
    let mut action = CheckAction::None;
    let p = ui.painter().clone();
    let x = win.left() + 22.0;
    let w = win.width() - 44.0;
    let top = win.top() + 32.0 + 16.0;
    let time = ui.input(|i| i.time) as f32;

    // ----- Head -----
    let spin_size = 44.0f32;
    let spin_rect = Rect::from_min_size(Pos2::new(x, top + 2.5), Vec2::splat(spin_size));
    let center = spin_rect.center();
    let radius = spin_size / 2.0 - 1.75;
    match st.head_state {
        HeadState::Running => {
            p.circle_stroke(center, radius, Stroke::new(3.5, pal.divider));
            let rot = if crate::platform::animations_enabled() { (time / 1.05 * std::f32::consts::TAU) % std::f32::consts::TAU } else { 0.0 };
            let a0 = -std::f32::consts::FRAC_PI_2 + rot;
            widgets::arc(&p, center, radius, a0, a0 + std::f32::consts::PI, pal.accent, 3.5);
        }
        HeadState::Done => {
            p.circle_stroke(center, radius, Stroke::new(3.5, pal.success));
            let ir = Rect::from_center_size(center, Vec2::splat(20.0));
            icons.paint(&p, "check", ir, pal.success);
        }
        HeadState::Error => {
            p.circle_stroke(center, radius, Stroke::new(3.5, pal.critical));
            let ir = Rect::from_center_size(center, Vec2::splat(20.0));
            icons.paint(&p, "cross", ir, pal.critical);
        }
        HeadState::Idle => {
            p.circle_stroke(center, radius, Stroke::new(3.5, pal.text3));
        }
    }

    let tx = x + spin_size + 16.0;
    let tw = w - spin_size - 16.0;
    let title_rect = Rect::from_min_size(Pos2::new(tx, top + 1.0), Vec2::new(tw, 26.0));
    widgets::fit_text(ui, &st.check_title, semibold(20.0), pal.text, title_rect, Align2::LEFT_CENTER);
    let sub_rect = Rect::from_min_size(Pos2::new(tx, top + 1.0 + 26.0 + 3.0), Vec2::new(tw, 18.0));
    widgets::fit_text(ui, &st.check_sub, regular(13.0), pal.text2, sub_rect, Align2::LEFT_CENTER);
    let mut y = top + 63.0;

    // ----- Steps -----
    let labels = ["连接更新服务器", "获取服务器文件清单", "比对本地文件", "生成更新文件列表"];
    let step_start = y;
    for i in 0..4 {
        let row = Rect::from_min_size(Pos2::new(x, y + i as f32 * 30.0), Vec2::new(w, 28.0));
        let info = &st.steps[i];
        let alpha = if info.state == StepState::Pending { 0.72 } else { 1.0 };
        let icon_box = Rect::from_min_size(Pos2::new(row.left(), row.center().y - 8.0), Vec2::splat(16.0));
        match info.state {
            StepState::Pending => {
                let ir = Rect::from_center_size(icon_box.center(), Vec2::splat(12.0));
                icons.paint(&p, "circle", ir, widgets::fade_alpha(pal.text3, alpha));
            }
            StepState::Running => {
                let c = icon_box.center();
                let r = 4.5;
                p.circle_stroke(c, r, Stroke::new(2.0, widgets::fade_alpha(pal.divider, 1.0)));
                let rot = if crate::platform::animations_enabled() { (time / 0.9 * std::f32::consts::TAU) % std::f32::consts::TAU } else { 0.0 };
                let a0 = -std::f32::consts::FRAC_PI_2 + rot;
                widgets::arc(&p, c, r, a0, a0 + std::f32::consts::FRAC_PI_2, pal.accent, 2.0);
            }
            StepState::Done => {
                let ir = Rect::from_center_size(icon_box.center(), Vec2::splat(14.0));
                icons.paint(&p, "check", ir, pal.success);
            }
            StepState::Fail => {
                let ir = Rect::from_center_size(icon_box.center(), Vec2::splat(14.0));
                icons.paint(&p, "cross", ir, pal.critical);
            }
        }
        // value on right, max 56% width
        let val_text = info.value.clone();
        let max_v = w * 0.56;
        let val_font = regular(12.0);
        let val_w = widgets::layout_width(ui, &val_text, val_font.clone()).min(max_v);
        let val_rect = Rect::from_min_size(Pos2::new(row.right() - val_w, row.top()), Vec2::new(val_w, row.height()));
        let val_col = if info.state == StepState::Done { pal.text2 } else { pal.text3 };
        widgets::fit_text(ui, &val_text, val_font, widgets::fade_alpha(val_col, alpha), val_rect, Align2::RIGHT_CENTER);
        // label
        let label_rect = Rect::from_min_max(Pos2::new(row.left() + 16.0 + 10.0, row.top()), Pos2::new(val_rect.left() - 8.0, row.bottom()));
        let (lcolor, lfont) = match info.state {
            StepState::Pending => (widgets::fade_alpha(pal.text3, alpha), regular(13.0)),
            StepState::Running => (pal.text, semibold(13.0)),
            StepState::Done => (pal.text, regular(13.0)),
            StepState::Fail => (pal.critical, semibold(13.0)),
        };
        widgets::fit_text(ui, labels[i], lfont, lcolor, label_rect, Align2::LEFT_CENTER);
    }
    y = step_start + 4.0 * 28.0 + 3.0 * 2.0;

    // ----- Progress bar -----
    y += 14.0;
    let bar = Rect::from_min_size(Pos2::new(x, y), Vec2::new(w, 3.0));
    let track_col = if st.check_error { pal.with_alpha(pal.critical, 0.20) } else { pal.divider };
    p.rect_filled(bar, Rounding::same(3.0), track_col);
    if st.check_indet {
        let slider_w = bar.width() * 0.34;
        let phase = if crate::platform::animations_enabled() { (time / 1.3) % 1.0 } else { 0.5 };
        let tx0 = -1.05 * slider_w + phase * 4.05 * slider_w;
        let slider = Rect::from_min_size(Pos2::new(bar.left() + tx0, bar.top()), Vec2::new(slider_w, 3.0));
        let clipped = ui.painter().with_clip_rect(bar);
        clipped.rect_filled(slider, Rounding::same(3.0), pal.accent);
    } else {
        let target = (st.check_pct / 100.0).clamp(0.0, 1.0);
        let ratio = ui.ctx().animate_value_with_time(Id::new("check-pbar"), target, 0.35);
        let fw = bar.width() * ratio;
        if fw > 0.0 {
            let col = if st.check_error {
                pal.critical
            } else if st.check_done {
                pal.success
            } else {
                pal.accent
            };
            p.rect_filled(Rect::from_min_size(bar.min, Vec2::new(fw, 3.0)), Rounding::same(3.0), col);
        }
    }
    y += 3.0 + 16.0;

    // ----- Actions -----
    let no_update_run = st.stage == Stage::NoUpdate && st.no_update_can_run;
    #[derive(Clone)]
    struct BtnDef {
        text: &'static str,
        kind: BtnKind,
        act: CheckAction,
    }
    let mut btns: Vec<BtnDef> = Vec::new();
    match st.stage {
        Stage::CheckRunning => {
            btns.push(BtnDef { text: "取消", kind: BtnKind::Secondary, act: CheckAction::Cancel });
        }
        Stage::CheckDone => {
            btns.push(BtnDef { text: "继续", kind: BtnKind::Primary, act: CheckAction::Continue });
        }
        Stage::NoUpdate => {
            if no_update_run {
                btns.push(BtnDef { text: "立即启动", kind: BtnKind::Primary, act: CheckAction::RunNow });
            } else {
                btns.push(BtnDef { text: "关闭", kind: BtnKind::Secondary, act: CheckAction::Close });
            }
        }
        Stage::CheckFailed => {
            btns.push(BtnDef { text: "取消", kind: BtnKind::Secondary, act: CheckAction::Close });
            btns.push(BtnDef { text: "重试", kind: BtnKind::Primary, act: CheckAction::Retry });
        }
        Stage::CheckCancelled => {
            btns.push(BtnDef { text: "关闭", kind: BtnKind::Secondary, act: CheckAction::Close });
        }
        _ => {}
    }
    let font_size = 14.0f32;
    let mut widths = Vec::new();
    for b in &btns {
        widths.push(widgets::button_size(ui, b.text, font_size, 84.0, 14.0, 32.0).x);
    }
    let total_w: f32 = widths.iter().sum::<f32>() + 8.0 * (btns.len().saturating_sub(1)) as f32;
    let mut bx = win.right() - 22.0 - total_w;
    for (i, b) in btns.iter().enumerate() {
        let bw = widths[i];
        let r = Rect::from_min_size(Pos2::new(bx, y), Vec2::new(bw, 32.0));
        let resp = widgets::button(ui, r, Id::new(("ckbtn", i)), b.text, b.kind, true, pal, font_size);
        if resp.clicked() {
            action = b.act;
        }
        bx += bw + 8.0;
    }

    // keyboard: Esc = cancel/close, Enter = primary
    let esc = ui.input(|i| i.key_pressed(egui::Key::Escape));
    let enter = ui.input(|i| i.key_pressed(egui::Key::Enter));
    if esc {
        action = match st.stage {
            Stage::CheckRunning => CheckAction::Cancel,
            _ => action,
        };
    }
    if enter {
        if let Some(b) = btns.iter().find(|b| b.kind == BtnKind::Primary) {
            action = b.act;
        }
    }
    action
}
