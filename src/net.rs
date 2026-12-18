use crate::config::Config;
use crate::events::{Control, RemoteFile};
use crate::util;
use base64::Engine;
use regex::Regex;
use std::io::{Read, Write};
use std::path::Path;
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

#[derive(Debug, Clone)]
pub struct CoreError {
    pub msg: String,
    pub detail: String,
    pub code: i32,
}

impl CoreError {
    pub fn new(msg: impl Into<String>, detail: impl Into<String>) -> Self {
        Self { msg: msg.into(), detail: detail.into(), code: 3 }
    }
    pub fn cancel() -> Self {
        Self { msg: "已取消".into(), detail: String::new(), code: 8 }
    }
    pub fn is_cancel(&self) -> bool {
        self.code == 8
    }
}

pub type Result<T> = std::result::Result<T, CoreError>;

pub struct Throttle {
    rate: f64,
    state: Mutex<(f64, Instant)>,
}

impl Throttle {
    pub fn new(limit_mb_per_s: u32) -> Self {
        let rate = limit_mb_per_s as f64 * 1024.0 * 1024.0;
        Self { rate, state: Mutex::new((rate.max(1.0), Instant::now())) }
    }
    pub fn consume(&self, n: usize) {
        if self.rate <= 0.0 {
            return;
        }
        loop {
            let wait = {
                let mut st = self.state.lock().unwrap();
                let now = Instant::now();
                let dt = now.duration_since(st.1).as_secs_f64();
                st.1 = now;
                st.0 = (st.0 + dt * self.rate).min(self.rate);
                let need = n as f64;
                if st.0 >= need {
                    st.0 -= need;
                    return;
                }
                let missing = need - st.0;
                (missing / self.rate).min(0.05)
            };
            std::thread::sleep(Duration::from_secs_f64(wait));
        }
    }
}

pub struct Http {
    agent: ureq::Agent,
    pub origin: String,
    #[allow(dead_code)]
    pub base: String,
    pub cfg: Config,
}

fn basic_header(user: &str, pass: &str) -> String {
    let raw = format!("{}:{}", user, pass);
    format!("Basic {}", base64::engine::general_purpose::STANDARD.encode(raw.as_bytes()))
}

