# Step 01：项目骨架、单实例通信、数据模型与原子持久化

> **目标**：初始化 Cargo 工程、嵌入 Windows 图标资源、实现 `xyz.byqy.flashmusic` 单实例互斥与文件参数转发、定义全量 `serde` 数据模型，并实现 `%APPDATA%\xyz.byqy.flashmusic\state.json` 的原子写盘、备份与损坏文件保护。  
> **提交信息**：`feat: 初始化项目骨架、数据模型与原子持久化存储`

---

## 1. 创建 `Cargo.toml`（严禁擅自更改大版本）

在仓库根目录创建 `Cargo.toml`：

```toml
[package]
name = "flash-music"
version = "0.1.0"
description = "FlashMusic - 小巧精美的 Windows 本地音乐播放器"
authors = ["byqy"]
edition = "2021"
license = "MIT"
build = "build.rs"

[package.metadata.bundle]
identifier = "xyz.byqy.flashmusic"

[dependencies]
# 原生 GUI：禁用 wgpu，启用轻量 tiny-skia CPU 渲染器以消除显卡驱动百兆内存开销
iced = { version = "=0.13.1", default-features = false, features = [
    "tiny-skia",
    "svg",
    "canvas",
    "tokio",
    "advanced",
] }
tokio = { version = "1", features = ["sync", "time", "rt-multi-thread", "macros", "net"] }

# 原生音频播放与全格式（MP3/FLAC/WAV/M4A/OGG）解码
rodio = { version = "=0.20.1", default-features = false, features = ["symphonia-all"] }
# 扫描音频文件流属性中的时长（禁止用于读取 ID3 文本标签）
lofty = "0.25"

# 简繁汉字 + 多音字 + 全拼/首字母匹配
ib-pinyin = "0.3"
# 歌词文件编码回退（GBK）
encoding_rs = "0.8"

# 序列化与持久化
serde = { version = "1", features = ["derive"] }
serde_json = "1"

# 系统托盘、菜单与原生文件夹/对话框
tray-icon = "0.25"
png = "0.18"
rfd = "0.17"
raw-window-handle = "0.6"

# Win32 / COM / Direct2D / DirectWrite 系统级集成
windows = { version = "0.62", features = [
    "Win32_Foundation",
    "Win32_Globalization",
    "Win32_Graphics_Direct2D",
    "Win32_Graphics_Direct2D_Common",
    "Win32_Graphics_DirectWrite",
    "Win32_Graphics_Dwm",
    "Win32_Graphics_Gdi",
    "Win32_Security",
    "Win32_Storage_FileSystem",
    "Win32_System_Com",
    "Win32_System_LibraryLoader",
    "Win32_System_Pipes",
    "Win32_System_Registry",
    "Win32_System_Threading",
    "Win32_UI_Controls",
    "Win32_UI_Controls_Dialogs",
    "Win32_UI_HiDpi",
    "Win32_UI_Input_Ime",
    "Win32_UI_Shell",
    "Win32_UI_WindowsAndMessaging",
] }

[build-dependencies]
winres = "0.1"

[profile.release]
opt-level = 3
lto = "thin"
codegen-units = 1
strip = "symbols"
panic = "abort"
```

---

## 2. 创建 `build.rs`（嵌入多尺寸默认紫 `icon.ico`）

```rust
fn main() {
    // 监听预置的权威图标资产变化，确保 exe / 任务栏 / 快捷方式始终嵌入最新居中音符图标
    println!("cargo:rerun-if-changed=assets/icons/icon.ico");
    if std::env::var("CARGO_CFG_TARGET_OS").unwrap_or_default() == "windows" {
        let mut res = winres::WindowsResource::new();
        res.set_icon("assets/icons/icon.ico");
        res.set("ProductName", "FlashMusic");
        res.set("FileDescription", "FlashMusic - Windows 本地音乐播放器");
        res.set("InternalName", "xyz.byqy.flashmusic");
        res.compile().expect("编译 Windows 图标资源失败");
    }
}
```

---

## 3. 实现 `src/models.rs`（完整兼容 `state.json` 字段与默认值）

要求：
- 所有持久化结构体使用 `#[serde(rename_all = "camelCase")]`，保持与原版 JSON 字段名 100% 一致；
- 各可选演进字段必须加 `#[serde(default)]`（或自定义默认值函数），`version` 固定为 `1`；
- 包含 `PlayMode`、`Language`、`ThemeMode`、`CloseBehavior` 类型安全辅助转换。

