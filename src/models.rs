use serde::{Deserialize, Serialize};
use std::collections::HashMap;

/// 应用唯一包标识符
pub const APP_IDENTIFIER: &str = "xyz.byqy.flashmusic";
/// 桌面歌词默认字号
pub const DEFAULT_DESKTOP_LYRICS_FONT_SIZE: u32 = 24;
/// 软件界面默认字体缩放百分比（100% = 原始 1:1 字号，范围 80%..=130%）
pub const DEFAULT_UI_FONT_SCALE: u32 = 100;
pub const MIN_UI_FONT_SCALE: u32 = 80;
pub const MAX_UI_FONT_SCALE: u32 = 130;

/// 归一化软件界面字体缩放百分比（0 回退默认 100%，其余钳位到 80..=130）
pub fn normalize_ui_font_scale(scale: u32) -> u32 {
    if scale == 0 {
        DEFAULT_UI_FONT_SCALE
    } else {
        scale.clamp(MIN_UI_FONT_SCALE, MAX_UI_FONT_SCALE)
    }
}

fn default_in_library() -> bool {
    true
}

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
    /// 是否属于「全部歌曲」主曲库（旧版缺省为 true；false 表示歌单独立导入或外部双击临时播放曲目）
    #[serde(default = "default_in_library")]
    pub in_library: bool,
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

/// 主窗口默认与边界尺寸（逻辑像素）
pub const DEFAULT_WINDOW_WIDTH: u32 = 900;
pub const DEFAULT_WINDOW_HEIGHT: u32 = 600;
pub const MIN_WINDOW_WIDTH: u32 = 600;
pub const MIN_WINDOW_HEIGHT: u32 = 400;
pub const MAX_WINDOW_WIDTH: u32 = 7680;
pub const MAX_WINDOW_HEIGHT: u32 = 4320;

/// 主窗口持久化尺寸与最大化状态
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct WindowState {
    pub width: u32,
    pub height: u32,
    #[serde(default)]
    pub maximized: bool,
}

impl Default for WindowState {
    fn default() -> Self {
        Self {
            width: DEFAULT_WINDOW_WIDTH,
            height: DEFAULT_WINDOW_HEIGHT,
            maximized: false,
        }
    }
}

impl WindowState {
    /// 归一化窗口持久化尺寸：修复旧版最小化误写的 0×0，并钳位到合理范围
    pub fn sanitized(self) -> Self {
        let (width, height) = if self.width == 0 || self.height == 0 {
            (DEFAULT_WINDOW_WIDTH, DEFAULT_WINDOW_HEIGHT)
        } else {
            (
                self.width.clamp(MIN_WINDOW_WIDTH, MAX_WINDOW_WIDTH),
                self.height.clamp(MIN_WINDOW_HEIGHT, MAX_WINDOW_HEIGHT),
            )
        };
        Self {
            width,
            height,
            maximized: self.maximized,
        }
    }

