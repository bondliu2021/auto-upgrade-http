use std::path::PathBuf;

pub fn app_dir() -> PathBuf {
    std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|x| x.to_path_buf()))
        .unwrap_or_else(|| std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")))
}

pub fn app_dir_string() -> String {
    app_dir().to_string_lossy().into_owned()
}

pub fn program_data_dir() -> PathBuf {
    let base = std::env::var_os("ProgramData")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("C:/ProgramData"));
    base.join("W11Upgrade")
}

pub fn local_app_data_dir() -> PathBuf {
    let base = std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."));
    base.join("W11Upgrade")
}

pub fn warn_log(msg: &str) {
    let dir = local_app_data_dir().join("logs");
    let _ = std::fs::create_dir_all(&dir);
    let p = dir.join(format!("upgrade-{}.log", crate::util::iso_utc(crate::util::now_unix()).get(..10).unwrap_or("log")));
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(p) {
        use std::io::Write;
        let _ = writeln!(f, "[{}] {}", crate::util::iso_utc(crate::util::now_unix()), msg);
    }
}

// ---------------- Windows specifics ----------------
#[cfg(windows)]
pub mod win {
    use std::ffi::OsString;
    use std::os::windows::ffi::{OsStrExt, OsStringExt};
    use winapi::shared::minwindef::{BOOL, DWORD, LPARAM};
    use winapi::shared::windef::HWND;
    use winapi::um::handleapi::CloseHandle;
    use winapi::um::processthreadsapi::{OpenProcess, TerminateProcess};
    use winapi::um::tlhelp32::{CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS};
    use winapi::um::winbase::QueryFullProcessImageNameW;
    use winapi::um::winnt::{PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_TERMINATE};
    use winapi::um::winuser::*;

    pub fn wide(s: &str) -> Vec<u16> {
        std::ffi::OsStr::new(s).encode_wide().chain(std::iter::once(0)).collect()
    }

    pub fn from_wide(buf: &[u16]) -> String {
        let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
        OsString::from_wide(&buf[..len]).to_string_lossy().into_owned()
    }

    /// 读取真实 Windows 构建号（RtlGetVersion 自 Win2000 起由 ntdll 导出，Win7 可用）。
    pub fn windows_build() -> u32 {
        #[repr(C)]
        struct OsVersionInfoW {
            size: u32,
            major: u32,
            minor: u32,
            build: u32,
            platform: u32,
            csd: [u16; 128],
        }
        unsafe {
            let ntdll = winapi::um::libloaderapi::GetModuleHandleW(wide("ntdll.dll").as_ptr());
            if !ntdll.is_null() {
                let proc = winapi::um::libloaderapi::GetProcAddress(ntdll, b"RtlGetVersion\0".as_ptr() as *const i8);
                if !proc.is_null() {
                    let f: unsafe extern "system" fn(*mut OsVersionInfoW) -> i32 = std::mem::transmute(proc);
                    let mut v = OsVersionInfoW {
                        size: std::mem::size_of::<OsVersionInfoW>() as u32,
                        major: 0,
                        minor: 0,
                        build: 0,
                        platform: 0,
                        csd: [0; 128],
                    };
                    if f(&mut v) == 0 {
                        return v.build;
                    }
                }
            }
        }
        0
    }

    /// Apply square window corners (Win11 only) + CS_DROPSHADOW to the window class.
    /// Win7/Win10 不加载、不调用 Win11 专属的 DWM 圆角属性，不静态导入 dwmapi.dll。
    pub fn setup_window(hwnd: isize) {
        let h = hwnd as HWND;
        if h.is_null() {
            return;
        }
        unsafe {
            // CS_DROPSHADOW = 0x00020000（Win7 支持）
            let old = GetClassLongPtrW(h, GCL_STYLE as i32);
            SetClassLongPtrW(h, GCL_STYLE as i32, (old as usize | 0x0002_0000usize) as _);
        }
        // DWMWA_WINDOW_CORNER_PREFERENCE = 33，仅 Windows 11（build >= 22000）存在圆角；动态解析并仅在 Win11 调用
        if windows_build() >= 22000 {
            unsafe {
                let dwm = winapi::um::libloaderapi::GetModuleHandleW(wide("dwmapi.dll").as_ptr());
                if !dwm.is_null() {
                    let proc = winapi::um::libloaderapi::GetProcAddress(dwm, b"DwmSetWindowAttribute\0".as_ptr() as *const i8);
                    if !proc.is_null() {
                        let f: unsafe extern "system" fn(HWND, DWORD, *const _, DWORD) -> i32 = std::mem::transmute(proc);
                        let pref: i32 = 1; // DWMWCP_DONOTROUND（四角方角）
                        let _ = f(h, 33, &pref as *const i32 as *const _, std::mem::size_of::<i32>() as u32);
                    }
                }
            }
        }
    }

