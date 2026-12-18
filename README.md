# W11Upgrade

Windows 桌面自动升级程序：从 **WebDAV / HTTP 静态目录 / S3（MinIO）** 拉取更新包，按服务器时间戳与本地下载日志增量比对，支持断点续传、完整性校验与失败重试，更新完成后自动启动目标程序。

- **单文件**：`W11Upgrade.exe` 内嵌图标、中文字体、软件 OpenGL 与全部配置，无安装包、无外部资源文件
- **零运行库依赖**：仅依赖 Windows 自带系统 DLL，无需 VC++ 运行库 / WebView2
- **Windows 7 兼容**：在无显卡驱动的 Windows 7 SP1 上也可正常渲染中文界面（内嵌软件 OpenGL 与 Noto Sans SC 字体）
- **Windows 11 风格界面**：egui 自绘无边框窗口，浅色 / 深色 / 跟随系统三主题

## 界面预览

| 检查更新（浅色） | 检查失败（深色） |
| --- | --- |
| ![检查更新-浅色](docs/screenshots/check-light.png) | ![检查失败-深色](docs/screenshots/check-dark.png) |

| 更新列表（浅色） | 更新列表（深色） |
| --- | --- |
| ![更新列表-浅色](docs/screenshots/main-light.png) | ![更新列表-深色](docs/screenshots/main-dark.png) |

## 功能特性

### 更新源

| 类型 | 说明 |
| --- | --- |
| **WebDAV** | `PROPFIND Depth:1` 解析清单；支持 HTTP/HTTPS、Basic 认证、自签名 CA 证书、`listingMode` 三态（`auto` / `propfind` / `html`） |
| **静态 HTTP 目录** | 无法使用 PROPFIND 时回退解析 HTML 目录索引，并以 `HEAD`（`Range 0-0` 兜底）获取文件大小与修改时间 |
| **S3 / MinIO** | 手写 AWS SigV4 签名，`ListObjectsV2` 分页（仅列当前前缀直属文件）；支持 Path-style / Virtual-hosted 寻址、自定义 CA 证书 |

### 增量与下载

- **增量比较**：以 `download.log` 记录的 UTC 下载时刻与服务器修改时间比对（2 秒容差）；无日志或 `mtime` 缺失时回退为全量 / 大小比较；`/force` 强制重新下载
- **并发与限速**：同时下载文件数 1–4（默认 1），全局限速 0 / 2 / 5 / 10 MB/s
- **断点续传**：`Range` 续传（206），服务端不支持时回退 200 整包下载，处理 416 边界
- **完整性与容错**：按需读取 `.sha256` 侧车文件校验 SHA-256；失败自动重试（默认 3 次）；`exclude` 通配排除
- **原子落盘**：先写 `.part` 再重命名；自身 exe 替换采用两步 rename + 延迟删除
- **暂停 / 继续 / 取消**：取消时清理临时文件；目标程序被占用时提示并可自动关闭

### 配置

- **配置内嵌于 exe**：保存设置时把 JSON 配置写入 exe 尾部，通过自替换一次完成持久化；重启后直接读取
- **分类型独立配置**：WebDAV 与 S3 各自保存一套连接参数，切换服务器类型互不覆盖
- **旧配置迁移**：旧版 `%ProgramData%\W11Upgrade\config.json` 仅作迁移来源，首次保存后改名为 `.bak` 留档

### 运行情形

可在设置窗组合以下选项：

- 无更新时直接运行目标程序（不弹出主窗口）
- 有更新时手动确认更新 / 自动执行更新
- 更新完成后自动运行目标程序
- 自动更新完成后关闭更新窗口（配合上一项实现无人值守）

## 快速开始

### 环境要求

