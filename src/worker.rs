use crate::config::{self, Config};
use crate::events::{Command, Control, Event, RemoteFile, StepState};
use crate::net::{Http, Throttle};
use crate::sync::{self, DownloadLog};
use crate::util;
use flume::{Receiver, Sender};
use std::collections::{HashSet, VecDeque};
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

pub struct WorkerHandle {
    pub cmd_tx: Sender<Command>,
    pub evt_rx: Receiver<Event>,
}

pub fn spawn(cfg: Config, force: bool, start_check: bool) -> WorkerHandle {
    let (cmd_tx, cmd_rx) = flume::unbounded::<Command>();
    let (evt_tx, evt_rx) = flume::unbounded::<Event>();
    std::thread::Builder::new()
        .name("sync-worker".into())
        .spawn(move || worker_main(cfg, force, start_check, cmd_rx, evt_tx))
        .expect("spawn worker");
    WorkerHandle { cmd_tx, evt_rx }
}

fn worker_main(mut cfg: Config, force: bool, start_check: bool, cmd_rx: Receiver<Command>, evt_tx: Sender<Event>) {
    let ctl = Control::new();
    let mut plan: Vec<RemoteFile> = Vec::new();
    let mut completed: HashSet<usize> = HashSet::new();

    if start_check {
        if !cfg.auto_check {
            let _ = evt_tx.send(Event::Launching);
            match sync::run_target(&cfg) {
                Ok(()) => {
                    let _ = evt_tx.send(Event::Launched);
                }
                Err(e) => {
                    let _ = evt_tx.send(Event::LaunchFailed { error: e });
                }
            }
        } else {
            run_check(&cfg, force, &cmd_rx, &evt_tx, &ctl, &mut plan);
            completed.clear();
        }
    }

    loop {
        let cmd = match cmd_rx.recv() {
            Ok(c) => c,
            Err(_) => break,
        };
        match cmd {
            Command::StartCheck => {
                completed.clear();
                run_check(&cfg, force, &cmd_rx, &evt_tx, &ctl, &mut plan);
            }
            Command::Start => {
                if plan.is_empty() {
                    continue;
                }
                run_download(&mut cfg, &plan, &cmd_rx, &evt_tx, &ctl, &mut completed);
            }
            Command::Cancel => {
                ctl.cancel.store(true, Ordering::SeqCst);
                let _ = evt_tx.send(Event::CheckCancelled);
            }
            Command::Pause => {
                // only meaningful while download loop is active
            }
            Command::Resume => {}
            Command::Run => {
                let _ = evt_tx.send(Event::Launching);
                match sync::run_target(&cfg) {
                    Ok(()) => {
                        let _ = evt_tx.send(Event::Launched);
                    }
                    Err(e) => {
                        let _ = evt_tx.send(Event::LaunchFailed { error: e });
                    }
                }
            }
            Command::ReloadConfig(c) => {
                cfg = c;
            }
            Command::CloseAppContinue | Command::Exit => {
                if matches!(cmd, Command::Exit) {
                    break;
                }
            }
        }
    }
}

fn sleep_check(cmd_rx: &Receiver<Command>, ctl: &Control, cfg: &mut Config, ms: u64) -> bool {
    // returns true if cancelled
    let end = Instant::now() + Duration::from_millis(ms);
    while Instant::now() < end {
        while let Ok(c) = cmd_rx.try_recv() {
            match c {
                Command::Cancel => {
                    ctl.cancel.store(true, Ordering::SeqCst);
                    return true;
                }
                Command::ReloadConfig(nc) => *cfg = nc,
                _ => {}
            }
        }
        if ctl.cancel.load(Ordering::SeqCst) {
            return true;
        }
        std::thread::sleep(Duration::from_millis(15));
    }
    false
}

fn drain_cancel(cmd_rx: &Receiver<Command>, ctl: &Control, cfg: &mut Config) -> bool {
    while let Ok(c) = cmd_rx.try_recv() {
        match c {
            Command::Cancel => {
                ctl.cancel.store(true, Ordering::SeqCst);
                return true;
            }
            Command::ReloadConfig(nc) => *cfg = nc,
            _ => {}
        }
    }
    ctl.cancel.load(Ordering::SeqCst)
}

fn emit_step(tx: &Sender<Event>, step: u8, state: StepState, value: Option<String>) {
    let _ = tx.send(Event::CheckStep { step, state, value });
}

