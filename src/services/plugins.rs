//! FlashMusic 低耦合插件引擎（%APPDATA%\xyz.byqy.flashmusic\plugins\<id>\plugin.json）
//!
//! 宿主不硬编码任何具体业务功能，仅提供：
//! - 统一插件清单扫描与显式权限校验
//! - 匿名 UI 挂载点（Slots）与生命周期/播放事件钩子（Hooks）
//! - 通用声明式 UI 原语 Schema 与受控宿主指令（HostEffect）
//! - 跨语言短生命周期子进程 NDJSON 流式执行器（隐藏控制台、防内存溢出、可取消、超时强杀）

use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashMap;
use std::fs;
use std::io::{self, Read};
use std::path::{Component, Path, PathBuf};
use std::process::Stdio;
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::process::Command;
use tokio::sync::mpsc::UnboundedSender;

/// 插件协议主版本号
pub const PLUGIN_API_VERSION: u32 = 1;
/// 单次调用累计 stdout 读取上限（4 MB），防止恶意或死循环插件撑爆宿主内存
pub const MAX_STDOUT_BYTES: usize = 4 * 1024 * 1024;
/// 插件外观背景图单文件上限（10 MB）
pub const MAX_BG_IMAGE_BYTES: u64 = 10 * 1024 * 1024;
/// 插件提交歌词文本上限（2 MB）
pub const MAX_LYRIC_BYTES: usize = 2 * 1024 * 1024;
/// 插件超时范围（毫秒）
pub const MIN_TIMEOUT_MS: u64 = 1_000;
pub const DEFAULT_TIMEOUT_MS: u64 = 30_000;
pub const MAX_TIMEOUT_MS: u64 = 300_000;
/// 后台事件钩子最大超时（5 秒）
pub const HOOK_MAX_TIMEOUT_MS: u64 = 5_000;
/// 插件压缩包解压总大小上限（100 MB），防止解压炸弹
pub const MAX_ARCHIVE_UNCOMPRESSED_BYTES: u64 = 100 * 1024 * 1024;
/// 插件压缩包最大条目数上限
pub const MAX_ARCHIVE_ENTRIES: usize = 1_000;
/// 单个插件最多保留的主题套数（超限截断防滥用）
pub const MAX_PLUGIN_THEMES: usize = 32;
/// 单个外部主题 JSON 上限（256 KB）
pub const MAX_THEME_FILE_BYTES: u64 = 256 * 1024;
/// 单张主题效果图上限（2 MB）
pub const MAX_PREVIEW_IMAGE_BYTES: u64 = 2 * 1024 * 1024;
/// 单个主题捆绑字体上限（15 MB）
pub const MAX_FONT_FILE_BYTES: u64 = 15 * 1024 * 1024;

/// Windows 创建隐藏控制台子进程标志（CREATE_NO_WINDOW）
#[cfg(target_os = "windows")]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

// ============================================================================
// 1. 权限、挂载点、钩子与配置声明
// ============================================================================

/// 插件显式权限枚举
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Hash)]
pub enum Permission {
    #[serde(rename = "appearance")]
    Appearance,
    #[serde(rename = "ui.modal")]
    UiModal,
    #[serde(rename = "ui.toast")]
    UiToast,
    #[serde(rename = "library.import")]
    LibraryImport,
    #[serde(rename = "lyrics.write")]
    LyricsWrite,
    #[serde(rename = "player.control")]
    PlayerControl,
    #[serde(rename = "events.playback")]
    EventsPlayback,
}

impl Permission {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Appearance => "appearance",
            Self::UiModal => "ui.modal",
            Self::UiToast => "ui.toast",
            Self::LibraryImport => "library.import",
            Self::LyricsWrite => "lyrics.write",
            Self::PlayerControl => "player.control",
            Self::EventsPlayback => "events.playback",
        }
    }
}

/// 宿主 UI 匿名挂载点
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Hash)]
pub enum SlotMount {
    #[serde(rename = "titlebar.action")]
    TitlebarAction,
    #[serde(rename = "sidebar.footer")]
    SidebarFooter,
    #[serde(rename = "track.action")]
    TrackAction,
    #[serde(rename = "lyrics.empty")]
    LyricsEmpty,
    #[serde(rename = "lyrics.context_menu")]
    LyricsContextMenu,
}

/// 支持纯字符串或按语言代码映射（`{"zh": "...", "en": "...", "ru": "..."}`）的国际化文本字段
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(untagged)]
pub enum LocalizedText {
    Plain(String),
    Map(HashMap<String, String>),
}

impl Default for LocalizedText {
    fn default() -> Self {
        Self::Plain(String::new())
    }
}

impl From<&str> for LocalizedText {
    fn from(s: &str) -> Self {
        Self::Plain(s.to_string())
    }
}

impl From<String> for LocalizedText {
    fn from(s: String) -> Self {
        Self::Plain(s)
    }
}

impl LocalizedText {
    /// 按当前语言代码（`"zh"` / `"en"` / `"ru"`）解析展示文本。
    /// 回退顺序：精确匹配 → `"en"` → `"zh"` → `"ru"` → 首个非空值。
    pub fn resolve(&self, lang: &str) -> &str {
        match self {
            Self::Plain(s) => s.as_str(),
            Self::Map(map) => {
                if let Some(v) = map
                    .get(lang)
                    .map(String::as_str)
                    .filter(|s| !s.trim().is_empty())
                {
                    return v;
                }
                for fallback in ["en", "zh", "ru"] {
                    if let Some(v) = map
                        .get(fallback)
                        .map(String::as_str)
                        .filter(|s| !s.trim().is_empty())
                    {
                        return v;
                    }
                }
                map.values()
                    .map(String::as_str)
                    .find(|s| !s.trim().is_empty())
                    .unwrap_or("")
            }
        }
    }

    pub fn is_empty(&self) -> bool {
        match self {
            Self::Plain(s) => s.trim().is_empty(),
            Self::Map(map) => !map.values().any(|s| !s.trim().is_empty()),
        }
    }
}

/// 插件声明的槽位入口
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct PluginSlot {
    pub id: String,
    pub mount: SlotMount,
    pub label: LocalizedText,
    #[serde(default)]
    pub tooltip: Option<LocalizedText>,
    #[serde(default)]
    pub icon: Option<String>,
}

/// 插件订阅的宿主生命周期/播放钩子
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Hash)]
#[serde(rename_all = "snake_case")]
pub enum PluginHook {
    OnStartup,
    OnEnable,
    OnDisable,
    OnTrackChange,
    OnPlayStateChange,
}

impl PluginHook {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::OnStartup => "on_startup",
            Self::OnEnable => "on_enable",
            Self::OnDisable => "on_disable",
            Self::OnTrackChange => "on_track_change",
            Self::OnPlayStateChange => "on_play_state_change",
        }
    }

    pub fn requires_playback_permission(&self) -> bool {
        matches!(self, Self::OnTrackChange | Self::OnPlayStateChange)
    }
}

/// 插件声明的通用配置字段（由设置页「插件」分组统一渲染）
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct PluginSettingField {
    pub key: String,
    pub label: LocalizedText,
    #[serde(rename = "type", default = "default_setting_type")]
    pub field_type: String,
    #[serde(default)]
    pub options: Vec<String>,
    /// 可选的 `select` 选项展示文案映射（option_value -> 多语言展示文案；未配置时直接显示 option_value）
    #[serde(default)]
    pub option_labels: HashMap<String, LocalizedText>,
    #[serde(default)]
    pub default: String,
    /// 仅 `type == "range"` 使用：最小值 / 最大值 / 步进
    #[serde(default)]
    pub min: Option<f32>,
    #[serde(default)]
    pub max: Option<f32>,
    #[serde(default)]
    pub step: Option<f32>,
}

fn default_setting_type() -> String {
    "text".to_string()
}

// ============================================================================
// 2. 通用外观覆写协议（AppearancePatch）
// ============================================================================

/// 渐变色标（offset 钳位 0.0..=1.0）
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct GradientStop {
    pub offset: f32,
    pub color: String,
}

/// Mesh 弥散光斑（坐标为 0.0..=1.0 归一化值，radius 钳位 0.1..=1.5）
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct MeshBlob {
    pub x: f32,
    pub y: f32,
    pub radius: f32,
    pub color: String,
}

/// 整窗底层背景覆写（纯色、线性/径向渐变、Mesh 光斑或插件目录内图片 + 滤镜）
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(tag = "type", rename_all = "lowercase")]
pub enum AppearanceBackground {
    Solid {
        color: String,
    },
    Gradient {
        #[serde(default)]
        from: Option<String>,
        #[serde(default)]
        to: Option<String>,
        #[serde(default)]
        via: Option<String>,
        /// 多色标（2..=6 个），提供时优先于 from/via/to
        #[serde(default)]
        stops: Vec<GradientStop>,
        #[serde(default = "default_gradient_angle")]
        angle: f32,
        /// "linear"（默认）| "radial"
        #[serde(default)]
        kind: Option<String>,
        /// radial 中心点（默认 0.5, 0.5）
        #[serde(default)]
        cx: Option<f32>,
        #[serde(default)]
        cy: Option<f32>,
    },
    Mesh {
        /// 底色（可选，缺省取 bg_primary）
        #[serde(default)]
        base_color: Option<String>,
        /// 2..=5 个柔和径向光斑
        #[serde(default)]
        blobs: Vec<MeshBlob>,
    },
    Image {
        image: String,
        #[serde(default = "default_image_fit")]
        fit: String,
        #[serde(default = "default_bg_opacity")]
        opacity: f32,
        #[serde(default)]
        scrim: Option<String>,
        /// 预计算高斯模糊半径（0..=40，默认 0）
        #[serde(default)]
        blur: f32,
        /// 亮度倍率（0.4..=1.6，默认 1.0）
        #[serde(default)]
        brightness: Option<f32>,
        /// 饱和度倍率（0.0..=2.0，默认 1.0）
        #[serde(default)]
        saturation: Option<f32>,
        /// 叠色滤镜（如 "#1e1b4b33"）
        #[serde(default)]
        tint: Option<String>,
    },
}

fn default_gradient_angle() -> f32 {
    135.0
}
fn default_image_fit() -> String {
    "cover".to_string()
}
fn default_bg_opacity() -> f32 {
    0.92
}

/// 各面板叠层不透明度与材质覆写
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct AppearanceSurface {
    #[serde(default)]
    pub panel_opacity: Option<f32>,
    #[serde(default)]
    pub controls_opacity: Option<f32>,
    #[serde(default)]
    pub titlebar_opacity: Option<f32>,
    #[serde(default)]
    pub sidebar_opacity: Option<f32>,
    #[serde(default)]
    pub lyrics_opacity: Option<f32>,
    #[serde(default)]
    pub elevated_opacity: Option<f32>,
    #[serde(default)]
    pub modal_scrim: Option<String>,
    /// "classic"（默认贴边）| "floating"（微留白圆角悬浮卡片）
    #[serde(default)]
    pub chrome_style: Option<String>,
    /// "line"（默认 1px 分隔线）| "none" | "gap"
    #[serde(default)]
    pub divider_style: Option<String>,
}

/// 语义色板覆写（支持 `#rrggbb` 与 `#rrggbbaa`）
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct AppearanceColors {
    pub bg_primary: Option<String>,
    pub bg_secondary: Option<String>,
    pub bg_sidebar: Option<String>,
    pub bg_lyrics: Option<String>,
    pub bg_titlebar: Option<String>,
    pub bg_controls: Option<String>,
    pub bg_elevated: Option<String>,
    pub bg_input: Option<String>,
    pub text_primary: Option<String>,
    pub text_secondary: Option<String>,
    pub text_tertiary: Option<String>,
    pub border: Option<String>,
    pub hover: Option<String>,
    pub border_strong: Option<String>,
    pub track_bg: Option<String>,
    pub scrollbar_thumb: Option<String>,
    pub scrollbar_hover: Option<String>,
    pub danger: Option<String>,
    pub success: Option<String>,
    pub accent_soft: Option<String>,
    pub accent_soft_hover: Option<String>,
    pub brand_from: Option<String>,
    pub brand_to: Option<String>,
    pub active_row_bg: Option<String>,
    pub active_row_text: Option<String>,
    pub playing_bar: Option<String>,
    pub tooltip_bg: Option<String>,
    pub tooltip_text: Option<String>,
    pub tooltip_border: Option<String>,
    pub glass_highlight: Option<String>,
}

/// 通用外观覆写包（静态声明或运行时 `appearance.apply` 共用）
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct AppearancePatch {
    /// 基准深浅色（"dark" / "light"），省略时跟随宿主当前深浅色
    #[serde(default)]
    pub base: Option<String>,
    /// 默认强调色（仅当用户未手动覆盖主题色时作为默认色生效）
    #[serde(default)]
    pub accent: Option<String>,
    /// 强调色策略：`"respect_user"`（默认）| `"prefer_theme"`
    #[serde(default)]
    pub accent_policy: Option<String>,
    #[serde(default)]
    pub background: Option<AppearanceBackground>,
    /// 最多叠加 3 层背景；非空时优先于旧单 background 字段
    #[serde(default)]
    pub background_layers: Vec<AppearanceBackground>,
    #[serde(default)]
    pub surface: AppearanceSurface,
    #[serde(default)]
    pub colors: AppearanceColors,
    /// 几何与立体质感（圆角、边框宽、阴影）
    #[serde(default)]
    pub geometry: AppearanceGeometry,
    /// 核心组件专项样式（歌曲列表、控制栏、歌词、侧栏、标题栏、桌面歌词）
    #[serde(default)]
    pub components: AppearanceComponents,
    /// 排版与主题字体
    #[serde(default)]
    pub typography: AppearanceTypography,
}

impl AppearancePatch {
    /// 返回有效背景层列表（最多 3 层；兼容旧单 background 写法）
    pub fn effective_background_layers(&self) -> &[AppearanceBackground] {
        if self.background_layers.is_empty() {
            self.background.as_slice()
        } else {
            &self.background_layers[..self.background_layers.len().min(3)]
        }
    }

    /// 背景是否包含渐变、Mesh 或图片等富材质
    pub fn has_rich_background(&self) -> bool {
        self.effective_background_layers().iter().any(|b| {
            matches!(
                b,
                AppearanceBackground::Gradient { .. }
                    | AppearanceBackground::Mesh { .. }
                    | AppearanceBackground::Image { .. }
            )
        })
    }

    /// 若配置了图片背景且路径合法、体积合规，则返回其绝对路径
    pub fn resolved_bg_image(&self, plugin_dir: &Path) -> Option<PathBuf> {
        self.effective_background_layers()
            .iter()
            .find_map(|layer| match layer {
                AppearanceBackground::Image { ref image, .. } => {
                    resolve_safe_plugin_image(plugin_dir, image)
                }
                _ => None,
            })
    }

    /// 计算有效的面板 / 控制栏 / 标题栏不透明度（兼容旧调用）
    pub fn effective_opacities(&self) -> (f32, f32, f32) {
        let (panel, _, _, controls, titlebar, _) = self.effective_all_opacities();
        (panel, controls, titlebar)
    }

    /// 计算六区域有效不透明度：(主面板, 侧栏, 歌词, 控制栏, 标题栏, 悬浮层)
    pub fn effective_all_opacities(&self) -> (f32, f32, f32, f32, f32, f32) {
        let rich = self.has_rich_background();
        let def_panel = if rich { 0.72 } else { 1.0 };
        let def_ctrl = if rich { 0.82 } else { 1.0 };
        let def_title = if rich { 0.78 } else { 1.0 };
        let def_elevated = if rich { 0.88 } else { 1.0 };
        let clamp_finite = |val: Option<f32>, def: f32, lo: f32, hi: f32| {
            let v = val.filter(|x| x.is_finite()).unwrap_or(def);
            v.clamp(lo, hi)
        };
        (
            clamp_finite(self.surface.panel_opacity, def_panel, 0.15, 1.0),
            clamp_finite(self.surface.sidebar_opacity, def_panel, 0.15, 1.0),
            clamp_finite(self.surface.lyrics_opacity, def_panel, 0.15, 1.0),
            clamp_finite(self.surface.controls_opacity, def_ctrl, 0.25, 1.0),
            clamp_finite(self.surface.titlebar_opacity, def_title, 0.25, 1.0),
            clamp_finite(self.surface.elevated_opacity, def_elevated, 0.15, 1.0),
        )
    }
}

/// 几何与立体质感覆写
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct AppearanceGeometry {
    #[serde(default)]
    pub radius_sm: Option<f32>,
    #[serde(default)]
    pub radius_md: Option<f32>,
    #[serde(default)]
    pub radius_lg: Option<f32>,
    #[serde(default)]
    pub radius_pill: Option<f32>,
    #[serde(default)]
    pub radius_panel: Option<f32>,
    #[serde(default)]
    pub border_width: Option<f32>,
    #[serde(default)]
    pub shadow_strength: Option<String>,
    #[serde(default)]
    pub shadow_color: Option<String>,
}

/// 歌曲列表专项样式
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct SongListComponents {
    #[serde(default)]
    pub density: Option<String>,
    #[serde(default)]
    pub active_style: Option<String>,
    #[serde(default)]
    pub zebra_stripe: Option<String>,
}

/// 播放控制栏专项样式
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct ControlsComponents {
    #[serde(default)]
    pub play_button_style: Option<String>,
    #[serde(default)]
    pub play_button_radius: Option<f32>,
    #[serde(default)]
    pub play_button_glow: Option<f32>,
    #[serde(default)]
    pub progress_height: Option<f32>,
    #[serde(default)]
    pub progress_thumb: Option<String>,
}