    pub fn center_window(hwnd: isize) {
        let h = hwnd as HWND;
        if h.is_null() {
            return;
        }
        unsafe {
            let mon = MonitorFromWindow(h, MONITOR_DEFAULTTONEAREST);
            if mon.is_null() {
                return;
            }
            let mut mi: MONITORINFO = std::mem::zeroed();
            mi.cbSize = std::mem::size_of::<MONITORINFO>() as u32;
            if GetMonitorInfoW(mon, &mut mi) == 0 {
                return;
            }
            let mut rc: winapi::shared::windef::RECT = std::mem::zeroed();
            if GetWindowRect(h, &mut rc) == 0 {
                return;
            }
            let w = rc.right - rc.left;
            let ht = rc.bottom - rc.top;
            let work = mi.rcWork;
            let x = work.left + ((work.right - work.left) - w) / 2;
            let y = work.top + ((work.bottom - work.top) - ht) / 2;
            SetWindowPos(h, std::ptr::null_mut(), x, y, 0, 0, SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE);
        }
    }

    pub fn minimize(hwnd: isize) {
        if hwnd != 0 {
            unsafe {
                ShowWindow(hwnd as HWND, SW_MINIMIZE);
            }
        }
    }

    fn exe_paths() -> Vec<(u32, String)> {
        let mut out = Vec::new();
        unsafe {
            let snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
            if snap == winapi::um::handleapi::INVALID_HANDLE_VALUE {
                return out;
            }
            let mut pe: PROCESSENTRY32W = std::mem::zeroed();
            pe.dwSize = std::mem::size_of::<PROCESSENTRY32W>() as u32;
            if Process32FirstW(snap, &mut pe) != 0 {
                loop {
                    let pid = pe.th32ProcessID;
                    if let Ok(path) = process_path(pid) {
                        if !path.is_empty() {
                            out.push((pid, path));
                        }
                    }
                    if Process32NextW(snap, &mut pe) == 0 {
                        break;
                    }
                }
            }
            CloseHandle(snap);
        }
        out
    }

    fn process_path(pid: u32) -> Result<String, ()> {
        unsafe {
            let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
            if h.is_null() {
                return Err(());
            }
            let mut buf = [0u16; 1024];
            let mut len = buf.len() as u32;
            let ok = QueryFullProcessImageNameW(h, 0, buf.as_mut_ptr(), &mut len);
            CloseHandle(h);
            if ok == 0 {
                Err(())
            } else {
                Ok(from_wide(&buf[..len as usize]))
            }
        }
    }

    pub fn find_running(target: &str) -> Option<(u32, String)> {
        let t = target.replace('/', "\\").to_lowercase();
        for (pid, p) in exe_paths() {
            if pid != std::process::id() && p.replace('/', "\\").to_lowercase() == t {
                return Some((pid, p));
            }
        }
        None
    }

    struct EnumCtx {
        pid: u32,
    }

    unsafe extern "system" fn enum_proc(hwnd: HWND, lparam: LPARAM) -> BOOL {
        let ctx = &mut *(lparam as *mut EnumCtx);
        let mut pid: DWORD = 0;
        GetWindowThreadProcessId(hwnd, &mut pid);
        if pid == ctx.pid && IsWindowVisible(hwnd) != 0 {
            PostMessageW(hwnd, WM_CLOSE, 0, 0);
        }
        1
    }

