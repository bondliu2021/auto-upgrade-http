use eframe::egui::{self, FontData, FontDefinitions, FontFamily, FontId};
use std::path::PathBuf;

/// 内嵌 Noto Sans SC（OFL 1.1），保证 Win7 等无中文字体/无微软雅黑的环境中文不会显示为方块。
const EMBEDDED_CJK_REGULAR: &[u8] = include_bytes!("../../assets/fonts/NotoSansSC-Regular.otf");
const EMBEDDED_CJK_BOLD: &[u8] = include_bytes!("../../assets/fonts/NotoSansSC-Bold.otf");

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

fn system_font_dirs() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    if let Some(windir) = std::env::var_os("WINDIR") {
        dirs.push(PathBuf::from(windir).join("Fonts"));
    }
    if let Some(sysroot) = std::env::var_os("SystemRoot") {
        let p = PathBuf::from(sysroot).join("Fonts");
        if !dirs.contains(&p) {
            dirs.push(p);
        }
    }
    let fallback = PathBuf::from(r"C:\Windows\Fonts");
    if !dirs.contains(&fallback) {
        dirs.push(fallback);
    }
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

pub(crate) fn build_fonts() -> FontDefinitions {
    let mut defs = FontDefinitions::default();

    // 拉丁/等宽优先使用系统字体（缺失时自动由内嵌 Noto Sans SC 兜底）
    if let Some(d) = load_system_font("segoeui.ttf") {
        defs.font_data.insert("segoe".into(), FontData::from_owned(d));
    }
    if let Some(d) = load_system_font("seguisb.ttf").or_else(|| load_system_font("segoeuib.ttf")) {
        defs.font_data.insert("segoe_sb".into(), FontData::from_owned(d));
    }
    if let Some(d) = load_system_font("consola.ttf") {
        defs.font_data.insert("consola".into(), FontData::from_owned(d));
    }

    // 中文/全角标点始终使用内嵌字体（不依赖系统是否安装 msyh.ttc/simhei.ttf）
    defs.font_data
        .insert("noto_cjk".into(), FontData::from_static(EMBEDDED_CJK_REGULAR));
    defs.font_data
        .insert("noto_cjk_bd".into(), FontData::from_static(EMBEDDED_CJK_BOLD));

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
    prop.push("noto_cjk".to_string());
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
    sb.push("noto_cjk_bd".to_string());
    sb.push("noto_cjk".to_string());
    for f in &default_prop {
        if !sb.contains(f) {
            sb.push(f.to_string());
        }
    }
    defs.families.insert(semibold_family(), sb);

    let mut mon = Vec::new();
    if defs.font_data.contains_key("consola") {
        mon.push("consola".to_string());
    }
    mon.push("noto_cjk".to_string());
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
    use ab_glyph::{Font, FontVec};

    fn collect_source_cjk() -> Vec<char> {
        fn walk(dir: &std::path::Path, out: &mut std::collections::BTreeSet<char>) {
            let Ok(rd) = std::fs::read_dir(dir) else { return };
            for ent in rd.flatten() {
                let p = ent.path();
                if p.is_dir() {
                    walk(&p, out);
                } else if p.extension().and_then(|s| s.to_str()) == Some("rs") {
                    if let Ok(s) = std::fs::read_to_string(&p) {
                        for ch in s.chars() {
                            let u = ch as u32;
                            let is_cjk = (0x3400..=0x9FFF).contains(&u)
                                || (0xF900..=0xFAFF).contains(&u)
                                || (0x20000..=0x2FA1F).contains(&u)
                                || (0x3000..=0x303F).contains(&u)
                                || (0xFF00..=0xFFEF).contains(&u)
                                || matches!(ch, '“' | '”' | '‘' | '’' | '…' | '—' | '·');
                            if is_cjk {
                                out.insert(ch);
                            }
                        }
                    }
                }
            }
        }
        // 测试工作目录为 crate 根（upgrade/）
        let mut out = std::collections::BTreeSet::new();
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        walk(&root, &mut out);
        out.into_iter().collect()
    }

    #[test]
    fn embedded_cjk_fonts_parse_and_cover_source_chars() {
        let reg = FontVec::try_from_vec(EMBEDDED_CJK_REGULAR.to_vec()).expect("regular OTF parse");
        let bd = FontVec::try_from_vec(EMBEDDED_CJK_BOLD.to_vec()).expect("bold OTF parse");
        assert!(reg.glyph_count() > 20000);
        assert!(bd.glyph_count() > 20000);
        let chars = collect_source_cjk();
        assert!(chars.len() > 200, "expected lots of Chinese chars, got {}", chars.len());
        let mut missing = Vec::new();
        for ch in chars {
            if reg.glyph_id(ch).0 == 0 || bd.glyph_id(ch).0 == 0 {
                missing.push(ch);
            }
        }
        assert!(missing.is_empty(), "missing glyphs: {:?}", missing);
        // 字形轮廓能真正栅格化（防止只有 cmap 占位）
        for ch in ['中', '文', '升', '级', '更', '新', '设', '置', '，', '。', '：'] {
            let g = reg.glyph_id(ch).with_scale(18.0);
            let og = reg.outline_glyph(g).unwrap_or_else(|| panic!("no outline for {ch:?}"));
            let b = og.px_bounds();
            assert!(b.width() > 0.5 && b.height() > 0.5, "empty glyph for {ch:?}: {b:?}");
            let gb = bd.glyph_id(ch).with_scale(18.0);
            assert!(bd.outline_glyph(gb).is_some(), "no bold outline for {ch:?}");
        }
    }

    #[test]
    fn font_families_include_embedded_cjk_before_fallbacks() {
        let defs = build_fonts();
        assert!(defs.font_data.contains_key("noto_cjk"));
        assert!(defs.font_data.contains_key("noto_cjk_bd"));
        let prop = defs.families.get(&FontFamily::Proportional).unwrap();
        assert!(prop.contains(&"noto_cjk".to_string()));
        let sb = defs.families.get(&semibold_family()).unwrap();
        assert!(sb.contains(&"noto_cjk_bd".to_string()));
        assert!(sb.contains(&"noto_cjk".to_string()));
        let mono = defs.families.get(&FontFamily::Monospace).unwrap();
        assert!(mono.contains(&"noto_cjk".to_string()));
        // 默认字体族（Ubuntu/Hack 等）仍保留兜底
        assert!(prop.len() >= 2 && mono.len() >= 2);
    }
}
