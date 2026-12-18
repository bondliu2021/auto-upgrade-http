#![windows_subsystem = "windows"]
#![allow(non_snake_case)]

mod app;
mod config;
mod events;
mod net;
mod platform;
mod state;
mod sync;
mod ui;
mod util;
mod worker;

use eframe::egui;
use std::ffi::OsString;
use std::path::PathBuf;

/// 内嵌 Mesa3D llvmpipe 软件 OpenGL（Qt 5.5 era opengl32sw.dll，Mesa 11.2.2，OpenGL 3.0 / GLSL 1.30）。
/// Windows 7 默认 GDI Generic 仅 OpenGL 1.1，eframe/egui_glow 要求 OpenGL 2.0+；
/// 缺少可用显卡驱动时在 exe 同目录释放为 opengl32.dll，由 Windows 应用目录优先加载。
const SOFT_GL_DLL: &[u8] = include_bytes!("../assets/opengl32sw.dll");
const SOFT_GL_FILE: &str = "opengl32.dll";
const GL_CHILD_ENV: &str = "W11_UPGRADE_GL_CHILD";
const FORCE_SOFT_GL_ENV: &str = "W11_UPGRADE_FORCE_SOFT_GL";

fn load_window_icon() -> Option<egui::IconData> {
    // 运行时窗口/任务栏图标与 exe PE 资源图标同源：assets/app.ico
    let bytes = include_bytes!("../assets/app.ico");
    let img = image::load_from_memory_with_format(bytes, image::ImageFormat::Ico).ok()?.to_rgba8();
    let (w, h) = img.dimensions();
    Some(egui::IconData { rgba: img.into_raw(), width: w, height: h })
}

#[cfg(windows)]
fn message_box(title: &str, text: &str) {
    use std::os::windows::ffi::OsStrExt;
    fn wide(s: &str) -> Vec<u16> {
        std::ffi::OsStr::new(s).encode_wide().chain(std::iter::once(0)).collect()
    }
    let t = wide(title);
    let m = wide(text);
    unsafe {
        winapi::um::winuser::MessageBoxW(std::ptr::null_mut(), m.as_ptr(), t.as_ptr(), 0x10);
    }
}

#[cfg(not(windows))]
fn message_box(_title: &str, _text: &str) {}

fn soft_gl_path() -> Option<PathBuf> {
    std::env::current_exe().ok().and_then(|p| p.parent().map(|d| d.join(SOFT_GL_FILE)))
}

/// 将内嵌软件 OpenGL 释放到 exe 所在目录。返回 true 表示本次新写入。
fn ensure_soft_gl() -> Result<bool, String> {
    let Some(target) = soft_gl_path() else {
        return Err("无法定位程序所在目录".into());
    };
    if let Ok(meta) = std::fs::metadata(&target) {
        if meta.len() == SOFT_GL_DLL.len() as u64 {
            return Ok(false);
        }
        let _ = std::fs::remove_file(&target);
    }
    let dir = target.parent().map(|p| p.to_path_buf()).unwrap_or_default();
    let tmp = dir.join("opengl32.dll.new");
    {
        use std::io::Write;
        let mut f = std::fs::File::create(&tmp).map_err(|e| format!("无法在程序目录写入软件 OpenGL（请检查目录写权限）：{e}"))?;
        f.write_all(SOFT_GL_DLL).map_err(|e| format!("释放软件 OpenGL 失败：{e}"))?;
        f.flush().ok();
        f.sync_all().ok();
    }
    std::fs::rename(&tmp, &target).map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        format!("释放软件 OpenGL 失败（请检查程序目录写权限）：{e}")
    })?;
    Ok(true)
}

