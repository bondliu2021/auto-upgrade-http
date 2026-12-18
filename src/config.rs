use serde::{Deserialize, Serialize};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

fn default_true() -> bool {
    true
}

fn default_theme() -> String {
    "system".into()
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct ServerProfile {
    pub host: String,
    pub port: u32,
    pub proto: String,
    pub auth: bool,
    pub user: String,
    pub pass: String,
    pub path: String,
    pub bucket: String,
    pub region: String,
    pub prefix: String,
    pub access_key: String,
    pub secret_key: String,
    /// S3/MinIO 寻址方式：true=Path-style（MinIO 默认），false=Virtual-hosted-style。
    #[serde(default = "default_true")]
    pub path_style: bool,
    pub timeout: u64,
}

impl Default for ServerProfile {
    fn default() -> Self {
        Self::webdav()
    }
}

impl ServerProfile {
    pub fn webdav() -> Self {
        Self {
            host: "upd.contoso.local".into(),
            port: 8443,
            proto: "https".into(),
            auth: false,
            user: "svc-update".into(),
            pass: String::new(),
            path: "/updata".into(),
            bucket: "w11updates".into(),
            region: "us-east-1".into(),
            prefix: "packages/".into(),
            access_key: String::new(),
            secret_key: String::new(),
            path_style: true,
            timeout: 30,
        }
    }
    pub fn s3() -> Self {
        Self {
            // MinIO 默认：HTTP API 端口 9000，Path-style 寻址，区域缺省 us-east-1
            host: "minio.contoso.local".into(),
            port: 9000,
            proto: "http".into(),
            auth: false,
            user: String::new(),
            pass: String::new(),
            path: "/updata".into(),
            bucket: "w11updates".into(),
            region: "us-east-1".into(),
            prefix: "packages/".into(),
            access_key: String::new(),
            secret_key: String::new(),
            path_style: true,
            timeout: 30,
        }
    }
}

fn default_webdav_profile() -> ServerProfile {
    ServerProfile::webdav()
}
fn default_s3_profile() -> ServerProfile {
    ServerProfile::s3()
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct Config {
    pub server_type: String,
    // 当前生效服务器类型的镜像字段（网络/校验/worker 读取；保存时与 serverType 对应 profile 同步）
    pub host: String,
    pub port: u32,
    pub path: String,
    pub proto: String,
    pub auth: bool,
    pub user: String,
    pub pass: String,
    pub bucket: String,
    pub region: String,
    pub prefix: String,
    pub access_key: String,
    pub secret_key: String,
    #[serde(default = "default_true")]
    pub path_style: bool,
    pub timeout: u64,
    // WebDAV 与 S3 各自独立持久化的服务器配置
    #[serde(default = "default_webdav_profile")]
    pub webdav: ServerProfile,
    #[serde(default = "default_s3_profile")]
    pub s3: ServerProfile,
    pub ca_file: String,
    pub listing_mode: String,
    pub dir: String,
    pub parallel: u32,
    pub limit: u32,
    pub verify: bool,
    pub retry: u32,
    pub exclude: Vec<String>,
    pub auto_check: bool,
    pub interval: String,
    pub auto_launch: bool,
    pub exe: String,
    pub no_update_run: bool,
    pub update_mode: String,
    pub auto_close: bool,
    pub prompt_reboot: bool,
    /// 默认主题：light / dark / system（启动时据此决定窗口主题，保存在 exe 配置中）。
    #[serde(default = "default_theme")]
    pub theme: String,
}

impl Default for Config {
    fn default() -> Self {
        let wd = ServerProfile::webdav();
        let s3 = ServerProfile::s3();
        Self {
            server_type: "webdav".into(),
            host: wd.host.clone(),
            port: wd.port,
            path: wd.path.clone(),
            proto: wd.proto.clone(),
            auth: wd.auth,
            user: wd.user.clone(),
            pass: wd.pass.clone(),
            bucket: wd.bucket.clone(),
            region: wd.region.clone(),
            prefix: wd.prefix.clone(),
            access_key: wd.access_key.clone(),
            secret_key: wd.secret_key.clone(),
            path_style: wd.path_style,
            timeout: wd.timeout,
            webdav: wd,
            s3,
            ca_file: String::new(),
            listing_mode: "auto".into(),
            // 下载目录默认留空：留空时运行期使用程序所在目录
            dir: String::new(),
            parallel: 1,
            limit: 0,
            verify: true,
            retry: 3,
            exclude: vec!["*.sha256".into()],
            auto_check: true,
            interval: "startup".into(),
            auto_launch: true,
            // 运行的程序默认留空（由用户在设置窗选择）
            exe: String::new(),
            no_update_run: true,
            update_mode: "manual".into(),
            auto_close: true,
            prompt_reboot: false,
            theme: "system".into(),
        }
    }
}

impl Config {
    pub fn is_auto(&self) -> bool {
        self.update_mode == "auto"
    }
    pub fn is_s3(&self) -> bool {
        self.server_type == "s3"
    }

    /// 下载目录：留空时默认使用当前 exe 所在目录。
    pub fn download_dir(&self) -> PathBuf {
        let s = self.dir.trim();
        if s.is_empty() {
            crate::platform::app_dir()
        } else {
            PathBuf::from(s)
        }
    }

    /// Normalized WebDAV directory path without trailing slash; root is "/".
    pub fn webdav_path(&self) -> String {
        let p = self.path.trim().replace('\\', "/");
        let mut segs: Vec<&str> = Vec::new();
        for seg in p.split('/') {
            if seg.is_empty() || seg == "." {
                continue;
            }
            segs.push(seg);
        }
        if segs.is_empty() {
            "/".to_string()
        } else {
            format!("/{}", segs.join("/"))
        }
    }

    pub fn host_label(&self) -> String {
        if self.is_s3() {
            format!("{}@{}:{}", self.bucket, self.host, self.port)
        } else {
            format!("{}:{}", self.host, self.port)
        }
    }

    fn profile_from_flat(&self) -> ServerProfile {
        ServerProfile {
            host: self.host.clone(),
            port: self.port,
            proto: self.proto.clone(),
            auth: self.auth,
            user: self.user.clone(),
            pass: self.pass.clone(),
            path: self.path.clone(),
            bucket: self.bucket.clone(),
            region: self.region.clone(),
            prefix: self.prefix.clone(),
            access_key: self.access_key.clone(),
            secret_key: self.secret_key.clone(),
            path_style: self.path_style,
            timeout: self.timeout,
        }
    }

    fn apply_profile(&mut self, p: &ServerProfile) {
        self.host = p.host.clone();
        self.port = p.port;
        self.proto = p.proto.clone();
        self.auth = p.auth;
        self.user = p.user.clone();
        self.pass = p.pass.clone();
        self.path = p.path.clone();
        self.bucket = p.bucket.clone();
        self.region = p.region.clone();
        self.prefix = p.prefix.clone();
        self.access_key = p.access_key.clone();
        self.secret_key = p.secret_key.clone();
        self.path_style = p.path_style;
        self.timeout = p.timeout;
    }

    /// 把当前生效的扁平字段写回当前 serverType 对应的独立配置块。
    pub fn sync_active_profile_from_flat(&mut self) {
        let p = self.profile_from_flat();
        if self.is_s3() {
            self.s3 = p;
        } else {
            self.webdav = p;
        }
    }

    pub fn canonicalized(mut self) -> Config {
        self.sync_active_profile_from_flat();
        self.theme = self.theme.trim().to_ascii_lowercase();
        if self.theme.is_empty() {
            self.theme = "system".into();
        }
        self
    }

    /// 切换文件服务器类型：先保存当前类型的全部字段，再载入目标类型自己的配置，互不覆盖。
    pub fn switch_server_type(&mut self, new_type: &str) {
        if self.server_type == new_type {
            return;
        }
        self.sync_active_profile_from_flat();
        let p = if new_type == "s3" { self.s3.clone() } else { self.webdav.clone() };
        self.server_type = new_type.to_string();
        self.apply_profile(&p);
    }
}

pub fn path() -> PathBuf {
    crate::platform::program_data_dir().join("config.json")
}

// ===== 配置内嵌到 exe 尾部 =====
// 布局：[exe 原始字节][config JSON][MAGIC 16][len u64 LE][sha256(JSON) 32]
// PE 加载器忽略尾部附加数据，因此嵌入配置不影响程序运行；保存时通过
// “写 .new → 原 exe 改名 .old → .new 改名回原路径”完成自替换（运行中的 exe 可改名、不可写）。
const CFG_MAGIC: &[u8; 16] = b"W11UPGRADECFG001";
const CFG_FOOTER: usize = 16 + 8 + 32;

fn append_trailer(base: &[u8], json: &[u8]) -> Vec<u8> {
    use sha2::{Digest, Sha256};
    let mut out = Vec::with_capacity(base.len() + json.len() + CFG_FOOTER);
    out.extend_from_slice(base);
    out.extend_from_slice(json);
    let mut hasher = Sha256::new();
    hasher.update(json);
    out.extend_from_slice(CFG_MAGIC);
    out.extend_from_slice(&(json.len() as u64).to_le_bytes());
    out.extend_from_slice(&hasher.finalize());
    out
}

/// 分离出（原始 exe 字节, 内嵌 JSON）；无有效配置块或校验失败返回 None。
fn split_trailer(data: &[u8]) -> Option<(&[u8], &[u8])> {
    use sha2::{Digest, Sha256};
    if data.len() < CFG_FOOTER {
        return None;
    }
    let footer = &data[data.len() - CFG_FOOTER..];
    if &footer[0..16] != CFG_MAGIC {
        return None;
    }
    let len = u64::from_le_bytes(footer[16..24].try_into().ok()?) as usize;
    if len > data.len() - CFG_FOOTER {
        return None;
    }
    let json_end = data.len() - CFG_FOOTER;
    let json = &data[json_end - len..json_end];
    let mut hasher = Sha256::new();
    hasher.update(json);
    if hasher.finalize()[..] != footer[24..56] {
        return None;
    }
    Some((&data[..json_end - len], json))
}

static EXE_PATH: OnceLock<PathBuf> = OnceLock::new();

/// 启动时首次定位到的程序文件路径（自替换改名后仍始终指向原路径，即当前运行位置的新文件）。
fn exe_path() -> Result<PathBuf, String> {
    if let Some(p) = EXE_PATH.get() {
        return Ok(p.clone());
    }
    let p = std::env::current_exe().map_err(|e| format!("无法定位程序文件：{e}"))?;
    let _ = EXE_PATH.set(p.clone());
    Ok(p)
}

/// 读取内嵌在程序文件尾部的配置。
fn load_embedded() -> Option<Config> {
    let data = std::fs::read(exe_path().ok()?).ok()?;
    let (_base, json) = split_trailer(&data)?;
    let text = std::str::from_utf8(json).ok()?;
    parse_config_str(text).ok()
}

/// 清理上次自替换遗留的 `.new*` / `.old*`（尽力而为，失败忽略；运行中的旧映像可能仍被占用）。
pub fn cleanup_leftovers() {
    let Ok(exe) = exe_path() else { return };
    cleanup_leftovers_for(&exe);
}

fn cleanup_leftovers_for(exe: &Path) {
    let Some(dir) = exe.parent() else { return };
    let Some(name) = exe.file_name().and_then(|n| n.to_str()) else { return };
    let new_prefix = format!("{name}.new");
    let old_prefix = format!("{name}.old");
    if let Ok(rd) = std::fs::read_dir(dir) {
        for ent in rd.flatten() {
            if let Some(fname) = ent.file_name().to_str() {
                if fname == new_prefix
                    || fname.starts_with(&format!("{new_prefix}."))
                    || fname == old_prefix
                    || fname.starts_with(&format!("{old_prefix}."))
                {
                    let _ = std::fs::remove_file(ent.path());
                }
            }
        }
    }
}

/// 把指定 exe 改写为携带内嵌配置的新文件：写临时 .new → 原文件改名唯一 .old → .new 改名回原路径。
fn rewrite_exe_with_config(exe: &Path, cfg: &Config) -> Result<(), String> {
    let data = std::fs::read(exe).map_err(|e| format!("无法读取程序文件（{exe:?}）：{e}"))?;
    let base = split_trailer(&data).map(|(b, _)| b).unwrap_or(&data[..]);
    let text = serde_json::to_string_pretty(&cfg.clone().canonicalized()).map_err(|e| e.to_string())?;

    let Some(name) = exe.file_name().and_then(|n| n.to_str()) else {
        return Err("无法定位程序文件名".into());
    };
    let Some(parent) = exe.parent() else {
        return Err("无法定位程序目录".into());
    };
    let pid = std::process::id();
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let new_path = parent.join(format!("{name}.new.{pid}"));
    let old_path = parent.join(format!("{name}.old.{pid}.{stamp}"));

    {
        let mut f = std::fs::File::create(&new_path)
            .map_err(|e| format!("无法在程序目录写入（请检查权限）：{e}"))?;
        f.write_all(&append_trailer(base, text.as_bytes()))
            .map_err(|e| format!("写入程序文件失败：{e}"))?;
        f.flush().ok();
        f.sync_all().map_err(|e| format!("写入程序文件失败：{e}"))?;
    }

    // 自替换：运行中的 exe 允许改名；每次用唯一 .old 名，避免同一进程多次保存冲突
    std::fs::rename(exe, &old_path).map_err(|e| {
        let _ = std::fs::remove_file(&new_path);
        format!("无法替换程序文件（请检查是否被占用或只读）：{e}")
    })?;
    if let Err(e) = std::fs::rename(&new_path, exe) {
        let _ = std::fs::rename(&old_path, exe);
        let _ = std::fs::remove_file(&new_path);
        return Err(format!("无法写入程序文件：{e}"));
    }
    // 非运行映像的旧文件可直接删除；正在运行的旧映像延迟删除并留待下次启动清理
    if std::fs::remove_file(&old_path).is_err() {
        crate::platform::movefile_delay_delete(&old_path.to_string_lossy());
    }
    cleanup_leftovers_for(exe);
    Ok(())
}

/// 把全部配置写入程序文件（exe 尾部数据块），并尽力把旧版外部 config.json 留档为 .bak。
fn embed_into_exe(cfg: &Config) -> Result<(), String> {
    let exe = exe_path()?;
    rewrite_exe_with_config(&exe, cfg)?;

    // 旧版外部配置留档，避免与新内嵌配置混淆
    let legacy = path();
    if legacy.is_file() {
        let bak = legacy.with_extension("json.bak");
        let _ = std::fs::remove_file(&bak);
        let _ = std::fs::rename(&legacy, &bak);
    }
    Ok(())
}

pub fn parse_config_str(s: &str) -> Result<Config, String> {
    let val: serde_json::Value = serde_json::from_str(s).map_err(|e| e.to_string())?;
    let has_profiles = val.get("webdav").is_some() || val.get("s3").is_some();
    let mut cfg: Config = serde_json::from_value(val).map_err(|e| e.to_string())?;
    if !has_profiles {
        // 旧版单块配置迁移：把当前扁平字段归入当前 serverType，另一类型保留默认
        let flat = cfg.profile_from_flat();
        if cfg.is_s3() {
            cfg.s3 = flat;
            cfg.webdav = ServerProfile::webdav();
        } else {
            cfg.webdav = flat;
            cfg.s3 = ServerProfile::s3();
        }
    }
    Ok(cfg.canonicalized())
}

pub fn load() -> Config {
    cleanup_leftovers();
    // 优先：内嵌在程序文件（exe）尾部的配置
    if let Some(cfg) = load_embedded() {
        return cfg;
    }
    // 兜底：旧版外部 config.json（首次运行或旧版本升级后尚未保存过设置）
    match std::fs::read_to_string(path()) {
        Ok(s) => parse_config_str(&s).unwrap_or_else(|e| {
            crate::platform::warn_log(&format!("config.json 解析失败，使用默认值: {e}"));
            Config::default()
        }),
        Err(_) => Config::default(),
    }
}

/// 保存全部配置：写入程序文件（exe 尾部数据块）。
pub fn save(cfg: &Config) -> Result<(), String> {
    embed_into_exe(cfg)
}

pub fn validate(cfg: &Config) -> Result<(), (&'static str, String)> {
    let host = cfg.host.trim();
    if host.is_empty() || host.contains(char::is_whitespace) || host.contains('/') {
        return Err(("host", if cfg.is_s3() { "请填写服务端点（不含空格与斜杠）" } else { "请填写服务器地址（不含空格与斜杠）" }.into()));
    }
    if cfg.port < 1 || cfg.port > 65535 {
        return Err(("port", "端口需为 1–65535 之间的整数".into()));
    }
    if !cfg.is_s3() {
        let p = cfg.path.trim();
        if p.chars().any(|c| c.is_whitespace() || c == '?' || c == '#' || c == '\\' || c == ':') || p.contains("..") {
            return Err(("path", "路径不能包含空格、?、#、\\、: 或 ..".into()));
        }
        if !p.is_empty() && !p.starts_with('/') {
            return Err(("path", "路径需以 / 开头，例如 /updata".into()));
        }
    }
    if cfg.is_s3() {
        if cfg.proto.eq_ignore_ascii_case("ftp") {
            return Err(("proto", "S3 仅支持 HTTP/HTTPS 协议".into()));
        }
        let b = cfg.bucket.trim();
        if b.is_empty() || b.contains(char::is_whitespace) || b.contains('/') {
            return Err(("bucket", "请填写存储桶名称（不含空格与斜杠）".into()));
        }
        if cfg.access_key.trim().is_empty() {
            return Err(("accessKey", "请填写访问密钥 ID".into()));
        }
        if cfg.secret_key.trim().is_empty() {
            return Err(("secretKey", "请填写私有密钥".into()));
        }
        let region = cfg.region.trim();
        if region.contains(char::is_whitespace) || region.contains('/') {
            return Err(("region", "区域不能包含空格或斜杠；MinIO 可留空（默认 us-east-1）".into()));
        }
        let prefix = cfg.prefix.trim();
        if prefix.contains("..") || prefix.contains('\\') || prefix.contains('?') || prefix.contains('#') {
            return Err(("prefix", "路径前缀不能包含 ..、\\、? 或 #".into()));
        }
    } else if cfg.auth && cfg.user.trim().is_empty() {
        return Err(("user", "启用身份验证后需填写用户名".into()));
    }
    if !["system", "light", "dark"].contains(&cfg.theme.as_str()) {
        return Err(("theme", "默认主题仅允许浅色/深色/跟随系统".into()));
    }
    if (cfg.auto_launch || cfg.no_update_run) && cfg.exe.trim().is_empty() {
        return Err(("exe", "启用自动启动或直接运行程序时需填写程序路径".into()));
    }
    if !cfg.ca_file.trim().is_empty() && !std::path::Path::new(cfg.ca_file.trim()).is_file() {
        return Err(("caFile", "配置中的 caFile 指向的证书文件不存在".into()));
    }
    if !cfg.is_s3() && !["auto", "propfind", "html"].contains(&cfg.listing_mode.as_str()) {
        return Err(("listingMode", "配置中的 listingMode 仅允许 auto/propfind/html".into()));
    }
    for pat in &cfg.exclude {
        if !pat.chars().all(|c| c != '/' && c != '\\' && c != '\n' && c != '\r' && c != ':' && c != '<' && c != '>' && c != '"' && c != '|') {
            return Err(("exclude", "配置中的 exclude 仅允许文件名与 * / ? 通配符".into()));
        }
    }
    // 下载目录：留空时由程序默认使用 exe 所在目录；非空时需存在且可写
    if !cfg.dir.trim().is_empty() {
        let d = std::path::Path::new(cfg.dir.trim());
        if !d.is_dir() {
            return Err(("dir", "下载目录不存在".into()));
        }
        let probe = d.join(format!(".w11upgrade_write_test_{}", std::process::id()));
        match std::fs::File::create(&probe) {
            Ok(_) => {
                let _ = std::fs::remove_file(&probe);
            }
            Err(e) => return Err(("dir", format!("下载目录不可写：{e}"))),
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn default_values() {
        let c = Config::default();
        assert_eq!(c.server_type, "webdav");
        assert_eq!(c.host, "upd.contoso.local");
        assert_eq!(c.port, 8443);
        assert_eq!(c.proto, "https");
        assert_eq!(c.path, "/updata");
        assert!(!c.auth);
        assert_eq!(c.timeout, 30);
        assert_eq!(c.parallel, 1);
        assert_eq!(c.limit, 0);
        assert!(c.verify);
        assert_eq!(c.retry, 3);
        assert_eq!(c.exclude, vec!["*.sha256".to_string()]);
        assert!(c.auto_check);
        assert_eq!(c.interval, "startup");
        assert!(c.auto_launch);
        assert!(c.no_update_run);
        assert_eq!(c.update_mode, "manual");
        assert!(c.auto_close);
        assert!(!c.prompt_reboot);
        assert_eq!(c.theme, "system");
        assert_eq!(c.exe, "");
        // 下载目录默认留空：空值时运行期回退到程序所在目录
        assert_eq!(c.dir, "");
        assert_eq!(c.download_dir(), crate::platform::app_dir());
        assert_eq!(c.webdav.host, "upd.contoso.local");
        // S3 默认按 MinIO 配置：HTTP + 9000 + Path-style
        assert_eq!(c.s3.port, 9000);
        assert_eq!(c.s3.proto, "http");
        assert_eq!(c.s3.host, "minio.contoso.local");
        assert!(c.s3.path_style);
        assert!(c.path_style);
    }
    #[test]
    fn serde_roundtrip() {
        let mut c = Config::default();
        c.host = "example.test".into();
        c.port = 9000;
        c.auth = true;
        c.listing_mode = "html".into();
        let c = c.canonicalized();
        let s = serde_json::to_string(&c).unwrap();
        let d: Config = serde_json::from_str(&s).unwrap();
        let d = d.canonicalized();
        assert_eq!(c, d);
        assert!(s.contains("\"serverType\""));
        assert!(s.contains("\"noUpdateRun\""));
        assert!(s.contains("\"webdav\""));
        assert!(s.contains("\"s3\""));
    }
    #[test]
    fn profiles_are_independent_when_switching() {
        let mut c = Config::default();
        c.host = "dav.local".into();
        c.port = 8090;
        c.proto = "http".into();
        c.path = "/updata".into();
        c.auth = true;
        c.user = "u1".into();
        c.pass = "p1".into();
        c.timeout = 60;
        c.switch_server_type("s3");
        assert_eq!(c.server_type, "s3");
        assert_eq!(c.port, 9000);
        assert_eq!(c.proto, "http");
        assert_eq!(c.path, "/updata");
        assert!(c.path_style);
        c.host = "minio.local".into();
        c.port = 9001;
        c.proto = "https".into();
        c.bucket = "bucket-x".into();
        c.region = "".into();
        c.prefix = "pkgs/".into();
        c.access_key = "AK".into();
        c.secret_key = "SK".into();
        c.path_style = false;
        c.timeout = 15;
        c.switch_server_type("webdav");
        assert_eq!(c.host, "dav.local");
        assert_eq!(c.port, 8090);
        assert_eq!(c.proto, "http");
        assert_eq!(c.path, "/updata");
        assert!(c.auth);
        assert_eq!(c.user, "u1");
        assert_eq!(c.pass, "p1");
        assert_eq!(c.timeout, 60);
        c.switch_server_type("s3");
        assert_eq!(c.host, "minio.local");
        assert_eq!(c.port, 9001);
        assert_eq!(c.proto, "https");
        assert_eq!(c.bucket, "bucket-x");
        assert_eq!(c.prefix, "pkgs/");
        assert_eq!(c.access_key, "AK");
        assert_eq!(c.secret_key, "SK");
        assert!(!c.path_style);
        assert_eq!(c.timeout, 15);
    }
    #[test]
    fn profiles_roundtrip_through_json_and_legacy_migration() {
        let mut c = Config::default();
        c.host = "dav.local".into();
        c.port = 8090;
        c.proto = "http".into();
        c.path = "/updata2".into();
        c.switch_server_type("s3");
        c.host = "minio.local".into();
        c.port = 9000;
        c.bucket = "b2".into();
        c.access_key = "ak".into();
        c.secret_key = "sk".into();
        c.switch_server_type("webdav");
        let c = c.canonicalized();
        let text = serde_json::to_string_pretty(&c).unwrap();
        let d = parse_config_str(&text).unwrap();
        assert_eq!(d.host, "dav.local");
        assert_eq!(d.port, 8090);
        assert_eq!(d.path, "/updata2");
        assert_eq!(d.s3.host, "minio.local");
        assert_eq!(d.s3.port, 9000);
        assert_eq!(d.s3.bucket, "b2");
        // 旧版无 webdav/s3 块的配置：扁平字段迁入当前类型
        let legacy = r#"{"serverType":"webdav","host":"10.0.3.170","port":8090,"proto":"http","path":"/updata","dir":"C:\\x","parallel":2}"#;
        let m = parse_config_str(legacy).unwrap();
        assert_eq!(m.host, "10.0.3.170");
        assert_eq!(m.port, 8090);
        assert_eq!(m.path, "/updata");
        assert_eq!(m.webdav.host, "10.0.3.170");
        assert_eq!(m.parallel, 2);
    }
    #[test]
    fn exe_trailer_roundtrip_and_tamper() {
        let base = b"MZ\x90\x00fake-pe-image-bytes".to_vec();
        let mut c = Config::default();
        c.host = "dav.local".into();
        c.path = "/updata".into();
        let json = serde_json::to_string_pretty(&c).unwrap();
        let one = append_trailer(&base, json.as_bytes());
        let (b, j) = split_trailer(&one).expect("应能解析出尾部配置");
        assert_eq!(b, &base[..]);
        assert_eq!(std::str::from_utf8(j).unwrap(), json);
        // 重复嵌入复用同一 base，不叠加
        let two = append_trailer(b, json.as_bytes());
        assert_eq!(one, two);
        // 未嵌入配置的普通 exe
        assert!(split_trailer(&base).is_none());
        // JSON 被篡改 → SHA256 校验失败
        let mut bad = one.clone();
        let idx = one.len() - CFG_FOOTER - 3;
        bad[idx] ^= 0xFF;
        assert!(split_trailer(&bad).is_none());
        // 过短文件
        assert!(split_trailer(&one[..10]).is_none());
        // 内嵌 JSON 可被正常解析（含 webdav/s3 分块）
        let parsed = parse_config_str(std::str::from_utf8(j).unwrap()).unwrap();
        assert_eq!(parsed.host, "dav.local");
        assert_eq!(parsed.webdav.host, "dav.local");
    }
    #[test]
    fn theme_config_roundtrip_and_validation() {
        let mut c = Config::default();
        assert_eq!(c.theme, "system");
        c.theme = " Dark ".into();
        c.exe = "C:\\Program Files\\App\\app.exe".into();
        let mut c = c.canonicalized();
        assert_eq!(c.theme, "dark");
        assert_eq!(validate(&c), Ok(()));
        c.theme = "blue".into();
        assert_eq!(validate(&c).unwrap_err().0, "theme");
        let c2: Config = serde_json::from_str(r#"{"theme":"light"}"#).unwrap();
        assert_eq!(c2.theme, "light");
        let c3: Config = serde_json::from_str(r#"{}"#).unwrap();
        assert_eq!(c3.theme, "system");
    }

    #[test]
    fn validate_fields() {
        let mut c = Config::default();
        let dir = std::env::temp_dir();
        c.dir = dir.to_string_lossy().into();
        c.exe = "x.exe".into();
        assert_eq!(validate(&c), Ok(()));
        // 下载目录留空允许（运行时默认 exe 所在目录）
        c.dir = "   ".into();
        assert_eq!(validate(&c), Ok(()));
        assert_eq!(c.download_dir(), crate::platform::app_dir());
        c.dir = dir.to_string_lossy().into();
        c.host = "bad host".into();
        assert_eq!(validate(&c).unwrap_err().0, "host");
        c.host = "ok.test".into();
        c.port = 0;
        assert_eq!(validate(&c).unwrap_err().0, "port");
        c.port = 8443;
        c.path = "updata".into();
        assert_eq!(validate(&c).unwrap_err().0, "path");
        c.path = "/up data".into();
        assert_eq!(validate(&c).unwrap_err().0, "path");
        c.path = "/updata".into();
        c.exe = "  ".into();
        assert_eq!(validate(&c).unwrap_err().0, "exe");
        c.exe = "x.exe".into();
        c.ca_file = "C:\\not-exist-ca.pem".into();
        assert_eq!(validate(&c).unwrap_err().0, "caFile");
        c.ca_file.clear();
        c.listing_mode = "bad".into();
        assert_eq!(validate(&c).unwrap_err().0, "listingMode");
        c.listing_mode = "auto".into();
        c.exclude = vec!["a/b".into()];
        assert_eq!(validate(&c).unwrap_err().0, "exclude");
        c.exclude = vec!["*.sha256".into()];
        c.server_type = "s3".into();
        c.bucket = "bad/bucket".into();
        assert_eq!(validate(&c).unwrap_err().0, "bucket");
        c.bucket = "w11updates".into();
        assert_eq!(validate(&c).unwrap_err().0, "accessKey");
        c.access_key = "k".into();
        assert_eq!(validate(&c).unwrap_err().0, "secretKey");
        c.secret_key = "s".into();
        assert_eq!(validate(&c), Ok(()));
        c.region = "bad region".into();
        assert_eq!(validate(&c).unwrap_err().0, "region");
        c.region = "".into();
        assert_eq!(validate(&c), Ok(()));
        c.prefix = "pkgs/../x".into();
        assert_eq!(validate(&c).unwrap_err().0, "prefix");
        c.prefix = "packages/".into();
        // S3 也校验 caFile（MinIO 自签名 HTTPS 场景）
        c.ca_file = "C:\\not-exist-minio-ca.pem".into();
        assert_eq!(validate(&c).unwrap_err().0, "caFile");
        c.ca_file.clear();
        c.proto = "ftp".into();
        assert_eq!(validate(&c).unwrap_err().0, "proto");
    }
}


#[cfg(test)]
mod rewrite_tests {
    use super::*;

    #[test]
    #[ignore]
    fn embed_s3_config_live() {
        let exe = PathBuf::from(std::env::var("W11_EMBED_EXE").expect("W11_EMBED_EXE"));
        let mut c = Config::default();
        c.switch_server_type("s3");
        c.host = std::env::var("W11_S3_HOST").expect("W11_S3_HOST");
        c.port = std::env::var("W11_S3_PORT").unwrap_or_else(|_| "9000".into()).parse().unwrap();
        c.proto = std::env::var("W11_S3_PROTO").unwrap_or_else(|_| "http".into());
        c.bucket = std::env::var("W11_S3_BUCKET").expect("W11_S3_BUCKET");
        c.region = std::env::var("W11_S3_REGION").unwrap_or_else(|_| "us-east-1".into());
        c.prefix = std::env::var("W11_S3_PREFIX").unwrap_or_default();
        c.access_key = std::env::var("W11_S3_ACCESS_KEY").expect("W11_S3_ACCESS_KEY");
        c.secret_key = std::env::var("W11_S3_SECRET_KEY").expect("W11_S3_SECRET_KEY");
        c.path_style = true;
        c.update_mode = "auto".into();
        c.auto_launch = false;
        c.no_update_run = false;
        c.exe = String::new();
        c.dir = std::env::var("W11_S3_DIR").unwrap_or_default();
        c.auto_check = true;
        c.verify = true;
        c.sync_active_profile_from_flat();
        rewrite_exe_with_config(&exe, &c).unwrap();
    }

    #[test]
    fn rewrite_fake_exe_twice_keeps_single_trailer_and_no_leftovers() {
        let dir = std::env::temp_dir().join(format!("w11up_rewrite_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let target = dir.join("W11Upgrade.exe");
        let base = b"MZfake-exe-payload-for-rewrite-test".to_vec();
        std::fs::write(&target, &base).unwrap();

        let mut c = Config::default();
        c.host = "first.local".into();
        c.path = "/up1".into();
        rewrite_exe_with_config(&target, &c).unwrap();
        let d1 = std::fs::read(&target).unwrap();
        let (b1, j1) = split_trailer(&d1).expect("first trailer");
        assert_eq!(b1, &base[..]);
        assert_eq!(parse_config_str(std::str::from_utf8(j1).unwrap()).unwrap().host, "first.local");

        // 同一文件第二次保存：应替换旧 trailer，原始 exe 不变
        c.host = "second.local".into();
        c.path = "/up2".into();
        rewrite_exe_with_config(&target, &c).unwrap();
        let d2 = std::fs::read(&target).unwrap();
        let (b2, j2) = split_trailer(&d2).expect("second trailer");
        assert_eq!(b2, &base[..]);
        let parsed = parse_config_str(std::str::from_utf8(j2).unwrap()).unwrap();
        assert_eq!(parsed.host, "second.local");
        assert_eq!(parsed.path, "/up2");
        // 临时文件/旧文件不残留（非运行映像可立即删除）
        let leftovers: Vec<String> = std::fs::read_dir(&dir)
            .unwrap()
            .flatten()
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .filter(|n| n.contains(".old") || n.contains(".new"))
            .collect();
        assert!(leftovers.is_empty(), "leftovers: {leftovers:?}");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