/// 应用内歌词面板专项样式
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct LyricsComponents {
    #[serde(default)]
    pub align: Option<String>,
    #[serde(default)]
    pub highlight_mode: Option<String>,
    #[serde(default)]
    pub active_color: Option<String>,
    #[serde(default)]
    pub inactive_color: Option<String>,
    #[serde(default)]
    pub played_from: Option<String>,
    #[serde(default)]
    pub played_to: Option<String>,
    #[serde(default)]
    pub active_scale: Option<f32>,
    #[serde(default)]
    pub inactive_opacity: Option<f32>,
    #[serde(default)]
    pub fade_mask_ratio: Option<f32>,
    #[serde(default)]
    pub line_height: Option<f32>,
}

/// 歌单侧栏专项样式
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct SidebarComponents {
    #[serde(default)]
    pub active_style: Option<String>,
    #[serde(default)]
    pub item_radius: Option<f32>,
    #[serde(default)]
    pub item_height: Option<f32>,
}

/// 标题栏专项样式
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct TitlebarComponents {
    #[serde(default)]
    pub search_style: Option<String>,
    #[serde(default)]
    pub separator: Option<bool>,
}

/// 桌面歌词主题跟随设置（严禁加描边或阴影，保持整像素字号）
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct DesktopLyricsComponents {
    #[serde(default)]
    pub follow_theme: Option<bool>,
    #[serde(default)]
    pub played_from: Option<String>,
    #[serde(default)]
    pub played_to: Option<String>,
    #[serde(default)]
    pub unplayed_color: Option<String>,
}

/// 核心组件专项样式
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct AppearanceComponents {
    #[serde(default)]
    pub song_list: SongListComponents,
    #[serde(default)]
    pub controls: ControlsComponents,
    #[serde(default)]
    pub lyrics: LyricsComponents,
    #[serde(default)]
    pub sidebar: SidebarComponents,
    #[serde(default)]
    pub titlebar: TitlebarComponents,
    #[serde(default)]
    pub desktop_lyrics: DesktopLyricsComponents,
}

/// 排版与主题字体声明
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct AppearanceTypography {
    #[serde(default)]
    pub font_family: Option<String>,
    #[serde(default)]
    pub font_file: Option<String>,
    /// "respect_user"（默认）| "prefer_theme"
    #[serde(default)]
    pub font_policy: Option<String>,
    #[serde(default)]
    pub font_scale_offset: Option<i32>,
}

/// 安全解析插件目录内的主题字体文件（仅允许 .ttf / .otf，≤ 15 MB，防路径逃逸）
pub fn resolve_safe_plugin_font(plugin_dir: &Path, rel: &str) -> Option<PathBuf> {
    resolve_safe_plugin_subfile(plugin_dir, rel, &["ttf", "otf"], MAX_FONT_FILE_BYTES)
}

/// 从 SFNT（.ttf / .otf）字节中读取字体族名（优先 Windows 平台 nameID 16 / 1），
/// 供 `iced::font::load` 后定位已加载字体；解析失败返回 None，绝不 panic。
pub fn read_font_family_name(bytes: &[u8]) -> Option<String> {
    if bytes.len() < 12 {
        return None;
    }
    let u16_at = |off: usize| -> Option<u16> {
        let slice = bytes.get(off..off + 2)?;
        Some(u16::from_be_bytes([slice[0], slice[1]]))
    };
    let u32_at = |off: usize| -> Option<u32> {
        let slice = bytes.get(off..off + 4)?;
        Some(u32::from_be_bytes([slice[0], slice[1], slice[2], slice[3]]))
    };
    let num_tables = u16_at(4)? as usize;
    let mut name_range = None;
    for i in 0..num_tables {
        let rec = 12 + i * 12;
        if bytes.get(rec..rec + 4)? == b"name" {
            name_range = Some((u32_at(rec + 8)? as usize, u32_at(rec + 12)? as usize));
            break;
        }
    }
    let (name_off, name_len) = name_range?;
    let name_end = name_off.checked_add(name_len)?;
    let name = bytes.get(name_off..name_end)?;
    if name.len() < 6 {
        return None;
    }
    let count = u16::from_be_bytes([name[2], name[3]]) as usize;
    let strings_off = u16::from_be_bytes([name[4], name[5]]) as usize;
    let mut best: Option<(u8, String)> = None;
    for i in 0..count {
        let rec = 6 + i * 12;
        if rec + 12 > name.len() {
            break;
        }
        let platform = u16::from_be_bytes([name[rec], name[rec + 1]]);
        let name_id = u16::from_be_bytes([name[rec + 6], name[rec + 7]]);
        let length = u16::from_be_bytes([name[rec + 8], name[rec + 9]]) as usize;
        let offset = u16::from_be_bytes([name[rec + 10], name[rec + 11]]) as usize;
        if name_id != 16 && name_id != 1 {
            continue;
        }
        let start = strings_off.checked_add(offset)?;
        let end = start.checked_add(length)?;
        let raw = name.get(start..end)?;
        let decoded = if platform == 3 || platform == 0 {
            let units: Vec<u16> = raw
                .as_chunks::<2>()
                .0
                .iter()
                .map(|c| u16::from_be_bytes([c[0], c[1]]))
                .collect();
            String::from_utf16_lossy(&units)
        } else {
            String::from_utf8_lossy(raw).into_owned()
        };
        let family = decoded.trim().to_string();
        if family.is_empty() {
            continue;
        }
        let score = if name_id == 16 { 2 } else { 1 } + if platform == 3 { 2 } else { 0 };
        if best.as_ref().is_none_or(|(s, _)| score > *s) {
            best = Some((score, family));
        }
    }
    best.map(|(_, f)| f)
}

/// 声明式变量 `${var.<key>}` 插值（先于反序列化与钳位，纯函数绝不 panic）
///
/// - 整串精确匹配：合法有限数字输出 `Value::Number`，否则输出字符串；
/// - 局部包含：执行子串替换（如 `"${var.tint}44"`）；
/// - 未命中的变量输出空串，交由反序列化默认逻辑或安全回退处理。
pub fn interpolate_appearance_json(raw: &Value, vars: &HashMap<String, String>) -> Value {
    match raw {
        Value::String(s) => {
            if let Some(inner) = s
                .strip_prefix("${var.")
                .and_then(|rest| rest.strip_suffix('}'))
            {
                let val = vars.get(inner.trim()).map(|v| v.trim()).unwrap_or("");
                if val.eq_ignore_ascii_case("true") {
                    return Value::Bool(true);
                }
                if val.eq_ignore_ascii_case("false") {
                    return Value::Bool(false);
                }
                if let Ok(n) = val.parse::<f64>() {
                    if n.is_finite() {
                        if let Some(num) = serde_json::Number::from_f64(n) {
                            return Value::Number(num);
                        }
                    }
                }
                return Value::String(val.to_string());
            }
            let mut out = s.clone();
            let mut cursor = 0usize;
            while let Some(rel) = out[cursor..].find("${var.") {
                let start = cursor + rel;
                let Some(end_rel) = out[start..].find('}') else {
                    break;
                };
                let end = start + end_rel + 1;
                let key = out[start + 6..end - 1].trim().to_string();
                let replacement = vars.get(&key).cloned().unwrap_or_default();
                out.replace_range(start..end, &replacement);
                cursor = start + replacement.len();
            }
            Value::String(out)
        }
        Value::Array(arr) => Value::Array(
            arr.iter()
                .map(|v| interpolate_appearance_json(v, vars))
                .collect(),
        ),
        Value::Object(map) => Value::Object(
            map.iter()
                .map(|(k, v)| (k.clone(), interpolate_appearance_json(v, vars)))
                .collect(),
        ),
        _ => raw.clone(),
    }
}

/// 主题效果图与代表色预览声明
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct PluginThemePreview {
    /// 最多 4 个代表色（#rrggbb / #rrggbbaa），用于色点预览与缺图骨架兜底
    #[serde(default)]
    pub swatches: Vec<String>,
    /// 单张主题效果图相对路径（推荐 16:10，支持 png/jpg/jpeg/webp，上限 2 MB）
    #[serde(default)]
    pub image: Option<String>,
    /// 自适应主题的深色态效果图（缺省回退 image）
    #[serde(default)]
    pub image_dark: Option<String>,
    /// 自适应主题的浅色态效果图（缺省回退 image）
    #[serde(default)]
    pub image_light: Option<String>,
}

/// 随系统/宿主深浅色自适应的双态外观变体
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct AppearanceVariants {
    #[serde(default)]
    pub dark: Option<Box<AppearancePatch>>,
    #[serde(default)]
    pub light: Option<Box<AppearancePatch>>,
}

/// 插件清单中的单套主题声明（支持内联、外部 JSON 与深浅双态变体三种方式）
///
/// `appearance` 与 `variants` 保留原始 JSON `Value`，避免在 `${var.*}` 变量插值前
/// 因数值/布尔占位符（如 `"${var.panel_opacity}"`）导致强类型反序列化失败。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct PluginThemeEntry {
    /// 插件内唯一主题 ID（复用 is_valid_plugin_id）
    pub id: String,
    pub name: LocalizedText,
    #[serde(default)]
    pub description: Option<LocalizedText>,
    #[serde(default)]
    pub preview: PluginThemePreview,
    #[serde(default)]
    pub appearance: Option<Value>,
    #[serde(default)]
    pub file: Option<String>,
    #[serde(default)]
    pub variants: Option<Value>,
}

/// 主题深浅属性（用于画廊徽章与筛选）
#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq)]
pub enum ThemeKind {
    Dark,
    Light,
    #[default]
    Adaptive,
}

impl ThemeKind {
    /// 按单套外观补丁的 `base` 字段判定深浅属性（未指定时视为自适应）
    pub fn from_patch(patch: &AppearancePatch) -> Self {
        match patch.base.as_deref() {
            Some("dark") => Self::Dark,
            Some("light") => Self::Light,
            _ => Self::Adaptive,
        }
    }
}

/// 扫描期预解析的主题（保留原始 JSON 以便运行期变量插值，绝不解码图片像素）
#[derive(Debug, Clone, PartialEq)]
pub struct ResolvedPluginTheme {
    pub id: String,
    pub name: LocalizedText,
    pub description: Option<LocalizedText>,
    pub preview: PluginThemePreview,
    /// 原始外观 JSON（AppearancePatch 或包含 variants 的包装对象）
    pub raw: Value,
    pub kind: ThemeKind,
    pub image_path: Option<PathBuf>,
    pub image_dark_path: Option<PathBuf>,
    pub image_light_path: Option<PathBuf>,
}

impl ResolvedPluginTheme {
    /// 按宿主当前深浅态解析出最终外观补丁（深浅自适应变体择一）
    pub fn resolve_patch(&self, system_dark: bool) -> Option<AppearancePatch> {
        let raw = self.resolve_raw_json(system_dark)?;
        serde_json::from_value(raw).ok()
    }

    /// 按当前深浅态选择原始主题 JSON（变量插值先于反序列化）
    pub fn resolve_raw_json(&self, system_dark: bool) -> Option<Value> {
        if let Some(variants) = self.raw.get("variants").and_then(Value::as_object) {
            let chosen = if system_dark {
                variants.get("dark")
            } else {
                variants.get("light")
            }
            .or_else(|| {
                if system_dark {
                    variants.get("light")
                } else {
                    variants.get("dark")
                }
            })?;
            return Some(chosen.clone());
        }
        Some(self.raw.clone())
    }

    /// 注入插件可调变量后解析主题（插值失败时安全回退未插值版本）
    pub fn resolve_patch_with_vars(
        &self,
        system_dark: bool,
        vars: &HashMap<String, String>,
    ) -> Option<AppearancePatch> {
        let raw = self.resolve_raw_json(system_dark)?;
        if vars.is_empty() {
            return serde_json::from_value(raw).ok();
        }
        let interpolated = interpolate_appearance_json(&raw, vars);
        serde_json::from_value(interpolated)
            .ok()
            .or_else(|| serde_json::from_value(raw).ok())
    }

    /// 按当前深浅态选择对应的效果图路径（深浅图缺省回退通用图）
    pub fn preview_image_for(&self, system_dark: bool) -> Option<&PathBuf> {
        let specific = if system_dark {
            self.image_dark_path.as_ref()
        } else {
            self.image_light_path.as_ref()
        };
        specific.or(self.image_path.as_ref())
    }
}

