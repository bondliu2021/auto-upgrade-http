use crate::config::Config;
use crate::events::RemoteFile;
use crate::util;
use std::collections::HashMap;
use std::io::Write;
use std::path::{Path, PathBuf};

#[derive(Clone, Debug)]
#[allow(dead_code)]
pub struct LogRec {
    pub at: u64,
    pub size: Option<u64>,
    pub mtime: Option<u64>,
}

#[derive(Default, Clone, Debug)]
pub struct DownloadLog {
    map: HashMap<String, LogRec>,
}

impl DownloadLog {
    pub fn load(dir: &Path) -> Self {
        let mut log = DownloadLog::default();
        let p = dir.join("download.log");
        let Ok(text) = std::fs::read_to_string(p) else {
            return log;
        };
        for line in text.lines() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let parts: Vec<&str> = line.split('|').collect();
            if parts.len() < 4 {
                continue;
            }
            let Some(at) = parse_iso(parts[0]) else { continue };
            let name = parts[1].to_string();
            if name.is_empty() {
                continue;
            }
            let size = if parts[2] == "-" { None } else { parts[2].parse::<u64>().ok() };
            let mtime = if parts[3] == "-" { None } else { parse_iso(parts[3]) };
            log.map.insert(name, LogRec { at, size, mtime });
        }
        log
    }

    pub fn last_download(&self, name: &str) -> Option<&LogRec> {
        self.map.get(name)
    }

    pub fn append(&mut self, dir: &Path, name: &str, size: Option<u64>, mtime: Option<u64>) -> std::io::Result<()> {
        if name.contains('|') || name.contains('\n') || name.contains('\r') {
            crate::platform::warn_log(&format!("文件名含 | 或换行，跳过日志记录: {name}"));
            return Ok(());
        }
        // 并发下载线程会同时完成：进程内互斥并把表头+记录拼成单次 write_all，防止行交错
        static LOG_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
        let _guard = LOG_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let p = dir.join("download.log");
        let need_header = std::fs::metadata(&p).map(|m| m.len() == 0).unwrap_or(true);
        let now = util::now_unix();
        let size_str = size.map(|s| s.to_string()).unwrap_or_else(|| "-".into());
        let mt = mtime.map(util::iso_utc).unwrap_or_else(|| "-".into());
        let mut buf = String::new();
        if need_header {
            buf.push_str("# 升级程序下载日志 | 下载时间(UTC ISO8601) | 文件名 | 字节数 | 服务器修改时间(UTC，未知 -)\n");
        }
        buf.push_str(&format!("{}|{}|{}|{}\n", util::iso_utc(now), name, size_str, mt));
        let mut f = std::fs::OpenOptions::new().create(true).append(true).open(&p)?;
        f.write_all(buf.as_bytes())?;
        f.flush().ok();
        self.map.insert(name.to_string(), LogRec { at: now, size, mtime });
        Ok(())
    }
}

fn parse_iso(s: &str) -> Option<u64> {
    let s = s.trim().trim_end_matches('Z');
    let (date, time) = s.split_once('T')?;
    let dp: Vec<&str> = date.split('-').collect();
    let tp: Vec<&str> = time.split(':').collect();
    if dp.len() != 3 || tp.len() < 2 {
        return None;
    }
    let y: i64 = dp[0].parse().ok()?;
    let mo: u32 = dp[1].parse().ok()?;
    let d: u32 = dp[2].parse().ok()?;
    let h: u32 = tp[0].parse().ok()?;
    let mi: u32 = tp[1].parse().ok()?;
    let sec: u32 = tp.get(2).and_then(|v| v.split('.').next()).and_then(|v| v.parse().ok()).unwrap_or(0);
    Some(util::civil_to_unix(y, mo, d, h, mi, sec))
}

/// 6.3 comparison. Both mtime and log time are UTC absolute seconds.
pub fn build_plan(files: Vec<RemoteFile>, local_dir: &Path, log: &DownloadLog, force: bool) -> (Vec<RemoteFile>, u32) {
    let mut plan = Vec::new();
    let mut skipped = 0u32;
    for f in files {
        let local = local_dir.join(&f.name);
        let need = if force || !local.exists() {
            true
        } else {
            match (log.last_download(&f.name), f.mtime) {
                (Some(rec), Some(m)) => m > rec.at + 2,
                (Some(rec), None) => f.size.map_or(true, |s| Some(s) != rec.size),
                (None, _) => true,
            }
        };
        if need {
            plan.push(f);
        } else {
            skipped += 1;
        }
    }
    (plan, skipped)
}

