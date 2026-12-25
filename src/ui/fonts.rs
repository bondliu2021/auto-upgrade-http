use egui::{self, FontData, FontDefinitions, FontFamily, FontId};
use std::path::PathBuf;

pub fn semibold_family() -> FontFamily {
    FontFamily::Name("semibold".into())
}

pub fn regular(size: f32) -> FontId {
    FontId::new(size, FontFamily::Proportional)
}
pub fn semibold(size: f32) -> FontId {
    FontId::new(size, semibold_family())
}
pub fn mono(size: f32) -> FontId {
    FontId::new(size, FontFamily::Monospace)
}

/// 系统字体目录：优先真实 Windows 目录（兼容系统盘非 C: 的 Win7/精简系统），
/// 再补充用户字体目录，最后回退 `C:\Windows\Fonts`。
fn system_font_dirs() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    let mut push = |p: PathBuf| {
        if !p.as_os_str().is_empty() && !dirs.contains(&p) {
            dirs.push(p);
        }
    };
    for key in ["WINDIR", "SystemRoot"] {
        if let Some(w) = std::env::var_os(key) {
            push(PathBuf::from(w).join("Fonts"));
        }
    }
    if let Some(sd) = std::env::var_os("SystemDrive") {
        let s = PathBuf::from(sd);
        push(s.join("Windows").join("Fonts"));
    }
    if let Some(la) = std::env::var_os("LOCALAPPDATA") {
        push(PathBuf::from(la).join("Microsoft").join("Windows").join("Fonts"));
    }
    push(PathBuf::from(r"C:\Windows\Fonts"));
    dirs
}

fn load_system_font(file: &str) -> Option<Vec<u8>> {
    for dir in system_font_dirs() {
        let p = dir.join(file);
        if let Ok(data) = std::fs::read(&p) {
            if !data.is_empty() {
                return Some(data);
            }
        }
    }
    None
}

/// 在候选系统字体文件中找一个真正含中文字形的 face（支持 .ttf / .otf / .ttc）。
/// 校验解析与字形（'中'、'文'、'，'）后再交给 egui，避免坏字体文件导致启动 panic。
fn load_cjk_font(candidates: &[&str]) -> Option<FontData> {
    for name in candidates {
        for dir in system_font_dirs() {
            let path = dir.join(name);
            let Ok(data) = std::fs::read(&path) else { continue };
            if data.is_empty() {
                continue;
            }
            let count = owned_ttf_parser::fonts_in_collection(&data).unwrap_or(1);
            let mut found = None;
            for idx in 0..count.min(16) {
                let Ok(face) = owned_ttf_parser::Face::parse(&data, idx) else { continue };
                if face.glyph_index('中').is_some()
                    && face.glyph_index('文').is_some()
                    && face.glyph_index('，').is_some()
                    && face.glyph_index('。').is_some()
                {
                    found = Some(idx);
                    break;
                }
            }
            if let Some(index) = found {
                let mut fd = FontData::from_owned(data);
                fd.index = index;
                return Some(fd);
            }
        }
    }
    None
}