// ============================================================================
// 3. 通用声明式 UI 原语（Generic UI Schema）
// ============================================================================

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ChipOption {
    pub value: String,
    pub label: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ModalButton {
    pub id: String,
    pub label: String,
    #[serde(default)]
    pub style: Option<String>,
    #[serde(default)]
    pub disabled: bool,
    /// 可选语义角色：在线搜索结果行用 `cache` / `download` 区分双击缓存与图标下载
    #[serde(default)]
    pub role: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ListItemSchema {
    pub id: String,
    pub title: String,
    #[serde(default)]
    pub subtitle: Option<String>,
    #[serde(default)]
    pub badge: Option<String>,
    #[serde(default)]
    pub action_label: Option<String>,
    #[serde(default)]
    pub action_id: Option<String>,
    #[serde(default)]
    pub disabled: bool,
    /// 行右侧多动作按钮（按顺序渲染；非空时忽略旧的单按钮 `action_label` / `action_id` 路径）
    #[serde(default)]
    pub actions: Vec<ModalButton>,
}

impl ListItemSchema {
    /// 按语义 role 查找动作 ID（只认第一个匹配项；未声明时返回 None）
    pub fn action_id_for_role(&self, role: &str) -> Option<&str> {
        self.actions
            .iter()
            .find(|a| {
                a.role
                    .as_deref()
                    .map(|r| r.eq_ignore_ascii_case(role))
                    .unwrap_or(false)
            })
            .map(|a| a.id.as_str())
    }
}

/// 宿主通用原生弹窗渲染器支持的 10 种业务无关 UI 积木
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum UiNode {
    Text {
        content: String,
        #[serde(default)]
        variant: Option<String>,
    },
    Alert {
        content: String,
        #[serde(default)]
        level: Option<String>,
    },
    Divider,
    Chips {
        key: String,
        #[serde(default)]
        options: Vec<ChipOption>,
        #[serde(default)]
        value: String,
        #[serde(default)]
        action_id: Option<String>,
    },
    SearchBar {
        key: String,
        #[serde(default)]
        placeholder: String,
        #[serde(default)]
        value: String,
        #[serde(default)]
        button_label: Option<String>,
        #[serde(default)]
        action_id: String,
    },
    Input {
        key: String,
        #[serde(default)]
        label: Option<String>,
        #[serde(default)]
        placeholder: String,
        #[serde(default)]
        value: String,
        #[serde(default)]
        secret: bool,
    },
    Select {
        key: String,
        #[serde(default)]
        label: Option<String>,
        #[serde(default)]
        options: Vec<String>,
        #[serde(default)]
        value: String,
    },
    ButtonRow {
        #[serde(default)]
        buttons: Vec<ModalButton>,
    },
    Progress {
        #[serde(default)]
        value: Option<f32>,
        #[serde(default)]
        label: Option<String>,
    },
    List {
        #[serde(default)]
        empty_text: Option<String>,
        #[serde(default)]
        items: Vec<ListItemSchema>,
    },
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct ModalFooter {
    #[serde(default)]
    pub status: Option<String>,
    #[serde(default)]
    pub status_level: Option<String>,
    #[serde(default)]
    pub actions: Vec<ModalButton>,
}

/// 通用插件模态弹窗描述
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct PluginModalSchema {
    #[serde(default = "default_modal_id")]
    pub id: String,
    pub title: String,
    #[serde(default)]
    pub subtitle: Option<String>,
    #[serde(default = "default_modal_width")]
    pub width: f32,
    #[serde(default = "default_modal_height")]
    pub height: f32,
    /// 不透明状态对象，宿主在下一次 `ui_action` 时原样回传给插件
    #[serde(default)]
    pub state: Value,
    #[serde(default)]
    pub body: Vec<UiNode>,
    #[serde(default)]
    pub footer: Option<ModalFooter>,
}

fn default_modal_id() -> String {
    "main".to_string()
}
fn default_modal_width() -> f32 {
    500.0
}
fn default_modal_height() -> f32 {
    420.0
}

// ============================================================================
// 4. 受控宿主指令（HostEffect）与通信信封
// ============================================================================

/// 插件请求宿主执行的标准化受控指令
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(tag = "type")]
pub enum HostEffect {
    #[serde(rename = "ui.open_modal")]
    UiOpenModal { modal: Box<PluginModalSchema> },
    #[serde(rename = "ui.update_modal")]
    UiUpdateModal { modal: Box<PluginModalSchema> },
    #[serde(rename = "ui.close_modal")]
    UiCloseModal,
    #[serde(rename = "ui.toast")]
    UiToast {
        message: String,
        #[serde(default)]
        level: Option<String>,
    },
    #[serde(rename = "appearance.apply")]
    AppearanceApply { patch: Box<AppearancePatch> },
    #[serde(rename = "appearance.reset")]
    AppearanceReset,
    /// 声明式切换发送方插件自有主题（宿主校验 theme_id 归属，禁止跨插件切换）
    #[serde(rename = "appearance.select_theme")]
    AppearanceSelectTheme { theme_id: String },
    #[serde(rename = "library.import_file")]
    LibraryImportFile {
        file_path: String,
        #[serde(default)]
        auto_play: bool,
        /// 显式请求「展示刚导入的歌」：仅当 `reveal && auto_play` 时切回全部歌曲并定位滚动
        #[serde(default)]
        reveal: bool,
        /// 声明本次导入的是插件缓存目录内的待正式下载曲目
        #[serde(default)]
        pending_download: bool,
        /// 对应在线搜索结果条目 ID（用于成功后移除对应联网行）
        #[serde(default)]
        source_item_id: Option<String>,
        /// 已缓存曲目正式下载时指向原缓存文件路径（宿主据此迁移曲目记录）
        #[serde(default)]
        replaces_path: Option<String>,
    },
    #[serde(rename = "lyrics.save")]
    LyricsSave {
        #[serde(default)]
        track_id: Option<String>,
        lrc: String,
    },
    #[serde(rename = "player.play_track")]
    PlayerPlayTrack { track_id: String },
    #[serde(rename = "player.pause")]
    PlayerPause,
    #[serde(rename = "player.toggle")]
    PlayerToggle,
    #[serde(rename = "player.next")]
    PlayerNext,
    #[serde(rename = "player.prev")]
    PlayerPrev,
    /// 应用内试听指定音频文件（独立于主播放器，不进入曲库、不落盘）
    #[serde(rename = "player.preview_file")]
    PlayerPreviewFile { file_path: String },
    /// 停止当前应用内试听
    #[serde(rename = "player.preview_stop")]
    PlayerPreviewStop,
    /// 在线搜索 / 搜索动作的响应结果（仅在宿主主动派发 `online_search` / `search_action` 后出现；
    /// 旧宿主不会派发这两个事件，因此旧宿主永远不会收到该指令）
    #[serde(rename = "search.results")]
    SearchResults {
        /// 可选回显的搜索词
        #[serde(default)]
        query: Option<String>,
        /// 与通用列表 `ListItemSchema` 同结构的结果行
        #[serde(default)]
        items: Vec<ListItemSchema>,
        /// 不透明状态对象，宿主在下一次 `search_action` 时原样回传
        #[serde(default)]
        state: Value,
        #[serde(default)]
        status: Option<String>,
        #[serde(default)]
        status_level: Option<String>,
        #[serde(default)]
        empty_text: Option<String>,
        /// 底部动作按钮（如「停止试听」）
        #[serde(default)]
        actions: Vec<ModalButton>,
    },
}

impl HostEffect {
    /// 返回执行该指令所必需的插件权限
    pub fn required_permission(&self) -> Permission {
        match self {
            Self::UiOpenModal { .. } | Self::UiUpdateModal { .. } | Self::UiCloseModal => {
                Permission::UiModal
            }
            Self::UiToast { .. } => Permission::UiToast,
            Self::AppearanceApply { .. }
            | Self::AppearanceReset
            | Self::AppearanceSelectTheme { .. } => Permission::Appearance,
            Self::LibraryImportFile { .. } => Permission::LibraryImport,
            Self::LyricsSave { .. } => Permission::LyricsWrite,
            Self::PlayerPlayTrack { .. }
            | Self::PlayerPause
            | Self::PlayerToggle
            | Self::PlayerNext
            | Self::PlayerPrev
            | Self::PlayerPreviewFile { .. }
            | Self::PlayerPreviewStop => Permission::PlayerControl,
            // 搜索结果是通用 UI 弹窗体系的复用能力，沿用 ui.modal 权限，不新增权限枚举
            Self::SearchResults { .. } => Permission::UiModal,
        }
    }
}

/// 传递给插件的曲目只读快照
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct PluginTrackContext {
    pub id: String,
    pub title: String,
    pub path: String,
    pub duration: u64,
}

/// 宿主注入给插件的通用只读上下文
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct PluginHostContext {
    pub language: String,
    pub is_dark: bool,
    pub accent_color: String,
    pub is_playing: bool,
    pub position_secs: f64,
    pub has_lyrics: bool,
    pub current_track: Option<PluginTrackContext>,
    pub target_track: Option<PluginTrackContext>,
    pub watched_folders: Vec<String>,
    pub lyric_folders: Vec<String>,
    pub plugin_dir: String,
    /// 宿主为该插件管理的持久缓存目录（绝对路径）
    pub cache_dir: String,
}

/// 宿主发往插件 stdin 的统一 JSON 请求信封
#[derive(Debug, Clone, Serialize)]
pub struct PluginRequest {
    pub api_version: u32,
    pub event: String,
    pub payload: Value,
    pub config: HashMap<String, String>,
    pub context: PluginHostContext,
}

/// 插件流式调用向 UI 推送的事件
#[derive(Debug, Clone)]
pub enum PluginStreamEvent {
    Progress {
        request_id: u64,
        plugin_id: String,
        progress: Option<f32>,
        message: Option<String>,
    },
    Finished {
        request_id: u64,
        plugin_id: String,
        result: Result<Vec<HostEffect>, String>,
    },
    HookFinished {
        hook_seq: u64,
        plugin_id: String,
        hook: PluginHook,
        result: Result<Vec<HostEffect>, String>,
    },
}

// ============================================================================
// 5. 插件清单与扫描器
// ============================================================================

fn default_api_version() -> u32 {
    PLUGIN_API_VERSION
}
fn default_plugin_version() -> String {
    "1.0.0".to_string()
}
fn default_timeout_ms() -> u64 {
    DEFAULT_TIMEOUT_MS
}

/// `plugin.json` 清单结构
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct PluginManifest {
    #[serde(default = "default_api_version")]
    pub api_version: u32,
    #[serde(default)]
    pub id: String,
    pub name: LocalizedText,
    #[serde(default = "default_plugin_version")]
    pub version: String,
    #[serde(default)]
    pub author: Option<String>,
    #[serde(default)]
    pub description: Option<LocalizedText>,
    #[serde(default)]
    pub permissions: Vec<Permission>,
    /// 可执行入口命令；省略时表示纯声明式插件（零子进程开销）
    #[serde(default)]
    pub command: Vec<String>,
    #[serde(default = "default_timeout_ms")]
    pub timeout_ms: u64,
    #[serde(default)]
    pub slots: Vec<PluginSlot>,
    #[serde(default)]
    pub hooks: Vec<PluginHook>,
    #[serde(default)]
    pub settings: Vec<PluginSettingField>,
    /// 可选静态外观覆写（旧版单主题写法，需同时声明 `appearance` 权限）
    #[serde(default)]
    pub appearance: Option<AppearancePatch>,
    /// 多主题声明（每个插件最多保留前 MAX_PLUGIN_THEMES 套；需声明 `appearance` 权限）
    #[serde(default)]
    pub themes: Vec<PluginThemeEntry>,
    /// 声明自己是在线搜索提供者；仅在插件已启用且存在可执行命令时生效
    #[serde(default)]
    pub online_search: bool,
    /// 声明搜索结果可直接融入主歌曲列表（缓存入库/正式下载）；缺省 false 保持旧宿主/旧插件行为
    #[serde(default)]
    pub online_library: bool,
}

/// 已扫描加载的本地插件包
#[derive(Debug, Clone, PartialEq)]
pub struct PluginPack {
    pub id: String,
    pub dir: PathBuf,
    pub manifest: PluginManifest,
    /// 扫描期预解析的主题列表（绝不解码效果图像素）
    pub resolved_themes: Vec<ResolvedPluginTheme>,
}

impl PluginPack {
    pub fn has_permission(&self, perm: Permission) -> bool {
        self.manifest.permissions.contains(&perm)
    }

    pub fn has_command(&self) -> bool {
        !self.manifest.command.is_empty()
    }

    pub fn has_hook(&self, hook: PluginHook) -> bool {
        if !self.has_command() {
            return false;
        }
        if hook.requires_playback_permission() && !self.has_permission(Permission::EventsPlayback) {
            return false;
        }
        self.manifest.hooks.contains(&hook)
    }

    pub fn effective_timeout_ms(&self) -> u64 {
        self.manifest
            .timeout_ms
            .clamp(MIN_TIMEOUT_MS, MAX_TIMEOUT_MS)
    }

    /// 若插件声明了旧版单静态外观且拥有 `appearance` 权限，返回其外观覆写
    pub fn static_appearance(&self) -> Option<&AppearancePatch> {
        if self.has_permission(Permission::Appearance) {
            self.manifest.appearance.as_ref()
        } else {
            None
        }
    }

    /// 插件是否拥有可被用户选择的外观主题
    pub fn has_themes(&self) -> bool {
        self.has_permission(Permission::Appearance)
            && (!self.resolved_themes.is_empty() || self.manifest.appearance.is_some())
    }

    /// 按主题 ID 查找扫描期预解析的主题
    pub fn find_theme(&self, theme_id: &str) -> Option<&ResolvedPluginTheme> {
        if !self.has_permission(Permission::Appearance) {
            return None;
        }
        self.resolved_themes.iter().find(|t| t.id == theme_id)
    }

    /// 按主题 ID 与当前深浅态解析最终外观补丁（兼容旧版 `default` 主题）
    pub fn resolve_theme_patch(
        &self,
        theme_id: &str,
        system_dark: bool,
    ) -> Option<AppearancePatch> {
        self.resolve_theme_patch_with_vars(theme_id, system_dark, &HashMap::new())
    }

    /// 带插件可调变量 `${var.*}` 插值的主题解析
    ///
    /// 始终以 manifest 中声明的 setting 默认值兜底，调用方传入的已保存配置优先；
    /// 这样即便某处调用漏传 vars，新装主题也不会因变量为空而丢失强调色等外观。
    pub fn resolve_theme_patch_with_vars(
        &self,
        theme_id: &str,
        system_dark: bool,
        vars: &HashMap<String, String>,
    ) -> Option<AppearancePatch> {
        if !self.has_permission(Permission::Appearance) {
            return None;
        }
        let mut merged = resolve_plugin_config(self, None);
        for (k, v) in vars {
            merged.insert(k.clone(), v.clone());
        }
        if let Some(theme) = self.find_theme(theme_id) {
            return theme.resolve_patch_with_vars(system_dark, &merged);
        }
        if theme_id == "default" {
            let raw = serde_json::to_value(self.manifest.appearance.clone()?).ok()?;
            let interpolated = interpolate_appearance_json(&raw, &merged);
            return serde_json::from_value(interpolated)
                .ok()
                .or_else(|| serde_json::from_value(raw).ok());
        }
        None
    }

    /// 校验该插件是否被允许执行指定宿主指令
    pub fn check_effect_permission(&self, effect: &HostEffect) -> Result<(), String> {
        let perm = effect.required_permission();
        if self.has_permission(perm) {
            Ok(())
        } else {
            Err(format!(
                "权限拦截：插件「{}」未声明 `{}` 权限",
                self.manifest.name.resolve("zh"),
                perm.as_str()
            ))
        }
    }

    /// 收集该插件允许导入音频的授权目录（插件目录 + 插件 dir 类型配置目录 + 宿主监控目录）
    pub fn allowed_import_roots(
        &self,
        config: &HashMap<String, String>,
        watched_folders: &[String],
    ) -> Vec<PathBuf> {
        let mut roots = Vec::new();
        roots.push(self.dir.clone());
        // 宿主为该插件管理的持久缓存目录（缓存入库与正式下载迁移均在此目录读写）
        if let Ok(cache_dir) = plugin_cache_dir(&self.id) {
            roots.push(cache_dir);
        }
        for field in &self.manifest.settings {
            if field.field_type == "dir" {
                // 仅采信用户显式保存的配置目录，严禁信任插件 manifest 的 default 值（防止 default="C:\\" 逃逸沙盒）
                if let Some(val) = config.get(&field.key) {
                    let trimmed = val.trim();
                    if !trimmed.is_empty() && !is_dangerous_root(Path::new(trimmed)) {
                        roots.push(PathBuf::from(trimmed));
                    }
                }
            }
        }
        for folder in watched_folders {
            let trimmed = folder.trim();
            if !trimmed.is_empty() {
                roots.push(PathBuf::from(trimmed));
            }
        }
        roots
    }
}

fn is_windows_reserved_name(name: &str) -> bool {
    let stem = name.split('.').next().unwrap_or(name).trim_end();
    let upper = stem.to_ascii_uppercase();
    matches!(
        upper.as_str(),
        "CON"
            | "PRN"
            | "AUX"
            | "NUL"
            | "CONIN$"
            | "CONOUT$"
            | "COM0"
            | "COM1"
            | "COM2"
            | "COM3"
            | "COM4"
            | "COM5"
            | "COM6"
            | "COM7"
            | "COM8"
            | "COM9"
            | "LPT0"
            | "LPT1"
            | "LPT2"
            | "LPT3"
            | "LPT4"
            | "LPT5"
            | "LPT6"
            | "LPT7"
            | "LPT8"
            | "LPT9"
    )
}

fn is_dangerous_root(path: &Path) -> bool {
    if path.parent().is_none() {
        return true;
    }
    let Ok(canon) = fs::canonicalize(path) else {
        return false;
    };
    if canon.parent().is_none() {
        return true;
    }
    let canon_lower = canon.to_string_lossy().to_ascii_lowercase();
    for env_key in ["WINDIR", "PROGRAMFILES", "PROGRAMFILES(X86)"] {
        if let Some(val) = std::env::var_os(env_key).filter(|v| !v.is_empty()) {
            if let Ok(sys_canon) = fs::canonicalize(Path::new(&val)) {
                let sys_lower = sys_canon.to_string_lossy().to_ascii_lowercase();
                if canon_lower == sys_lower || canon_lower.starts_with(&format!("{sys_lower}\\")) {
                    return true;
                }
            }
        }
    }
    false
}

/// 校验插件 ID 合法性（允许 ASCII 字母数字与 `-`/`_`，长度 1..=64，拒绝保留设备名；兼容旧版大写 ID 扫描与卸载）
pub fn is_valid_plugin_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 64
        && !is_windows_reserved_name(id)
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

fn is_lowercase_plugin_id(id: &str) -> bool {
    is_valid_plugin_id(id) && id.bytes().all(|b| !b.is_ascii_uppercase())
}

/// 获取插件根目录（%APPDATA%\xyz.byqy.flashmusic\plugins）
pub fn plugins_dir() -> Result<PathBuf, String> {
    let appdata = std::env::var_os("APPDATA")
        .filter(|v| !v.is_empty())
        .ok_or_else(|| "无法获取 APPDATA 环境变量".to_string())?;
    Ok(PathBuf::from(appdata)
        .join("xyz.byqy.flashmusic")
        .join("plugins"))
}

/// 确保插件根目录存在并返回路径
pub fn ensure_plugins_dir() -> Result<PathBuf, String> {
    let dir = plugins_dir()?;
    fs::create_dir_all(&dir).map_err(|e| format!("创建插件目录失败: {e}"))?;
    Ok(dir)
}

/// 联网缓存根目录（%LOCALAPPDATA%\xyz.byqy.flashmusic\online_cache）
pub fn online_cache_root() -> Result<PathBuf, String> {
    let local = std::env::var_os("LOCALAPPDATA")
        .filter(|v| !v.is_empty())
        .ok_or_else(|| "无法获取 LOCALAPPDATA 环境变量".to_string())?;
    Ok(PathBuf::from(local)
        .join("xyz.byqy.flashmusic")
        .join("online_cache"))
}

/// 指定插件的独立持久缓存目录（不随插件卸载删除，避免用户缓存曲目丢失）
pub fn plugin_cache_dir(plugin_id: &str) -> Result<PathBuf, String> {
    let local = std::env::var_os("LOCALAPPDATA")
        .filter(|v| !v.is_empty())
        .ok_or_else(|| "无法获取 LOCALAPPDATA 环境变量".to_string())?;
    plugin_cache_dir_in(Path::new(&local), plugin_id)
}

/// 在指定本地应用数据根目录下构造插件缓存目录（便于单测与路径逻辑复用）
fn plugin_cache_dir_in(local_app_data: &Path, plugin_id: &str) -> Result<PathBuf, String> {
    if !is_valid_plugin_id(plugin_id) {
        return Err("非法的插件 ID".to_string());
    }
    Ok(local_app_data
        .join("xyz.byqy.flashmusic")
        .join("online_cache")
        .join(plugin_id))
}

/// 确保指定插件的缓存目录存在并返回路径
pub fn ensure_plugin_cache_dir(plugin_id: &str) -> Result<PathBuf, String> {
    let dir = plugin_cache_dir(plugin_id)?;
    fs::create_dir_all(&dir).map_err(|e| format!("创建插件缓存目录失败: {e}"))?;
    Ok(dir)
}

/// 扫描指定目录下的所有合法插件包
pub fn scan_plugins_in(root: &Path) -> Vec<PluginPack> {
    let Ok(entries) = fs::read_dir(root) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for entry in entries.flatten() {
        let dir = entry.path();
        if !dir.is_dir() {
            continue;
        }
        let Some(dir_id) = dir.file_name().and_then(|n| n.to_str()).map(str::to_string) else {
            continue;
        };
        if !is_valid_plugin_id(&dir_id) {
            continue;
        }
        let manifest_path = dir.join("plugin.json");
        let Ok(raw) = fs::read_to_string(&manifest_path) else {
            continue;
        };
        let clean = raw.trim_start_matches('\u{feff}');
        let Ok(mut manifest) = serde_json::from_str::<PluginManifest>(clean) else {
            continue;
        };
        if manifest.api_version != PLUGIN_API_VERSION || manifest.name.is_empty() {
            continue;
        }
        // 插件至少应提供可执行命令或静态外观（旧 appearance / 新 themes[]）之一
        let has_static_appearance = manifest.permissions.contains(&Permission::Appearance)
            && (manifest.appearance.is_some() || !manifest.themes.is_empty());
        if manifest.command.is_empty() && !has_static_appearance {
            continue;
        }
        if !is_valid_plugin_id(&manifest.id) {
            manifest.id = dir_id.clone();
        }
        let resolved_themes = resolve_themes_for_pack(&manifest, &dir);
        out.push(PluginPack {
            id: manifest.id.clone(),
            dir,
            manifest,
            resolved_themes,
        });
    }
    out.sort_by(|a, b| a.id.cmp(&b.id));
    out
}

/// 扫描 `%APPDATA%\xyz.byqy.flashmusic\plugins\` 下的所有合法插件
pub fn scan_plugins() -> Vec<PluginPack> {
    let Ok(dir) = plugins_dir() else {
        return Vec::new();
    };
    scan_plugins_in(&dir)
}

/// 选择当前在线搜索提供者：按扫描顺序（插件目录名/ID 升序）取第一个
/// 「已启用 + `online_search == true` + 配置了可执行命令」的插件。
/// 没有可用提供者时返回 `None`，宿主所有在线搜索入口均不出现。
pub fn select_online_search_provider<'a>(
    packs: &'a [PluginPack],
    enabled_ids: &[String],
) -> Option<&'a PluginPack> {
    packs.iter().find(|p| {
        p.manifest.online_search
            && p.manifest.online_library
            && p.has_command()
            && enabled_ids.iter().any(|id| id == &p.id)
    })
}