    /// 合并 Win32 同步采样的原生窗口状态；若状态有变化返回 true
    pub fn apply_native_state(
        &mut self,
        is_minimized: bool,
        is_maximized: bool,
        normal_logical_size: Option<(u32, u32)>,
    ) -> bool {
        if is_minimized {
            return false;
        }
        let prev = *self;
        self.maximized = is_maximized;
        if !is_maximized {
            if let Some((w, h)) = normal_logical_size {
                if w >= MIN_WINDOW_WIDTH && h >= MIN_WINDOW_HEIGHT {
                    self.width = w.min(MAX_WINDOW_WIDTH);
                    self.height = h.min(MAX_WINDOW_HEIGHT);
                }
            }
        }
        *self != prev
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
fn default_ui_font_scale() -> u32 {
    DEFAULT_UI_FONT_SCALE
}
fn default_auto_check_updates() -> bool {
    true
}

use crate::utils::accent::normalize_hex_rgba;

/// 最大可保存的自定义外观方案数量
pub const MAX_APPEARANCE_PROFILES: usize = 64;
/// 外观方案导出文件格式标识
pub const APPEARANCE_EXPORT_FORMAT: &str = "flashmusic-appearance";
pub const APPEARANCE_EXPORT_VERSION: u32 = 1;

/// 外观基底（深色轨 / 浅色轨）
#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq, Hash)]
#[serde(rename_all = "lowercase")]
pub enum AppearanceBase {
    #[default]
    Dark,
    Light,
}

impl AppearanceBase {
    pub fn is_dark(self) -> bool {
        matches!(self, Self::Dark)
    }

    pub fn from_is_dark(is_dark: bool) -> Self {
        if is_dark {
            Self::Dark
        } else {
            Self::Light
        }
    }
}

/// 窗口背景类型
#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq, Hash)]
#[serde(rename_all = "lowercase")]
pub enum BackgroundMode {
    #[default]
    Solid,
    Image,
    Wallpaper,
}

fn default_bg_blur() -> f32 {
    16.0
}
fn default_bg_scrim() -> f32 {
    0.35
}
fn default_panel_opacity() -> f32 {
    0.78
}

/// 外观背景配置
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct AppearanceBackgroundConfig {
    #[serde(default)]
    pub mode: BackgroundMode,
    #[serde(default)]
    pub image_path: Option<String>,
    /// 模糊度（0.0..=40.0）
    #[serde(default = "default_bg_blur")]
    pub blur: f32,
    /// 护眼遮罩强度（深色压暗 / 浅色提亮，0.0..=0.85）
    #[serde(default = "default_bg_scrim")]
    pub scrim: f32,
    /// 面板通透度（0.25..=1.0）
    #[serde(default = "default_panel_opacity")]
    pub panel_opacity: f32,
}

impl Default for AppearanceBackgroundConfig {
    fn default() -> Self {
        Self {
            mode: BackgroundMode::Solid,
            image_path: None,
            blur: default_bg_blur(),
            scrim: default_bg_scrim(),
            panel_opacity: default_panel_opacity(),
        }
    }
}

impl AppearanceBackgroundConfig {
    pub fn normalize(&mut self) {
        self.blur = if self.blur.is_finite() {
            self.blur.clamp(0.0, 40.0)
        } else {
            default_bg_blur()
        };
        self.scrim = if self.scrim.is_finite() {
            self.scrim.clamp(0.0, 0.85)
        } else {
            default_bg_scrim()
        };
        self.panel_opacity = if self.panel_opacity.is_finite() {
            self.panel_opacity.clamp(0.25, 1.0)
        } else {
            default_panel_opacity()
        };
        self.image_path = self
            .image_path
            .take()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());
    }
}

/// 可自定义的颜色槽位（核心 6 色 + 高级 15 色）
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ColorSlot {
    // 核心 6 色
    Accent,
    BgPrimary,
    BgControls,
    BgPanel,
    TextPrimary,
    TextSecondary,
    // 高级：面板区域 5 项
    BgTitlebar,
    BgSidebar,
    BgLyrics,
    BgElevated,
    BgInput,
    // 高级：文字与交互 4 项
    TextTertiary,
    Border,
    Hover,
    TrackBg,
    // 高级：选中与品牌 6 项
    ActiveRowBg,
    ActiveRowText,
    BrandFrom,
    BrandTo,
    Danger,
    Success,
}

pub const CORE_COLOR_SLOTS: [ColorSlot; 6] = [
    ColorSlot::Accent,
    ColorSlot::BgPrimary,
    ColorSlot::BgControls,
    ColorSlot::BgPanel,
    ColorSlot::TextPrimary,
    ColorSlot::TextSecondary,
];

pub const ADVANCED_PANEL_SLOTS: [ColorSlot; 5] = [
    ColorSlot::BgTitlebar,
    ColorSlot::BgSidebar,
    ColorSlot::BgLyrics,
    ColorSlot::BgElevated,
    ColorSlot::BgInput,
];

pub const ADVANCED_TEXT_SLOTS: [ColorSlot; 4] = [
    ColorSlot::TextTertiary,
    ColorSlot::Border,
    ColorSlot::Hover,
    ColorSlot::TrackBg,
];

pub const ADVANCED_ACCENT_SLOTS: [ColorSlot; 6] = [
    ColorSlot::ActiveRowBg,
    ColorSlot::ActiveRowText,
    ColorSlot::BrandFrom,
    ColorSlot::BrandTo,
    ColorSlot::Danger,
    ColorSlot::Success,
];

/// 21 个色槽的可选十六进制覆写值
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct AppearanceColorOverrides {
    // 核心 6 色
    #[serde(default)]
    pub accent: Option<String>,
    #[serde(default)]
    pub bg_primary: Option<String>,
    #[serde(default)]
    pub bg_controls: Option<String>,
    #[serde(default)]
    pub bg_panel: Option<String>,
    #[serde(default)]
    pub text_primary: Option<String>,
    #[serde(default)]
    pub text_secondary: Option<String>,
    // 高级 15 色
    #[serde(default)]
    pub bg_titlebar: Option<String>,
    #[serde(default)]
    pub bg_sidebar: Option<String>,
    #[serde(default)]
    pub bg_lyrics: Option<String>,
    #[serde(default)]
    pub bg_elevated: Option<String>,
    #[serde(default)]
    pub bg_input: Option<String>,
    #[serde(default)]
    pub text_tertiary: Option<String>,
    #[serde(default)]
    pub border: Option<String>,
    #[serde(default)]
    pub hover: Option<String>,
    #[serde(default)]
    pub track_bg: Option<String>,
    #[serde(default)]
    pub active_row_bg: Option<String>,
    #[serde(default)]
    pub active_row_text: Option<String>,
    #[serde(default)]
    pub brand_from: Option<String>,
    #[serde(default)]
    pub brand_to: Option<String>,
    #[serde(default)]
    pub danger: Option<String>,
    #[serde(default)]
    pub success: Option<String>,
}

impl AppearanceColorOverrides {
    pub fn get(&self, slot: ColorSlot) -> Option<&str> {
        match slot {
            ColorSlot::Accent => self.accent.as_deref(),
            ColorSlot::BgPrimary => self.bg_primary.as_deref(),
            ColorSlot::BgPanel => self.bg_panel.as_deref(),
            ColorSlot::TextPrimary => self.text_primary.as_deref(),
            ColorSlot::TextSecondary => self.text_secondary.as_deref(),
            ColorSlot::BgTitlebar => self.bg_titlebar.as_deref(),
            ColorSlot::BgSidebar => self.bg_sidebar.as_deref(),
            ColorSlot::BgControls => self.bg_controls.as_deref(),
            ColorSlot::BgLyrics => self.bg_lyrics.as_deref(),
            ColorSlot::BgElevated => self.bg_elevated.as_deref(),
            ColorSlot::BgInput => self.bg_input.as_deref(),
            ColorSlot::TextTertiary => self.text_tertiary.as_deref(),
            ColorSlot::Border => self.border.as_deref(),
            ColorSlot::Hover => self.hover.as_deref(),
            ColorSlot::TrackBg => self.track_bg.as_deref(),
            ColorSlot::ActiveRowBg => self.active_row_bg.as_deref(),
            ColorSlot::ActiveRowText => self.active_row_text.as_deref(),
            ColorSlot::BrandFrom => self.brand_from.as_deref(),
            ColorSlot::BrandTo => self.brand_to.as_deref(),
            ColorSlot::Danger => self.danger.as_deref(),
            ColorSlot::Success => self.success.as_deref(),
        }
    }