```rust
use serde::{Deserialize, Serialize};

/// 应用唯一包标识符
pub const APP_IDENTIFIER: &str = "xyz.byqy.flashmusic";
/// 桌面歌词默认字号
pub const DEFAULT_DESKTOP_LYRICS_FONT_SIZE: u32 = 24;

/// 歌曲信息
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Track {
    /// 文件路径的 64 位 FNV-1a 十六进制哈希（16 位小写）
    pub id: String,
    /// 本地绝对路径
    pub path: String,
    /// 显示标题 = 文件名去掉最后一个扩展名
    pub title: String,
    /// 时长（秒，整数），未知为 0
    #[serde(default)]
    pub duration: u64,
    /// 加入列表的毫秒时间戳
    #[serde(default)]
    pub added_at: u64,
}

/// 用户歌单（只存歌曲 ID 引用）
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Playlist {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub track_ids: Vec<String>,
    #[serde(default)]
    pub created_at: u64,
}

/// 均衡器预设
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct EqPreset {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub name: String,
    /// 长度 10，单位 dB，范围 -12.0 ~ +12.0
    #[serde(default)]
    pub gains: Vec<f64>,
    #[serde(default)]
    pub builtin: bool,
}

/// 均衡器持久化设置
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct EqSettings {
    /// true = 启用 EQ，false = 真旁通（默认）
    #[serde(default)]
    pub enabled: bool,
    #[serde(default = "default_eq_gains")]
    pub gains: Vec<f64>,
    #[serde(default = "default_eq_active_preset")]
    pub active_preset_id: Option<String>,
    #[serde(default)]
    pub custom_presets: Vec<EqPreset>,
}

fn default_eq_gains() -> Vec<f64> {
    vec![0.0; 10]
}

fn default_eq_active_preset() -> Option<String> {
    Some("flat".to_string())
}

impl Default for EqSettings {
    fn default() -> Self {
        Self {
            enabled: false,
            gains: default_eq_gains(),
            active_preset_id: default_eq_active_preset(),
            custom_presets: Vec::new(),
        }
    }
}

/// 桌面歌词窗口物理像素坐标
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct LyricPosition {
    pub x: i32,
    pub y: i32,
}

/// 主窗口持久化尺寸
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct WindowState {
    pub width: u32,
    pub height: u32,
}

impl Default for WindowState {
    fn default() -> Self {
        Self {
            width: 900,
            height: 600,
        }
    }
}

fn default_language() -> String {
    "system".to_string()
}
fn default_theme() -> String {
    "system".to_string()
}
fn default_close_behavior() -> String {
    "tray".to_string()
}
fn default_accent_color() -> String {
    "default".to_string()
}
fn default_desktop_lyrics_font_size() -> u32 {
    DEFAULT_DESKTOP_LYRICS_FONT_SIZE
}

/// 应用完整持久化状态（保存在 %APPDATA%\xyz.byqy.flashmusic\state.json）
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PersistedState {
    pub version: u32,
    #[serde(default)]
    pub tracks: Vec<Track>,
    #[serde(default)]
    pub watched_folders: Vec<String>,
    #[serde(default)]
    pub current_path: Option<String>,
    #[serde(default)]
    pub position: f64,
    pub volume: f64,
    pub mode: String,
    #[serde(default = "default_language")]
    pub language: String,
    #[serde(default = "default_theme")]
    pub theme: String,
    #[serde(default = "default_close_behavior")]
    pub close_behavior: String,
    #[serde(default = "default_accent_color")]
    pub accent_color: String,
    #[serde(default)]
    pub playlists: Vec<Playlist>,
    #[serde(default)]
    pub favorite_track_ids: Vec<String>,
    #[serde(default)]
    pub active_playlist_id: Option<String>,
    #[serde(default)]
    pub playing_from_playlist_id: Option<String>,
    #[serde(default)]
    pub sidebar_collapsed: bool,
    #[serde(default)]
    pub eq: EqSettings,
    #[serde(default)]
    pub lyric_folders: Vec<String>,
    #[serde(default)]
    pub desktop_lyrics_enabled: bool,
    #[serde(default = "default_desktop_lyrics_font_size")]
    pub desktop_lyrics_font_size: u32,
    #[serde(default)]
    pub desktop_lyrics_position: Option<LyricPosition>,
    #[serde(default)]
    pub window: WindowState,
}

impl Default for PersistedState {
    fn default() -> Self {
        Self {
            version: 1,
            tracks: Vec::new(),
            watched_folders: Vec::new(),
            current_path: None,
            position: 0.0,
            volume: 0.7,
            mode: "sequential".to_string(),
            language: default_language(),
            theme: default_theme(),
            close_behavior: default_close_behavior(),
            accent_color: default_accent_color(),
            playlists: Vec::new(),
            favorite_track_ids: Vec::new(),
            active_playlist_id: None,
            playing_from_playlist_id: None,
            sidebar_collapsed: false,
            eq: EqSettings::default(),
            lyric_folders: Vec::new(),
            desktop_lyrics_enabled: false,
            desktop_lyrics_font_size: DEFAULT_DESKTOP_LYRICS_FONT_SIZE,
            desktop_lyrics_position: None,
            window: WindowState::default(),
        }
    }
}

/// 扫描结果统计
#[derive(Debug, Clone)]
pub struct ScanResult {
    pub tracks: Vec<Track>,
    pub scanned: u32,
}

/// 歌词文件条目
#[derive(Debug, Clone)]
pub struct LyricFile {
    pub name: String,
    pub path: String,
}

/// 音频扩展名默认关联查询状态
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DefaultAppStatus {
    pub ext: String,
    pub is_default: bool,
    pub handler_name: String,
}
```

