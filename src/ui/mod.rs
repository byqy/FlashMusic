//! Iced 0.13.1 多窗口守护进程应用框架、5 态平滑面板轨道与主窗口视图

pub mod icons;
pub mod theme;
pub mod views;
pub mod widgets;

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::time::{Duration, Instant};

use iced::event;
use iced::keyboard::{self, key::Named, Key, Modifiers};
use iced::mouse;
use iced::touch;
use iced::widget::canvas::{self, Canvas, Frame, Geometry, Gradient};
use iced::widget::{
    column, container, image as iced_image, mouse_area, row, scrollable, stack, text_input, Space,
};
use iced::{
    window, Alignment, Background, Color, ContentFit, Element, Length, Point, Rectangle, Renderer,
    Size, Subscription, Task, Theme,
};

use crate::audio::AudioEngine;
use crate::i18n::{resolve_language, texts, Texts};
use crate::services::default_apps::{self, DefaultAppStatus};
use crate::services::file_ops::{self, RenameError};
use crate::services::fonts::{self, SystemFontItem};
use crate::services::plugins::{
    self, parse_hex_rgba, resolve_plugin_config, validate_import_audio_path,
    validate_lyric_content, AppearanceBackground, AppearancePatch, HostEffect, PluginHook,
    PluginHostContext, PluginModalSchema, PluginPack, PluginRequest, PluginStreamEvent,
    PluginTrackContext, SlotMount, UiNode, PLUGIN_API_VERSION,
};
use crate::services::scanner;
use crate::services::single_instance;
use crate::services::updater::{self, DownloadEvent, UpdateCheckOutcome};
use crate::state::{PlayerState, SideContent};
use crate::storage;
use crate::ui::theme::UiPalette;
use crate::ui::views::lyrics_panel::{self, LYRIC_LINE_HEIGHT};
use crate::ui::views::mini_player;
use crate::ui::views::player_controls;
use crate::ui::views::playlist_sidebar::{
    self, create_playlist_input_id, rename_playlist_input_id,
};
use crate::ui::views::plugin_modal::{self, plugin_modal_input_id, MountedSlotItem};
use crate::ui::views::settings_view::{
    self, eq_preset_input_id, font_search_input_id, SettingsTab,
};
use crate::ui::views::song_list::{
    self, menu_create_playlist_input_id, rename_track_input_id, song_list_scroll_id, ROW_HEIGHT,
};
use crate::ui::views::title_bar::{self, search_input_id, search_target_widths};
use crate::ui::widgets::sidebar_handle;
use crate::utils::equalizer::{is_preset_name_taken, MAX_CUSTOM_PRESETS};
use crate::utils::lyrics::{
    find_active_line_index, lyric_base_name, lyric_fill_progress, parse_lrc, to_lrc_path,
};
use crate::utils::playlist::{is_playlist_name_taken, normalize_playlist_name};
use crate::win;
use crate::win::desktop_lyrics::{DesktopLyricsEvent, DesktopLyricsHandle, DesktopLyricsSnapshot};
#[cfg(target_os = "windows")]
use crate::win::taskbar::TaskbarToolbar;
use crate::win::taskbar::{init_taskbar_channel, TaskbarAction};
use crate::win::tray::{self, SystemTray, TrayAppEvent};

/// 面板标识（用于悬停显示对应面板边缘的梯形把手）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PanelKind {
    Playlists,
    Songs,
    Lyrics,
}

/// 边缘把手槽位标识（用于区分把手自身悬停高亮）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HandleSlot {
    PlaylistsRight,
    SongsLeft,
    SongsRight,
    LyricsLeft,
}

impl HandleSlot {
    const fn index(self) -> usize {
        match self {
            HandleSlot::PlaylistsRight => 0,
            HandleSlot::SongsLeft => 1,
            HandleSlot::SongsRight => 2,
            HandleSlot::LyricsLeft => 3,
        }
    }
}

/// 四处边缘梯形把手 1.5 秒平滑淡入淡出插值器
#[derive(Debug, Clone, Copy)]
pub struct HandleFadeAnim {
    opacities: [f32; 4],
    targets: [f32; 4],
    last_tick: Option<Instant>,
}

impl HandleFadeAnim {
    const FADE_DURATION_SECS: f32 = 1.5;

    fn new() -> Self {
        Self {
            opacities: [0.0; 4],
            targets: [0.0; 4],
            last_tick: None,
        }
    }

    fn sync_targets(
        &mut self,
        hovered_panel: Option<PanelKind>,
        hovered_handle: Option<HandleSlot>,
    ) {
        let next = [
            if hovered_panel == Some(PanelKind::Playlists)
                || hovered_handle == Some(HandleSlot::PlaylistsRight)
            {
                1.0
            } else {
                0.0
            },
            if hovered_panel == Some(PanelKind::Songs)
                || hovered_handle == Some(HandleSlot::SongsLeft)
            {
                1.0
            } else {
                0.0
            },
            if hovered_panel == Some(PanelKind::Songs)
                || hovered_handle == Some(HandleSlot::SongsRight)
            {
                1.0
            } else {
                0.0
            },
            if hovered_panel == Some(PanelKind::Lyrics)
                || hovered_handle == Some(HandleSlot::LyricsLeft)
            {
                1.0
            } else {
                0.0
            },
        ];
        if next != self.targets {
            self.targets = next;
            if self.last_tick.is_none() {
                self.last_tick = Some(Instant::now());
            }
        }
    }

    fn tick(&mut self, now: Instant) {
        let dt = self
            .last_tick
            .map(|prev| now.saturating_duration_since(prev).as_secs_f32())
            .unwrap_or(0.016)
            .clamp(0.0, 0.1);
        let step = dt / Self::FADE_DURATION_SECS;
        let mut active = false;
        for i in 0..4 {
            let diff = self.targets[i] - self.opacities[i];
            if diff.abs() <= step {
                self.opacities[i] = self.targets[i];
            } else {
                self.opacities[i] = (self.opacities[i] + diff.signum() * step).clamp(0.0, 1.0);
                active = true;
            }
        }
        self.last_tick = if active { Some(now) } else { None };
    }

    fn is_animating(&self) -> bool {
        (0..4).any(|i| (self.targets[i] - self.opacities[i]).abs() > 0.001)
    }

    fn opacity(&self, slot: HandleSlot) -> f32 {
        let t = self.opacities[slot.index()].clamp(0.0, 1.0);
        // 平滑 S 曲线（smoothstep）让 1.5s 淡入淡出更柔和自然
        t * t * (3.0 - 2.0 * t)
    }
}

/// 三面板宽度 280ms 缓动插值器
#[derive(Debug, Clone, Copy)]
struct PanelWidthAnim {
    from: [f32; 3],
    target: [f32; 3],
    current: [f32; 3],
    started_at: Option<Instant>,
}

impl PanelWidthAnim {
    const DURATION_SECS: f32 = 0.28;

    fn new(initial: [f32; 3]) -> Self {
        Self {
            from: initial,
            target: initial,
            current: initial,
            started_at: None,
        }
    }

    fn set_target(&mut self, next_target: [f32; 3], animate: bool) {
        if !animate {
            self.from = next_target;
            self.target = next_target;
            self.current = next_target;
            self.started_at = None;
            return;
        }
        let changed = (0..3).any(|i| (self.target[i] - next_target[i]).abs() > 0.5);
        if changed {
            self.from = self.current;
            self.target = next_target;
            self.started_at = Some(Instant::now());
        }
    }

    fn is_animating(&self) -> bool {
        self.started_at.is_some()
    }

    fn tick(&mut self, now: Instant, total_w: f32) {
        let Some(start) = self.started_at else {
            return;
        };
        let t = (now.saturating_duration_since(start).as_secs_f32() / Self::DURATION_SECS)
            .clamp(0.0, 1.0);
        // cubic-bezier(0.22, 0.61, 0.36, 1) 近似 easeOutCubic
        let eased = 1.0 - (1.0 - t).powi(3);
        let w0 = self.from[0] + (self.target[0] - self.from[0]) * eased;
        let w1 = self.from[1] + (self.target[1] - self.from[1]) * eased;
        let w2 = (total_w - w0 - w1).max(0.0);
        self.current = [w0, w1, w2];
        if t >= 1.0 {
            self.current = self.target;
            self.started_at = None;
        }
    }
}

/// 搜索框 180ms 宽度插值器
#[derive(Debug, Clone, Copy)]
struct SearchWidthAnim {
    from: f32,
    target: f32,
    current: f32,
    started_at: Option<Instant>,
}

impl SearchWidthAnim {
    const DURATION_SECS: f32 = 0.18;

    fn new(initial: f32) -> Self {
        Self {
            from: initial,
            target: initial,
            current: initial,
            started_at: None,
        }
    }

    fn set_target(&mut self, next_target: f32, animate: bool) {
        if !animate {
            self.from = next_target;
            self.target = next_target;
            self.current = next_target;
            self.started_at = None;
            return;
        }
        if (self.target - next_target).abs() > 0.5 {
            self.from = self.current;
            self.target = next_target;
            self.started_at = Some(Instant::now());
        }
    }

    fn is_animating(&self) -> bool {
        self.started_at.is_some()
    }

    fn tick(&mut self, now: Instant) {
        let Some(start) = self.started_at else {
            return;
        };
        let t = (now.saturating_duration_since(start).as_secs_f32() / Self::DURATION_SECS)
            .clamp(0.0, 1.0);
        let eased = 1.0 - (1.0 - t).powi(3);
        self.current = self.from + (self.target - self.from) * eased;
        if t >= 1.0 {
            self.current = self.target;
            self.started_at = None;
        }
    }
}

/// 计算 5 态面板布局下 `[歌单, 歌曲, 歌词]` 的精确目标宽度（之和恒等于 total_w）
pub fn compute_panel_targets(
    main_is_lyrics: bool,
    side_content: SideContent,
    total_w: f32,
) -> [f32; 3] {
    let total = total_w.max(0.0);
    let side_w = 250.0_f32.min(total);
    let w_playlists = if side_content == SideContent::Playlists {
        side_w
    } else {
        0.0
    };
    let w_songs = if !main_is_lyrics {
        (total - w_playlists).max(0.0)
    } else if side_content == SideContent::Songs {
        side_w
    } else {
        0.0
    };
    let w_lyrics = if !main_is_lyrics {
        0.0
    } else {
        (total - w_playlists - w_songs).max(0.0)
    };
    [w_playlists, w_songs, w_lyrics]
}