    pub fn set(&mut self, slot: ColorSlot, value: Option<String>) {
        let norm = value.and_then(|s| normalize_hex_rgba(&s));
        match slot {
            ColorSlot::Accent => self.accent = norm,
            ColorSlot::BgPrimary => self.bg_primary = norm,
            ColorSlot::BgPanel => self.bg_panel = norm,
            ColorSlot::TextPrimary => self.text_primary = norm,
            ColorSlot::TextSecondary => self.text_secondary = norm,
            ColorSlot::BgTitlebar => self.bg_titlebar = norm,
            ColorSlot::BgSidebar => self.bg_sidebar = norm,
            ColorSlot::BgControls => self.bg_controls = norm,
            ColorSlot::BgLyrics => self.bg_lyrics = norm,
            ColorSlot::BgElevated => self.bg_elevated = norm,
            ColorSlot::BgInput => self.bg_input = norm,
            ColorSlot::TextTertiary => self.text_tertiary = norm,
            ColorSlot::Border => self.border = norm,
            ColorSlot::Hover => self.hover = norm,
            ColorSlot::TrackBg => self.track_bg = norm,
            ColorSlot::ActiveRowBg => self.active_row_bg = norm,
            ColorSlot::ActiveRowText => self.active_row_text = norm,
            ColorSlot::BrandFrom => self.brand_from = norm,
            ColorSlot::BrandTo => self.brand_to = norm,
            ColorSlot::Danger => self.danger = norm,
            ColorSlot::Success => self.success = norm,
        }
    }

    pub fn clear_all(&mut self) {
        *self = Self::default();
    }

    pub fn advanced_override_count(&self) -> usize {
        ADVANCED_PANEL_SLOTS
            .iter()
            .chain(ADVANCED_TEXT_SLOTS.iter())
            .chain(ADVANCED_ACCENT_SLOTS.iter())
            .filter(|&&s| self.get(s).is_some())
            .count()
    }

    pub fn normalize(&mut self) {
        for &slot in CORE_COLOR_SLOTS
            .iter()
            .chain(ADVANCED_PANEL_SLOTS.iter())
            .chain(ADVANCED_TEXT_SLOTS.iter())
            .chain(ADVANCED_ACCENT_SLOTS.iter())
        {
            let cleaned = self.get(slot).and_then(normalize_hex_rgba);
            self.set(slot, cleaned);
        }
    }
}

/// 单个外观模式的背景与颜色配置变体（同一套方案内同时拥有深色与浅色两份变体）
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct AppearanceVariant {
    #[serde(default)]
    pub background: AppearanceBackgroundConfig,
    #[serde(default)]
    pub colors: AppearanceColorOverrides,
}

impl AppearanceVariant {
    pub fn normalize(&mut self) {
        self.background.normalize();
        self.colors.normalize();
    }
}

/// 单个自定义外观方案（深色与浅色外观通用，内部各自独立保存深/浅两套变体）
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct AppearanceProfile {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub dark: AppearanceVariant,
    #[serde(default)]
    pub light: AppearanceVariant,
    // 兼容旧版单轨方案的反序列化字段（normalize 时自动迁入 dark 或 light）
    #[serde(default, skip_serializing, rename = "base")]
    legacy_base: Option<AppearanceBase>,
    #[serde(default, skip_serializing, rename = "background")]
    legacy_background: Option<AppearanceBackgroundConfig>,
    #[serde(default, skip_serializing, rename = "colors")]
    legacy_colors: Option<AppearanceColorOverrides>,
}

impl AppearanceProfile {
    pub fn new_default(id: String, name: String) -> Self {
        Self {
            id,
            name,
            dark: AppearanceVariant::default(),
            light: AppearanceVariant::default(),
            legacy_base: None,
            legacy_background: None,
            legacy_colors: None,
        }
    }

    pub fn variant(&self, is_dark: bool) -> &AppearanceVariant {
        if is_dark {
            &self.dark
        } else {
            &self.light
        }
    }

    pub fn variant_mut(&mut self, is_dark: bool) -> &mut AppearanceVariant {
        if is_dark {
            &mut self.dark
        } else {
            &mut self.light
        }
    }

    /// 将背景配置同步写入深色与浅色两轨（同一套方案内背景材质共享，深/浅颜色各自独立）
    pub fn set_shared_background(&mut self, bg: AppearanceBackgroundConfig) {
        self.dark.background = bg.clone();
        self.light.background = bg;
    }