fn build_agent(cfg: &Config) -> Result<ureq::Agent> {
    let mut roots = rustls::RootCertStore::empty();
    roots.extend(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
    if !cfg.ca_file.trim().is_empty() {
        let pem = std::fs::read_to_string(cfg.ca_file.trim())
            .map_err(|e| CoreError::new("无法读取自定义 CA 证书", format!("caFile: {e}")))?;
        let mut added = 0;
        for block in pem.split("-----BEGIN CERTIFICATE-----").skip(1) {
            if let Some(end) = block.find("-----END CERTIFICATE-----") {
                let b64: String = block[..end].chars().filter(|c| !c.is_whitespace()).collect();
                if let Ok(der) = base64::engine::general_purpose::STANDARD.decode(b64) {
                    if roots.add(rustls_pki_types::CertificateDer::from(der)).is_ok() {
                        added += 1;
                    }
                }
            }
        }
        if added == 0 {
            return Err(CoreError::new("自定义 CA 证书无效", "caFile 中未找到有效的 PEM 证书"));
        }
    }
    #[allow(deprecated)]
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let tls = rustls::ClientConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .map_err(|e| CoreError::new("TLS 配置失败", e.to_string()))?
        .with_root_certificates(roots)
        .with_no_client_auth();
    let timeout = Duration::from_secs(cfg.timeout.max(1));
    let mut builder = ureq::AgentBuilder::new()
        .timeout_connect(Duration::from_secs(10))
        .timeout_read(timeout)
        .timeout_write(timeout)
        .tls_config(Arc::new(tls))
        .user_agent("W11Upgrade/1.0");
    let proxy_env = std::env::var("HTTPS_PROXY")
        .or_else(|_| std::env::var("https_proxy"))
        .or_else(|_| std::env::var("HTTP_PROXY"))
        .or_else(|_| std::env::var("http_proxy"))
        .ok();
    let no_proxy = std::env::var("NO_PROXY").or_else(|_| std::env::var("no_proxy")).unwrap_or_default();
    let bypass = no_proxy.split(',').any(|entry| {
        let e = entry.trim().trim_start_matches('.').to_lowercase();
        if e.is_empty() {
            return false;
        }
        if e == "*" {
            return true;
        }
        let host = cfg.host.trim().to_lowercase();
        host == e || host.ends_with(&format!(".{e}"))
    });
    if let Some(p) = proxy_env {
        let p = p.trim().to_string();
        if !p.is_empty() && !bypass {
            if let Ok(proxy) = ureq::Proxy::new(&p) {
                builder = builder.proxy(proxy);
            }
        }
    }
    Ok(builder.build())
}

impl Http {
    pub fn new(cfg: &Config) -> Result<Self> {
        let proto = cfg.proto.trim().to_lowercase();
        let origin = format!("{}://{}:{}", proto, cfg.host.trim(), cfg.port);
        let base = if cfg.is_s3() {
            let p = cfg.prefix.trim().trim_matches('/');
            if p.is_empty() { format!("{}/", origin) } else { format!("{}/{}/", origin, p) }
        } else {
            let p = cfg.webdav_path();
            if p == "/" { format!("{}/", origin) } else { format!("{}{}/", origin, p) }
        };
        Ok(Self { agent: build_agent(cfg)?, origin, base, cfg: cfg.clone() })
    }

    fn auth(&self, req: ureq::Request) -> ureq::Request {
        if self.cfg.auth && !self.cfg.is_s3() {
            req.set("Authorization", &basic_header(&self.cfg.user, &self.cfg.pass))
        } else {
            req
        }
    }

    pub fn fetch_listing(&self) -> Result<Vec<RemoteFile>> {
        if self.cfg.is_s3() {
            return self.fetch_s3_listing();
        }
        if self.cfg.proto.eq_ignore_ascii_case("ftp") {
            return Err(CoreError::new(
                "当前版本暂不支持 FTP 协议",
                "请改用 HTTP 或 HTTPS 连接更新服务器",
            ));
        }
        // WebDAV 访问地址 = 协议://服务器地址:端口 + 路径 + "/"（路径是权威更新目录，不回退到根目录）
        let bases = vec![self.base.clone()];

        let mode = self.cfg.listing_mode.as_str();
        if mode == "html" {
            let mut last_err = None;
            for b in &bases {
                match self.fetch_html(b) {
                    Ok(v) => return Ok(v),
                    Err(e) => last_err = Some(e),
                }
            }
            return Err(last_err.unwrap_or_else(|| CoreError::new("更新目录未返回文件列表", "请确认地址正确且服务器已开启目录浏览")));
        }

        let mut last_err = None;
        for b in &bases {
            match self.fetch_propfind(b) {
                Ok(v) => return Ok(v),
                Err(e) => {
                    let fallback = mode == "auto" && (e.code == 405 || e.code == 501 || e.code == 404);
                    if fallback {
                        if let Ok(v) = self.fetch_html(b) {
                            return Ok(v);
                        }
                    }
                    last_err = Some(e);
                }
            }
        }
        if mode == "auto" {
            for b in &bases {
                if let Ok(v) = self.fetch_html(b) {
                    return Ok(v);
                }
            }
        }
        Err(last_err.unwrap_or_else(|| CoreError::new("无法获取更新文件列表", "请检查服务器地址与网络")))
    }

    // ===== S3 / MinIO（ListObjectsV2 + SigV4）=====

    fn s3_region(&self) -> String {
        let r = self.cfg.region.trim();
        if r.is_empty() {
            "us-east-1".to_string()
        } else {
            r.to_string()
        }
    }

    /// 请求 Host 值（与 ureq 生成规则一致：默认端口不带端口号）。
    fn s3_authority(&self) -> String {
        let host = self.cfg.host.trim();
        let host = if self.cfg.path_style {
            host.to_string()
        } else {
            format!("{}.{}", self.cfg.bucket.trim(), host)
        };
        let proto = self.cfg.proto.trim().to_ascii_lowercase();
        let port = self.cfg.port;
        let default_port = (proto == "https" && port == 443) || (proto == "http" && port == 80);
        if default_port {
            host
        } else {
            format!("{host}:{port}")
        }
    }

    /// 桶内目录前缀：去开头斜杠，非空时补结尾斜杠，保证只列当前目录直属文件。
    fn s3_prefix(&self) -> String {
        let p = self.cfg.prefix.trim().replace('\\', "/");
        let p = p.trim_start_matches('/');
        if p.is_empty() {
            String::new()
        } else if p.ends_with('/') {
            p.to_string()
        } else {
            format!("{p}/")
        }
    }

    /// 返回 (host_authority, canonical_uri)；key=None 表示桶级操作（ListObjectsV2）。
    fn s3_target(&self, key: Option<&str>) -> (String, String) {
        let authority = self.s3_authority();
        let uri = if self.cfg.path_style {
            let bucket = aws_encode(self.cfg.bucket.trim(), true);
            match key {
                Some(k) if !k.is_empty() => format!("/{bucket}/{}", aws_encode(k, false)),
                _ => format!("/{bucket}"),
            }
        } else {
            match key {
                Some(k) if !k.is_empty() => format!("/{}", aws_encode(k, false)),
                _ => "/".to_string(),
            }
        };
        (authority, uri)
    }

    fn s3_url(&self, authority: &str, canonical_uri: &str, query: &[(String, String)]) -> String {
        let proto = self.cfg.proto.trim().to_ascii_lowercase();
        let q = canonical_query(query);
        if q.is_empty() {
            format!("{proto}://{authority}{canonical_uri}")
        } else {
            format!("{proto}://{authority}{canonical_uri}?{q}")
        }
    }

    /// 构造带 SigV4 签名的 S3 GET 请求。
    fn s3_get(&self, key: Option<&str>, query: &[(String, String)], extra_headers: &[(&str, String)]) -> Result<ureq::Request> {
        let (authority, uri) = self.s3_target(key);
        let (y, mo, d, h, mi, s) = util::unix_to_parts(util::now_unix());
        let amz_date = format!("{y:04}{mo:02}{d:02}T{h:02}{mi:02}{s:02}Z");
        let auth = s3_authorization(
            "GET",
            &authority,
            &uri,
            query,
            extra_headers,
            self.cfg.access_key.trim(),
            self.cfg.secret_key.trim(),
            &self.s3_region(),
            &amz_date,
        );
        let url = self.s3_url(&authority, &uri, query);
        let mut req = self
            .agent
            .get(&url)
            .set("x-amz-date", &amz_date)
            .set("x-amz-content-sha256", S3_EMPTY_SHA256)
            .set("Authorization", &auth)
            .set("Accept-Encoding", "identity")
            .set("Cache-Control", "no-cache");
        for (k, v) in extra_headers {
            req = req.set(k, v);
        }
        Ok(req)
    }

    fn fetch_s3_listing(&self) -> Result<Vec<RemoteFile>> {
        let prefix = self.s3_prefix();
        let mut out: Vec<RemoteFile> = Vec::new();
        let mut seen = std::collections::HashSet::new();
        let mut token: Option<String> = None;
        for _page in 0..10 {
            let mut query: Vec<(String, String)> = vec![
                ("list-type".into(), "2".into()),
                ("delimiter".into(), "/".into()),
                ("max-keys".into(), "1000".into()),
            ];
            if !prefix.is_empty() {
                query.push(("prefix".into(), prefix.clone()));
            }
            if let Some(t) = &token {
                query.push(("continuation-token".into(), t.clone()));
            }
            let req = self.s3_get(None, &query, &[])?;
            let resp = req.call().map_err(|e| Self::map_s3_status(e, "获取存储桶文件列表失败"))?;
            let bytes = Self::read_limited(resp, 5 * 1024 * 1024)?;
            let text = String::from_utf8_lossy(&bytes);
            let page = self.parse_s3_listing(&text, &prefix)?;
            for f in page.files {
                if seen.insert(f.name.clone()) {
                    out.push(f);
                    if out.len() >= 2000 {
                        break;
                    }
                }
            }
            if out.len() >= 2000 || !page.truncated {
                break;
            }
            match page.next_token {
                Some(t) if token.as_deref() != Some(t.as_str()) => token = Some(t),
                _ => break,
            }
        }
        if out.is_empty() {
            return Err(CoreError {
                msg: "存储桶中未找到更新文件，请检查存储桶、路径前缀与访问权限".into(),
                detail: format!("ListObjectsV2 prefix={prefix:?} 无有效对象"),
                code: 404,
            });
        }
        Ok(out)
    }

    fn parse_s3_listing(&self, xml: &str, prefix: &str) -> Result<S3ListPage> {
        if xml.len() > 5 * 1024 * 1024 {
            return Err(CoreError::new("存储服务返回的列表过大", "超过 5 MB"));
        }
        let doc = roxmltree::Document::parse(xml)
            .map_err(|e| CoreError { msg: "存储服务返回的文件列表格式错误".into(), detail: e.to_string(), code: 4 })?;
        let root = doc.root_element();
        let child_text = |node: roxmltree::Node<'_, '_>, name: &str| -> Option<String> {
            node.children()
                .find(|n| n.is_element() && n.tag_name().name() == name)
                .and_then(|n| n.text())
                .map(|t| t.to_string())
        };
        let mut files: Vec<RemoteFile> = Vec::new();
        for node in root.children().filter(|n| n.is_element() && n.tag_name().name() == "Contents") {
            let Some(key) = child_text(node, "Key") else { continue };
            let key = key.trim().to_string();
            if key.is_empty() || key.ends_with('/') {
                continue;
            }
            if !prefix.is_empty() && !key.starts_with(prefix) {
                continue;
            }
            let name = key.rsplit('/').next().unwrap_or("").to_string();
            if key.contains("..") || key.contains('\\') || key.contains('\0') || !valid_name(&name) || self.is_excluded(&name) {
                continue;
            }
            let size = child_text(node, "Size").and_then(|v| v.trim().parse::<u64>().ok());
            let mtime = child_text(node, "LastModified").and_then(|v| util::parse_iso8601_utc(&v));
            files.push(RemoteFile { name, href: key, size, mtime });
        }
        let truncated = root
            .children()
            .find(|n| n.is_element() && n.tag_name().name() == "IsTruncated")
            .and_then(|n| n.text())
            .map(|s| s.trim().eq_ignore_ascii_case("true"))
            .unwrap_or(false);
        let next_token = root
            .children()
            .find(|n| n.is_element() && n.tag_name().name() == "NextContinuationToken")
            .and_then(|n| n.text())
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());
        Ok(S3ListPage { files, truncated, next_token })
    }

    fn map_s3_status(e: ureq::Error, what: &str) -> CoreError {
        match e {
            ureq::Error::Status(code, _resp) => {
                let msg = match code {
                    400 => "请求被存储服务拒绝（400），请检查存储桶、路径前缀与签名配置",
                    401 | 403 => "认证失败：请检查 Access Key、Secret Key 及存储桶读取权限",
                    404 => "存储桶或更新目录不存在（404）",
                    405 | 501 => "存储服务不支持该操作（405/501）",
                    500 | 502 | 503 => "存储服务暂时不可用，请稍后重试",
                    _ => what,
                };
                CoreError { msg: msg.into(), detail: format!("HTTP {code}"), code: code as i32 }
            }
            ureq::Error::Transport(t) => CoreError::new("无法连接更新服务器，请检查网络或代理设置", format!("{what}: {t}")),
        }
    }

    fn s3_get_text(&self, key: &str, max: usize) -> Result<Option<String>> {
        let req = self.s3_get(Some(key), &[], &[])?;
        match req.call() {
            Ok(resp) => {
                let bytes = Self::read_limited(resp, max)?;
                Ok(Some(String::from_utf8_lossy(&bytes).into_owned()))
            }
            Err(ureq::Error::Status(404, _)) => Ok(None),
            Err(e) => Err(Self::map_s3_status(e, "获取校验文件失败")),
        }
    }

    /// 按相对 key/href 取小文本（WebDAV 绝对 URL / S3 签名 GET），用于 .sha256 校验文件。
    pub fn get_text_for(&self, href: &str, max: usize) -> Result<Option<String>> {
        if self.cfg.is_s3() {
            self.s3_get_text(href, max)
        } else {
            let url = self.abs_url(href);
            http_get_text(self, &url, max)
        }
    }

    fn s3_download_to(
        &self,
        f: &RemoteFile,
        part: &Path,
        offset: u64,
        ctl: &Control,
        throttle: &Arc<Throttle>,
        on_progress: &mut dyn FnMut(u64),
    ) -> Result<u64> {
        let mut extra: Vec<(&str, String)> = Vec::new();
        if offset > 0 {
            extra.push(("range", format!("bytes={offset}-")));
        }
        let req = self.s3_get(Some(&f.href), &[], &extra)?;
        let resp = match req.call() {
            Ok(r) => r,
            Err(ureq::Error::Status(416, _)) => return Ok(u64::MAX),
            Err(e) => return Err(Self::map_s3_status(e, "下载失败")),
        };
        let status = resp.status();
        if status != 200 && status != 206 {
            return Err(CoreError::new("下载失败", format!("HTTP {status}")));
        }
        self.write_body(resp, part, offset, ctl, throttle, on_progress)
    }

    fn write_body(
        &self,
        resp: ureq::Response,
        part: &Path,
        offset: u64,
        ctl: &Control,
        throttle: &Arc<Throttle>,
        on_progress: &mut dyn FnMut(u64),
    ) -> Result<u64> {
        let status = resp.status();
        if status != 200 && status != 206 {
            return Err(CoreError::new("下载失败", format!("HTTP {status}")));
        }
        let append = status == 206 && offset > 0;
        let mut total = if append { offset } else { 0 };
        let mut file = if append {
            std::fs::OpenOptions::new().create(true).append(true).open(part)
        } else {
            std::fs::OpenOptions::new().create(true).write(true).truncate(true).open(part)
        }
        .map_err(|e| CoreError::new("无法写入下载目录", e.to_string()))?;
        let mut reader = resp.into_reader();
        let mut buf = vec![0u8; 64 * 1024];
        on_progress(total);
        loop {
            if ctl.cancel.load(Ordering::SeqCst) {
                return Err(CoreError::cancel());
            }
            while ctl.pause.load(Ordering::SeqCst) {
                if ctl.cancel.load(Ordering::SeqCst) {
                    return Err(CoreError::cancel());
                }
                std::thread::sleep(Duration::from_millis(20));
            }
            let n = match reader.read(&mut buf) {
                Ok(0) => break,
                Ok(n) => n,
                Err(e) => {
                    if ctl.cancel.load(Ordering::SeqCst) {
                        return Err(CoreError::cancel());
                    }
                    return Err(CoreError::new("下载中断", e.to_string()));
                }
            };
            throttle.consume(n);
            file.write_all(&buf[..n]).map_err(|e| CoreError::new("写入文件失败", e.to_string()))?;
            total += n as u64;
            on_progress(total);
        }
        file.flush().ok();
        Ok(total)
    }

    fn read_limited(resp: ureq::Response, limit: usize) -> Result<Vec<u8>> {
        let mut buf = Vec::new();
        resp.into_reader()
            .take(limit as u64 + 1)
            .read_to_end(&mut buf)
            .map_err(|e| CoreError::new("读取服务器响应失败", e.to_string()))?;
        if buf.len() > limit {
            return Err(CoreError::new("服务器返回的列表过大", format!("超过 {} 字节上限", limit)));
        }
        Ok(buf)
    }

    fn map_status(e: ureq::Error, what: &str) -> CoreError {
        match e {
            ureq::Error::Status(code, _resp) => {
                let msg = match code {
                    401 | 403 => "认证失败：请检查用户名或密码",
                    404 => "更新目录不存在（404）",
                    405 | 501 => "服务器未启用 WebDAV / PROPFIND",
                    _ => what,
                };
                CoreError { msg: msg.into(), detail: format!("HTTP {code}"), code: code as i32 }
            }
            ureq::Error::Transport(t) => CoreError::new(
                "无法连接更新服务器，请检查网络或代理设置",
                format!("{}: {t}", what),
            ),
        }
    }

    fn fetch_propfind(&self, base: &str) -> Result<Vec<RemoteFile>> {
        let body = r#"<?xml version="1.0" encoding="utf-8"?>
<D:propfind xmlns:D="DAV:"><D:prop><D:resourcetype/><D:getcontentlength/><D:getlastmodified/><D:displayname/></D:prop></D:propfind>"#;
        let req = self
            .agent
            .request("PROPFIND", base)
            .set("Depth", "1")
            .set("Content-Type", "application/xml")
            .set("Cache-Control", "no-cache");
        let resp = self.auth(req).send_string(body).map_err(|e| Self::map_status(e, "PROPFIND 请求失败"))?;
        if resp.status() != 207 {
            return Err(CoreError { msg: "更新目录未返回文件列表".into(), detail: format!("PROPFIND 状态 {}", resp.status()), code: resp.status() as i32 });
        }
        let bytes = Self::read_limited(resp, 5 * 1024 * 1024)?;
        let text = String::from_utf8_lossy(&bytes);
        let mut files = self.parse_propfind(&text)?;
        if files.is_empty() {
            return Err(CoreError { msg: "更新目录未返回文件列表，请确认地址正确且服务器已启用 WebDAV".into(), detail: "207 但无有效条目".into(), code: 404 });
        }
        self.fill_metadata(&mut files)?;
        Ok(files)
    }

    fn parse_propfind(&self, xml: &str) -> Result<Vec<RemoteFile>> {
        if xml.len() > 5 * 1024 * 1024 {
            return Err(CoreError::new("服务器返回的列表过大", "超过 5 MB"));
        }
        let doc = roxmltree::Document::parse(xml)
            .map_err(|e| CoreError { msg: "更新目录返回的文件列表格式错误".into(), detail: e.to_string(), code: 4 })?;
        let mut out: Vec<RemoteFile> = Vec::new();
        let mut seen = std::collections::HashSet::new();
        for node in doc.descendants().filter(|n| n.is_element() && n.tag_name().name() == "response") {
            let href = node
                .children()
                .find(|n| n.is_element() && n.tag_name().name() == "href")
                .and_then(|n| n.text())
                .unwrap_or("")
                .trim()
                .to_string();
            if href.is_empty() {
                continue;
            }
            let mut is_collection = false;
            let mut size: Option<u64> = None;
            let mut mtime: Option<u64> = None;
            let mut ok_prop = false;
            for ps in node.descendants().filter(|n| n.is_element() && n.tag_name().name() == "propstat") {
                let status_ok = ps
                    .children()
                    .find(|n| n.is_element() && n.tag_name().name() == "status")
                    .and_then(|n| n.text())
                    .map(|s| s.contains(" 200 "))
                    .unwrap_or(true);
                if !status_ok {
                    continue;
                }
                if let Some(prop) = ps.children().find(|n| n.is_element() && n.tag_name().name() == "prop") {
                    ok_prop = true;
                    if prop.descendants().any(|n| n.is_element() && n.tag_name().name() == "collection") {
                        is_collection = true;
                    }
                    if let Some(t) = prop
                        .children()
                        .find(|n| n.is_element() && n.tag_name().name() == "getcontentlength")
                        .and_then(|n| n.text())
                    {
                        size = t.trim().parse::<u64>().ok();
                    }
                    if let Some(t) = prop
                        .children()
                        .find(|n| n.is_element() && n.tag_name().name() == "getlastmodified")
                        .and_then(|n| n.text())
                    {
                        mtime = util::parse_http_date(t);
                    }
                }
            }
            let _ = ok_prop;
            if is_collection || href.ends_with('/') {
                continue;
            }
            let href_clean = href.split('#').next().unwrap_or(&href).split('?').next().unwrap_or(&href).to_string();
            let decoded_full = util::percent_decode(&href_clean);
            let name = decoded_full.rsplit('/').next().unwrap_or("").to_string();
            if decoded_full.contains("..") || decoded_full.contains('\\') || decoded_full.contains(':') || !valid_name(&name) {
                continue;
            }
            if self.is_excluded(&name) {
                continue;
            }
            if !seen.insert(name.clone()) {
                continue;
            }
            out.push(RemoteFile { name, href: href_clean, size, mtime });
            if out.len() >= 2000 {
                break;
            }
        }
        Ok(out)
    }

    fn fetch_html(&self, base: &str) -> Result<Vec<RemoteFile>> {
        let req = self.agent.get(base).set("Cache-Control", "no-cache");
        let resp = self.auth(req).call().map_err(|e| Self::map_status(e, "获取目录页失败"))?;
        let bytes = Self::read_limited(resp, 5 * 1024 * 1024)?;
        let html = String::from_utf8_lossy(&bytes).into_owned();
        let re = Regex::new(r#"(?is)<a\s+[^>]*href\s*=\s*(?:"([^"]*)"|'([^']*)'|([^\s>]+))[^>]*>(.*?)</a>"#).unwrap();
        let date_re = Regex::new(r"(\d{4})/(\d{1,2})/(\d{1,2})\s+(\d{1,2}):(\d{2})(?:\s+(\d+))?").unwrap();
        let mut out: Vec<RemoteFile> = Vec::new();
        let mut seen = std::collections::HashSet::new();
        for cap in re.captures_iter(&html) {
            let raw_href = cap.get(1).or_else(|| cap.get(2)).or_else(|| cap.get(3)).map(|m| m.as_str()).unwrap_or("");
            let href = util::html_unescape(raw_href);
            let href_clean = href.split('#').next().unwrap_or(&href).split('?').next().unwrap_or(&href).to_string();
            if href_clean.is_empty() || href_clean.ends_with('/') || href_clean.ends_with("..") {
                continue;
            }
            let decoded_full = util::percent_decode(&href_clean);
            let name = decoded_full.rsplit('/').next().unwrap_or("").to_string();
            if decoded_full.contains("..") || decoded_full.contains('\\') || decoded_full.contains(':') || !valid_name(&name) || self.is_excluded(&name) {
                continue;
            }
            if !seen.insert(name.clone()) {
                continue;
            }
            let mstart = cap.get(0).map(|m| m.start()).unwrap_or(0);
            let mut ctx_start = mstart.saturating_sub(200);
            while ctx_start > 0 && !html.is_char_boundary(ctx_start) {
                ctx_start -= 1;
            }
            let ctx = &html[ctx_start..mstart];
            let ctx_tail = ctx.rsplit('>').next().unwrap_or(ctx);
            let mut size = None;
            let mut mtime = None;
            if let Some(dc) = date_re.captures(ctx_tail) {
                let y: i64 = dc[1].parse().unwrap_or(1970);
                let mo: u32 = dc[2].parse().unwrap_or(1);
                let d: u32 = dc[3].parse().unwrap_or(1);
                let h: u32 = dc[4].parse().unwrap_or(0);
                let mi: u32 = dc[5].parse().unwrap_or(0);
                mtime = Some(util::civil_to_unix(y, mo, d, h, mi, 0));
                size = dc.get(6).and_then(|m| m.as_str().parse::<u64>().ok());
            }
            out.push(RemoteFile { name, href: href_clean, size, mtime });
            if out.len() >= 2000 {
                break;
            }
        }
        if out.is_empty() {
            return Err(CoreError { msg: "更新目录未返回文件列表，请确认地址正确且服务器已开启目录浏览".into(), detail: "目录页未找到文件链接".into(), code: 4 });
        }
        // HTML 列表文本仅作回退：优先用 HEAD 补全/覆盖大小与修改时间
        for f in out.iter_mut() {
            let url = self.abs_url(&f.href);
            if let Some((sz, mt)) = self.probe_head(&url) {
                if let Some(sz) = sz {
                    f.size = Some(sz);
                }
                if let Some(mt) = mt {
                    f.mtime = Some(mt);
                }
            }
        }
        Ok(out)
    }

    fn is_excluded(&self, name: &str) -> bool {
        self.cfg.exclude.iter().any(|p| util::glob_match(p, name))
    }

    fn abs_url(&self, href: &str) -> String {
        if self.cfg.is_s3() && !href.starts_with("http://") && !href.starts_with("https://") {
            let (authority, uri) = self.s3_target(Some(href));
            return self.s3_url(&authority, &uri, &[]);
        }
        if href.starts_with("http://") || href.starts_with("https://") {
            href.to_string()
        } else if href.starts_with('/') {
            format!("{}{}", self.origin, href)
        } else {
            format!("{}{}", self.base, href)
        }
    }

    fn probe_head(&self, url: &str) -> Option<(Option<u64>, Option<u64>)> {
        let req = self.agent.head(url).set("Cache-Control", "no-cache");
        if let Ok(resp) = self.auth(req).call() {
            let size = resp.header("Content-Length").and_then(|v| v.trim().parse::<u64>().ok());
            let mtime = resp.header("Last-Modified").and_then(util::parse_http_date);
            if size.is_some() || mtime.is_some() {
                return Some((size, mtime));
            }
        }
        let req = self.agent.get(url).set("Cache-Control", "no-cache").set("Range", "bytes=0-0");
        if let Ok(resp) = self.auth(req).call() {
            let size = resp.header("Content-Range").and_then(|cr| cr.rsplit('/').next()).and_then(|v| v.trim().parse::<u64>().ok());
            let mtime = resp.header("Last-Modified").and_then(util::parse_http_date);
            if size.is_some() || mtime.is_some() {
                return Some((size, mtime));
            }
        }
        None
    }

    pub fn fill_metadata(&self, files: &mut [RemoteFile]) -> Result<()> {
        for f in files.iter_mut() {
            if f.size.is_some() && f.mtime.is_some() {
                continue;
            }
            let url = self.abs_url(&f.href);
            let req = self.agent.head(&url).set("Cache-Control", "no-cache");
            let mut done = false;
            if let Ok(resp) = self.auth(req).call() {
                if f.size.is_none() {
                    f.size = resp.header("Content-Length").and_then(|v| v.trim().parse::<u64>().ok());
                }
                if f.mtime.is_none() {
                    f.mtime = resp.header("Last-Modified").and_then(util::parse_http_date);
                }
                done = true;
            }
            if !done || (f.size.is_none() && f.mtime.is_none()) {
                let req = self.agent.get(&url).set("Cache-Control", "no-cache").set("Range", "bytes=0-0");
                if let Ok(resp) = self.auth(req).call() {
                    if f.size.is_none() {
                        if let Some(cr) = resp.header("Content-Range") {
                            if let Some(total) = cr.rsplit('/').next().and_then(|v| v.trim().parse::<u64>().ok()) {
                                f.size = Some(total);
                            }
                        }
                    }
                    if f.mtime.is_none() {
                        f.mtime = resp.header("Last-Modified").and_then(util::parse_http_date);
                    }
                }
            }
        }
        Ok(())
    }

    pub fn download_to(
        &self,
        f: &RemoteFile,
        part: &Path,
        offset: u64,
        ctl: &Control,
        throttle: &Arc<Throttle>,
        on_progress: &mut dyn FnMut(u64),
    ) -> Result<u64> {
        if self.cfg.is_s3() {
            return self.s3_download_to(f, part, offset, ctl, throttle, on_progress);
        }
        let url = self.abs_url(&f.href);
        let mut req = self
            .agent
            .get(&url)
            .set("Cache-Control", "no-cache")
            .set("Accept-Encoding", "identity");
        if offset > 0 {
            req = req.set("Range", &format!("bytes={}-", offset));
        }
        let resp = match self.auth(req).call() {
            Ok(r) => r,
            Err(ureq::Error::Status(416, _)) => {
                // 服务器声明范围不满足：交由调用方按已完成处理或重下
                return Ok(u64::MAX);
            }
            Err(e) => return Err(Self::map_status(e, "下载失败")),
        };
        let ct = resp.header("Content-Type").unwrap_or("").to_ascii_lowercase();
        let clen = resp.header("Content-Length").and_then(|v| v.parse::<u64>().ok());
        if ct.contains("text/html") {
            if let Some(expected) = f.size {
                if clen.map(|c| c != expected).unwrap_or(true) {
                    return Err(CoreError::new("服务器返回了 HTML 页面而不是文件", format!("{url} Content-Type=text/html")));
                }
            } else {
                return Err(CoreError::new("服务器返回了 HTML 页面而不是文件", format!("{url} Content-Type=text/html")));
            }
        }
        self.write_body(resp, part, offset, ctl, throttle, on_progress)
    }
}

/// S3 ListObjectsV2 单页解析结果。
#[derive(Debug)]
struct S3ListPage {
    files: Vec<RemoteFile>,
    truncated: bool,
    next_token: Option<String>,
}

const S3_EMPTY_SHA256: &str = "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855";

fn hmac_sha256(key: &[u8], data: &[u8]) -> [u8; 32] {
    use sha2::{Digest, Sha256};
    let mut block = [0u8; 64];
    if key.len() > 64 {
        let h = Sha256::digest(key);
        block[..32].copy_from_slice(&h);
    } else {
        block[..key.len()].copy_from_slice(key);
    }
    let mut ipad = [0x36u8; 64];
    let mut opad = [0x5cu8; 64];
    for i in 0..64 {
        ipad[i] ^= block[i];
        opad[i] ^= block[i];
    }
    let mut inner = Sha256::new();
    inner.update(ipad);
    inner.update(data);
    let inner_hash = inner.finalize();
    let mut outer = Sha256::new();
    outer.update(opad);
    outer.update(inner_hash);
    let out = outer.finalize();
    let mut arr = [0u8; 32];
    arr.copy_from_slice(&out);
    arr
}

/// AWS SigV4 URI 编码（RFC3986：仅保留 A-Z a-z 0-9 - _ . ~；空格为 %20）。
fn aws_encode(s: &str, encode_slash: bool) -> String {
    let mut out = String::with_capacity(s.len());
    for &b in s.as_bytes() {
        let unreserved = b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~');
        if unreserved || (!encode_slash && b == b'/') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

fn canonical_query(pairs: &[(String, String)]) -> String {
    let mut enc: Vec<(String, String)> = pairs
        .iter()
        .map(|(k, v)| (aws_encode(k, true), aws_encode(v, true)))
        .collect();
    enc.sort();
    enc.iter().map(|(k, v)| format!("{k}={v}")).collect::<Vec<_>>().join("&")
}

/// 生成 S3 SigV4 Authorization 头（GET/HEAD，空请求体 SHA256，按需附加 range 等签名头）。
#[allow(clippy::too_many_arguments)]
fn s3_authorization(
    method: &str,
    host_authority: &str,
    canonical_uri: &str,
    query: &[(String, String)],
    extra_headers: &[(&str, String)],
    access_key: &str,
    secret_key: &str,
    region: &str,
    amz_date: &str,
) -> String {
    use sha2::{Digest, Sha256};
    let date = &amz_date[..amz_date.len().min(8)];
    let mut headers: Vec<(String, String)> = vec![
        ("host".into(), host_authority.to_string()),
        ("x-amz-content-sha256".into(), S3_EMPTY_SHA256.to_string()),
        ("x-amz-date".into(), amz_date.to_string()),
    ];
    for (k, v) in extra_headers {
        headers.push((k.to_ascii_lowercase(), v.trim().to_string()));
    }
    headers.sort_by(|a, b| a.0.cmp(&b.0));
    let canonical_headers: String = headers.iter().map(|(k, v)| format!("{k}:{v}\n")).collect();
    let signed_headers = headers.iter().map(|(k, _)| k.as_str()).collect::<Vec<_>>().join(";");
    let canonical_request = format!(
        "{method}\n{canonical_uri}\n{}\n{canonical_headers}\n{signed_headers}\n{S3_EMPTY_SHA256}",
        canonical_query(query)
    );
    let scope = format!("{date}/{region}/s3/aws4_request");
    let string_to_sign = format!(
        "AWS4-HMAC-SHA256\n{amz_date}\n{scope}\n{}",
        hex::encode(Sha256::digest(canonical_request.as_bytes()))
    );
    let k_date = hmac_sha256(format!("AWS4{secret_key}").as_bytes(), date.as_bytes());
    let k_region = hmac_sha256(&k_date, region.as_bytes());
    let k_service = hmac_sha256(&k_region, b"s3");
    let k_signing = hmac_sha256(&k_service, b"aws4_request");
    let signature = hex::encode(hmac_sha256(&k_signing, string_to_sign.as_bytes()));
    format!("AWS4-HMAC-SHA256 Credential={access_key}/{scope}, SignedHeaders={signed_headers}, Signature={signature}")
}

fn valid_name(name: &str) -> bool {
    if name.is_empty() || name == "." || name == ".." || name.len() > 200 {
        return false;
    }
    if name.contains('/') || name.contains('\\') || name.contains(':') || name.contains('\0') || name.contains('\n') || name.contains('\r') {
        return false;
    }
    true
}

/// Download a small sidecar file into memory (for .sha256 verification). Returns Ok(None) on 404.
pub fn http_get_text(client: &Http, url: &str, max: usize) -> Result<Option<String>> {
    let req = client.agent.get(url).set("Cache-Control", "no-cache");
    match client.auth(req).call() {
        Ok(resp) => {
            let bytes = Http::read_limited(resp, max)?;
            Ok(Some(String::from_utf8_lossy(&bytes).into_owned()))
        }
        Err(ureq::Error::Status(404, _)) => Ok(None),
        Err(e) => Err(Http::map_status_pub(e, "获取校验文件失败")),
    }
}

impl Http {
    pub fn map_status_pub(e: ureq::Error, what: &str) -> CoreError {
        Self::map_status(e, what)
    }
    #[cfg(test)]
    pub fn abs(&self, href: &str) -> String {
        self.abs_url(href)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn dummy_http() -> Http {
        let mut cfg = Config::default();
        cfg.proto = "http".into();
        cfg.host = "127.0.0.1".into();
        cfg.port = 1;
        Http::new(&cfg).unwrap()
    }
    #[test]
    fn parse_propfind_items() {
        let xml = r#"<?xml version="1.0"?><D:multistatus xmlns:D="DAV:">
        <D:response><D:href>/updata/</D:href><D:propstat><D:prop><D:resourcetype><D:collection/></D:resourcetype></D:prop><D:status>HTTP/1.1 200 OK</D:status></D:propstat></D:response>
        <D:response><D:href>/updata/</D:href><D:propstat><D:prop><D:resourcetype><D:collection/></D:resourcetype></D:prop><D:status>HTTP/1.1 200 OK</D:status></D:propstat></D:response>
        <D:response><D:href>/updata/sub/</D:href><D:propstat><D:prop><D:resourcetype><D:collection/></D:resourcetype></D:prop><D:status>HTTP/1.1 200 OK</D:status></D:propstat></D:response>
        <D:response><D:href>/updata/PL01.msi</D:href><D:propstat><D:prop><D:resourcetype/><D:getcontentlength>31539200</D:getcontentlength><D:getlastmodified>Thu, 02 May 2023 07:54:00 GMT</D:getlastmodified><D:displayname>PL01.msi</D:displayname></D:prop><D:status>HTTP/1.1 200 OK</D:status></D:propstat></D:response>
        <D:response><D:href>/updata/%E4%B8%AD%E6%96%87%20a.dat</D:href><D:propstat><D:prop><D:resourcetype/><D:getcontentlength>12</D:getcontentlength><D:getlastmodified>Thu, 02 May 2023 07:54:00 GMT</D:getlastmodified></D:prop><D:status>HTTP/1.1 200 OK</D:status></D:propstat></D:response>
        <D:response><D:href>/updata/x.sha256</D:href><D:propstat><D:prop><D:resourcetype/><D:getcontentlength>64</D:getcontentlength></D:prop><D:status>HTTP/1.1 200 OK</D:status></D:propstat></D:response>
        <D:response><D:href>/updata/..%2Fevil.exe</D:href><D:propstat><D:prop><D:resourcetype/><D:getcontentlength>1</D:getcontentlength></D:prop><D:status>HTTP/1.1 200 OK</D:status></D:propstat></D:response>
        </D:multistatus>"#;
        let h = dummy_http();
        let files = h.parse_propfind(xml).unwrap();
        assert_eq!(files.len(), 2);
        assert_eq!(files[0].name, "PL01.msi");
        assert_eq!(files[0].size, Some(31539200));
        assert_eq!(files[0].mtime, Some(util::civil_to_unix(2023, 5, 2, 7, 54, 0)));
        assert_eq!(files[1].name, "中文 a.dat");
        assert!(files.iter().all(|f| !f.name.ends_with(".sha256") && !f.name.contains("..")));
    }
    #[test]
    fn webdav_base_url_uses_path() {
        let mut cfg = Config::default();
        cfg.proto = "http".into();
        cfg.host = "10.0.3.170".into();
        cfg.port = 8090;
        cfg.path = "/updata".into();
        let h = Http::new(&cfg).unwrap();
        assert_eq!(h.base, "http://10.0.3.170:8090/updata/");
        assert_eq!(h.abs("/updata/PL01.msi"), "http://10.0.3.170:8090/updata/PL01.msi");
        assert_eq!(h.abs("PL01.msi"), "http://10.0.3.170:8090/updata/PL01.msi");
        cfg.path = "updata/".into();
        let h = Http::new(&cfg).unwrap();
        assert_eq!(h.base, "http://10.0.3.170:8090/updata/");
        cfg.path = "/".into();
        let h = Http::new(&cfg).unwrap();
        assert_eq!(h.base, "http://10.0.3.170:8090/");
        cfg.path = "".into();
        let h = Http::new(&cfg).unwrap();
        assert_eq!(h.base, "http://10.0.3.170:8090/");
        cfg.path = "up/data/".into();
        let h = Http::new(&cfg).unwrap();
        assert_eq!(h.base, "http://10.0.3.170:8090/up/data/");
    }

    #[test]
    fn malformed_xml_is_bad_listing() {
        let h = dummy_http();
        let e = h.parse_propfind("<not-xml").unwrap_err();
        assert_eq!(e.code, 4);
    }
    #[test]
    fn html_fallback_parse_metadata_via_head_not_tested_here() {
        // regex/anchor extraction is covered through fetch_html against test servers in integration runs.
        let re = Regex::new(r#"(?is)<a\s+[^>]*href\s*=\s*(?:"([^"]*)"|'([^']*)'|([^\s>]+))[^>]*>(.*?)</a>"#).unwrap();
        let html = r#"<pre><A HREF="/">[parent]</A><br><A HREF="/updata/PL01.msi">PL01.msi</A></pre>"#;
        let hits: Vec<_> = re.captures_iter(html).collect();
        assert_eq!(hits.len(), 2);
    }

    fn dummy_minio(proto: &str, port: u32, path_style: bool) -> Http {
        let mut cfg = Config::default();
        cfg.server_type = "s3".into();
        cfg.host = "10.0.3.190".into();
        cfg.port = port;
        cfg.proto = proto.into();
        cfg.bucket = "w11updates".into();
        cfg.region = "".into();
        cfg.prefix = "packages/".into();
        cfg.access_key = "minioadmin".into();
        cfg.secret_key = "minioadmin".into();
        cfg.path_style = path_style;
        Http::new(&cfg).unwrap()
    }

    #[test]
    fn sigv4_matches_aws_test_vector() {
        // AWS SigV4 官方 GET Object 示例（固定日期与凭证），校验签名算法与编码无误。
        let auth = s3_authorization(
            "GET",
            "examplebucket.s3.amazonaws.com",
            "/test.txt",
            &[],
            &[("range", "bytes=0-9".to_string())],
            "AKIAIOSFODNN7EXAMPLE",
            "wJalrXUtnFEMI/K7MDENG/bPxRfiCYEXAMPLEKEY",
            "us-east-1",
            "20130524T000000Z",
        );
        assert!(auth.contains("Credential=AKIAIOSFODNN7EXAMPLE/20130524/us-east-1/s3/aws4_request"), "{auth}");
        assert!(auth.contains("SignedHeaders=host;range;x-amz-content-sha256;x-amz-date"), "{auth}");
        assert!(auth.ends_with("Signature=f0e8bdb87c964420e857bd35b5d6ed310bd44f0170aba48dd91039c6036bdb41"), "{auth}");
    }

    #[test]
    fn s3_target_path_and_virtual_style() {
        let h = dummy_minio("http", 9000, true);
        let (auth, uri) = h.s3_target(None);
        assert_eq!(auth, "10.0.3.190:9000");
        assert_eq!(uri, "/w11updates");
        let (_, uri) = h.s3_target(Some("packages/PL01 msi 中文.dat"));
        assert_eq!(uri, "/w11updates/packages/PL01%20msi%20%E4%B8%AD%E6%96%87.dat");
        let url = h.s3_url(&auth, &uri, &[("list-type".into(), "2".into()), ("prefix".into(), "packages/".into())]);
        assert!(url.starts_with("http://10.0.3.190:9000/w11updates/packages/"), "{url}");
        assert!(url.contains("list-type=2&prefix=packages%2F"), "{url}");
        assert_eq!(h.s3_prefix(), "packages/");

        let h = dummy_minio("http", 9000, false);
        let (auth, uri) = h.s3_target(Some("packages/PL01.msi"));
        assert_eq!(auth, "w11updates.10.0.3.190:9000");
        assert_eq!(uri, "/packages/PL01.msi");
        let (_, root) = h.s3_target(None);
        assert_eq!(root, "/");

        // 默认端口不出现在 Host 中（与 ureq 一致）
        let h = dummy_minio("https", 443, true);
        assert_eq!(h.s3_authority(), "10.0.3.190");
        let h = dummy_minio("http", 80, true);
        assert_eq!(h.s3_authority(), "10.0.3.190");

        let mut cfg = Config::default();
        cfg.server_type = "s3".into();
        cfg.host = "minio.local".into();
        cfg.port = 9000;
        cfg.proto = "http".into();
        cfg.prefix = "/".into();
        let h = Http::new(&cfg).unwrap();
        assert_eq!(h.s3_prefix(), "");
        cfg.prefix = "pkgs".into();
        let h = Http::new(&cfg).unwrap();
        assert_eq!(h.s3_prefix(), "pkgs/");
        assert_eq!(h.s3_region(), "us-east-1");
    }

    #[test]
    fn parse_s3_listing_items() {
        let xml = r#"<?xml version="1.0" encoding="UTF-8"?>
<ListBucketResult xmlns="http://s3.amazonaws.com/doc/2006-03-01/">
  <Name>w11updates</Name>
  <Prefix>packages/</Prefix>
  <KeyCount>4</KeyCount>
  <MaxKeys>1000</MaxKeys>
  <Delimiter>/</Delimiter>
  <IsTruncated>true</IsTruncated>
  <NextContinuationToken>tok-2</NextContinuationToken>
  <Contents>
    <Key>packages/PL01.msi</Key>
    <LastModified>2023-05-02T07:54:00.000Z</LastModified>
    <ETag>"abc"</ETag>
    <Size>31539200</Size>
    <StorageClass>STANDARD</StorageClass>
  </Contents>
  <Contents>
    <Key>packages/中文 a.dat</Key>
    <LastModified>2023-05-02T07:54:00Z</LastModified>
    <Size>12</Size>
  </Contents>
  <Contents>
    <Key>packages/sub/</Key>
    <LastModified>2023-05-02T07:54:00Z</LastModified>
    <Size>0</Size>
  </Contents>
  <Contents>
    <Key>packages/x.sha256</Key>
    <LastModified>2023-05-02T07:54:00Z</LastModified>
    <Size>64</Size>
  </Contents>
  <CommonPrefixes><Prefix>packages/sub/</Prefix></CommonPrefixes>
</ListBucketResult>"#;
        let h = dummy_minio("http", 9000, true);
        let page = h.parse_s3_listing(xml, "packages/").unwrap();
        assert_eq!(page.files.len(), 2);
        assert_eq!(page.files[0].name, "PL01.msi");
        assert_eq!(page.files[0].href, "packages/PL01.msi");
        assert_eq!(page.files[0].size, Some(31539200));
        assert_eq!(page.files[0].mtime, Some(util::civil_to_unix(2023, 5, 2, 7, 54, 0)));
        assert_eq!(page.files[1].name, "中文 a.dat");
        assert_eq!(page.files[1].href, "packages/中文 a.dat");
        assert!(page.truncated);
        assert_eq!(page.next_token.as_deref(), Some("tok-2"));
        assert!(page.files.iter().all(|f| !f.name.ends_with(".sha256") && !f.name.contains('/')));
    }

    #[test]
    #[ignore]
    fn s3_live_minio_smoke() {
        let host = std::env::var("W11_S3_HOST").expect("W11_S3_HOST");
        let port: u32 = std::env::var("W11_S3_PORT").unwrap_or_else(|_| "9000".into()).parse().unwrap();
        let proto = std::env::var("W11_S3_PROTO").unwrap_or_else(|_| "http".into());
        let bucket = std::env::var("W11_S3_BUCKET").expect("W11_S3_BUCKET");
        let prefix = std::env::var("W11_S3_PREFIX").unwrap_or_default();
        let ak = std::env::var("W11_S3_ACCESS_KEY").expect("W11_S3_ACCESS_KEY");
        let sk = std::env::var("W11_S3_SECRET_KEY").expect("W11_S3_SECRET_KEY");
        let mut cfg = Config::default();
        cfg.server_type = "s3".into();
        cfg.host = host;
        cfg.port = port;
        cfg.proto = proto;
        cfg.bucket = bucket;
        cfg.prefix = prefix;
        cfg.region = std::env::var("W11_S3_REGION").unwrap_or_default();
        cfg.access_key = ak;
        cfg.secret_key = sk;
        cfg.path_style = true;
        let h = Http::new(&cfg).unwrap();
        let files = h.fetch_listing().expect("fetch_listing");
        assert!(!files.is_empty());
        assert!(files.iter().any(|f| f.name == "test.exe"), "test.exe should be listed");
        let f = files.iter().find(|f| f.name == "test.exe").unwrap();
        let dir = std::env::temp_dir().join(format!("w11_s3_live_{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let part = dir.join("test.exe.part");
        let ctl = Control::new();
        let throttle = Arc::new(Throttle::new(0));
        let mut last = 0u64;
        let got = h.download_to(f, &part, 0, &ctl, &throttle, &mut |n| last = n).expect("download");
        assert_eq!(Some(got), f.size);
        assert_eq!(last, got);
        // 断点续传：保留前 1024 字节后从偏移处续传，最终文件大小与整包一致
        let full = std::fs::read(&part).unwrap();
        std::fs::write(&part, &full[..1024]).unwrap();
        let got2 = h.download_to(f, &part, 1024, &ctl, &throttle, &mut |_| {}).expect("resume");
        assert_eq!(Some(got2), f.size);
        assert_eq!(std::fs::read(&part).unwrap(), full);
        // 显式验证 Range 请求返回 206 且只返回剩余字节
        let rreq = h.s3_get(Some(&f.href), &[], &[("range", "bytes=1024-".to_string())]).unwrap();
        let rresp = rreq.call().expect("range GET");
        assert_eq!(rresp.status(), 206, "S3 Range must return 206");
        let rbytes = Http::read_limited(rresp, 10 * 1024 * 1024).unwrap();
        assert_eq!(rbytes.len() as u64, full.len() as u64 - 1024);
        assert_eq!(&rbytes[..], &full[1024..]);
        // 不存在的 sidecar 返回 None
        let missing = h.get_text_for(&format!("{}.definitely_missing.sha256", f.href), 65536).unwrap();
        assert!(missing.is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn s3_sidecar_url_uses_bucket_key() {
        let h = dummy_minio("http", 9000, true);
        assert_eq!(h.abs("packages/PL01.msi"), "http://10.0.3.190:9000/w11updates/packages/PL01.msi");
        // 未实现/非法 XML 返回 BadListing
        let mut cfg = Config::default();
        cfg.server_type = "s3".into();
        cfg.host = "127.0.0.1".into();
        cfg.port = 1;
        cfg.proto = "http".into();
        let h = Http::new(&cfg).unwrap();
        assert_eq!(h.parse_s3_listing("<not-xml", "").unwrap_err().code, 4);
    }
}
