use eframe::egui::{self, Color32, ColorImage, Pos2, Rect, TextureHandle, TextureOptions, Vec2};
use std::cell::RefCell;
use std::collections::HashMap;

pub struct Icons {
    sources: HashMap<&'static str, image::RgbaImage>,
    cache: RefCell<HashMap<(String, u32, u32), TextureHandle>>,
}

macro_rules! icon_bytes {
    ($name:literal, $file:literal) => {
        ($name, include_bytes!(concat!("../../assets/icons/", $file)) as &[u8])
    };
}

fn decode_png(bytes: &[u8]) -> Option<image::RgbaImage> {
    let img = image::load_from_memory_with_format(bytes, image::ImageFormat::Png).ok()?;
    Some(img.to_rgba8())
}

/// 高质量缩小图标：按预乘 alpha 重采样，避免透明边缘出现黑边/暗边。
fn resize_icon(src: &image::RgbaImage, w: u32, h: u32) -> image::RgbaImage {
    let (sw, sh) = src.dimensions();
    if sw == w && sh == h {
        return src.clone();
    }
    let mut pre = image::RgbaImage::new(sw, sh);
    for (x, y, p) in src.enumerate_pixels() {
        let a = p[3] as u32;
        let mul = |c: u8| -> u8 { ((c as u32 * a + 127) / 255) as u8 };
        pre.put_pixel(x, y, image::Rgba([mul(p[0]), mul(p[1]), mul(p[2]), p[3]]));
    }
    let resized = image::imageops::resize(&pre, w, h, image::imageops::FilterType::Lanczos3);
    let mut out = image::RgbaImage::new(w, h);
    for (x, y, p) in resized.enumerate_pixels() {
        let a = p[3] as u32;
        if a == 0 {
            out.put_pixel(x, y, image::Rgba([0, 0, 0, 0]));
        } else {
            let un = |c: u32| -> u8 { ((c * 255 + a / 2) / a).min(255) as u8 };
            out.put_pixel(
                x,
                y,
                image::Rgba([un(p[0] as u32), un(p[1] as u32), un(p[2] as u32), p[3]]),
            );
        }
    }
    out
}

fn to_color_image(img: &image::RgbaImage) -> ColorImage {
    let (w, h) = img.dimensions();
    let pixels: Vec<Color32> = img
        .pixels()
        .map(|p| Color32::from_rgba_unmultiplied(p[0], p[1], p[2], p[3]))
        .collect();
    ColorImage { size: [w as usize, h as usize], pixels }
}

impl Icons {
    pub fn load(_ctx: &egui::Context) -> Self {
        let list: Vec<(&'static str, &[u8])> = vec![
            icon_bytes!("gear", "gear.png"),
            icon_bytes!("sun", "sun.png"),
            icon_bytes!("moon", "moon.png"),
            icon_bytes!("half", "half.png"),
            icon_bytes!("check", "check.png"),
            icon_bytes!("cross", "cross.png"),
            icon_bytes!("close", "close.png"),
            icon_bytes!("minus", "minus.png"),
            icon_bytes!("arrow", "arrow.png"),
            icon_bytes!("circle", "circle.png"),
            icon_bytes!("pause", "pause.png"),
        ];
        let mut sources = HashMap::new();
        for (name, bytes) in list {
            match decode_png(bytes) {
                Some(img) => {
                    sources.insert(name, img);
                }
                None => {
                    crate::platform::warn_log(&format!("图标解码失败: {name}"));
                }
            }
        }
        // 所有窗口的标题栏/任务栏/exe 图标统一来自 assets/app.ico。
        let app_bytes: &[u8] = include_bytes!("../../assets/app.ico");
        match image::load_from_memory_with_format(app_bytes, image::ImageFormat::Ico).ok().map(|i| i.to_rgba8()) {
            Some(img) => {
                sources.insert("app", img);
            }
            None => {
                crate::platform::warn_log("图标解码失败: app.ico");
            }
        }
        Self { sources, cache: RefCell::new(HashMap::new()) }
    }

    fn texture_for(&self, ctx: &egui::Context, name: &str, w: u32, h: u32) -> Option<TextureHandle> {
        let key = (name.to_string(), w, h);
        if let Some(t) = self.cache.borrow().get(&key) {
            return Some(t.clone());
        }
        let src = self.sources.get(name)?;
        let img = resize_icon(src, w, h);
        let tex = ctx.load_texture(format!("ico-{name}-{w}x{h}"), to_color_image(&img), TextureOptions::NEAREST);
        self.cache.borrow_mut().insert(key, tex.clone());
        Some(tex)
    }

    pub fn paint(&self, painter: &egui::Painter, name: &str, rect: Rect, tint: Color32) {
        let ppp = painter.ctx().pixels_per_point();
        // 目标物理像素尺寸 + 对齐物理像素网格，保证 1:1 纹素映射、不糊边。
        let w_px = ((rect.width() * ppp).round() as u32).max(1);
        let h_px = ((rect.height() * ppp).round() as u32).max(1);
        let left_px = (rect.left() * ppp).round();
        let top_px = (rect.top() * ppp).round();
        let snapped = Rect::from_min_size(
            Pos2::new(left_px / ppp, top_px / ppp),
            Vec2::new(w_px as f32 / ppp, h_px as f32 / ppp),
        );
        if let Some(tex) = self.texture_for(painter.ctx(), name, w_px, h_px) {
            let uv = Rect::from_min_max(Pos2::new(0.0, 0.0), Pos2::new(1.0, 1.0));
            painter.image(tex.id(), snapped, uv, tint);
        } else {
            // fallback: simple shape
            painter.circle_filled(snapped.center(), snapped.width().min(snapped.height()) * 0.35, tint);
        }
    }
}