    pub fn normalize(&mut self) {
        self.id = self.id.trim().to_string();
        self.name = self.name.trim().chars().take(48).collect();
        let is_builtin = is_builtin_preset_id(&self.id);
        if self.legacy_background.is_some() || self.legacy_colors.is_some() {
            let target_dark = self
                .legacy_base
                .take()
                .unwrap_or(AppearanceBase::Dark)
                .is_dark();
            let legacy_bg = self.legacy_background.take();
            let legacy_colors = self.legacy_colors.take();
            if let Some(bg) = legacy_bg {
                if is_builtin {
                    self.variant_mut(target_dark).background = bg;
                } else {
                    self.set_shared_background(bg);
                }
            }
            if let Some(colors) = legacy_colors {
                self.variant_mut(target_dark).colors = colors;
            }
        }
        self.dark.normalize();
        self.light.normalize();
        // 自动补齐旧版仅在一侧配置了背景材质的用户自建方案，但绝不跨轨覆盖颜色
        if !is_builtin {
            let default_bg = AppearanceBackgroundConfig::default();
            if self.dark.background == default_bg && self.light.background != default_bg {
                self.dark.background = self.light.background.clone();
            } else if self.light.background == default_bg && self.dark.background != default_bg {
                self.light.background = self.dark.background.clone();
            }
        }
    }
}

/// 单文件 JSON 导出/导入包装格式
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct AppearanceExportFile {
    pub format: String,
    pub version: u32,
    pub profile: AppearanceProfile,
}

impl AppearanceExportFile {
    pub fn from_profile(profile: AppearanceProfile) -> Self {
        Self {
            format: APPEARANCE_EXPORT_FORMAT.to_string(),
            version: APPEARANCE_EXPORT_VERSION,
            profile,
        }
    }

    pub fn validate(&mut self) -> Result<(), &'static str> {
        if self.format != APPEARANCE_EXPORT_FORMAT || self.version != APPEARANCE_EXPORT_VERSION {
            return Err("invalid_format");
        }
        self.profile.normalize();
        if self.profile.name.is_empty() {
            return Err("empty_name");
        }
        Ok(())
    }
}

/// 内置预置外观方案 ID 前缀（恢复默认时仅还原/补回该前缀方案，不删除用户自建方案）
pub const BUILTIN_PRESET_ID_PREFIX: &str = "builtin_";

/// 判断给定方案 ID 是否属于软件内置预置方案
pub fn is_builtin_preset_id(id: &str) -> bool {
    id.starts_with(BUILTIN_PRESET_ID_PREFIX)
}

fn make_core_variant(
    accent: &str,
    bg_primary: &str,
    bg_panel: &str,
    text_primary: &str,
    text_secondary: &str,
) -> AppearanceVariant {
    AppearanceVariant {
        background: AppearanceBackgroundConfig::default(),
        colors: AppearanceColorOverrides {
            accent: Some(accent.to_string()),
            bg_primary: Some(bg_primary.to_string()),
            bg_panel: Some(bg_panel.to_string()),
            text_primary: Some(text_primary.to_string()),
            text_secondary: Some(text_secondary.to_string()),
            ..Default::default()
        },
    }
}

fn make_preset(
    id: &str,
    name: &str,
    light: AppearanceVariant,
    dark: AppearanceVariant,
) -> AppearanceProfile {
    let mut p = AppearanceProfile::new_default(id.to_string(), name.to_string());
    p.light = light;
    p.dark = dark;
    p
}

/// 软件内置的 8 套深浅双变体基础配色方案（均仅覆写基础 5 色，对比度已校验）
pub fn builtin_appearance_presets() -> Vec<AppearanceProfile> {
    vec![
        make_preset(
            "builtin_amber_paper",
            "暖咖纸墨",
            make_core_variant("#b45309", "#f6f1e7", "#ede5d6", "#2b241d", "#75675a"),
            make_core_variant("#c96f22", "#181512", "#211d19", "#efe7dc", "#9e9183"),
        ),
        make_preset(
            "builtin_celadon_pine",
            "青瓷雾松",
            make_core_variant("#0f766e", "#eef4f2", "#e2ece9", "#1a2b28", "#5c726d"),
            make_core_variant("#0f9d90", "#111921", "#18232e", "#e2edf2", "#859baa"),
        ),
        make_preset(
            "builtin_rose_vinyl",
            "暮山粉黛",
            make_core_variant("#be4d6b", "#f8f2f3", "#f0e6e8", "#2e2126", "#7c656d"),
            make_core_variant("#d64866", "#171316", "#211b20", "#f0e6ea", "#9c8993"),
        ),
        make_preset(
            "builtin_cobalt_film",
            "晴空胶片",
            make_core_variant("#2563eb", "#f0f4f8", "#e4ecf4", "#172234", "#5a6c82"),
            make_core_variant("#3b82f6", "#101724", "#172133", "#e6eef8", "#8b9cb5"),
        ),
        make_preset(
            "builtin_olive_moss",
            "苔藓茶室",
            make_core_variant("#4d7c0f", "#f3f4ec", "#e7e9dc", "#23281b", "#646c57"),
            make_core_variant("#6d9b22", "#151812", "#1e231a", "#e8ecdf", "#949e84"),
        ),
        make_preset(
            "builtin_sunset_clay",
            "落日陶土",
            make_core_variant("#c2410c", "#faf3ef", "#f1e5de", "#2e1e18", "#7d6258"),
            make_core_variant("#ea6c1f", "#1c1412", "#261c19", "#f3e7e1", "#a88e84"),
        ),
        make_preset(
            "builtin_wisteria_mist",
            "紫藤烟岚",
            make_core_variant("#7e22ce", "#f5f2fa", "#ebe4f5", "#241b30", "#6c5e80"),
            make_core_variant("#9b5de5", "#161221", "#201a30", "#ece6f7", "#9a8db3"),
        ),
        make_preset(
            "builtin_monochrome_ink",
            "极简素墨",
            make_core_variant("#27272a", "#f5f5f5", "#eaeaea", "#18181b", "#63636b"),
            make_core_variant("#71717a", "#121214", "#1b1b1e", "#f4f4f5", "#94949c"),
        ),
    ]
}

