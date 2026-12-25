//! 自建 winit + egui-winit + Direct3D 11 运行器（替代 eframe）。
//! 仅支持单窗口（ROOT viewport），完整转发输入/IME/剪贴板等事件给 egui。

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::{Arc, Mutex};
use std::time::Instant;

use egui::{ViewportBuilder, ViewportId, ViewportInfo};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use winit::event::{DeviceEvent, Event, StartCause, WindowEvent};
use winit::event_loop::{ControlFlow, EventLoopBuilder};
use winit::window::Window;

use crate::app::{self, App};
use crate::config::Config;
use crate::render_d3d11::D3d11Renderer;
use crate::worker::WorkerHandle;

enum UserEvent {
    Wake,
}

fn load_window_icon() -> Option<egui::IconData> {
    // 运行时窗口/任务栏图标与 exe PE 资源图标同源：assets/app.ico
    let bytes = include_bytes!("../assets/app.ico");
    let img = image::load_from_memory_with_format(bytes, image::ImageFormat::Ico).ok()?.to_rgba8();
    let (w, h) = img.dimensions();
    Some(egui::IconData { rgba: img.into_raw(), width: w, height: h })
}

struct FrameOut {
    screenshot: Option<egui::ColorImage>,
    close: bool,
}

#[allow(clippy::too_many_arguments)]
fn render_frame(
    egui_ctx: &egui::Context,
    window: &Window,
    state: &mut egui_winit::State,
    viewport_info: &mut ViewportInfo,
    app: &mut App,
    renderer: &mut D3d11Renderer,
    screenshot_requested: &mut bool,
    start: Instant,
) -> Result<FrameOut, String> {
    egui_winit::update_viewport_info(viewport_info, egui_ctx, window);
    let mut raw_input = state.take_egui_input(window);
    raw_input.viewports = [(ViewportId::ROOT, viewport_info.clone())].into_iter().collect();
    raw_input.time = Some(start.elapsed().as_secs_f64());

    let close_requested = raw_input.viewport().close_requested();
    let full_output = egui_ctx.run(raw_input, |ctx| {
        app.update(ctx);
    });
    viewport_info.events.clear();

    state.handle_platform_output(window, full_output.platform_output);

    let ppp = full_output.pixels_per_point;
    let primitives = egui_ctx.tessellate(full_output.shapes, ppp);
    let capture = std::mem::take(screenshot_requested);
    let screenshot = renderer.paint(ppp, &primitives, &full_output.textures_delta, capture)?;

    let mut cancel_close = false;
    for (vid, vp_out) in full_output.viewport_output {
        if vid != ViewportId::ROOT {
            continue;
        }
        if vp_out.commands.contains(&egui::ViewportCommand::CancelClose) {
            cancel_close = true;
        }
        egui_winit::process_viewport_commands(
            egui_ctx,
            viewport_info,
            vp_out.commands,
            window,
            true,
            screenshot_requested,
        );
    }

    Ok(FrameOut {
        screenshot,
        close: close_requested && !cancel_close,
    })
}