pub(crate) fn build_fonts() -> FontDefinitions {
    let mut defs = FontDefinitions::default();

    // 拉丁/等宽：系统 Segoe UI / Consolas（缺失时由系统中文字体或 egui 默认字体兜底）
    if let Some(d) = load_system_font("segoeui.ttf") {
        defs.font_data.insert("segoe".into(), FontData::from_owned(d));
    }
    if let Some(d) = load_system_font("seguisb.ttf").or_else(|| load_system_font("segoeuib.ttf")) {
        defs.font_data.insert("segoe_sb".into(), FontData::from_owned(d));
    }
    if let Some(d) = load_system_font("consola.ttf") {
        defs.font_data.insert("consola".into(), FontData::from_owned(d));
    }

    // 中文：优先 Windows 自带微软雅黑（msyh.ttc/msyhbd.ttc，兼容旧版 msyh.ttf）；
    // 若目标系统没有雅黑，则回退到同属 Windows 自带的黑体/宋体/等线，避免方块。
    let cjk_regular = load_cjk_font(&[
        "msyh.ttc",
        "msyh.ttf",
        "simhei.ttf",
        "simsun.ttc",
        "simsun.ttf",
        "Deng.ttf",
        "msjh.ttc",
        "msjh.ttf",
    ]);
    let cjk_bold = load_cjk_font(&[
        "msyhbd.ttc",
        "msyhbd.ttf",
        "simhei.ttf",
        "Dengb.ttf",
        "msyh.ttc",
        "msyh.ttf",
        "simsun.ttc",
        "simsun.ttf",
        "Deng.ttf",
        "msjhbd.ttc",
        "msjh.ttc",
    ]);

    let has_cjk = cjk_regular.is_some() || cjk_bold.is_some();
    if let Some(fd) = cjk_regular {
        defs.font_data.insert("cjk".into(), fd);
    }
    if let Some(fd) = cjk_bold {
        defs.font_data.insert("cjk_bd".into(), fd);
    }
    if !has_cjk {
        crate::platform::warn_log("未找到系统自带中文字体（msyh/simhei/simsun/Deng），中文可能显示为方块");
    }

    let default_prop = defs
        .families
        .get(&FontFamily::Proportional)
        .cloned()
        .unwrap_or_default();
    let default_mono = defs
        .families
        .get(&FontFamily::Monospace)
        .cloned()
        .unwrap_or_default();

    let mut prop = Vec::new();
    if defs.font_data.contains_key("segoe") {
        prop.push("segoe".to_string());
    }
    if defs.font_data.contains_key("cjk") {
        prop.push("cjk".to_string());
    } else if defs.font_data.contains_key("cjk_bd") {
        prop.push("cjk_bd".to_string());
    }
    for f in &default_prop {
        if !prop.contains(f) {
            prop.push(f.clone());
        }
    }
    defs.families.insert(FontFamily::Proportional, prop);

    let mut sb = Vec::new();
    if defs.font_data.contains_key("segoe_sb") {
        sb.push("segoe_sb".to_string());
    } else if defs.font_data.contains_key("segoe") {
        sb.push("segoe".to_string());
    }
    if defs.font_data.contains_key("cjk_bd") {
        sb.push("cjk_bd".to_string());
    }
    if defs.font_data.contains_key("cjk") {
        sb.push("cjk".to_string());
    }
    for f in &default_prop {
        if !sb.contains(f) {
            sb.push(f.clone());
        }
    }
    defs.families.insert(semibold_family(), sb);

    let mut mon = Vec::new();
    if defs.font_data.contains_key("consola") {
        mon.push("consola".to_string());
    }
    if defs.font_data.contains_key("cjk") {
        mon.push("cjk".to_string());
    } else if defs.font_data.contains_key("cjk_bd") {
        mon.push("cjk_bd".to_string());
    }
    for f in default_mono {
        if !mon.contains(&f) {
            mon.push(f);
        }
    }
    defs.families.insert(FontFamily::Monospace, mon);

    defs
}

pub fn setup(ctx: &egui::Context) {
    ctx.set_fonts(build_fonts());
}

#[cfg(test)]
mod tests {
    use super::*;
    use owned_ttf_parser::{AsFaceRef, OwnedFace};

    #[test]
    fn system_font_dirs_use_windows_dir_first() {
        let dirs = system_font_dirs();
        assert!(!dirs.is_empty());
        if let Some(w) = std::env::var_os("WINDIR") {
            let expected = PathBuf::from(w).join("Fonts");
            assert_eq!(dirs[0], expected);
        }
    }

    #[test]
    fn system_cjk_font_loads_from_msyh_when_present() {
        // 构建/测试机为 Windows 时验证系统微软雅黑可被正确解析并含中文字形；
        // 若当前环境没有雅黑，则至少确认不会 panic 且返回 Option。
        if let Some(data) = load_system_font("msyh.ttc").or_else(|| load_system_font("msyh.ttf")) {
            let count = owned_ttf_parser::fonts_in_collection(&data).unwrap_or(1);
            let mut ok = false;
            for idx in 0..count.min(16) {
                if let Ok(face) = OwnedFace::from_vec(data.clone(), idx) {
                    let f = face.as_face_ref();
                    if f.glyph_index('中').is_some() && f.glyph_index('文').is_some() {
                        ok = true;
                        break;
                    }
                }
            }
            assert!(ok, "msyh.ttc/ttf exists but contains no usable Chinese glyph");
        }
        // 通过统一构建函数确认字体族列表始终可构建（不因字体缺失 panic）
        let defs = build_fonts();
        assert!(defs.families.contains_key(&FontFamily::Proportional));
        assert!(defs.families.contains_key(&semibold_family()));
        assert!(defs.families.contains_key(&FontFamily::Monospace));
    }
}
