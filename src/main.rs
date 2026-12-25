#![windows_subsystem = "windows"]
#![allow(non_snake_case)]

mod app;
mod config;
mod events;
mod net;
mod platform;
mod render_d3d11;
mod runner;
mod state;
mod sync;
mod ui;
mod util;
mod worker;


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

    // 记录未捕获 panic 到运行日志（Windows GUI 子系统没有控制台，便于排查）
    let default_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        platform::warn_log(&format!("panic: {info}"));
        default_hook(info);
    }));

    let initial_mode = if config_only { app::Mode::Config } else { app::Mode::Check };
    let worker = worker::spawn(cfg.clone(), force, !config_only);

    if let Err(e) = runner::run(cfg, worker, initial_mode, config_only) {
        platform::warn_log(&format!("图形初始化失败: {e}"));
        message_box(
            "W11Upgrade 启动失败",
            &format!("图形初始化失败（需要 Direct3D 11 支持）：{e}"),
        );
        std::process::exit(1);
    }
}