fn relaunch_with_soft_gl() -> Result<(), String> {
    let exe = std::env::current_exe().map_err(|e| format!("无法定位程序文件：{e}"))?;
    let args: Vec<OsString> = std::env::args_os().skip(1).collect();
    let mut cmd = std::process::Command::new(&exe);
    cmd.args(&args);
    cmd.env(GL_CHILD_ENV, "1");
    if let Ok(cwd) = std::env::current_dir() {
        cmd.current_dir(cwd);
    }
    cmd.spawn().map(|_| ()).map_err(|e| format!("无法启动图形兼容模式：{e}"))
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let config_only = args.iter().any(|a| a.eq_ignore_ascii_case("/config") || a.eq_ignore_ascii_case("--config"));
    let force = args.iter().any(|a| a.eq_ignore_ascii_case("/force") || a.eq_ignore_ascii_case("--force"));
    let _silent = args.iter().any(|a| a.eq_ignore_ascii_case("/silent"));

    let cfg = config::load();
    if !config_only && !cfg.auto_check {
        // 启动时检查更新 = 关：跳过检查直接运行目标程序并退出
        match sync::run_target(&cfg) {
            Ok(()) => std::process::exit(0),
            Err(e) => {
                platform::warn_log(&format!("跳过检查直接运行失败: {e}"));
                std::process::exit(2);
            }
        }
    }

    let is_child = std::env::var_os(GL_CHILD_ENV).is_some();
    let force_soft = std::env::var(FORCE_SOFT_GL_ENV).map(|v| v == "1" || v.eq_ignore_ascii_case("true")).unwrap_or(false);
    let win_build = platform::windows_build_number();
    let need_soft = force_soft || (win_build > 0 && win_build < 9200); // Windows 7/2008 R2 = 7601

    if !is_child && need_soft {
        match ensure_soft_gl() {
            Ok(wrote) => {
                if wrote {
                    if let Err(e) = relaunch_with_soft_gl() {
                        platform::warn_log(&format!("启动软件 OpenGL 兼容模式失败: {e}"));
                        message_box("W11Upgrade 启动失败", &e);
                        std::process::exit(1);
                    }
                    std::process::exit(0);
                }
            }
            Err(e) => {
                platform::warn_log(&format!("软件 OpenGL 准备失败: {e}"));
                message_box("W11Upgrade 启动失败", &e);
                std::process::exit(1);
            }
        }
    }

    // 记录未捕获 panic 到运行日志（Windows GUI 子系统没有控制台，便于排查）
    let default_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        platform::warn_log(&format!("panic: {info}"));
        default_hook(info);
    }));

    let initial_mode = if config_only { app::Mode::Config } else { app::Mode::Check };
    let worker = worker::spawn(cfg.clone(), force, !config_only);

    let mut viewport = egui::ViewportBuilder::default()
        .with_title("W11 自动升级")
        .with_inner_size(app::size_for(initial_mode))
        .with_decorations(false)
        .with_resizable(false)
        .with_transparent(false)
        .with_taskbar(true);
    if let Some(icon) = load_window_icon() {
        viewport = viewport.with_icon(icon);
    }
    let mut options = eframe::NativeOptions {
        viewport,
        renderer: eframe::Renderer::Glow,
        centered: false,
        ..Default::default()
    };
    options.persist_window = false;

    let init_size = app::size_for(initial_mode);
    let pre_pos = platform::initial_center_position(init_size.x, init_size.y);
    if let Some((x, y)) = pre_pos {
        options.window_builder = Some(Box::new(move |vp| vp.with_position(egui::pos2(x, y))));
    }
    let pre_centered = pre_pos.is_some();

    let result = eframe::run_native(
        "W11Upgrade",
        options,
        Box::new(move |cc| Box::new(app::App::new(cc, cfg, worker, initial_mode, config_only, pre_centered))),
    );
    if let Err(e) = result {
        platform::warn_log(&format!("图形初始化失败: {e}"));
        if !is_child {
            match ensure_soft_gl() {
                Ok(_) => {
                    if relaunch_with_soft_gl().is_ok() {
                        std::process::exit(0);
                    }
                }
                Err(e2) => {
                    platform::warn_log(&format!("软件 OpenGL 准备失败: {e2}"));
                }
            }
        }
        message_box("W11Upgrade 启动失败", &format!("图形初始化失败：{e}"));
        std::process::exit(1);
    }
}