pub fn run(
    cfg: Config,
    worker: WorkerHandle,
    initial_mode: app::Mode,
    config_only: bool,
) -> Result<(), String> {
    let init_size = app::size_for(initial_mode);
    let pre_pos = crate::platform::initial_center_position(init_size.x, init_size.y);
    let pre_centered = pre_pos.is_some();

    let event_loop = EventLoopBuilder::<UserEvent>::with_user_event()
        .build()
        .map_err(|e| format!("创建事件循环失败：{e}"))?;
    let proxy = event_loop.create_proxy();

    let egui_ctx = egui::Context::default();
    egui_ctx.set_embed_viewports(false);

    // egui 的 repaint 回调（可在任意线程触发）→ 唤醒事件循环
    let scheduled: Arc<Mutex<Option<Instant>>> = Arc::new(Mutex::new(None));
    {
        let scheduled = scheduled.clone();
        let proxy = proxy.clone();
        egui_ctx.set_request_repaint_callback(move |info| {
            let when = Instant::now() + info.delay;
            let mut s = scheduled.lock().unwrap();
            *s = Some(match *s {
                Some(t) => t.min(when),
                None => when,
            });
            drop(s);
            let _ = proxy.send_event(UserEvent::Wake);
        });
    }

    let mut viewport = ViewportBuilder::default()
        .with_title("W11 自动升级")
        .with_inner_size(init_size)
        .with_decorations(false)
        .with_resizable(false)
        .with_transparent(false)
        .with_taskbar(true)
        .with_visible(false);
    if let Some(icon) = load_window_icon() {
        viewport = viewport.with_icon(icon);
    }
    if let Some((x, y)) = pre_pos {
        viewport = viewport.with_position(egui::pos2(x, y));
    }

    let window = egui_winit::create_window(&egui_ctx, &event_loop, &viewport)
        .map_err(|e| format!("创建窗口失败：{e}"))?;
    let hwnd = match window.window_handle().map(|h| h.as_raw()) {
        Ok(RawWindowHandle::Win32(h)) => h.hwnd.get() as isize,
        _ => 0,
    };
    let size = window.inner_size();
    let mut renderer = D3d11Renderer::new(hwnd, size.width, size.height)?;

    let mut state = egui_winit::State::new(
        egui_ctx.clone(),
        ViewportId::ROOT,
        &event_loop,
        Some(window.scale_factor() as f32),
        Some(8192),
    );
    let mut viewport_info = ViewportInfo {
        minimized: window.is_minimized(),
        maximized: Some(window.is_maximized()),
        ..Default::default()
    };
    let mut app = App::new(&egui_ctx, hwnd, cfg, worker, initial_mode, config_only, pre_centered);

    let start = Instant::now();
    let mut screenshot_requested = false;
    let mut first_frame = true;
    let fatal: Rc<RefCell<Option<String>>> = Rc::new(RefCell::new(None));
    let fatal_cb = fatal.clone();

    let run_res = event_loop.run(move |event, elwt| {
        macro_rules! paint_frame {
            () => {{
                match render_frame(
                    &egui_ctx,
                    &window,
                    &mut state,
                    &mut viewport_info,
                    &mut app,
                    &mut renderer,
                    &mut screenshot_requested,
                    start,
                ) {
                    Ok(out) => {
                        if let Some(img) = out.screenshot {
                            state.egui_input_mut().events.push(egui::Event::Screenshot {
                                viewport_id: ViewportId::ROOT,
                                image: img.into(),
                            });
                        }
                        if first_frame {
                            first_frame = false;
                            window.set_visible(true);
                        }
                        if out.close {
                            elwt.exit();
                        }
                    }
                    Err(e) => {
                        *fatal_cb.borrow_mut() = Some(e);
                        elwt.exit();
                    }
                }
            }};
        }

        match event {
            Event::Resumed | Event::NewEvents(StartCause::Init) => {
                if first_frame {
                    paint_frame!();
                } else {
                    window.request_redraw();
                }
            }
            Event::NewEvents(StartCause::ResumeTimeReached { .. }) => {
                let due = *scheduled.lock().unwrap();
                if let Some(due) = due {
                    if due <= Instant::now() {
                        *scheduled.lock().unwrap() = None;
                        window.request_redraw();
                    } else {
                        elwt.set_control_flow(ControlFlow::WaitUntil(due));
                    }
                }
            }
            Event::AboutToWait => {
                if first_frame {
                    paint_frame!();
                }
                let due = *scheduled.lock().unwrap();
                if let Some(due) = due {
                    if due <= Instant::now() {
                        *scheduled.lock().unwrap() = None;
                        window.request_redraw();
                    } else {
                        elwt.set_control_flow(ControlFlow::WaitUntil(due));
                    }
                }
            }
            Event::UserEvent(UserEvent::Wake) => {
                let due = *scheduled.lock().unwrap();
                if let Some(due) = due {
                    if due <= Instant::now() {
                        *scheduled.lock().unwrap() = None;
                        window.request_redraw();
                    } else {
                        elwt.set_control_flow(ControlFlow::WaitUntil(due));
                    }
                }
            }
            Event::DeviceEvent { event: DeviceEvent::MouseMotion { delta }, .. } => {
                state.on_mouse_motion(delta);
                window.request_redraw();
            }
            Event::WindowEvent { window_id, event } if window_id == window.id() => match event {
                WindowEvent::RedrawRequested => paint_frame!(),
                WindowEvent::Resized(new_size) => {
                    let _ = state.on_window_event(&window, &WindowEvent::Resized(new_size));
                    renderer.resize(new_size.width, new_size.height);
                    window.request_redraw();
                }
                WindowEvent::CloseRequested => {
                    viewport_info.events.push(egui::ViewportEvent::Close);
                    window.request_redraw();
                }
                other => {
                    let resp = state.on_window_event(&window, &other);
                    if resp.repaint {
                        window.request_redraw();
                    }
                }
            },
            _ => {}
        }
    });

    if let Some(e) = fatal.borrow_mut().take() {
        return Err(e);
    }
    run_res.map_err(|e| format!("事件循环异常：{e}"))
}