/// 合并插件默认配置与用户已保存配置
pub fn resolve_plugin_config(
    plugin: &PluginPack,
    user_map: Option<&HashMap<String, String>>,
) -> HashMap<String, String> {
    let mut merged = HashMap::new();
    for field in &plugin.manifest.settings {
        merged.insert(field.key.clone(), field.default.clone());
    }
    if let Some(m) = user_map {
        for (k, v) in m {
            merged.insert(k.clone(), v.clone());
        }
    }
    merged
}

// ============================================================================
// 6. 安全校验工具（路径防穿越、颜色解析、歌词校验）
// ============================================================================

/// 安全解析插件目录内相对子文件路径（防 `..`、绝对路径、符号链接逃逸、扩展名与体积超限）
pub fn resolve_safe_plugin_subfile(
    plugin_dir: &Path,
    rel: &str,
    allowed_exts: &[&str],
    max_bytes: u64,
) -> Option<PathBuf> {
    let trimmed = rel.trim();
    if trimmed.is_empty() {
        return None;
    }
    let rel_path = Path::new(trimmed);
    if rel_path.is_absolute() {
        return None;
    }
    for comp in rel_path.components() {
        if matches!(
            comp,
            Component::ParentDir | Component::RootDir | Component::Prefix(_)
        ) {
            return None;
        }
    }
    let full = plugin_dir.join(rel_path);
    let canon_dir = fs::canonicalize(plugin_dir).ok()?;
    let canon_full = fs::canonicalize(&full).ok()?;
    if !canon_full.starts_with(&canon_dir) {
        return None;
    }
    let meta = fs::metadata(&canon_full).ok()?;
    if !meta.is_file() || meta.len() > max_bytes {
        return None;
    }
    let ext = canon_full
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())?;
    if !allowed_exts.iter().any(|allow| ext == *allow) {
        return None;
    }
    Some(canon_full)
}

/// 安全解析插件目录内相对图片路径（严防 `..` 路径穿越与超大位图）
pub fn resolve_safe_plugin_image(plugin_dir: &Path, rel: &str) -> Option<PathBuf> {
    resolve_safe_plugin_subfile(
        plugin_dir,
        rel,
        &["png", "jpg", "jpeg", "webp", "bmp"],
        MAX_BG_IMAGE_BYTES,
    )
}

/// 扫描期预解析插件主题：仅校验路径并保存原始 JSON，绝不解码效果图或字体
pub fn resolve_themes_for_pack(manifest: &PluginManifest, dir: &Path) -> Vec<ResolvedPluginTheme> {
    const PREVIEW_EXTS: &[&str] = &["png", "jpg", "jpeg", "webp"];
    let mut out = Vec::new();
    if !manifest.permissions.contains(&Permission::Appearance) {
        return out;
    }
    if manifest.themes.is_empty() {
        if let Some(ref appearance) = manifest.appearance {
            let kind = ThemeKind::from_patch(appearance);
            if let Ok(raw) = serde_json::to_value(appearance) {
                out.push(ResolvedPluginTheme {
                    id: "default".to_string(),
                    name: manifest.name.clone(),
                    description: manifest.description.clone(),
                    preview: PluginThemePreview::default(),
                    raw,
                    kind,
                    image_path: None,
                    image_dark_path: None,
                    image_light_path: None,
                });
            }
        }
        return out;
    }

    let default_vars: HashMap<String, String> = manifest
        .settings
        .iter()
        .map(|f| (f.key.clone(), f.default.clone()))
        .collect();
    let mut seen = std::collections::HashSet::new();
    for entry in manifest.themes.iter().take(MAX_PLUGIN_THEMES) {
        if !is_valid_plugin_id(&entry.id) || !seen.insert(entry.id.clone()) {
            eprintln!("[插件主题] 跳过非法或重复主题 ID：{}", entry.id);
            continue;
        }
        let raw = if let Some(ref appearance) = entry.appearance {
            if !appearance.is_object() {
                eprintln!("[插件主题] 主题 {} 的 appearance 不是对象", entry.id);
                continue;
            }
            appearance.clone()
        } else if let Some(ref variants) = entry.variants {
            if !variants.is_object() {
                eprintln!("[插件主题] 主题 {} 的 variants 不是对象", entry.id);
                continue;
            }
            serde_json::json!({ "variants": variants.clone() })
        } else if let Some(ref rel) = entry.file {
            let Some(path) = resolve_safe_plugin_subfile(dir, rel, &["json"], MAX_THEME_FILE_BYTES)
            else {
                eprintln!(
                    "[插件主题] 主题 {} 外部 JSON 路径非法或超限：{}",
                    entry.id, rel
                );
                continue;
            };
            let Ok(content) = fs::read_to_string(&path) else {
                eprintln!("[插件主题] 主题 {} 外部 JSON 读取失败", entry.id);
                continue;
            };
            match serde_json::from_str::<Value>(content.trim_start_matches('\u{feff}')) {
                Ok(v) => v,
                Err(err) => {
                    eprintln!("[插件主题] 主题 {} 外部 JSON 解析失败：{err}", entry.id);
                    continue;
                }
            }
        } else {
            eprintln!(
                "[插件主题] 主题 {} 缺少 appearance / variants / file 定义",
                entry.id
            );
            continue;
        };

        // 先使用 setting 默认值插值再校验外观结构，同时在 ResolvedPluginTheme.raw 中保留未插值原稿
        let validated_raw = if default_vars.is_empty() {
            raw.clone()
        } else {
            interpolate_appearance_json(&raw, &default_vars)
        };
        let kind = if let Some(vars) = validated_raw.get("variants").and_then(Value::as_object) {
            let has_dark = vars
                .get("dark")
                .and_then(|v| serde_json::from_value::<AppearancePatch>(v.clone()).ok())
                .is_some();
            let has_light = vars
                .get("light")
                .and_then(|v| serde_json::from_value::<AppearancePatch>(v.clone()).ok())
                .is_some();
            if !has_dark && !has_light {
                eprintln!("[插件主题] 主题 {} 的 variants 无有效外观定义", entry.id);
                continue;
            }
            if has_dark && has_light {
                ThemeKind::Adaptive
            } else if has_dark {
                ThemeKind::Dark
            } else {
                ThemeKind::Light
            }
        } else {
            match serde_json::from_value::<AppearancePatch>(validated_raw) {
                Ok(patch) => ThemeKind::from_patch(&patch),
                Err(err) => {
                    eprintln!("[插件主题] 主题 {} 外观定义解析失败：{err}", entry.id);
                    continue;
                }
            }
        };

        let preview_image = |rel: &Option<String>| -> Option<PathBuf> {
            rel.as_deref().and_then(|r| {
                resolve_safe_plugin_subfile(dir, r, PREVIEW_EXTS, MAX_PREVIEW_IMAGE_BYTES)
            })
        };
        out.push(ResolvedPluginTheme {
            id: entry.id.clone(),
            name: entry.name.clone(),
            description: entry.description.clone(),
            preview: entry.preview.clone(),
            raw,
            kind,
            image_path: preview_image(&entry.preview.image),
            image_dark_path: preview_image(&entry.preview.image_dark),
            image_light_path: preview_image(&entry.preview.image_light),
        });
    }
    out
}

/// 校验插件请求导入的音频文件路径必须位于任一授权目录内，且为受支持的音频格式
pub fn validate_import_audio_path(
    file_path: &str,
    allowed_roots: &[PathBuf],
) -> Result<PathBuf, String> {
    let canon_file =
        fs::canonicalize(Path::new(file_path)).map_err(|e| format!("待导入文件不存在: {e}"))?;
    if !canon_file.is_file() {
        return Err("待导入路径不是有效文件".to_string());
    }
    let in_allowed_root = allowed_roots.iter().any(|root| {
        fs::canonicalize(root)
            .map(|canon_root| canon_file.starts_with(&canon_root))
            .unwrap_or(false)
    });
    if !in_allowed_root {
        return Err("安全拦截：待导入音频路径超出插件授权目录范围".to_string());
    }
    let ext = canon_file
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_default();
    if !matches!(ext.as_str(), "mp3" | "flac" | "wav" | "m4a" | "ogg") {
        return Err(format!("不支持的音频格式: .{ext}"));
    }
    Ok(canon_file)
}

/// 校验 `pending_download` 的缓存文件必须位于该插件的宿主缓存目录内
pub fn validate_pending_download_path(canon_file: &Path, plugin_id: &str) -> Result<(), String> {
    let dir = ensure_plugin_cache_dir(plugin_id)?;
    validate_pending_download_path_in_cache(canon_file, &dir)
}

/// 校验已 canonicalize 的缓存文件路径位于给定缓存目录内
pub fn validate_pending_download_path_in_cache(
    canon_file: &Path,
    cache_dir: &Path,
) -> Result<(), String> {
    let canon_dir =
        fs::canonicalize(cache_dir).map_err(|e| format!("无法校验插件缓存目录: {e}"))?;
    if canon_file.starts_with(&canon_dir) {
        Ok(())
    } else {
        Err("安全拦截：待缓存入库的音频路径必须位于插件缓存目录内".to_string())
    }
}

/// 校验插件提交的歌词文本大小与基本合法性
pub fn validate_lyric_content(lrc: &str) -> Result<(), String> {
    if lrc.trim().is_empty() {
        return Err("歌词内容为空".to_string());
    }
    if lrc.len() > MAX_LYRIC_BYTES {
        return Err("安全拦截：歌词文本超过 2 MB 上限".to_string());
    }
    if lrc.as_bytes().contains(&0) {
        return Err("歌词文本包含非法空字节".to_string());
    }
    Ok(())
}

/// 解析 `#rrggbb` 或 `#rrggbbaa` 十六进制颜色
pub fn parse_hex_rgba(hex: &str) -> Option<(u8, u8, u8, f32)> {
    let s = hex.trim().strip_prefix('#').unwrap_or(hex.trim());
    match s.len() {
        6 => {
            let r = u8::from_str_radix(&s[0..2], 16).ok()?;
            let g = u8::from_str_radix(&s[2..4], 16).ok()?;
            let b = u8::from_str_radix(&s[4..6], 16).ok()?;
            Some((r, g, b, 1.0))
        }
        8 => {
            let r = u8::from_str_radix(&s[0..2], 16).ok()?;
            let g = u8::from_str_radix(&s[2..4], 16).ok()?;
            let b = u8::from_str_radix(&s[4..6], 16).ok()?;
            let a = u8::from_str_radix(&s[6..8], 16).ok()?;
            Some((r, g, b, a as f32 / 255.0))
        }
        _ => None,
    }
}

// ============================================================================
// 7. NDJSON 解析与安全子进程执行器
// ============================================================================

/// 单行 NDJSON 解析结果
#[derive(Debug, Clone, PartialEq)]
pub enum NdjsonLine {
    Progress {
        progress: Option<f32>,
        message: Option<String>,
    },
    Final(Result<Vec<HostEffect>, String>),
    Ignored,
}

/// 解析插件输出的单行 NDJSON
pub fn parse_ndjson_line(line: &str) -> NdjsonLine {
    let trimmed = line.trim();
    if trimmed.is_empty() {
        return NdjsonLine::Ignored;
    }
    let Ok(val) = serde_json::from_str::<Value>(trimmed) else {
        return NdjsonLine::Ignored;
    };
    if let Some(ok_flag) = val.get("ok").and_then(|v| v.as_bool()) {
        if ok_flag {
            let effects_val = val
                .get("effects")
                .cloned()
                .unwrap_or_else(|| Value::Array(Vec::new()));
            match serde_json::from_value::<Vec<HostEffect>>(effects_val) {
                Ok(effects) => NdjsonLine::Final(Ok(effects)),
                Err(e) => NdjsonLine::Final(Err(format!("解析插件 effects 失败: {e}"))),
            }
        } else {
            let err = val
                .get("error")
                .and_then(|v| v.as_str())
                .unwrap_or("插件执行失败");
            NdjsonLine::Final(Err(err.to_string()))
        }
    } else if val.get("progress").is_some() || val.get("message").is_some() {
        let progress = val
            .get("progress")
            .and_then(|v| v.as_f64())
            .map(|p| (p as f32).clamp(0.0, 1.0));
        let message = val
            .get("message")
            .and_then(|v| v.as_str())
            .map(str::to_string);
        NdjsonLine::Progress { progress, message }
    } else {
        NdjsonLine::Ignored
    }
}

/// 从完整 stdout 文本中提取最终 `effects`（主要用于测试与离线解析）
pub fn parse_final_ndjson_effects(stdout: &str) -> Result<Vec<HostEffect>, String> {
    let mut last_final: Option<Result<Vec<HostEffect>, String>> = None;
    for line in stdout.lines() {
        if let NdjsonLine::Final(res) = parse_ndjson_line(line) {
            last_final = Some(res);
        }
    }
    last_final.unwrap_or_else(|| Err("插件未返回有效的 JSON 响应".to_string()))
}

/// 解析并校验插件可执行命令路径（拦截 UNC、`C:evil.exe`、ADS、`..` 及越界软链；返回非 verbatim 路径以兼容 `.bat`/`.cmd`）
fn resolve_plugin_command(plugin_dir: &Path, program: &str) -> Result<String, String> {
    if program.starts_with(r"\\") || program.starts_with("//") {
        return Err("安全拦截：禁止从网络路径启动插件".to_string());
    }
    if program.contains(':') {
        return Err("安全拦截：插件启动路径禁止包含盘符或冒号".to_string());
    }
    let prog_path = Path::new(program);
    if prog_path
        .components()
        .any(|c| matches!(c, Component::ParentDir | Component::Prefix(_)))
    {
        return Err("安全拦截：插件启动路径禁止包含越界组件".to_string());
    }
    let has_sep = program.contains('/') || program.contains('\\');
    let candidate = plugin_dir.join(program);
    if candidate.is_file() {
        let canon_dir =
            fs::canonicalize(plugin_dir).map_err(|e| format!("无法解析插件目录: {e}"))?;
        let canon_cand =
            fs::canonicalize(&candidate).map_err(|e| format!("无法解析插件程序: {e}"))?;
        if !canon_cand.starts_with(&canon_dir) {
            return Err("安全拦截：插件可执行文件越出插件目录".to_string());
        }
        Ok(candidate.to_string_lossy().to_string())
    } else if has_sep {
        Err(format!("安全拦截：插件可执行文件不存在 ({program})"))
    } else {
        Ok(program.to_string())
    }
}

