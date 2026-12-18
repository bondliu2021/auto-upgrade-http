use crate::ui::fonts::regular;
use crate::ui::icons::Icons;
use crate::ui::palette::{Palette, ThemePref};
use eframe::egui::{
    self, Align2, Color32, Rounding, CursorIcon, FontId, Id, Mesh, Pos2, Rect, Response, Sense, Shape, Stroke, Ui, Vec2,
};

pub fn layout_width(ui: &Ui, text: &str, font: FontId) -> f32 {
    ui.painter().layout_no_wrap(text.to_string(), font, Color32::WHITE).size().x
}

pub fn fit_text(ui: &Ui, text: &str, font: FontId, color: Color32, rect: Rect, align: Align2) {
    let truncated = crate::util::truncate_to_width(ui, text, font.clone(), rect.width());
    let pos = align.align_size_within_rect(ui.painter().layout_no_wrap(truncated.clone(), font.clone(), color).size(), rect).min;
    // simpler: use align pos
    let galley = ui.painter().layout_no_wrap(truncated, font, color);
    let pos2 = match align {
        Align2::LEFT_CENTER => Pos2::new(rect.left(), rect.center().y),
        Align2::RIGHT_CENTER => Pos2::new(rect.right(), rect.center().y),
        Align2::CENTER_CENTER => rect.center(),
        Align2::LEFT_TOP => Pos2::new(rect.left(), rect.top()),
        Align2::LEFT_BOTTOM => Pos2::new(rect.left(), rect.bottom()),
        _ => pos,
    };
    ui.painter().galley(pos2 - galley.size() * align_offset(align), galley, color);
}

fn align_offset(a: Align2) -> Vec2 {
    Vec2::new(a.x().to_factor(), a.y().to_factor())
}

/// Paint window background: 深色统一为纯色 #202020；浅色保留平滑微渐变。
/// 四角方角；四边框 1px 与窗口主背景色同色（浅色 #F3F3F3 / 深色 #202020）。
pub fn backdrop(ui: &Ui, win: Rect, pal: &Palette) {
    let p = ui.painter();
    p.rect_filled(win, Rounding::same(0.0), pal.mica);
    if !pal.dark {
        let inner = win.shrink(1.0);
        if inner.width() > 2.0 && inner.height() > 2.0 {
            vgradient3(
                p,
                inner,
                Color32::from_rgb(0xF7, 0xF7, 0xF7),
                pal.mica,
                Color32::from_rgb(0xEF, 0xEF, 0xEF),
            );
        }
    }
    p.rect_stroke(win, Rounding::same(0.0), Stroke::new(1.0, pal.mica));
    let _ = ui;
}

/// 三段式纯色垂直平滑渐变（top → mid → bottom），使用网格顶点色插值，无纹理噪点。
pub fn vgradient3(p: &egui::Painter, rect: Rect, top: Color32, mid: Color32, bottom: Color32) {
    let ym = rect.center().y;
    let mut mesh = Mesh::default();
    for (y, c) in [(rect.top(), top), (ym, mid), (rect.bottom(), bottom)] {
        mesh.colored_vertex(Pos2::new(rect.left(), y), c);
        mesh.colored_vertex(Pos2::new(rect.right(), y), c);
    }
    mesh.add_triangle(0, 1, 2);
    mesh.add_triangle(1, 3, 2);
    mesh.add_triangle(2, 3, 4);
    mesh.add_triangle(3, 5, 4);
    p.add(Shape::mesh(mesh));
}

/// Vertical gradient overlay: top color -> bottom color.
pub fn vgradient(p: &egui::Painter, rect: Rect, top: Color32, bottom: Color32) {
    let mut mesh = Mesh::default();
    mesh.colored_vertex(Pos2::new(rect.left(), rect.top()), top);
    mesh.colored_vertex(Pos2::new(rect.right(), rect.top()), top);
    mesh.colored_vertex(Pos2::new(rect.left(), rect.bottom()), bottom);
    mesh.colored_vertex(Pos2::new(rect.right(), rect.bottom()), bottom);
    mesh.add_triangle(0, 1, 2);
    mesh.add_triangle(1, 3, 2);
    p.add(Shape::mesh(mesh));
}