pub fn part_path(target: &Path) -> PathBuf {
    let mut s = target.as_os_str().to_os_string();
    s.push(".part");
    PathBuf::from(s)
}

pub fn swap_in(part: &Path, target: &Path) -> std::io::Result<()> {
    // Self-replace: the running exe can be renamed, then new file moved in place.
    let current = std::env::current_exe().ok();
    let is_self = current
        .as_ref()
        .map(|c| c.canonicalize().ok() == target.canonicalize().ok())
        .unwrap_or(false);
    if is_self {
        let mut old = target.as_os_str().to_os_string();
        old.push(".old");
        let old_path = PathBuf::from(old);
        let _ = std::fs::remove_file(&old_path);
        std::fs::rename(target, &old_path)?;
        match std::fs::rename(part, target) {
            Ok(()) => {
                crate::platform::movefile_delay_delete(&old_path.to_string_lossy());
                Ok(())
            }
            Err(e) => {
                let _ = std::fs::rename(&old_path, target);
                Err(e)
            }
        }
    } else {
        std::fs::rename(part, target)
    }
}

pub fn sha256_file(path: &Path) -> std::io::Result<String> {
    use sha2::{Digest, Sha256};
    let mut f = std::fs::File::open(path)?;
    let mut hasher = Sha256::new();
    std::io::copy(&mut f, &mut hasher)?;
    Ok(hex::encode(hasher.finalize()))
}

/// Split a configured exe path + optional args, honouring double quotes.
pub fn split_exe_args(input: &str) -> (String, Vec<String>) {
    let mut parts: Vec<String> = Vec::new();
    let mut cur = String::new();
    let mut in_quote = false;
    let mut has_token = false;
    for ch in input.trim().chars() {
        match ch {
            '"' => {
                in_quote = !in_quote;
                has_token = true;
            }
            c if c.is_whitespace() && !in_quote => {
                if has_token {
                    parts.push(std::mem::take(&mut cur));
                    has_token = false;
                }
            }
            c => {
                cur.push(c);
                has_token = true;
            }
        }
    }
    if has_token {
        parts.push(cur);
    }
    if parts.is_empty() {
        return (String::new(), Vec::new());
    }
    let prog = parts.remove(0);
    (prog, parts)
}

pub fn resolve_exe(cfg: &Config) -> PathBuf {
    let exe = cfg.exe.trim();
    if exe.is_empty() {
        return PathBuf::new();
    }
    let (prog, _) = split_exe_args(exe);
    let p = Path::new(&prog);
    if p.is_absolute() {
        p.to_path_buf()
    } else {
        cfg.download_dir().join(p)
    }
}

pub fn run_target(cfg: &Config) -> Result<(), String> {
    let exe = cfg.exe.trim();
    if exe.is_empty() {
        return Err("未配置要运行的程序路径".into());
    }
    let (_prog, args) = split_exe_args(exe);
    let p = resolve_exe(cfg);
    if !p.is_file() {
        return Err(format!("无法启动程序：文件不存在 {}", p.display()));
    }
    let cwd = p.parent().map(|x| x.to_path_buf()).unwrap_or_else(|| cfg.download_dir());
    let mut cmd = std::process::Command::new(&p);
    cmd.args(&args).current_dir(cwd);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    cmd.spawn().map(|_| ()).map_err(|e| format!("无法启动程序 {}：{e}", p.display()))
}