/// 全局应用消息
#[derive(Debug, Clone)]
pub enum Message {
    /// 主窗口打开完成
    MainWindowOpened(window::Id),
    /// 窗口句柄就绪（用于 Win11 圆角与任务栏缩略图）
    MainWindowHwndReady(Option<isize>),
    /// 窗口尺寸变化
    WindowResized(window::Id, Size),
    /// 同步窗口最大化状态
    MaximizedSynced(bool),
    /// 拖动窗口标题栏
    DragWindow,
    /// 最小化主窗口
    MinimizeWindow,
    /// 切换最大化/还原
    ToggleMaximize,
    /// 关闭按钮悬停态
    CloseButtonHovered(bool),
    /// 窗口关闭请求
    CloseRequested(window::Id),
    /// 切换设置页显示
    ToggleSettings,
    /// 搜索框被点击（展开并聚焦）
    FocusSearch,
    /// 搜索框悬停进入/离开（用于配合 GlobalMousePressed 捕获 text_input 内部点击）
    SearchBoxHovered(bool),
    /// 搜索框输入变更
    SearchInputChanged(String),
    /// 点击清空搜索（清空并保持展开与聚焦）
    ClearSearch,
    /// 点击定位当前播放歌曲（切回来源视图、清空搜索、释焦但保持搜索框宽度）
    LocateCurrent,
    /// 点击主体空白区（若搜索词为空则收窄搜索框）
    BodyBackgroundPressed,
    /// 面板悬停进入
    PanelEntered(PanelKind),
    /// 面板悬停离开（仅当与当前悬停面板一致时才清空，避免相邻面板切换竞态）
    PanelExited(PanelKind),
    /// 边缘把手悬停进入
    HandleEntered(HandleSlot),
    /// 边缘把手悬停离开
    HandleExited(HandleSlot),
    /// 5 态面板把手动作：主区左缘切换侧栏
    ToggleMainSidebar,
    /// 5 态面板把手动作：收起侧栏
    CollapseSidebar,
    /// 5 态面板把手动作：歌曲面板右缘进入歌词
    EnterLyrics,
    /// 5 态面板把手动作：紧凑歌曲侧栏左缘切到歌单侧栏
    ExpandPlaylistsOverSongs,
    /// 侧栏视图单击（350ms 内双击同一项自动触发起播）
    SidebarViewPressed(Option<String>),
    /// 侧栏歌单项悬停进入
    SidebarPlaylistEntered(String),
    /// 侧栏歌单项悬停离开（按 ID 精准匹配，避免从下往上移动时后触发的 on_exit 覆盖新悬停项）
    SidebarPlaylistExited(String),
    /// 侧栏开始重命名歌单
    SidebarStartRename(String),
    /// 侧栏重命名输入变更
    SidebarRenameInput(String),
    /// 侧栏确认重命名
    SidebarConfirmRename,
    /// 侧栏取消重命名
    SidebarCancelRename,
    /// 侧栏删除歌单（生成 6 秒撤销）
    SidebarDeletePlaylist(String),
    /// 侧栏撤销删除歌单
    SidebarUndoDelete,
    /// 侧栏开始新建歌单
    SidebarStartCreate,
    /// 侧栏新建歌单输入变更
    SidebarCreateInput(String),
    /// 侧栏确认新建歌单
    SidebarConfirmCreate,
    /// 侧栏取消新建歌单
    SidebarCancelCreate,
    /// 侧栏歌单列表滚动（唤醒 2000ms 自动隐藏滚动条）
    SidebarScrolled,
    /// 歌曲列表滚动（更新虚拟滚动偏移与视口高度，并立即关闭紧凑浮条）
    SongListScrolled(f32, f32),
    /// 歌曲行点击（350ms 内双击起播）
    SongRowClicked(String),
    /// 歌曲行悬停进入
    SongRowEntered(String, usize),
    /// 歌曲行悬停离开（按 ID 精准匹配，避免从下往上移动时后触发的 on_exit 覆盖新悬停行）
    SongRowExited(String),
    /// 紧凑模式行外悬浮条悬停进入/离开
    CompactFloatHovered(bool),
    /// 六点拖拽手柄按下开始拖拽
    SongDragStart(String),
    /// 全局鼠标移动（用于拖拽命中目标行与搜索框点击检测）
    GlobalCursorMoved(iced::Point),
    /// 全局鼠标左键按下（捕获 text_input 内部点击以立即展开搜索框）
    GlobalMousePressed(window::Id),
    /// 全局鼠标左键释放（提交拖拽排序）
    GlobalMouseReleased,
    /// 全局触摸按下（用于边缘横滑切换面板、关闭搜索框与拖拽排序）
    GlobalTouchPressed(window::Id, touch::Finger, iced::Point),
    /// 全局触摸移动（用于触摸拖拽排序与边缘横滑手势）
    GlobalTouchMoved(touch::Finger, iced::Point),
    /// 全局触摸抬起/中断（用于提交拖拽排序与收尾手势）
    GlobalTouchEnded(touch::Finger, iced::Point),
    /// 窗口失焦（取消拖拽、收起浮条；迷你窗失焦启动 320ms 自动关闭）
    WindowUnfocused(window::Id),
    /// 窗口重新获焦（停留在默认程序分组时自动刷新 5 种格式状态；迷你窗获焦取消自动关闭）
    WindowFocused(window::Id),
    /// 迷你窗打开完成
    MiniWindowOpened(window::Id),
    /// 迷你窗拖动标题栏
    MiniDragWindow,
    /// 迷你窗打开并聚焦主窗口
    MiniOpenMain,
    /// 迷你窗收藏当前曲
    MiniToggleFavorite,
    /// 托盘与任务栏事件轮询心跳
    BackgroundEventsTick(Instant),
    /// 行操作：添加到下一曲（延迟覆盖 + 300ms 动效）
    SongPlayNext(String),
    /// 行操作：切换收藏
    SongToggleFavorite(String),
    /// 行操作：打开 168px 歌单归属 Toggle 菜单
    SongOpenPlaylistMenu(String, usize),
    /// 关闭歌单归属菜单
    ClosePlaylistMenu,
    /// 歌单菜单内切换歌曲归属（加入/移出）
    PlaylistMenuToggle(String, String),
    /// 歌单菜单内开始新建歌单
    PlaylistMenuStartCreate,
    /// 歌单菜单内新建歌单输入
    PlaylistMenuCreateInput(String),
    /// 歌单菜单内确认新建歌单并直接加入该曲
    PlaylistMenuCreateConfirm,
    /// 歌单菜单内取消新建歌单（保持菜单打开）
    PlaylistMenuCreateCancel,
    /// 行操作：打开所在目录
    SongOpenFolder(String),
    /// 行操作：开始磁盘文件重命名
    SongStartRename(String),
    /// 歌曲重命名输入变更
    SongRenameInput(String),
    /// 确认磁盘文件重命名
    SongRenameConfirm,
    /// 取消磁盘文件重命名
    SongRenameCancel,
    /// 行操作：从当前视图移除（歌单移出 / 全部歌曲移除曲库）
    SongRemove(String),
    /// 空状态「添加歌曲」跳转到设置页音乐库分组
    OpenLibrarySettings,
    /// 底部控制栏：开始拖动进度条
    SeekStart(f64),
    /// 底部控制栏：拖动进度条预览
    SeekMove(f64),
    /// 底部控制栏：松手提交 seek
    SeekCommit(f64),
    /// 底部控制栏：点击曲目信息切换全宽歌词（状态 3）
    ToggleFullLyrics,
    /// 播放 / 暂停
    TogglePlay,
    /// 上一首
    PlayPrev,
    /// 下一首
    PlayNextTrack,
    /// 切换播放模式
    CyclePlayMode,
    /// 静音切换
    ToggleMute,
    /// 音量条拖动/释放
    VolumeChanged(f32, bool),
    /// 音量区悬停进入/离开
    VolumeHovered(bool),
    /// 歌词面板：点击某行跳转
    LyricsSeekTo(f64),
    /// 歌词面板：鼠标滚轮滚动
    LyricsWheelScrolled(f32),
    /// 设置页：切换分组
    SettingsSelectTab(SettingsTab),
    /// 设置页：返回主界面
    SettingsBack,
    /// 设置页：切换深浅主题
    SettingsSetTheme(&'static str),
    /// 设置页：设置主题色
    SettingsSetAccent(String),
    /// 设置页：选择系统已安装字体（None 恢复默认微软雅黑）
    SettingsSelectFont(Option<String>),
    /// 设置页：打开系统字体选择弹窗
    SettingsOpenFontPicker,
    /// 设置页：关闭系统字体选择弹窗
    SettingsCloseFontPicker,
    /// 设置页：系统字体搜索输入
    SettingsFontSearchInput(String),
    /// 设置页：展开/收起应用内现代 HSV 取色板
    SettingsPickCustomAccent,
    /// 设置页：HSV 取色板饱和度/明度变化（s, v, dragging）
    SettingsColorSvChanged(f32, f32, bool),
    /// 设置页：HSV 取色板色相条变化（h, dragging）
    SettingsColorHueChanged(f32, bool),
    /// 设置页：取色板 HEX 输入变更
    SettingsColorHexInput(String),
    /// 设置页：点击勾选确认保存取色板颜色
    SettingsColorPickerConfirm,
    /// 设置页：直接关闭/取消取色板（恢复打开前的主题色，不落盘）
    SettingsColorPickerCancel,
    /// 设置页：切换关闭行为
    SettingsSetCloseToTray(bool),
    /// 设置页：开关桌面歌词
    SettingsToggleDesktopLyrics,
    /// 设置页：桌面歌词字号拖动预览
    SettingsDesktopLyricsFontChanged(u32),
    /// 设置页：桌面歌词字号松手持久化
    SettingsDesktopLyricsFontReleased,
    /// 设置页：点击设为默认播放器（先弹确认框）
    SettingsRequestSetDefault,
    /// 设置页：确认框返回后执行跳转
    SettingsDefaultConfirmDone(bool),
    /// 设置页：手动刷新默认应用关联状态
    SettingsRefreshDefaultApps,
    /// 设置页：添加音乐文件夹
    SettingsAddMusicFolder,
    /// 设置页：文件夹多选返回并开始扫描
    SettingsMusicFoldersPicked(Vec<String>),
    /// 设置页：扫描曲库完成
    SettingsMusicScanFinished(crate::models::ScanResult),
    /// 设置页：移除音乐监控文件夹
    SettingsRemoveMusicFolder(String),
    /// 设置页：重新扫描音乐文件夹
    SettingsRescanMusic,
    /// 设置页：添加歌词文件夹
    SettingsAddLyricFolder,
    /// 设置页：歌词文件夹多选返回
    SettingsLyricFoldersPicked(Vec<String>),
    /// 设置页：移除歌词文件夹
    SettingsRemoveLyricFolder(String),
    /// 设置页：重新扫描歌词文件夹
    SettingsRescanLyrics,
    /// 设置页：清空列表（首次点击变为 ?，3 秒内二次点击真正清空）
    SettingsClearListClick,
    /// 设置页：切换 EQ 旁通开关（绑定 !eq.enabled）
    SettingsToggleEqBypass,
    /// 设置页：应用内置/自定义 EQ 预设
    SettingsApplyEqPreset(String),
    /// 设置页：删除自定义 EQ 预设
    SettingsDeleteEqPreset(String),
    /// 设置页：开始保存当前 EQ 为预设
    SettingsStartSaveEqPreset,
    /// 设置页：保存预设输入变更
    SettingsEqPresetInput(String),
    /// 设置页：确认保存预设
    SettingsEqPresetConfirm,
    /// 设置页：取消保存预设
    SettingsEqPresetCancel,
    /// 设置页：调节 EQ 某段推子（实时更新 EqShared，松手写盘）
    SettingsEqBandChanged(usize, f64, bool),
    /// 设置页：重置 EQ 为平坦
    SettingsEqResetFlat,
    /// 设置页：切换语言
    SettingsSetLanguage(&'static str),
    /// 设置页：启用或禁用指定插件
    SettingsTogglePlugin(String),
    /// 设置页：修改插件通用配置项（plugin_id, key, value）
    SettingsPluginConfigChanged(String, String, String),
    /// 设置页：为插件 dir 类型配置项选择文件夹（plugin_id, key）
    SettingsPickPluginDir(String, String),
    /// 设置页：插件目录配置项选择完成回调
    SettingsPluginDirPicked(String, String, Option<String>),
    /// 设置页：打开插件目录
    SettingsOpenPluginsDir,
    /// 设置页：导入插件包（仅限 .fmplugin）
    SettingsImportPluginZip,
    /// 设置页：插件压缩包导入完成回调
    SettingsPluginImportFinished(Option<Result<plugins::PluginInstallResult, String>>),
    /// 设置页：卸载指定插件
    SettingsUninstallPlugin(String),
    /// 设置页：展开/折叠指定插件卡片详情
    SettingsTogglePluginExpanded(String),
    /// 设置页：重新扫描插件目录
    SettingsRefreshPlugins,
    /// 设置页：切换启动时自动检查更新开关
    SettingsToggleAutoCheckUpdates,
    /// 检查更新（silent=true 时静默检查，仅发现新版本时提示）
    SettingsCheckUpdates { silent: bool },
    /// 检查更新完成回调
    UpdateCheckFinished {
        silent: bool,
        result: Result<UpdateCheckOutcome, String>,
    },
    /// 设置页：开始应用内下载新版安装包
    SettingsStartUpdateDownload,
    /// 设置页：浏览器打开 Release 更新日志页
    SettingsOpenReleaseNotes,
    /// 双击外部 `.fmplugin` 文件自动安装完成回调
    ExternalPluginsInstallFinished(Vec<Result<plugins::PluginInstallResult, String>>),
    /// 点击匿名槽位按钮（plugin_id, slot_id）
    PluginSlotClicked(String, String),
    /// 点击歌曲行扩展菜单中的插件动作（plugin_id, slot_id, track_id）
    PluginTrackSlotClicked(String, String, String),
    /// 打开歌曲行统一插件扩展菜单（track_id, row_idx）
    OpenTrackPluginMenu(String, usize),
    /// 关闭歌曲行插件扩展菜单
    CloseTrackPluginMenu,
    /// 打开歌词面板右键扩展菜单（x, y）
    OpenLyricsContextMenu(f32, f32),
    /// 关闭歌词面板右键扩展菜单
    CloseLyricsContextMenu,
    /// 通用插件弹窗：表单字段输入（key, value）
    PluginModalInput(String, String),
    /// 通用插件弹窗：标签页/筹码选择（key, value, optional_action_id）
    PluginModalChipSelect(String, String, Option<String>),
    /// 通用插件弹窗：触发动作按钮或列表项动作（action_id, optional_item_id）
    PluginModalAction(String, Option<String>),
    /// 通用插件弹窗：取消当前进行中的子进程任务
    PluginModalCancelBusy,
    /// 通用插件弹窗：关闭弹窗（同时取消进行中任务）
    PluginModalClose,
    /// 设置页：内容滚动（唤醒自动隐藏滚动条）
    SettingsScrolled,
    /// 全局键盘按键事件
    KeyPressed(Key, Modifiers),
    /// Windows 输入法上屏文本（补偿 iced 0.13 未处理 winit WindowEvent::Ime::Commit）
    ImeCommit(String),
    /// 动画帧心跳（仅在播放中或面板/搜索框动画期运行）
    AnimationTick(Instant),
    /// 系统主题/状态低频同步心跳
    SystemPollTick(Instant),
    /// 占位消息
    Noop,
}

/// FlashMusic 主应用状态载体
pub struct App {
    pub state: PlayerState,
    pub audio: AudioEngine,
    pub palette: UiPalette,
    pub texts: &'static Texts,
    pub main_window: Option<window::Id>,
    pub main_hwnd: Option<isize>,
    pub mini_window: Option<window::Id>,
    pub mini_unfocus_deadline: Option<Instant>,
    pub tray: Option<SystemTray>,
    pub tray_rx: Option<tokio::sync::mpsc::UnboundedReceiver<TrayAppEvent>>,
    pub taskbar_rx: tokio::sync::mpsc::UnboundedReceiver<TaskbarAction>,
    #[cfg(target_os = "windows")]
    pub taskbar: Option<TaskbarToolbar>,
    pub taskbar_is_dark: bool,
    pub desktop_lyrics: DesktopLyricsHandle,
    pub desktop_lyrics_rx: tokio::sync::mpsc::UnboundedReceiver<DesktopLyricsEvent>,
    pub last_desktop_lyrics_snapshot: Option<DesktopLyricsSnapshot>,
    pub window_size: Size,
    pub is_maximized: bool,
    pub close_btn_hovered: bool,
    pub last_titlebar_press: Option<Instant>,
    pub show_settings: bool,
    pub settings_tab: SettingsTab,
    /// 已枚举的系统已安装字体列表
    pub system_fonts: Vec<SystemFontItem>,
    /// 字体选择弹窗是否打开
    pub font_picker_open: bool,
    /// 设置页字体搜索关键词
    pub font_search: String,
    pub color_picker_open: bool,
    pub color_picker_original_accent: Option<String>,
    pub color_picker_hsv: (f32, f32, f32),
    pub color_picker_hex: String,
    pub color_picker_dragging_sv: bool,
    pub color_picker_dragging_hue: bool,
    pub default_apps_status: Vec<DefaultAppStatus>,
    pub scanning_library: bool,
    pub clear_confirm_until: Option<Instant>,
    pub eq_focused_band: Option<usize>,
    pub eq_dragging_band: Option<usize>,
    pub eq_saving_preset: bool,
    pub eq_preset_name: String,
    pub eq_preset_error: Option<&'static str>,
    pub settings_last_scroll: Option<Instant>,
    pub search_expanded: bool,
    pub search_focused: bool,
    pub search_box_hovered: bool,
    pub hovered_panel: Option<PanelKind>,
    pub hovered_handle: Option<HandleSlot>,
    pub handle_fade: HandleFadeAnim,
    pub hovered_playlist_id: Option<String>,
    pub last_sidebar_click: Option<(Option<String>, Instant)>,
    pub editing_playlist_id: Option<String>,
    pub editing_playlist_name: String,
    pub editing_playlist_error: Option<&'static str>,
    pub creating_playlist: bool,
    pub creating_playlist_name: String,
    pub creating_playlist_error: Option<&'static str>,
    pub sidebar_last_scroll: Option<Instant>,
    // 歌曲列表交互状态
    pub song_scroll_y: f32,
    pub song_viewport_h: f32,
    pub song_last_scroll: Option<Instant>,
    /// 缓存当前视图过滤结果与收藏 ID 集合，避免高频滚轮/悬停/动画帧重复克隆整库与重跑拼音搜索
    pub cached_filtered_tracks: Vec<crate::models::Track>,
    pub cached_fav_set: HashSet<String>,
    pub hovered_track: Option<(String, usize)>,
    pub compact_float_hovered: bool,
    pub compact_float_leave_at: Option<Instant>,
    pub marquee_started_at: Option<Instant>,
    pub last_song_click: Option<(String, Instant)>,
    pub dragging_track_id: Option<String>,
    pub drop_target_slot: Option<usize>,
    pub drag_pointer_y: Option<f32>,
    pub touch_swipe: Option<(touch::Finger, iced::Point, bool)>,
    pub renaming_track_id: Option<String>,
    pub renaming_track_text: String,
    pub renaming_track_error: Option<&'static str>,
    pub next_confirm_anim: Option<(String, Instant)>,
    pub playlist_menu: Option<(String, f32, f32)>,
    pub menu_creating: bool,
    pub menu_create_name: String,
    pub menu_create_error: Option<&'static str>,
    // 播放控制栏与歌词面板交互状态
    pub seeking: bool,
    pub seek_preview: f64,
    pub volume_hovered: bool,
    pub volume_dragging: bool,
    pub lyric_active_index: isize,
    pub lyric_prev_active_index: isize,
    pub lyric_scroll_from: f32,
    pub lyric_scroll_target: f32,
    pub lyric_scroll_y: f32,
    pub lyric_anim_started: Option<Instant>,
    pub lyric_manual_scroll_until: Option<Instant>,
    panel_anim: PanelWidthAnim,
    search_anim: SearchWidthAnim,
    pub system_dark: bool,
    pub anim_started_at: Instant,
    pub anim_elapsed_secs: f32,
    // 通用低耦合插件状态（不含任何具体业务字段）
    pub plugin_packs: Vec<PluginPack>,
    pub appearance_layers: Vec<AppearanceLayer>,
    pub active_bg_image: Option<(PathBuf, iced_image::Handle)>,
    pub cached_titlebar_slots: Vec<MountedSlotItem>,
    pub cached_sidebar_slots: Vec<MountedSlotItem>,
    pub cached_track_slots: Vec<MountedSlotItem>,
    pub cached_lyrics_empty_slots: Vec<MountedSlotItem>,
    pub cached_lyrics_ctx_slots: Vec<MountedSlotItem>,
    pub plugin_modal: Option<PluginModalRuntime>,
    pub plugin_toast: Option<PluginToast>,
    pub track_slot_menu: Option<(String, f32, f32)>,
    pub lyrics_ctx_menu: Option<(f32, f32)>,
    pub plugin_request_seq: u64,
    pub active_plugin_request_id: Option<u64>,
    pub active_plugin_abort: Option<tokio::task::AbortHandle>,
    pub plugin_stream_tx: tokio::sync::mpsc::UnboundedSender<PluginStreamEvent>,
    pub plugin_stream_rx: tokio::sync::mpsc::UnboundedReceiver<PluginStreamEvent>,
    pub hook_request_seq: u64,
    pub running_hooks: HashMap<(String, PluginHook), (u64, tokio::task::AbortHandle)>,
    pub pending_track_hook_at: Option<Instant>,
    pub pending_play_state_hook_at: Option<Instant>,
    pub startup_hooks_dispatched: bool,
    /// 检查更新与安装包下载 UI 状态
    pub update_status: settings_view::UpdateUiStatus,
    /// 应用内安装包下载流式事件接收端
    pub update_download_rx: Option<std::sync::mpsc::Receiver<DownloadEvent>>,
    /// 单实例命名管道接收端（接收双击 `.fmplugin` / 音频文件或再次启动唤起事件）
    pub ipc_rx: Option<tokio::sync::mpsc::UnboundedReceiver<Vec<String>>>,
    /// 设置页当前已展开的插件 ID 集合（默认全部折叠，只显示标题行）
    pub expanded_plugin_ids: HashSet<String>,
    /// 插件卸载二次确认倒计时（plugin_id, 截止时间，4 秒内二次点击才执行卸载）
    pub uninstall_confirm: Option<(String, Instant)>,
}

/// 通用插件模态弹窗运行时状态
#[derive(Debug, Clone)]
pub struct PluginModalRuntime {
    pub plugin_id: String,
    pub schema: PluginModalSchema,
    pub form: HashMap<String, String>,
    pub active_input_key: Option<String>,
    pub busy: bool,
    pub progress: Option<f32>,
    pub progress_msg: Option<String>,
    pub error: Option<String>,
}

/// 底部轻量 Toast 状态
#[derive(Debug, Clone)]
pub struct PluginToast {
    pub message: String,
    pub level: String,
    pub expires_at: Instant,
}

/// 插件外观覆写层（按最近生效优先压栈）
#[derive(Debug, Clone)]
pub struct AppearanceLayer {
    pub plugin_id: String,
    pub plugin_dir: PathBuf,
    pub patch: AppearancePatch,
    pub is_dynamic: bool,
}

/// 整窗线性渐变背景绘制器
struct GradientBgCanvas {
    from: Color,
    via: Option<Color>,
    to: Color,
    angle_deg: f32,
}

impl canvas::Program<Message> for GradientBgCanvas {
    type State = ();

    fn draw(
        &self,
        _state: &Self::State,
        renderer: &Renderer,
        _theme: &Theme,
        bounds: Rectangle,
        _cursor: mouse::Cursor,
    ) -> Vec<Geometry> {
        let mut frame = Frame::new(renderer, bounds.size());
        let rad = (self.angle_deg - 90.0).to_radians();
        let dx = rad.cos();
        let dy = rad.sin();
        let cx = bounds.width * 0.5;
        let cy = bounds.height * 0.5;
        let half = (bounds.width * dx.abs() + bounds.height * dy.abs()) * 0.5;
        let start = Point::new(cx - dx * half, cy - dy * half);
        let end = Point::new(cx + dx * half, cy + dy * half);
        let mut linear = canvas::gradient::Linear::new(start, end).add_stop(0.0, self.from);
        if let Some(mid) = self.via {
            linear = linear.add_stop(0.5, mid);
        }
        linear = linear.add_stop(1.0, self.to);
        frame.fill_rectangle(Point::ORIGIN, bounds.size(), Gradient::Linear(linear));
        vec![frame.into_geometry()]
    }
}

impl App {
    /// 创建应用实例并打开无边框居中主窗口（记忆上次尺寸或默认 900×600）
    pub fn new() -> (Self, Task<Message>) {
        let persisted = storage::load_state();
        let init_w = (persisted.window.width as f32).max(600.0);
        let init_h = (persisted.window.height as f32).max(400.0);
        let init_size = Size::new(init_w, init_h);

        let state = PlayerState::from_persisted(persisted);
        let audio = AudioEngine::new(state.eq.enabled, &state.eq.gains);

        let system_dark = win::system_uses_dark_theme();
        let taskbar_is_dark = win::system_taskbar_is_dark();
        let system_fonts = fonts::list_system_fonts();
        crate::ui::theme::set_active_font(state.font_family.as_deref());
        let plugin_packs = plugins::scan_plugins();
        let mut appearance_layers: Vec<AppearanceLayer> = Vec::new();
        for enabled_id in &state.plugins.enabled_ids {
            if let Some(pack) = plugin_packs.iter().find(|p| &p.id == enabled_id) {
                if let Some(patch) = pack.static_appearance() {
                    appearance_layers.push(AppearanceLayer {
                        plugin_id: pack.id.clone(),
                        plugin_dir: pack.dir.clone(),
                        patch: patch.clone(),
                        is_dynamic: false,
                    });
                }
            }
        }
        let active_bg_image = appearance_layers
            .last()
            .and_then(|layer| layer.patch.resolved_bg_image(&layer.plugin_dir))
            .map(|path| {
                let handle = iced_image::Handle::from_path(&path);
                (path, handle)
            });
        let palette = UiPalette::resolve_with_appearance(
            &state.theme,
            system_dark,
            &state.accent_color,
            appearance_layers.last().map(|l| &l.patch),
        );
        let app_texts = texts(resolve_language(&state.language));

        let (tray, tray_rx) = match SystemTray::new(app_texts, state.desktop_lyrics_enabled, false)
        {
            Ok((tr, rx)) => (Some(tr), Some(rx)),
            Err(_) => (None, None),
        };
        let taskbar_rx = init_taskbar_channel();
        let init_dl_pos = state.desktop_lyrics_position.map(|p| (p.x, p.y));
        let (desktop_lyrics, desktop_lyrics_rx) =
            DesktopLyricsHandle::spawn(init_dl_pos, state.desktop_lyrics_enabled);

        let init_panels = compute_panel_targets(state.main_is_lyrics, state.side_content, init_w);
        let (collapsed_search, _) = search_target_widths(init_w);

        let (main_id, open_task) = window::open(window::Settings {
            size: init_size,
            min_size: Some(Size::new(600.0, 400.0)),
            position: window::Position::Centered,
            resizable: true,
            decorations: false,
            exit_on_close_request: false,
            ..Default::default()
        });

        let cached_filtered_tracks = state.filtered_tracks();
        let cached_fav_set: HashSet<String> = state.favorite_track_ids.iter().cloned().collect();

        let (plugin_stream_tx, plugin_stream_rx) = tokio::sync::mpsc::unbounded_channel();

        let mut app = Self {
            state,
            audio,
            palette,
            texts: app_texts,
            main_window: Some(main_id),
            main_hwnd: None,
            mini_window: None,
            mini_unfocus_deadline: None,
            tray,
            tray_rx,
            taskbar_rx,
            #[cfg(target_os = "windows")]
            taskbar: None,
            taskbar_is_dark,
            desktop_lyrics,
            desktop_lyrics_rx,
            last_desktop_lyrics_snapshot: None,
            window_size: init_size,
            is_maximized: false,
            close_btn_hovered: false,
            last_titlebar_press: None,
            show_settings: false,
            settings_tab: SettingsTab::General,
            system_fonts,
            font_picker_open: false,
            font_search: String::new(),
            color_picker_open: false,
            color_picker_original_accent: None,
            color_picker_hsv: (258.0, 0.62, 0.96),
            color_picker_hex: "#8b5cf6".to_string(),
            color_picker_dragging_sv: false,
            color_picker_dragging_hue: false,
            default_apps_status: default_apps::get_default_app_status(),
            scanning_library: false,
            clear_confirm_until: None,
            eq_focused_band: None,
            eq_dragging_band: None,
            eq_saving_preset: false,
            eq_preset_name: String::new(),
            eq_preset_error: None,
            settings_last_scroll: None,
            search_expanded: false,
            search_focused: false,
            search_box_hovered: false,
            hovered_panel: None,
            hovered_handle: None,
            handle_fade: HandleFadeAnim::new(),
            hovered_playlist_id: None,
            last_sidebar_click: None,
            editing_playlist_id: None,
            editing_playlist_name: String::new(),
            editing_playlist_error: None,
            creating_playlist: false,
            creating_playlist_name: String::new(),
            creating_playlist_error: None,
            sidebar_last_scroll: None,
            song_scroll_y: 0.0,
            song_viewport_h: 500.0,
            song_last_scroll: None,
            cached_filtered_tracks,
            cached_fav_set,
            hovered_track: None,
            compact_float_hovered: false,
            compact_float_leave_at: None,
            marquee_started_at: None,
            last_song_click: None,
            dragging_track_id: None,
            drop_target_slot: None,
            drag_pointer_y: None,
            touch_swipe: None,
            renaming_track_id: None,
            renaming_track_text: String::new(),
            renaming_track_error: None,
            next_confirm_anim: None,
            playlist_menu: None,
            menu_creating: false,
            menu_create_name: String::new(),
            menu_create_error: None,
            seeking: false,
            seek_preview: 0.0,
            volume_hovered: false,
            volume_dragging: false,
            lyric_active_index: -1,
            lyric_prev_active_index: -1,
            lyric_scroll_from: 0.0,
            lyric_scroll_target: 0.0,
            lyric_scroll_y: 0.0,
            lyric_anim_started: None,
            lyric_manual_scroll_until: None,
            panel_anim: PanelWidthAnim::new(init_panels),
            search_anim: SearchWidthAnim::new(collapsed_search),
            system_dark,
            anim_started_at: Instant::now(),
            anim_elapsed_secs: 0.0,
            plugin_packs,
            appearance_layers,
            active_bg_image,
            cached_titlebar_slots: Vec::new(),
            cached_sidebar_slots: Vec::new(),
            cached_track_slots: Vec::new(),
            cached_lyrics_empty_slots: Vec::new(),
            cached_lyrics_ctx_slots: Vec::new(),
            plugin_modal: None,
            plugin_toast: None,
            track_slot_menu: None,
            lyrics_ctx_menu: None,
            plugin_request_seq: 0,
            active_plugin_request_id: None,
            active_plugin_abort: None,
            plugin_stream_tx,
            plugin_stream_rx,
            hook_request_seq: 0,
            running_hooks: HashMap::new(),
            pending_track_hook_at: None,
            pending_play_state_hook_at: None,
            startup_hooks_dispatched: false,
            update_status: settings_view::UpdateUiStatus::Idle,
            update_download_rx: None,
            ipc_rx: None,
            expanded_plugin_ids: HashSet::new(),
            uninstall_confirm: None,
        };

        let (initial_external_files, ipc_rx) = single_instance::take_startup_context();
        app.ipc_rx = ipc_rx;

        // 启动时恢复当前曲歌词并同步初始桌面歌词快照（避免暂停态启动时桌面歌词长期停在 "FlashMusic"）
        if let Some(path) = app.state.current_path.clone() {
            app.load_lyrics_for_path(&path);
        }
        app.push_desktop_lyrics_snapshot();

        app.refresh_mounted_slots();
        let mut init_tasks = vec![open_task.map(Message::MainWindowOpened)];
        if !initial_external_files.is_empty() {
            init_tasks.push(app.handle_external_paths(initial_external_files));
        }
        if app.state.auto_check_updates {
            init_tasks.push(Task::perform(
                async move {
                    tokio::task::spawn_blocking(updater::check_for_updates)
                        .await
                        .unwrap_or_else(|e| Err(format!("检查更新任务异常: {e}")))
                },
                |result| Message::UpdateCheckFinished {
                    silent: true,
                    result,
                },
            ));
        }
        (app, Task::batch(init_tasks))
    }

    /// 处理通过命令行或单实例 IPC 传入的外部文件路径（支持 `.fmplugin` 自动安装与音频播放）
    fn handle_external_paths(&mut self, paths: Vec<String>) -> Task<Message> {
        let mut plugin_paths = Vec::new();
        let mut audio_paths = Vec::new();
        for p in paths {
            let pb = PathBuf::from(&p);
            if !pb.is_file() {
                continue;
            }
            if single_instance::is_plugin_file(&pb) {
                plugin_paths.push(pb);
            } else if single_instance::is_audio_file(&pb) {
                audio_paths.push(pb);
            }
        }

        // 外部打开音频文件：若曲库不存在则自动加入并显式起播第一首
        if !audio_paths.is_empty() {
            let mut first_index: Option<usize> = None;
            let mut added_any = false;
            for pb in audio_paths {
                let path_str = pb.to_string_lossy().to_string();
                let idx = if let Some(existing) = self
                    .state
                    .tracks
                    .iter()
                    .position(|t| t.path.eq_ignore_ascii_case(&path_str))
                {
                    existing
                } else {
                    let track = scanner::track_from_path(&pb);
                    self.state.tracks.push(track);
                    added_any = true;
                    self.state.tracks.len() - 1
                };
                if first_index.is_none() {
                    first_index = Some(idx);
                }
            }
            if added_any {
                let _ = storage::save_state(&self.state.to_persisted());
            }
            if let Some(idx) = first_index {
                self.state.playing_from_playlist_id = None;
                self.state.next_up_id = None;
                self.state.next_up_view_id = None;
                self.play_track_at(idx, true, false);
            }
        }

        // 双击 `.fmplugin` 插件包：后台校验解压安装
        if !plugin_paths.is_empty() {
            return Task::perform(
                async move {
                    tokio::task::spawn_blocking(move || {
                        plugin_paths
                            .into_iter()
                            .map(|path| plugins::install_plugin_from_zip(&path))
                            .collect::<Vec<_>>()
                    })
                    .await
                    .unwrap_or_else(|e| vec![Err(format!("安装任务异常中断: {e}"))])
                },
                Message::ExternalPluginsInstallFinished,
            );
        }

        Task::none()
    }

    /// 当前是否存在需要阻断底层主界面指针事件与悬停态的模态/弹出菜单浮层
    fn has_blocking_overlay(&self) -> bool {
        self.plugin_modal.is_some()
            || self.playlist_menu.is_some()
            || self.lyrics_ctx_menu.is_some()
            || self.track_slot_menu.is_some()
    }

    /// 当前栈顶外观覆写层
    fn active_appearance(&self) -> Option<&AppearanceLayer> {
        self.appearance_layers.last()
    }

    /// 按当前配置与栈顶外观覆写解析色板
    fn resolve_current_palette(&self) -> UiPalette {
        UiPalette::resolve_with_appearance(
            &self.state.theme,
            self.system_dark,
            &self.state.accent_color,
            self.active_appearance().map(|l| &l.patch),
        )
    }

    /// 刷新 4 个匿名挂载点的缓存列表（仅在启动、启停、刷新插件时调用，渲染零分配）
    fn refresh_mounted_slots(&mut self) {
        self.cached_titlebar_slots = self.mounted_slots(SlotMount::TitlebarAction);
        self.cached_sidebar_slots = self.mounted_slots(SlotMount::SidebarFooter);
        self.cached_track_slots = self.mounted_slots(SlotMount::TrackAction);
        self.cached_lyrics_empty_slots = self.mounted_slots(SlotMount::LyricsEmpty);
        self.cached_lyrics_ctx_slots = self.mounted_slots(SlotMount::LyricsContextMenu);
    }

    /// 按 `enabled_ids` 顺序同步静态外观覆写层，并清理已禁用插件的动态外观层
    fn sync_appearance_layers(&mut self) {
        self.refresh_mounted_slots();
        let enabled = &self.state.plugins.enabled_ids;
        // 先保留仍处于启用状态的动态覆写层
        let dynamic_layers: Vec<AppearanceLayer> = self
            .appearance_layers
            .iter()
            .filter(|l| {
                l.is_dynamic
                    && enabled.iter().any(|id| id == &l.plugin_id)
                    && self.plugin_packs.iter().any(|p| p.id == l.plugin_id)
            })
            .cloned()
            .collect();

        let mut layers = Vec::new();
        for eid in enabled {
            if let Some(pack) = self.plugin_packs.iter().find(|p| &p.id == eid) {
                if let Some(patch) = pack.static_appearance() {
                    layers.push(AppearanceLayer {
                        plugin_id: pack.id.clone(),
                        plugin_dir: pack.dir.clone(),
                        patch: patch.clone(),
                        is_dynamic: false,
                    });
                }
            }
        }
        for dyn_layer in dynamic_layers {
            layers.retain(|l| l.plugin_id != dyn_layer.plugin_id);
            layers.push(dyn_layer);
        }
        self.appearance_layers = layers;
        self.sync_active_bg_image();
    }

    /// 同步当前栈顶外观覆写的背景图句柄（无图片背景时立即释放旧句柄）
    fn sync_active_bg_image(&mut self) {
        let wanted = self
            .active_appearance()
            .and_then(|layer| layer.patch.resolved_bg_image(&layer.plugin_dir));
        match wanted {
            Some(path) => {
                let same = self
                    .active_bg_image
                    .as_ref()
                    .map(|(p, _)| p == &path)
                    .unwrap_or(false);
                if !same {
                    self.active_bg_image =
                        Some((path.clone(), iced_image::Handle::from_path(path)));
                }
            }
            None => {
                self.active_bg_image = None;
            }
        }
    }

    /// 渲染当前外观覆写的底层整窗背景（无外观覆写时返回 None，零额外层级）
    fn render_appearance_background(&self) -> Option<Element<'_, Message>> {
        let layer = self.active_appearance()?;
        let bg = layer.patch.background.as_ref()?;
        let to_color = |hex: &str| {
            parse_hex_rgba(hex)
                .map(|(r, g, b, a)| Color::from_rgba8(r, g, b, a))
                .unwrap_or(self.palette.bg_primary)
        };
        match bg {
            AppearanceBackground::Solid { color } => {
                let c = to_color(color);
                Some(
                    container(Space::new(Length::Fill, Length::Fill))
                        .width(Length::Fill)
                        .height(Length::Fill)
                        .style(move |_theme: &Theme| container::Style {
                            background: Some(Background::Color(c)),
                            ..Default::default()
                        })
                        .into(),
                )
            }
            AppearanceBackground::Gradient {
                from,
                to,
                via,
                angle,
            } => {
                let canvas_widget = Canvas::new(GradientBgCanvas {
                    from: to_color(from),
                    via: via.as_deref().map(to_color),
                    to: to_color(to),
                    angle_deg: *angle,
                })
                .width(Length::Fill)
                .height(Length::Fill);
                Some(canvas_widget.into())
            }
            AppearanceBackground::Image {
                fit,
                opacity,
                scrim,
                ..
            } => {
                let (_, handle) = self.active_bg_image.as_ref()?;
                let content_fit = match fit.as_str() {
                    "contain" => ContentFit::Contain,
                    "fill" => ContentFit::Fill,
                    _ => ContentFit::Cover,
                };
                let img = iced_image::Image::new(handle.clone())
                    .width(Length::Fill)
                    .height(Length::Fill)
                    .content_fit(content_fit)
                    .opacity(opacity.clamp(0.05, 1.0));
                if let Some(scrim_hex) = scrim.as_deref() {
                    let scrim_col = to_color(scrim_hex);
                    let overlay = container(Space::new(Length::Fill, Length::Fill))
                        .width(Length::Fill)
                        .height(Length::Fill)
                        .style(move |_theme: &Theme| container::Style {
                            background: Some(Background::Color(scrim_col)),
                            ..Default::default()
                        });
                    Some(
                        stack![img, overlay]
                            .width(Length::Fill)
                            .height(Length::Fill)
                            .into(),
                    )
                } else {
                    Some(img.into())
                }
            }
        }
    }

    /// 刷新缓存色板、三语文案、托盘菜单与任务栏缩略图按钮
    pub fn refresh_visuals(&mut self) {
        self.palette = self.resolve_current_palette();
        self.texts = texts(resolve_language(&self.state.language));
        self.sync_tray_and_taskbar(true);
    }

    /// 按 `enabled_ids` 顺序返回指定匿名挂载点的全部已启用插件入口
    fn mounted_slots(&self, mount: SlotMount) -> Vec<MountedSlotItem> {
        let mut out = Vec::new();
        for eid in &self.state.plugins.enabled_ids {
            if let Some(pack) = self.plugin_packs.iter().find(|p| &p.id == eid) {
                if !pack.has_command() {
                    continue;
                }
                for slot in &pack.manifest.slots {
                    if slot.mount == mount {
                        out.push(MountedSlotItem {
                            plugin_id: pack.id.clone(),
                            slot_id: slot.id.clone(),
                            label: slot.label.clone(),
                            tooltip: slot.tooltip.clone(),
                            icon: slot.icon.clone(),
                        });
                    }
                }
            }
        }
        out
    }

    /// 构造注入给插件的通用只读宿主上下文快照
    fn build_plugin_context(
        &self,
        plugin: &PluginPack,
        target_track_id: Option<&str>,
    ) -> PluginHostContext {
        let to_ctx = |tr: &crate::models::Track| PluginTrackContext {
            id: tr.id.clone(),
            title: tr.title.clone(),
            path: tr.path.clone(),
            duration: tr.duration,
        };
        let current_track = self.state.current_track().map(to_ctx);
        let target_track = target_track_id
            .and_then(|tid| self.state.tracks.iter().find(|t| t.id == tid))
            .map(to_ctx);

        let lang_code = match resolve_language(&self.state.language) {
            crate::i18n::ResolvedLang::Zh => "zh",
            crate::i18n::ResolvedLang::En => "en",
            crate::i18n::ResolvedLang::Ru => "ru",
        };
        PluginHostContext {
            language: lang_code.to_string(),
            is_dark: self.palette.is_dark,
            accent_color: self.state.accent_color.clone(),
            is_playing: self.state.is_playing,
            position_secs: self.state.position,
            has_lyrics: !self.state.current_lyrics.is_empty(),
            current_track,
            target_track,
            watched_folders: self.state.watched_folders.clone(),
            lyric_folders: self.state.lyric_folders.clone(),
            plugin_dir: plugin.dir.to_string_lossy().to_string(),
        }
    }

    /// 取消当前进行中的前台插件子进程并使其会话令牌失效
    fn cancel_active_plugin_request(&mut self) {
        if let Some(handle) = self.active_plugin_abort.take() {
            handle.abort();
        }
        self.active_plugin_request_id = None;
        if let Some(ref mut modal) = self.plugin_modal {
            modal.busy = false;
            modal.progress = None;
            modal.progress_msg = None;
        }
    }

    /// 显示底部自动消失 Toast（3.5 秒）
    fn show_toast(&mut self, message: String, level: &str) {
        self.plugin_toast = Some(PluginToast {
            message,
            level: level.to_string(),
            expires_at: Instant::now() + Duration::from_millis(3500),
        });
    }

    /// 从通用弹窗 Schema 初始化表单键值并记录首个可输入字段 key
    fn init_modal_form(schema: &PluginModalSchema) -> (HashMap<String, String>, Option<String>) {
        let mut form = HashMap::new();
        let mut first_input: Option<String> = None;
        for node in &schema.body {
            match node {
                UiNode::SearchBar { key, value, .. } | UiNode::Input { key, value, .. } => {
                    form.insert(key.clone(), value.clone());
                    if first_input.is_none() {
                        first_input = Some(key.clone());
                    }
                }
                UiNode::Chips { key, value, .. } | UiNode::Select { key, value, .. } => {
                    form.insert(key.clone(), value.clone());
                }
                _ => {}
            }
        }
        (form, first_input)
    }

    /// 发起一次前台交互插件调用（`slot_click` / `ui_action`），支持实时进度流与取消
    fn dispatch_plugin_interactive(
        &mut self,
        plugin_id: &str,
        event: &str,
        payload: serde_json::Value,
        target_track_id: Option<&str>,
    ) {
        let Some(pack) = self
            .plugin_packs
            .iter()
            .find(|p| p.id == plugin_id)
            .cloned()
        else {
            return;
        };
        if !pack.has_command() {
            return;
        }
        self.cancel_active_plugin_request();
        self.plugin_request_seq = self.plugin_request_seq.wrapping_add(1).max(1);
        let req_id = self.plugin_request_seq;
        self.active_plugin_request_id = Some(req_id);

        if let Some(ref mut modal) = self.plugin_modal {
            if modal.plugin_id == plugin_id {
                modal.busy = true;
                modal.progress = None;
                modal.progress_msg = None;
                modal.error = None;
            }
        }

        let config = resolve_plugin_config(&pack, self.state.plugins.configs.get(&pack.id));
        let context = self.build_plugin_context(&pack, target_track_id);
        let request = PluginRequest {
            api_version: PLUGIN_API_VERSION,
            event: event.to_string(),
            payload,
            config,
            context,
        };
        let tx = self.plugin_stream_tx.clone();
        let join_handle = tokio::spawn(plugins::invoke_plugin_streaming(req_id, pack, request, tx));
        self.active_plugin_abort = Some(join_handle.abort_handle());
    }

    /// 派发一次后台事件钩子（播放事件钩子支持取消旧进程以防切歌丢事件，全局并发上限 <= 4）
    fn dispatch_plugin_hook(&mut self, plugin_id: &str, hook: PluginHook) {
        let Some(pack) = self
            .plugin_packs
            .iter()
            .find(|p| p.id == plugin_id)
            .cloned()
        else {
            return;
        };
        if !pack.has_hook(hook) {
            return;
        }
        let key = (plugin_id.to_string(), hook);
        let replaceable = matches!(
            hook,
            PluginHook::OnTrackChange | PluginHook::OnPlayStateChange
        );
        if let Some((_, old_abort)) = self.running_hooks.get(&key) {
            if replaceable {
                old_abort.abort();
                self.running_hooks.remove(&key);
            } else {
                return;
            }
        }
        if self.running_hooks.len() >= 4 {
            return;
        }
        self.hook_request_seq = self.hook_request_seq.wrapping_add(1).max(1);
        let seq = self.hook_request_seq;
        let config = resolve_plugin_config(&pack, self.state.plugins.configs.get(&pack.id));
        let context = self.build_plugin_context(&pack, None);
        let request = PluginRequest {
            api_version: PLUGIN_API_VERSION,
            event: "hook".to_string(),
            payload: serde_json::json!({ "name": hook.as_str() }),
            config,
            context,
        };
        let tx = self.plugin_stream_tx.clone();
        let join = tokio::spawn(plugins::invoke_plugin_hook_streaming(
            seq, pack, hook, request, tx,
        ));
        self.running_hooks.insert(key, (seq, join.abort_handle()));
    }

    /// 执行插件返回的受控宿主指令列表（逐条校验权限与安全边界）
    fn apply_host_effects(&mut self, plugin_id: &str, effects: Vec<HostEffect>) {
        let Some(pack) = self
            .plugin_packs
            .iter()
            .find(|p| p.id == plugin_id)
            .cloned()
        else {
            return;
        };

        for eff in effects {
            if let Err(err) = pack.check_effect_permission(&eff) {
                self.show_toast(err, "error");
                continue;
            }
            match eff {
                HostEffect::UiOpenModal { modal } => {
                    let schema = *modal;
                    let (form, active_input_key) = Self::init_modal_form(&schema);
                    self.plugin_modal = Some(PluginModalRuntime {
                        plugin_id: plugin_id.to_string(),
                        schema,
                        form,
                        active_input_key,
                        busy: false,
                        progress: None,
                        progress_msg: None,
                        error: None,
                    });
                }
                HostEffect::UiUpdateModal { modal } => {
                    let schema = *modal;
                    if let Some(ref mut cur) = self.plugin_modal {
                        if cur.plugin_id == plugin_id {
                            let (mut next_form, next_first) = Self::init_modal_form(&schema);
                            // 保留用户已填写且新 Schema 中仍存在的表单值（除非新值非空覆写）
                            for (k, old_v) in &cur.form {
                                if let Some(slot) = next_form.get_mut(k) {
                                    if slot.is_empty() && !old_v.is_empty() {
                                        *slot = old_v.clone();
                                    }
                                }
                            }
                            cur.schema = schema;
                            cur.form = next_form;
                            if cur.active_input_key.is_none() {
                                cur.active_input_key = next_first;
                            }
                            cur.busy = false;
                            cur.progress = None;
                            cur.progress_msg = None;
                            cur.error = None;
                        }
                    }
                }
                HostEffect::UiCloseModal => {
                    if self
                        .plugin_modal
                        .as_ref()
                        .is_some_and(|m| m.plugin_id == plugin_id)
                    {
                        self.cancel_active_plugin_request();
                        self.plugin_modal = None;
                    }
                }
                HostEffect::UiToast { message, level } => {
                    self.show_toast(message, level.as_deref().unwrap_or("info"));
                }
                HostEffect::AppearanceApply { patch } => {
                    self.appearance_layers.retain(|l| l.plugin_id != plugin_id);
                    self.appearance_layers.push(AppearanceLayer {
                        plugin_id: plugin_id.to_string(),
                        plugin_dir: pack.dir.clone(),
                        patch: *patch,
                        is_dynamic: true,
                    });
                    self.sync_active_bg_image();
                    self.refresh_visuals();
                    self.push_desktop_lyrics_snapshot();
                }
                HostEffect::AppearanceReset => {
                    self.appearance_layers.retain(|l| l.plugin_id != plugin_id);
                    self.sync_active_bg_image();
                    self.refresh_visuals();
                    self.push_desktop_lyrics_snapshot();
                }
                HostEffect::LibraryImportFile {
                    file_path,
                    auto_play,
                } => {
                    let config =
                        resolve_plugin_config(&pack, self.state.plugins.configs.get(&pack.id));
                    let roots = pack.allowed_import_roots(&config, &self.state.watched_folders);
                    match validate_import_audio_path(&file_path, &roots) {
                        Ok(safe_path) => {
                            let safe_str = safe_path.to_string_lossy().to_string();
                            let track = scanner::track_from_path(&safe_path);
                            let track_id = track.id.clone();
                            crate::utils::playback::merge_scanned_tracks(
                                &mut self.state.tracks,
                                vec![track],
                            );
                            self.state.lyric_index_dirty = true;
                            self.cached_filtered_tracks = self.state.filtered_tracks();
                            let _ = storage::save_state(&self.state.to_persisted());
                            if auto_play {
                                if let Some(idx) = self
                                    .state
                                    .tracks
                                    .iter()
                                    .position(|t| t.id == track_id || t.path == safe_str)
                                {
                                    self.play_track_at(idx, false, false);
                                }
                            }
                        }
                        Err(e) => self.show_toast(e, "error"),
                    }
                }
                HostEffect::LyricsSave { track_id, lrc } => {
                    if let Err(e) = validate_lyric_content(&lrc) {
                        self.show_toast(e, "error");
                        continue;
                    }
                    let target_path = match track_id.as_deref() {
                        Some(tid) => self
                            .state
                            .tracks
                            .iter()
                            .find(|t| t.id == tid)
                            .map(|t| t.path.clone()),
                        None => self.state.current_track().map(|t| t.path.clone()),
                    };
                    let Some(audio_path) = target_path else {
                        self.show_toast("未找到目标曲目，无法写入歌词".to_string(), "error");
                        continue;
                    };
                    let lrc_path = to_lrc_path(&audio_path);
                    let write_res = std::fs::write(&lrc_path, lrc.as_bytes()).or_else(|_| {
                        if let Some(first_dir) = self.state.lyric_folders.first() {
                            let fname = format!("{}.lrc", lyric_base_name(&audio_path));
                            let alt = PathBuf::from(first_dir).join(fname);
                            std::fs::write(alt, lrc.as_bytes())
                        } else {
                            Err(std::io::Error::new(
                                std::io::ErrorKind::PermissionDenied,
                                "无法写入歌词文件",
                            ))
                        }
                    });
                    match write_res {
                        Ok(()) => {
                            self.state.lyric_index_dirty = true;
                            if self
                                .state
                                .current_track()
                                .is_some_and(|cur| cur.path == audio_path)
                            {
                                self.load_lyrics_for_path(&audio_path);
                                self.push_desktop_lyrics_snapshot();
                            }
                        }
                        Err(e) => self.show_toast(format!("保存歌词失败: {e}"), "error"),
                    }
                }
                HostEffect::PlayerPlayTrack { track_id } => {
                    if let Some(idx) = self.state.tracks.iter().position(|t| t.id == track_id) {
                        self.play_track_at(idx, false, false);
                    }
                }
                HostEffect::PlayerPause => {
                    if self.state.is_playing {
                        self.toggle_play_pause();
                    }
                }
                HostEffect::PlayerToggle => {
                    self.toggle_play_pause();
                }
                HostEffect::PlayerNext => {
                    if let Some(idx) = self.state.resolve_next_track() {
                        self.play_track_at(idx, true, true);
                    }
                }
                HostEffect::PlayerPrev => {
                    if let Some(idx) = self.state.resolve_prev_track() {
                        self.play_track_at(idx, false, true);
                    }
                }
            }
        }
    }

    /// 同步托盘菜单文案/勾选态、任务栏缩略图三键与桌面歌词快照
    pub fn sync_tray_and_taskbar(&mut self, rebuild_icons: bool) {
        if let Some(ref tr) = self.tray {
            tr.sync_menu(
                self.texts,
                self.state.desktop_lyrics_enabled,
                self.state.desktop_lyrics_unlocked,
            );
        }
        #[cfg(target_os = "windows")]
        if let Some(ref mut tb) = self.taskbar {
            tb.update(
                self.state.is_playing,
                &self.state.accent_color,
                self.taskbar_is_dark,
                rebuild_icons,
                self.texts.previous,
                self.texts.play,
                self.texts.pause,
                self.texts.next,
            );
        }
        self.push_desktop_lyrics_snapshot();
    }

    /// 构造并推送桌面歌词最新渲染快照（仅当内容/进度变化时推送，零多余重绘）
    pub fn push_desktop_lyrics_snapshot(&mut self) {
        if !self.state.desktop_lyrics_enabled {
            return;
        }
        let (track_id, track_title) = self
            .state
            .current_track()
            .map(|t| (t.id.clone(), t.title.clone()))
            .unwrap_or_default();
        let has_lyrics = !self.state.current_lyrics.is_empty();
        let cur_pos = if self.seeking {
            self.seek_preview
        } else {
            self.state.position
        };
        let (cur_time_ms, cur_text, next_text, fill_progress, line_duration_ms) = if has_lyrics {
            let idx = find_active_line_index(&self.state.current_lyrics, cur_pos);
            if let Some(i) = idx {
                let cur = &self.state.current_lyrics[i];
                let next_line = self.state.current_lyrics.get(i + 1);
                let fill = lyric_fill_progress(cur_pos, cur.time, next_line.map(|n| n.time));
                let dur_sec = next_line
                    .map(|n| (n.time - cur.time).max(0.2))
                    .unwrap_or(5.0);
                let fill_q = (fill * 200.0).round() / 200.0;
                (
                    (cur.time * 1000.0).round() as i64,
                    cur.text.clone(),
                    next_line.map(|n| n.text.clone()).unwrap_or_default(),
                    fill_q,
                    (dur_sec * 1000.0).round() as u32,
                )
            } else {
                let first = self.state.current_lyrics[0].text.clone();
                (0, first, String::new(), 0.0, 5000)
            }
        } else {
            (0, String::new(), String::new(), 0.0, 5000)
        };

        let cf = self.palette.brand_from;
        let c = self.palette.brand_to;
        let is_playing_now = self.state.is_playing && !self.seeking;
        let snap = DesktopLyricsSnapshot {
            track_id,
            track_title,
            has_lyrics,
            cur_time_ms,
            cur_text,
            next_text,
            fill_progress,
            line_duration_ms,
            is_playing: is_playing_now,
            font_size: self.state.desktop_lyrics_font_size,
            font_family: crate::ui::theme::active_font_name().to_string(),
            is_dark: self.palette.is_dark,
            brand_from_rgb: (
                (cf.r * 255.0).round() as u8,
                (cf.g * 255.0).round() as u8,
                (cf.b * 255.0).round() as u8,
            ),
            brand_to_rgb: (
                (c.r * 255.0).round() as u8,
                (c.g * 255.0).round() as u8,
                (c.b * 255.0).round() as u8,
            ),
        };
        // 播放期间同句内由桌面歌词线程本地 20fps 推演扫词，仅在切行/切歌/起停/字号/配色变化或拖动进度时推送
        let same_playing_line = is_playing_now
            && self
                .last_desktop_lyrics_snapshot
                .as_ref()
                .is_some_and(|prev| {
                    prev.is_playing
                        && prev.track_id == snap.track_id
                        && prev.has_lyrics == snap.has_lyrics
                        && prev.cur_time_ms == snap.cur_time_ms
                        && prev.cur_text == snap.cur_text
                        && prev.next_text == snap.next_text
                        && prev.line_duration_ms == snap.line_duration_ms
                        && prev.font_size == snap.font_size
                        && prev.font_family == snap.font_family
                        && prev.is_dark == snap.is_dark
                        && prev.brand_from_rgb == snap.brand_from_rgb
                        && prev.brand_to_rgb == snap.brand_to_rgb
                });
        if !same_playing_line && self.last_desktop_lyrics_snapshot.as_ref() != Some(&snap) {
            self.desktop_lyrics.update_snapshot(snap.clone());
            self.last_desktop_lyrics_snapshot = Some(snap);
        }
    }

    /// 安全落盘：仅当音频已加载当前曲且非待恢复态时采样实时秒数，避免刚启动关窗把进度冲成 0
    pub fn flush_persist(&mut self) -> Result<(), String> {
        if !self.state.needs_resume && self.audio.has_active_track() {
            if let Some(pos) = self.audio.current_position() {
                self.state.position = pos;
            }
        }
        storage::save_state(&self.state.to_persisted())
    }

    /// 按需打开或唤起主窗口
    fn open_or_focus_main_window(&mut self) -> Task<Message> {
        if let Some(id) = self.main_window {
            return Task::batch([window::minimize(id, false), window::gain_focus(id)]);
        }
        let w = (self.state.window_size.width as f32).max(600.0);
        let h = (self.state.window_size.height as f32).max(400.0);
        let (id, open_task) = window::open(window::Settings {
            size: Size::new(w, h),
            min_size: Some(Size::new(600.0, 400.0)),
            position: window::Position::Centered,
            resizable: true,
            decorations: false,
            exit_on_close_request: false,
            ..Default::default()
        });
        self.main_window = Some(id);
        open_task.map(Message::MainWindowOpened)
    }

    /// 在托盘点击物理坐标处弹出（或重定位聚焦）320×190 迷你窗口
    fn show_mini_window_at(&mut self, click_x: i32, click_y: i32) -> Task<Message> {
        self.mini_unfocus_deadline = None;
        let (work, scale) = tray::monitor_work_area_at(click_x, click_y);
        let phys_w = (320.0 * scale).round() as i32;
        let phys_h = (190.0 * scale).round() as i32;
        let (px, py) = tray::compute_mini_window_pos(click_x, click_y, phys_w, phys_h, work);
        let logical_pos = iced::Point::new(px as f32 / scale, py as f32 / scale);

        if let Some(id) = self.mini_window {
            return Task::batch([window::move_to(id, logical_pos), window::gain_focus(id)]);
        }
        let (id, open_task) = window::open(window::Settings {
            size: Size::new(320.0, 190.0),
            position: window::Position::Specific(logical_pos),
            resizable: false,
            decorations: false,
            level: window::Level::AlwaysOnTop,
            exit_on_close_request: false,
            ..Default::default()
        });
        self.mini_window = Some(id);
        open_task.map(Message::MiniWindowOpened)
    }

    fn sync_panel_targets(&mut self, animate: bool) {
        let targets = compute_panel_targets(
            self.state.main_is_lyrics,
            self.state.side_content,
            self.window_size.width,
        );
        self.panel_anim.set_target(targets, animate);
    }

    fn sync_search_target(&mut self, animate: bool) {
        let (collapsed, expanded) = search_target_widths(self.window_size.width);
        let is_exp = self.search_expanded || !self.state.search_query.is_empty();
        self.search_anim
            .set_target(if is_exp { expanded } else { collapsed }, animate);
    }

    /// 加载指定音频路径对应的 .lrc 歌词（同目录优先，其次歌词文件夹/监控文件夹索引）
    pub fn load_lyrics_for_path(&mut self, audio_path: &str) {
        self.state.current_lyrics.clear();
        self.lyric_active_index = -1;
        self.lyric_prev_active_index = -1;
        self.lyric_scroll_from = 0.0;
        self.lyric_scroll_target = 0.0;
        self.lyric_scroll_y = 0.0;
        self.lyric_anim_started = None;

        let sibling = to_lrc_path(audio_path);
        let lrc_path = if std::path::Path::new(&sibling).is_file() {
            Some(sibling)
        } else {
            let key = lyric_base_name(audio_path);
            let mut found = None;
            for f in scanner::scan_lyric_folders_sync(&self.state.lyric_folders) {
                if f.name.to_lowercase() == key {
                    found = Some(f.path);
                    break;
                }
            }
            if found.is_none() {
                for f in scanner::scan_lyric_folders_sync(&self.state.watched_folders) {
                    if f.name.to_lowercase() == key {
                        found = Some(f.path);
                        break;
                    }
                }
            }
            found
        };

        if let Some(p) = lrc_path {
            if let Ok(content) = file_ops::read_lyric_file_sync(std::path::Path::new(&p)) {
                self.state.current_lyrics = parse_lrc(&content);
                if let Some(idx) =
                    find_active_line_index(&self.state.current_lyrics, self.state.position)
                {
                    self.lyric_active_index = idx as isize;
                    let target = (idx as f32) * 50.0;
                    self.lyric_scroll_from = target;
                    self.lyric_scroll_target = target;
                    self.lyric_scroll_y = target;
                }
            }
        }
        self.push_desktop_lyrics_snapshot();
    }

    /// 统一音频起播方法（更新状态机、调用原生音频引擎、加载歌词并落盘）
    pub fn play_track_at(&mut self, index: usize, record_history: bool, keep_source: bool) {
        let Some(path) = self
            .state
            .prepare_play_at(index, record_history, keep_source)
        else {
            return;
        };
        self.load_lyrics_for_path(&path);
        match self.audio.load_and_play(&path, 0.0, self.state.volume) {
            Ok(Some(dur)) => {
                if self.state.duration <= 0.0 {
                    self.state.duration = dur as f64;
                }
                if let Some(t) = self.state.tracks.get_mut(index) {
                    if t.duration == 0 {
                        t.duration = dur;
                    }
                }
                self.state.is_playing = true;
            }
            Ok(None) => {
                self.state.is_playing = true;
            }
            Err(_) => {
                self.state.is_playing = false;
            }
        }
        self.sync_tray_and_taskbar(false);
        self.pending_track_hook_at = Some(Instant::now() + Duration::from_millis(300));
        self.pending_play_state_hook_at = Some(Instant::now() + Duration::from_millis(300));
        let _ = storage::save_state(&self.state.to_persisted());
    }

    /// 播放 / 暂停切换（支持首次恢复上次进度起播）
    pub fn toggle_play_pause(&mut self) {
        if self.state.is_playing {
            self.audio.pause();
            self.state.is_playing = false;
            self.pending_play_state_hook_at = Some(Instant::now() + Duration::from_millis(300));
            return;
        }
        if let Some(cur_idx) = self.state.current_index {
            let path = self.state.tracks.get(cur_idx).map(|t| t.path.clone());
            if let Some(p) = path {
                if self.audio.has_loaded_path(&p) {
                    self.audio.play();
                    self.state.is_playing = true;
                } else {
                    let start = if self.state.needs_resume {
                        self.state.position
                    } else {
                        0.0
                    };
                    self.load_lyrics_for_path(&p);
                    if self
                        .audio
                        .load_and_play(&p, start, self.state.volume)
                        .is_ok()
                    {
                        self.state.needs_resume = false;
                        self.state.is_playing = true;
                    }
                }
                self.pending_play_state_hook_at = Some(Instant::now() + Duration::from_millis(300));
                return;
            }
        }
        let active_view = self.state.active_playlist_id.clone();
        if let Some(idx) = self.state.prepare_play_view(active_view.as_deref()) {
            self.play_track_at(idx, false, false);
        }
    }

    fn has_active_text_input(&self) -> bool {
        self.search_focused
            || self.editing_playlist_id.is_some()
            || self.creating_playlist
            || self.renaming_track_id.is_some()
            || self.menu_creating
            || self.eq_saving_preset
            || self.plugin_modal.is_some()
    }

    fn hovered_needs_marquee(&self) -> bool {
        if self.main_window.is_none() || self.show_settings {
            return false;
        }
        if let Some((ref tid, _)) = self.hovered_track {
            if let Some(tr) = self.state.tracks.iter().find(|t| &t.id == tid) {
                let est = crate::ui::widgets::marquee_text::estimate_text_width_px(&tr.title, 12.0);
                let is_compact =
                    self.state.main_is_lyrics && self.state.side_content == SideContent::Songs;
                let budget = if is_compact {
                    110.0
                } else {
                    (self.panel_anim.current[1] - 260.0).max(80.0)
                };
                if est > budget {
                    return true;
                }
            }
        }
        if let Some(ref pid) = self.hovered_playlist_id {
            if let Some(pl) = self.state.playlists.iter().find(|p| &p.id == pid) {
                let est = crate::ui::widgets::marquee_text::estimate_text_width_px(&pl.name, 12.0);
                if est > 110.0 {
                    return true;
                }
            }
        }
        false
    }

    fn needs_animation_tick(&self) -> bool {
        self.panel_anim.is_animating()
            || self.search_anim.is_animating()
            || self.handle_fade.is_animating()
            || self.lyric_anim_started.is_some()
            || self.next_confirm_anim.is_some()
            || self.compact_float_leave_at.is_some()
            || self.dragging_track_id.is_some()
            || self.hovered_needs_marquee()
            || (self.state.is_playing && self.main_window.is_some())
    }

    fn clear_compact_float(&mut self) {
        self.hovered_track = None;
        self.compact_float_hovered = false;
        self.compact_float_leave_at = None;
        self.marquee_started_at = None;
    }

    fn rebuild_list_cache(&mut self) {
        self.cached_filtered_tracks = self.state.filtered_tracks();
        self.cached_fav_set = self.state.favorite_track_ids.iter().cloned().collect();
    }

    fn scroll_to_current_track_task(&self) -> Task<Message> {
        let Some(cur) = self.state.current_track() else {
            return Task::none();
        };
        let Some(idx) = self
            .cached_filtered_tracks
            .iter()
            .position(|t| t.id == cur.id)
        else {
            return Task::none();
        };
        let target_y =
            (idx as f32 * ROW_HEIGHT - self.song_viewport_h * 0.5 + ROW_HEIGHT * 0.5).max(0.0);
        scrollable::scroll_to(
            song_list_scroll_id(),
            scrollable::AbsoluteOffset {
                x: 0.0,
                y: target_y,
            },
        )
    }

    /// Iced 更新函数（高频交互/动画消息跳过列表缓存重建，确保万首曲库 O(1) 零卡顿）
    pub fn update(&mut self, message: Message) -> Task<Message> {
        let skip_cache_refresh = matches!(
            message,
            Message::AnimationTick(_)
                | Message::BackgroundEventsTick(_)
                | Message::SystemPollTick(_)
                | Message::SongListScrolled(_, _)
                | Message::SongRowEntered(_, _)
                | Message::SongRowExited(_)
                | Message::CompactFloatHovered(_)
                | Message::SidebarPlaylistEntered(_)
                | Message::SidebarPlaylistExited(_)
                | Message::SidebarScrolled
                | Message::PanelEntered(_)
                | Message::PanelExited(_)
                | Message::HandleEntered(_)
                | Message::HandleExited(_)
                | Message::CloseButtonHovered(_)
                | Message::SearchBoxHovered(_)
                | Message::VolumeHovered(_)
                | Message::GlobalCursorMoved(_)
                | Message::GlobalMousePressed(_)
                | Message::SettingsScrolled
                | Message::WindowResized(_, _)
                | Message::Noop
        );
        let task = self.handle_message(message);
        if !skip_cache_refresh {
            self.rebuild_list_cache();
        }
        task
    }

    fn handle_message(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::MainWindowOpened(id) => {
                self.main_window = Some(id);
                window::run_with_handle(id, |handle| {
                    use raw_window_handle::RawWindowHandle;
                    match handle.as_raw() {
                        RawWindowHandle::Win32(win32) => {
                            let hwnd = win32.hwnd.get();
                            win::apply_win11_rounded_corners(hwnd);
                            win::enable_window_ime(hwnd);
                            Some(hwnd)
                        }
                        _ => None,
                    }
                })
                .map(Message::MainWindowHwndReady)
            }
            Message::MainWindowHwndReady(hwnd) => {
                self.main_hwnd = hwnd;
                #[cfg(target_os = "windows")]
                if let Some(h) = hwnd {
                    self.taskbar = TaskbarToolbar::attach(
                        h,
                        self.state.is_playing,
                        &self.state.accent_color,
                        self.taskbar_is_dark,
                        self.texts.previous,
                        self.texts.play,
                        self.texts.pause,
                        self.texts.next,
                    );
                }
                Task::none()
            }
            Message::MiniWindowOpened(id) => {
                self.mini_window = Some(id);
                self.mini_unfocus_deadline = None;
                Task::batch([
                    window::run_with_handle(id, |handle| {
                        use raw_window_handle::RawWindowHandle;
                        if let RawWindowHandle::Win32(win32) = handle.as_raw() {
                            let hwnd = win32.hwnd.get();
                            tray::apply_tool_window_style(hwnd);
                            win::apply_win11_rounded_corners(hwnd);
                            win::enable_window_ime(hwnd);
                        }
                    })
                    .discard(),
                    window::gain_focus(id),
                ])
            }
            Message::MiniDragWindow => {
                if let Some(id) = self.mini_window {
                    return window::drag(id);
                }
                Task::none()
            }
            Message::MiniOpenMain => {
                let mut tasks = Vec::new();
                if let Some(mid) = self.mini_window.take() {
                    self.mini_unfocus_deadline = None;
                    tasks.push(window::close(mid));
                }
                tasks.push(self.open_or_focus_main_window());
                Task::batch(tasks)
            }
            Message::MiniToggleFavorite => {
                if let Some(tid) = self.state.current_track().map(|t| t.id.clone()) {
                    self.state.toggle_favorite(&tid);
                    let _ = storage::save_state(&self.state.to_persisted());
                }
                Task::none()
            }
            Message::WindowResized(id, size) => {
                if Some(id) == self.main_window {
                    self.window_size = size;
                    self.sync_panel_targets(false);
                    self.sync_search_target(false);
                    return window::get_maximized(id).map(Message::MaximizedSynced);
                }
                Task::none()
            }
            Message::MaximizedSynced(maxed) => {
                self.is_maximized = maxed;
                if !maxed {
                    self.state.window_size = crate::models::WindowState {
                        width: self.window_size.width.round() as u32,
                        height: self.window_size.height.round() as u32,
                    };
                }
                Task::none()
            }
            Message::DragWindow => {
                // 点击顶部栏空白区拖动时，若搜索词为空则收起搜索框
                self.search_focused = false;
                if self.state.search_query.is_empty() && self.search_expanded {
                    self.search_expanded = false;
                    self.sync_search_target(true);
                }
                if let Some(id) = self.main_window {
                    let now = Instant::now();
                    if let Some(prev) = self.last_titlebar_press {
                        if now.duration_since(prev) < Duration::from_millis(350) {
                            self.last_titlebar_press = None;
                            return Task::batch([
                                window::toggle_maximize(id),
                                window::get_maximized(id).map(Message::MaximizedSynced),
                            ]);
                        }
                    }
                    self.last_titlebar_press = Some(now);
                    return window::drag(id);
                }
                Task::none()
            }
            Message::MinimizeWindow => {
                if let Some(id) = self.main_window {
                    return window::minimize(id, true);
                }
                Task::none()
            }
            Message::ToggleMaximize => {
                if let Some(id) = self.main_window {
                    return Task::batch([
                        window::toggle_maximize(id),
                        window::get_maximized(id).map(Message::MaximizedSynced),
                    ]);
                }
                Task::none()
            }
            Message::CloseButtonHovered(hovered) => {
                self.close_btn_hovered = hovered;
                Task::none()
            }
            Message::CloseRequested(id) => {
                if Some(id) == self.mini_window {
                    self.mini_window = None;
                    self.mini_unfocus_deadline = None;
                    return window::close(id);
                }
                if Some(id) == self.main_window {
                    if self.flush_persist().is_err() {
                        let title = "FlashMusic".to_string();
                        let msg = self.texts.save_failed.to_string();
                        return Task::perform(
                            async move {
                                let _ = rfd::AsyncMessageDialog::new()
                                    .set_title(&title)
                                    .set_description(&msg)
                                    .set_level(rfd::MessageLevel::Error)
                                    .show()
                                    .await;
                            },
                            |_| Message::Noop,
                        );
                    }
                    if self.state.close_behavior != "exit" {
                        // 最小化到托盘：关闭主窗但守护进程常驻，内存瞬间回落至 ~12MB
                        self.main_window = None;
                        self.main_hwnd = None;
                        #[cfg(target_os = "windows")]
                        {
                            self.taskbar = None;
                        }
                        return window::close(id);
                    }
                    self.desktop_lyrics.shutdown();
                    self.tray = None;
                    return iced::exit();
                }
                window::close(id)
            }
            Message::ToggleSettings => {
                self.show_settings = !self.show_settings;
                self.font_picker_open = false;
                if !self.show_settings {
                    self.eq_saving_preset = false;
                    self.eq_preset_error = None;
                    if self.color_picker_open {
                        let _ = self.handle_message(Message::SettingsColorPickerCancel);
                    }
                } else {
                    self.settings_tab = SettingsTab::General;
                }
                Task::none()
            }
            Message::FocusSearch => {
                self.search_expanded = true;
                self.search_focused = true;
                self.sync_search_target(true);
                text_input::focus(search_input_id())
            }
            Message::SearchBoxHovered(hovered) => {
                self.search_box_hovered = hovered;
                Task::none()
            }
            Message::SearchInputChanged(val) => {
                self.state.search_query = val;
                self.search_expanded = true;
                self.search_focused = true;
                self.song_scroll_y = 0.0;
                self.sync_search_target(true);
                scrollable::scroll_to(
                    song_list_scroll_id(),
                    scrollable::AbsoluteOffset { x: 0.0, y: 0.0 },
                )
            }
            Message::ClearSearch => {
                self.state.search_query.clear();
                self.search_expanded = true;
                self.search_focused = true;
                self.song_scroll_y = 0.0;
                self.sync_search_target(true);
                Task::batch([
                    text_input::focus(search_input_id()),
                    scrollable::scroll_to(
                        song_list_scroll_id(),
                        scrollable::AbsoluteOffset { x: 0.0, y: 0.0 },
                    ),
                ])
            }
            Message::LocateCurrent => {
                if self.state.current_track().is_some() {
                    // 无条件切回播放来源视图（来源已删或为 None 则回全部歌曲），清空搜索词
                    let target_view = match self.state.playing_from_playlist_id.as_deref() {
                        Some(id)
                            if id == crate::utils::playlist::FAVORITES_VIEW_ID
                                || self.state.playlists.iter().any(|p| p.id == id) =>
                        {
                            Some(id.to_string())
                        }
                        _ => None,
                    };
                    self.state.active_playlist_id = target_view;
                    self.state.search_query.clear();
                    self.show_settings = false;
                    // 释放键盘焦点，但保持搜索框点击前的展开宽度不变（防收窄跳动）
                    self.search_focused = false;
                    self.rebuild_list_cache();
                    return Task::batch([
                        iced::widget::focus_next(),
                        self.scroll_to_current_track_task(),
                    ]);
                }
                Task::none()
            }
            Message::BodyBackgroundPressed => {
                self.search_focused = false;
                if self.state.search_query.is_empty() && self.search_expanded {
                    self.search_expanded = false;
                    self.sync_search_target(true);
                }
                Task::none()
            }
            Message::PanelEntered(panel) => {
                if self.dragging_track_id.is_some() {
                    return Task::none();
                }
                self.hovered_panel = Some(panel);
                self.handle_fade
                    .sync_targets(self.hovered_panel, self.hovered_handle);
                Task::none()
            }
            Message::PanelExited(panel) => {
                if self.dragging_track_id.is_some() {
                    return Task::none();
                }
                if self.hovered_panel == Some(panel) {
                    self.hovered_panel = None;
                    self.hovered_handle = None;
                    self.handle_fade
                        .sync_targets(self.hovered_panel, self.hovered_handle);
                }
                Task::none()
            }
            Message::HandleEntered(slot) => {
                if self.dragging_track_id.is_some() {
                    return Task::none();
                }
                self.hovered_handle = Some(slot);
                self.handle_fade
                    .sync_targets(self.hovered_panel, self.hovered_handle);
                Task::none()
            }
            Message::HandleExited(slot) => {
                if self.dragging_track_id.is_some() {
                    return Task::none();
                }
                if self.hovered_handle == Some(slot) {
                    self.hovered_handle = None;
                    self.handle_fade
                        .sync_targets(self.hovered_panel, self.hovered_handle);
                }
                Task::none()
            }
            Message::ToggleMainSidebar => {
                self.clear_compact_float();
                self.playlist_menu = None;
                self.state.toggle_main_sidebar();
                self.sync_panel_targets(true);
                Task::none()
            }
            Message::CollapseSidebar => {
                self.clear_compact_float();
                self.playlist_menu = None;
                self.state.collapse_sidebar();
                self.sync_panel_targets(true);
                Task::none()
            }
            Message::EnterLyrics => {
                self.clear_compact_float();
                self.playlist_menu = None;
                self.state.enter_lyrics();
                self.sync_panel_targets(true);
                Task::none()
            }
            Message::ExpandPlaylistsOverSongs => {
                self.clear_compact_float();
                self.playlist_menu = None;
                self.state.expand_playlists_over_songs();
                self.sync_panel_targets(true);
                Task::none()
            }
            Message::SidebarViewPressed(view_id) => {
                // 单击立即切换浏览视图（严格保留搜索词且不改 playing_from_playlist_id）
                let view_changed = self.state.active_playlist_id != view_id;
                self.state.active_playlist_id = view_id.clone();
                // 处于「歌单 + 歌词」状态时，点击侧栏歌单项自动切换为「歌单 + 歌曲」模式
                if self.state.main_is_lyrics && self.state.side_content == SideContent::Playlists {
                    self.clear_compact_float();
                    self.playlist_menu = None;
                    self.state.main_is_lyrics = false;
                    self.state.clear_full_lyrics_snapshot();
                    self.sync_panel_targets(true);
                }
                let now = Instant::now();
                let is_double = self
                    .last_sidebar_click
                    .as_ref()
                    .map(|(prev_id, prev_t)| {
                        *prev_id == view_id
                            && now.duration_since(*prev_t) < Duration::from_millis(350)
                    })
                    .unwrap_or(false);
                if let Some(ref vid) = view_id {
                    if vid != crate::utils::playlist::FAVORITES_VIEW_ID {
                        self.hovered_playlist_id = Some(vid.clone());
                    } else {
                        self.hovered_playlist_id = None;
                    }
                } else {
                    self.hovered_playlist_id = None;
                }
                if is_double {
                    self.last_sidebar_click = None;
                    if let Some(idx) = self.state.prepare_play_view(view_id.as_deref()) {
                        self.play_track_at(idx, true, false);
                    }
                } else {
                    self.last_sidebar_click = Some((view_id, now));
                }
                if view_changed {
                    self.song_scroll_y = 0.0;
                    self.hovered_track = None;
                    return scrollable::scroll_to(
                        song_list_scroll_id(),
                        scrollable::AbsoluteOffset { x: 0.0, y: 0.0 },
                    );
                }
                Task::none()
            }
            Message::SidebarPlaylistEntered(id) => {
                if self.dragging_track_id.is_some() {
                    return Task::none();
                }
                let changed = self.hovered_playlist_id.as_deref() != Some(id.as_str());
                self.hovered_playlist_id = Some(id);
                if changed {
                    self.marquee_started_at = Some(Instant::now());
                }
                Task::none()
            }
            Message::SidebarPlaylistExited(id) => {
                if self.dragging_track_id.is_some() {
                    return Task::none();
                }
                if self.hovered_playlist_id.as_deref() == Some(id.as_str()) {
                    self.hovered_playlist_id = None;
                    if self.hovered_track.is_none() {
                        self.marquee_started_at = None;
                    }
                }
                Task::none()
            }
            Message::SidebarStartRename(id) => {
                if let Some(pl) = self.state.playlists.iter().find(|p| p.id == id) {
                    self.creating_playlist = false;
                    self.creating_playlist_error = None;
                    self.editing_playlist_id = Some(id);
                    self.editing_playlist_name = pl.name.clone();
                    self.editing_playlist_error = None;
                    return Task::batch([
                        text_input::focus(rename_playlist_input_id()),
                        text_input::select_all(rename_playlist_input_id()),
                    ]);
                }
                Task::none()
            }
            Message::SidebarRenameInput(val) => {
                self.editing_playlist_name = val.chars().take(40).collect();
                self.editing_playlist_error = None;
                Task::none()
            }
            Message::SidebarConfirmRename => {
                let Some(id) = self.editing_playlist_id.clone() else {
                    return Task::none();
                };
                let norm = normalize_playlist_name(&self.editing_playlist_name);
                if norm.is_empty() {
                    self.editing_playlist_error = Some(self.texts.playlist_name);
                    return Task::none();
                }
                if is_playlist_name_taken(&self.state.playlists, &norm, Some(&id)) {
                    self.editing_playlist_error = Some(self.texts.playlist_exists);
                    return Task::none();
                }
                if self.state.rename_playlist(&id, &norm) {
                    self.editing_playlist_id = None;
                    self.editing_playlist_name.clear();
                    self.editing_playlist_error = None;
                    let _ = storage::save_state(&self.state.to_persisted());
                }
                Task::none()
            }
            Message::SidebarCancelRename => {
                self.editing_playlist_id = None;
                self.editing_playlist_name.clear();
                self.editing_playlist_error = None;
                Task::none()
            }
            Message::SidebarDeletePlaylist(id) => {
                if self.editing_playlist_id.as_deref() == Some(id.as_str()) {
                    self.editing_playlist_id = None;
                    self.editing_playlist_error = None;
                }
                if self.hovered_playlist_id.as_deref() == Some(id.as_str()) {
                    self.hovered_playlist_id = None;
                }
                if self.state.delete_playlist_with_undo(&id) {
                    let _ = storage::save_state(&self.state.to_persisted());
                }
                Task::none()
            }
            Message::SidebarUndoDelete => {
                if self.state.undo_delete_playlist() {
                    let _ = storage::save_state(&self.state.to_persisted());
                }
                Task::none()
            }
            Message::SidebarStartCreate => {
                self.editing_playlist_id = None;
                self.editing_playlist_error = None;
                self.creating_playlist = true;
                self.creating_playlist_name.clear();
                self.creating_playlist_error = None;
                text_input::focus(create_playlist_input_id())
            }
            Message::SidebarCreateInput(val) => {
                self.creating_playlist_name = val.chars().take(40).collect();
                self.creating_playlist_error = None;
                Task::none()
            }
            Message::SidebarConfirmCreate => {
                let norm = normalize_playlist_name(&self.creating_playlist_name);
                // 纯空白直接收起不报错
                if norm.is_empty() {
                    self.creating_playlist = false;
                    self.creating_playlist_name.clear();
                    self.creating_playlist_error = None;
                    return Task::none();
                }
                if is_playlist_name_taken(&self.state.playlists, &norm, None) {
                    self.creating_playlist_error = Some(self.texts.playlist_exists);
                    return Task::none();
                }
                if let Some(pl) = self.state.create_playlist(&norm) {
                    self.state.active_playlist_id = Some(pl.id);
                    self.creating_playlist = false;
                    self.creating_playlist_name.clear();
                    self.creating_playlist_error = None;
                    let _ = storage::save_state(&self.state.to_persisted());
                }
                Task::none()
            }
            Message::SidebarCancelCreate => {
                self.creating_playlist = false;
                self.creating_playlist_name.clear();
                self.creating_playlist_error = None;
                Task::none()
            }
            Message::SidebarScrolled => {
                self.sidebar_last_scroll = Some(Instant::now());
                Task::none()
            }
            Message::SongListScrolled(y, vp_h) => {
                self.song_scroll_y = y;
                self.song_viewport_h = vp_h.max(200.0);
                self.song_last_scroll = Some(Instant::now());
                if self.state.main_is_lyrics && self.state.side_content == SideContent::Songs {
                    self.clear_compact_float();
                }
                Task::none()
            }
            Message::SongRowClicked(track_id) => {
                let now = Instant::now();
                let is_double = self
                    .last_song_click
                    .as_ref()
                    .map(|(prev_id, prev_t)| {
                        *prev_id == track_id
                            && now.duration_since(*prev_t) < Duration::from_millis(450)
                    })
                    .unwrap_or(false);
                if is_double {
                    self.last_song_click = None;
                    if let Some(idx) = self.state.tracks.iter().position(|t| t.id == track_id) {
                        self.play_track_at(idx, true, false);
                    }
                } else {
                    // 单击/触摸轻点同时展开该行操作区（触摸屏无 Hover 态，单击即显操作条与拖拽把手）
                    if let Some(row_idx) = self
                        .cached_filtered_tracks
                        .iter()
                        .position(|t| t.id == track_id)
                    {
                        self.hovered_track = Some((track_id.clone(), row_idx));
                        self.marquee_started_at = Some(now);
                    }
                    self.last_song_click = Some((track_id, now));
                }
                Task::none()
            }
            Message::SongRowEntered(tid, idx) => {
                if self.dragging_track_id.is_some() {
                    return Task::none();
                }
                self.compact_float_leave_at = None;
                let changed = self
                    .hovered_track
                    .as_ref()
                    .map(|(prev, _)| prev != &tid)
                    .unwrap_or(true);
                self.hovered_track = Some((tid, idx));
                if changed {
                    self.marquee_started_at = Some(Instant::now());
                }
                Task::none()
            }
            Message::SongRowExited(tid) => {
                if self.dragging_track_id.is_some() {
                    return Task::none();
                }
                // 仅当离开的正是当前悬停行时才处理退出，彻底避免从下往上滑动时的同帧覆盖竞态
                if self.hovered_track.as_ref().map(|(cur, _)| cur.as_str()) != Some(tid.as_str()) {
                    return Task::none();
                }
                if self.state.main_is_lyrics && self.state.side_content == SideContent::Songs {
                    // 紧凑模式：移出行启动 150ms 延迟，给指针移向行外悬浮条留时间
                    if !self.compact_float_hovered {
                        self.compact_float_leave_at =
                            Some(Instant::now() + Duration::from_millis(150));
                    }
                } else {
                    self.hovered_track = None;
                    self.marquee_started_at = None;
                }
                Task::none()
            }
            Message::CompactFloatHovered(entered) => {
                self.compact_float_hovered = entered;
                if entered {
                    self.compact_float_leave_at = None;
                } else {
                    self.compact_float_leave_at = Some(Instant::now() + Duration::from_millis(150));
                }
                Task::none()
            }
            Message::SongDragStart(track_id) => {
                if self.renaming_track_id.is_none() {
                    let from_idx = self
                        .cached_filtered_tracks
                        .iter()
                        .position(|t| t.id == track_id);
                    self.dragging_track_id = Some(track_id);
                    self.drop_target_slot = from_idx;
                    self.drag_pointer_y = None;
                    self.hovered_playlist_id = None;
                    self.hovered_handle = None;
                }
                Task::none()
            }
            Message::GlobalCursorMoved(pt) => {
                if self.dragging_track_id.is_some() {
                    self.drag_pointer_y = Some(pt.y);
                    // 标题栏高 36px，列表顶内边距 6px；按四舍五入定位到最近的两个条目缝隙（0..=total）
                    let rel_y = (pt.y - 36.0 - 6.0 + self.song_scroll_y).max(0.0);
                    let total = self.cached_filtered_tracks.len();
                    let slot = ((rel_y / ROW_HEIGHT).round() as usize).min(total);
                    self.drop_target_slot = Some(slot);
                }
                Task::none()
            }
            Message::GlobalMousePressed(win_id) => {
                if Some(win_id) == self.main_window && !self.show_settings {
                    if self.state.search_visible() && self.search_box_hovered {
                        if !self.search_expanded {
                            self.search_expanded = true;
                            self.search_focused = true;
                            self.sync_search_target(true);
                        }
                    } else if self.search_focused || self.search_expanded {
                        // 点击搜索框以外任意区域（含顶部栏、歌曲侧栏、歌曲列表、歌词区、控制栏）即失焦并在无词时收起
                        self.search_focused = false;
                        if self.state.search_query.is_empty() && self.search_expanded {
                            self.search_expanded = false;
                            self.sync_search_target(true);
                        }
                    }
                }
                Task::none()
            }
            Message::GlobalMouseReleased => {
                self.drag_pointer_y = None;
                if let (Some(from_id), Some(slot)) =
                    (self.dragging_track_id.take(), self.drop_target_slot.take())
                {
                    let from_idx = self
                        .cached_filtered_tracks
                        .iter()
                        .position(|t| t.id == from_id);
                    if let Some(from_i) = from_idx {
                        let target_id = if slot < from_i {
                            // 向上拖：插到 tracks[slot] 之前
                            self.cached_filtered_tracks.get(slot).map(|t| t.id.clone())
                        } else if slot > from_i + 1 {
                            // 向下拖：插到 tracks[slot - 1] 之后（支持 slot == total 拖到列表末尾）
                            self.cached_filtered_tracks
                                .get(slot - 1)
                                .map(|t| t.id.clone())
                        } else {
                            None
                        };
                        if let Some(to_id) = target_id {
                            if from_id != to_id && self.state.move_track_to_id(&from_id, &to_id) {
                                let _ = storage::save_state(&self.state.to_persisted());
                            }
                        }
                    }
                } else {
                    self.dragging_track_id = None;
                    self.drop_target_slot = None;
                }
                Task::none()
            }
            Message::GlobalTouchPressed(win_id, finger, pt) => {
                if Some(win_id) != self.main_window {
                    return Task::none();
                }
                // 设置页弹窗打开时，触摸非弹窗区域（含遮罩、标题栏或控制栏）立即关闭弹窗
                if self.show_settings && (self.font_picker_open || self.color_picker_open) {
                    let body_top = 40.0_f32;
                    let body_h = (self.window_size.height - 116.0).max(200.0);
                    let cx = self.window_size.width * 0.5;
                    let cy = body_top + body_h * 0.5;
                    let (half_w, half_h) = if self.font_picker_open {
                        (204.0_f32, 220.0_f32)
                    } else {
                        (152.0_f32, 162.0_f32)
                    };
                    let outside_modal = (pt.x - cx).abs() > half_w || (pt.y - cy).abs() > half_h;
                    if outside_modal {
                        if self.font_picker_open {
                            self.font_picker_open = false;
                        }
                        if self.color_picker_open {
                            let _ = self.handle_message(Message::SettingsColorPickerCancel);
                        }
                        return Task::none();
                    }
                }
                let search_visible = !self.show_settings && self.state.search_visible();
                let search_cx = self.window_size.width * 0.5;
                let in_search_box = search_visible
                    && pt.y <= 42.0
                    && (pt.x - search_cx).abs() <= self.search_anim.current * 0.5 + 8.0;
                if in_search_box {
                    if !self.search_expanded {
                        self.search_expanded = true;
                        self.search_focused = true;
                        self.sync_search_target(true);
                    }
                } else if !self.show_settings && (self.search_focused || self.search_expanded) {
                    // 触摸搜索框以外任意区域（含顶部栏、列表、歌词与控制栏）即失焦并在无词时收起
                    self.search_focused = false;
                    if self.state.search_query.is_empty() && self.search_expanded {
                        self.search_expanded = false;
                        self.sync_search_target(true);
                    }
                }
                // 仅在主体区边缘或已展开侧栏区域起始触摸时跟踪横滑手势
                let in_body_y = pt.y >= 40.0 && pt.y <= self.window_size.height - 76.0;
                if !self.show_settings
                    && in_body_y
                    && self.dragging_track_id.is_none()
                    && (pt.x <= 32.0
                        || pt.x >= self.window_size.width - 32.0
                        || (self.state.side_content != SideContent::None && pt.x <= 260.0))
                {
                    self.touch_swipe = Some((finger, pt, false));
                } else {
                    self.touch_swipe = None;
                }
                Task::none()
            }
            Message::GlobalTouchMoved(finger, pt) => {
                if self.dragging_track_id.is_some() {
                    self.drag_pointer_y = Some(pt.y);
                    let rel_y = (pt.y - 36.0 - 6.0 + self.song_scroll_y).max(0.0);
                    let total = self.cached_filtered_tracks.len();
                    let slot = ((rel_y / ROW_HEIGHT).round() as usize).min(total);
                    self.drop_target_slot = Some(slot);
                    return Task::none();
                }
                if let Some((f, start, triggered)) = self.touch_swipe {
                    if f == finger && !triggered {
                        let dx = pt.x - start.x;
                        let dy = pt.y - start.y;
                        if dx.abs() >= 52.0 && dx.abs() > dy.abs() * 1.5 {
                            self.touch_swipe = Some((f, start, true));
                            if dx > 0.0 && start.x <= 32.0 {
                                if self.state.side_content == SideContent::None {
                                    return self.update(Message::ToggleMainSidebar);
                                } else if self.state.main_is_lyrics
                                    && self.state.side_content == SideContent::Songs
                                {
                                    return self.update(Message::ExpandPlaylistsOverSongs);
                                }
                            } else if dx < 0.0 {
                                if start.x >= self.window_size.width - 32.0 {
                                    if !self.state.main_is_lyrics {
                                        return self.update(Message::EnterLyrics);
                                    } else if self.state.side_content != SideContent::None {
                                        return self.update(Message::CollapseSidebar);
                                    }
                                } else if self.state.side_content != SideContent::None
                                    && start.x <= 260.0
                                {
                                    return self.update(Message::CollapseSidebar);
                                }
                            }
                        }
                    }
                }
                Task::none()
            }
            Message::GlobalTouchEnded(finger, _pt) => {
                if self.touch_swipe.is_some_and(|(f, _, _)| f == finger) {
                    self.touch_swipe = None;
                }
                if self.dragging_track_id.is_some() {
                    return self.update(Message::GlobalMouseReleased);
                }
                Task::none()
            }
            Message::WindowUnfocused(id) => {
                if Some(id) == self.mini_window {
                    // 迷你窗失焦后 80ms 快速自动关闭（兼顾防瞬间焦点抖动与点击外部干脆收起）
                    self.mini_unfocus_deadline = Some(Instant::now() + Duration::from_millis(80));
                    return Task::perform(
                        async {
                            tokio::time::sleep(Duration::from_millis(85)).await;
                            Instant::now()
                        },
                        Message::BackgroundEventsTick,
                    );
                }
                self.dragging_track_id = None;
                self.drop_target_slot = None;
                self.clear_compact_float();
                Task::none()
            }
            Message::WindowFocused(id) => {
                if Some(id) == self.mini_window {
                    self.mini_unfocus_deadline = None;
                    return Task::none();
                }
                if self.show_settings && self.settings_tab == SettingsTab::DefaultApps {
                    self.default_apps_status = default_apps::get_default_app_status();
                }
                Task::none()
            }
            Message::SongPlayNext(track_id) => {
                self.state.play_next_track(&track_id);
                self.next_confirm_anim = Some((track_id, Instant::now()));
                Task::none()
            }
            Message::SongToggleFavorite(track_id) => {
                self.state.toggle_favorite(&track_id);
                let _ = storage::save_state(&self.state.to_persisted());
                Task::none()
            }
            Message::SongOpenPlaylistMenu(track_id, row_idx) => {
                if self
                    .playlist_menu
                    .as_ref()
                    .map(|(tid, _, _)| tid == &track_id)
                    .unwrap_or(false)
                {
                    self.playlist_menu = None;
                    return Task::none();
                }
                let is_compact =
                    self.state.main_is_lyrics && self.state.side_content == SideContent::Songs;
                let row_screen_y = 36.0 + 6.0 + (row_idx as f32 * ROW_HEIGHT) - self.song_scroll_y;
                let menu_w = 168.0_f32;
                let menu_est_h = 210.0_f32;
                let x = if is_compact {
                    (250.0 - 16.0 - menu_w).max(8.0)
                } else {
                    (self.window_size.width - menu_w - 48.0).max(8.0)
                };
                // 下方剩余空间不足 150px 时自动向上弹出
                let y = if self.window_size.height - (row_screen_y + ROW_HEIGHT) < 150.0 {
                    (row_screen_y - menu_est_h).max(8.0)
                } else {
                    (row_screen_y + ROW_HEIGHT).min(self.window_size.height - 60.0)
                };
                self.playlist_menu = Some((track_id, x, y));
                self.menu_creating = false;
                self.menu_create_name.clear();
                self.menu_create_error = None;
                Task::none()
            }
            Message::ClosePlaylistMenu => {
                self.playlist_menu = None;
                self.menu_creating = false;
                self.menu_create_name.clear();
                self.menu_create_error = None;
                Task::none()
            }
            Message::PlaylistMenuToggle(pl_id, track_id) => {
                self.state.toggle_playlist_track(&pl_id, &track_id);
                self.playlist_menu = None;
                let _ = storage::save_state(&self.state.to_persisted());
                Task::none()
            }
            Message::PlaylistMenuStartCreate => {
                self.menu_creating = true;
                self.menu_create_name.clear();
                self.menu_create_error = None;
                text_input::focus(menu_create_playlist_input_id())
            }
            Message::PlaylistMenuCreateInput(val) => {
                self.menu_create_name = val.chars().take(40).collect();
                self.menu_create_error = None;
                Task::none()
            }
            Message::PlaylistMenuCreateConfirm => {
                let norm = normalize_playlist_name(&self.menu_create_name);
                if norm.is_empty() {
                    self.menu_creating = false;
                    self.menu_create_name.clear();
                    self.menu_create_error = None;
                    return Task::none();
                }
                if is_playlist_name_taken(&self.state.playlists, &norm, None) {
                    self.menu_create_error = Some(self.texts.playlist_exists);
                    return Task::none();
                }
                if let Some(pl) = self.state.create_playlist(&norm) {
                    if let Some((tid, _, _)) = self.playlist_menu.take() {
                        self.state.add_to_playlist(&pl.id, &tid);
                    }
                    self.menu_creating = false;
                    self.menu_create_name.clear();
                    self.menu_create_error = None;
                    let _ = storage::save_state(&self.state.to_persisted());
                }
                Task::none()
            }
            Message::PlaylistMenuCreateCancel => {
                self.menu_creating = false;
                self.menu_create_name.clear();
                self.menu_create_error = None;
                Task::none()
            }
            Message::SongOpenFolder(path) => {
                let _ = file_ops::reveal_in_folder(&path);
                Task::none()
            }
            Message::SongStartRename(track_id) => {
                if let Some(title) = self
                    .state
                    .tracks
                    .iter()
                    .find(|t| t.id == track_id)
                    .map(|t| t.title.clone())
                {
                    self.clear_compact_float();
                    self.playlist_menu = None;
                    self.renaming_track_id = Some(track_id);
                    self.renaming_track_text = title;
                    self.renaming_track_error = None;
                    return Task::batch([
                        text_input::focus(rename_track_input_id()),
                        text_input::select_all(rename_track_input_id()),
                    ]);
                }
                Task::none()
            }
            Message::SongRenameInput(val) => {
                self.renaming_track_text = val;
                self.renaming_track_error = None;
                Task::none()
            }
            Message::SongRenameConfirm => {
                let Some(tid) = self.renaming_track_id.clone() else {
                    return Task::none();
                };
                let Some(old_path) = self
                    .state
                    .tracks
                    .iter()
                    .find(|t| t.id == tid)
                    .map(|t| t.path.clone())
                else {
                    self.renaming_track_id = None;
                    return Task::none();
                };
                match file_ops::rename_track_file_on_disk(&old_path, &self.renaming_track_text) {
                    Ok(res) => {
                        let new_path = res.path.clone();
                        let was_playing = self.state.is_playing;
                        let resume_pos =
                            self.audio.current_position().unwrap_or(self.state.position);
                        let is_cur = self.state.apply_rename_result(&tid, res);
                        if is_cur && was_playing {
                            let _ =
                                self.audio
                                    .load_and_play(&new_path, resume_pos, self.state.volume);
                        }
                        self.renaming_track_id = None;
                        self.renaming_track_text.clear();
                        self.renaming_track_error = None;
                        let _ = storage::save_state(&self.state.to_persisted());
                    }
                    Err(err) => {
                        self.renaming_track_error = Some(match err {
                            RenameError::EmptyName | RenameError::InvalidChars => {
                                self.texts.invalid_file_name
                            }
                            RenameError::TargetExists => self.texts.file_already_exists,
                            _ => self.texts.rename_failed,
                        });
                    }
                }
                Task::none()
            }
            Message::SongRenameCancel => {
                self.renaming_track_id = None;
                self.renaming_track_text.clear();
                self.renaming_track_error = None;
                Task::none()
            }
            Message::SongRemove(track_id) => {
                if self.state.is_favorites_view() {
                    return Task::none();
                }
                if let Some(pl_id) = self.state.active_playlist_id.clone() {
                    self.state.remove_from_playlist(&pl_id, &track_id);
                } else {
                    let was_current = self.state.current_track().map(|t| t.id.as_str())
                        == Some(track_id.as_str());
                    let fallback = self.state.remove_track(&track_id);
                    if was_current {
                        if let Some(next_idx) = fallback {
                            self.play_track_at(next_idx, false, true);
                        } else {
                            self.audio.stop();
                            self.state.is_playing = false;
                        }
                    }
                }
                let _ = storage::save_state(&self.state.to_persisted());
                Task::none()
            }
            Message::OpenLibrarySettings => {
                self.settings_tab = SettingsTab::Library;
                self.show_settings = true;
                Task::none()
            }
            Message::SeekStart(sec) => {
                self.seeking = true;
                self.seek_preview = sec.clamp(0.0, self.state.duration.max(0.0));
                Task::none()
            }
            Message::SeekMove(sec) => {
                if self.seeking {
                    self.seek_preview = sec.clamp(0.0, self.state.duration.max(0.0));
                }
                Task::none()
            }
            Message::SeekCommit(sec) => {
                let target = sec.clamp(0.0, self.state.duration.max(0.0));
                self.seeking = false;
                self.state.position = target;
                self.audio.seek(target);
                let _ = storage::save_state(&self.state.to_persisted());
                Task::none()
            }
            Message::ToggleFullLyrics => {
                self.clear_compact_float();
                self.playlist_menu = None;
                self.show_settings = self.state.toggle_full_lyrics(self.show_settings);
                if !self.show_settings {
                    self.font_picker_open = false;
                    if self.color_picker_open {
                        let _ = self.handle_message(Message::SettingsColorPickerCancel);
                    }
                }
                self.sync_panel_targets(true);
                Task::none()
            }
            Message::TogglePlay => {
                self.toggle_play_pause();
                self.sync_tray_and_taskbar(false);
                Task::none()
            }
            Message::PlayPrev => {
                if let Some(idx) = self.state.resolve_prev_track() {
                    self.play_track_at(idx, false, true);
                }
                Task::none()
            }
            Message::PlayNextTrack => {
                if let Some(idx) = self.state.resolve_next_track_manual() {
                    self.play_track_at(idx, true, true);
                }
                Task::none()
            }
            Message::CyclePlayMode => {
                self.state.mode = self.state.mode.next_mode();
                let _ = storage::save_state(&self.state.to_persisted());
                Task::none()
            }
            Message::ToggleMute => {
                self.state.volume = if self.state.volume <= 0.001 { 0.7 } else { 0.0 };
                self.audio.set_volume(self.state.volume);
                let _ = storage::save_state(&self.state.to_persisted());
                Task::none()
            }
            Message::VolumeChanged(v, dragging) => {
                self.volume_dragging = dragging;
                self.state.volume = v.clamp(0.0, 1.0);
                self.audio.set_volume(self.state.volume);
                if !dragging {
                    let _ = storage::save_state(&self.state.to_persisted());
                }
                Task::none()
            }
            Message::VolumeHovered(h) => {
                self.volume_hovered = h;
                Task::none()
            }
            Message::LyricsSeekTo(sec) => {
                let target = sec.clamp(0.0, self.state.duration.max(0.0));
                self.state.position = target;
                self.audio.seek(target);
                self.lyric_manual_scroll_until = None;
                Task::none()
            }
            Message::LyricsWheelScrolled(dy) => {
                let max_y = ((self.state.current_lyrics.len().saturating_sub(1)) as f32)
                    * LYRIC_LINE_HEIGHT;
                self.lyric_scroll_y = (self.lyric_scroll_y + dy).clamp(0.0, max_y);
                self.lyric_anim_started = None;
                self.lyric_manual_scroll_until = Some(Instant::now() + Duration::from_secs(3));
                Task::none()
            }
            Message::SettingsSelectTab(tab) => {
                self.settings_tab = tab;
                self.font_picker_open = false;
                if self.color_picker_open {
                    let _ = self.handle_message(Message::SettingsColorPickerCancel);
                }
                if tab == SettingsTab::DefaultApps {
                    self.default_apps_status = default_apps::get_default_app_status();
                }
                Task::none()
            }
            Message::SettingsBack => {
                self.show_settings = false;
                self.font_picker_open = false;
                self.eq_saving_preset = false;
                self.eq_preset_error = None;
                if self.color_picker_open {
                    let _ = self.handle_message(Message::SettingsColorPickerCancel);
                }
                Task::none()
            }
            Message::SettingsSetTheme(mode) => {
                self.state.theme = mode.to_string();
                self.refresh_visuals();
                let _ = storage::save_state(&self.state.to_persisted());
                Task::none()
            }
            Message::SettingsSelectFont(family) => {
                let normalized = family.map(|s| s.trim().to_string()).filter(|s| {
                    !s.is_empty() && !s.eq_ignore_ascii_case(crate::ui::theme::DEFAULT_FONT_FAMILY)
                });
                self.state.font_family = normalized;
                crate::ui::theme::set_active_font(self.state.font_family.as_deref());
                self.push_desktop_lyrics_snapshot();
                let _ = storage::save_state(&self.state.to_persisted());
                Task::none()
            }
            Message::SettingsOpenFontPicker => {
                self.color_picker_open = false;
                self.font_picker_open = true;
                self.font_search.clear();
                text_input::focus(font_search_input_id())
            }
            Message::SettingsCloseFontPicker => {
                self.font_picker_open = false;
                Task::none()
            }
            Message::SettingsFontSearchInput(q) => {
                self.font_search = q;
                Task::none()
            }
            Message::SettingsSetAccent(hex) => {
                self.color_picker_open = false;
                self.color_picker_original_accent = None;
                self.color_picker_dragging_sv = false;
                self.color_picker_dragging_hue = false;
                self.state.accent_color = crate::utils::accent::normalize_accent(&hex);
                self.refresh_visuals();
                let _ = storage::save_state(&self.state.to_persisted());
                Task::none()
            }
            Message::SettingsPickCustomAccent => {
                if self.color_picker_open {
                    return self.update(Message::SettingsColorPickerCancel);
                }
                self.color_picker_open = true;
                self.color_picker_original_accent = Some(self.state.accent_color.clone());
                self.color_picker_dragging_sv = false;
                self.color_picker_dragging_hue = false;
                let init_hex = if self.state.accent_color == "default" {
                    "#8b5cf6".to_string()
                } else {
                    self.state.accent_color.clone()
                };
                self.color_picker_hsv = settings_view::hex_to_hsv(&init_hex);
                self.color_picker_hex = init_hex;
                Task::none()
            }
            Message::SettingsColorSvChanged(s, v, dragging) => {
                self.color_picker_dragging_sv = dragging;
                let (h, _, _) = self.color_picker_hsv;
                self.color_picker_hsv = (h, s.clamp(0.0, 1.0), v.clamp(0.0, 1.0));
                let hex = settings_view::hsv_to_hex(
                    self.color_picker_hsv.0,
                    self.color_picker_hsv.1,
                    self.color_picker_hsv.2,
                );
                self.color_picker_hex = hex.clone();
                // 仅实时预览，不落盘；需点击勾选确认后才正式保存
                self.state.accent_color = hex;
                self.palette = self.resolve_current_palette();
                self.push_desktop_lyrics_snapshot();
                Task::none()
            }
            Message::SettingsColorHueChanged(h, dragging) => {
                self.color_picker_dragging_hue = dragging;
                let (_, s, v) = self.color_picker_hsv;
                self.color_picker_hsv = (h.rem_euclid(360.0), s, v);
                let hex = settings_view::hsv_to_hex(
                    self.color_picker_hsv.0,
                    self.color_picker_hsv.1,
                    self.color_picker_hsv.2,
                );
                self.color_picker_hex = hex.clone();
                // 仅实时预览，不落盘；需点击勾选确认后才正式保存
                self.state.accent_color = hex;
                self.palette = self.resolve_current_palette();
                self.push_desktop_lyrics_snapshot();
                Task::none()
            }
            Message::SettingsColorHexInput(raw) => {
                let cleaned: String = raw.chars().take(7).collect();
                self.color_picker_hex = cleaned.clone();
                let trimmed = cleaned.trim();
                let candidate = if trimmed.starts_with('#') {
                    trimmed.to_string()
                } else {
                    format!("#{trimmed}")
                };
                if candidate.len() == 7 && candidate[1..].chars().all(|c| c.is_ascii_hexdigit()) {
                    let norm = crate::utils::accent::normalize_accent(&candidate);
                    self.color_picker_hsv = settings_view::hex_to_hsv(&norm);
                    self.state.accent_color = norm;
                    self.palette = self.resolve_current_palette();
                    self.push_desktop_lyrics_snapshot();
                }
                Task::none()
            }
            Message::SettingsColorPickerConfirm => {
                let hex = settings_view::hsv_to_hex(
                    self.color_picker_hsv.0,
                    self.color_picker_hsv.1,
                    self.color_picker_hsv.2,
                );
                self.state.accent_color = crate::utils::accent::normalize_accent(&hex);
                self.color_picker_open = false;
                self.color_picker_original_accent = None;
                self.color_picker_dragging_sv = false;
                self.color_picker_dragging_hue = false;
                self.refresh_visuals();
                let _ = storage::save_state(&self.state.to_persisted());
                Task::none()
            }
            Message::SettingsColorPickerCancel => {
                if let Some(orig) = self.color_picker_original_accent.take() {
                    self.state.accent_color = orig;
                }
                self.color_picker_open = false;
                self.color_picker_dragging_sv = false;
                self.color_picker_dragging_hue = false;
                self.refresh_visuals();
                Task::none()
            }
            Message::SettingsSetCloseToTray(val) => {
                self.state.close_behavior = if val {
                    "tray".to_string()
                } else {
                    "exit".to_string()
                };
                let _ = storage::save_state(&self.state.to_persisted());
                Task::none()
            }
            Message::SettingsToggleDesktopLyrics => {
                self.state.desktop_lyrics_enabled = !self.state.desktop_lyrics_enabled;
                if !self.state.desktop_lyrics_enabled {
                    self.state.desktop_lyrics_unlocked = false;
                    self.desktop_lyrics.set_unlocked(false);
                } else {
                    // 重新开启时清空快照去重缓存，确保立即推送最新歌词与配色
                    self.last_desktop_lyrics_snapshot = None;
                }
                self.desktop_lyrics
                    .set_visible(self.state.desktop_lyrics_enabled);
                self.sync_tray_and_taskbar(false);
                let _ = storage::save_state(&self.state.to_persisted());
                Task::none()
            }
            Message::SettingsDesktopLyricsFontChanged(sz) => {
                self.state.desktop_lyrics_font_size =
                    crate::utils::marquee::normalize_desktop_lyrics_font_size(sz);
                self.push_desktop_lyrics_snapshot();
                Task::none()
            }
            Message::SettingsDesktopLyricsFontReleased => {
                let _ = storage::save_state(&self.state.to_persisted());
                Task::none()
            }
            Message::SettingsRequestSetDefault => {
                let title = self.texts.set_as_default.to_string();
                let desc = self.texts.default_apps_note.to_string();
                let ok_lbl = self.texts.confirm.to_string();
                let cancel_lbl = self.texts.cancel.to_string();
                Task::perform(
                    async move {
                        let res = rfd::AsyncMessageDialog::new()
                            .set_title(&title)
                            .set_description(&desc)
                            .set_buttons(rfd::MessageButtons::OkCancelCustom(ok_lbl, cancel_lbl))
                            .show()
                            .await;
                        matches!(res, rfd::MessageDialogResult::Custom(ref s) if !s.is_empty())
                            || matches!(res, rfd::MessageDialogResult::Ok)
                    },
                    Message::SettingsDefaultConfirmDone,
                )
            }
            Message::SettingsDefaultConfirmDone(confirmed) => {
                if confirmed && default_apps::open_default_apps_settings().is_err() {
                    let title = self.texts.default_apps.to_string();
                    let desc = self.texts.default_apps_open_failed.to_string();
                    return Task::perform(
                        async move {
                            let _ = rfd::AsyncMessageDialog::new()
                                .set_title(&title)
                                .set_description(&desc)
                                .set_level(rfd::MessageLevel::Error)
                                .show()
                                .await;
                        },
                        |_| Message::Noop,
                    );
                }
                Task::none()
            }
            Message::SettingsRefreshDefaultApps => {
                self.default_apps_status = default_apps::get_default_app_status();
                Task::none()
            }
            Message::SettingsAddMusicFolder => {
                if self.scanning_library {
                    return Task::none();
                }
                Task::perform(
                    async move {
                        rfd::AsyncFileDialog::new()
                            .pick_folders()
                            .await
                            .map(|handles| {
                                handles
                                    .into_iter()
                                    .map(|h| h.path().to_string_lossy().to_string())
                                    .collect()
                            })
                            .unwrap_or_default()
                    },
                    Message::SettingsMusicFoldersPicked,
                )
            }
            Message::SettingsMusicFoldersPicked(folders) => {
                if folders.is_empty() {
                    return Task::none();
                }
                for f in folders {
                    if !self
                        .state
                        .watched_folders
                        .iter()
                        .any(|w| w.eq_ignore_ascii_case(&f))
                    {
                        self.state.watched_folders.push(f);
                    }
                }
                let _ = storage::save_state(&self.state.to_persisted());
                self.start_library_rescan()
            }
            Message::SettingsRescanMusic => {
                if self.scanning_library {
                    return Task::none();
                }
                self.start_library_rescan()
            }
            Message::SettingsMusicScanFinished(scan_res) => {
                self.scanning_library = false;
                let newly_added = self.state.merge_imported_tracks(&[], scan_res.tracks);
                let paths: Vec<String> = self.state.tracks.iter().map(|t| t.path.clone()).collect();
                let exists = scanner::check_paths_exist(&paths);
                let (_, fallback) = self.state.apply_missing_files_mask(&exists, true);
                if let Some(next_idx) = fallback {
                    self.play_track_at(next_idx, false, true);
                }
                let _ = storage::save_state(&self.state.to_persisted());

                let title = self.texts.library.to_string();
                let msg = if newly_added > 0 {
                    self.texts.import_success(newly_added)
                } else {
                    self.texts.no_new_songs.to_string()
                };
                Task::perform(
                    async move {
                        let _ = rfd::AsyncMessageDialog::new()
                            .set_title(&title)
                            .set_description(&msg)
                            .show()
                            .await;
                    },
                    |_| Message::Noop,
                )
            }
            Message::SettingsRemoveMusicFolder(folder) => {
                self.state
                    .watched_folders
                    .retain(|f| !f.eq_ignore_ascii_case(&folder));
                let _ = storage::save_state(&self.state.to_persisted());
                Task::none()
            }
            Message::SettingsAddLyricFolder => Task::perform(
                async move {
                    rfd::AsyncFileDialog::new()
                        .pick_folders()
                        .await
                        .map(|handles| {
                            handles
                                .into_iter()
                                .map(|h| h.path().to_string_lossy().to_string())
                                .collect()
                        })
                        .unwrap_or_default()
                },
                Message::SettingsLyricFoldersPicked,
            ),
            Message::SettingsLyricFoldersPicked(folders) => {
                for f in folders {
                    if !self
                        .state
                        .lyric_folders
                        .iter()
                        .any(|w| w.eq_ignore_ascii_case(&f))
                    {
                        self.state.lyric_folders.push(f);
                    }
                }
                let _ = storage::save_state(&self.state.to_persisted());
                if let Some(p) = self.state.current_track().map(|t| t.path.clone()) {
                    self.load_lyrics_for_path(&p);
                }
                Task::none()
            }
            Message::SettingsRemoveLyricFolder(folder) => {
                self.state
                    .lyric_folders
                    .retain(|f| !f.eq_ignore_ascii_case(&folder));
                let _ = storage::save_state(&self.state.to_persisted());
                Task::none()
            }
            Message::SettingsRescanLyrics => {
                if let Some(p) = self.state.current_track().map(|t| t.path.clone()) {
                    self.load_lyrics_for_path(&p);
                }
                Task::none()
            }
            Message::SettingsClearListClick => {
                let now = Instant::now();
                if self
                    .clear_confirm_until
                    .map(|deadline| now < deadline)
                    .unwrap_or(false)
                {
                    self.clear_confirm_until = None;
                    self.audio.stop();
                    self.state.clear_tracks();
                    let _ = storage::save_state(&self.state.to_persisted());
                } else {
                    self.clear_confirm_until = Some(now + Duration::from_secs(3));
                }
                Task::none()
            }
            Message::SettingsToggleEqBypass => {
                self.state.eq.enabled = !self.state.eq.enabled;
                self.audio
                    .update_eq(self.state.eq.enabled, &self.state.eq.gains);
                let _ = storage::save_state(&self.state.to_persisted());
                Task::none()
            }
            Message::SettingsApplyEqPreset(id) => {
                if self.state.apply_eq_preset(&id) {
                    self.audio
                        .update_eq(self.state.eq.enabled, &self.state.eq.gains);
                    let _ = storage::save_state(&self.state.to_persisted());
                }
                Task::none()
            }
            Message::SettingsDeleteEqPreset(id) => {
                self.state.delete_eq_preset(&id);
                let _ = storage::save_state(&self.state.to_persisted());
                Task::none()
            }
            Message::SettingsStartSaveEqPreset => {
                if self.state.eq.custom_presets.len() >= MAX_CUSTOM_PRESETS {
                    self.eq_preset_error = Some(self.texts.eq_preset_limit);
                    return Task::none();
                }
                self.eq_saving_preset = true;
                self.eq_preset_name.clear();
                self.eq_preset_error = None;
                text_input::focus(eq_preset_input_id())
            }
            Message::SettingsEqPresetInput(val) => {
                self.eq_preset_name = val.chars().take(24).collect();
                self.eq_preset_error = None;
                Task::none()
            }
            Message::SettingsEqPresetConfirm => {
                let trimmed = self.eq_preset_name.trim().to_string();
                if trimmed.is_empty() {
                    self.eq_saving_preset = false;
                    self.eq_preset_name.clear();
                    self.eq_preset_error = None;
                    return Task::none();
                }
                if self.state.eq.custom_presets.len() >= MAX_CUSTOM_PRESETS {
                    self.eq_preset_error = Some(self.texts.eq_preset_limit);
                    return Task::none();
                }
                if is_preset_name_taken(&trimmed, &self.state.eq.custom_presets) {
                    self.eq_preset_error = Some(self.texts.eq_preset_exists);
                    return Task::none();
                }
                if self.state.save_eq_preset(&trimmed) {
                    self.eq_saving_preset = false;
                    self.eq_preset_name.clear();
                    self.eq_preset_error = None;
                    let _ = storage::save_state(&self.state.to_persisted());
                }
                Task::none()
            }
            Message::SettingsEqPresetCancel => {
                self.eq_saving_preset = false;
                self.eq_preset_name.clear();
                self.eq_preset_error = None;
                Task::none()
            }
            Message::SettingsEqBandChanged(band, gain, dragging) => {
                self.eq_focused_band = Some(band);
                self.eq_dragging_band = if dragging { Some(band) } else { None };
                self.state.set_eq_band(band, gain);
                self.audio
                    .update_eq(self.state.eq.enabled, &self.state.eq.gains);
                if !dragging {
                    let _ = storage::save_state(&self.state.to_persisted());
                }
                Task::none()
            }
            Message::SettingsEqResetFlat => {
                self.state.reset_eq();
                self.audio
                    .update_eq(self.state.eq.enabled, &self.state.eq.gains);
                let _ = storage::save_state(&self.state.to_persisted());
                Task::none()
            }
            Message::SettingsSetLanguage(lang) => {
                self.state.language = lang.to_string();
                self.refresh_visuals();
                let _ = storage::save_state(&self.state.to_persisted());
                Task::none()
            }
            Message::SettingsTogglePlugin(plugin_id) => {
                if let Some(pos) = self
                    .state
                    .plugins
                    .enabled_ids
                    .iter()
                    .position(|id| id == &plugin_id)
                {
                    self.state.plugins.enabled_ids.remove(pos);
                    // 中止该插件正在进行的后台钩子（排除即将派发的 OnDisable）
                    self.running_hooks.retain(|(pid, _), (_, abort)| {
                        if pid == &plugin_id {
                            abort.abort();
                            false
                        } else {
                            true
                        }
                    });
                    if self
                        .plugin_modal
                        .as_ref()
                        .is_some_and(|m| m.plugin_id == plugin_id)
                    {
                        self.cancel_active_plugin_request();
                        self.plugin_modal = None;
                    }
                    self.dispatch_plugin_hook(&plugin_id, PluginHook::OnDisable);
                } else {
                    self.state.plugins.enabled_ids.push(plugin_id.clone());
                    self.dispatch_plugin_hook(&plugin_id, PluginHook::OnEnable);
                }
                self.sync_appearance_layers();
                self.refresh_visuals();
                self.push_desktop_lyrics_snapshot();
                let _ = storage::save_state(&self.state.to_persisted());
                Task::none()
            }
            Message::SettingsPluginConfigChanged(plugin_id, key, value) => {
                self.state
                    .plugins
                    .configs
                    .entry(plugin_id)
                    .or_default()
                    .insert(key, value);
                let _ = storage::save_state(&self.state.to_persisted());
                Task::none()
            }
            Message::SettingsPickPluginDir(plugin_id, key) => Task::perform(
                async move {
                    let picked = rfd::AsyncFileDialog::new()
                        .pick_folder()
                        .await
                        .map(|h| h.path().to_string_lossy().to_string());
                    (plugin_id, key, picked)
                },
                |(pid, k, dir)| Message::SettingsPluginDirPicked(pid, k, dir),
            ),
            Message::SettingsPluginDirPicked(plugin_id, key, Some(dir)) => {
                self.state
                    .plugins
                    .configs
                    .entry(plugin_id)
                    .or_default()
                    .insert(key, dir);
                let _ = storage::save_state(&self.state.to_persisted());
                Task::none()
            }
            Message::SettingsPluginDirPicked(_, _, None) => Task::none(),
            Message::SettingsOpenPluginsDir => {
                if let Ok(dir) = plugins::ensure_plugins_dir() {
                    let _ = std::process::Command::new("explorer.exe").arg(&dir).spawn();
                }
                Task::none()
            }
            Message::SettingsImportPluginZip => Task::perform(
                async move {
                    let picked = rfd::AsyncFileDialog::new()
                        .add_filter("FlashMusic Plugin", &["fmplugin"])
                        .pick_file()
                        .await
                        .map(|h| h.path().to_path_buf());
                    match picked {
                        Some(path) => {
                            let res = tokio::task::spawn_blocking(move || {
                                plugins::install_plugin_from_zip(&path)
                            })
                            .await
                            .unwrap_or_else(|e| Err(format!("安装任务异常中断: {e}")));
                            Some(res)
                        }
                        None => None,
                    }
                },
                Message::SettingsPluginImportFinished,
            ),
            Message::SettingsPluginImportFinished(Some(Ok(info))) => {
                self.plugin_packs = plugins::scan_plugins();
                self.sync_appearance_layers();
                self.refresh_visuals();
                self.push_desktop_lyrics_snapshot();
                let msg = if info.upgraded {
                    self.texts.plugin_upgraded(&info.plugin_name)
                } else {
                    self.texts.plugin_installed(&info.plugin_name)
                };
                self.show_toast(msg, "success");
                Task::none()
            }
            Message::SettingsPluginImportFinished(Some(Err(err))) => {
                self.show_toast(err, "error");
                Task::none()
            }
            Message::SettingsPluginImportFinished(None) => Task::none(),
            Message::SettingsUninstallPlugin(plugin_id) => {
                let now = Instant::now();
                let is_armed = self
                    .uninstall_confirm
                    .as_ref()
                    .is_some_and(|(id, deadline)| id == &plugin_id && now < *deadline);
                if !is_armed {
                    self.uninstall_confirm = Some((plugin_id, now + Duration::from_secs(4)));
                    return Task::none();
                }
                self.uninstall_confirm = None;

                let display_name = self
                    .plugin_packs
                    .iter()
                    .find(|p| p.id == plugin_id)
                    .map(|p| p.manifest.name.clone())
                    .unwrap_or_else(|| plugin_id.clone());
                self.running_hooks.retain(|(pid, _), (_, abort)| {
                    if pid == &plugin_id {
                        abort.abort();
                        false
                    } else {
                        true
                    }
                });
                if self
                    .plugin_modal
                    .as_ref()
                    .is_some_and(|m| m.plugin_id == plugin_id)
                {
                    self.cancel_active_plugin_request();
                    self.plugin_modal = None;
                }
                match plugins::uninstall_plugin(&plugin_id) {
                    Ok(()) => {
                        self.state.plugins.enabled_ids.retain(|id| id != &plugin_id);
                        self.state.plugins.configs.remove(&plugin_id);
                        self.expanded_plugin_ids.remove(&plugin_id);
                        self.plugin_packs = plugins::scan_plugins();
                        self.sync_appearance_layers();
                        self.refresh_visuals();
                        self.push_desktop_lyrics_snapshot();
                        let _ = storage::save_state(&self.state.to_persisted());
                        self.show_toast(self.texts.plugin_uninstalled(&display_name), "info");
                    }
                    Err(err) => {
                        self.show_toast(err, "error");
                    }
                }
                Task::none()
            }
            Message::SettingsTogglePluginExpanded(plugin_id) => {
                if !self.expanded_plugin_ids.remove(&plugin_id) {
                    self.expanded_plugin_ids.insert(plugin_id);
                }
                Task::none()
            }
            Message::SettingsRefreshPlugins => {
                self.plugin_packs = plugins::scan_plugins();
                self.sync_appearance_layers();
                self.refresh_visuals();
                self.push_desktop_lyrics_snapshot();
                Task::none()
            }
            Message::SettingsToggleAutoCheckUpdates => {
                self.state.auto_check_updates = !self.state.auto_check_updates;
                let _ = storage::save_state(&self.state.to_persisted());
                Task::none()
            }
            Message::SettingsCheckUpdates { silent } => {
                if matches!(
                    self.update_status,
                    settings_view::UpdateUiStatus::Checking
                        | settings_view::UpdateUiStatus::Downloading { .. }
                        | settings_view::UpdateUiStatus::Launching
                ) {
                    return Task::none();
                }
                if !silent {
                    self.update_status = settings_view::UpdateUiStatus::Checking;
                }
                Task::perform(
                    async move {
                        tokio::task::spawn_blocking(updater::check_for_updates)
                            .await
                            .unwrap_or_else(|e| Err(format!("检查更新任务异常: {e}")))
                    },
                    move |result| Message::UpdateCheckFinished { silent, result },
                )
            }
            Message::UpdateCheckFinished { silent, result } => {
                match result {
                    Ok(UpdateCheckOutcome::UpdateAvailable(info)) => {
                        let toast_msg = self.texts.update_available(&info.version);
                        self.update_status = settings_view::UpdateUiStatus::Available(info);
                        if silent {
                            self.show_toast(toast_msg, "info");
                        }
                    }
                    Ok(UpdateCheckOutcome::UpToDate { .. }) => {
                        if !silent {
                            self.update_status = settings_view::UpdateUiStatus::UpToDate;
                        }
                    }
                    Err(err) => {
                        if !silent {
                            self.update_status = settings_view::UpdateUiStatus::CheckFailed(err);
                        }
                    }
                }
                Task::none()
            }
            Message::SettingsStartUpdateDownload => {
                let info = match &self.update_status {
                    settings_view::UpdateUiStatus::Available(info)
                    | settings_view::UpdateUiStatus::DownloadFailed { info, .. } => info.clone(),
                    _ => return Task::none(),
                };
                let Some(url) = info.download_url.clone() else {
                    updater::open_url_in_browser(&info.html_url);
                    return Task::none();
                };
                let asset_name = info.asset_name.clone();
                let asset_size = info.asset_size;
                let (tx, rx) = std::sync::mpsc::channel();
                self.update_download_rx = Some(rx);
                self.update_status = settings_view::UpdateUiStatus::Downloading {
                    info,
                    downloaded: 0,
                    total: asset_size,
                };
                std::thread::spawn(move || {
                    updater::download_installer_streaming(
                        &url,
                        asset_name.as_deref(),
                        asset_size,
                        &tx,
                    );
                });
                Task::none()
            }
            Message::SettingsOpenReleaseNotes => {
                let url = match &self.update_status {
                    settings_view::UpdateUiStatus::Available(info)
                    | settings_view::UpdateUiStatus::Downloading { info, .. }
                    | settings_view::UpdateUiStatus::DownloadFailed { info, .. } => {
                        info.html_url.as_str()
                    }
                    _ => updater::RELEASES_PAGE_URL,
                };
                updater::open_url_in_browser(url);
                Task::none()
            }
            Message::ExternalPluginsInstallFinished(results) => {
                let mut any_ok = false;
                let mut last_ok_msg: Option<String> = None;
                let mut last_err: Option<String> = None;
                for res in results {
                    match res {
                        Ok(info) => {
                            any_ok = true;
                            let msg = if info.upgraded {
                                self.texts.plugin_upgraded(&info.plugin_name)
                            } else {
                                self.texts.plugin_installed(&info.plugin_name)
                            };
                            last_ok_msg = Some(msg);
                        }
                        Err(err) => {
                            last_err = Some(err);
                        }
                    }
                }
                if any_ok {
                    self.plugin_packs = plugins::scan_plugins();
                    self.sync_appearance_layers();
                    self.refresh_visuals();
                    self.push_desktop_lyrics_snapshot();
                    self.show_settings = true;
                    self.settings_tab = SettingsTab::Plugins;
                }
                if let Some(err) = last_err {
                    self.show_toast(err, "error");
                } else if let Some(msg) = last_ok_msg {
                    self.show_toast(msg, "info");
                }
                Task::none()
            }
            Message::PluginSlotClicked(plugin_id, slot_id) => {
                self.track_slot_menu = None;
                self.lyrics_ctx_menu = None;
                self.dispatch_plugin_interactive(
                    &plugin_id,
                    "slot_click",
                    serde_json::json!({ "slot_id": slot_id }),
                    None,
                );
                Task::none()
            }
            Message::PluginTrackSlotClicked(plugin_id, slot_id, track_id) => {
                self.track_slot_menu = None;
                self.dispatch_plugin_interactive(
                    &plugin_id,
                    "slot_click",
                    serde_json::json!({ "slot_id": slot_id }),
                    Some(&track_id),
                );
                Task::none()
            }
            Message::OpenTrackPluginMenu(track_id, row_idx) => {
                self.playlist_menu = None;
                let row_y = 36.0 + 6.0 + (row_idx as f32 * ROW_HEIGHT) - self.song_scroll_y;
                let x = (self.window_size.width - 196.0).max(16.0);
                let y = row_y.clamp(42.0, (self.window_size.height - 160.0).max(42.0));
                self.track_slot_menu = Some((track_id, x, y));
                Task::none()
            }
            Message::CloseTrackPluginMenu => {
                self.track_slot_menu = None;
                Task::none()
            }
            Message::OpenLyricsContextMenu(x, y) => {
                self.playlist_menu = None;
                self.track_slot_menu = None;
                let cx = x.clamp(8.0, (self.window_size.width - 184.0).max(8.0));
                let cy = y.clamp(42.0, (self.window_size.height - 160.0).max(42.0));
                self.lyrics_ctx_menu = Some((cx, cy));
                Task::none()
            }
            Message::CloseLyricsContextMenu => {
                self.lyrics_ctx_menu = None;
                Task::none()
            }
            Message::PluginModalInput(key, value) => {
                if let Some(ref mut modal) = self.plugin_modal {
                    modal.form.insert(key.clone(), value);
                    modal.active_input_key = Some(key);
                }
                Task::none()
            }
            Message::PluginModalChipSelect(key, value, action_id) => {
                if let Some(ref mut modal) = self.plugin_modal {
                    modal.form.insert(key, value);
                }
                if let Some(act) = action_id {
                    return self.update(Message::PluginModalAction(act, None));
                }
                Task::none()
            }
            Message::PluginModalAction(action_id, item_id) => {
                if let Some(modal) = self.plugin_modal.as_ref() {
                    let plugin_id = modal.plugin_id.clone();
                    let payload = serde_json::json!({
                        "modal_id": modal.schema.id,
                        "action_id": action_id,
                        "item_id": item_id,
                        "form": modal.form,
                        "state": modal.schema.state,
                    });
                    self.dispatch_plugin_interactive(&plugin_id, "ui_action", payload, None);
                }
                Task::none()
            }
            Message::PluginModalCancelBusy => {
                self.cancel_active_plugin_request();
                Task::none()
            }
            Message::PluginModalClose => {
                self.cancel_active_plugin_request();
                self.plugin_modal = None;
                Task::none()
            }
            Message::SettingsScrolled => {
                self.settings_last_scroll = Some(Instant::now());
                Task::none()
            }
            Message::ImeCommit(committed) => {
                if committed.is_empty() {
                    return Task::none();
                }
                if let Some(ref mut modal) = self.plugin_modal {
                    if let Some(ref key) = modal.active_input_key {
                        let entry = modal.form.entry(key.clone()).or_default();
                        entry.push_str(&committed);
                        return text_input::move_cursor_to_end(plugin_modal_input_id(key));
                    }
                    return Task::none();
                } else if self.font_picker_open {
                    self.font_search.push_str(&committed);
                    return text_input::move_cursor_to_end(font_search_input_id());
                } else if self.eq_saving_preset {
                    self.eq_preset_name.push_str(&committed);
                    self.eq_preset_error = None;
                    return text_input::move_cursor_to_end(eq_preset_input_id());
                } else if self.renaming_track_id.is_some() {
                    self.renaming_track_text.push_str(&committed);
                    self.renaming_track_error = None;
                    return text_input::move_cursor_to_end(rename_track_input_id());
                } else if self.creating_playlist {
                    self.creating_playlist_name.push_str(&committed);
                    self.creating_playlist_error = None;
                    return text_input::move_cursor_to_end(create_playlist_input_id());
                } else if self.editing_playlist_id.is_some() {
                    self.editing_playlist_name.push_str(&committed);
                    self.editing_playlist_error = None;
                    return text_input::move_cursor_to_end(rename_playlist_input_id());
                } else if self.menu_creating {
                    self.menu_create_name.push_str(&committed);
                    self.menu_create_error = None;
                    return text_input::move_cursor_to_end(menu_create_playlist_input_id());
                } else if self.search_focused && !self.show_settings {
                    self.state.search_query.push_str(&committed);
                    return text_input::move_cursor_to_end(search_input_id());
                }
                Task::none()
            }
            Message::KeyPressed(key, modifiers) => {
                // 屏蔽系统上下文菜单键与 Shift+F10
                if key == Key::Named(Named::ContextMenu)
                    || (modifiers.shift() && key == Key::Named(Named::F10))
                {
                    return Task::none();
                }
                if modifiers.command() {
                    match key.as_ref() {
                        Key::Character("f") | Key::Character("F") => {
                            if !self.show_settings && self.state.search_visible() {
                                return self.update(Message::FocusSearch);
                            }
                        }
                        Key::Character(",") => {
                            return self.update(Message::ToggleSettings);
                        }
                        _ => {}
                    }
                    return Task::none();
                }
                if key == Key::Named(Named::Escape) {
                    if self.lyrics_ctx_menu.is_some() {
                        return self.update(Message::CloseLyricsContextMenu);
                    } else if self.track_slot_menu.is_some() {
                        return self.update(Message::CloseTrackPluginMenu);
                    } else if self.plugin_modal.is_some() {
                        return self.update(Message::PluginModalClose);
                    } else if self.eq_saving_preset {
                        return self.update(Message::SettingsEqPresetCancel);
                    } else if self.renaming_track_id.is_some() {
                        return self.update(Message::SongRenameCancel);
                    } else if self.playlist_menu.is_some() {
                        return self.update(Message::ClosePlaylistMenu);
                    } else if self.editing_playlist_id.is_some() {
                        return self.update(Message::SidebarCancelRename);
                    } else if self.creating_playlist {
                        return self.update(Message::SidebarCancelCreate);
                    } else if self.color_picker_open {
                        return self.update(Message::SettingsColorPickerCancel);
                    } else if self.font_picker_open {
                        return self.update(Message::SettingsCloseFontPicker);
                    } else if self.show_settings {
                        self.show_settings = false;
                    } else if self.search_focused || self.search_expanded {
                        self.search_focused = false;
                        if self.state.search_query.is_empty() {
                            self.search_expanded = false;
                            self.sync_search_target(true);
                        }
                    }
                    return Task::none();
                }
                // 设置页音效分组：已聚焦 EQ 推子时支持键盘上下微调 ±0.5dB 与 Home/End 极值
                if self.show_settings
                    && self.settings_tab == SettingsTab::Sound
                    && self.state.eq.enabled
                    && !self.eq_saving_preset
                {
                    if let Some(band) = self.eq_focused_band {
                        let cur = self.state.eq.gains.get(band).copied().unwrap_or(0.0);
                        let next = match key {
                            Key::Named(Named::ArrowUp) => Some((cur + 0.5).min(12.0)),
                            Key::Named(Named::ArrowDown) => Some((cur - 0.5).max(-12.0)),
                            Key::Named(Named::Home) => Some(-12.0),
                            Key::Named(Named::End) => Some(12.0),
                            _ => None,
                        };
                        if let Some(g) = next {
                            return self.update(Message::SettingsEqBandChanged(band, g, false));
                        }
                    }
                }
                // 以下全局快捷键仅在无文本输入框聚焦且非设置页时触发
                if !self.has_active_text_input() && !self.show_settings {
                    match key {
                        Key::Named(Named::Space) => {
                            self.toggle_play_pause();
                        }
                        Key::Named(Named::ArrowLeft) => {
                            return self.update(Message::PlayPrev);
                        }
                        Key::Named(Named::ArrowRight) => {
                            return self.update(Message::PlayNextTrack);
                        }
                        Key::Named(Named::ArrowUp)
                            if !matches!(
                                self.hovered_panel,
                                Some(PanelKind::Songs | PanelKind::Lyrics)
                            ) =>
                        {
                            let v = (self.state.volume + 0.05).clamp(0.0, 1.0);
                            return self.update(Message::VolumeChanged(v, false));
                        }
                        Key::Named(Named::ArrowDown)
                            if !matches!(
                                self.hovered_panel,
                                Some(PanelKind::Songs | PanelKind::Lyrics)
                            ) =>
                        {
                            let v = (self.state.volume - 0.05).clamp(0.0, 1.0);
                            return self.update(Message::VolumeChanged(v, false));
                        }
                        _ => {}
                    }
                }
                Task::none()
            }
            Message::AnimationTick(now) => {
                self.anim_elapsed_secs = now
                    .saturating_duration_since(self.anim_started_at)
                    .as_secs_f32();
                self.panel_anim.tick(now, self.window_size.width);
                self.search_anim.tick(now);
                self.handle_fade.tick(now);

                // 同步原生音频实时进度并处理自然播完自动切歌
                if self.state.is_playing {
                    if self.audio.is_finished() {
                        if let Some(next_idx) = self.state.resolve_next_track() {
                            self.play_track_at(next_idx, true, true);
                        } else {
                            self.state.is_playing = false;
                            self.state.position = 0.0;
                            self.audio.stop();
                        }
                    } else if !self.seeking {
                        if let Some(pos) = self.audio.current_position() {
                            self.state.position = pos;
                        }
                    }
                }

                // 歌词当前行检测与 360ms 可中断平滑居中滚动
                if !self.state.current_lyrics.is_empty() {
                    let cur_pos = if self.seeking {
                        self.seek_preview
                    } else {
                        self.state.position
                    };
                    let idx = find_active_line_index(&self.state.current_lyrics, cur_pos)
                        .map(|i| i as isize)
                        .unwrap_or(-1);
                    if idx != self.lyric_active_index {
                        self.lyric_prev_active_index = self.lyric_active_index;
                        self.lyric_active_index = idx;
                        let manual_active = self
                            .lyric_manual_scroll_until
                            .map(|t| now < t)
                            .unwrap_or(false);
                        if !manual_active && idx >= 0 {
                            self.lyric_scroll_from = self.lyric_scroll_y;
                            self.lyric_scroll_target = idx as f32 * LYRIC_LINE_HEIGHT;
                            self.lyric_anim_started = Some(now);
                        }
                    }
                }
                if let Some(started) = self.lyric_anim_started {
                    let p = (now.saturating_duration_since(started).as_secs_f32() / 0.36)
                        .clamp(0.0, 1.0);
                    let ease = 1.0 - (1.0 - p).powi(3);
                    self.lyric_scroll_y = self.lyric_scroll_from
                        + (self.lyric_scroll_target - self.lyric_scroll_from) * ease;
                    if p >= 1.0 {
                        self.lyric_scroll_y = self.lyric_scroll_target;
                        self.lyric_anim_started = None;
                    }
                }
                self.push_desktop_lyrics_snapshot();

                // 300ms「添加到下一曲」动效自动收尾
                if let Some((_, started)) = self.next_confirm_anim {
                    if now.saturating_duration_since(started) >= Duration::from_millis(300) {
                        self.next_confirm_anim = None;
                    }
                }
                // 150ms 紧凑模式悬浮条离开自动关闭
                if let Some(deadline) = self.compact_float_leave_at {
                    if now >= deadline && !self.compact_float_hovered {
                        self.clear_compact_float();
                    }
                }
                // 拖拽调顺序边缘自动滚动（手指或鼠标拖至列表顶部/底部热区及更外侧时平滑滚动并同步目标槽位）
                if self.dragging_track_id.is_some() {
                    if let Some(py) = self.drag_pointer_y {
                        let list_top = 36.0_f32;
                        let list_bottom = (self.window_size.height - 76.0).max(list_top + 120.0);
                        let delta = drag_autoscroll_delta(py, list_top, list_bottom);
                        if delta.abs() > 0.01 {
                            let content_h =
                                self.cached_filtered_tracks.len() as f32 * ROW_HEIGHT + 12.0;
                            let max_scroll = (content_h - self.song_viewport_h).max(0.0);
                            let next_y = (self.song_scroll_y + delta).clamp(0.0, max_scroll);
                            if (next_y - self.song_scroll_y).abs() > 0.1 {
                                self.song_scroll_y = next_y;
                                self.song_last_scroll = Some(now);
                                let rel_y = (py - 36.0 - 6.0 + next_y).max(0.0);
                                let total = self.cached_filtered_tracks.len();
                                self.drop_target_slot =
                                    Some(((rel_y / ROW_HEIGHT).round() as usize).min(total));
                                return scrollable::scroll_to(
                                    song_list_scroll_id(),
                                    scrollable::AbsoluteOffset { x: 0.0, y: next_y },
                                );
                            }
                        }
                    }
                }
                Task::none()
            }
            Message::BackgroundEventsTick(now) => {
                if win::take_titlebar_pressed() {
                    self.search_focused = false;
                    if self.state.search_query.is_empty() && self.search_expanded {
                        self.search_expanded = false;
                        self.sync_search_target(true);
                    }
                }
                let mut tasks = Vec::new();
                // 托盘常驻（主窗已关闭）播放期间：同步进度、自然播完自动切歌并推送桌面歌词
                if self.main_window.is_none() && self.state.is_playing {
                    if self.audio.is_finished() {
                        if let Some(next_idx) = self.state.resolve_next_track() {
                            self.play_track_at(next_idx, true, true);
                        } else {
                            self.state.is_playing = false;
                            self.sync_tray_and_taskbar(false);
                        }
                    } else if !self.seeking {
                        if let Some(pos) = self.audio.current_position() {
                            self.state.position = pos;
                        }
                    }
                    self.push_desktop_lyrics_snapshot();
                }
                // 迷你窗失焦 80ms 自动关闭
                if let Some(deadline) = self.mini_unfocus_deadline {
                    if now >= deadline {
                        self.mini_unfocus_deadline = None;
                        if let Some(mid) = self.mini_window.take() {
                            tasks.push(window::close(mid));
                        }
                    }
                }
                // 处理托盘事件
                let mut tray_events = Vec::new();
                if let Some(ref mut rx) = self.tray_rx {
                    while let Ok(ev) = rx.try_recv() {
                        tray_events.push(ev);
                    }
                }
                for ev in tray_events {
                    match ev {
                        TrayAppEvent::SingleClick { x, y } => {
                            tasks.push(self.show_mini_window_at(x, y));
                        }
                        TrayAppEvent::DoubleClick => {
                            if let Some(mid) = self.mini_window.take() {
                                self.mini_unfocus_deadline = None;
                                tasks.push(window::close(mid));
                            }
                            tasks.push(self.open_or_focus_main_window());
                        }
                        TrayAppEvent::MenuToggleLyrics => {
                            tasks.push(self.update(Message::SettingsToggleDesktopLyrics));
                        }
                        TrayAppEvent::MenuToggleAdjustLyrics => {
                            if self.state.desktop_lyrics_enabled {
                                self.state.desktop_lyrics_unlocked =
                                    !self.state.desktop_lyrics_unlocked;
                                self.desktop_lyrics
                                    .set_unlocked(self.state.desktop_lyrics_unlocked);
                                self.sync_tray_and_taskbar(false);
                            }
                        }
                        TrayAppEvent::MenuQuit => {
                            tray::arm_quit_watchdog();
                            if self.flush_persist().is_ok() {
                                tray::mark_quit_confirmed();
                                self.desktop_lyrics.shutdown();
                                self.tray = None;
                                return iced::exit();
                            }
                            tray::mark_quit_confirmed();
                            let title = "FlashMusic".to_string();
                            let msg = self.texts.save_failed.to_string();
                            tasks.push(Task::perform(
                                async move {
                                    let _ = rfd::AsyncMessageDialog::new()
                                        .set_title(&title)
                                        .set_description(&msg)
                                        .set_level(rfd::MessageLevel::Error)
                                        .show()
                                        .await;
                                },
                                |_| Message::Noop,
                            ));
                        }
                    }
                }
                // 处理任务栏缩略图三键事件
                let mut tb_events = Vec::new();
                while let Ok(act) = self.taskbar_rx.try_recv() {
                    tb_events.push(act);
                }
                for act in tb_events {
                    match act {
                        TaskbarAction::Prev => tasks.push(self.update(Message::PlayPrev)),
                        TaskbarAction::TogglePlay => tasks.push(self.update(Message::TogglePlay)),
                        TaskbarAction::Next => tasks.push(self.update(Message::PlayNextTrack)),
                    }
                }
                // 处理桌面歌词窗口回传事件（拖动新坐标落盘 / Alt+F4 关闭同步开关）
                let mut dl_events = Vec::new();
                while let Ok(ev) = self.desktop_lyrics_rx.try_recv() {
                    dl_events.push(ev);
                }
                for ev in dl_events {
                    match ev {
                        DesktopLyricsEvent::PositionChanged { x, y } => {
                            self.state.desktop_lyrics_position =
                                Some(crate::models::LyricPosition { x, y });
                            let _ = storage::save_state(&self.state.to_persisted());
                        }
                        DesktopLyricsEvent::ClosedByUser => {
                            self.state.desktop_lyrics_enabled = false;
                            self.state.desktop_lyrics_unlocked = false;
                            self.sync_tray_and_taskbar(false);
                            let _ = storage::save_state(&self.state.to_persisted());
                        }
                    }
                }
                // 清理过期的插件卸载二次确认状态
                if self
                    .uninstall_confirm
                    .as_ref()
                    .is_some_and(|(_, deadline)| Instant::now() >= *deadline)
                {
                    self.uninstall_confirm = None;
                }

                // 消费单实例 IPC 事件（双击 .fmplugin / 音频文件或重复启动唤起主窗）
                let mut ipc_batches = Vec::new();
                if let Some(rx) = &mut self.ipc_rx {
                    while let Ok(files) = rx.try_recv() {
                        ipc_batches.push(files);
                    }
                }
                for files in ipc_batches {
                    tasks.push(self.open_or_focus_main_window());
                    if !files.is_empty() {
                        tasks.push(self.handle_external_paths(files));
                    }
                }

                // 消费应用内安装包下载流式事件
                let mut dl_events = Vec::new();
                let mut dl_disconnected = false;
                if let Some(rx) = &self.update_download_rx {
                    loop {
                        match rx.try_recv() {
                            Ok(ev) => dl_events.push(ev),
                            Err(std::sync::mpsc::TryRecvError::Empty) => break,
                            Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                                dl_disconnected = true;
                                break;
                            }
                        }
                    }
                }
                for ev in dl_events {
                    match ev {
                        DownloadEvent::Progress { downloaded, total } => {
                            if let settings_view::UpdateUiStatus::Downloading {
                                downloaded: cur,
                                total: tot,
                                ..
                            } = &mut self.update_status
                            {
                                *cur = downloaded;
                                if total.is_some() {
                                    *tot = total;
                                }
                            }
                        }
                        DownloadEvent::Finished(setup_path) => {
                            self.update_download_rx = None;
                            let prev_info = match &self.update_status {
                                settings_view::UpdateUiStatus::Downloading { info, .. } => {
                                    Some(info.clone())
                                }
                                _ => None,
                            };
                            self.update_status = settings_view::UpdateUiStatus::Launching;
                            if self.flush_persist().is_err() {
                                let err = self.texts.save_failed.to_string();
                                if let Some(info) = prev_info {
                                    self.update_status =
                                        settings_view::UpdateUiStatus::DownloadFailed {
                                            info,
                                            error: err,
                                        };
                                }
                                continue;
                            }
                            self.audio.stop();
                            match updater::launch_installer(&setup_path) {
                                Ok(()) => {
                                    tray::mark_quit_confirmed();
                                    self.desktop_lyrics.shutdown();
                                    self.tray = None;
                                    return iced::exit();
                                }
                                Err(err) => {
                                    if let Some(info) = prev_info {
                                        self.update_status =
                                            settings_view::UpdateUiStatus::DownloadFailed {
                                                info,
                                                error: err,
                                            };
                                    }
                                }
                            }
                        }
                        DownloadEvent::Failed(err) => {
                            self.update_download_rx = None;
                            if let settings_view::UpdateUiStatus::Downloading { info, .. } =
                                &self.update_status
                            {
                                self.update_status =
                                    settings_view::UpdateUiStatus::DownloadFailed {
                                        info: info.clone(),
                                        error: err,
                                    };
                            }
                        }
                    }
                }
                if dl_disconnected {
                    self.update_download_rx = None;
                }

                // 消费前台插件流式进度与完成事件（严格按 request_id 过滤过期响应）
                let mut stream_events = Vec::new();
                while let Ok(ev) = self.plugin_stream_rx.try_recv() {
                    stream_events.push(ev);
                }
                for ev in stream_events {
                    match ev {
                        PluginStreamEvent::Progress {
                            request_id,
                            plugin_id,
                            progress,
                            message,
                        } => {
                            if self.active_plugin_request_id == Some(request_id) {
                                if let Some(ref mut modal) = self.plugin_modal {
                                    if modal.plugin_id == plugin_id {
                                        modal.progress = progress;
                                        modal.progress_msg = message;
                                    }
                                }
                            }
                        }
                        PluginStreamEvent::Finished {
                            request_id,
                            plugin_id,
                            result,
                        } => {
                            if self.active_plugin_request_id == Some(request_id) {
                                self.active_plugin_request_id = None;
                                self.active_plugin_abort = None;
                                if let Some(ref mut modal) = self.plugin_modal {
                                    if modal.plugin_id == plugin_id {
                                        modal.busy = false;
                                        modal.progress = None;
                                        modal.progress_msg = None;
                                    }
                                }
                                match result {
                                    Ok(effects) => self.apply_host_effects(&plugin_id, effects),
                                    Err(err) => {
                                        if let Some(ref mut modal) = self.plugin_modal {
                                            if modal.plugin_id == plugin_id {
                                                modal.error = Some(err);
                                            } else {
                                                self.show_toast(err, "error");
                                            }
                                        } else {
                                            self.show_toast(err, "error");
                                        }
                                    }
                                }
                            }
                        }
                        PluginStreamEvent::HookFinished {
                            hook_seq,
                            plugin_id,
                            hook,
                            result,
                        } => {
                            let key = (plugin_id.clone(), hook);
                            let is_current = self
                                .running_hooks
                                .get(&key)
                                .is_some_and(|(seq, _)| *seq == hook_seq);
                            if is_current {
                                self.running_hooks.remove(&key);
                                if let Ok(effects) = result {
                                    self.apply_host_effects(&plugin_id, effects);
                                }
                            }
                        }
                    }
                }
                // 首次启动时触发已启用插件的 on_startup 钩子
                if !self.startup_hooks_dispatched {
                    self.startup_hooks_dispatched = true;
                    let enabled: Vec<String> = self.state.plugins.enabled_ids.clone();
                    for pid in enabled {
                        self.dispatch_plugin_hook(&pid, PluginHook::OnStartup);
                    }
                }
                // 300ms 尾随防抖：切歌事件钩子（新切歌会取消旧进程，不丢最终目标曲目）
                if let Some(due) = self.pending_track_hook_at {
                    if now >= due {
                        self.pending_track_hook_at = None;
                        let enabled: Vec<String> = self.state.plugins.enabled_ids.clone();
                        for pid in enabled {
                            self.dispatch_plugin_hook(&pid, PluginHook::OnTrackChange);
                        }
                    }
                }
                // 300ms 尾随防抖：播放/暂停状态钩子
                if let Some(due) = self.pending_play_state_hook_at {
                    if now >= due {
                        self.pending_play_state_hook_at = None;
                        let enabled: Vec<String> = self.state.plugins.enabled_ids.clone();
                        for pid in enabled {
                            self.dispatch_plugin_hook(&pid, PluginHook::OnPlayStateChange);
                        }
                    }
                }
                // Toast 3.5 秒自动消失
                if let Some(ref toast) = self.plugin_toast {
                    if now >= toast.expires_at {
                        self.plugin_toast = None;
                    }
                }
                if tasks.is_empty() {
                    Task::none()
                } else {
                    Task::batch(tasks)
                }
            }
            Message::SystemPollTick(now) => {
                let dark = win::system_uses_dark_theme();
                let tb_dark = win::system_taskbar_is_dark();
                if dark != self.system_dark || tb_dark != self.taskbar_is_dark {
                    self.system_dark = dark;
                    self.taskbar_is_dark = tb_dark;
                    self.refresh_visuals();
                }
                // 6 秒删除歌单撤销条自动到期清理
                if let Some(ref undo) = self.state.deleted_playlist_undo {
                    if now >= undo.expires_at {
                        self.state.deleted_playlist_undo = None;
                    }
                }
                // 3 秒「清空列表」二次确认自动超时恢复
                if let Some(deadline) = self.clear_confirm_until {
                    if now >= deadline {
                        self.clear_confirm_until = None;
                    }
                }
                Task::none()
            }
            Message::Noop => Task::none(),
        }
    }

    /// Iced 视图函数（按 window_id 区分主窗与迷你窗）
    pub fn view(&self, window_id: window::Id) -> Element<'_, Message> {
        let p = self.palette;
        let t = self.texts;

        if Some(window_id) == self.mini_window {
            let cur = self.state.current_track();
            let is_fav = cur
                .map(|tr| self.state.is_favorite(&tr.id))
                .unwrap_or(false);
            return mini_player::view(
                mini_player::MiniPlayerProps {
                    palette: p,
                    texts: t,
                    track_title: cur.map(|tr| tr.title.as_str()),
                    is_favorite: is_fav,
                    is_playing: self.state.is_playing,
                    position: self.state.position,
                    duration: self.state.duration,
                    mode: self.state.mode,
                },
                mini_player::MiniPlayerCallbacks {
                    on_drag: Message::MiniDragWindow,
                    on_open_main: Message::MiniOpenMain,
                    on_seek: Message::SeekCommit,
                    on_toggle_favorite: Message::MiniToggleFavorite,
                    on_prev: Message::PlayPrev,
                    on_toggle_play: Message::TogglePlay,
                    on_next: Message::PlayNextTrack,
                    on_cycle_mode: Message::CyclePlayMode,
                },
            );
        }

        // 同步搜索框与弹窗状态到原生 WM_NCHITTEST 钩子，保证标题栏鼠标/触摸拖动与双击最大化/还原原生跟手
        win::sync_titlebar_hit_state(
            !self.show_settings && self.state.search_visible(),
            self.search_anim.current,
            self.show_settings && (self.font_picker_open || self.color_picker_open),
        );
        // 同步当前活动输入框的光标坐标到 Win32 IME，使输入法候选框精准显示在光标正下方
        {
            use crate::ui::widgets::marquee_text::estimate_text_width_px;
            let win_w = self.window_size.width;
            let win_h = self.window_size.height;
            let (caret_x, caret_y) = if self.show_settings && self.font_picker_open {
                let body_h = (win_h - 116.0).max(200.0);
                let cy = 40.0 + body_h * 0.5;
                let text_w = estimate_text_width_px(&self.font_search, 12.0).min(340.0);
                (win_w * 0.5 - 200.0 + 24.0 + text_w, cy - 126.0)
            } else if self.show_settings && self.eq_saving_preset {
                let text_w = estimate_text_width_px(&self.eq_preset_name, 12.0).min(180.0);
                (170.0 + text_w, 220.0)
            } else if !self.show_settings && self.search_focused {
                let sw = self.search_anim.current;
                let text_w = estimate_text_width_px(&self.state.search_query, 12.0)
                    .min((sw - 68.0).max(0.0));
                (win_w * 0.5 - sw * 0.5 + 32.0 + text_w, 36.0)
            } else if self.creating_playlist {
                let text_w = estimate_text_width_px(&self.creating_playlist_name, 12.0).min(170.0);
                (26.0 + text_w, (win_h - 88.0).max(120.0))
            } else if self.editing_playlist_id.is_some() {
                let text_w = estimate_text_width_px(&self.editing_playlist_name, 12.0).min(170.0);
                (32.0 + text_w, 180.0)
            } else if self.renaming_track_id.is_some() {
                let text_w = estimate_text_width_px(&self.renaming_track_text, 13.0).min(300.0);
                let base_x = if self.state.side_content != SideContent::None {
                    274.0
                } else {
                    28.0
                };
                (base_x + text_w, 120.0)
            } else {
                (win_w * 0.5 - 80.0, 36.0)
            };
            win::set_ime_caret_pos(caret_x, caret_y);
        }

        let titlebar = title_bar::view(
            title_bar::TitleBarProps {
                palette: p,
                texts: t,
                search_visible: !self.show_settings && self.state.search_visible(),
                search_query: &self.state.search_query,
                search_width: self.search_anim.current,
                search_focused: self.search_focused,
                has_current_track: self.state.current_track().is_some(),
                show_settings: self.show_settings,
                is_maximized: self.is_maximized,
                close_hovered: self.close_btn_hovered,
                plugin_slots: &self.cached_titlebar_slots,
            },
            title_bar::TitleBarCallbacks {
                on_drag: Message::DragWindow,
                on_toggle_maximize: Message::ToggleMaximize,
                on_minimize: Message::MinimizeWindow,
                on_close: self
                    .main_window
                    .map(Message::CloseRequested)
                    .unwrap_or(Message::Noop),
                on_close_hover: Message::CloseButtonHovered,
                on_toggle_settings: Message::ToggleSettings,
                on_search_click: Message::FocusSearch,
                on_search_hover: Message::SearchBoxHovered,
                on_search_input: Message::SearchInputChanged,
                on_clear_search: Message::ClearSearch,
                on_locate_current: Message::LocateCurrent,
                on_plugin_slot: Message::PluginSlotClicked,
            },
        );

        let body_clickable: Element<'_, Message> = if self.show_settings {
            self.view_settings_placeholder()
        } else {
            mouse_area(self.view_five_state_track())
                .on_press(Message::BodyBackgroundPressed)
                .into()
        };

        let controls = player_controls::view(
            player_controls::PlayerControlsProps {
                palette: p,
                texts: t,
                track_title: self.state.current_track().map(|tr| tr.title.as_str()),
                is_playing: self.state.is_playing,
                position: self.state.position,
                duration: self.state.duration,
                seeking: self.seeking,
                seek_preview: self.seek_preview,
                mode: self.state.mode,
                volume: self.state.volume,
                volume_hovered: self.volume_hovered,
                volume_dragging: self.volume_dragging,
                anim_elapsed_secs: self.anim_elapsed_secs,
            },
            player_controls::PlayerControlsCallbacks {
                on_seek_start: Message::SeekStart,
                on_seek_move: Message::SeekMove,
                on_seek_commit: Message::SeekCommit,
                on_toggle_full_lyrics: Message::ToggleFullLyrics,
                on_prev: Message::PlayPrev,
                on_toggle_play: Message::TogglePlay,
                on_next: Message::PlayNextTrack,
                on_cycle_mode: Message::CyclePlayMode,
                on_toggle_mute: Message::ToggleMute,
                on_volume_change: Message::VolumeChanged,
                on_volume_hover: Message::VolumeHovered,
            },
        );

        let main_layout = column![
            titlebar,
            container(body_clickable)
                .width(Length::Fill)
                .height(Length::Fill)
                .style(move |_theme: &Theme| container::Style {
                    background: Some(Background::Color(p.bg_primary)),
                    ..Default::default()
                }),
            controls,
        ]
        .width(Length::Fill)
        .height(Length::Fill);

        let modal_blocking = self.has_blocking_overlay();
        let mut root_layers: Vec<Element<'_, Message>> = Vec::new();
        if let Some(bg_layer) = self.render_appearance_background() {
            root_layers.push(bg_layer);
        }
        root_layers.push(crate::ui::widgets::pointer_blocker(
            main_layout,
            modal_blocking,
        ));

        // 紧凑模式行外纵向悬浮操作条（严格右缘对齐所悬停行右缘，拖拽或弹窗打开期间隐藏）
        if !self.show_settings
            && !modal_blocking
            && self.dragging_track_id.is_none()
            && self.state.main_is_lyrics
            && self.state.side_content == SideContent::Songs
            && self.renaming_track_id.is_none()
        {
            if let Some((ref tid, row_idx)) = self.hovered_track {
                if let Some(tr) = self.state.tracks.iter().find(|t| &t.id == tid) {
                    let is_fav = self.state.is_favorite(&tr.id);
                    let bar_w = 30.0_f32;
                    let bar_h = if self.state.is_favorites_view() {
                        136.0_f32
                    } else {
                        162.0_f32
                    };
                    // 250px 侧栏扣除右侧 16px 把手槽与 1px 分隔线
                    let x = (250.0 - 16.0 - 1.0 - bar_w).max(8.0);
                    let row_top = 36.0 + 6.0 + (row_idx as f32 * ROW_HEIGHT) - self.song_scroll_y;
                    let y = row_top.clamp(8.0, (self.window_size.height - bar_h - 8.0).max(8.0));
                    let cb = self.song_list_callbacks();
                    root_layers.push(song_list::view_compact_float_actions(
                        p,
                        t,
                        tr,
                        row_idx,
                        is_fav,
                        self.state.is_favorites_view(),
                        self.state.active_playlist_id.is_some(),
                        !self.cached_track_slots.is_empty(),
                        x,
                        y,
                        Message::CompactFloatHovered,
                        &cb,
                    ));
                }
            }
        }

        // 168px 歌单归属 Toggle 弹出菜单
        if let Some((ref tid, mx, my)) = self.playlist_menu {
            root_layers.push(song_list::view_playlist_menu(
                p,
                t,
                tid,
                &self.state.playlists,
                mx,
                my,
                self.menu_creating,
                &self.menu_create_name,
                self.menu_create_error,
                Message::ClosePlaylistMenu,
                Message::PlaylistMenuToggle,
                Message::PlaylistMenuStartCreate,
                Message::PlaylistMenuCreateInput,
                Message::PlaylistMenuCreateConfirm,
                Message::PlaylistMenuCreateCancel,
            ));
        }

        // 歌词面板右键扩展槽位弹出菜单（lyrics.context_menu）
        if let Some((mx, my)) = self.lyrics_ctx_menu {
            if !self.cached_lyrics_ctx_slots.is_empty() {
                root_layers.push(plugin_modal::view_context_slot_menu(
                    p,
                    &self.cached_lyrics_ctx_slots,
                    mx,
                    my,
                    Message::PluginSlotClicked,
                    Message::CloseLyricsContextMenu,
                ));
            }
        }

        // 歌曲行统一扩展槽位弹出菜单（track.action）
        if let Some((ref tid, mx, my)) = self.track_slot_menu {
            if !self.cached_track_slots.is_empty() {
                root_layers.push(plugin_modal::view_track_slot_menu(
                    p,
                    tid,
                    &self.cached_track_slots,
                    mx,
                    my,
                    Message::PluginTrackSlotClicked,
                    Message::CloseTrackPluginMenu,
                ));
            }
        }

        // 通用原生插件模态弹窗
        if let Some(ref modal) = self.plugin_modal {
            root_layers.push(plugin_modal::view_plugin_modal(
                plugin_modal::PluginModalProps {
                    palette: p,
                    texts: t,
                    schema: &modal.schema,
                    form: &modal.form,
                    busy: modal.busy,
                    progress: modal.progress,
                    progress_msg: modal.progress_msg.as_deref(),
                    error: modal.error.as_deref(),
                },
                plugin_modal::PluginModalCallbacks {
                    on_input: Message::PluginModalInput,
                    on_chip_select: Message::PluginModalChipSelect,
                    on_action: Message::PluginModalAction,
                    on_cancel_busy: Message::PluginModalCancelBusy,
                    on_close: Message::PluginModalClose,
                },
            ));
        }

        // 底部自动消失 Toast 轻提示条
        if let Some(ref toast) = self.plugin_toast {
            root_layers.push(plugin_modal::view_toast(p, &toast.message, &toast.level));
        }

        // 顶层注入触摸实时坐标（enabled = false 仅修正 Windows 触摸屏首次轻触时的过期 cursor，不拦截滚动）
        crate::ui::widgets::touch_scroll(
            stack(root_layers).width(Length::Fill).height(Length::Fill),
            false,
        )
    }

    fn song_list_callbacks(&self) -> song_list::SongListCallbacks<Message> {
        song_list::SongListCallbacks {
            on_scroll: Message::SongListScrolled,
            on_row_click: Message::SongRowClicked,
            on_row_enter: Message::SongRowEntered,
            on_row_exit: Message::SongRowExited,
            on_start_drag: Message::SongDragStart,
            on_play_next: Message::SongPlayNext,
            on_toggle_favorite: Message::SongToggleFavorite,
            on_open_playlist_menu: Message::SongOpenPlaylistMenu,
            on_open_folder: Message::SongOpenFolder,
            on_start_rename: Message::SongStartRename,
            on_rename_input: Message::SongRenameInput,
            on_rename_confirm: Message::SongRenameConfirm,
            on_rename_cancel: Message::SongRenameCancel,
            on_remove_track: Message::SongRemove,
            on_open_track_plugins: Message::OpenTrackPluginMenu,
            on_open_library_settings: Message::OpenLibrarySettings,
        }
    }

    /// 5 态横向三面板平滑轨道（歌单 | 歌曲列表 | 歌词）
    fn view_five_state_track(&self) -> Element<'_, Message> {
        let p = self.palette;
        let t = self.texts;
        let [w_pl, w_songs, w_lyrics] = self.panel_anim.current;
        let mut track_row = row![].width(Length::Fill).height(Length::Fill);

        // 1. 歌单侧栏面板
        if w_pl >= 2.0 {
            let show_right_handle = self.hovered_panel == Some(PanelKind::Playlists);
            let right_gutter = self.edge_gutter(
                show_right_handle,
                true,
                HandleSlot::PlaylistsRight,
                Message::CollapseSidebar,
            );

            let sidebar_scroll_vis = self
                .sidebar_last_scroll
                .map(|ts| ts.elapsed() < Duration::from_millis(2000))
                .unwrap_or(false);

            let content = playlist_sidebar::view(
                playlist_sidebar::PlaylistSidebarProps {
                    palette: p,
                    texts: t,
                    total_tracks: self.state.tracks.len(),
                    favorite_count: self.state.favorite_track_ids.len(),
                    playlists: &self.state.playlists,
                    active_playlist_id: self.state.active_playlist_id.as_deref(),
                    playing_from_playlist_id: self.state.playing_from_playlist_id.as_deref(),
                    has_current_track: self.state.current_track().is_some(),
                    is_playing: self.state.is_playing,
                    anim_elapsed_secs: self.anim_elapsed_secs,
                    marquee_elapsed_secs: self
                        .marquee_started_at
                        .map(|t0| t0.elapsed().as_secs_f32())
                        .unwrap_or(0.0),
                    hovered_playlist_id: self.hovered_playlist_id.as_deref(),
                    editing_playlist_id: self.editing_playlist_id.as_deref(),
                    editing_name: &self.editing_playlist_name,
                    editing_error: self.editing_playlist_error,
                    creating_playlist: self.creating_playlist,
                    creating_name: &self.creating_playlist_name,
                    creating_error: self.creating_playlist_error,
                    deleted_undo: self.state.deleted_playlist_undo.as_ref(),
                    plugin_slots: &self.cached_sidebar_slots,
                    scrollbar_visible: sidebar_scroll_vis,
                },
                playlist_sidebar::PlaylistSidebarCallbacks {
                    on_select_view: Message::SidebarViewPressed,
                    on_playlist_enter: Message::SidebarPlaylistEntered,
                    on_playlist_exit: Message::SidebarPlaylistExited,
                    on_start_rename: Message::SidebarStartRename,
                    on_rename_input: Message::SidebarRenameInput,
                    on_rename_confirm: Message::SidebarConfirmRename,
                    on_rename_cancel: Message::SidebarCancelRename,
                    on_delete_playlist: Message::SidebarDeletePlaylist,
                    on_undo_delete: Message::SidebarUndoDelete,
                    on_start_create: Message::SidebarStartCreate,
                    on_create_input: Message::SidebarCreateInput,
                    on_create_confirm: Message::SidebarConfirmCreate,
                    on_create_cancel: Message::SidebarCancelCreate,
                    on_plugin_slot: Message::PluginSlotClicked,
                    on_scroll: Message::SidebarScrolled,
                },
            );

            let divider = container(Space::with_width(1.0))
                .width(1.0)
                .height(Length::Fill)
                .style(move |_theme: &Theme| container::Style {
                    background: Some(Background::Color(p.accent_soft)),
                    ..Default::default()
                });

            let panel = mouse_area(
                container(row![content, right_gutter, divider].height(Length::Fill))
                    .width(Length::Fixed(w_pl))
                    .height(Length::Fill)
                    .clip(true),
            )
            .on_enter(Message::PanelEntered(PanelKind::Playlists))
            .on_exit(Message::PanelExited(PanelKind::Playlists));

            track_row = track_row.push(panel);
        }

        // 2. 歌曲列表面板（全宽/剩余宽 或 250px 紧凑模式）
        if w_songs >= 2.0 {
            let is_compact =
                self.state.main_is_lyrics && self.state.side_content == SideContent::Songs;
            let show_handles = self.hovered_panel == Some(PanelKind::Songs);

            let left_gutter: Element<'_, Message> =
                if !self.state.main_is_lyrics && self.state.side_content == SideContent::None {
                    // 状态 1：左缘向右指把手 -> 状态 2 展开歌单
                    self.edge_gutter(
                        show_handles,
                        false,
                        HandleSlot::SongsLeft,
                        Message::ToggleMainSidebar,
                    )
                } else if is_compact {
                    // 状态 4：紧凑侧栏左缘向右指把手 -> 状态 5 切歌单
                    self.edge_gutter(
                        show_handles,
                        false,
                        HandleSlot::SongsLeft,
                        Message::ExpandPlaylistsOverSongs,
                    )
                } else {
                    Space::with_width(0.0).into()
                };

            let right_gutter: Element<'_, Message> = if is_compact {
                // 状态 4：紧凑侧栏右缘向左指把手 -> 状态 3 收起侧栏
                self.edge_gutter(
                    show_handles,
                    true,
                    HandleSlot::SongsRight,
                    Message::CollapseSidebar,
                )
            } else {
                // 状态 1 / 2：右缘向左指把手 -> 状态 4 进入歌词
                self.edge_gutter(
                    show_handles,
                    true,
                    HandleSlot::SongsRight,
                    Message::EnterLyrics,
                )
            };

            let scroll_vis = self
                .song_last_scroll
                .map(|ts| ts.elapsed() < Duration::from_millis(2000))
                .unwrap_or(false);
            let (next_tid, next_prog) = match self.next_confirm_anim {
                Some((ref tid, started)) => (
                    Some(tid.as_str()),
                    (started.elapsed().as_secs_f32() / 0.30).clamp(0.0, 1.0),
                ),
                None => (None, 0.0),
            };
            let marquee_secs = self
                .marquee_started_at
                .map(|t0| t0.elapsed().as_secs_f32())
                .unwrap_or(0.0);

            let content = song_list::view(
                song_list::SongListProps {
                    palette: p,
                    texts: t,
                    filtered_tracks: &self.cached_filtered_tracks,
                    total_library_tracks: self.state.tracks.len(),
                    search_query: &self.state.search_query,
                    active_playlist_id: self.state.active_playlist_id.as_deref(),
                    playing_from_playlist_id: self.state.playing_from_playlist_id.as_deref(),
                    is_favorites_view: self.state.is_favorites_view(),
                    current_track_id: self.state.current_track().map(|tr| tr.id.as_str()),
                    is_playing: self.state.is_playing,
                    compact: is_compact,
                    panel_width: w_songs,
                    scroll_y: self.song_scroll_y,
                    viewport_h: self.song_viewport_h,
                    scrollbar_visible: scroll_vis,
                    favorite_ids: &self.cached_fav_set,
                    hovered_track_id: self.hovered_track.as_ref().map(|(id, _)| id.as_str()),
                    dragging_track_id: self.dragging_track_id.as_deref(),
                    drop_target_slot: self.drop_target_slot,
                    renaming_track_id: self.renaming_track_id.as_deref(),
                    renaming_text: &self.renaming_track_text,
                    renaming_error: self.renaming_track_error,
                    next_confirm_track_id: next_tid,
                    next_confirm_progress: next_prog,
                    anim_elapsed_secs: self.anim_elapsed_secs,
                    marquee_elapsed_secs: marquee_secs,
                    has_track_plugin_slots: !self.cached_track_slots.is_empty(),
                },
                self.song_list_callbacks(),
            );

            let mut inner = row![left_gutter, content, right_gutter].height(Length::Fill);
            if is_compact {
                inner = inner.push(
                    container(Space::with_width(1.0))
                        .width(1.0)
                        .height(Length::Fill)
                        .style(move |_theme: &Theme| container::Style {
                            background: Some(Background::Color(p.accent_soft)),
                            ..Default::default()
                        }),
                );
            }

            let panel = mouse_area(
                container(inner)
                    .width(Length::Fixed(w_songs))
                    .height(Length::Fill)
                    .clip(true),
            )
            .on_enter(Message::PanelEntered(PanelKind::Songs))
            .on_exit(Message::PanelExited(PanelKind::Songs));

            track_row = track_row.push(panel);
        }

        // 3. 应用内歌词面板
        if w_lyrics >= 2.0 {
            let show_left_handle = self.hovered_panel == Some(PanelKind::Lyrics);
            // 状态 3 -> 状态 4，状态 4 -> 状态 1，状态 5 -> 状态 2，均走 ToggleMainSidebar
            let left_gutter = self.edge_gutter(
                show_left_handle,
                false,
                HandleSlot::LyricsLeft,
                Message::ToggleMainSidebar,
            );

            let lyric_anim_p = self
                .lyric_anim_started
                .map(|s| (s.elapsed().as_secs_f32() / 0.36).clamp(0.0, 1.0))
                .unwrap_or(1.0);
            let content = lyrics_panel::view(
                lyrics_panel::LyricsPanelProps {
                    palette: p,
                    texts: t,
                    track_title: self.state.current_track().map(|tr| tr.title.as_str()),
                    lyrics: &self.state.current_lyrics,
                    active_index: self.lyric_active_index,
                    prev_active_index: self.lyric_prev_active_index,
                    anim_progress: lyric_anim_p,
                    scroll_y: self.lyric_scroll_y,
                    position: if self.seeking {
                        self.seek_preview
                    } else {
                        self.state.position
                    },
                    plugin_slots: &self.cached_lyrics_empty_slots,
                    has_context_menu_slots: !self.cached_lyrics_ctx_slots.is_empty(),
                },
                Message::LyricsSeekTo,
                Message::LyricsWheelScrolled,
                Message::OpenLibrarySettings,
                Message::PluginSlotClicked,
                Message::OpenLyricsContextMenu,
            );

            let panel = mouse_area(
                container(row![left_gutter, content].height(Length::Fill))
                    .width(Length::Fixed(w_lyrics))
                    .height(Length::Fill)
                    .clip(true),
            )
            .on_enter(Message::PanelEntered(PanelKind::Lyrics))
            .on_exit(Message::PanelExited(PanelKind::Lyrics));

            track_row = track_row.push(panel);
        }

        track_row.into()
    }

    /// 16px 边缘把手槽（与列表同级，不遮挡右侧滚动条）
    fn edge_gutter(
        &self,
        visible: bool,
        flip: bool,
        slot: HandleSlot,
        on_click: Message,
    ) -> Element<'_, Message> {
        let hovered = self.hovered_handle == Some(slot);
        let opacity = self.handle_fade.opacity(slot);
        let handle_el: Element<'_, Message> = if visible || hovered || opacity > 0.005 {
            let h = sidebar_handle(self.palette, flip, hovered, opacity);
            mouse_area(
                container(h)
                    .width(16.0)
                    .height(68.0)
                    .align_x(if flip {
                        Alignment::End
                    } else {
                        Alignment::Start
                    })
                    .align_y(Alignment::Center),
            )
            .interaction(mouse::Interaction::Pointer)
            .on_enter(Message::HandleEntered(slot))
            .on_exit(Message::HandleExited(slot))
            .on_press(on_click)
            .into()
        } else {
            Space::with_width(16.0).into()
        };

        container(handle_el)
            .width(16.0)
            .height(Length::Fill)
            .align_y(Alignment::Center)
            .into()
    }

    /// 五分组设置中心视图
    fn view_settings_placeholder(&self) -> Element<'_, Message> {
        let scroll_vis = self
            .settings_last_scroll
            .map(|ts| ts.elapsed() < Duration::from_millis(2000))
            .unwrap_or(false);
        let clear_armed = self
            .clear_confirm_until
            .map(|deadline| Instant::now() < deadline)
            .unwrap_or(false);

        let uninstall_confirm_plugin_id = self
            .uninstall_confirm
            .as_ref()
            .filter(|(_, deadline)| Instant::now() < *deadline)
            .map(|(id, _)| id.as_str());
        settings_view::view(
            settings_view::SettingsViewProps {
                palette: self.palette,
                texts: self.texts,
                active_tab: self.settings_tab,
                theme: &self.state.theme,
                system_fonts: &self.system_fonts,
                font_family: self.state.font_family.as_deref(),
                font_picker_open: self.font_picker_open,
                font_search: &self.font_search,
                accent_color: &self.state.accent_color,
                color_picker_open: self.color_picker_open,
                color_picker_hsv: self.color_picker_hsv,
                color_picker_hex: &self.color_picker_hex,
                color_picker_dragging_sv: self.color_picker_dragging_sv,
                color_picker_dragging_hue: self.color_picker_dragging_hue,
                close_to_tray: self.state.close_behavior != "exit",
                desktop_lyrics_enabled: self.state.desktop_lyrics_enabled,
                desktop_lyrics_font_size: self.state.desktop_lyrics_font_size,
                default_apps: &self.default_apps_status,
                watched_folders: &self.state.watched_folders,
                lyric_folders: &self.state.lyric_folders,
                total_tracks: self.state.tracks.len(),
                scanning: self.scanning_library,
                clear_confirm_armed: clear_armed,
                eq: &self.state.eq,
                eq_focused_band: self.eq_focused_band,
                eq_dragging_band: self.eq_dragging_band,
                eq_saving_preset: self.eq_saving_preset,
                eq_preset_name: &self.eq_preset_name,
                eq_preset_error: self.eq_preset_error,
                language: &self.state.language,
                plugin_packs: &self.plugin_packs,
                plugins_state: &self.state.plugins,
                expanded_plugin_ids: &self.expanded_plugin_ids,
                uninstall_confirm_plugin_id,
                auto_check_updates: self.state.auto_check_updates,
                update_status: &self.update_status,
                scrollbar_visible: scroll_vis,
            },
            settings_view::SettingsViewCallbacks {
                on_back: Message::SettingsBack,
                on_select_tab: Message::SettingsSelectTab,
                on_set_theme: Message::SettingsSetTheme,
                on_select_font: Message::SettingsSelectFont,
                on_open_font_picker: Message::SettingsOpenFontPicker,
                on_close_font_picker: Message::SettingsCloseFontPicker,
                on_font_search_input: Message::SettingsFontSearchInput,
                on_set_accent: Message::SettingsSetAccent,
                on_pick_custom_accent: Message::SettingsPickCustomAccent,
                on_color_sv_change: Message::SettingsColorSvChanged,
                on_color_hue_change: Message::SettingsColorHueChanged,
                on_color_hex_input: Message::SettingsColorHexInput,
                on_color_picker_confirm: Message::SettingsColorPickerConfirm,
                on_color_picker_cancel: Message::SettingsColorPickerCancel,
                on_set_close_to_tray: Message::SettingsSetCloseToTray,
                on_toggle_desktop_lyrics: Message::SettingsToggleDesktopLyrics,
                on_desktop_lyrics_font_change: Message::SettingsDesktopLyricsFontChanged,
                on_desktop_lyrics_font_release: Message::SettingsDesktopLyricsFontReleased,
                on_set_as_default: Message::SettingsRequestSetDefault,
                on_refresh_default_apps: Message::SettingsRefreshDefaultApps,
                on_add_music_folder: Message::SettingsAddMusicFolder,
                on_remove_music_folder: Message::SettingsRemoveMusicFolder,
                on_rescan_music: Message::SettingsRescanMusic,
                on_add_lyric_folder: Message::SettingsAddLyricFolder,
                on_remove_lyric_folder: Message::SettingsRemoveLyricFolder,
                on_rescan_lyrics: Message::SettingsRescanLyrics,
                on_clear_list_click: Message::SettingsClearListClick,
                on_toggle_eq_bypass: Message::SettingsToggleEqBypass,
                on_apply_eq_preset: Message::SettingsApplyEqPreset,
                on_delete_eq_preset: Message::SettingsDeleteEqPreset,
                on_start_save_eq_preset: Message::SettingsStartSaveEqPreset,
                on_eq_preset_input: Message::SettingsEqPresetInput,
                on_eq_preset_confirm: Message::SettingsEqPresetConfirm,
                on_eq_preset_cancel: Message::SettingsEqPresetCancel,
                on_eq_band_change: Message::SettingsEqBandChanged,
                on_eq_reset_flat: Message::SettingsEqResetFlat,
                on_set_language: Message::SettingsSetLanguage,
                on_toggle_plugin: Message::SettingsTogglePlugin,
                on_toggle_plugin_expanded: Message::SettingsTogglePluginExpanded,
                on_plugin_config_change: Message::SettingsPluginConfigChanged,
                on_pick_plugin_dir: Message::SettingsPickPluginDir,
                on_import_plugin_zip: Message::SettingsImportPluginZip,
                on_uninstall_plugin: Message::SettingsUninstallPlugin,
                on_open_plugins_dir: Message::SettingsOpenPluginsDir,
                on_refresh_plugins: Message::SettingsRefreshPlugins,
                on_toggle_auto_check_updates: Message::SettingsToggleAutoCheckUpdates,
                on_check_updates: Message::SettingsCheckUpdates { silent: false },
                on_start_update_download: Message::SettingsStartUpdateDownload,
                on_open_release_notes: Message::SettingsOpenReleaseNotes,
                on_scroll: Message::SettingsScrolled,
            },
        )
    }

    fn start_library_rescan(&mut self) -> Task<Message> {
        self.scanning_library = true;
        let folders = self.state.watched_folders.clone();
        Task::perform(
            async move { scanner::scan_folders_async(folders).await },
            Message::SettingsMusicScanFinished,
        )
    }

    /// Iced 订阅（按需驱动动画与窗口/键盘事件，空闲低占用）
    pub fn subscription(&self) -> Subscription<Message> {
        let mut subs = vec![
            window::close_requests().map(Message::CloseRequested),
            window::resize_events().map(|(id, size)| Message::WindowResized(id, size)),
            keyboard::on_key_press(|key, modifiers| Some(Message::KeyPressed(key, modifiers))),
            event::listen_with(|ev, _status, id| match ev {
                iced::Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) => {
                    Some(Message::GlobalMousePressed(id))
                }
                iced::Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) => {
                    Some(Message::GlobalMouseReleased)
                }
                iced::Event::Touch(touch::Event::FingerPressed {
                    id: finger,
                    position,
                }) => Some(Message::GlobalTouchPressed(id, finger, position)),
                iced::Event::Touch(
                    touch::Event::FingerLifted {
                        id: finger,
                        position,
                    }
                    | touch::Event::FingerLost {
                        id: finger,
                        position,
                    },
                ) => Some(Message::GlobalTouchEnded(finger, position)),
                iced::Event::Window(window::Event::Unfocused) => Some(Message::WindowUnfocused(id)),
                iced::Event::Window(window::Event::Focused) => Some(Message::WindowFocused(id)),
                _ => None,
            }),
            iced::time::every(Duration::from_millis(160)).map(Message::BackgroundEventsTick),
            iced::time::every(Duration::from_secs(2)).map(Message::SystemPollTick),
            Subscription::run(ime_commit_stream),
        ];
        // 仅在拖拽歌曲排序时订阅全局鼠标移动，避免平时每像素移动触发全树重绘！
        if self.dragging_track_id.is_some() {
            subs.push(event::listen_with(|ev, _status, _id| match ev {
                iced::Event::Mouse(mouse::Event::CursorMoved { position }) => {
                    Some(Message::GlobalCursorMoved(position))
                }
                _ => None,
            }));
        }
        // 仅在触摸拖拽排序或边缘横滑手势期间订阅全局触摸移动
        if self.dragging_track_id.is_some() || self.touch_swipe.is_some() {
            subs.push(event::listen_with(|ev, _status, _id| match ev {
                iced::Event::Touch(touch::Event::FingerMoved {
                    id: finger,
                    position,
                }) => Some(Message::GlobalTouchMoved(finger, position)),
                _ => None,
            }));
        }
        if self.needs_animation_tick() {
            let interval = if self.panel_anim.is_animating()
                || self.search_anim.is_animating()
                || self.handle_fade.is_animating()
                || self.dragging_track_id.is_some()
            {
                Duration::from_millis(16)
            } else if self.lyric_anim_started.is_some()
                || self.next_confirm_anim.is_some()
                || self.compact_float_leave_at.is_some()
                || self.hovered_needs_marquee()
                || (self.state.is_playing && self.state.main_is_lyrics)
            {
                Duration::from_millis(50)
            } else {
                Duration::from_millis(120)
            };
            subs.push(iced::time::every(interval).map(Message::AnimationTick));
        }
        Subscription::batch(subs)
    }

    /// Iced 主题函数
    pub fn theme(&self, _window_id: window::Id) -> Theme {
        self.palette.to_iced_theme()
    }
}