    /// Try to close running target process. Returns true if no longer running.
    pub fn close_running(target: &str, wait_ms: u64) -> bool {
        let Some((pid, _)) = find_running(target) else {
            return true;
        };
        unsafe {
            let mut ctx = EnumCtx { pid };
            EnumWindows(Some(enum_proc), &mut ctx as *mut _ as LPARAM);
        }
        let start = std::time::Instant::now();
        while start.elapsed().as_millis() < wait_ms as u128 {
            if find_running(target).is_none() {
                return true;
            }
            std::thread::sleep(std::time::Duration::from_millis(200));
        }
        // graceful timeout -> terminate
        unsafe {
            let h = OpenProcess(PROCESS_TERMINATE, 0, pid);
            if !h.is_null() {
                TerminateProcess(h, 0);
                CloseHandle(h);
            }
        }
        std::thread::sleep(std::time::Duration::from_millis(300));
        find_running(target).is_none()
    }

    pub fn apps_use_light_theme() -> bool {
        use winapi::um::winreg::RegGetValueW;
        let sub = wide("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize");
        let val = wide("AppsUseLightTheme");
        let mut data: DWORD = 1;
        let mut size = std::mem::size_of::<DWORD>() as u32;
        unsafe {
            let r = RegGetValueW(
                winapi::um::winreg::HKEY_CURRENT_USER,
                sub.as_ptr(),
                val.as_ptr(),
                0x00000010 | 0x00000002, // RRF_RT_REG_DWORD | RRF_RT_ANY? use DWORD
                std::ptr::null_mut(),
                &mut data as *mut _ as *mut _,
                &mut size,
            );
            if r == 0 {
                data != 0
            } else {
                true
            }
        }
    }

    pub fn animations_enabled() -> bool {
        let mut enabled: BOOL = 1;
        unsafe {
            let ok = SystemParametersInfoW(SPI_GETCLIENTAREAANIMATION, 0, &mut enabled as *mut _ as *mut _, 0);
            if ok == 0 {
                // Win7 无 SPI_GETCLIENTAREAANIMATION 时回退到 SPI_GETUIEFFECTS（Win2000+）
                let mut ui_effects: BOOL = 1;
                if SystemParametersInfoW(SPI_GETUIEFFECTS, 0, &mut ui_effects as *mut _ as *mut _, 0) != 0 {
                    enabled = ui_effects;
                }
            }
        }
        enabled != 0
    }

pub fn movefile_delay_delete(path: &str) {
        let w = wide(path);
        unsafe {
            winapi::um::winbase::MoveFileExW(w.as_ptr(), std::ptr::null(), 0x00000004);
        }
    }

    fn system_scale() -> f32 {
        unsafe {
            // 动态解析 GetDpiForSystem（Win10 1607+；Win7/Win8 上该函数不存在，不会静态导入）
            let user32 = winapi::um::libloaderapi::GetModuleHandleW(wide("user32.dll").as_ptr());
            if !user32.is_null() {
                let proc = winapi::um::libloaderapi::GetProcAddress(user32, b"GetDpiForSystem\0".as_ptr() as *const i8);
                if !proc.is_null() {
                    let f: unsafe extern "system" fn() -> u32 = std::mem::transmute(proc);
                    let dpi = f();
                    if dpi > 0 {
                        return dpi as f32 / 96.0;
                    }
                }
            }
            // Win7 回退：GDI LOGPIXELSX（88）获取系统 DPI
            let hdc = GetDC(std::ptr::null_mut());
            if !hdc.is_null() {
                let dpi = winapi::um::wingdi::GetDeviceCaps(hdc, 88);
                ReleaseDC(std::ptr::null_mut(), hdc);
                if dpi > 0 {
                    return dpi as f32 / 96.0;
                }
            }
        }
        1.0
    }

    /// Logical-point top-left position that centers a w x h window on the work area of the monitor under the cursor.
    pub fn initial_center_position(w: f32, h: f32) -> Option<(f32, f32)> {
        unsafe {
            let mut pt: winapi::shared::windef::POINT = std::mem::zeroed();
            if GetCursorPos(&mut pt) == 0 {
                return None;
            }
            let mon = MonitorFromPoint(pt, MONITOR_DEFAULTTONEAREST);
            if mon.is_null() {
                return None;
            }
            let mut mi: MONITORINFO = std::mem::zeroed();
            mi.cbSize = std::mem::size_of::<MONITORINFO>() as u32;
            if GetMonitorInfoW(mon, &mut mi) == 0 {
                return None;
            }
            let scale = system_scale().max(0.25);
            let pw = (w * scale).round() as i32;
            let ph = (h * scale).round() as i32;
            let work = mi.rcWork;
            let x = work.left + ((work.right - work.left) - pw) / 2;
            let y = work.top + ((work.bottom - work.top) - ph) / 2;
            Some((x as f32 / scale, y as f32 / scale))
        }
    }