#[cfg(test)]
mod tests {
    use super::*;
    fn rf(name: &str, size: Option<u64>, mtime: Option<u64>) -> RemoteFile {
        RemoteFile { name: name.into(), href: format!("/{name}"), size, mtime }
    }
    fn rec(at: u64, size: Option<u64>) -> DownloadLog {
        let mut l = DownloadLog::default();
        l.map.insert("a.bin".into(), LogRec { at, size, mtime: None });
        l
    }
    #[test]
    fn plan_missing_local() {
        let dir = std::env::temp_dir().join(format!("w11up_test_{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let (p, s) = build_plan(vec![rf("a.bin", Some(10), Some(100))], &dir, &DownloadLog::default(), false);
        assert_eq!(p.len(), 1);
        assert_eq!(s, 0);
    }
    #[test]
    fn plan_tolerance_and_update() {
        let dir = std::env::temp_dir().join(format!("w11up_test2_{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        std::fs::write(dir.join("a.bin"), b"x").unwrap();
        let log = rec(1000, Some(1));
        let (p, _) = build_plan(vec![rf("a.bin", Some(1), Some(1002))], &dir, &log, false);
        assert!(p.is_empty(), "within +2s tolerance should skip");
        let (p, _) = build_plan(vec![rf("a.bin", Some(1), Some(1003))], &dir, &log, false);
        assert_eq!(p.len(), 1, "newer than download time +2s => download");
        let (p, s) = build_plan(vec![rf("a.bin", Some(1), Some(500))], &dir, &log, false);
        assert!(p.is_empty());
        assert_eq!(s, 1);
    }
    #[test]
    fn plan_force_and_no_log_and_none_mtime() {
        let dir = std::env::temp_dir().join(format!("w11up_test3_{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        std::fs::write(dir.join("a.bin"), b"x").unwrap();
        let log = rec(1000, Some(9));
        let (p, _) = build_plan(vec![rf("a.bin", Some(1), None)], &dir, &log, false);
        assert_eq!(p.len(), 1, "mtime missing -> size differs => download");
        let (p, _) = build_plan(vec![rf("a.bin", Some(9), None)], &dir, &log, false);
        assert!(p.is_empty(), "mtime missing, same size => skip");
        let (p, _) = build_plan(vec![rf("a.bin", Some(9), Some(1))], &dir, &log, true);
        assert_eq!(p.len(), 1, "force downloads all");
        let (p, _) = build_plan(vec![rf("a.bin", Some(9), Some(1))], &dir, &DownloadLog::default(), false);
        assert_eq!(p.len(), 1, "no log record => download");
    }
    #[test]
    fn split_args() {
        let (p, a) = split_exe_args("\"C:\\a b\\run.exe\" --flag \"x y\"");
        assert_eq!(p, "C:\\a b\\run.exe");
        assert_eq!(a, vec!["--flag".to_string(), "x y".to_string()]);
    }
    #[test]
    fn download_log_concurrent_append_keeps_lines_intact() {
        let dir = std::env::temp_dir().join(format!("w11up_log_conc_{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let _ = std::fs::remove_file(dir.join("download.log"));
        let mut hs = Vec::new();
        for i in 0..4 {
            let d = dir.clone();
            hs.push(std::thread::spawn(move || {
                let mut log = DownloadLog::load(&d);
                log.append(&d, &format!("file{i}.bin"), Some(10 + i), Some(1000 + i)).unwrap();
            }));
        }
        for h in hs { h.join().unwrap(); }
        let text = std::fs::read_to_string(dir.join("download.log")).unwrap();
        let lines: Vec<&str> = text.lines().filter(|l| !l.starts_with('#')).collect();
        assert_eq!(lines.len(), 4);
        assert_eq!(text.lines().filter(|l| l.starts_with('#')).count(), 1);
        for l in lines {
            let parts: Vec<&str> = l.split('|').collect();
            assert_eq!(parts.len(), 4, "malformed line: {l}");
            assert!(parts[0].ends_with('Z') && parts[1].ends_with(".bin"));
        }
    }

    #[test]
    fn download_log_roundtrip() {
        let dir = std::env::temp_dir().join(format!("w11up_log_{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let _ = std::fs::remove_file(dir.join("download.log"));
        let mut log = DownloadLog::load(&dir);
        log.append(&dir, "a b.txt", Some(123), Some(1000)).unwrap();
        let log2 = DownloadLog::load(&dir);
        let r = log2.last_download("a b.txt").unwrap();
        assert_eq!(r.size, Some(123));
        assert_eq!(r.mtime, Some(1000));
        assert!(log2.last_download("missing").is_none());
    }
}