pub fn shadow_rect(p: &egui::Painter, rect: Rect, radius: u8, alpha: f32) {
    for (i, spread) in [6.0f32, 4.0, 2.0].iter().enumerate() {
        let a = alpha * [0.06, 0.10, 0.14][i];
        let r = rect.expand(*spread);
        p.rect_filled(r, Rounding::same(radius as f32 + (spread / 2.0)), Color32::from_rgba_unmultiplied(0, 0, 0, (a * 255.0) as u8));
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum TitleAction {
    None,
    Settings,
    Theme,
    Minimize,
    Close,
}

pub struct TitleBarResult {
    pub action: TitleAction,
    pub theme_rect: Rect,
}

pub fn titlebar(
    ui: &mut Ui,
    win: Rect,
    title: &str,
    show_gear: bool,
    pal: &Palette,
    icons: &Icons,
    theme_open: bool,
) -> TitleBarResult {
    let bar = Rect::from_min_size(win.min, Vec2::new(win.width(), 32.0));
    let painter = ui.painter().clone();
    // 标题栏底色：与窗口背景（mica）保持接近色的轻微区分；内侧 1px 留出窗口外框。
    let tb_fill = Rect::from_min_max(
        Pos2::new(win.left() + 1.0, win.top() + 1.0),
        Pos2::new(win.right() - 1.0, bar.bottom()),
    );
    painter.rect_filled(tb_fill, Rounding::same(0.0), pal.titlebar_bg);
    let tb_div = Rect::from_min_max(
        Pos2::new(win.left() + 1.0, bar.bottom() - 1.0),
        Pos2::new(win.right() - 1.0, bar.bottom()),
    );
    painter.rect_filled(tb_div, Rounding::same(0.0), pal.divider);
    // drag area (excluding caption buttons)
    let n_btns = if show_gear { 4 } else { 3 };
    let btns_w = 46.0 * n_btns as f32;
    let drag_rect = Rect::from_min_max(bar.min, Pos2::new(bar.right() - btns_w, bar.bottom()));
    let drag_resp = ui.interact(drag_rect, Id::new("titlebar-drag"), Sense::click_and_drag());
    if drag_resp.dragged() {
        ui.ctx().send_viewport_cmd(egui::ViewportCommand::StartDrag);
    }
    if drag_resp.double_clicked() {
        // no maximize for fixed-size dialog windows
    }

    // App icon 16x16 at left padding 16
    let ico_rect = Rect::from_min_size(Pos2::new(win.left() + 16.0, bar.top() + 8.0), Vec2::splat(16.0));
    icons.paint(&painter, "app", ico_rect, Color32::WHITE);
    // Title 12pt regular text2 at x=40
    painter.text(
        Pos2::new(win.left() + 40.0, bar.center().y),
        Align2::LEFT_CENTER,
        title,
        regular(12.0),
        pal.text2,
    );

    let mut x = win.right() - btns_w;
    let mut result = TitleBarResult { action: TitleAction::None, theme_rect: Rect::NOTHING };
    let mut make_btn = |ui: &mut Ui, icon: &str, is_close: bool, name: &str| -> (Rect, Response) {
        let r = Rect::from_min_size(Pos2::new(x, bar.top()), Vec2::new(46.0, 32.0));
        x += 46.0;
        let resp = ui.interact(r, Id::new(("cap", name)), Sense::click());
        let hovered = resp.hovered();
        let down = resp.is_pointer_button_down_on();
        let bg = if is_close && hovered {
            Color32::from_rgb(0xC4, 0x2B, 0x1C)
        } else if down {
            pal.fill_press
        } else if hovered {
            pal.fill_hover
        } else {
            Color32::TRANSPARENT
        };
        if bg != Color32::TRANSPARENT {
            painter.rect_filled(r, Rounding::same(0.0), bg);
        }
        if is_close && down && hovered {
            painter.rect_filled(r, Rounding::same(0.0), Color32::from_rgb(0xB0, 0x24, 0x17));
        }
        let tint = if is_close && hovered { Color32::WHITE } else { pal.text2 };
        let (sz, ico) = match icon {
            "gear" => (16.0, "gear"),
            "sun" | "moon" | "half" => (16.0, icon),
            "minus" => (14.0, "minus"),
            "close" => (12.0, "close"),
            _ => (16.0, icon),
        };
        let ir = Rect::from_center_size(r.center(), Vec2::splat(sz));
        icons.paint(&painter, ico, ir, tint);
        if hovered {
            ui.ctx().set_cursor_icon(CursorIcon::Default);
        }
        (r, resp)
    };

    if show_gear {
        let (r, resp) = make_btn(ui, "gear", false, "gear");
        let _ = r;
        if resp.clicked() {
            result.action = TitleAction::Settings;
        }
    }
    let theme_icon_name = ui.data(|d| d.get_temp::<String>(Id::new("theme-icon-name"))).unwrap_or_else(|| "half".to_string());
    let (tr, tresp) = make_btn(ui, theme_icon_name.as_str(), false, "theme");
    result.theme_rect = tr;
    if tresp.clicked() {
        result.action = TitleAction::Theme;
    }
    if theme_open {
        painter.rect_filled(tr, Rounding::same(0.0), pal.fill_press);
    }
    let (_, min_resp) = make_btn(ui, "minus", false, "min");
    if min_resp.clicked() {
        result.action = TitleAction::Minimize;
    }
    let (_, close_resp) = make_btn(ui, "close", true, "close");
    if close_resp.clicked() {
        result.action = TitleAction::Close;
    }
    result
}

pub fn theme_menu(
    ui: &mut Ui,
    pos: Pos2,
    current: ThemePref,
    pal: &Palette,
    icons: &Icons,
    with_sep: bool,
    theme_btn_rect: Rect,
) -> Option<ThemePref> {
    const W: f32 = 186.0;
    let item_h = 33.0;
    let sep_extra = 4.0 + 4.0; // margin-top 4 + padding-top extra 4
    let h = 4.0 + item_h * 3.0 + if with_sep { sep_extra } else { 0.0 } + 4.0;
    let mut chosen = None;
    let ctx = ui.ctx().clone();
    let area = egui::Area::new(Id::new("theme-menu-area"))
        .order(egui::Order::Foreground)
        .fixed_pos(pos)
        .show(&ctx, |ui| {
            let (rect, _) = ui.allocate_exact_size(Vec2::new(W, h), Sense::hover());
            let p = ui.painter();
            p.rect_filled(rect.translate(Vec2::new(0.0, 2.0)), Rounding::same(8.0), Color32::from_rgba_unmultiplied(0, 0, 0, if pal.dark { 90 } else { 34 }));
            p.rect(rect, Rounding::same(8.0), pal.layer, Stroke::new(1.0, pal.card_stroke));
            let items = [
                (ThemePref::Light, "浅色", "sun"),
                (ThemePref::Dark, "深色", "moon"),
                (ThemePref::System, "跟随系统", "half"),
            ];
            let mut y = rect.top() + 4.0;
            for (i, (tp, label, icon)) in items.iter().enumerate() {
                if i == 2 && with_sep {
                    y += 4.0;
                    p.line_segment([Pos2::new(rect.left() + 8.0, y), Pos2::new(rect.right() - 8.0, y)], Stroke::new(1.0, pal.card_stroke));
                    y += 4.0;
                }
                let ih = item_h;
                let item = Rect::from_min_size(Pos2::new(rect.left() + 4.0, y), Vec2::new(W - 8.0, ih));
                let resp = ui.interact(item, Id::new(("theme-item", i)), Sense::click());
                if resp.hovered() {
                    p.rect_filled(item, Rounding::same(4.0), pal.fill_hover);
                }
                if resp.is_pointer_button_down_on() {
                    p.rect_filled(item, Rounding::same(4.0), pal.fill_press);
                }
                let selected = *tp == current;
                let icon_tint = if selected { pal.accent } else { pal.text };
                let ir = Rect::from_min_size(Pos2::new(item.left() + 8.0, item.center().y - 8.0), Vec2::splat(16.0));
                icons.paint(p, icon, ir, icon_tint);
                p.text(Pos2::new(item.left() + 8.0 + 16.0 + 10.0, item.center().y), Align2::LEFT_CENTER, *label, regular(14.0), pal.text);
                if selected {
                    let cr = Rect::from_min_size(Pos2::new(item.right() - 8.0 - 12.0, item.center().y - 6.0), Vec2::splat(12.0));
                    icons.paint(p, "check", cr, pal.accent);
                }
                if resp.clicked() {
                    chosen = Some(*tp);
                }
                y += ih;
            }
        });
    let area_rect = area.response.rect;
    let ctx = ui.ctx();
    let pointer_click = ctx.input(|i| if i.pointer.any_click() { i.pointer.interact_pos() } else { None });
    if let Some(pp) = pointer_click {
        if !area_rect.contains(pp) && !theme_btn_rect.contains(pp) {
            ctx.data_mut(|d| d.insert_temp(Id::new("close-theme-menu"), true));
        }
    }
    if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
        ctx.data_mut(|d| d.insert_temp(Id::new("close-theme-menu"), true));
    }
    chosen
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum BtnKind {
    Primary,
    Secondary,
}

pub fn button(ui: &mut Ui, rect: Rect, id: Id, text: &str, kind: BtnKind, enabled: bool, pal: &Palette, font_size: f32) -> Response {
    let sense = if enabled { Sense::click() } else { Sense::hover() };
    let resp = ui.interact(rect, id, sense);
    let hovered = enabled && resp.hovered();
    let down = enabled && resp.is_pointer_button_down_on();
    let p = ui.painter();
    let radius = Rounding::same(4.0);
    match kind {
        BtnKind::Primary => {
            let bg = if !enabled {
                pal.fill_press
            } else if down {
                pal.accent_press
            } else if hovered {
                pal.accent_hover
            } else {
                pal.accent
            };
            p.rect_filled(rect, radius, bg);
            let fg = if !enabled { pal.text_disabled } else { pal.accent_fg };
            p.text(rect.center(), Align2::CENTER_CENTER, text, regular(font_size), fg);
        }
        BtnKind::Secondary => {
            let bg = if !enabled {
                Color32::TRANSPARENT
            } else if down {
                pal.btn_fill_press
            } else if hovered {
                pal.btn_fill_hover
            } else {
                pal.btn_fill
            };
            if bg != Color32::TRANSPARENT {
                p.rect_filled(rect, radius, bg);
            }
            let border = if enabled { pal.btn_border } else { pal.card_stroke };
            p.rect_stroke(rect, radius, Stroke::new(1.0, border));
            if enabled {
                p.line_segment([Pos2::new(rect.left() + 4.0, rect.bottom() - 1.0), Pos2::new(rect.right() - 4.0, rect.bottom() - 1.0)], Stroke::new(1.0, pal.btn_shadow));
            }
            let fg = if !enabled { pal.text_disabled } else { pal.text };
            p.text(rect.center(), Align2::CENTER_CENTER, text, regular(font_size), fg);
        }
    }
    if resp.has_focus() {
        ui.painter().rect_stroke(rect.expand(1.0), Rounding::same(5.0), Stroke::new(2.0, pal.text));
    }
    resp
}

pub fn button_size(ui: &Ui, text: &str, font_size: f32, min_w: f32, pad_h: f32, height: f32) -> Vec2 {
    let tw = layout_width(ui, text, regular(font_size));
    Vec2::new((tw + pad_h * 2.0).max(min_w), height)
}

pub fn switch(ui: &mut Ui, rect: Rect, id: Id, checked: &mut bool, enabled: bool, pal: &Palette) -> bool {
    let track = Rect::from_center_size(rect.center(), Vec2::new(40.0, 20.0));
    let hit = track.expand2(Vec2::new(6.0, 8.0));
    let sense = if enabled { Sense::click() } else { Sense::hover() };
    let resp = ui.interact(hit, id, sense);
    let mut changed = false;
    if enabled && resp.clicked() {
        *checked = !*checked;
        changed = true;
    }
    let hovered = enabled && resp.hovered();
    let target = if *checked { 22.0 } else { 4.0 };
    let knob_x = ui.ctx().animate_value_with_time(id.with("knob"), target, 0.16);
    let p = ui.painter();
    let alpha_mul = if enabled { 1.0 } else { 0.45 };
    let border_col = if !*checked {
        if hovered { pal.text2 } else { pal.text3 }
    } else if hovered {
        pal.accent_hover
    } else {
        pal.accent
    };
    let border_col = pal.with_alpha(border_col, alpha_mul);
    if *checked {
        let bg = if hovered { pal.accent_hover } else { pal.accent };
        p.rect_filled(track, Rounding::same(10.0), pal.with_alpha(bg, alpha_mul));
    }
    p.rect_stroke(track, Rounding::same(10.0), Stroke::new(1.0, border_col));
    let knob_col = if *checked { pal.accent_fg } else { pal.text2 };
    let knob_col = pal.with_alpha(knob_col, alpha_mul);
    let kc = Pos2::new(track.left() + knob_x + 6.0, track.center().y);
    p.circle_filled(kc, 6.0, knob_col);
    if resp.has_focus() {
        p.rect_stroke(hit.expand(1.0), Rounding::same(12.0), Stroke::new(2.0, pal.text));
    }
    changed
}

/// Custom-painted text input with embedded egui TextEdit for editing.
#[allow(dead_code)]
pub struct InputResult {
    pub response: Response,
    pub changed: bool,
}

#[allow(clippy::too_many_arguments)]
pub fn input_at(
    ui: &mut Ui,
    rect: Rect,
    id_key: &str,
    text: &mut String,
    pal: &Palette,
    invalid: bool,
    disabled: bool,
    password: bool,
    hint: &str,
) -> InputResult {
    let p = ui.painter().clone();
    let hovered = !disabled && ui.rect_contains_pointer(rect);
    let id = Id::new(("inp", id_key));
    let focused = ui.memory(|m| m.has_focus(id));
    let bg = if disabled {
        pal.layer
    } else if focused {
        pal.layer
    } else if hovered {
        pal.btn_fill_hover
    } else {
        pal.layer_alt
    };
    let radius = Rounding::same(4.0);
    p.rect_filled(rect, radius, bg);
    let border = if disabled {
        pal.divider
    } else if invalid {
        pal.critical
    } else if focused {
        pal.text3
    } else {
        pal.btn_border
    };
    p.rect_stroke(rect, radius, Stroke::new(1.0, border));
    if focused && !disabled {
        p.rect_filled(Rect::from_min_max(Pos2::new(rect.left() + 1.0, rect.bottom() - 2.0), Pos2::new(rect.right() - 1.0, rect.bottom())), Rounding::same(0.0), if invalid { pal.critical } else { pal.accent });
    } else if invalid {
        p.rect_filled(Rect::from_min_max(Pos2::new(rect.left() + 1.0, rect.bottom() - 2.0), Pos2::new(rect.right() - 1.0, rect.bottom())), Rounding::same(0.0), pal.critical);
    }
    let text_color = if disabled { pal.text_disabled } else { pal.text };
    let mut changed = false;
    let inner = rect.shrink2(Vec2::new(1.0, 2.0));
    ui.allocate_ui_at_rect(inner, |ui| {
        // 与父级裁剪区求交，滚动容器内的输入框不得越界绘制到标题栏/底栏
        let clip = ui.clip_rect().intersect(rect);
        ui.set_clip_rect(clip);
        let mut te = egui::TextEdit::singleline(text)
            .id(id)
            .frame(false)
            .margin(egui::Margin::symmetric(8.0, 5.0))
            .font(regular(12.5))
            .text_color(text_color)
            .interactive(!disabled)
            .desired_width(inner.width());
        if password {
            te = te.password(true);
        }
        if !hint.is_empty() {
            te = te.hint_text(hint);
        }
        let resp = ui.add_sized(inner.size(), te);
        if resp.changed() {
            changed = true;
        }
    });
    let resp = ui.interact(rect, id.with("hit"), if disabled { Sense::hover() } else { Sense::click() });
    if resp.clicked() && !disabled {
        ui.memory_mut(|m| m.request_focus(id));
    }
    InputResult { response: resp, changed }
}

/// Paint combo box visual (click handling by caller).
pub fn combo_box(ui: &mut Ui, rect: Rect, id_key: &str, text: &str, pal: &Palette, disabled: bool, open: bool) -> Response {
    let p = ui.painter().clone();
    let hovered = !disabled && ui.rect_contains_pointer(rect);
    let id = Id::new(("combo", id_key));
    let resp = ui.interact(rect, id, if disabled { Sense::hover() } else { Sense::click() });
    let focused = resp.has_focus();
    let bg = if disabled {
        pal.layer
    } else if focused || open {
        pal.layer
    } else if hovered {
        pal.btn_fill_hover
    } else {
        pal.layer_alt
    };
    let radius = Rounding::same(4.0);
    p.rect_filled(rect, radius, bg);
    let border = if disabled {
        pal.divider
    } else if focused || open {
        pal.text3
    } else {
        pal.btn_border
    };
    p.rect_stroke(rect, radius, Stroke::new(1.0, border));
    if (focused || open) && !disabled {
        p.rect_filled(Rect::from_min_max(Pos2::new(rect.left() + 1.0, rect.bottom() - 2.0), Pos2::new(rect.right() - 1.0, rect.bottom())), Rounding::same(0.0), pal.accent);
    }
    let fg = if disabled { pal.text_disabled } else { pal.text };
    let tr = Rect::from_min_max(Pos2::new(rect.left() + 9.0, rect.top()), Pos2::new(rect.right() - 26.0, rect.bottom()));
    fit_text(ui, text, regular(12.5), fg, tr, Align2::LEFT_CENTER);
    // 7x7 chevron drawn with two 1.4px lines rotated 45 deg, center at right - 11
    let c = Pos2::new(rect.right() - 11.0, rect.center().y - 1.0);
    let s = 3.4;
    let arrow_col = if disabled { pal.text_disabled } else { pal.text2 };
    p.line_segment([Pos2::new(c.x - s, c.y - s * 0.2), Pos2::new(c.x, c.y + s)], Stroke::new(1.4, arrow_col));
    p.line_segment([Pos2::new(c.x, c.y + s), Pos2::new(c.x + s, c.y - s * 0.2)], Stroke::new(1.4, arrow_col));
    resp
}

/// Draw an arc from a0 to a1 (radians, clockwise in screen space) with round caps.
pub fn arc(p: &egui::Painter, center: Pos2, radius: f32, a0: f32, a1: f32, color: Color32, width: f32) {
    let span = a1 - a0;
    if span.abs() < 0.001 {
        return;
    }
    let steps = ((span.abs() / (std::f32::consts::TAU)) * 240.0).ceil().max(4.0) as usize;
    let mut pts = Vec::with_capacity(steps + 1);
    for i in 0..=steps {
        let t = i as f32 / steps as f32;
        let a = a0 + span * t;
        pts.push(Pos2::new(center.x + radius * a.cos(), center.y + radius * a.sin()));
    }
    p.add(Shape::line(pts, Stroke::new(width, color)));
    // round caps
    let a_first = a0;
    let a_last = a1;
    p.circle_filled(Pos2::new(center.x + radius * a_first.cos(), center.y + radius * a_first.sin()), width / 2.0, color);
    p.circle_filled(Pos2::new(center.x + radius * a_last.cos(), center.y + radius * a_last.sin()), width / 2.0, color);
}

pub fn fade_alpha(c: Color32, a: f32) -> Color32 {
    let [r, g, b, _] = c.to_srgba_unmultiplied();
    Color32::from_rgba_unmultiplied(r, g, b, (a.clamp(0.0, 1.0) * 255.0) as u8)
}

