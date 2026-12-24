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

/// 全局唯一激活的静态插件主题引用（一次只激活某一个插件的某一套主题）
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ActiveThemeRef {
    #[serde(default)]
    pub plugin_id: String,
    #[serde(default)]
    pub theme_id: String,
}

/// 插件通用持久化状态（业务无关：仅记录启用顺序、当前激活主题与各插件通用 KV 配置）
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct PluginsState {
    /// 已启用的插件 ID 列表（顺序即槽位优先级顺序）
    #[serde(default)]
    pub enabled_ids: Vec<String>,
    /// 各插件的通用配置键值：plugin_id -> (key -> value)
    #[serde(default)]
    pub configs: HashMap<String, HashMap<String, String>>,
    /// 当前激活的静态插件主题（None 表示使用原生默认主题）
    #[serde(default)]
    pub active_theme: Option<ActiveThemeRef>,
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
    fn plugins_state_active_theme_defaults_to_none_for_legacy_json() {
        let legacy: PluginsState =
            serde_json::from_str(r#"{"enabledIds":["aurora-night"],"configs":{}}"#).unwrap();
        assert_eq!(legacy.active_theme, None);
        assert_eq!(legacy.enabled_ids, vec!["aurora-night".to_string()]);

        let current: PluginsState = serde_json::from_str(
            r#"{"enabledIds":["prism"],"activeTheme":{"pluginId":"prism","themeId":"aurora-glass"}}"#,
        )
        .unwrap();
        assert_eq!(
            current.active_theme,
            Some(ActiveThemeRef {
                plugin_id: "prism".to_string(),
                theme_id: "aurora-glass".to_string(),
            })
        );
    }
}