/// 拖拽排序边缘自动滚动每帧位移（16ms 步长）：
/// 指针进入列表顶部/底部 56px 热区或拖出列表上下方时按深入程度线性加速滚动
fn drag_autoscroll_delta(pointer_y: f32, list_top: f32, list_bottom: f32) -> f32 {
    const EDGE_ZONE: f32 = 56.0;
    if pointer_y < list_top + EDGE_ZONE {
        let intensity = ((list_top + EDGE_ZONE - pointer_y) / EDGE_ZONE).clamp(0.0, 2.0);
        -(4.0 + intensity * 12.0)
    } else if pointer_y > list_bottom - EDGE_ZONE {
        let intensity = ((pointer_y - (list_bottom - EDGE_ZONE)) / EDGE_ZONE).clamp(0.0, 2.0);
        4.0 + intensity * 12.0
    } else {
        0.0
    }
}

fn ime_commit_stream() -> impl iced::futures::Stream<Item = Message> {
    iced::stream::channel(32, |mut output| async move {
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<String>();
        win::register_ime_sender(tx);
        while let Some(text) = rx.recv().await {
            let _ = iced::futures::SinkExt::send(&mut output, Message::ImeCommit(text)).await;
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn drag_autoscroll_triggers_near_and_beyond_edges() {
        // 中间区域不触发自动滚动
        assert_eq!(drag_autoscroll_delta(300.0, 36.0, 524.0), 0.0);
        // 顶部热区与标题栏上方：向上滚动（负值），越靠上越快
        let top_inner = drag_autoscroll_delta(60.0, 36.0, 524.0);
        let top_above = drag_autoscroll_delta(10.0, 36.0, 524.0);
        assert!(top_inner < 0.0);
        assert!(top_above < top_inner);
        // 底部热区与控制栏下方：向下滚动（正值），越靠下越快
        let bot_inner = drag_autoscroll_delta(500.0, 36.0, 524.0);
        let bot_below = drag_autoscroll_delta(560.0, 36.0, 524.0);
        assert!(bot_inner > 0.0);
        assert!(bot_below > bot_inner);
    }

    #[test]
    fn five_state_panel_targets_always_sum_to_window_width() {
        let w = 900.0;
        // 状态 1：纯列表
        assert_eq!(
            compute_panel_targets(false, SideContent::None, w),
            [0.0, 900.0, 0.0]
        );
        // 状态 2：歌单侧栏 + 列表
        assert_eq!(
            compute_panel_targets(false, SideContent::Playlists, w),
            [250.0, 650.0, 0.0]
        );
        // 状态 3：占满歌词
        assert_eq!(
            compute_panel_targets(true, SideContent::None, w),
            [0.0, 0.0, 900.0]
        );
        // 状态 4：紧凑歌曲侧栏 + 歌词
        assert_eq!(
            compute_panel_targets(true, SideContent::Songs, w),
            [0.0, 250.0, 650.0]
        );
        // 状态 5：歌单侧栏 + 歌词
        assert_eq!(
            compute_panel_targets(true, SideContent::Playlists, w),
            [250.0, 0.0, 650.0]
        );
    }

    #[test]
    fn search_width_clamps_correctly() {
        assert_eq!(search_target_widths(600.0), (120.0, 228.0));
        assert_eq!(search_target_widths(900.0), (170.0, 340.0));
        assert_eq!(search_target_widths(1400.0), (170.0, 340.0));
    }
}