---

## 4. 实现 `src/storage.rs`（`%APPDATA%\xyz.byqy.flashmusic\state.json` 原子读写）

严格遵守以下细节：
1. **数据路径解析 `state_file_path()`**：
   - 读取环境变量 `APPDATA`（Windows 标准 Roaming AppData）；若为空或不存在，返回 `Err("无法定位 APPDATA 应用数据目录")`，**绝对禁止回退到 `"."` 当前工作目录**。
   - 拼接 `PathBuf::from(appdata).join("xyz.byqy.flashmusic").join("state.json")`。
   - **禁止**从旧版 `com.flashmusic.app` 读取或复制任何文件。
2. **`load_state_from(path: &Path) -> PersistedState`**：
   - 文件不存在时直接返回 `PersistedState::default()`。
   - JSON 反序列化失败或 `version != 1` 时：将损坏文件改名为同目录 `state.json.corrupt-<当前毫秒时间戳>`（`eprintln!` 打印警告），然后返回 `PersistedState::default()`，防止下次保存把用户可手工抢救的旧文件覆盖掉。
3. **`save_state_to(path: &Path, state: &PersistedState) -> Result<(), String>`**：
   - 自动 `fs::create_dir_all(parent)`；
   - 若 `path` 已存在，使用进程级 `Mutex<Option<Instant>>` 检查距离上次备份是否满 `300 秒（5 分钟）`，满足时先 `fs::copy(path, sibling(".bak"))`；
   - 将格式化后的 `serde_json::to_string_pretty(state)` 写入同目录临时文件 `state.json.tmp` → `flush()` → `let _ = file.sync_all()` → `drop(file)` → `fs::rename(&tmp, path)` 原子覆盖。

---

## 5. 实现 `src/services/single_instance.rs`（单实例互斥与双击音频参数转发）

用户在资源管理器双击 `.mp3/.flac/.wav/.m4a/.ogg` 时，Windows 会启动第二个 `flash-music.exe <音频路径>` 进程：
1. **音频参数过滤函数 `audio_paths_from_args(args: &[String]) -> Vec<String>`**：
   - 跳过 `args[0]`（exe 自身路径）；
   - 过滤出 `path.is_file()` 且扩展名（忽略大小写）属于 `["mp3", "flac", "wav", "m4a", "ogg"]` 的真实文件路径。
2. **互斥锁与本地 IPC**：
   - 使用 Win32 `CreateMutexW(None, false, w!("Local\\xyz.byqy.flashmusic.instance"))`；
   - 若 `GetLastError() == ERROR_ALREADY_EXISTS`（说明已有实例运行）：
     - 连接本地 TCP 回环或命名管道 `\\.\pipe\xyz.byqy.flashmusic.ipc`，将 `serde_json::to_string(&files)`（即使 `files` 为空也发一条 `"FOCUS"` 指令以唤起已运行实例的主窗口！）写入管道后立即 `std::process::exit(0)`。
   - 若当前是首个实例：
     - 保持 Mutex 句柄在整个进程生命周期不释放；
     - 启动后台监听线程监听 `\\.\pipe\xyz.byqy.flashmusic.ipc`，收到消息后通过 `tokio::sync::mpsc::UnboundedSender<Vec<String>>` 推送给主程序：唤起并聚焦主窗口，若有音频文件则导入并立即播放第一首。

---

## 6. 本步单元测试与验收清单

在 `src/models.rs`、`src/storage.rs`、`src/services/single_instance.rs` 中编写完整 `#[cfg(test)]` 单元测试：
- `defaults_are_system_language_theme_and_tray_on_close`
- `missing_optional_fields_deserialize_with_safe_defaults`
- `explicit_favorites_eq_accent_and_desktop_lyrics_are_preserved`
- `state_atomic_write_roundtrip_creates_bak_and_removes_tmp`
- `corrupt_state_json_is_renamed_and_not_overwritten`
- `audio_paths_from_args_skips_exe_missing_and_non_audio`

在 `src/main.rs` 放置最小可编译入口，运行：
```powershell
cargo fmt --check
cargo clippy -- -D warnings
cargo test
```
全部绿灯后立即 `git commit -m "feat: 初始化项目骨架、数据模型与原子持久化存储"`。