/// 持久化外观设置（共用方案池 + 深/浅外观各自独立绑定启用方案 ID）
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct AppearanceSettings {
    #[serde(default)]
    pub active_dark_profile_id: Option<String>,
    #[serde(default)]
    pub active_light_profile_id: Option<String>,
    #[serde(default)]
    pub profiles: Vec<AppearanceProfile>,
    // 兼容单槽位旧格式（normalize 时若双轨均为空则迁入深/浅两轨）
    #[serde(default, skip_serializing, rename = "activeProfileId")]
    legacy_active_profile_id: Option<String>,
}

impl AppearanceSettings {
    pub fn normalize(&mut self) {
        let mut seen = std::collections::HashSet::new();
        self.profiles.retain_mut(|p| {
            p.normalize();
            if p.id.is_empty() || p.name.is_empty() || !seen.insert(p.id.clone()) {
                return false;
            }
            true
        });
        if self.profiles.len() > MAX_APPEARANCE_PROFILES {
            self.profiles.truncate(MAX_APPEARANCE_PROFILES);
        }
        let legacy = self.legacy_active_profile_id.take();
        if self.active_dark_profile_id.is_none() && self.active_light_profile_id.is_none() {
            if let Some(id) = legacy.filter(|id| self.profiles.iter().any(|p| p.id == *id)) {
                self.active_dark_profile_id = Some(id.clone());
                self.active_light_profile_id = Some(id);
            }
        }
        if let Some(ref id) = self.active_dark_profile_id {
            if !self.profiles.iter().any(|p| p.id == *id) {
                self.active_dark_profile_id = None;
            }
        }
        if let Some(ref id) = self.active_light_profile_id {
            if !self.profiles.iter().any(|p| p.id == *id) {
                self.active_light_profile_id = None;
            }
        }
    }

    /// 启动时同步 8 套内置只读预置方案到列表头部，同时完整保留用户自建方案
    pub fn sync_builtin_presets(&mut self) {
        let user_profiles: Vec<AppearanceProfile> = self
            .profiles
            .iter()
            .filter(|p| !is_builtin_preset_id(&p.id))
            .cloned()
            .collect();
        let mut rebuilt = builtin_appearance_presets();
        rebuilt.extend(user_profiles);
        if rebuilt.len() > MAX_APPEARANCE_PROFILES {
            rebuilt.truncate(MAX_APPEARANCE_PROFILES);
        }
        self.profiles = rebuilt;
        self.normalize();
    }

    pub fn active_profile_id(&self, is_dark: bool) -> Option<&str> {
        if is_dark {
            self.active_dark_profile_id.as_deref()
        } else {
            self.active_light_profile_id.as_deref()
        }
    }

    pub fn active_profile(&self, is_dark: bool) -> Option<&AppearanceProfile> {
        let id = self.active_profile_id(is_dark)?;
        self.profiles.iter().find(|p| p.id == id)
    }

    pub fn set_active_profile_id(&mut self, is_dark: bool, id: Option<String>) {
        let valid = id.filter(|target| self.profiles.iter().any(|p| p.id == *target));
        if is_dark {
            self.active_dark_profile_id = valid;
        } else {
            self.active_light_profile_id = valid;
        }
    }

    pub fn find_profile(&self, id: &str) -> Option<&AppearanceProfile> {
        self.profiles.iter().find(|p| p.id == id)
    }

    pub fn find_profile_mut(&mut self, id: &str) -> Option<&mut AppearanceProfile> {
        self.profiles.iter_mut().find(|p| p.id == id)
    }

    pub fn is_name_taken(&self, name: &str, exclude_id: Option<&str>) -> bool {
        let norm = name.trim().to_lowercase();
        self.profiles
            .iter()
            .any(|p| exclude_id.is_none_or(|ex| p.id != ex) && p.name.trim().to_lowercase() == norm)
    }

    pub fn unique_profile_name(&self, base_prefix: &str) -> String {
        let prefix = base_prefix.trim();
        for n in 1..=999 {
            let candidate = format!("{prefix} {n}");
            if !self.is_name_taken(&candidate, None) {
                return candidate;
            }
        }
        format!("{prefix} {}", create_profile_id())
    }
}

/// 生成唯一的自定义外观方案 ID
pub fn create_profile_id() -> String {
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::time::{SystemTime, UNIX_EPOCH};
    static SEQ: AtomicU64 = AtomicU64::new(1);
    let ms = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0);
    let seq = SEQ.fetch_add(1, Ordering::Relaxed);
    format!("ap_{ms:x}_{seq:x}")
}

/// 插件通用持久化状态（业务无关：仅记录启用顺序与各插件通用 KV 配置）
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct PluginsState {
    /// 已启用的插件 ID 列表（顺序即槽位优先级顺序）
    #[serde(default)]
    pub enabled_ids: Vec<String>,
    /// 各插件的通用配置键值：plugin_id -> (key -> value)
    #[serde(default)]
    pub configs: HashMap<String, HashMap<String, String>>,
}