/// 执行一次插件子进程调用，支持流式进度回传、stdout 字节上限与超时强杀
async fn run_plugin_process(
    plugin: &PluginPack,
    request: &PluginRequest,
    timeout_ms: u64,
    progress_tx: Option<(u64, UnboundedSender<PluginStreamEvent>)>,
) -> Result<Vec<HostEffect>, String> {
    let (program, args) = plugin
        .manifest
        .command
        .split_first()
        .ok_or_else(|| "该插件为纯声明式插件，未配置可执行命令".to_string())?;

    let resolved_program = resolve_plugin_command(&plugin.dir, program)?;

    let mut cmd = Command::new(&resolved_program);
    cmd.env_clear();
    const ALLOWED_ENV_VARS: &[&str] = &[
        "SYSTEMROOT",
        "SYSTEMDRIVE",
        "WINDIR",
        "PATH",
        "PATHEXT",
        "COMSPEC",
        "TEMP",
        "TMP",
        "USERPROFILE",
        "APPDATA",
        "LOCALAPPDATA",
        "HOMEDRIVE",
        "HOMEPATH",
        "HOME",
        "PROGRAMDATA",
        "PROGRAMFILES",
        "PROGRAMFILES(X86)",
        "COMMONPROGRAMFILES",
        "PROCESSOR_ARCHITECTURE",
        "NUMBER_OF_PROCESSORS",
        "OS",
        "HTTP_PROXY",
        "HTTPS_PROXY",
        "ALL_PROXY",
        "NO_PROXY",
        "PYTHONUTF8",
        "PYTHONIOENCODING",
        "SSL_CERT_FILE",
        "SSL_CERT_DIR",
        "REQUESTS_CA_BUNDLE",
        "NODE_EXTRA_CA_CERTS",
    ];
    for (key, val) in std::env::vars_os() {
        if let Some(k) = key.to_str() {
            if ALLOWED_ENV_VARS
                .iter()
                .any(|allowed| k.eq_ignore_ascii_case(allowed))
            {
                cmd.env(key, val);
            }
        }
    }
    cmd.args(args)
        .current_dir(&plugin.dir)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true);
    #[cfg(target_os = "windows")]
    cmd.creation_flags(CREATE_NO_WINDOW);

    let mut child = cmd
        .spawn()
        .map_err(|e| format!("启动插件进程失败 ({resolved_program}): {e}"))?;

    let req_line =
        serde_json::to_string(request).map_err(|e| format!("序列化插件请求失败: {e}"))?;

    let stdin_opt = child.stdin.take();
    let stdout = child
        .stdout
        .take()
        .ok_or_else(|| "无法读取插件 stdout".to_string())?;

    let plugin_id = plugin.id.clone();
    let io_fut = async move {
        let write_fut = async move {
            if let Some(mut stdin) = stdin_opt {
                let _ = stdin.write_all(req_line.as_bytes()).await;
                let _ = stdin.write_all(b"\n").await;
                let _ = stdin.shutdown().await;
            }
        };
        let read_fut = async move {
            let bounded = tokio::io::AsyncReadExt::take(stdout, (MAX_STDOUT_BYTES + 1) as u64);
            let mut reader = BufReader::new(bounded);
            let mut line_buf = Vec::new();
            let mut total_bytes: usize = 0;
            let mut last_final: Option<Result<Vec<HostEffect>, String>> = None;

            loop {
                line_buf.clear();
                let n = match reader.read_until(b'\n', &mut line_buf).await {
                    Ok(0) => break,
                    Ok(n) => n,
                    Err(_) => break,
                };
                total_bytes = total_bytes.saturating_add(n);
                if total_bytes > MAX_STDOUT_BYTES {
                    drop(reader);
                    return Err("安全拦截：插件输出超过 4 MB 上限".to_string());
                }
                let line_str = String::from_utf8_lossy(&line_buf);
                let line = line_str.trim_end_matches(['\r', '\n']);
                match parse_ndjson_line(line) {
                    NdjsonLine::Progress { progress, message } => {
                        if let Some((request_id, ref tx)) = progress_tx {
                            let _ = tx.send(PluginStreamEvent::Progress {
                                request_id,
                                plugin_id: plugin_id.clone(),
                                progress,
                                message,
                            });
                            crate::win::notify_background_wake();
                        }
                    }
                    NdjsonLine::Final(res) => {
                        last_final = Some(res);
                    }
                    NdjsonLine::Ignored => {}
                }
            }
            drop(reader);
            Ok(last_final)
        };
        let writer_handle = tokio::spawn(write_fut);
        let read_res = read_fut.await;
        writer_handle.abort();
        match read_res {
            Ok(last_final) => {
                let _ = child.wait().await;
                last_final.unwrap_or_else(|| Err("插件未返回有效的 JSON 响应".to_string()))
            }
            Err(err) => {
                let _ = child.kill().await;
                Err(err)
            }
        }
    };

    let clamped_timeout = timeout_ms.clamp(MIN_TIMEOUT_MS, MAX_TIMEOUT_MS);
    let effects = tokio::time::timeout(Duration::from_millis(clamped_timeout), io_fut)
        .await
        .map_err(|_| format!("插件响应超时（>{}s）", clamped_timeout / 1000))??;

    // 统一在返回前逐条校验插件权限，严防越权指令进入宿主调度器
    for eff in &effects {
        plugin.check_effect_permission(eff)?;
    }
    Ok(effects)
}

/// 前台交互调用（`slot_click` / `ui_action`）：流式向 `tx` 推送 `Progress` 与 `Finished`
pub async fn invoke_plugin_streaming(
    request_id: u64,
    plugin: PluginPack,
    request: PluginRequest,
    tx: UnboundedSender<PluginStreamEvent>,
) {
    let timeout_ms = plugin.effective_timeout_ms();
    let plugin_id = plugin.id.clone();
    let result = run_plugin_process(
        &plugin,
        &request,
        timeout_ms,
        Some((request_id, tx.clone())),
    )
    .await;
    let _ = tx.send(PluginStreamEvent::Finished {
        request_id,
        plugin_id,
        result,
    });
    crate::win::notify_background_wake();
}

/// 后台钩子调用（`on_startup` / `on_enable` / `on_disable` / 播放事件）：超时收紧至 <= 5 秒
pub async fn invoke_plugin_hook(
    plugin: PluginPack,
    request: PluginRequest,
) -> Result<Vec<HostEffect>, String> {
    let timeout_ms = plugin.effective_timeout_ms().min(HOOK_MAX_TIMEOUT_MS);
    run_plugin_process(&plugin, &request, timeout_ms, None).await
}

/// 可取消的后台钩子流式调用：完成后通过 `tx` 推送 `PluginStreamEvent::HookFinished`
pub async fn invoke_plugin_hook_streaming(
    hook_seq: u64,
    plugin: PluginPack,
    hook: PluginHook,
    request: PluginRequest,
    tx: UnboundedSender<PluginStreamEvent>,
) {
    let plugin_id = plugin.id.clone();
    let result = invoke_plugin_hook(plugin, request).await;
    let _ = tx.send(PluginStreamEvent::HookFinished {
        hook_seq,
        plugin_id,
        hook,
        result,
    });
    crate::win::notify_background_wake();
}

// ============================================================================
// 8. 压缩包安全解压安装与卸载（仅限 .fmplugin）
// ============================================================================

/// 插件压缩包安装/升级结果
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PluginInstallResult {
    pub plugin_id: String,
    pub plugin_name: LocalizedText,
    pub upgraded: bool,
}

/// 校验并安全归一化压缩包条目相对路径（严防 `..` 路径穿越、绝对路径、NTFS ADS 与保留设备名）
fn sanitize_archive_rel_path(raw: &str) -> Result<PathBuf, String> {
    const INVALID_SEG_CHARS: [char; 7] = [':', '*', '?', '"', '<', '>', '|'];
    let normalized = raw.replace('\\', "/");
    let path = Path::new(&normalized);
    if path.is_absolute() {
        return Err(format!("安全拦截：压缩包包含绝对路径 ({raw})"));
    }
    let mut clean = PathBuf::new();
    for comp in path.components() {
        match comp {
            Component::Normal(seg) => {
                let s = seg
                    .to_str()
                    .ok_or_else(|| format!("安全拦截：压缩包包含非法编码路径 ({raw})"))?;
                if s.is_empty()
                    || s.ends_with('.')
                    || s.ends_with(' ')
                    || s.chars()
                        .any(|c| INVALID_SEG_CHARS.contains(&c) || c.is_control())
                    || is_windows_reserved_name(s)
                {
                    return Err(format!(
                        "安全拦截：压缩包包含非法文件名或保留设备名 ({raw})"
                    ));
                }
                clean.push(seg);
            }
            Component::CurDir => {}
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => {
                return Err(format!("安全拦截：压缩包包含非法越界路径 ({raw})"));
            }
        }
    }
    Ok(clean)
}

/// 从 `.fmplugin` 插件包（ZIP 封装）安全安装或覆盖升级插件到指定根目录
///
/// 兼容两种打包层级：
/// 1. 压缩包根目录直接包含 `plugin.json`
/// 2. 压缩包内包含唯一顶层目录 `<dir>/plugin.json`
pub fn install_plugin_archive(
    zip_path: &Path,
    plugins_root: &Path,
) -> Result<PluginInstallResult, String> {
    install_plugin_archive_with_expected_id(zip_path, plugins_root, None)
}

/// 同 `install_plugin_archive`，可选校验解压后的 `plugin_id` 必须与 `expected_id` 一致
pub fn install_plugin_archive_with_expected_id(
    zip_path: &Path,
    plugins_root: &Path,
    expected_id: Option<&str>,
) -> Result<PluginInstallResult, String> {
    let is_fmplugin = zip_path
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("fmplugin"));
    if !is_fmplugin {
        return Err("仅支持导入 .fmplugin 格式的插件包".to_string());
    }

    let file = fs::File::open(zip_path).map_err(|e| format!("无法打开插件包: {e}"))?;
    let mut archive =
        zip::ZipArchive::new(file).map_err(|e| format!("无效的 .fmplugin 插件包: {e}"))?;

    if archive.is_empty() {
        return Err("插件压缩包为空".to_string());
    }
    if archive.len() > MAX_ARCHIVE_ENTRIES {
        return Err(format!(
            "安全拦截：插件压缩包条目数超过 {MAX_ARCHIVE_ENTRIES} 上限"
        ));
    }

    // 1. 第一遍扫描：校验全部路径合法性、查找 plugin.json 与可选顶层目录前缀
    let mut manifest_candidates: Vec<(usize, Option<String>)> = Vec::new();
    for i in 0..archive.len() {
        let entry = archive
            .by_index(i)
            .map_err(|e| format!("读取压缩包条目失败: {e}"))?;
        let rel = sanitize_archive_rel_path(entry.name())?;
        if entry.is_dir() {
            continue;
        }
        let comps: Vec<String> = rel
            .components()
            .filter_map(|c| match c {
                Component::Normal(s) => s.to_str().map(str::to_string),
                _ => None,
            })
            .collect();
        if comps.len() == 1 && comps[0].eq_ignore_ascii_case("plugin.json") {
            manifest_candidates.push((i, None));
        } else if comps.len() == 2 && comps[1].eq_ignore_ascii_case("plugin.json") {
            manifest_candidates.push((i, Some(comps[0].clone())));
        }
    }

    if manifest_candidates.is_empty() {
        return Err("压缩包内未找到有效的 plugin.json（需位于根目录或单层子目录内）".to_string());
    }
    // 若根目录已有 plugin.json 则优先采用，否则要求仅存在一个单层目录 plugin.json
    let (manifest_idx, root_prefix) =
        if let Some(root_entry) = manifest_candidates.iter().find(|(_, p)| p.is_none()) {
            (root_entry.0, None)
        } else if manifest_candidates.len() == 1 {
            manifest_candidates[0].clone()
        } else {
            return Err("压缩包包含多个插件清单，请每次仅导入单个插件包".to_string());
        };

    // 2. 读取并严格校验 plugin.json（使用 take 限制实际解压字节数，防止伪造 header.size 的 Zip Bomb）
    let mut manifest: PluginManifest = {
        let entry = archive
            .by_index(manifest_idx)
            .map_err(|e| format!("读取 plugin.json 失败: {e}"))?;
        let mut bytes = Vec::new();
        entry
            .take(1024 * 1024 + 1)
            .read_to_end(&mut bytes)
            .map_err(|e| format!("读取 plugin.json 失败: {e}"))?;
        if bytes.len() > 1024 * 1024 {
            return Err("plugin.json 体积超过 1 MB 上限".to_string());
        }
        let raw = String::from_utf8(bytes)
            .map_err(|e| format!("plugin.json 不是有效的 UTF-8 文本: {e}"))?;
        let clean = raw.trim_start_matches('\u{feff}');
        serde_json::from_str::<PluginManifest>(clean)
            .map_err(|e| format!("解析 plugin.json 失败: {e}"))?
    };

    if manifest.api_version != PLUGIN_API_VERSION {
        return Err(format!(
            "不兼容的插件协议版本 api_version={}（当前支持 {}）",
            manifest.api_version, PLUGIN_API_VERSION
        ));
    }
    if manifest.name.is_empty() {
        return Err("plugin.json 缺少有效的 name 字段".to_string());
    }
    let has_static_appearance = manifest.permissions.contains(&Permission::Appearance)
        && (manifest.appearance.is_some() || !manifest.themes.is_empty());
    if manifest.command.is_empty() && !has_static_appearance {
        return Err("无效插件：需配置 command 或声明 appearance / themes 静态外观".to_string());
    }

    // 确定合法 plugin_id（清单 id -> 顶层目录名 -> 压缩包文件名 stem）
    let fallback_id = root_prefix.clone().or_else(|| {
        zip_path
            .file_stem()
            .and_then(|s| s.to_str())
            .map(str::to_string)
    });
    let plugin_id = if is_lowercase_plugin_id(&manifest.id) {
        manifest.id.clone()
    } else if let Some(fb) = fallback_id.filter(|id| is_lowercase_plugin_id(id)) {
        manifest.id = fb.clone();
        fb
    } else {
        return Err("plugin.json 缺少合法的 id（仅允许小写 ASCII 字母数字与 - / _）".to_string());
    };
    if let Some(exp) = expected_id {
        if plugin_id != exp {
            return Err(format!(
                "安全拦截：插件包 ID ({plugin_id}) 与预期预制插件 ({exp}) 不一致"
            ));
        }
    }

    // 3. 安全解压至临时 staging 目录（实时累计解压字节数，严防 Zip Bomb）
    fs::create_dir_all(plugins_root).map_err(|e| format!("创建插件根目录失败: {e}"))?;
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let staging_dir = plugins_root.join(format!(".staging-{plugin_id}-{nanos}"));
    fs::create_dir_all(&staging_dir).map_err(|e| format!("创建临时解压目录失败: {e}"))?;

    let extract_res = (|| -> Result<(), String> {
        let mut total_written: u64 = 0;
        let mut buf = [0u8; 8192];

        for i in 0..archive.len() {
            let mut entry = archive
                .by_index(i)
                .map_err(|e| format!("读取压缩包条目失败: {e}"))?;
            let rel = sanitize_archive_rel_path(entry.name())?;
            let stripped = match root_prefix.as_deref() {
                Some(prefix) => match rel.strip_prefix(prefix) {
                    Ok(sub) => sub.to_path_buf(),
                    Err(_) => continue,
                },
                None => rel,
            };
            if stripped.as_os_str().is_empty() {
                continue;
            }
            let out_path = staging_dir.join(&stripped);
            if entry.is_dir() {
                fs::create_dir_all(&out_path).map_err(|e| format!("创建插件子目录失败: {e}"))?;
                continue;
            }
            if let Some(parent) = out_path.parent() {
                fs::create_dir_all(parent).map_err(|e| format!("创建插件父目录失败: {e}"))?;
            }
            let mut out_file =
                fs::File::create(&out_path).map_err(|e| format!("写入插件文件失败: {e}"))?;
            loop {
                let n = entry
                    .read(&mut buf)
                    .map_err(|e| format!("解压插件文件失败: {e}"))?;
                if n == 0 {
                    break;
                }
                total_written = total_written.saturating_add(n as u64);
                if total_written > MAX_ARCHIVE_UNCOMPRESSED_BYTES {
                    return Err("安全拦截：插件解压总体积超过 100 MB 上限".to_string());
                }
                io::Write::write_all(&mut out_file, &buf[..n])
                    .map_err(|e| format!("写入解压数据失败: {e}"))?;
            }
        }
        Ok(())
    })();

    if let Err(err) = extract_res {
        let _ = fs::remove_dir_all(&staging_dir);
        return Err(err);
    }

    // 4. 原子替换目标目录（覆盖升级时先备份原目录，失败自动回滚）
    let target_dir = plugins_root.join(&plugin_id);
    let upgraded = target_dir.exists();
    let backup_dir = plugins_root.join(format!(".backup-{plugin_id}-{nanos}"));

    if upgraded {
        if let Err(e) = fs::rename(&target_dir, &backup_dir) {
            let _ = fs::remove_dir_all(&staging_dir);
            return Err(format!("无法替换现有插件目录（可能文件正被占用）: {e}"));
        }
    }

    if let Err(e) = fs::rename(&staging_dir, &target_dir) {
        let _ = fs::remove_dir_all(&staging_dir);
        if upgraded {
            let _ = fs::rename(&backup_dir, &target_dir);
        }
        return Err(format!("安装插件目录失败: {e}"));
    }

    if upgraded {
        let _ = fs::remove_dir_all(&backup_dir);
    }

    Ok(PluginInstallResult {
        plugin_id,
        plugin_name: manifest.name,
        upgraded,
    })
}

/// 安装 `.fmplugin` 插件包到默认 `%APPDATA%\xyz.byqy.flashmusic\plugins\` 目录
pub fn install_plugin_from_zip(zip_path: &Path) -> Result<PluginInstallResult, String> {
    install_plugin_from_zip_with_expected_id(zip_path, None)
}

/// 同 `install_plugin_from_zip`，可选校验插件 ID 必须匹配 `expected_id`
pub fn install_plugin_from_zip_with_expected_id(
    zip_path: &Path,
    expected_id: Option<&str>,
) -> Result<PluginInstallResult, String> {
    let root = ensure_plugins_dir()?;
    install_plugin_archive_with_expected_id(zip_path, &root, expected_id)
}

/// 从指定插件根目录卸载插件
pub fn uninstall_plugin_in(plugins_root: &Path, plugin_id: &str) -> Result<(), String> {
    if !is_valid_plugin_id(plugin_id) {
        return Err("非法的插件 ID".to_string());
    }
    let dir = plugins_root.join(plugin_id);
    if dir.exists() {
        fs::remove_dir_all(&dir).map_err(|e| format!("卸载插件失败: {e}"))?;
    }
    Ok(())
}

/// 从默认插件目录卸载插件
pub fn uninstall_plugin(plugin_id: &str) -> Result<(), String> {
    let root = plugins_dir()?;
    uninstall_plugin_in(&root, plugin_id)
}

// ============================================================================
// 8.5 官方预制 / 推荐插件目录（在线按需下载，不随主安装包捆绑）
// ============================================================================

/// 预制推荐插件元信息（支持一键下载安装与 GitHub Releases 检查更新）
#[derive(Debug, Clone, Copy)]
pub struct PresetPlugin {
    pub id: &'static str,
    pub repo_owner: &'static str,
    pub repo_name: &'static str,
    /// 免限流 302 回退时拼接 `.fmplugin` 资产文件名的模板（`{version}` 替换为去 `v` 版本号）
    pub asset_template: &'static str,
    pub author: &'static str,
    pub name_zh: &'static str,
    pub name_en: &'static str,
    pub name_ru: &'static str,
    pub desc_zh: &'static str,
    pub desc_en: &'static str,
    pub desc_ru: &'static str,
}

