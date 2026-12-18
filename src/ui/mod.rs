pub mod check_view;
pub mod config_view;
pub mod fonts;
pub mod icons;
pub mod main_view;
pub mod palette;
pub mod widgets;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::{AppState, FileEntry, FileState, Stage};
    use eframe::egui::{self, Pos2, Rect, Vec2};

    fn click_main(ctx: &egui::Context, pos: Pos2, st: &mut AppState, pal: &palette::Palette, icons: &icons::Icons) -> main_view::MainAction {
        let mut result = main_view::MainAction::None;
        for phase in 0..3 {
            let mut raw = egui::RawInput::default();
            raw.screen_rect = Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(540.0, 660.0)));
            if phase == 1 {
                raw.events.push(egui::Event::PointerMoved(pos));
                raw.events.push(egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed: true, modifiers: Default::default() });
            } else if phase == 2 {
                raw.events.push(egui::Event::PointerMoved(pos));
                raw.events.push(egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed: false, modifiers: Default::default() });
            }
            let mut out = ctx.run(raw, |ctx| {
                egui::CentralPanel::default().frame(egui::Frame::none()).show(ctx, |ui| {
                    let r = Rect::from_min_size(Pos2::ZERO, Vec2::new(540.0, 660.0));
                    let a = main_view::render(ui, r, st, pal, icons);
                    if a != main_view::MainAction::None {
                        result = a;
                    }
                });
            });
            out.textures_delta.clear();
        }
        result
    }

    #[test]
    fn main_primary_click_triggers_start() {
        let ctx = egui::Context::default();
        fonts::setup(&ctx);
        let icons = icons::Icons::load(&ctx);
        let pal = palette::Palette::light();
        let mut st = AppState::new();
        st.stage = Stage::Ready;
        st.total = 1024 * 1024;
        st.files = vec![FileEntry { name: "a.bin".into(), size: 1024 * 1024, done: 0, state: FileState::Wait, done_at: None }];
        // 窗口高 660 时底部主按钮位于 y=602..634，取中心 (474, 618)
        let result = click_main(&ctx, Pos2::new(474.0, 618.0), &mut st, &pal, &icons);
        assert_eq!(result, main_view::MainAction::Start);
    }

    #[test]
    fn input_click_and_type_edits_text() {
        let ctx = egui::Context::default();
        fonts::setup(&ctx);
        let pal = palette::Palette::light();
        let mut text = String::new();
        let win = Vec2::new(400.0, 100.0);
        let rect = Rect::from_min_size(Pos2::new(20.0, 20.0), Vec2::new(200.0, 30.0));
        let pos = rect.center();
        for phase in 0..4 {
            let mut raw = egui::RawInput::default();
            raw.screen_rect = Some(Rect::from_min_size(Pos2::ZERO, win));
            if phase == 1 {
                raw.events.push(egui::Event::PointerMoved(pos));
                raw.events.push(egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed: true, modifiers: Default::default() });
            } else if phase == 2 {
                raw.events.push(egui::Event::PointerMoved(pos));
                raw.events.push(egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed: false, modifiers: Default::default() });
            } else if phase == 3 {
                raw.events.push(egui::Event::Text("abc".to_string()));
            }
            let mut out = ctx.run(raw, |ctx| {
                egui::CentralPanel::default().frame(egui::Frame::none()).show(ctx, |ui| {
                    let _ = widgets::input_at(ui, rect, "test", &mut text, &pal, false, false, false, "");
                });
            });
            out.textures_delta.clear();
        }
        assert_eq!(text, "abc");
    }

    #[test]
    fn config_switch_click_toggles_and_dirty() {
        let ctx = egui::Context::default();
        fonts::setup(&ctx);
        let icons = icons::Icons::load(&ctx);
        let pal = palette::Palette::light();
        let mut cu = config_view::ConfigUi::new(crate::config::Config::default());
        assert!(!cu.dirty());
        for phase in 0..3 {
            let mut raw = egui::RawInput::default();
            raw.screen_rect = Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(560.0, 720.0)));
            let pos = Pos2::new(503.0, 212.0);
            if phase == 1 {
                raw.events.push(egui::Event::PointerMoved(pos));
                raw.events.push(egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed: true, modifiers: Default::default() });
            } else if phase == 2 {
                raw.events.push(egui::Event::PointerMoved(pos));
                raw.events.push(egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed: false, modifiers: Default::default() });
            }
            let mut out = ctx.run(raw, |ctx| {
                egui::CentralPanel::default().frame(egui::Frame::none()).show(ctx, |ui| {
                    let r = Rect::from_min_size(Pos2::ZERO, Vec2::new(560.0, 720.0));
                    let _ = config_view::render(ui, r, &mut cu, &pal, &icons);
                });
            });
            out.textures_delta.clear();
        }
        assert!(!cu.form.no_update_run, "switch should have toggled off");
        assert!(cu.dirty());
    }
}