fn run_check(cfg: &Config, force: bool, cmd_rx: &Receiver<Command>, tx: &Sender<Event>, ctl: &Control, plan: &mut Vec<RemoteFile>) {
    ctl.reset();
    plan.clear();
    let t0 = Instant::now();
    emit_step(tx, 1, StepState::Running, None);
    let mut c = cfg.clone();
    let _ = tx.send(Event::Log(format!("正在连接 {}://{}:{}", cfg.proto, cfg.host, cfg.port)));
    let http = match Http::new(&c) {
        Ok(h) => h,
        Err(e) => {
            emit_step(tx, 1, StepState::Fail, Some(e.msg.clone()));
            let _ = tx.send(Event::CheckFailed { step: 1, msg: e.msg, detail: e.detail });
            return;
        }
    };
    if sleep_check(cmd_rx, ctl, &mut c, 80) {
        let _ = tx.send(Event::CheckCancelled);
        return;
    }
    let files = match http.fetch_listing() {
        Ok(v) => v,
        Err(e) => {
            crate::platform::warn_log(&format!("listing failed: msg={} detail={}", e.msg, e.detail));
            if e.is_cancel() || ctl.cancel.load(Ordering::SeqCst) {
                let _ = tx.send(Event::CheckCancelled);
                return;
            }
            let step = if e.msg.contains("列表")
                || e.msg.contains("更新目录")
                || e.msg.contains("认证失败")
                || e.msg.contains("存储桶")
                || e.msg.contains("对象")
            {
                2
            } else {
                1
            };
            emit_step(tx, step, StepState::Fail, Some(e.msg.clone()));
            let _ = tx.send(Event::CheckFailed { step, msg: e.msg, detail: e.detail });
            return;
        }
    };
    // detect cancel possibly queued during blocking network call
    if drain_cancel(cmd_rx, ctl, &mut c) {
        let _ = tx.send(Event::CheckCancelled);
        return;
    }
    emit_step(tx, 1, StepState::Done, Some(c.host_label()));
    emit_step(tx, 2, StepState::Running, None);
    if sleep_check(cmd_rx, ctl, &mut c, 140) {
        let _ = tx.send(Event::CheckCancelled);
        return;
    }
    emit_step(tx, 2, StepState::Done, Some(format!("{} 个文件", files.len())));

    emit_step(tx, 3, StepState::Running, None);
    if sleep_check(cmd_rx, ctl, &mut c, 140) {
        let _ = tx.send(Event::CheckCancelled);
        return;
    }
    let dir = c.download_dir();
    let log = DownloadLog::load(&dir);
    let (new_plan, skipped) = sync::build_plan(files.clone(), &dir, &log, force);
    emit_step(tx, 3, StepState::Done, Some(format!("{} 个已是最新", skipped)));

    emit_step(tx, 4, StepState::Running, None);
    if sleep_check(cmd_rx, ctl, &mut c, 120) {
        let _ = tx.send(Event::CheckCancelled);
        return;
    }
    let total: u64 = new_plan.iter().map(|f| f.size.unwrap_or(0)).sum();
    emit_step(tx, 4, StepState::Done, Some(format!("{} 个 · {}", new_plan.len(), util::fmt_mb(total))));
    let elapsed = t0.elapsed().as_secs_f64();
    if new_plan.is_empty() {
        let _ = tx.send(Event::NoUpdate { elapsed });
    } else {
        *plan = new_plan;
        let _ = tx.send(Event::CheckDone { plan: plan.clone(), total_bytes: total, skipped, elapsed });
    }
}