impl PresetPlugin {
    pub fn name(&self, lang: &str) -> &'static str {
        match lang {
            "en" => self.name_en,
            "ru" => self.name_ru,
            _ => self.name_zh,
        }
    }

    pub fn description(&self, lang: &str) -> &'static str {
        match lang {
            "en" => self.desc_en,
            "ru" => self.desc_ru,
            _ => self.desc_zh,
        }
    }

    pub fn repo_url(&self) -> String {
        format!("https://github.com/{}/{}", self.repo_owner, self.repo_name)
    }
}

/// 内置官方推荐插件列表
pub const PRESET_PLUGINS: &[PresetPlugin] = &[PresetPlugin {
    id: "fmp-lrc",
    repo_owner: "byqy",
    repo_name: "fmp-lrc",
    asset_template: "fmp-lrc-v{version}-windows-x64.fmplugin",
    author: "byqy",
    name_zh: "多源歌词 (LRCLIB / 网易云 / 酷狗)",
    name_en: "Multi-Source Lyrics (LRCLIB / NetEase / Kugou)",
    name_ru: "Мульти-источник текстов (LRCLIB / NetEase / Kugou)",
    desc_zh: "聚合 LRCLIB、网易云、酷狗多平台歌词源，支持缺失歌词自动下载与手动搜索更换",
    desc_en: "Aggregates LRCLIB, NetEase, and Kugou lyrics with auto-download and manual search",
    desc_ru: "Агрегирует тексты из LRCLIB, NetEase и Kugou с автозагрузкой и ручным поиском",
}];

/// 按插件 ID 查询预制插件定义
pub fn find_preset_plugin(id: &str) -> Option<&'static PresetPlugin> {
    PRESET_PLUGINS.iter().find(|p| p.id == id)
}