/// 联网缓存但尚未正式下载的曲目元信息（用于后续正式下载时回传 `search_action` 并迁移曲目路径）
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct PendingDownload {
    /// 产生该缓存曲目的插件 ID
    #[serde(default)]
    pub plugin_id: String,
    /// 插件搜索结果条目 ID
    #[serde(default)]
    pub item_id: String,
    /// 触发缓存时的搜索词
    #[serde(default)]
    pub query: String,
    /// 插件最近一次 `search.results` 返回的不透明 state，原样回传
    #[serde(default)]
    pub state: serde_json::Value,
    /// 该条目的 role=download 动作 ID
    #[serde(default)]
    pub download_action_id: String,
    /// 缓存文件绝对路径
    #[serde(default)]
    pub cache_path: String,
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
    pub font_family: Option<String>,
    #[serde(default = "default_ui_font_scale")]
    pub ui_font_scale: u32,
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
    #[serde(default)]
    pub appearance: AppearanceSettings,
    #[serde(default)]
    pub plugins: PluginsState,
    /// 联网缓存曲目待正式下载映射：曲目 ID -> pending 元信息（旧 state 缺省为空）
    #[serde(default)]
    pub pending_downloads: HashMap<String, PendingDownload>,
    #[serde(default = "default_auto_check_updates")]
    pub auto_check_updates: bool,
    /// 应用内、系统全局快捷键与媒体键/SMTC 配置
    #[serde(default)]
    pub shortcuts: crate::utils::shortcuts::ShortcutSettings,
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
            mode: "loop-all".to_string(),
            language: default_language(),
            theme: default_theme(),
            close_behavior: default_close_behavior(),
            accent_color: default_accent_color(),
            font_family: None,
            ui_font_scale: DEFAULT_UI_FONT_SCALE,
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
            appearance: AppearanceSettings::default(),
            plugins: PluginsState::default(),
            pending_downloads: HashMap::new(),
            auto_check_updates: default_auto_check_updates(),
            shortcuts: crate::utils::shortcuts::ShortcutSettings::default(),
        }
    }
}

/// 扫描结果统计
#[derive(Debug, Clone)]
pub struct ScanResult {
    pub tracks: Vec<Track>,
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_are_system_language_theme_and_tray_on_close() {
        let state = PersistedState::default();
        assert_eq!(state.version, 1);
        assert_eq!(state.language, "system");
        assert_eq!(state.theme, "system");
        assert_eq!(state.close_behavior, "tray");
        assert_eq!(state.accent_color, "default");
        assert!(!state.eq.enabled);
        assert_eq!(state.eq.gains, vec![0.0; 10]);
        assert_eq!(state.eq.active_preset_id.as_deref(), Some("flat"));
        assert!(!state.desktop_lyrics_enabled);
        assert_eq!(state.desktop_lyrics_font_size, 24);
        assert!(state.desktop_lyrics_position.is_none());
        assert!(state.plugins.enabled_ids.is_empty());
        assert!(state.plugins.configs.is_empty());
        assert_eq!(
            state.window,
            WindowState {
                width: 900,
                height: 600,
                maximized: false,
            }
        );
    }

    #[test]
    fn missing_optional_fields_deserialize_with_safe_defaults() {
        let json = r#"{"version":1,"volume":0.7,"mode":"sequential"}"#;
        let state: PersistedState = serde_json::from_str(json).unwrap();
        assert_eq!(state.language, "system");
        assert_eq!(state.theme, "system");
        assert_eq!(state.close_behavior, "tray");
        assert_eq!(state.accent_color, "default");
        assert!(state.tracks.is_empty());
        assert!(state.playlists.is_empty());
        assert!(state.favorite_track_ids.is_empty());
        assert!(!state.eq.enabled);
        assert_eq!(state.desktop_lyrics_font_size, 24);
    }

