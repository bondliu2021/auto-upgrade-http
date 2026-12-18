use eframe::egui::Color32;

fn rgba(r: u8, g: u8, b: u8, a: f32) -> Color32 {
    Color32::from_rgba_unmultiplied(r, g, b, (a * 255.0).round() as u8)
}
fn rgb(r: u8, g: u8, b: u8) -> Color32 {
    Color32::from_rgb(r, g, b)
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ThemePref {
    Light,
    Dark,
    System,
}

impl ThemePref {
    pub fn as_str(&self) -> &'static str {
        match self {
            ThemePref::Light => "light",
            ThemePref::Dark => "dark",
            ThemePref::System => "system",
        }
    }
    pub fn from_str(s: &str) -> Self {
        match s {
            "light" => ThemePref::Light,
            "dark" => ThemePref::Dark,
            _ => ThemePref::System,
        }
    }
}

#[derive(Clone, Copy, Debug)]
#[allow(dead_code)]
pub struct Palette {
    pub dark: bool,
    pub accent: Color32,
    pub accent_hover: Color32,
    pub accent_press: Color32,
    pub accent_fg: Color32,
    pub mica: Color32,
    pub titlebar_bg: Color32,
    pub layer: Color32,
    pub layer_alt: Color32,
    pub card_stroke: Color32,
    pub divider: Color32,
    pub text: Color32,
    pub text2: Color32,
    pub text3: Color32,
    pub text_disabled: Color32,
    pub ctrl_border: Color32,
    pub ctrl_border_hov: Color32,
    pub fill_hover: Color32,
    pub fill_press: Color32,
    pub btn_fill: Color32,
    pub btn_border: Color32,
    pub btn_fill_hover: Color32,
    pub btn_fill_press: Color32,
    pub btn_shadow: Color32,
    pub success: Color32,
    pub success_fg: Color32,
    pub critical: Color32,
    pub critical_fg: Color32,
}

impl Palette {
    pub fn light() -> Self {
        Self {
            dark: false,
            accent: rgb(0x00, 0x67, 0xC0),
            accent_hover: rgb(0x00, 0x5A, 0x9E),
            accent_press: rgb(0x00, 0x4E, 0x8C),
            accent_fg: rgb(0xFF, 0xFF, 0xFF),
            mica: rgb(0xF3, 0xF3, 0xF3),
            titlebar_bg: rgb(0xEA, 0xEA, 0xEA),
            layer: rgb(0xFF, 0xFF, 0xFF),
            layer_alt: rgb(0xF6, 0xF6, 0xF6),
            card_stroke: rgba(0, 0, 0, 0.06),
            divider: rgba(0, 0, 0, 0.08),
            text: rgb(0x1B, 0x1B, 0x1B),
            text2: rgb(0x5D, 0x5D, 0x5D),
            text3: rgb(0x79, 0x79, 0x79),
            text_disabled: rgb(0xA6, 0xA6, 0xA6),
            ctrl_border: rgb(0xC8, 0xC8, 0xC8),
            ctrl_border_hov: rgb(0xB3, 0xB3, 0xB3),
            fill_hover: rgba(0, 0, 0, 0.04),
            fill_press: rgba(0, 0, 0, 0.08),
            btn_fill: rgb(0xFF, 0xFF, 0xFF),
            btn_border: rgba(0, 0, 0, 0.11),
            btn_fill_hover: rgb(0xF8, 0xF8, 0xF8),
            btn_fill_press: rgb(0xF1, 0xF1, 0xF1),
            btn_shadow: rgba(0, 0, 0, 0.05),
            success: rgb(0x0F, 0x7B, 0x0F),
            success_fg: rgb(0xFF, 0xFF, 0xFF),
            critical: rgb(0xC4, 0x2B, 0x1C),
            critical_fg: rgb(0xFF, 0xFF, 0xFF),
        }
    }

    pub fn dark() -> Self {
        Self {
            dark: true,
            accent: rgb(0x4C, 0xC2, 0xFF),
            accent_hover: rgb(0x6C, 0xCB, 0xFF),
            accent_press: rgb(0x2B, 0xA7, 0xE8),
            accent_fg: rgb(0x00, 0x00, 0x00),
            mica: rgb(0x20, 0x20, 0x20),
            titlebar_bg: rgb(0x1A, 0x1A, 0x1A),
            layer: rgb(0x2C, 0x2C, 0x2C),
            layer_alt: rgb(0x33, 0x33, 0x33),
            card_stroke: rgba(255, 255, 255, 0.06),
            divider: rgba(255, 255, 255, 0.08),
            text: rgb(0xFF, 0xFF, 0xFF),
            text2: rgb(0xC5, 0xC5, 0xC5),
            text3: rgb(0x8B, 0x8B, 0x8B),
            text_disabled: rgb(0x5D, 0x5D, 0x5D),
            ctrl_border: rgb(0x5D, 0x5D, 0x5D),
            ctrl_border_hov: rgb(0x75, 0x75, 0x75),
            fill_hover: rgba(255, 255, 255, 0.06),
            fill_press: rgba(255, 255, 255, 0.09),
            btn_fill: rgba(255, 255, 255, 0.06),
            btn_border: rgba(255, 255, 255, 0.10),
            btn_fill_hover: rgba(255, 255, 255, 0.09),
            btn_fill_press: rgba(255, 255, 255, 0.04),
            btn_shadow: rgba(255, 255, 255, 0.03),
            success: rgb(0x6C, 0xCB, 0x5F),
            success_fg: rgb(0x0B, 0x3D, 0x0B),
            critical: rgb(0xFF, 0x99, 0xA4),
            critical_fg: rgb(0x4A, 0x0D, 0x08),
        }
    }

    pub fn resolve(pref: ThemePref) -> Self {
        match pref {
            ThemePref::Light => Self::light(),
            ThemePref::Dark => Self::dark(),
            ThemePref::System => {
                if crate::platform::apps_use_light_theme() {
                    Self::light()
                } else {
                    Self::dark()
                }
            }
        }
    }

    pub fn with_alpha(&self, c: Color32, a: f32) -> Color32 {
        let [r, g, b, _] = c.to_srgba_unmultiplied();
        Color32::from_rgba_unmultiplied(r, g, b, (a.clamp(0.0, 1.0) * 255.0).round() as u8)
    }
}

/// Linear blend between two colors (t in 0..1).
pub fn mix(a: Color32, b: Color32, t: f32) -> Color32 {
    let [ar, ag, ab, aa] = a.to_srgba_unmultiplied();
    let [br, bg, bb, ba] = b.to_srgba_unmultiplied();
    let t = t.clamp(0.0, 1.0);
    Color32::from_rgba_unmultiplied(
        (ar as f32 + (br as f32 - ar as f32) * t).round() as u8,
        (ag as f32 + (bg as f32 - ag as f32) * t).round() as u8,
        (ab as f32 + (bb as f32 - ab as f32) * t).round() as u8,
        (aa as f32 + (ba as f32 - aa as f32) * t).round() as u8,
    )
}