#[allow(clippy::too_many_arguments)]
fn run_download(
    cfg: &mut Config,
    plan: &[RemoteFile],
    cmd_rx: &Receiver<Command>,
    tx: &Sender<Event>,
    ctl: &Control,
    completed: &mut HashSet<usize>,
) {
    ctl.reset();

    // 目标程序占用检查
    let target_exe = sync::resolve_exe(cfg);
    if !cfg.exe.trim().is_empty() && target_exe.is_file() {
        if let Some((_, running_path)) = crate::platform::find_running(&target_exe.to_string_lossy()) {
            let _ = tx.send(Event::NeedCloseApp { name: running_path });
            loop {
                match cmd_rx.recv() {
                    Ok(Command::CloseAppContinue) => break,
                    Ok(Command::Cancel) | Ok(Command::Exit) | Err(_) => {
                        ctl.cancel.store(true, Ordering::SeqCst);
                        let _ = tx.send(Event::Cancelled);
                        return;
                    }
                    Ok(Command::ReloadConfig(nc)) => *cfg = nc,
                    Ok(_) => {}
                }
            }
            let _ = tx.send(Event::Log("正在关闭正在运行的目标程序…".into()));
            let ok = crate::platform::close_running(&target_exe.to_string_lossy(), 10_000);
            if ok {
                let _ = tx.send(Event::Log("目标程序已关闭，继续更新。".into()));
            } else {
                let _ = tx.send(Event::Log("目标程序未能自动关闭，请手动关闭后继续。".into()));
            }
        }
    }

    let dir = cfg.download_dir();
    let _ = std::fs::create_dir_all(&dir);
    let http = match Http::new(cfg) {
        Ok(h) => Arc::new(h),
        Err(e) => {
            let _ = tx.send(Event::Complete { downloaded: 0, bytes: 0, failed: vec![e.msg] });
            return;
        }
    };
    let total_bytes: u64 = plan
        .iter()
        .enumerate()
        .map(|(i, f)| if completed.contains(&i) { f.size.unwrap_or(0) } else { f.size.unwrap_or(0) })
        .sum::<u64>()
        .max(1);
    let total_files = plan.len();
    let prog: Arc<Vec<AtomicU64>> = Arc::new((0..plan.len()).map(|_| AtomicU64::new(0)).collect());
    let mut init_total: u64 = 0;
    for (i, f) in plan.iter().enumerate() {
        if completed.contains(&i) {
            let s = f.size.unwrap_or(0);
            prog[i].store(s, Ordering::SeqCst);
            init_total += s;
        } else {
            // resume from existing .part
            let target = dir.join(&f.name);
            let part = sync::part_path(&target);
            let mut got = std::fs::metadata(&part).map(|m| m.len()).unwrap_or(0);
            if let Some(sz) = f.size {
                if got > sz {
                    let _ = std::fs::remove_file(&part);
                    got = 0;
                }
            }
            prog[i].store(got, Ordering::SeqCst);
            init_total += got;
        }
    }
    let total_done = Arc::new(AtomicU64::new(init_total));
    let queue: Arc<Mutex<VecDeque<usize>>> = Arc::new(Mutex::new(
        (0..plan.len()).filter(|i| !completed.contains(i)).collect(),
    ));
    let failed: Arc<Mutex<Vec<(usize, String)>>> = Arc::new(Mutex::new(Vec::new()));
    let completed_shared: Arc<Mutex<HashSet<usize>>> = Arc::new(Mutex::new(completed.clone()));
    let finished_threads = Arc::new(AtomicUsize::new(0));
    let done_files = Arc::new(AtomicUsize::new(completed.len()));
    let throttle = Arc::new(Throttle::new(cfg.limit));
    let parallel = cfg.parallel.clamp(1, 4) as usize;
    let n_jobs = queue.lock().unwrap().len();
    crate::platform::warn_log(&format!("plan: {:?}", plan.iter().map(|f| (&f.name, f.size, f.mtime)).collect::<Vec<_>>()));
    let _ = tx.send(Event::Progress {
        done_total: total_done.load(Ordering::SeqCst),
        total: total_bytes,
        done_files: done_files.load(Ordering::SeqCst),
        total_files,
    });
    if n_jobs > 0 {
        let _ = tx.send(Event::Log(format!("开始下载 {} 个文件（并发 {}）…", n_jobs, parallel)));
    }

    let ctl2 = ctl.clone();
    let cfg_snapshot = cfg.clone();
    let mut cancelled_flag = false;

    std::thread::scope(|scope| {
        for _ in 0..parallel.max(1) {
            let queue = queue.clone();
            let prog = prog.clone();
            let total_done = total_done.clone();
            let failed = failed.clone();
            let finished_threads = finished_threads.clone();
            let done_files = done_files.clone();
            let completed_shared = completed_shared.clone();
            let http = http.clone();
            let throttle = throttle.clone();
            let ctl = ctl2.clone();
            let tx = tx.clone();
            let cfg = cfg_snapshot.clone();
            let dir = dir.clone();
            let plan = &*plan;
            scope.spawn(move || {
                loop {
                    if ctl.cancel.load(Ordering::SeqCst) {
                        break;
                    }
                    let idx = {
                        let mut q = queue.lock().unwrap();
                        q.pop_front()
                    };
                    let Some(idx) = idx else { break };
                    let f = &plan[idx];
                    let _ = tx.send(Event::FileStarted { index: idx, name: f.name.clone(), size: f.size.unwrap_or(0) });
                    let target = dir.join(&f.name);
                    let part = sync::part_path(&target);
                    let mut got = std::fs::metadata(&part).map(|m| m.len()).unwrap_or(0);
                    if let Some(sz) = f.size {
                        if got > sz {
                            let _ = std::fs::remove_file(&part);
                            got = 0;
                        }
                    }
                    prog[idx].store(got, Ordering::SeqCst);
                    let mut last_err = String::new();
                    let mut ok = false;
                    let max_attempts = cfg.retry + 1;
                    let mut attempt = 0;
                    while attempt < max_attempts {
                        if ctl.cancel.load(Ordering::SeqCst) {
                            break;
                        }
                        if let Some(sz) = f.size {
                            if got == sz && got > 0 {
                                // verify existing complete part (resume edge)
                            }
                        }
                        let mut last_emit = Instant::now();
                        let old_prog = prog.clone();
                        let total_done_cb = total_done.clone();
                        let tx_cb = tx.clone();
                        let idx_cb = idx;
                        let size_cb = f.size.unwrap_or(0);
                        let mut on_progress = move |tot: u64| {
                            let prev = old_prog[idx_cb].swap(tot, Ordering::SeqCst);
                            if tot >= prev {
                                total_done_cb.fetch_add(tot - prev, Ordering::SeqCst);
                            } else {
                                total_done_cb.fetch_sub(prev - tot, Ordering::SeqCst);
                            }
                            if last_emit.elapsed().as_millis() >= 80 || (size_cb > 0 && tot >= size_cb) {
                                last_emit = Instant::now();
                                let _ = tx_cb.send(Event::FileProgress { index: idx_cb, done: tot, size: size_cb });
                            }
                        };
                        let res = http.download_to(f, &part, got, &ctl, &throttle, &mut on_progress);
                        match res {
                            Ok(u64::MAX) => {
                                // 416
                                let part_len = std::fs::metadata(&part).map(|m| m.len()).unwrap_or(0);
                                if part_len > 0 && (f.size.is_none() || Some(part_len) == f.size) {
                                    got = part_len;
                                    ok = true;
                                    break;
                                } else {
                                    let _ = std::fs::remove_file(&part);
                                    got = 0;
                                    attempt += 1;
                                    last_err = "服务器拒绝续传范围，正在重新下载".into();
                                    continue;
                                }
                            }
                            Ok(tot) => {
                                got = tot;
                                if let Some(sz) = f.size {
                                    if got != sz {
                                        last_err = format!("文件大小不一致（期望 {}，实际 {}）", sz, got);
                                        let _ = std::fs::remove_file(&part);
                                        got = 0;
                                        attempt += 1;
                                        continue;
                                    }
                                }
                                // SHA-256 sidecar verification
                                if cfg.verify && !verify_sidecar(&http, f, &part) {
                                    last_err = "哈希校验失败".into();
                                    let _ = std::fs::remove_file(&part);
                                    got = 0;
                                    attempt += 1;
                                    continue;
                                }
                                ok = true;
                                break;
                            }
                            Err(e) => {
                                if e.is_cancel() || ctl.cancel.load(Ordering::SeqCst) {
                                    let _ = std::fs::remove_file(&part);
                                    last_err = "已取消".into();
                                    break;
                                }
                                last_err = if e.detail.is_empty() { e.msg } else { format!("{}（{}）", e.msg, e.detail) };
                                got = std::fs::metadata(&part).map(|m| m.len()).unwrap_or(0);
                                attempt += 1;
                                if attempt < max_attempts {
                                    std::thread::sleep(Duration::from_millis(400));
                                }
                            }
                        }
                    }
                    if ctl.cancel.load(Ordering::SeqCst) {
                        let _ = std::fs::remove_file(&part);
                        break;
                    }
                    if ok {
                        match sync::swap_in(&part, &target) {
                            Ok(()) => {
                                let log_res = DownloadLog::append(&mut DownloadLog::load(&dir), &dir, &f.name, Some(got), f.mtime);
                                if log_res.is_err() {
                                    let _ = tx.send(Event::Log(format!("写入 download.log 失败：{}", f.name)));
                                }
                                completed_shared.lock().unwrap().insert(idx);
                                done_files.fetch_add(1, Ordering::SeqCst);
                                let _ = tx.send(Event::FileProgress { index: idx, done: f.size.unwrap_or(got), size: f.size.unwrap_or(got) });
                                let _ = tx.send(Event::FileDone { index: idx, name: f.name.clone() });
                            }
                            Err(e) => {
                                let msg = format!("文件 {} 正在使用或被占用：{e}", f.name);
                                failed.lock().unwrap().push((idx, msg.clone()));
                                let _ = tx.send(Event::FileFailed { index: idx, name: f.name.clone(), error: msg });
                            }
                        }
                    } else {
                        let msg = if last_err.is_empty() { "下载失败".to_string() } else { last_err };
                        crate::platform::warn_log(&format!("download failed {}: {} (size={:?})", f.name, msg, f.size));
                        failed.lock().unwrap().push((idx, msg.clone()));
                        let _ = tx.send(Event::FileFailed { index: idx, name: f.name.clone(), error: msg });
                    }
                }
                finished_threads.fetch_add(1, Ordering::SeqCst);
            });
        }

        // main dispatcher loop while download threads run
        let mut last_speed = Instant::now();
        let mut last_bytes = total_done.load(Ordering::SeqCst);
        let mut last_prog_emit = Instant::now();
        let mut last_emitted = total_done.load(Ordering::SeqCst);
        let mut paused_emitted = false;
        loop {
            if finished_threads.load(Ordering::SeqCst) >= parallel.max(1) {
                break;
            }
            while let Ok(cmd) = cmd_rx.try_recv() {
                match cmd {
                    Command::Pause => {
                        ctl.pause.store(true, Ordering::SeqCst);
                        if !paused_emitted {
                            paused_emitted = true;
                            let _ = tx.send(Event::Paused);
                        }
                    }
                    Command::Resume => {
                        ctl.pause.store(false, Ordering::SeqCst);
                        if paused_emitted {
                            paused_emitted = false;
                            let _ = tx.send(Event::Resumed);
                        }
                    }
                    Command::Cancel => {
                        ctl.cancel.store(true, Ordering::SeqCst);
                        ctl.pause.store(false, Ordering::SeqCst);
                        cancelled_flag = true;
                    }
                    Command::ReloadConfig(_) => {}
                    _ => {}
                }
            }
            let now = Instant::now();
            if now.duration_since(last_prog_emit).as_millis() >= 100 {
                last_prog_emit = now;
                let done = total_done.load(Ordering::SeqCst);
                if done != last_emitted {
                    last_emitted = done;
                    let _ = tx.send(Event::Progress {
                        done_total: done,
                        total: total_bytes,
                        done_files: done_files.load(Ordering::SeqCst),
                        total_files,
                    });
                }
            }
            if now.duration_since(last_speed).as_millis() >= 1000 {
                let dt = now.duration_since(last_speed).as_secs_f64().max(0.001);
                let done = total_done.load(Ordering::SeqCst);
                let bps = if ctl.pause.load(Ordering::SeqCst) { 0.0 } else { (done.saturating_sub(last_bytes)) as f64 / dt };
                let remain = total_bytes.saturating_sub(done);
                let eta = if bps > 1.0 { Some(remain as f64 / bps) } else { None };
                let _ = tx.send(Event::Speed { bps, eta });
                last_speed = now;
                last_bytes = done;
            }
            std::thread::sleep(Duration::from_millis(25));
        }
    });

    completed.clear();
    completed.extend(completed_shared.lock().unwrap().iter().copied());
    if ctl.cancel.load(Ordering::SeqCst) || cancelled_flag {
        let _ = tx.send(Event::Cancelled);
        return;
    }
    let failed_list = failed.lock().unwrap().clone();
    let mut failed_names = Vec::new();
    for (i, _) in &failed_list {
        failed_names.push(plan[*i].name.clone());
    }

    let bytes = total_done.load(Ordering::SeqCst);
    let downloaded = done_files.load(Ordering::SeqCst);
    let _ = tx.send(Event::Complete { downloaded, bytes, failed: failed_names });
}

fn verify_sidecar(http: &Http, f: &RemoteFile, part: &std::path::Path) -> bool {
    // WebDAV 走相对 href 拼绝对地址；S3 按对象 key 生成签名 GET（packages/x -> packages/x.sha256）
    let key = format!("{}.sha256", f.href);
    match http.get_text_for(&key, 64 * 1024) {
        Ok(Some(text)) => {
            let expected = text
                .split(|c: char| c.is_whitespace())
                .find(|tok| tok.len() == 64 && tok.chars().all(|c| c.is_ascii_hexdigit()))
                .map(|s| s.to_ascii_lowercase());
            let Some(expected) = expected else {
                return true; // unparsable sidecar -> skip
            };
            match sync::sha256_file(part) {
                Ok(actual) => actual.eq_ignore_ascii_case(&expected),
                Err(_) => false,
            }
        }
        _ => true, // no sidecar -> skip verification
    }
}

#[allow(dead_code)]
pub fn load_config() -> Config {
    config::load()
}