- Windows x64
- [Rust 1.75.0](https://rustup.rs/)（`rust-toolchain.toml` 已固定为 `1.75.0-x86_64-pc-windows-gnu`）
- MinGW-w64 工具链（`x86_64-pc-windows-gnu` 目标需要；`windres` 用于把图标与版本资源嵌入 exe）

### 构建

```bash
cargo build --release --target x86_64-pc-windows-gnu
```

产物：`target/x86_64-pc-windows-gnu/release/W11Upgrade.exe`

### 运行测试

```bash
cargo test --target x86_64-pc-windows-gnu
```

默认运行 33 个单元测试，另有 2 个标记为 `#[ignore]` 的实网测试（需真实 MinIO 环境，通过环境变量 `W11_S3_HOST`、`W11_S3_PORT`、`W11_S3_PROTO`、`W11_S3_BUCKET`、`W11_S3_PREFIX`、`W11_S3_REGION`、`W11_S3_ACCESS_KEY`、`W11_S3_SECRET_KEY` 提供参数）：

- `net::tests::s3_live_minio_smoke`：S3 列表 / 下载 / 断点续传实网冒烟
- `config::rewrite_tests::embed_s3_config_live`：把 S3 配置写入指定 exe（`W11_EMBED_EXE`）

## 使用

1. 将 `W11Upgrade.exe` 放到目标程序目录（**目录需可写**：配置保存在 exe 自身；Windows 7 下还会在同目录释放 `opengl32.dll`）。
2. 首次运行打开设置窗并填写更新服务器、下载目录、要运行的程序等，保存后配置即写入 exe：
   ```bash
   W11Upgrade.exe /config
   ```
3. 正常运行：
   ```bash
   W11Upgrade.exe
   ```
   程序依次执行「连接更新服务器 → 获取服务器文件清单 → 比对本地文件 → 生成更新文件列表」，随后进入主窗口确认 / 下载 / 启动目标程序。
4. 忽略下载日志、比较后重新下载全部文件：
   ```bash
   W11Upgrade.exe /force
   ```
5. 程序内检查窗 / 主窗标题栏齿轮按钮可随时进入设置，保存或取消后返回原界面。

### 命令行参数

| 参数 | 说明 |
| --- | --- |
| `/config`, `--config` | 直接打开设置窗口 |
| `/force`, `--force` | 忽略 `download.log`，比较后全部重新下载 |
| `/silent` | 预留，当前未启用 |

### 文件位置

| 内容 | 位置 |
| --- | --- |
| 程序配置 | 内嵌在 `W11Upgrade.exe` 尾部 |
| 旧版配置（迁移来源） | `%ProgramData%\W11Upgrade\config.json`（保存后改名 `.json.bak`） |
| 下载日志 | `<下载目录>\download.log`（UTC ISO8601，`\|` 分隔） |
| 运行日志（排错） | `%LOCALAPPDATA%\W11Upgrade\logs\upgrade-YYYY-MM-DD.log` |
| 界面主题镜像 | `%LOCALAPPDATA%\W11Upgrade\ui.json` |
| Windows 7 软件 OpenGL | 首次启动释放到 exe 同目录 `opengl32.dll` |

## 更新服务器配置

在设置窗「更新服务器」分组选择文件服务器类型后填写：

### WebDAV

| 字段 | 说明 | 默认值 |
| --- | --- | --- |
| 服务器地址 | 主机名或 IP（不含协议与路径） | `upd.contoso.local` |
| 路径 | 更新目录路径，与地址、端口组成完整访问地址 | `/updata` |
| 端口 | HTTPS 常用 8443 | `8443` |
| 连接协议 | `HTTPS` / `HTTP`（FTP 暂未支持） | `https` |
| 需要身份验证 | 开启后填写用户名 / 密码（Basic 认证） | 关 |
| 连接超时 | 10 / 15 / 30 / 60 / 120 秒 | 30 秒 |
| 自定义 CA 证书 | HTTPS 自签名证书 PEM 文件路径，公开证书留空 | 空 |

### S3 / MinIO

| 字段 | 说明 | 默认值 |
| --- | --- | --- |
| 服务端点 | MinIO / S3 地址（不含 `http://` 与路径） | `minio.contoso.local` |
| 端口 | MinIO API 默认 9000，HTTPS 常用 443 | `9000` |
| 连接协议 | MinIO 默认 HTTP | `http` |
| 存储桶 | 更新包所在 Bucket（需已创建） | `w11updates` |
| 路径前缀 | 桶内更新目录，留空表示桶根 | `packages/` |
| 区域（Region） | 可留空，默认 `us-east-1` | `us-east-1` |
| 访问密钥 ID / 私有密钥 | 需具备该桶只读权限的服务账号密钥 | 空 |
| 寻址方式 | `Path-style`（MinIO 默认）/ `Virtual-hosted` | Path-style |
| 自定义 CA 证书 | HTTPS 自签名证书 PEM 文件路径 | 空 |

### 其他主要设置

| 字段 | 说明 | 默认值 |
| --- | --- | --- |
| 下载目录 | 留空时使用 exe 所在目录 | 空 |
| 同时下载文件数 | 1–4 | 1 |
| 下载限速 | 不限速 / 2 / 5 / 10 MB/s | 不限速 |
| 下载后校验完整性 | 读取 `.sha256` 侧车文件校验，失败自动重下 | 开 |
| 失败重试次数 | 0 / 1 / 3 / 5 | 3 |
| 排除文件 | 通配符，如 `*.sha256` | `*.sha256` |
| 默认主题 | 浅色 / 深色 / 跟随系统 | 跟随系统 |
| 启动时检查更新 | 关闭后跳过检查直接运行目标程序 | 开 |
| ① 无更新时直接运行程序 | 无更新时不打开主窗口，直接运行目标程序 | 开 |
| ② 有更新时的更新方式 | 手动确认后更新 / 自动执行更新 | 手动确认 |
| ③ 更新完成后自动运行程序 | 全部就绪后直接拉起目标程序 | 开 |
| ③ 更新完成后关闭更新窗口 | 自动模式下完成后关闭窗口 | 开 |
| 运行的程序 | 支持相对 / 绝对路径及参数 | 空 |

## 更新流程

1. **连接更新服务器**：探测连通性并完成认证
2. **获取服务器文件清单**：WebDAV `PROPFIND` / HTML 目录回退 / S3 `ListObjectsV2`
3. **比对本地文件**：结合 `download.log` 与本地文件状态生成增量计划
4. **生成更新文件列表**：统计待更新数量与总大小
5. **下载**：并发下载、续传、限速、校验、重试；文件先写 `.part` 再原子重命名
6. **启动**：按设置运行目标程序，支持关闭占用进程提示与窗口自动关闭

### 配置内嵌格式

保存设置时会把配置 JSON 追加到当前 exe 末尾：

```
[exe 原始字节][配置 JSON][MAGIC "W11UPGRADECFG001" 16B][JSON 长度 u64 LE][SHA256 32B]
```

程序启动时校验魔数与 SHA-256，损坏或不存在时回退默认值 / 旧版外部配置。

> **安全提示**：配置（包括 WebDAV 密码与 S3 Secret Key）以明文 JSON 内嵌在 exe 尾部，任何能读取该 exe 的人都能提取。请将 exe 保存在受控目录并限制文件权限；每次保存都会改写 exe，已签名的 exe 需重新签名。

## Windows 7 兼容

- **软件 OpenGL 回退**：Windows 7 默认仅提供 GDI Generic OpenGL 1.1，而 `egui_glow` 需要 OpenGL 2.0+。程序内嵌 Mesa 11.2.2 llvmpipe（`opengl32sw.dll`，OpenGL 3.0 / GLSL 1.30），在 Win7（build < 9200）启动时释放到 exe 同目录 `opengl32.dll` 并以子进程重启，Windows 加载器优先从应用目录加载；Win8+ 仅在图形初始化失败时触发同一回退。详见 [assets/README-opengl32sw.md](assets/README-opengl32sw.md)。
- **内嵌中文字体**：内嵌 Noto Sans SC Regular/Bold（OFL 1.1），中文与全角标点始终使用内嵌字体，拉丁字符优先系统 Segoe UI / Consolas，缺失时由内嵌字体兜底；不依赖 Windows 7 是否安装微软雅黑。详见 [assets/README-fonts.md](assets/README-fonts.md)。
- **系统 API 兼容**：静态链接 Rust 1.75 标准库，exe 仅导入 Windows 7 自带系统 DLL；Win11 专属窗口属性仅在版本判定后动态调用，DPI / 动效 / 主题读取失败均有降级路径。

## 项目结构

```
.
├── assets/                  # 内嵌资源（图标、PNG 图标、字体、软件 OpenGL）
├── docs/                    # 文档与界面截图
│   ├── screenshots/
│   └── S3下载实现分析报告.html
├── src/
│   ├── main.rs              # 入口、Win7 软件 OpenGL 引导、窗口初始化
│   ├── app.rs               # 三窗口状态机与切换（检查 480×312 / 主窗 540×660 / 设置 560×720）
│   ├── config.rs            # 配置模型、校验、exe 尾部内嵌读写与旧配置迁移
│   ├── net.rs               # HTTP/HTTPS、WebDAV PROPFIND、HTML 回退、S3 SigV4
│   ├── sync.rs              # 更新计划、download.log、原子替换、启动目标程序
│   ├── worker.rs            # 后台检查与下载线程、并发与重试
│   ├── events.rs            # 线程间命令与事件
│   ├── state.rs             # 界面状态模型
│   ├── platform.rs          # Win32 平台封装（窗口、进程、主题、日志）
│   ├── util.rs              # 时间 / 格式化 / 通配符 / URL 工具
│   └── ui/                  # egui 自绘界面（检查窗、主窗、设置窗、控件、图标、字体、配色）
├── build.rs                 # 嵌入图标与版本资源（windres）
├── Cargo.toml
├── Cargo.lock
└── rust-toolchain.toml      # 固定 Rust 1.75.0 (x86_64-pc-windows-gnu)
```

## 已知限制

- FTP 暂未支持，选择后会给出明确提示。
- `/silent`、后台定时检查间隔（`interval`）、安装完成后提示重启（`promptReboot`）为预留配置项，当前版本未启用。
- Windows 7 需要 exe 所在目录可写，且软件渲染使用 CPU（llvmpipe），低配 CPU 帧率低于 GPU 渲染。
- 保存配置需要改写 exe 所在目录文件；目录只读或 exe 被占用时会提示保存失败。

## 第三方组件与许可

- [Noto Sans SC](https://github.com/notofonts/noto-cjk) — SIL Open Font License 1.1，见 [assets/fonts/OFL.txt](assets/fonts/OFL.txt)
- Mesa 11.2.2 llvmpipe（`opengl32sw.dll`，Qt 官方预编译包）— 见 [assets/README-opengl32sw.md](assets/README-opengl32sw.md)
- Rust 依赖（eframe/egui 0.27.2、ureq、rustls、winapi 等）— 见 `Cargo.toml` / `Cargo.lock`

本项目基于 [MIT License](LICENSE) 开源。