// ============================================================================
// 9. 单元测试
// ============================================================================

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn unique_temp_dir(prefix: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("{prefix}-{nanos}"));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn valid_plugin_id_checks() {
        assert!(is_valid_plugin_id("aurora-night"));
        assert!(is_valid_plugin_id("my_plugin_01"));
        assert!(is_valid_plugin_id("my_Plugin_01"));
        assert!(is_lowercase_plugin_id("my_plugin_01"));
        assert!(!is_lowercase_plugin_id("my_Plugin_01"));
        assert!(!is_valid_plugin_id("con"));
        assert!(!is_valid_plugin_id("nul"));
        assert!(!is_valid_plugin_id(""));
        assert!(!is_valid_plugin_id("../escape"));
        assert!(!is_valid_plugin_id("bad space"));
        assert!(!is_valid_plugin_id(&"a".repeat(65)));
    }

    #[test]
    fn parse_hex_rgba_supports_6_and_8_digits() {
        assert_eq!(parse_hex_rgba("#8b5cf6"), Some((139, 92, 246, 1.0)));
        let rgba = parse_hex_rgba("#0d0f1880").unwrap();
        assert_eq!((rgba.0, rgba.1, rgba.2), (13, 15, 24));
        assert!((rgba.3 - (128.0 / 255.0)).abs() < 0.01);
        assert_eq!(parse_hex_rgba("invalid"), None);
    }

    #[test]
    fn scan_plugins_loads_static_appearance_and_interactive_plugins() {
        let root = unique_temp_dir("fm-plugin-scan");

        // 1. 纯声明式外观插件（无 command）
        let theme_dir = root.join("aurora-night");
        fs::create_dir_all(&theme_dir).unwrap();
        fs::write(theme_dir.join("bg.png"), [0u8; 32]).unwrap();
        fs::write(
            theme_dir.join("plugin.json"),
            r##"{
                "api_version": 1,
                "name": "极光夜空",
                "permissions": ["appearance"],
                "appearance": {
                    "base": "dark",
                    "accent": "#22d3ee",
                    "background": {
                        "type": "image",
                        "image": "bg.png",
                        "fit": "cover",
                        "opacity": 0.9,
                        "scrim": "#0d0f1899"
                    }
                }
            }"##,
        )
        .unwrap();

        // 2. 交互式插件（有 command + slots + hooks）
        let tool_dir = root.join("sample-tool");
        fs::create_dir_all(&tool_dir).unwrap();
        fs::write(
            tool_dir.join("plugin.json"),
            r#"{
                "api_version": 1,
                "id": "sample-tool",
                "name": "通用工具",
                "permissions": ["ui.modal", "ui.toast", "events.playback"],
                "command": ["python", "main.py"],
                "slots": [
                    { "id": "open", "mount": "titlebar.action", "label": "工具" }
                ],
                "hooks": ["on_startup", "on_track_change"]
            }"#,
        )
        .unwrap();

        // 3. 不兼容版本插件（应跳过）
        let bad_dir = root.join("future-plugin");
        fs::create_dir_all(&bad_dir).unwrap();
        fs::write(
            bad_dir.join("plugin.json"),
            r#"{ "api_version": 99, "name": "未来插件", "command": ["echo"] }"#,
        )
        .unwrap();

        // 4. 既无 command 也无 appearance 权限的空壳插件（应跳过）
        let empty_dir = root.join("empty-plugin");
        fs::create_dir_all(&empty_dir).unwrap();
        fs::write(
            empty_dir.join("plugin.json"),
            r#"{ "api_version": 1, "name": "空壳" }"#,
        )
        .unwrap();

        let packs = scan_plugins_in(&root);
        assert_eq!(packs.len(), 2);

        let aurora = packs.iter().find(|p| p.id == "aurora-night").unwrap();
        assert!(!aurora.has_command());
        let patch = aurora.static_appearance().unwrap();
        assert!(patch.resolved_bg_image(&aurora.dir).is_some());
        assert!(resolve_safe_plugin_image(&aurora.dir, "../secret.png").is_none());

        let tool = packs.iter().find(|p| p.id == "sample-tool").unwrap();
        assert!(tool.has_command());
        assert!(tool.has_hook(PluginHook::OnStartup));
        assert!(tool.has_hook(PluginHook::OnTrackChange));
        assert_eq!(tool.manifest.slots.len(), 1);

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn permission_check_blocks_undeclared_effects() {
        let pack = PluginPack {
            id: "demo".to_string(),
            dir: PathBuf::from("."),
            manifest: PluginManifest {
                api_version: 1,
                id: "demo".to_string(),
                name: LocalizedText::from("Demo"),
                version: "1.0.0".to_string(),
                author: None,
                description: None,
                permissions: vec![Permission::UiToast],
                command: vec!["python".to_string(), "main.py".to_string()],
                timeout_ms: DEFAULT_TIMEOUT_MS,
                slots: Vec::new(),
                hooks: Vec::new(),
                settings: Vec::new(),
                appearance: None,
                themes: Vec::new(),
                online_search: false,
                online_library: false,
            },
            resolved_themes: Vec::new(),
        };

        assert!(pack
            .check_effect_permission(&HostEffect::UiToast {
                message: "ok".to_string(),
                level: None,
            })
            .is_ok());

        let err = pack
            .check_effect_permission(&HostEffect::LibraryImportFile {
                file_path: "a.mp3".to_string(),
                auto_play: false,
                reveal: false,
                pending_download: false,
                source_item_id: None,
                replaces_path: None,
            })
            .unwrap_err();
        assert!(err.contains("library.import"));

        // 试听相关指令均要求 player.control 权限
        let preview_err = pack
            .check_effect_permission(&HostEffect::PlayerPreviewFile {
                file_path: "a.mp3".to_string(),
            })
            .unwrap_err();
        assert!(preview_err.contains("player.control"));
        let stop_err = pack
            .check_effect_permission(&HostEffect::PlayerPreviewStop)
            .unwrap_err();
        assert!(stop_err.contains("player.control"));
    }

    #[test]
    fn list_actions_and_reveal_and_preview_effect_schemas_parse() {
        // 列表项 actions 省略时默认为空，保持旧单按钮 schema 完全兼容
        let legacy: ListItemSchema = serde_json::from_str(
            r#"{ "id": "a", "title": "旧列表项", "action_label": "应用", "action_id": "apply" }"#,
        )
        .unwrap();
        assert!(legacy.actions.is_empty());
        assert_eq!(legacy.action_id.as_deref(), Some("apply"));

        // 多动作列表项按声明顺序解析并保留按钮样式/禁用字段
        let multi: ListItemSchema = serde_json::from_str(
            r#"{
                "id": "item-1",
                "title": "候选歌曲",
                "actions": [
                    { "id": "preview", "label": "试听", "style": "secondary" },
                    { "id": "download_play", "label": "下载并播放", "style": "primary", "disabled": true }
                ]
            }"#,
        )
        .unwrap();
        assert_eq!(multi.actions.len(), 2);
        assert_eq!(multi.actions[0].id, "preview");
        assert_eq!(multi.actions[0].label, "试听");
        assert!(!multi.actions[0].disabled);
        assert_eq!(multi.actions[1].id, "download_play");
        assert_eq!(multi.actions[1].style.as_deref(), Some("primary"));
        assert!(multi.actions[1].disabled);

        // library.import_file 的 reveal 省略时默认 false，旧插件行为不变
        let effects = parse_final_ndjson_effects(
            r#"{"ok":true,"effects":[{"type":"library.import_file","file_path":"D:\\M\\a.mp3","auto_play":true}]}"#,
        )
        .unwrap();
        assert_eq!(
            effects,
            vec![HostEffect::LibraryImportFile {
                file_path: "D:\\M\\a.mp3".to_string(),
                auto_play: true,
                reveal: false,
                pending_download: false,
                source_item_id: None,
                replaces_path: None,
            }]
        );

        // reveal 与试听指令按契约协议解析
        let effects = parse_final_ndjson_effects(
            r#"{"ok":true,"effects":[{"type":"library.import_file","file_path":"D:\\M\\a.mp3","auto_play":true,"reveal":true},{"type":"player.preview_file","file_path":"D:\\M\\a.mp3"},{"type":"player.preview_stop"}]}"#,
        )
        .unwrap();
        assert_eq!(
            effects,
            vec![
                HostEffect::LibraryImportFile {
                    file_path: "D:\\M\\a.mp3".to_string(),
                    auto_play: true,
                    reveal: true,
                    pending_download: false,
                    source_item_id: None,
                    replaces_path: None,
                },
                HostEffect::PlayerPreviewFile {
                    file_path: "D:\\M\\a.mp3".to_string(),
                },
                HostEffect::PlayerPreviewStop,
            ]
        );
        // 两条试听指令所需权限均为 player.control
        assert_eq!(effects[1].required_permission(), Permission::PlayerControl);
        assert_eq!(effects[2].required_permission(), Permission::PlayerControl);
    }

    #[test]
    fn validate_import_audio_path_blocks_outside_and_bad_ext() {
        let root = unique_temp_dir("fm-plugin-import");
        let allowed = root.join("music");
        let outside = root.join("outside");
        fs::create_dir_all(&allowed).unwrap();
        fs::create_dir_all(&outside).unwrap();

        let good_mp3 = allowed.join("song.mp3");
        let bad_exe = allowed.join("evil.exe");
        let escape_mp3 = outside.join("other.mp3");
        fs::write(&good_mp3, [0u8; 16]).unwrap();
        fs::write(&bad_exe, [0u8; 16]).unwrap();
        fs::write(&escape_mp3, [0u8; 16]).unwrap();

        assert!(validate_import_audio_path(
            good_mp3.to_str().unwrap(),
            std::slice::from_ref(&allowed)
        )
        .is_ok());
        assert!(validate_import_audio_path(
            bad_exe.to_str().unwrap(),
            std::slice::from_ref(&allowed)
        )
        .is_err());
        assert!(validate_import_audio_path(
            escape_mp3.to_str().unwrap(),
            std::slice::from_ref(&allowed)
        )
        .is_err());

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn preview_reuses_import_root_and_format_validation() {
        let root = unique_temp_dir("fm-plugin-preview");
        let plugin_dir = root.join("plugin");
        let config_dir = root.join("downloads");
        let watched_dir = root.join("watched");
        let outside_dir = root.join("outside");
        for dir in [&plugin_dir, &config_dir, &watched_dir, &outside_dir] {
            fs::create_dir_all(dir).unwrap();
        }

        // 插件目录、dir 类型配置目录、宿主监控目录各放一个受支持音频文件
        let in_plugin = plugin_dir.join("a.flac");
        let in_config = config_dir.join("b.mp3");
        let in_watched = watched_dir.join("c.ogg");
        let outside = outside_dir.join("d.wav");
        let bad_ext = plugin_dir.join("e.exe");
        for file in [&in_plugin, &in_config, &in_watched, &outside, &bad_ext] {
            fs::write(file, [0u8; 16]).unwrap();
        }

        let pack = PluginPack {
            id: "downloader".to_string(),
            dir: plugin_dir.clone(),
            manifest: PluginManifest {
                api_version: 1,
                id: "downloader".to_string(),
                name: LocalizedText::from("下载器"),
                version: "1.0.0".to_string(),
                author: None,
                description: None,
                permissions: vec![Permission::PlayerControl],
                command: vec!["tool.exe".to_string()],
                timeout_ms: DEFAULT_TIMEOUT_MS,
                slots: Vec::new(),
                hooks: Vec::new(),
                settings: vec![PluginSettingField {
                    key: "save_dir".to_string(),
                    label: LocalizedText::from("保存目录"),
                    field_type: "dir".to_string(),
                    options: Vec::new(),
                    option_labels: HashMap::new(),
                    default: String::new(),
                    min: None,
                    max: None,
                    step: None,
                }],
                appearance: None,
                themes: Vec::new(),
                online_search: false,
                online_library: false,
            },
            resolved_themes: Vec::new(),
        };
        let mut config = HashMap::new();
        config.insert(
            "save_dir".to_string(),
            config_dir.to_string_lossy().to_string(),
        );
        let watched = vec![watched_dir.to_string_lossy().to_string()];
        let roots = pack.allowed_import_roots(&config, &watched);

        // 三个授权根目录内均允许试听
        assert!(validate_import_audio_path(in_plugin.to_str().unwrap(), &roots).is_ok());
        assert!(validate_import_audio_path(in_config.to_str().unwrap(), &roots).is_ok());
        assert!(validate_import_audio_path(in_watched.to_str().unwrap(), &roots).is_ok());
        // 越界路径与非音频扩展名必须被拒绝
        assert!(validate_import_audio_path(outside.to_str().unwrap(), &roots).is_err());
        assert!(validate_import_audio_path(bad_ext.to_str().unwrap(), &roots).is_err());

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn parse_ndjson_handles_progress_effects_and_errors() {
        let stdout = r#"
{"progress": 0.25, "message": "准备中"}
{"progress": 0.80, "message": "处理中"}
{"ok": true, "effects": [{"type": "ui.toast", "message": "完成", "level": "success"}, {"type": "player.pause"}]}
"#;
        let effects = parse_final_ndjson_effects(stdout).unwrap();
        assert_eq!(effects.len(), 2);
        assert!(matches!(effects[0], HostEffect::UiToast { .. }));
        assert!(matches!(effects[1], HostEffect::PlayerPause));

        let err_out = r#"{"ok": false, "error": "网络超时"}"#;
        assert_eq!(parse_final_ndjson_effects(err_out).unwrap_err(), "网络超时");

        let missing_final = r#"{"progress": 0.5, "message": "only progress"}"#;
        assert!(parse_final_ndjson_effects(missing_final).is_err());
    }

    #[test]
    fn validate_lyric_content_rejects_empty_and_oversize() {
        assert!(validate_lyric_content("   ").is_err());
        assert!(validate_lyric_content("[00:00.00]hello").is_ok());
        assert!(validate_lyric_content("abc\0def").is_err());
        let huge = "a".repeat(MAX_LYRIC_BYTES + 1);
        assert!(validate_lyric_content(&huge).is_err());
    }

    #[test]
    fn bundled_example_plugins_scan_cleanly() {
        let examples_root = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("docs")
            .join("examples");
        let packs = scan_plugins_in(&examples_root);
        assert_eq!(packs.len(), 2);

        let aurora = packs.iter().find(|p| p.id == "aurora-night").unwrap();
        assert!(!aurora.has_command());
        assert!(aurora.has_themes());
        assert_eq!(aurora.resolved_themes.len(), 4);
        assert!(aurora.static_appearance().is_none());

        let sample = packs.iter().find(|p| p.id == "sample-python-tool").unwrap();
        assert!(sample.has_command());
        assert_eq!(sample.manifest.slots.len(), 3);
        assert!(sample.has_permission(Permission::UiModal));
        assert!(sample.has_permission(Permission::LyricsWrite));
    }

    fn write_test_zip(path: &Path, files: &[(&str, &[u8])]) {
        let file = fs::File::create(path).unwrap();
        let mut writer = zip::ZipWriter::new(file);
        let opts = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Deflated);
        for (name, data) in files {
            writer.start_file(*name, opts).unwrap();
            io::Write::write_all(&mut writer, data).unwrap();
        }
        writer.finish().unwrap();
    }

    #[test]
    fn install_archive_supports_flat_nested_upgrade_and_uninstall() {
        let root = unique_temp_dir("fm-plugin-zip");
        let plugins_root = root.join("plugins");

        // 1. 根目录直接放 plugin.json（纯声明式插件）
        let flat_pkg = root.join("flat.fmplugin");
        write_test_zip(
            &flat_pkg,
            &[(
                "plugin.json",
                br#"{"api_version":1,"id":"flat-theme","name":"Flat Theme","permissions":["appearance"],"appearance":{"base":"dark"}}"#,
            )],
        );
        let res1 = install_plugin_archive(&flat_pkg, &plugins_root).unwrap();
        assert_eq!(res1.plugin_id, "flat-theme");
        assert!(!res1.upgraded);
        assert!(plugins_root
            .join("flat-theme")
            .join("plugin.json")
            .is_file());

        // 2. 单层文件夹包裹 + 覆盖升级（大写扩展名亦应兼容）
        let nested_pkg = root.join("nested.FMPLUGIN");
        write_test_zip(
            &nested_pkg,
            &[
                (
                    "flat-theme/plugin.json",
                    br#"{"api_version":1,"id":"flat-theme","name":"Flat Theme v2","version":"2.0.0","permissions":["appearance"],"appearance":{"base":"light"}}"#,
                ),
                ("flat-theme/README.txt", b"hello"),
            ],
        );
        let res2 = install_plugin_archive(&nested_pkg, &plugins_root).unwrap();
        assert!(res2.upgraded);
        assert_eq!(res2.plugin_name.resolve("en"), "Flat Theme v2");
        assert!(plugins_root.join("flat-theme").join("README.txt").is_file());

        // 3. 卸载与非法 ID 拦截
        assert!(uninstall_plugin_in(&plugins_root, "../escape").is_err());
        uninstall_plugin_in(&plugins_root, "flat-theme").unwrap();
        assert!(!plugins_root.join("flat-theme").exists());

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn install_archive_blocks_zip_slip_and_invalid_manifest() {
        let root = unique_temp_dir("fm-plugin-zip-sec");
        let plugins_root = root.join("plugins");

        // 非 .fmplugin 扩展名（如 .zip）必须被拒绝
        let plain_zip = root.join("plain.zip");
        write_test_zip(
            &plain_zip,
            &[(
                "plugin.json",
                br#"{"api_version":1,"id":"plain","name":"Plain","permissions":["appearance"],"appearance":{"base":"dark"}}"#,
            )],
        );
        assert!(install_plugin_archive(&plain_zip, &plugins_root).is_err());

        // Zip Slip 越界路径必须被拦截
        let evil_pkg = root.join("evil.fmplugin");
        write_test_zip(
            &evil_pkg,
            &[
                (
                    "plugin.json",
                    br#"{"api_version":1,"id":"evil","name":"Evil","permissions":["appearance"],"appearance":{"base":"dark"}}"#,
                ),
                ("../pwned.txt", b"bad"),
            ],
        );
        assert!(install_plugin_archive(&evil_pkg, &plugins_root).is_err());
        assert!(!root.join("pwned.txt").exists());

        // 缺少 plugin.json 的压缩包必须被拒绝
        let empty_pkg = root.join("no-manifest.fmplugin");
        write_test_zip(&empty_pkg, &[("hello.txt", b"world")]);
        assert!(install_plugin_archive(&empty_pkg, &plugins_root).is_err());

        // ADS / Windows 保留设备名路径必须被拦截
        assert!(sanitize_archive_rel_path("foo:bar").is_err());
        assert!(sanitize_archive_rel_path("CON.txt").is_err());
        assert!(sanitize_archive_rel_path("sub/NUL").is_err());
        assert!(sanitize_archive_rel_path("sub/ok.txt").is_ok());

        // 拦截驱动器相对路径、ADS 冒号、UNC 与父目录穿越
        assert!(resolve_plugin_command(&root, "C:evil.exe").is_err());
        assert!(resolve_plugin_command(&root, r"\\server\share\evil.exe").is_err());
        assert!(resolve_plugin_command(&root, "../evil.exe").is_err());
        assert!(resolve_plugin_command(&root, "foo:bar.exe").is_err());

        // 预期插件 ID 不匹配必须被拦截
        let mismatch_pkg = root.join("mismatch.fmplugin");
        write_test_zip(
            &mismatch_pkg,
            &[(
                "plugin.json",
                br#"{"api_version":1,"id":"actual-id","name":"Mismatch","permissions":["appearance"],"appearance":{"base":"dark"}}"#,
            )],
        );
        assert!(install_plugin_archive_with_expected_id(
            &mismatch_pkg,
            &plugins_root,
            Some("expected-id")
        )
        .is_err());
        assert!(!plugins_root.join("actual-id").exists());

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn localized_text_and_option_labels_resolve_with_fallback() {
        let json = r#"{
            "api_version": 1,
            "id": "i18n-demo",
            "name": { "zh": "歌曲下载器", "en": "Music Downloader", "ru": "Загрузчик" },
            "description": { "zh": "下载音乐", "en": "Download music" },
            "permissions": ["appearance"],
            "appearance": { "base": "dark" },
            "slots": [
                {
                    "id": "open",
                    "mount": "titlebar.action",
                    "label": { "zh": "下载", "en": "Download" },
                    "tooltip": "Fixed Tooltip"
                }
            ],
            "settings": [
                {
                    "key": "quality",
                    "label": { "zh": "默认音质", "en": "Default Quality" },
                    "type": "select",
                    "options": ["lossless", "high"],
                    "option_labels": {
                        "lossless": { "zh": "无损", "en": "Lossless" }
                    },
                    "default": "high"
                }
            ]
        }"#;
        let m: PluginManifest = serde_json::from_str(json).unwrap();
        assert_eq!(m.name.resolve("zh"), "歌曲下载器");
        assert_eq!(m.name.resolve("en"), "Music Downloader");
        assert_eq!(m.name.resolve("ru"), "Загрузчик");
        // ru 缺失时自动回退 en
        assert_eq!(
            m.description.as_ref().unwrap().resolve("ru"),
            "Download music"
        );
        assert_eq!(m.slots[0].label.resolve("zh"), "下载");
        assert_eq!(
            m.slots[0].tooltip.as_ref().unwrap().resolve("en"),
            "Fixed Tooltip"
        );
        let f = &m.settings[0];
        assert_eq!(f.label.resolve("en"), "Default Quality");
        assert_eq!(
            f.option_labels.get("lossless").unwrap().resolve("zh"),
            "无损"
        );
        assert_eq!(
            f.option_labels.get("lossless").unwrap().resolve("en"),
            "Lossless"
        );
        assert!(!f.option_labels.contains_key("high"));
    }

    fn manifest_from_json(json: &str) -> PluginManifest {
        serde_json::from_str(json).unwrap()
    }

    #[test]
    fn manifest_online_search_defaults_false_and_parses_true() {
        // 缺少 online_search 字段的旧清单保持 false，行为零变化
        let legacy = manifest_from_json(
            r#"{"api_version":1,"id":"legacy","name":"旧插件","command":["tool.exe"]}"#,
        );
        assert!(!legacy.online_search);

        let provider = manifest_from_json(
            r#"{"api_version":1,"id":"provider","name":"在线搜索插件","permissions":["ui.modal"],"command":["tool.exe"],"online_search":true}"#,
        );
        assert!(provider.online_search);
    }

    #[test]
    fn search_results_schema_parses_and_requires_ui_modal_permission() {
        // 完整字段解析：查询回显、列表项（含多动作）、不透明 state、状态、空文案与底部动作
        let effects = parse_final_ndjson_effects(
            r#"{"ok":true,"effects":[{"type":"search.results","query":"周杰伦","items":[{"id":"song-1","title":"晴天","subtitle":"周杰伦 · 叶惠美","badge":"FLAC","actions":[{"id":"preview","label":"试听","style":"secondary"},{"id":"download","label":"下载","style":"primary"}]}],"state":{"page":2,"source":"kugou"},"status":"共 1 条结果","status_level":"success","empty_text":"没有找到歌曲","actions":[{"id":"stop_preview","label":"停止试听"}]}]}"#,
        )
        .unwrap();
        assert_eq!(effects.len(), 1);
        match &effects[0] {
            HostEffect::SearchResults {
                query,
                items,
                state,
                status,
                status_level,
                empty_text,
                actions,
            } => {
                assert_eq!(query.as_deref(), Some("周杰伦"));
                assert_eq!(items.len(), 1);
                assert_eq!(items[0].id, "song-1");
                assert_eq!(items[0].actions.len(), 2);
                assert_eq!(items[0].actions[1].id, "download");
                assert_eq!(state["page"], 2);
                assert_eq!(status.as_deref(), Some("共 1 条结果"));
                assert_eq!(status_level.as_deref(), Some("success"));
                assert_eq!(empty_text.as_deref(), Some("没有找到歌曲"));
                assert_eq!(actions[0].id, "stop_preview");
            }
            other => panic!("应解析为 search.results，实际为 {other:?}"),
        }
        // 权限复用 ui.modal，不新增权限枚举
        assert_eq!(effects[0].required_permission(), Permission::UiModal);

        // 仅包含 type 的最小 search.results 也能解析（所有字段可选）
        let minimal =
            parse_final_ndjson_effects(r#"{"ok":true,"effects":[{"type":"search.results"}]}"#)
                .unwrap();
        assert!(matches!(
            &minimal[0],
            HostEffect::SearchResults { items, actions, .. } if items.is_empty() && actions.is_empty()
        ));

        // 声明 ui.modal 权限的插件允许执行；未声明则被拦截
        let allowed = manifest_from_json(
            r#"{"api_version":1,"id":"p","name":"P","permissions":["ui.modal"],"command":["tool.exe"],"online_search":true}"#,
        );
        let pack_allowed = PluginPack {
            id: "p".to_string(),
            dir: PathBuf::from("."),
            manifest: allowed,
            resolved_themes: Vec::new(),
        };
        assert!(pack_allowed
            .check_effect_permission(&HostEffect::SearchResults {
                query: None,
                items: Vec::new(),
                state: Value::Null,
                status: None,
                status_level: None,
                empty_text: None,
                actions: Vec::new(),
            })
            .is_ok());

        let denied =
            manifest_from_json(r#"{"api_version":1,"id":"p2","name":"P2","command":["tool.exe"]}"#);
        let pack_denied = PluginPack {
            id: "p2".to_string(),
            dir: PathBuf::from("."),
            manifest: denied,
            resolved_themes: Vec::new(),
        };
        let err = pack_denied
            .check_effect_permission(&HostEffect::SearchResults {
                query: None,
                items: Vec::new(),
                state: Value::Null,
                status: None,
                status_level: None,
                empty_text: None,
                actions: Vec::new(),
            })
            .unwrap_err();
        assert!(err.contains("ui.modal"));
    }

    #[test]
    fn online_search_provider_selection_uses_scan_order_and_enabled_state() {
        let pack = |id: &str, online_library: bool, command: bool| PluginPack {
            id: id.to_string(),
            dir: PathBuf::from("."),
            manifest: PluginManifest {
                api_version: 1,
                id: id.to_string(),
                name: LocalizedText::from(id),
                version: "1.0.0".to_string(),
                author: None,
                description: None,
                permissions: vec![Permission::UiModal],
                command: if command {
                    vec!["tool.exe".to_string()]
                } else {
                    Vec::new()
                },
                timeout_ms: DEFAULT_TIMEOUT_MS,
                slots: Vec::new(),
                hooks: Vec::new(),
                settings: Vec::new(),
                appearance: None,
                themes: Vec::new(),
                online_search: true,
                online_library,
            },
            resolved_themes: Vec::new(),
        };
        // 扫描结果按 ID 升序：a-online 在前，b-online 在后
        let packs = vec![
            pack("a-online", true, true),
            pack("b-online", true, true),
            pack("c-disabled", true, true),
            pack("d-declarative", true, false),
            pack("e-legacy", false, true),
        ];
        let enabled = vec![
            "b-online".to_string(),
            "c-disabled".to_string(),
            "a-online".to_string(),
            "d-declarative".to_string(),
            "e-legacy".to_string(),
        ];
        // 按扫描顺序（而非启用顺序）取第一个可用提供者
        assert_eq!(
            select_online_search_provider(&packs, &enabled).map(|p| p.id.as_str()),
            Some("a-online")
        );
        // a-online 被禁用后应回退到 b-online
        let enabled_without_a: Vec<String> = enabled
            .iter()
            .filter(|id| id.as_str() != "a-online")
            .cloned()
            .collect();
        assert_eq!(
            select_online_search_provider(&packs, &enabled_without_a).map(|p| p.id.as_str()),
            Some("b-online")
        );
        // 旧插件（无 online_library）不再提供搜索框在线入口
        let only_legacy = vec!["e-legacy".to_string()];
        assert!(select_online_search_provider(&packs, &only_legacy).is_none());
        // 声明了 online_search 但没有可执行命令的声明式插件不能作为提供者
        let only_declarative = vec!["d-declarative".to_string()];
        assert!(select_online_search_provider(&packs, &only_declarative).is_none());
        // 未启用的在线插件不能作为提供者
        let only_disabled = Vec::new();
        assert!(select_online_search_provider(&packs, &only_disabled).is_none());
        assert!(select_online_search_provider(&packs, &[]).is_none());
    }

    #[test]
    fn manifest_online_library_and_roles_parse_and_legacy_defaults_are_safe() {
        // 缺少 online_library 的旧清单默认为 false
        let legacy = manifest_from_json(
            r#"{"api_version":1,"id":"legacy","name":"旧插件","command":["tool.exe"],"online_search":true}"#,
        );
        assert!(!legacy.online_library);
        assert!(legacy.online_search);

        let provider = manifest_from_json(
            r#"{"api_version":1,"id":"provider","name":"在线列表插件","permissions":["ui.modal"],"command":["tool.exe"],"online_search":true,"online_library":true}"#,
        );
        assert!(provider.online_library);

        // role 缺省为 None；cache/download 按 role 选择动作 ID
        let item: ListItemSchema = serde_json::from_str(
            r#"{
                "id": "song-1",
                "title": "歌手 - 歌名",
                "actions": [
                    { "id": "cache_track", "label": "缓存", "role": "cache" },
                    { "id": "download_track", "label": "下载", "role": "download", "style": "primary" },
                    { "id": "other", "label": "其他" }
                ]
            }"#,
        )
        .unwrap();
        assert_eq!(item.action_id_for_role("cache"), Some("cache_track"));
        assert_eq!(item.action_id_for_role("download"), Some("download_track"));
        assert_eq!(item.action_id_for_role("preview"), None);
        assert_eq!(item.actions[2].role, None);
        assert_eq!(item.actions[2].id, "other");
    }

    #[test]
    fn import_file_new_optional_fields_parse_with_safe_defaults() {
        // 旧格式（无新字段）全部默认
        let legacy = parse_final_ndjson_effects(
            r#"{"ok":true,"effects":[{"type":"library.import_file","file_path":"D:\\M\\a.mp3","auto_play":true,"reveal":false}]}"#,
        )
        .unwrap();
        assert_eq!(
            legacy[0],
            HostEffect::LibraryImportFile {
                file_path: "D:\\M\\a.mp3".to_string(),
                auto_play: true,
                reveal: false,
                pending_download: false,
                source_item_id: None,
                replaces_path: None,
            }
        );

        // 缓存入库与正式下载迁移的新字段
        let effects = parse_final_ndjson_effects(
            r#"{"ok":true,"effects":[{"type":"library.import_file","file_path":"C:\\cache\\a.mp3","auto_play":true,"reveal":false,"pending_download":true,"source_item_id":"song-1"},{"type":"library.import_file","file_path":"D:\\M\\a.mp3","auto_play":false,"reveal":false,"source_item_id":"song-1","replaces_path":"C:\\cache\\a.mp3"}]}"#,
        )
        .unwrap();
        assert_eq!(
            effects[0],
            HostEffect::LibraryImportFile {
                file_path: "C:\\cache\\a.mp3".to_string(),
                auto_play: true,
                reveal: false,
                pending_download: true,
                source_item_id: Some("song-1".to_string()),
                replaces_path: None,
            }
        );
        assert_eq!(
            effects[1],
            HostEffect::LibraryImportFile {
                file_path: "D:\\M\\a.mp3".to_string(),
                auto_play: false,
                reveal: false,
                pending_download: false,
                source_item_id: Some("song-1".to_string()),
                replaces_path: Some("C:\\cache\\a.mp3".to_string()),
            }
        );
        // 权限仍为 library.import
        assert_eq!(effects[0].required_permission(), Permission::LibraryImport);
        assert_eq!(effects[1].required_permission(), Permission::LibraryImport);
    }

    #[test]
    fn pending_download_path_must_stay_inside_plugin_cache_dir() {
        let root = unique_temp_dir("fm-plugin-pending");
        let plugin_id = "pending-test";
        // 缓存目录位于宿主管控目录下（测试用临时根目录替代 LOCALAPPDATA，避免写入用户数据目录）
        let cache_dir = plugin_cache_dir_in(&root, plugin_id).unwrap();
        assert_eq!(
            cache_dir,
            root.join("xyz.byqy.flashmusic")
                .join("online_cache")
                .join(plugin_id)
        );
        fs::create_dir_all(&cache_dir).unwrap();
        let inside = cache_dir.join("inside.mp3");
        let outside = root.join("outside.mp3");
        fs::write(&inside, [0u8; 16]).unwrap();
        fs::write(&outside, [0u8; 16]).unwrap();
        let canon_inside = fs::canonicalize(&inside).unwrap();
        let canon_outside = fs::canonicalize(&outside).unwrap();
        assert!(validate_pending_download_path_in_cache(&canon_inside, &cache_dir).is_ok());
        let err = validate_pending_download_path_in_cache(&canon_outside, &cache_dir).unwrap_err();
        assert!(err.contains("缓存目录"));
        // 非法插件 ID 不得拼出越界缓存目录
        assert!(plugin_cache_dir_in(&root, "../escape").is_err());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn manifest_themes_inline_file_variants_and_legacy_default() {
        let root = unique_temp_dir("fm-themes-manifest");
        fs::create_dir_all(root.join("themes")).unwrap();
        fs::create_dir_all(root.join("previews")).unwrap();
        fs::write(
            root.join("themes/aurora.json"),
            r##"{"base":"dark","accent":"#22d3ee"}"##,
        )
        .unwrap();
        fs::write(root.join("previews/aurora.png"), [0u8; 32]).unwrap();

        let raw = r##"{
          "api_version":1,"id":"prism","name":"棱镜","permissions":["appearance"],
          "themes":[
            {"id":"inline","name":"内联","appearance":{"base":"light","accent":"#2f6b4f"}},
            {"id":"from-file","name":"外部文件","file":"themes/aurora.json","preview":{"image":"previews/aurora.png","swatches":["#0b1120","#22d3ee"]}},
            {"id":"adaptive","name":"自适应","variants":{"dark":{"base":"dark","accent":"#f59e0b"},"light":{"base":"light","accent":"#d97706"}}}
          ]
        }"##;
        let manifest: PluginManifest = serde_json::from_str(raw).unwrap();
        let themes = resolve_themes_for_pack(&manifest, &root);
        assert_eq!(themes.len(), 3);
        assert_eq!(themes[0].kind, ThemeKind::Light);
        assert_eq!(
            themes[0].resolve_patch(false).unwrap().accent.as_deref(),
            Some("#2f6b4f")
        );
        assert_eq!(themes[1].kind, ThemeKind::Dark);
        assert!(themes[1].image_path.is_some());
        assert_eq!(themes[2].kind, ThemeKind::Adaptive);
        assert_eq!(
            themes[2].resolve_patch(true).unwrap().accent.as_deref(),
            Some("#f59e0b")
        );
        assert_eq!(
            themes[2].resolve_patch(false).unwrap().accent.as_deref(),
            Some("#d97706")
        );

        let legacy: PluginManifest = serde_json::from_str(
            r#"{"api_version":1,"id":"old","name":"旧主题","permissions":["appearance"],"appearance":{"base":"dark"}}"#,
        )
        .unwrap();
        let legacy_themes = resolve_themes_for_pack(&legacy, &root);
        assert_eq!(legacy_themes.len(), 1);
        assert_eq!(legacy_themes[0].id, "default");
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn resolve_safe_plugin_subfile_rejects_traversal_ext_and_oversize() {
        let root = unique_temp_dir("fm-subfile-safe");
        fs::create_dir_all(root.join("inner")).unwrap();
        fs::write(root.join("inner/ok.json"), b"{}").unwrap();
        fs::write(root.join("inner/bad.exe"), b"MZ").unwrap();
        fs::write(root.join("outer.json"), b"{}").unwrap();
        assert!(resolve_safe_plugin_subfile(&root, "inner/ok.json", &["json"], 1024).is_some());
        assert!(resolve_safe_plugin_subfile(&root, "../outer.json", &["json"], 1024).is_none());
        assert!(
            resolve_safe_plugin_subfile(&root, "/abs/inner/ok.json", &["json"], 1024).is_none()
        );
        assert!(resolve_safe_plugin_subfile(&root, "inner/bad.exe", &["json"], 1024).is_none());
        assert!(resolve_safe_plugin_subfile(&root, "inner/ok.json", &["json"], 1).is_none());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn resolve_themes_for_pack_truncates_to_max_plugin_themes() {
        let mut entries = Vec::new();
        for i in 0..(MAX_PLUGIN_THEMES + 5) {
            entries.push(serde_json::json!({
                "id": format!("theme-{i}"),
                "name": format!("主题 {i}"),
                "appearance": {"base": "dark"}
            }));
        }
        let manifest: PluginManifest = serde_json::from_value(serde_json::json!({
            "api_version": 1, "id": "many", "name": "Many",
            "permissions": ["appearance"], "themes": entries
        }))
        .unwrap();
        let themes = resolve_themes_for_pack(&manifest, Path::new("."));
        assert_eq!(themes.len(), MAX_PLUGIN_THEMES);
    }

    #[test]
    fn appearance_background_layers_truncate_to_three_and_parse_rich_surface() {
        let patch: AppearancePatch = serde_json::from_str(
            r##"{
                "base": "dark",
                "background": {"type": "solid", "color": "#101018"},
                "background_layers": [
                    {"type": "solid", "color": "#101018"},
                    {"type": "gradient", "stops": [{"offset": 0.0, "color": "#101018"}, {"offset": 1.0, "color": "#2a1d4a"}], "angle": 135.0},
                    {"type": "mesh", "base_color": "#101018", "blobs": [{"x": 0.2, "y": 0.3, "radius": 0.5, "color": "#6ee7a066"}]},
                    {"type": "image", "image": "bg.png", "blur": 12.0, "brightness": 0.8, "saturation": 1.2, "tint": "#1e1b4b33"}
                ],
                "surface": {
                    "panel_opacity": 0.9,
                    "sidebar_opacity": 0.8,
                    "lyrics_opacity": 0.7,
                    "elevated_opacity": 0.95,
                    "modal_scrim": "#000000aa",
                    "chrome_style": "floating",
                    "divider_style": "gap"
                }
            }"##,
        )
        .unwrap();
        assert_eq!(patch.effective_background_layers().len(), 3);
        assert!(patch.has_rich_background());
        assert_eq!(patch.surface.modal_scrim.as_deref(), Some("#000000aa"));
        assert_eq!(patch.surface.chrome_style.as_deref(), Some("floating"));
        assert_eq!(patch.surface.divider_style.as_deref(), Some("gap"));
        let (panel, sidebar, lyrics, ctrl, title, elevated) = patch.effective_all_opacities();
        assert!((panel - 0.9).abs() < 1e-6);
        assert!((sidebar - 0.8).abs() < 1e-6);
        assert!((lyrics - 0.7).abs() < 1e-6);
        assert!((ctrl - 0.82).abs() < 1e-6);
        assert!((title - 0.78).abs() < 1e-6);
        assert!((elevated - 0.95).abs() < 1e-6);

        // 无 background_layers 时回退旧单 background 字段
        let legacy: AppearancePatch = serde_json::from_str(
            r##"{"base": "dark", "background": {"type": "gradient", "from": "#111111", "to": "#222222"}}"##,
        )
        .unwrap();
        assert_eq!(legacy.effective_background_layers().len(), 1);
        assert!(legacy.has_rich_background());
        let plain: AppearancePatch = serde_json::from_str(r##"{"base": "dark"}"##).unwrap();
        assert!(plain.effective_background_layers().is_empty());
        assert!(!plain.has_rich_background());
    }

    #[test]
    fn theme_font_path_rejects_traversal_wrong_ext_and_oversize() {
        let root = unique_temp_dir("fm-font-safe");
        fs::create_dir_all(root.join("fonts")).unwrap();
        fs::write(root.join("fonts/ok.ttf"), b"fake-ttf").unwrap();
        fs::write(root.join("fonts/ok.otf"), b"fake-otf").unwrap();
        fs::write(root.join("fonts/bad.woff2"), b"WOFF").unwrap();
        fs::write(root.join("outside.ttf"), b"escaped").unwrap();
        assert!(resolve_safe_plugin_font(&root, "fonts/ok.ttf").is_some());
        assert!(resolve_safe_plugin_font(&root, "fonts/ok.otf").is_some());
        assert!(resolve_safe_plugin_font(&root, "fonts/bad.woff2").is_none());
        assert!(resolve_safe_plugin_font(&root, "../outside.ttf").is_none());
        assert!(resolve_safe_plugin_font(&root, "/abs/fonts/ok.ttf").is_none());
        assert_eq!(read_font_family_name(b"not-a-font"), None);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn interpolate_appearance_json_handles_numeric_string_and_partial_vars() {
        let raw = serde_json::json!({
            "base": "dark",
            "accent": "${var.accent}",
            "surface": { "panel_opacity": "${var.opacity}" },
            "background": { "type": "gradient", "from": "#101018", "to": "${var.tint}44" },
            "unknown": "${var.missing}"
        });
        let mut vars = HashMap::new();
        vars.insert("accent".to_string(), "#e8c268".to_string());
        vars.insert("opacity".to_string(), "0.75".to_string());
        vars.insert("tint".to_string(), "#2a1d4a".to_string());
        let out = interpolate_appearance_json(&raw, &vars);
        assert_eq!(out["accent"], serde_json::json!("#e8c268"));
        assert_eq!(out["surface"]["panel_opacity"], serde_json::json!(0.75));
        assert_eq!(out["background"]["to"], serde_json::json!("#2a1d4a44"));
        assert_eq!(out["unknown"], serde_json::json!(""));
        // 反序列化后得到正确数值与色值
        let patch: AppearancePatch = serde_json::from_value(out).unwrap();
        assert_eq!(patch.accent.as_deref(), Some("#e8c268"));
        assert_eq!(patch.surface.panel_opacity, Some(0.75));

        // 非法数字变量保持字符串，交由反序列化安全回退，严禁 panic
        let mut bad = HashMap::new();
        bad.insert("opacity".to_string(), "NaN".to_string());
        let out_bad = interpolate_appearance_json(&raw, &bad);
        assert_eq!(
            out_bad["surface"]["panel_opacity"],
            serde_json::json!("NaN")
        );
        assert!(serde_json::from_value::<AppearancePatch>(out_bad).is_err());
    }

    #[test]
    fn appearance_select_theme_requires_appearance_permission_and_range_bounds_parse() {
        let effect: HostEffect =
            serde_json::from_str(r##"{"type": "appearance.select_theme", "theme_id": "aurora"}"##)
                .unwrap();
        assert_eq!(effect.required_permission(), Permission::Appearance);
        let field: PluginSettingField = serde_json::from_str(
            r##"{"key":"blur","label":"模糊","type":"range","min":0,"max":40,"step":2,"default":"8"}"##,
        )
        .unwrap();
        assert_eq!(field.field_type, "range");
        assert_eq!(field.min, Some(0.0));
        assert_eq!(field.max, Some(40.0));
        assert_eq!(field.step, Some(2.0));
    }

    #[test]
    fn official_example_theme_pack_resolves_all_four_themes() {
        let dir =
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("docs/examples/plugin-aurora-theme");
        let raw = fs::read_to_string(dir.join("plugin.json")).unwrap();
        let manifest: PluginManifest = serde_json::from_str(&raw).unwrap();
        let themes = resolve_themes_for_pack(&manifest, &dir);
        assert_eq!(themes.len(), 4);
        assert_eq!(themes[0].id, "aurora-night");
        assert_eq!(themes[0].kind, ThemeKind::Dark);
        assert_eq!(themes[1].id, "darkroom-gold");
        assert_eq!(themes[2].id, "paper-dawn");
        assert_eq!(themes[2].kind, ThemeKind::Light);
        assert_eq!(themes[3].id, "system-adaptive");
        assert_eq!(themes[3].kind, ThemeKind::Adaptive);
        // file 引用的外部主题 JSON 必须存在且可解析
        let patch = themes
            .iter()
            .find(|t| t.id == "paper-dawn")
            .unwrap()
            .resolve_patch(false)
            .unwrap();
        assert_eq!(patch.base.as_deref(), Some("light"));

        // ${var.*} 可调变量按插件配置注入后生效
        let mut vars = HashMap::new();
        vars.insert("accent".to_string(), "#ffaa00".to_string());
        vars.insert("glow".to_string(), "aa".to_string());
        let resolved = themes
            .iter()
            .find(|t| t.id == "aurora-night")
            .unwrap()
            .resolve_patch_with_vars(true, &vars)
            .unwrap();
        assert_eq!(resolved.accent.as_deref(), Some("#ffaa00"));
        let AppearanceBackground::Mesh { blobs, .. } = &resolved.effective_background_layers()[0]
        else {
            panic!("首个背景层应为 Mesh");
        };
        assert_eq!(blobs[0].color, "#22d3eeaa");
    }

    #[test]
    fn theme_vars_must_merge_setting_defaults_before_interpolation() {
        let root = unique_temp_dir("fm-plugin-default-vars");
        let dir = root.join("vars-theme");
        fs::create_dir_all(&dir).unwrap();
        fs::write(
            dir.join("plugin.json"),
            r##"{
                "api_version": 1,
                "id": "vars-theme",
                "name": "默认变量主题",
                "version": "1.0.0",
                "author": "test",
                "permissions": ["appearance"],
                "settings": [
                    { "key": "accent", "label": "强调色", "type": "color", "default": "#e8c268" },
                    { "key": "glow", "label": "光斑", "type": "range", "min": 0, "max": 120, "step": 8, "default": "32" }
                ],
                "themes": [{
                    "id": "gold",
                    "name": "金",
                    "appearance": {
                        "base": "dark",
                        "accent": "${var.accent}",
                        "colors": { "accent_soft": "${var.accent}1a" },
                        "background": {
                            "type": "mesh",
                            "base_color": "#0f0e0e",
                            "blobs": [{ "x": 0.2, "y": 0.3, "radius": 0.7, "color": "#6ee7a0${var.glow}" }]
                        }
                    }
                }]
            }"##,
        )
        .unwrap();
        let packs = scan_plugins_in(&root);
        let pack = packs.iter().find(|p| p.id == "vars-theme").unwrap();

        // 新安装插件尚未写入用户配置时，必须使用设置默认值完成插值
        let vars = resolve_plugin_config(pack, None);
        let patch = pack
            .resolve_theme_patch_with_vars("gold", true, &vars)
            .unwrap();
        assert_eq!(patch.accent.as_deref(), Some("#e8c268"));
        assert_eq!(patch.colors.accent_soft.as_deref(), Some("#e8c2681a"));
        let AppearanceBackground::Mesh { blobs, .. } = &patch.effective_background_layers()[0]
        else {
            panic!("首个背景层应为 Mesh");
        };
        assert_eq!(blobs[0].color, "#6ee7a032");

        // 用户覆盖仅影响对应键，其他键仍取默认值
        let mut custom = HashMap::new();
        custom.insert("glow".to_string(), "80".to_string());
        let merged = resolve_plugin_config(pack, Some(&custom));
        let patch2 = pack
            .resolve_theme_patch_with_vars("gold", true, &merged)
            .unwrap();
        assert_eq!(patch2.accent.as_deref(), Some("#e8c268"));
        let AppearanceBackground::Mesh { blobs, .. } = &patch2.effective_background_layers()[0]
        else {
            panic!("首个背景层应为 Mesh");
        };
        assert_eq!(blobs[0].color, "#6ee7a080");

        // 即便调用方漏传 vars，解析入口自身也必须回退设置默认值，避免主题色被清空
        let patch3 = pack
            .resolve_theme_patch_with_vars("gold", true, &HashMap::new())
            .unwrap();
        assert_eq!(patch3.accent.as_deref(), Some("#e8c268"));
        assert_eq!(patch3.colors.accent_soft.as_deref(), Some("#e8c2681a"));
        let AppearanceBackground::Mesh { blobs, .. } = &patch3.effective_background_layers()[0]
        else {
            panic!("首个背景层应为 Mesh");
        };
        assert_eq!(blobs[0].color, "#6ee7a032");

        // 用户显式覆盖 accent 时优先于默认值
        let mut user_accent = HashMap::new();
        user_accent.insert("accent".to_string(), "#6ee7a0".to_string());
        let patch4 = pack
            .resolve_theme_patch_with_vars("gold", true, &user_accent)
            .unwrap();
        assert_eq!(patch4.accent.as_deref(), Some("#6ee7a0"));
        assert_eq!(patch4.colors.accent_soft.as_deref(), Some("#6ee7a01a"));
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn theme_numeric_and_bool_vars_parse_in_manifest_inline_and_variants() {
        let raw = r##"{
            "api_version": 1,
            "id": "numeric-vars",
            "name": "数值与布尔变量测试",
            "permissions": ["appearance"],
            "settings": [
                { "key": "panel_opacity", "label": "通透度", "type": "range", "min": 0.3, "max": 1.0, "step": 0.05, "default": "0.56" },
                { "key": "show_sep", "label": "分隔线", "type": "toggle", "default": "false" }
            ],
            "themes": [
                {
                    "id": "inline-var",
                    "name": "内联主题",
                    "appearance": {
                        "base": "dark",
                        "surface": { "panel_opacity": "${var.panel_opacity}" },
                        "components": { "titlebar": { "separator": "${var.show_sep}" } }
                    }
                },
                {
                    "id": "adaptive-var",
                    "name": "变体主题",
                    "variants": {
                        "dark": {
                            "base": "dark",
                            "surface": { "panel_opacity": "${var.panel_opacity}" }
                        },
                        "light": {
                            "base": "light",
                            "surface": { "panel_opacity": "${var.panel_opacity}" },
                            "components": { "titlebar": { "separator": "${var.show_sep}" } }
                        }
                    }
                }
            ]
        }"##;
        let manifest: PluginManifest = serde_json::from_str(raw).unwrap();
        let resolved_themes = resolve_themes_for_pack(&manifest, Path::new("."));
        assert_eq!(resolved_themes.len(), 2);
        let pack = PluginPack {
            id: manifest.id.clone(),
            dir: PathBuf::from("."),
            manifest,
            resolved_themes,
        };

        let inline_def = pack
            .resolve_theme_patch_with_vars("inline-var", true, &HashMap::new())
            .unwrap();
        assert_eq!(inline_def.surface.panel_opacity, Some(0.56));
        assert_eq!(inline_def.components.titlebar.separator, Some(false));

        let mut overrides = HashMap::new();
        overrides.insert("panel_opacity".to_string(), "0.78".to_string());
        overrides.insert("show_sep".to_string(), "true".to_string());
        let var_light = pack
            .resolve_theme_patch_with_vars("adaptive-var", false, &overrides)
            .unwrap();
        assert_eq!(var_light.surface.panel_opacity, Some(0.78));
        assert_eq!(var_light.components.titlebar.separator, Some(true));
    }
}