    /// Atomically resize and center the window on its current monitor work area (physical pixels).
    pub fn resize_and_center(hwnd: isize, w_logical: f32, h_logical: f32, scale: f32) {
        let h = hwnd as HWND;
        if h.is_null() {
            return;
        }
        unsafe {
            let scale = if scale.is_finite() && scale > 0.1 { scale } else { 1.0 };
            let pw = (w_logical * scale).round() as i32;
            let ph = (h_logical * scale).round() as i32;
            let mut wr: winapi::shared::windef::RECT = std::mem::zeroed();
            let mut cr: winapi::shared::windef::RECT = std::mem::zeroed();
            let mut extra_w = 0;
            let mut extra_h = 0;
            if GetWindowRect(h, &mut wr) != 0 && GetClientRect(h, &mut cr) != 0 {
                extra_w = ((wr.right - wr.left) - (cr.right - cr.left)).max(0);
                extra_h = ((wr.bottom - wr.top) - (cr.bottom - cr.top)).max(0);
            }
            let outer_w = pw + extra_w;
            let outer_h = ph + extra_h;
            let mon = MonitorFromWindow(h, MONITOR_DEFAULTTONEAREST);
            let mut mi: MONITORINFO = std::mem::zeroed();
            mi.cbSize = std::mem::size_of::<MONITORINFO>() as u32;
            if mon.is_null() || GetMonitorInfoW(mon, &mut mi) == 0 {
                return;
            }
            let work = mi.rcWork;
            let x = work.left + ((work.right - work.left) - outer_w) / 2;
            let y = work.top + ((work.bottom - work.top) - outer_h) / 2;
            SetWindowPos(
                h,
                std::ptr::null_mut(),
                x,
                y,
                outer_w,
                outer_h,
                SWP_NOZORDER | SWP_NOACTIVATE,
            );
        }
    }
}

pub fn windows_build_number() -> u32 {
    #[cfg(windows)]
    {
        win::windows_build()
    }
    #[cfg(not(windows))]
    {
        0
    }
}

pub fn center_window(hwnd: isize) {
    #[cfg(windows)]
    win::center_window(hwnd);
    #[cfg(not(windows))]
    let _ = hwnd;
}

pub fn minimize_window(hwnd: isize) {
    #[cfg(windows)]
    win::minimize(hwnd);
    #[cfg(not(windows))]
    let _ = hwnd;
}

pub fn setup_window(hwnd: isize) {
    #[cfg(windows)]
    win::setup_window(hwnd);
    #[cfg(not(windows))]
    let _ = hwnd;
}

pub fn find_running(target: &str) -> Option<(u32, String)> {
    #[cfg(windows)]
    {
        win::find_running(target)
    }
    #[cfg(not(windows))]
    {
        let _ = target;
        None
    }
}

pub fn close_running(target: &str, wait_ms: u64) -> bool {
    #[cfg(windows)]
    {
        win::close_running(target, wait_ms)
    }
    #[cfg(not(windows))]
    {
        let _ = (target, wait_ms);
        true
    }
}

pub fn apps_use_light_theme() -> bool {
    #[cfg(windows)]
    {
        win::apps_use_light_theme()
    }
    #[cfg(not(windows))]
    {
        true
    }
}

pub fn animations_enabled() -> bool {
    #[cfg(windows)]
    {
        win::animations_enabled()
    }
    #[cfg(not(windows))]
    {
        true
    }
}

pub fn initial_center_position(w: f32, h: f32) -> Option<(f32, f32)> {
    #[cfg(windows)]
    {
        win::initial_center_position(w, h)
    }
    #[cfg(not(windows))]
    {
        let _ = (w, h);
        None
    }
}

pub fn resize_and_center(hwnd: isize, w: f32, h: f32, scale: f32) {
    #[cfg(windows)]
    win::resize_and_center(hwnd, w, h, scale);
    #[cfg(not(windows))]
    let _ = (hwnd, w, h, scale);
}

pub fn movefile_delay_delete(path: &str) {
    #[cfg(windows)]
    win::movefile_delay_delete(path);
    #[cfg(not(windows))]
    let _ = path;
}