    #[test]
    fn explicit_favorites_eq_accent_and_desktop_lyrics_are_preserved() {
        let json = r##"{
            "version": 1,
            "volume": 0.8,
            "mode": "shuffle",
            "language": "en",
            "theme": "dark",
            "closeBehavior": "exit",
            "accentColor": "#06b6d4",
            "favoriteTrackIds": ["id1", "id2"],
            "activePlaylistId": "__favorites__",
            "playingFromPlaylistId": "__favorites__",
            "eq": {
                "enabled": true,
                "gains": [3,0,0,0,0,0,0,0,0,-2],
                "activePresetId": null,
                "customPresets": [{"id": "c1", "name": "MyEQ", "gains": [1,2,3,4,5,6,7,8,9,10], "builtin": false}]
            },
            "desktopLyricsEnabled": true,
            "desktopLyricsFontSize": 32,
            "desktopLyricsPosition": {"x": 120, "y": -40}
        }"##;
        let state: PersistedState = serde_json::from_str(json).unwrap();
        assert_eq!(state.language, "en");
        assert_eq!(state.theme, "dark");
        assert_eq!(state.close_behavior, "exit");
        assert_eq!(state.accent_color, "#06b6d4");
        assert_eq!(state.favorite_track_ids, vec!["id1", "id2"]);
        assert_eq!(state.active_playlist_id.as_deref(), Some("__favorites__"));
        assert!(state.eq.enabled);
        assert_eq!(state.eq.gains[0], 3.0);
        assert_eq!(state.eq.gains[9], -2.0);
        assert_eq!(state.eq.custom_presets.len(), 1);
        assert!(state.desktop_lyrics_enabled);
        assert_eq!(state.desktop_lyrics_font_size, 32);
        assert_eq!(
            state.desktop_lyrics_position,
            Some(LyricPosition { x: 120, y: -40 })
        );
    }

    #[test]
    fn ui_font_scale_normalizes_zero_and_clamps_range() {
        assert_eq!(normalize_ui_font_scale(0), DEFAULT_UI_FONT_SCALE);
        assert_eq!(normalize_ui_font_scale(50), MIN_UI_FONT_SCALE);
        assert_eq!(normalize_ui_font_scale(100), 100);
        assert_eq!(normalize_ui_font_scale(115), 115);
        assert_eq!(normalize_ui_font_scale(200), MAX_UI_FONT_SCALE);
    }

    #[test]
    fn window_state_serde_backward_compat_and_explicit_maximized() {
        let legacy: WindowState = serde_json::from_str(r#"{"width":1100,"height":720}"#).unwrap();
        assert_eq!(
            legacy,
            WindowState {
                width: 1100,
                height: 720,
                maximized: false,
            }
        );

        let maxed: WindowState =
            serde_json::from_str(r#"{"width":1100,"height":720,"maximized":true}"#).unwrap();
        assert_eq!(
            maxed,
            WindowState {
                width: 1100,
                height: 720,
                maximized: true,
            }
        );
    }

    #[test]
    fn window_state_sanitized_repairs_zero_and_clamps_bounds() {
        assert_eq!(
            WindowState {
                width: 0,
                height: 0,
                maximized: true,
            }
            .sanitized(),
            WindowState {
                width: 900,
                height: 600,
                maximized: true,
            }
        );
        assert_eq!(
            WindowState {
                width: 300,
                height: 200,
                maximized: false,
            }
            .sanitized(),
            WindowState {
                width: 600,
                height: 400,
                maximized: false,
            }
        );
        assert_eq!(
            WindowState {
                width: 1280,
                height: 800,
                maximized: false,
            }
            .sanitized(),
            WindowState {
                width: 1280,
                height: 800,
                maximized: false,
            }
        );
    }

    #[test]
    fn window_state_apply_native_state_guards_minimized_and_maximized() {
        let mut ws = WindowState {
            width: 1080,
            height: 720,
            maximized: false,
        };
        // 最小化时不得修改尺寸与最大化状态
        assert!(!ws.apply_native_state(true, false, Some((0, 0))));
        assert_eq!(
            ws,
            WindowState {
                width: 1080,
                height: 720,
                maximized: false,
            }
        );
        // 最大化时只更新 maximized，保留普通态尺寸
        assert!(ws.apply_native_state(false, true, Some((1920, 1080))));
        assert_eq!(
            ws,
            WindowState {
                width: 1080,
                height: 720,
                maximized: true,
            }
        );
        // 最小化（从最大化态）同样不得修改任何字段
        assert!(!ws.apply_native_state(true, false, None));
        assert_eq!(
            ws,
            WindowState {
                width: 1080,
                height: 720,
                maximized: true,
            }
        );
        // 还原普通态时更新合法尺寸
        assert!(ws.apply_native_state(false, false, Some((1200, 760))));
        assert_eq!(
            ws,
            WindowState {
                width: 1200,
                height: 760,
                maximized: false,
            }
        );
        // 忽略小于最小尺寸的异常值
        assert!(!ws.apply_native_state(false, false, Some((160, 28))));
        assert_eq!(
            ws,
            WindowState {
                width: 1200,
                height: 760,
                maximized: false,
            }
        );
    }

    #[test]
    fn plugins_state_ignores_legacy_active_theme_field() {
        let legacy: PluginsState = serde_json::from_str(
            r#"{"enabledIds":["fmp-lrc"],"configs":{},"activeTheme":{"pluginId":"old","themeId":"x"}}"#,
        )
        .unwrap();
        assert_eq!(legacy.enabled_ids, vec!["fmp-lrc".to_string()]);
    }

    #[test]
    fn appearance_settings_normalize_migrates_legacy_and_cleans_invalid_entries() {
        let legacy_json = r##"{
            "activeDarkProfileId": "p_light",
            "profiles": [
                {
                    "id": "p_light",
                    "name": "  晨光  ",
                    "base": "light",
                    "background": {
                        "mode": "wallpaper",
                        "imagePath": "   ",
                        "blur": 999.0,
                        "scrim": -1.0
                    },
                    "colors": {
                        "accent": "#AABBCC",
                        "bgPrimary": "not-a-color"
                    }
                },
                {
                    "id": "p_light",
                    "name": "重复ID"
                },
                {
                    "id": "",
                    "name": "空ID"
                }
            ]
        }"##;
        let mut s: AppearanceSettings = serde_json::from_str(legacy_json).unwrap();
        s.normalize();
        assert_eq!(s.profiles.len(), 1);
        assert_eq!(s.active_dark_profile_id.as_deref(), Some("p_light"));
        assert_eq!(s.active_light_profile_id, None);
        let p = &s.profiles[0];
        assert_eq!(p.name, "晨光");
        assert_eq!(p.light.background.mode, BackgroundMode::Wallpaper);
        assert_eq!(p.light.background.image_path, None);
        assert_eq!(p.light.background.blur, 40.0);
        assert_eq!(p.light.background.scrim, 0.0);
        assert_eq!(p.light.colors.accent.as_deref(), Some("#aabbcc"));
        assert_eq!(p.light.colors.bg_primary, None);
        // 用户自建方案：背景材质共享，但深浅颜色各自独立
        assert_eq!(p.dark.background, p.light.background);
        assert_eq!(p.dark.background.mode, BackgroundMode::Wallpaper);
        assert_eq!(p.dark.background.blur, 40.0);
        assert_eq!(p.dark.background.scrim, 0.0);
        assert_eq!(p.dark.colors.accent, None);

        // 深浅两轨可分别绑定不同方案，任意方案均可通用
        s.profiles.push(AppearanceProfile::new_default(
            "p_dark".to_string(),
            "夜色".to_string(),
        ));
        s.set_active_profile_id(true, Some("p_dark".to_string()));
        s.set_active_profile_id(false, Some("p_light".to_string()));
        assert_eq!(s.active_profile_id(true), Some("p_dark"));
        assert_eq!(s.active_profile_id(false), Some("p_light"));
        assert_eq!(
            s.active_profile(true).map(|p| p.name.as_str()),
            Some("夜色")
        );
        assert_eq!(
            s.active_profile(false).map(|p| p.name.as_str()),
            Some("晨光")
        );

        // 旧版单槽位 activeProfileId 自动迁入深/浅两轨
        let single_json = r##"{
            "activeProfileId": "p_shared",
            "profiles": [
                { "id": "p_shared", "name": "通用方案" }
            ]
        }"##;
        let mut migrated: AppearanceSettings = serde_json::from_str(single_json).unwrap();
        migrated.normalize();
        assert_eq!(migrated.active_profile_id(true), Some("p_shared"));
        assert_eq!(migrated.active_profile_id(false), Some("p_shared"));

        // 指向不存在方案 ID 时清空
        s.active_dark_profile_id = Some("missing".to_string());
        s.active_light_profile_id = Some("missing".to_string());
        s.normalize();
        assert_eq!(s.active_profile_id(true), None);
        assert_eq!(s.active_profile_id(false), None);
    }

    #[test]
    fn sync_builtin_presets_keeps_factory_presets_and_user_profiles() {
        let mut s = AppearanceSettings::default();
        s.profiles.push(AppearanceProfile::new_default(
            "user_custom_1".to_string(),
            "我的自建".to_string(),
        ));
        s.sync_builtin_presets();
        assert_eq!(s.profiles.len(), 9);
        assert!(s.profiles.iter().any(|p| p.id == "user_custom_1"));

        // 模拟旧数据里预置被改坏或缺失，启动同步应自动还原并保留用户自建方案
        s.profiles.retain(|p| p.id != "builtin_rose_vinyl");
        if let Some(p) = s.find_profile_mut("builtin_amber_paper") {
            p.name = "改名".to_string();
            p.dark.colors.accent = Some("#000000".to_string());
        }
        s.sync_builtin_presets();
        assert_eq!(s.profiles.len(), 9);
        assert!(s.find_profile("builtin_rose_vinyl").is_some());
        assert!(s.find_profile("user_custom_1").is_some());
        assert_eq!(
            s.find_profile("builtin_amber_paper")
                .map(|p| p.name.as_str()),
            Some("暖咖纸墨")
        );
    }

    #[test]
    fn appearance_export_file_roundtrip_and_validation() {
        let mut profile = AppearanceProfile::new_default("p1".to_string(), "夜雾".to_string());
        profile.set_shared_background(AppearanceBackgroundConfig {
            mode: BackgroundMode::Wallpaper,
            ..Default::default()
        });
        profile.dark.colors.accent = Some("#38bdf8".to_string());
        profile.light.colors.accent = Some("#0284c7".to_string());
        let file = AppearanceExportFile::from_profile(profile.clone());
        let json = serde_json::to_string(&file).unwrap();
        let mut decoded: AppearanceExportFile = serde_json::from_str(&json).unwrap();
        assert!(decoded.validate().is_ok());
        assert_eq!(decoded.profile, profile);

        let mut bad = AppearanceExportFile {
            format: "other".to_string(),
            version: 1,
            profile,
        };
        assert_eq!(bad.validate(), Err("invalid_format"));
    }

    #[test]
    fn user_profile_shares_background_across_tracks_while_keeping_colors_independent() {
        let mut user =
            AppearanceProfile::new_default("prof_custom".to_string(), "晨雾".to_string());
        user.light.background.mode = BackgroundMode::Wallpaper;
        user.light.background.blur = 22.0;
        user.light.background.panel_opacity = 0.62;
        user.light.colors.accent = Some("#0ea5e9".to_string());
        user.light.colors.bg_primary = Some("#f6f8fa".to_string());
        user.normalize();
        assert_eq!(user.dark.background, user.light.background);
        assert_eq!(user.dark.background.mode, BackgroundMode::Wallpaper);
        assert_eq!(user.dark.background.blur, 22.0);
        assert_eq!(user.dark.background.panel_opacity, 0.62);
        // 颜色不跨轨覆盖，避免浅色底色/深色底色互相污染
        assert_eq!(user.dark.colors.bg_primary, None);
        assert_eq!(user.dark.colors.accent, None);

        // 内置预置方案保持深浅双轨各自独立
        let mut builtin =
            AppearanceProfile::new_default("builtin_test".to_string(), "预置测试".to_string());
        builtin.light.background.mode = BackgroundMode::Wallpaper;
        builtin.light.colors.bg_primary = Some("#ffffff".to_string());
        builtin.normalize();
        assert_ne!(builtin.dark, builtin.light);
        assert_eq!(builtin.dark, AppearanceVariant::default());
    }
}
