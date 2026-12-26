//! Iced 0.13.1 多窗口守护进程应用框架、5 态平滑面板轨道与主窗口视图

mod anim;
mod appearance;
pub mod icons;
mod plugin_runtime;
pub mod theme;
mod view_main;
pub mod views;
pub mod widgets;

pub use anim::{compute_panel_targets, HandleFadeAnim, HandleSlot, PanelKind};
use anim::{drag_autoscroll_delta, PanelWidthAnim, SearchWidthAnim};
use plugin_runtime::online_search_query_changed;
pub use plugin_runtime::{
    OnlineSearchPhase, OnlineSearchRuntime, PendingReplaceResume, PluginModalRuntime,
    SearchActionContext, SearchActionKind,
};

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::time::{Duration, Instant};

use iced::keyboard::{key::Named, Key, Modifiers};
use iced::touch;
use iced::widget::{image as iced_image, scrollable, text_input};
use iced::{window, Size, Task};

use crate::audio::AudioEngine;
use crate::i18n::{resolve_language, texts, Texts};
use crate::models::{
    AppearanceBase, AppearanceExportFile, AppearanceProfile, BackgroundMode, ColorSlot,
};
use crate::services::default_apps::{self, DefaultAppStatus};
use crate::services::file_ops::{self, RenameError};
use crate::services::fonts::{self, SystemFontItem};
use crate::services::plugins::{self, PluginHook, PluginPack, PluginStreamEvent};
use crate::services::scanner;
use crate::services::single_instance;
use crate::services::updater::{self, DownloadEvent, UpdateCheckOutcome};
use crate::state::{PlayerState, SideContent};
use crate::storage;
use crate::ui::theme::UiPalette;
use crate::ui::views::appearance_studio::{
    studio_hex_input_id, studio_profile_name_input_id, AppearanceNamingMode,
};
use crate::ui::views::playlist_sidebar::{create_playlist_input_id, rename_playlist_input_id};
use crate::ui::views::plugin_modal::{plugin_modal_input_id, MountedSlotItem};
use crate::ui::views::settings_view::{
    self, eq_preset_input_id, font_search_input_id, PresetPluginUiStatus, SettingsTab,
};
use crate::ui::views::song_list::{
    menu_create_playlist_input_id, rename_track_input_id, song_list_scroll_id,
};
use crate::ui::views::title_bar::{search_input_id, search_target_widths};
use crate::utils::equalizer::{is_preset_name_taken, MAX_CUSTOM_PRESETS};
use crate::utils::lyrics::{
    find_active_line_index, lyric_base_name, lyric_fill_progress, parse_lrc, to_lrc_path,
};
use crate::utils::playlist::{is_playlist_name_taken, normalize_playlist_name};
use crate::utils::search::TitleMatcher;
use crate::utils::shortcuts::{ShortcutAction, ShortcutCombo, ShortcutScope, ShortcutSettings};
use crate::win;
use crate::win::desktop_lyrics::{DesktopLyricsEvent, DesktopLyricsHandle, DesktopLyricsSnapshot};
use crate::win::hotkeys::{HotkeyEvent, HotkeyManagerHandle, SmtcSnapshot};
#[cfg(target_os = "windows")]
use crate::win::taskbar::TaskbarToolbar;
use crate::win::taskbar::{init_taskbar_channel, TaskbarAction};
use crate::win::tray::{self, SystemTray, TrayAppEvent};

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
    LocateBtnHovered(bool),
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
    /// 侧栏开始拖拽调整歌单顺序
    SidebarDragStart(String),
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
    /// 为指定歌单打开磁盘多选音频文件对话框（所选文件隔离于「全部歌曲」）
    PlaylistPickFiles(String),
    /// 歌单所选独立音频文件扫描完成回调
    PlaylistFilesScanned(String, Vec<crate::models::Track>),
    /// 侧栏歌单列表滚动（唤醒 2000ms 自动隐藏滚动条）
    SidebarScrolled(f32),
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
    /// 托盘迷你小窗 HWND 就绪（用于鼠标悬浮区精确判定）
    MiniWindowHwndReady(Option<isize>),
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
    /// 打开/关闭「待播放队列」浮层
    ToggleNextUpQueue,
    /// 关闭「待播放队列」浮层
    CloseNextUpQueue,
    /// 立即播放待播放队列中指定索引项
    NextUpPlayAt(usize),
    /// 从待播放队列移除指定索引项
    NextUpRemoveAt(usize),
    /// 清空全部待播放队列
    NextUpClear,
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
    /// 设置页：选择系统已安装字体（None 恢复默认微软雅黑）
    SettingsSelectFont(Option<String>),
    /// 设置页：调节软件界面字体大小百分比（实时预览）
    SettingsUiFontScaleChanged(u32),
    /// 设置页：松手落盘软件界面字体大小
    SettingsUiFontScaleReleased,
    /// 设置页：重置软件界面字体大小为默认 100%
    SettingsUiFontScaleReset,
    /// 设置页：打开系统字体选择弹窗
    SettingsOpenFontPicker,
    /// 设置页：关闭系统字体选择弹窗
    SettingsCloseFontPicker,
    /// 设置页：系统字体搜索输入
    SettingsFontSearchInput(String),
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
    /// 设置页：扫描曲库完成（携带按路径关联的已有曲目存在性结果，防止并发修改索引错位误删）
    SettingsMusicScanFinished(crate::models::ScanResult, Vec<(String, bool)>),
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
    /// 设置页：开关全局快捷键
    SettingsToggleGlobalHotkeys,
    /// 设置页：开关键盘媒体键与系统媒体浮层（SMTC）
    SettingsToggleMediaKeys,
    /// 设置页：开始录制指定动作与作用域的快捷键
    SettingsStartRecordShortcut(ShortcutAction, ShortcutScope),
    /// 设置页：清除指定动作与作用域的快捷键绑定
    SettingsClearShortcut(ShortcutAction, ShortcutScope),
    /// 设置页：恢复全部默认快捷键
    SettingsResetShortcuts,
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
    /// 打开独立「自定义外观」调色浮窗
    OpenAppearanceStudio,
    /// 调色浮窗打开完成
    AppearanceWindowOpened(window::Id),
    /// 调色浮窗 HWND 就绪
    AppearanceWindowHwndReady(Option<isize>),
    /// 拖动调色浮窗标题栏
    AppearanceDragWindow,
    /// 关闭调色浮窗（恢复跟随系统等主设置）
    CloseAppearanceStudio,
    /// 切换当前深/浅轨激活的外观方案（None 为内置默认）
    AppearanceSelectProfile(Option<String>),
    /// 浮窗内切换预览深/浅轨（不改写主设置 state.theme）
    AppearanceSwitchPreviewBase(AppearanceBase),
    /// 浮窗方案管理：新建 / 另存为 / 重命名 / 命名输入 / 确认 / 取消 / 删除 / 重置
    AppearanceSaveProfile,
    AppearanceStartSaveAs,
    AppearanceStartRename,
    AppearanceNameInput(String),
    AppearanceNameConfirm,
    AppearanceNameCancel,
    AppearanceDeleteProfile,
    AppearanceResetCurrentProfile,
    /// 浮窗背景管理
    AppearanceSetBgMode(BackgroundMode),
    AppearancePickBgImage,
    AppearanceBgImagePicked(Option<String>),
    AppearanceRefreshWallpaper,
    AppearanceBgBlurChanged(f32),
    AppearanceBgBlurReleased,
    AppearanceBgScrimChanged(f32),
    AppearanceBgScrimReleased,
    AppearancePanelOpacityChanged(f32),
    AppearancePanelOpacityReleased,
    /// 外观背景图片预处理完成（代际号 + 缓存键 + 源路径，过期结果直接丢弃）
    AppearanceBgReady(u64, String, PathBuf, Option<iced_image::Handle>),
    /// 浮窗调色控制
    AppearanceSelectColorSlot(ColorSlot),
    AppearanceResetColorSlot(ColorSlot),
    AppearanceMatchControlsToPrimary,
    AppearanceToggleAdvanced,
    AppearanceColorSvChanged(f32, f32, bool),
    AppearanceColorHueChanged(f32, bool),
    AppearanceColorHexInput(String),
    AppearanceColorHexSubmit,
    AppearanceColorPresetAccent(String),
    /// 外置调色板浮窗生命周期与窗口移动跟随
    AppearancePickerWindowOpened(window::Id),
    AppearancePickerWindowHwndReady(Option<isize>),
    AppearanceCloseColorPicker,
    WindowMoved(window::Id),
    /// 外观方案单文件 JSON 导出 / 导入
    AppearanceExportJson,
    AppearanceExportDone(Option<Result<(), String>>),
    AppearanceImportJson,
    AppearanceImportLoaded(Option<Result<String, String>>),
    /// 浮窗内容滚动
    AppearanceScrolled,
    /// 设置页：下载并安装（或更新）指定官方预制插件
    SettingsInstallPresetPlugin(String),
    /// 设置页：检查指定官方预制插件的新版本
    SettingsCheckPresetPluginUpdate(String),
    /// 预制插件版本检查完成回调（auto_install 为 true 时发现版本后立即启动下载安装）
    SettingsPresetPluginCheckDone {
        plugin_id: String,
        auto_install: bool,
        result: Result<UpdateCheckOutcome, String>,
    },
    /// 预制插件压缩包下载完成并解压安装后的回调
    SettingsPresetPluginArchiveInstalled {
        plugin_id: String,
        result: Result<plugins::PluginInstallResult, String>,
    },
    /// 设置页：展开/折叠指定插件卡片详情
    SettingsTogglePluginExpanded(String),
    /// 设置页：重新扫描插件目录
    SettingsRefreshPlugins,
    /// 设置页：切换启动时自动检查更新开关
    SettingsToggleAutoCheckUpdates,
    /// 检查更新（silent=true 时静默检查，仅发现新版本时提示）
    SettingsCheckUpdates {
        silent: bool,
    },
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
    /// 触发在线搜索（搜索框回车 / 搜索框内在线按钮 / 空结果按钮 / 面板重试）
    OnlineSearchSubmit,
    /// 点击/双击联网歌曲行（item_id；双击宿主内部判定为缓存入库）
    OnlineRowClicked(String),
    /// 点击联网歌曲行右侧图标（item_id；直接正式下载）
    OnlineRowIconClicked(String),
    /// 联网歌曲行悬停进入
    OnlineRowEntered(String),
    /// 联网歌曲行悬停离开
    OnlineRowExited(String),
    /// 点击已缓存曲目行上的下载按钮（track_id；正式保存到本地库）
    PendingDownloadClicked(String),
    /// 关闭在线搜索结果面板（关闭按钮 / 点击面板外 / Esc）
    CloseOnlineSearch,
    /// 设置页：内容滚动（唤醒自动隐藏滚动条）
    SettingsScrolled,
    /// 全局键盘按键事件
    KeyPressed(Key, Modifiers),
    /// Windows 输入法上屏文本（补偿 iced 0.13 未处理 winit WindowEvent::Ime::Commit）
    ImeCommit(String),
    /// 动画帧心跳（仅在播放中或面板/搜索框动画期运行）
    AnimationTick(Instant),
    /// 启动阶段异步磁盘存在性校验完成（按路径关联，防止并发增删导致索引错位）
    StartupMissingFilesChecked(Vec<(String, bool)>),
    /// 异步枚举系统字体列表完成
    SystemFontsLoaded(Vec<SystemFontItem>),
    /// 异步构建歌词索引完成
    LyricIndexBuilt(HashMap<String, String>),
    /// 外部双击 `.fmplugin` 文件经用户确认后执行安装
    ExternalPluginsConfirmed(Vec<PathBuf>),
    /// 占位消息
    Noop,
}

/// 打开「自定义外观」时保存的主窗口与界面布局快照（关闭后精准复原）
#[derive(Debug, Clone)]
pub struct AppearanceStudioSessionSnapshot {
    pub persisted_window_size: crate::models::WindowState,
    pub native_placement: Option<win::WindowPlacementBackup>,
    pub show_settings: bool,
    pub settings_tab: SettingsTab,
    pub side_content: SideContent,
    pub main_is_lyrics: bool,
    pub sidebar_collapsed: bool,
    pub full_lyrics_snapshot: Option<crate::state::LayoutSnapshot>,
}

/// 通用低耦合插件状态与主应用状态载体
pub struct App {
    pub state: PlayerState,
    pub audio: AudioEngine,
    /// 应用内试听专用音频引擎（与主播放器完全隔离，不写入任何持久化状态）
    pub preview_audio: AudioEngine,
    /// 当前试听归属的插件 ID（用于关闭弹窗、禁用/卸载/重载插件时精准清理）
    pub preview_plugin_id: Option<String>,
    pub palette: UiPalette,
    pub texts: &'static Texts,
    pub main_window: Option<window::Id>,
    pub main_hwnd: Option<isize>,
    pub mini_window: Option<window::Id>,
    pub mini_hwnd: Option<isize>,
    pub mini_unfocus_deadline: Option<Instant>,
    pub mini_hover_leave_deadline: Option<Instant>,
    pub tray_icon_rect: Option<(i32, i32, i32, i32)>,
    pub tray: Option<SystemTray>,
    pub tray_rx: Option<tokio::sync::mpsc::UnboundedReceiver<TrayAppEvent>>,
    pub taskbar_rx: tokio::sync::mpsc::UnboundedReceiver<TaskbarAction>,
    #[cfg(target_os = "windows")]
    pub taskbar: Option<TaskbarToolbar>,
    pub taskbar_is_dark: bool,
    pub desktop_lyrics: DesktopLyricsHandle,
    pub desktop_lyrics_rx: tokio::sync::mpsc::UnboundedReceiver<DesktopLyricsEvent>,
    pub last_desktop_lyrics_snapshot: Option<DesktopLyricsSnapshot>,
    pub hotkeys: HotkeyManagerHandle,
    pub hotkeys_rx: tokio::sync::mpsc::UnboundedReceiver<HotkeyEvent>,
    pub failed_global_hotkeys: HashSet<ShortcutAction>,
    pub smtc_available: bool,
    pub last_smtc_snapshot: Option<SmtcSnapshot>,
    pub recording_shortcut: Option<(ShortcutAction, ShortcutScope)>,
    /// 全局热键触发后短暂抑制尾随的应用内单键误触发：(限定主键名，None 表示抑制全部，截止时间)
    pub suppress_local_key_until: Option<(Option<String>, Instant)>,
    pub window_size: Size,
    pub is_maximized: bool,
    pub pending_restore_maximize: bool,
    pub window_state_save_deadline: Option<Instant>,
    pub close_btn_hovered: bool,
    pub last_titlebar_press: Option<Instant>,
    pub show_settings: bool,
    pub settings_tab: SettingsTab,
    /// 已枚举的系统已安装字体列表
    pub system_fonts: Vec<SystemFontItem>,
    pub system_fonts_loaded: bool,
    pub system_fonts_loading: bool,
    pub cached_filtered_fonts: Vec<usize>,
    pub cached_default_font_matches: bool,
    /// 字体选择弹窗是否打开
    pub font_picker_open: bool,
    /// 设置页字体搜索关键词
    pub font_search: String,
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
    pub locate_btn_hovered: bool,
    pub hovered_panel: Option<PanelKind>,
    pub hovered_handle: Option<HandleSlot>,
    pub handle_fade: HandleFadeAnim,
    pub hovered_playlist_id: Option<String>,
    pub dragging_playlist_id: Option<String>,
    pub drop_playlist_slot: Option<usize>,
    pub sidebar_scroll_y: f32,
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
    /// 智能跟随播放滚动开关（启动默认关闭，点击「定位」开启，主动滚动列表关闭；搜索或切视图期间仅暂停，返回后恢复）
    pub song_follow_playback: bool,
    /// 当前跟随时最近一次已自动滚动定位的曲目 ID
    pub song_follow_last_scrolled_id: Option<String>,
    /// 最近一次程序化 scroll_to 的目标偏移与回声忽略截止时间（防止误判为用户主动滚动）
    pub pending_programmatic_scroll: Option<(f32, Instant)>,
    /// 缓存当前视图过滤结果与收藏 ID 集合，避免高频滚轮/悬停/动画帧重复克隆整库与重跑拼音搜索
    pub cached_filtered_tracks: Vec<crate::models::Track>,
    pub cached_track_index: HashMap<String, usize>,
    pub cached_fav_set: HashSet<String>,
    pub cached_iced_theme: iced::Theme,
    /// 当前可发起正式下载的 pending 缓存曲目 ID 集合（插件未启用/未安装时自动隐藏按钮）
    pub cached_pending_ids: HashSet<String>,
    pub hovered_track: Option<(String, usize)>,
    /// 联网结果行当前悬停的条目 ID
    pub hovered_online_item: Option<String>,
    /// 联网结果行单击（双击判定）记录
    pub last_online_click: Option<(String, Instant)>,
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
    pub next_up_queue_open: bool,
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
    // 内置「自定义外观」浮窗与背景纹理状态
    pub appearance_window: Option<window::Id>,
    pub appearance_hwnd: Option<isize>,
    pub appearance_picker_window: Option<window::Id>,
    pub appearance_picker_hwnd: Option<isize>,
    pub appearance_picker_rel_y: Option<i32>,
    pub appearance_session_snapshot: Option<AppearanceStudioSessionSnapshot>,
    pub appearance_pending_studio_rect: Option<(i32, i32, i32, i32)>,
    pub focused_window: Option<window::Id>,
    pub appearance_preview_base: Option<AppearanceBase>,
    pub appearance_draft: Option<AppearanceProfile>,
    pub appearance_selected_slot: Option<ColorSlot>,
    pub appearance_picker_hsv: (f32, f32, f32),
    pub appearance_picker_hex: String,
    pub appearance_picker_dragging_sv: bool,
    pub appearance_picker_dragging_hue: bool,
    pub appearance_advanced_open: bool,
    pub appearance_naming_mode: Option<AppearanceNamingMode>,
    pub appearance_name_input: String,
    pub appearance_name_error: Option<&'static str>,
    pub appearance_bg_debounce: Option<Instant>,
    pub appearance_scroll_last: Option<Instant>,
    pub active_bg_handle: Option<appearance::LoadedBackground>,
    /// 背景图预处理代际号（防并发切换乱序覆写）
    pub bg_load_gen: u64,
    /// 上次同步的桌面壁纸文件签名
    pub cached_wallpaper_sig: Option<(PathBuf, u64, u128)>,
    pub cached_titlebar_slots: Vec<MountedSlotItem>,
    pub cached_sidebar_slots: Vec<MountedSlotItem>,
    pub cached_track_slots: Vec<MountedSlotItem>,
    pub cached_lyrics_empty_slots: Vec<MountedSlotItem>,
    pub cached_lyrics_ctx_slots: Vec<MountedSlotItem>,
    pub plugin_modal: Option<PluginModalRuntime>,
    /// 主界面在线搜索结果面板（纯内存状态，不写入 state.json）
    pub online_search: Option<OnlineSearchRuntime>,
    /// 正在进行中的 search_action 上下文（用于关联插件返回的 import_file 与完成反馈）
    pub search_action_in_flight: Option<SearchActionContext>,
    /// 正在正式下载的 pending 曲目 ID（用于禁用重复触发与加载反馈）
    pub pending_download_busy: Option<String>,
    /// 正式下载迁移前释放音频占用时记录的原播放态
    pub pending_replace_resume: Option<PendingReplaceResume>,
    pub screen_toast: win::toast::ScreenToastHandle,
    pub track_slot_menu: Option<(String, f32, f32)>,
    pub lyrics_ctx_menu: Option<(f32, f32)>,
    pub plugin_request_seq: u64,
    pub active_plugin_request_id: Option<u64>,
    pub active_plugin_id: Option<String>,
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
    /// 官方预制插件检查更新 / 下载安装状态（key 为 plugin_id）
    pub preset_plugin_statuses: HashMap<String, PresetPluginUiStatus>,
    /// 官方预制插件流式下载事件接收端（key 为 plugin_id）
    pub preset_download_rxs: HashMap<String, std::sync::mpsc::Receiver<DownloadEvent>>,
}

fn is_valid_window_size(size: Size) -> bool {
    size.width >= crate::models::MIN_WINDOW_WIDTH as f32
        && size.height >= crate::models::MIN_WINDOW_HEIGHT as f32
}

impl App {
    /// 创建应用实例并打开无边框居中主窗口（记忆上次尺寸或默认 900×600）
    pub fn new() -> (Self, Task<Message>) {
        Self::new_with_state(storage::load_state())
    }

    /// 使用已加载的持久化状态创建应用实例（避免重复读取 state.json 与阻塞启动首帧）
    pub fn new_with_state(persisted: crate::models::PersistedState) -> (Self, Task<Message>) {
        let init_window = persisted.window.sanitized();
        let init_w = init_window.width as f32;
        let init_h = init_window.height as f32;
        let init_size = Size::new(init_w, init_h);

        let state = PlayerState::from_persisted(persisted);
        appearance::gc_unused_backgrounds(&state.appearance.profiles);
        let audio = AudioEngine::new(state.eq.enabled, &state.eq.gains);
        let preview_audio = AudioEngine::new(state.eq.enabled, &state.eq.gains);

        let system_dark = win::system_uses_dark_theme();
        let taskbar_is_dark = win::system_taskbar_is_dark();
        crate::ui::theme::set_active_font(state.font_family.as_deref());
        crate::ui::theme::set_active_font_scale(state.ui_font_scale);
        let plugin_packs = plugins::scan_plugins();
        let init_dark = match state.theme.as_str() {
            "dark" => true,
            "light" => false,
            _ => system_dark,
        };
        let palette = UiPalette::resolve_with_profile(
            &state.theme,
            system_dark,
            "default",
            state.appearance.active_profile(init_dark),
            None,
        );
        let cached_iced_theme = palette.to_iced_theme();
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
        let init_smtc = SmtcSnapshot {
            enabled: state.shortcuts.media_keys_enabled,
            is_playing: false,
            has_track: state.current_track().is_some(),
            title: state
                .current_track()
                .map(|t| t.title.clone())
                .unwrap_or_default(),
        };
        let (hotkeys, hotkeys_rx) = HotkeyManagerHandle::spawn(&state.shortcuts, init_smtc.clone());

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

        let (plugin_stream_tx, plugin_stream_rx) = tokio::sync::mpsc::unbounded_channel();

        let mut app = Self {
            state,
            audio,
            preview_audio,
            preview_plugin_id: None,
            palette,
            texts: app_texts,
            main_window: Some(main_id),
            main_hwnd: None,
            mini_window: None,
            mini_hwnd: None,
            mini_unfocus_deadline: None,
            mini_hover_leave_deadline: None,
            tray_icon_rect: None,
            tray,
            tray_rx,
            taskbar_rx,
            #[cfg(target_os = "windows")]
            taskbar: None,
            taskbar_is_dark,
            desktop_lyrics,
            desktop_lyrics_rx,
            last_desktop_lyrics_snapshot: None,
            hotkeys,
            hotkeys_rx,
            failed_global_hotkeys: HashSet::new(),
            smtc_available: false,
            last_smtc_snapshot: Some(init_smtc),
            recording_shortcut: None,
            suppress_local_key_until: None,
            window_size: init_size,
            is_maximized: init_window.maximized,
            pending_restore_maximize: init_window.maximized,
            window_state_save_deadline: None,
            close_btn_hovered: false,
            last_titlebar_press: None,
            show_settings: false,
            settings_tab: SettingsTab::General,
            system_fonts: Vec::new(),
            system_fonts_loaded: false,
            system_fonts_loading: false,
            cached_filtered_fonts: Vec::new(),
            cached_default_font_matches: true,
            font_picker_open: false,
            font_search: String::new(),
            default_apps_status: Vec::new(),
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
            locate_btn_hovered: false,
            hovered_panel: None,
            hovered_handle: None,
            handle_fade: HandleFadeAnim::new(),
            hovered_playlist_id: None,
            dragging_playlist_id: None,
            drop_playlist_slot: None,
            sidebar_scroll_y: 0.0,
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
            song_follow_playback: false,
            song_follow_last_scrolled_id: None,
            pending_programmatic_scroll: None,
            cached_filtered_tracks: Vec::new(),
            cached_track_index: HashMap::new(),
            cached_fav_set: HashSet::new(),
            cached_iced_theme,
            cached_pending_ids: HashSet::new(),
            hovered_track: None,
            hovered_online_item: None,
            last_online_click: None,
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
            next_up_queue_open: false,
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
            appearance_window: None,
            appearance_hwnd: None,
            appearance_picker_window: None,
            appearance_picker_hwnd: None,
            appearance_picker_rel_y: None,
            appearance_session_snapshot: None,
            appearance_pending_studio_rect: None,
            focused_window: None,
            appearance_preview_base: None,
            appearance_draft: None,
            appearance_selected_slot: None,
            appearance_picker_hsv: (258.0, 0.62, 0.96),
            appearance_picker_hex: "#8b5cf6".to_string(),
            appearance_picker_dragging_sv: false,
            appearance_picker_dragging_hue: false,
            appearance_advanced_open: false,
            appearance_naming_mode: None,
            appearance_name_input: String::new(),
            appearance_name_error: None,
            appearance_bg_debounce: None,
            appearance_scroll_last: None,
            active_bg_handle: None,
            bg_load_gen: 0,
            cached_wallpaper_sig: None,
            cached_titlebar_slots: Vec::new(),
            cached_sidebar_slots: Vec::new(),
            cached_track_slots: Vec::new(),
            cached_lyrics_empty_slots: Vec::new(),
            cached_lyrics_ctx_slots: Vec::new(),
            plugin_modal: None,
            online_search: None,
            search_action_in_flight: None,
            pending_download_busy: None,
            pending_replace_resume: None,
            screen_toast: win::toast::ScreenToastHandle::new(),
            track_slot_menu: None,
            lyrics_ctx_menu: None,
            plugin_request_seq: 0,
            active_plugin_request_id: None,
            active_plugin_id: None,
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
            preset_plugin_statuses: HashMap::new(),
            preset_download_rxs: HashMap::new(),
        };

        let (initial_external_files, ipc_rx) = single_instance::take_startup_context();
        app.ipc_rx = ipc_rx;

        // 启动时恢复当前曲歌词并同步初始桌面歌词快照（避免暂停态启动时桌面歌词长期停在 "FlashMusic"）
        if let Some(path) = app.state.current_path.clone() {
            app.load_lyrics_for_path(&path);
        }
        app.push_desktop_lyrics_snapshot();

        app.refresh_mounted_slots();
        app.rebuild_list_cache();
        let mut init_tasks = vec![open_task.map(Message::MainWindowOpened)];
        // 启动即异步同步当前外观方案背景（本地图片 / 桌面壁纸模糊）
        init_tasks.push(app.sync_appearance_background());
        // 异步检查曲库磁盘存在性，避免启动首帧同步遍历数千个路径阻塞 UI
        if !app.state.tracks.is_empty() {
            let paths: Vec<String> = app.state.tracks.iter().map(|t| t.path.clone()).collect();
            init_tasks.push(Task::perform(
                async move {
                    tokio::task::spawn_blocking(move || {
                        let exists = scanner::check_paths_exist(&paths);
                        paths.into_iter().zip(exists).collect::<Vec<_>>()
                    })
                    .await
                    .unwrap_or_default()
                },
                Message::StartupMissingFilesChecked,
            ));
        }
        // 异步构建歌词文件夹索引（lyric_folders 优先于 watched_folders）
        if !app.state.lyric_folders.is_empty() || !app.state.watched_folders.is_empty() {
            init_tasks.push(app.trigger_lyric_index_rebuild());
        }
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

    /// 处理通过命令行或单实例 IPC 传入的外部文件路径（支持 `.fmplugin` 确认安装与音频播放）
    fn handle_external_paths(&mut self, paths: Vec<String>) -> Task<Message> {
        let mut plugin_paths = Vec::new();
        let mut audio_paths = Vec::new();
        for p in paths {
            // 拒绝 UNC 网络路径（\\server\share、\\?\UNC\...、//...），但允许本地 verbatim \\?\C:\... 路径
            let is_unc = (p.starts_with(r"\\") && !p.starts_with(r"\\?\"))
                || p.to_ascii_lowercase().starts_with(r"\\?\unc\")
                || p.starts_with("//");
            if is_unc {
                continue;
            }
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

        // 外部打开音频文件：不加入「全部歌曲」主曲库，仅临时起播（多文件则顺序加入待播队列）
        if !audio_paths.is_empty() {
            let mut iter = audio_paths.into_iter();
            if let Some(first_pb) = iter.next() {
                let path_str = first_pb.to_string_lossy().to_string();
                let first_index = if let Some(existing_idx) = self
                    .state
                    .tracks
                    .iter()
                    .position(|t| t.path.eq_ignore_ascii_case(&path_str))
                {
                    existing_idx
                } else {
                    self.state
                        .tracks
                        .push(scanner::standalone_track_from_path(&first_pb));
                    self.state.tracks.len() - 1
                };
                self.state.playing_from_playlist_id = None;
                self.state.next_up_queue.clear();
                self.next_up_queue_open = false;
                self.play_track_at(first_index, true, false);

                // 先起播第一首（避免 prepare_play_at 内部孤儿清理误删尚未入队的后续外部文件），
                // 再将其余外部文件按逆序压入 LIFO 队首保证按打开顺序连播
                let rest: Vec<PathBuf> = iter.collect();
                let mut rest_ids: Vec<String> = Vec::with_capacity(rest.len());
                for pb in rest {
                    let p_str = pb.to_string_lossy().to_string();
                    let id = if let Some(existing) = self
                        .state
                        .tracks
                        .iter()
                        .find(|t| t.path.eq_ignore_ascii_case(&p_str))
                    {
                        existing.id.clone()
                    } else {
                        let track = scanner::standalone_track_from_path(&pb);
                        let id = track.id.clone();
                        self.state.tracks.push(track);
                        id
                    };
                    rest_ids.push(id);
                }
                for id in rest_ids.into_iter().rev() {
                    self.state.next_up_queue.insert(
                        0,
                        crate::state::NextUpItem {
                            track_id: id,
                            view_id: None,
                        },
                    );
                }
                self.rebuild_list_cache();
            }
        }

        // 双击外部 `.fmplugin` 插件包：先弹窗确认，用户点击确定后再后台校验解压安装
        if !plugin_paths.is_empty() {
            let names: Vec<String> = plugin_paths
                .iter()
                .map(|p| {
                    p.file_name()
                        .map(|n| n.to_string_lossy().to_string())
                        .unwrap_or_else(|| p.to_string_lossy().to_string())
                })
                .collect();
            let desc = format!(
                "是否确认安装以下外部插件包？插件将在本地运行，请仅安装来源可信的包：\n\n{}",
                names.join("\n")
            );
            return Task::perform(
                async move {
                    let res = rfd::AsyncMessageDialog::new()
                        .set_title("安装插件确认")
                        .set_description(&desc)
                        .set_buttons(rfd::MessageButtons::OkCancel)
                        .show()
                        .await;
                    if res == rfd::MessageDialogResult::Ok {
                        plugin_paths
                    } else {
                        Vec::new()
                    }
                },
                Message::ExternalPluginsConfirmed,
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
            || (self.next_up_queue_open && !self.state.next_up_queue.is_empty())
    }

    /// 同步托盘菜单文案/勾选态、任务栏缩略图三键与桌面歌词快照
    pub fn sync_tray_and_taskbar(&mut self, rebuild_icons: bool) {
        let effective_accent = self.effective_accent_hex();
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
                &effective_accent,
                self.taskbar_is_dark,
                rebuild_icons,
                self.texts.previous,
                self.texts.play,
                self.texts.pause,
                self.texts.next,
            );
        }
        self.push_desktop_lyrics_snapshot();
        self.sync_smtc();
    }

    /// 同步当前播放状态与曲目标题到 Windows SMTC 媒体浮层（去重，无变化时零跨线程开销）
    pub fn sync_smtc(&mut self) {
        let title = self
            .state
            .current_track()
            .map(|t| t.title.clone())
            .unwrap_or_default();
        let snap = SmtcSnapshot {
            enabled: self.state.shortcuts.media_keys_enabled,
            is_playing: self.state.is_playing,
            has_track: self.state.current_track().is_some(),
            title,
        };
        if self.last_smtc_snapshot.as_ref() == Some(&snap) {
            return;
        }
        self.hotkeys.update_smtc(snap.clone());
        self.last_smtc_snapshot = Some(snap);
    }

    /// 退出快捷键录制态并恢复全局热键监听
    fn cancel_shortcut_recording(&mut self) {
        if self.recording_shortcut.take().is_some() {
            self.hotkeys.set_suspended(false);
        }
    }

    /// 统一执行应用内或全局快捷键动作
    fn execute_shortcut_action(&mut self, action: ShortcutAction) -> Task<Message> {
        match action {
            ShortcutAction::PlayPause => self.update(Message::TogglePlay),
            ShortcutAction::PrevTrack => self.update(Message::PlayPrev),
            ShortcutAction::NextTrack => self.update(Message::PlayNextTrack),
            ShortcutAction::VolumeUp => {
                let v = (self.state.volume + 0.05).clamp(0.0, 1.0);
                self.update(Message::VolumeChanged(v, false))
            }
            ShortcutAction::VolumeDown => {
                let v = (self.state.volume - 0.05).clamp(0.0, 1.0);
                self.update(Message::VolumeChanged(v, false))
            }
            ShortcutAction::ToggleMute => self.update(Message::ToggleMute),
            ShortcutAction::SeekForward => {
                if self.state.current_track().is_some() && self.state.duration > 0.0 {
                    let target = (self.state.position + 5.0).clamp(0.0, self.state.duration);
                    let task = self.update(Message::LyricsSeekTo(target));
                    self.push_desktop_lyrics_snapshot();
                    task
                } else {
                    Task::none()
                }
            }
            ShortcutAction::SeekBackward => {
                if self.state.current_track().is_some() && self.state.duration > 0.0 {
                    let target = (self.state.position - 5.0).clamp(0.0, self.state.duration);
                    let task = self.update(Message::LyricsSeekTo(target));
                    self.push_desktop_lyrics_snapshot();
                    task
                } else {
                    Task::none()
                }
            }
            ShortcutAction::ToggleFavorite => {
                if let Some(tid) = self.state.current_track().map(|t| t.id.clone()) {
                    self.update(Message::SongToggleFavorite(tid))
                } else {
                    Task::none()
                }
            }
            ShortcutAction::ToggleDesktopLyrics => {
                self.update(Message::SettingsToggleDesktopLyrics)
            }
            ShortcutAction::CyclePlayMode => self.update(Message::CyclePlayMode),
            ShortcutAction::ShowHideWindow => {
                if let Some(id) = self.main_window {
                    let is_fg = self
                        .main_hwnd
                        .is_some_and(win::is_window_foreground_and_visible);
                    if is_fg {
                        if self.state.close_behavior != "exit" {
                            if self.flush_persist().is_ok() {
                                self.cancel_shortcut_recording();
                                self.close_btn_hovered = false;
                                self.pending_restore_maximize = false;
                                self.main_window = None;
                                self.main_hwnd = None;
                                self.focused_window = None;
                                self.active_bg_handle = None;
                                self.bg_load_gen = self.bg_load_gen.wrapping_add(1);
                                let mut close_tasks = vec![window::close(id)];
                                if self.appearance_picker_window.is_some() {
                                    close_tasks.push(self.close_appearance_picker_window());
                                }
                                if let Some(ap_id) = self.appearance_window.take() {
                                    self.appearance_hwnd = None;
                                    self.appearance_preview_base = None;
                                    self.appearance_draft = None;
                                    self.appearance_bg_debounce = None;
                                    self.clear_studio_naming();
                                    self.restore_appearance_session_without_window_move();
                                    self.refresh_visuals();
                                    close_tasks.push(window::close(ap_id));
                                }
                                #[cfg(target_os = "windows")]
                                {
                                    self.taskbar = None;
                                }
                                return Task::batch(close_tasks);
                            }
                            Task::none()
                        } else {
                            window::minimize(id, true)
                        }
                    } else {
                        self.open_or_focus_main_window()
                    }
                } else {
                    self.open_or_focus_main_window()
                }
            }
        }
    }

    /// 构造并推送桌面歌词最新渲染快照（先借用比较，无变化时零堆分配）
    pub fn push_desktop_lyrics_snapshot(&mut self) {
        if !self.state.desktop_lyrics_enabled {
            return;
        }
        let (track_id, track_title) = self
            .state
            .current_track()
            .map(|t| (t.id.as_str(), t.title.as_str()))
            .unwrap_or(("", ""));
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
                    cur.text.as_str(),
                    next_line.map(|n| n.text.as_str()).unwrap_or(""),
                    fill_q,
                    (dur_sec * 1000.0).round() as u32,
                )
            } else {
                // 前奏期间（尚未到达第一句歌词时间戳）：首行静态展示歌曲名，次行预告第一句歌词，避免首句重复出现两次
                let intro_title = if track_title.is_empty() {
                    "FlashMusic"
                } else {
                    track_title
                };
                let first = self.state.current_lyrics[0].text.as_str();
                (-1, intro_title, first, 0.0, 0)
            }
        } else {
            (0, "", "", 0.0, 5000)
        };

        let cf = self.palette.brand_from;
        let c = self.palette.brand_to;
        let unplayed_rgb = None;
        let is_playing_now = self.state.is_playing && !self.seeking;
        let font_family = crate::ui::theme::active_font_name();
        let font_size = self.state.desktop_lyrics_font_size;
        let is_dark = self.palette.is_dark;
        let brand_from_rgb = (
            (cf.r * 255.0).round() as u8,
            (cf.g * 255.0).round() as u8,
            (cf.b * 255.0).round() as u8,
        );
        let brand_to_rgb = (
            (c.r * 255.0).round() as u8,
            (c.g * 255.0).round() as u8,
            (c.b * 255.0).round() as u8,
        );

        // 播放期间同句内由桌面歌词线程本地 20fps 推演扫词，仅在切行/切歌/起停/字号/配色变化或拖动进度时分配并推送
        if let Some(prev) = self.last_desktop_lyrics_snapshot.as_ref() {
            let core_same = prev.is_playing == is_playing_now
                && prev.track_id == track_id
                && prev.track_title == track_title
                && prev.has_lyrics == has_lyrics
                && prev.cur_time_ms == cur_time_ms
                && prev.cur_text == cur_text
                && prev.next_text == next_text
                && prev.line_duration_ms == line_duration_ms
                && prev.font_size == font_size
                && prev.font_family == font_family
                && prev.is_dark == is_dark
                && prev.brand_from_rgb == brand_from_rgb
                && prev.brand_to_rgb == brand_to_rgb
                && prev.unplayed_rgb == unplayed_rgb;
            if core_same && (is_playing_now || prev.fill_progress == fill_progress) {
                return;
            }
        }

        let snap = DesktopLyricsSnapshot {
            track_id: track_id.to_string(),
            track_title: track_title.to_string(),
            has_lyrics,
            cur_time_ms,
            cur_text: cur_text.to_string(),
            next_text: next_text.to_string(),
            fill_progress,
            line_duration_ms,
            is_playing: is_playing_now,
            font_size,
            font_family: font_family.to_string(),
            is_dark,
            brand_from_rgb,
            brand_to_rgb,
            unplayed_rgb,
        };
        self.desktop_lyrics.update_snapshot(snap.clone());
        self.last_desktop_lyrics_snapshot = Some(snap);
    }

    fn schedule_window_state_save(&mut self) {
        self.window_state_save_deadline = Some(Instant::now() + Duration::from_millis(500));
    }

    fn sync_window_state_from_native(&mut self) -> bool {
        if self.main_window.is_none() || self.appearance_session_snapshot.is_some() {
            return false;
        }
        let Some(snap) = self.main_hwnd.and_then(win::query_window_snapshot) else {
            return false;
        };
        if snap.is_minimized {
            return false;
        }
        if self.pending_restore_maximize {
            if snap.is_maximized {
                self.pending_restore_maximize = false;
                self.is_maximized = true;
                self.state.window_size.maximized = true;
            } else {
                return false;
            }
        }
        let changed = self.state.window_size.apply_native_state(
            false,
            snap.is_maximized,
            snap.normal_logical_size,
        );
        self.is_maximized = snap.is_maximized;
        changed
    }

    /// 安全落盘：先同步采样主窗尺寸与最大化状态；仅当音频已加载当前曲且非待恢复态时采样实时秒数，避免刚启动关窗把进度冲成 0
    pub fn flush_persist(&mut self) -> Result<(), String> {
        self.sync_window_state_from_native();
        self.window_state_save_deadline = None;
        if let Some(ref snap) = self.appearance_session_snapshot {
            self.state.window_size = snap.persisted_window_size;
        }
        if !self.state.needs_resume && self.audio.has_active_track() {
            if let Some(pos) = self.audio.current_position() {
                self.state.position = pos;
            }
        }
        storage::save_state(&self.state.to_persisted())
    }

    /// 按需打开或唤起主窗口
    fn open_or_focus_main_window(&mut self) -> Task<Message> {
        self.close_btn_hovered = false;
        if let Some(id) = self.main_window {
            if let Some(hwnd) = self.main_hwnd {
                win::force_window_foreground(hwnd);
                return window::gain_focus(id);
            }
            return Task::batch([window::minimize(id, false), window::gain_focus(id)]);
        }
        let sanitized = self.state.window_size.sanitized();
        self.state.window_size = sanitized;
        let w = sanitized.width as f32;
        let h = sanitized.height as f32;
        let init_size = Size::new(w, h);
        self.window_size = init_size;
        self.is_maximized = sanitized.maximized;
        self.pending_restore_maximize = sanitized.maximized;
        self.sync_panel_targets(false);
        self.sync_search_target(false);
        let (id, open_task) = window::open(window::Settings {
            size: init_size,
            min_size: Some(Size::new(
                crate::models::MIN_WINDOW_WIDTH as f32,
                crate::models::MIN_WINDOW_HEIGHT as f32,
            )),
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
        self.mini_hover_leave_deadline = None;
        let (work, scale) = tray::monitor_work_area_at(click_x, click_y);
        let phys_w = (320.0 * scale).round() as i32;
        let phys_h = (190.0 * scale).round() as i32;
        let (px, py) = tray::compute_mini_window_pos(click_x, click_y, phys_w, phys_h, work);
        let logical_pos = iced::Point::new(px as f32 / scale, py as f32 / scale);

        if let Some(id) = self.mini_window {
            return window::move_to(id, logical_pos);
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
        self.mini_hwnd = None;
        open_task.map(Message::MiniWindowOpened)
    }

    fn close_mini_window(&mut self) -> Option<Task<Message>> {
        self.mini_unfocus_deadline = None;
        self.mini_hover_leave_deadline = None;
        self.mini_hwnd = None;
        tray::set_mini_hwnd(None);
        self.mini_window.take().map(window::close)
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

    /// 在后台线程池异步重建歌词目录索引（lyric_folders 优先级高于 watched_folders）
    pub(super) fn trigger_lyric_index_rebuild(&mut self) -> Task<Message> {
        let watched = self.state.watched_folders.clone();
        let lyric_dirs = self.state.lyric_folders.clone();
        Task::perform(
            async move {
                tokio::task::spawn_blocking(move || {
                    let mut map = HashMap::new();
                    for f in scanner::scan_lyric_folders_sync(&watched) {
                        map.insert(f.name.to_lowercase(), f.path);
                    }
                    // 后写 lyric_folders 覆盖同名条目，严格保障专用歌词文件夹优先级
                    for f in scanner::scan_lyric_folders_sync(&lyric_dirs) {
                        map.insert(f.name.to_lowercase(), f.path);
                    }
                    map
                })
                .await
                .unwrap_or_default()
            },
            Message::LyricIndexBuilt,
        )
    }

    /// 懒加载系统字体列表（仅在首次打开设置页或字体选择器时触发）
    pub(super) fn maybe_load_system_fonts(&mut self) -> Task<Message> {
        if self.system_fonts_loaded || self.system_fonts_loading {
            return Task::none();
        }
        self.system_fonts_loading = true;
        Task::perform(
            async move {
                tokio::task::spawn_blocking(fonts::list_system_fonts)
                    .await
                    .unwrap_or_default()
            },
            Message::SystemFontsLoaded,
        )
    }

    /// 使用预编译 TitleMatcher 重建字体搜索过滤缓存
    pub(super) fn rebuild_filtered_fonts_cache(&mut self) {
        let matcher = TitleMatcher::new(self.font_search.trim());
        self.cached_default_font_matches = matcher.is_empty()
            || matcher.matches(self.texts.font_default)
            || matcher.matches("微软雅黑 Microsoft YaHei");
        self.cached_filtered_fonts = self
            .system_fonts
            .iter()
            .enumerate()
            .filter(|(_, item)| {
                matcher.is_empty()
                    || matcher.matches(&item.label())
                    || matcher.matches(&item.display)
                    || matcher.matches(&item.family)
            })
            .map(|(i, _)| i)
            .collect();
    }

    /// 加载指定音频路径对应的 .lrc 歌词（同目录优先，其次 O(1) 歌词索引）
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
            self.state.lyric_index.get(&key).cloned()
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
        self.sync_smtc();
    }

    /// 统一音频起播方法（更新状态机、调用原生音频引擎、加载歌词并落盘）
    pub fn play_track_at(&mut self, index: usize, record_history: bool, keep_source: bool) {
        let len_before = self.state.tracks.len();
        let Some(path) = self
            .state
            .prepare_play_at(index, record_history, keep_source)
        else {
            return;
        };
        if self.state.tracks.len() != len_before {
            self.rebuild_list_cache();
        }
        // 任何主播放器起播都先停止应用内试听，避免两路音频叠加
        self.stop_preview_audio();
        self.load_lyrics_for_path(&path);
        match self.audio.load_and_play(&path, 0.0, self.state.volume) {
            Ok(Some(dur)) => {
                if self.state.duration <= 0.0 {
                    self.state.duration = dur as f64;
                }
                if let Some(cur_idx) = self.state.current_index {
                    if let Some(t) = self.state.tracks.get_mut(cur_idx) {
                        if t.duration == 0 {
                            t.duration = dur;
                        }
                    }
                }
                self.state.is_playing = true;
            }
            Ok(None) => {
                self.state.is_playing = true;
            }
            Err(err) => {
                self.state.is_playing = false;
                self.show_toast(err, "error");
            }
        }
        self.sync_tray_and_taskbar(false);
        self.pending_track_hook_at = Some(Instant::now() + Duration::from_millis(300));
        self.pending_play_state_hook_at = Some(Instant::now() + Duration::from_millis(300));
        storage::save_state_async(self.state.to_persisted());
    }

    /// 统一主播放器暂停入口：暂停底层音频、更新播放态并触发状态钩子防抖。
    /// 保留当前曲目与进度不变（不重置 position，不落盘，不影响试听引擎）。
    fn pause_main_playback(&mut self) {
        if !self.state.is_playing {
            return;
        }
        self.audio.pause();
        self.state.is_playing = false;
        self.pending_play_state_hook_at = Some(Instant::now() + Duration::from_millis(300));
        self.sync_tray_and_taskbar(false);
    }

    /// 停止应用内试听并释放其独立音频输出（不触碰主播放器状态，不写入 state.json）
    fn stop_preview_audio(&mut self) {
        self.preview_audio.stop();
        self.preview_plugin_id = None;
    }

    /// 仅当试听归属指定插件时停止（关闭弹窗、禁用/卸载/重载插件时精准清理）
    fn stop_preview_for_plugin(&mut self, plugin_id: &str) {
        if self.preview_plugin_id.as_deref() == Some(plugin_id) {
            self.stop_preview_audio();
        }
    }

    /// 当前生效的歌曲行高（34px）
    fn song_row_height(&self) -> f32 {
        crate::ui::views::song_list::ROW_HEIGHT
    }

    /// 计算歌曲列表中指定行的居中滚动偏移（定位当前曲与插件导入定位共用）
    fn scroll_offset_for_row(row_idx: usize, viewport_h: f32, row_height: f32) -> f32 {
        (row_idx as f32 * row_height - viewport_h * 0.5 + row_height * 0.5).max(0.0)
    }

    /// 判断当前主列表是否正展示播放来源视图
    fn is_viewing_playback_source(&self) -> bool {
        crate::utils::playback::is_playback_source_view(
            self.state.playing_from_playlist_id.as_deref(),
            self.state.active_playlist_id.as_deref(),
            self.state.current_track().is_some(),
        )
    }

    /// 判断当前是否满足「自动跟随滚动」的实际生效条件（搜索或浏览其他视图时仅暂停，不解除开关）
    fn can_follow_song_list(&self) -> bool {
        self.song_follow_playback
            && self.main_window.is_some()
            && !self.show_settings
            && self.state.search_visible()
            && self.state.search_query.trim().is_empty()
            && self.is_viewing_playback_source()
    }

    /// 程序化滚动歌曲列表（同步记录偏移并短期忽略回声回调，避免误关闭自动跟随）
    fn scroll_song_list_programmatically(&mut self, target_y: f32) -> Task<Message> {
        self.song_scroll_y = target_y;
        self.pending_programmatic_scroll =
            Some((target_y, Instant::now() + Duration::from_millis(280)));
        scrollable::scroll_to(
            song_list_scroll_id(),
            scrollable::AbsoluteOffset {
                x: 0.0,
                y: target_y,
            },
        )
    }

    /// 在每次状态更新后同步智能跟随滚动：切歌自动居中；暂停态清空最近滚动 ID 以便切回后重新居中
    fn sync_song_follow_after_update(&mut self) -> Task<Message> {
        if self.state.tracks.is_empty() {
            self.song_follow_playback = false;
            self.song_follow_last_scrolled_id = None;
            return Task::none();
        }
        if !self.song_follow_playback {
            return Task::none();
        }
        if !self.can_follow_song_list() {
            self.song_follow_last_scrolled_id = None;
            return Task::none();
        }
        let Some(cur_id) = self.state.current_track().map(|t| t.id.clone()) else {
            return Task::none();
        };
        if self.song_follow_last_scrolled_id.as_deref() != Some(cur_id.as_str()) {
            self.song_follow_last_scrolled_id = Some(cur_id.clone());
            return self.scroll_to_track_id_task(&cur_id);
        }
        Task::none()
    }

    /// 在已重建的列表缓存中按曲目 ID 定位并滚动居中（同步更新 song_scroll_y 避免虚拟列表空白）
    fn scroll_to_track_id_task(&mut self, track_id: &str) -> Task<Message> {
        let Some(idx) = self
            .cached_filtered_tracks
            .iter()
            .position(|t| t.id == track_id)
        else {
            return Task::none();
        };
        let rh = self.song_row_height();
        let content_h = self.cached_filtered_tracks.len() as f32 * rh + 12.0;
        let max_scroll = (content_h - self.song_viewport_h).max(0.0);
        let target_y =
            Self::scroll_offset_for_row(idx, self.song_viewport_h, rh).clamp(0.0, max_scroll);
        self.scroll_song_list_programmatically(target_y)
    }

    /// 恢复重建后的歌曲列表滚动条至上次记录位置（按最新列表高度与视口高度夹紧）
    fn restore_song_scroll_task(&mut self) -> Task<Message> {
        if self.can_follow_song_list() {
            return Task::none();
        }
        let rh = self.song_row_height();
        let content_h = self.cached_filtered_tracks.len() as f32 * rh + 12.0;
        let max_scroll = (content_h - self.song_viewport_h).max(0.0);
        self.song_scroll_y = self.song_scroll_y.clamp(0.0, max_scroll);
        if self.song_scroll_y > 0.5 {
            self.scroll_song_list_programmatically(self.song_scroll_y)
        } else {
            Task::none()
        }
    }

    /// 统一退出设置页：清理临时编辑态并恢复歌曲列表原滚动位置
    fn exit_settings_view(&mut self) -> Task<Message> {
        self.show_settings = false;
        self.font_picker_open = false;
        self.eq_saving_preset = false;
        self.eq_preset_error = None;
        self.cancel_shortcut_recording();
        self.restore_song_scroll_task()
    }

    /// 插件 `library.import_file` 显式定位（`reveal=true && auto_play=true`）：
    /// 切回全部歌曲、清空搜索与搜索焦点/展开动画状态、关闭设置页，再按现有逻辑起播并滚动定位。
    fn reveal_imported_track(&mut self, track_id: &str, index: usize) -> Task<Message> {
        // 显式定位会清空搜索并切回全部歌曲，同时关闭在线结果面板并停止其试听
        self.close_online_search();
        self.state.switch_to_all_songs_for_reveal();
        if self.state.main_is_lyrics && self.state.side_content != SideContent::Songs {
            self.state.main_is_lyrics = false;
            self.state.side_content = SideContent::None;
            self.sync_panel_targets(false);
        }
        self.search_focused = false;
        self.search_expanded = false;
        self.sync_search_target(true);
        self.show_settings = false;
        self.rebuild_list_cache();
        self.play_track_at(index, false, false);
        self.rebuild_list_cache();
        Task::batch([unfocus_all_inputs(), self.scroll_to_track_id_task(track_id)])
    }

    /// 播放 / 暂停切换（支持首次恢复上次进度起播）
    pub fn toggle_play_pause(&mut self) {
        if self.state.is_playing {
            self.pause_main_playback();
            return;
        }
        if let Some(cur_idx) = self.state.current_index {
            let path = self.state.tracks.get(cur_idx).map(|t| t.path.clone());
            if let Some(p) = path {
                // 主播放器恢复/重新加载起播前，先停止应用内试听
                self.stop_preview_audio();
                if self.audio.has_loaded_path(&p) {
                    match self.audio.play(self.state.position, self.state.volume) {
                        Ok(()) => self.state.is_playing = true,
                        Err(err) => self.show_toast(err, "error"),
                    }
                } else {
                    let start = if self.state.needs_resume {
                        self.state.position
                    } else {
                        0.0
                    };
                    self.load_lyrics_for_path(&p);
                    match self.audio.load_and_play(&p, start, self.state.volume) {
                        Ok(_) => {
                            self.state.needs_resume = false;
                            self.state.is_playing = true;
                        }
                        Err(err) => self.show_toast(err, "error"),
                    }
                }
                self.pending_play_state_hook_at = Some(Instant::now() + Duration::from_millis(300));
                self.sync_tray_and_taskbar(false);
                return;
            }
        }
        let active_view = self.state.active_playlist_id.clone();
        if let Some(idx) = self.state.prepare_play_view(active_view.as_deref()) {
            self.play_track_at(idx, false, false);
        }
    }

    fn has_active_text_input(&self) -> bool {
        let studio_focused =
            self.appearance_window.is_some() && self.focused_window == self.appearance_window;
        let picker_focused = self.appearance_picker_window.is_some()
            && self.focused_window == self.appearance_picker_window;
        if picker_focused && self.appearance_selected_slot.is_some() {
            return true;
        }
        if studio_focused && self.appearance_naming_mode.is_some() {
            return true;
        }
        self.search_focused
            || self.editing_playlist_id.is_some()
            || self.creating_playlist
            || self.renaming_track_id.is_some()
            || self.menu_creating
            || self.eq_saving_preset
            || self.plugin_modal.is_some()
    }

    fn should_enable_ime(&self) -> bool {
        let studio_or_picker_ime = (self.appearance_window.is_some()
            && self.focused_window == self.appearance_window
            && self.appearance_naming_mode.is_some())
            || (self.appearance_picker_window.is_some()
                && self.focused_window == self.appearance_picker_window
                && self.appearance_selected_slot.is_some());
        compute_should_enable_ime(
            self.recording_shortcut.is_some(),
            self.has_active_text_input(),
            self.font_picker_open,
            studio_or_picker_ime,
            self.show_settings && self.settings_tab == SettingsTab::Plugins,
        )
    }

    fn hovered_needs_marquee(&self) -> bool {
        if self.main_window.is_none() || self.show_settings || self.has_blocking_overlay() {
            return false;
        }
        let scaled_fs = crate::ui::theme::fs(12.0);
        if let Some((ref tid, _)) = self.hovered_track {
            if let Some(tr) = self
                .cached_track_index
                .get(tid)
                .and_then(|&i| self.state.tracks.get(i))
            {
                let est =
                    crate::ui::widgets::marquee_text::estimate_text_width_px(&tr.title, scaled_fs)
                        * 0.85;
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
        if let Some(ref oid) = self.hovered_online_item {
            if let Some(panel) = self.online_search.as_ref() {
                if let Some(item) = panel.items.iter().find(|it| &it.id == oid) {
                    let est = crate::ui::widgets::marquee_text::estimate_text_width_px(
                        &item.title,
                        scaled_fs,
                    ) * 0.85;
                    let is_compact =
                        self.state.main_is_lyrics && self.state.side_content == SideContent::Songs;
                    let budget = if is_compact {
                        (self.panel_anim.current[1] - 32.0 - 24.0 - 28.0).max(60.0)
                    } else {
                        (self.panel_anim.current[1] - 32.0 - 48.0 - 28.0).max(80.0)
                    };
                    if est > budget {
                        return true;
                    }
                }
            }
        }
        if let Some(ref pid) = self.hovered_playlist_id {
            if let Some(pl) = self.state.playlists.iter().find(|p| &p.id == pid) {
                let est =
                    crate::ui::widgets::marquee_text::estimate_text_width_px(&pl.name, scaled_fs)
                        * 0.85;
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

    /// 仅在确实存在周期性后台任务/倒计时/活跃流时开启 160ms 轮询，空闲时完全由事件唤醒（0% CPU）
    pub(super) fn needs_background_poll(&self) -> bool {
        let scrollbar_pending_hide = [
            self.song_last_scroll,
            self.sidebar_last_scroll,
            self.settings_last_scroll,
            self.appearance_scroll_last,
        ]
        .into_iter()
        .flatten()
        .any(|ts| ts.elapsed() < Duration::from_millis(2100));
        scrollbar_pending_hide
            || self.preview_plugin_id.is_some()
            || (self.main_window.is_none() && self.state.is_playing)
            || self.mini_window.is_some()
            || self.window_state_save_deadline.is_some()
            || self.appearance_bg_debounce.is_some()
            || self.uninstall_confirm.is_some()
            || self.clear_confirm_until.is_some()
            || self.state.deleted_playlist_undo.is_some()
            || self.pending_track_hook_at.is_some()
            || self.pending_play_state_hook_at.is_some()
            || self.update_download_rx.is_some()
            || !self.preset_download_rxs.is_empty()
            || self.active_plugin_request_id.is_some()
            || !self.running_hooks.is_empty()
            || !self.startup_hooks_dispatched
    }

    fn clear_compact_float(&mut self) {
        self.hovered_track = None;
        self.compact_float_hovered = false;
        self.compact_float_leave_at = None;
        self.marquee_started_at = None;
    }

    fn rebuild_list_cache(&mut self) {
        self.cached_filtered_tracks = self.state.filtered_tracks();
        self.cached_track_index = self
            .state
            .tracks
            .iter()
            .enumerate()
            .map(|(i, t)| (t.id.clone(), i))
            .collect();
        self.cached_fav_set = self.state.favorite_track_ids.iter().cloned().collect();
        self.cached_pending_ids = self
            .state
            .pending_downloads
            .iter()
            .filter(|(tid, pending)| {
                !pending.download_action_id.trim().is_empty()
                    && !pending.item_id.trim().is_empty()
                    && self.cached_track_index.contains_key(*tid)
                    && self.runnable_plugin_pack(&pending.plugin_id).is_some()
            })
            .map(|(tid, _)| tid.clone())
            .collect();
    }

    fn scroll_to_current_track_task(&mut self) -> Task<Message> {
        let Some(cur_id) = self.state.current_track().map(|t| t.id.clone()) else {
            return Task::none();
        };
        self.scroll_to_track_id_task(&cur_id)
    }

    /// Iced 更新函数（白名单按需重建列表缓存，避免高频/无关消息触发全库遍历，确保万首曲库 O(1) 零卡顿）
    pub fn update(&mut self, message: Message) -> Task<Message> {
        let needs_cache_refresh = matches!(
            message,
            Message::SearchInputChanged(_)
                | Message::ClearSearch
                | Message::LocateCurrent
                | Message::ImeCommit(_)
                | Message::SidebarViewPressed(_)
                | Message::SidebarConfirmRename
                | Message::SidebarDeletePlaylist(_)
                | Message::SidebarUndoDelete
                | Message::SidebarConfirmCreate
                | Message::PlaylistFilesScanned(_, _)
                | Message::SongToggleFavorite(_)
                | Message::MiniToggleFavorite
                | Message::PlaylistMenuToggle(_, _)
                | Message::PlaylistMenuCreateConfirm
                | Message::SongRenameConfirm
                | Message::SongRemove(_)
                | Message::GlobalMouseReleased
                | Message::NextUpRemoveAt(_)
                | Message::NextUpClear
                | Message::SettingsMusicScanFinished(_, _)
                | Message::SettingsRemoveMusicFolder(_)
                | Message::SettingsClearListClick
                | Message::StartupMissingFilesChecked(_)
                | Message::SettingsTogglePlugin(_)
                | Message::SettingsUninstallPlugin(_)
                | Message::SettingsPluginImportFinished(_)
                | Message::SettingsPresetPluginArchiveInstalled { .. }
                | Message::ExternalPluginsInstallFinished(_)
                | Message::SettingsRefreshPlugins
                | Message::SettingsPluginConfigChanged(_, _, _)
                | Message::SettingsPluginDirPicked(_, _, _)
        );
        let tracks_len_before = self.state.tracks.len();
        let task = self.handle_message(message);
        win::set_window_ime_active(self.should_enable_ime());
        if needs_cache_refresh || self.state.tracks.len() != tracks_len_before {
            self.rebuild_list_cache();
        }
        let follow_task = self.sync_song_follow_after_update();
        Task::batch([task, follow_task])
    }

    fn handle_message(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::MainWindowOpened(id) => {
                self.main_window = Some(id);
                self.focused_window = Some(id);
                self.close_btn_hovered = false;
                win::mark_system_theme_changed();
                let handle_task = window::run_with_handle(id, |handle| {
                    use raw_window_handle::RawWindowHandle;
                    match handle.as_raw() {
                        RawWindowHandle::Win32(win32) => {
                            let hwnd = win32.hwnd.get();
                            win::apply_window_icon(hwnd);
                            win::apply_win11_rounded_corners(hwnd);
                            win::enable_window_ime(hwnd);
                            win::force_window_foreground(hwnd);
                            Some(hwnd)
                        }
                        _ => None,
                    }
                })
                .map(Message::MainWindowHwndReady);
                if !self.show_settings {
                    Task::batch([handle_task, self.restore_song_scroll_task()])
                } else {
                    handle_task
                }
            }
            Message::MainWindowHwndReady(hwnd) => {
                self.main_hwnd = hwnd;
                #[cfg(target_os = "windows")]
                if let Some(h) = hwnd {
                    // 若旧实例仍持有相同/复用的 HWND，先 Drop 移除旧子类化再挂载新子类化
                    self.taskbar = None;
                    self.taskbar = TaskbarToolbar::attach(
                        h,
                        self.state.is_playing,
                        &self.effective_accent_hex(),
                        self.taskbar_is_dark,
                        self.texts.previous,
                        self.texts.play,
                        self.texts.pause,
                        self.texts.next,
                    );
                }
                if self.pending_restore_maximize {
                    if let Some(id) = self.main_window {
                        return Task::batch([
                            window::maximize(id, true),
                            self.sync_appearance_background(),
                        ]);
                    }
                }
                self.sync_appearance_background()
            }
            Message::MiniWindowOpened(id) => {
                self.mini_window = Some(id);
                self.mini_unfocus_deadline = None;
                self.mini_hover_leave_deadline = None;
                window::run_with_handle(id, |handle| {
                    use raw_window_handle::RawWindowHandle;
                    if let RawWindowHandle::Win32(win32) = handle.as_raw() {
                        let hwnd = win32.hwnd.get();
                        tray::apply_tool_window_style(hwnd);
                        win::apply_win11_rounded_corners(hwnd);
                        win::enable_mini_window_ime(hwnd);
                        Some(hwnd)
                    } else {
                        None
                    }
                })
                .map(Message::MiniWindowHwndReady)
            }
            Message::MiniWindowHwndReady(hwnd) => {
                self.mini_hwnd = hwnd;
                tray::set_mini_hwnd(hwnd);
                Task::none()
            }
            Message::MiniDragWindow => {
                if let Some(id) = self.mini_window {
                    return window::drag(id);
                }
                Task::none()
            }
            Message::MiniOpenMain => {
                let mut tasks = Vec::new();
                if let Some(close_task) = self.close_mini_window() {
                    tasks.push(close_task);
                }
                tasks.push(self.open_or_focus_main_window());
                Task::batch(tasks)
            }
            Message::MiniToggleFavorite => {
                if let Some(tid) = self.state.current_track().map(|t| t.id.clone()) {
                    self.state.toggle_favorite(&tid);
                    storage::save_state_async(self.state.to_persisted());
                }
                Task::none()
            }
            Message::WindowMoved(id) => {
                if Some(id) == self.appearance_window && self.appearance_picker_window.is_some() {
                    return self.open_or_move_appearance_picker(false);
                }
                Task::none()
            }
            Message::WindowResized(id, size) => {
                if Some(id) == self.appearance_window && self.appearance_picker_window.is_some() {
                    return self.open_or_move_appearance_picker(false);
                }
                if Some(id) != self.main_window {
                    return Task::none();
                }
                if let Some(snap) = self.main_hwnd.and_then(win::query_window_snapshot) {
                    if snap.is_minimized || !is_valid_window_size(size) {
                        return Task::none();
                    }
                    self.window_size = size;
                    self.sync_panel_targets(false);
                    self.sync_search_target(false);
                    if self.pending_restore_maximize {
                        if snap.is_maximized {
                            self.pending_restore_maximize = false;
                            self.is_maximized = true;
                            self.state.window_size.maximized = true;
                        } else {
                            return Task::none();
                        }
                    }
                    self.is_maximized = snap.is_maximized;
                    if self.appearance_session_snapshot.is_none()
                        && self.state.window_size.apply_native_state(
                            false,
                            snap.is_maximized,
                            snap.normal_logical_size,
                        )
                    {
                        self.schedule_window_state_save();
                    }
                    return Task::none();
                }
                if !is_valid_window_size(size) {
                    return Task::none();
                }
                self.window_size = size;
                self.sync_panel_targets(false);
                self.sync_search_target(false);
                if self.pending_restore_maximize {
                    return Task::none();
                }
                window::get_maximized(id).map(Message::MaximizedSynced)
            }
            Message::MaximizedSynced(maxed) => {
                if self.main_window.is_none() {
                    return Task::none();
                }
                if self.main_hwnd.is_some() {
                    if self.sync_window_state_from_native() {
                        self.schedule_window_state_save();
                    }
                    return Task::none();
                }
                self.is_maximized = maxed;
                if self.appearance_session_snapshot.is_none()
                    && is_valid_window_size(self.window_size)
                {
                    let normal = Some((
                        self.window_size.width.round() as u32,
                        self.window_size.height.round() as u32,
                    ));
                    if self
                        .state
                        .window_size
                        .apply_native_state(false, maxed, normal)
                    {
                        self.schedule_window_state_save();
                    }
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
                            self.pending_restore_maximize = false;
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
                    self.pending_restore_maximize = false;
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
                if Some(id) == self.appearance_picker_window {
                    return self.close_appearance_picker_window();
                }
                if Some(id) == self.appearance_window {
                    return self.close_appearance_studio_window(id);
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
                    let mut close_tasks = Vec::new();
                    if self.appearance_picker_window.is_some() {
                        close_tasks.push(self.close_appearance_picker_window());
                    }
                    if let Some(ap_id) = self.appearance_window.take() {
                        self.appearance_hwnd = None;
                        self.appearance_preview_base = None;
                        self.appearance_draft = None;
                        self.appearance_bg_debounce = None;
                        self.clear_studio_naming();
                        self.restore_appearance_session_without_window_move();
                        self.refresh_visuals();
                        close_tasks.push(window::close(ap_id));
                    }
                    self.focused_window = None;
                    if self.state.close_behavior != "exit" {
                        // 最小化到托盘：关闭主窗与调色浮窗并释放背景图，内存瞬间回落至 ~12MB
                        self.close_btn_hovered = false;
                        self.pending_restore_maximize = false;
                        self.main_window = None;
                        self.main_hwnd = None;
                        self.active_bg_handle = None;
                        self.bg_load_gen = self.bg_load_gen.wrapping_add(1);
                        #[cfg(target_os = "windows")]
                        {
                            self.taskbar = None;
                        }
                        close_tasks.push(window::close(id));
                        return Task::batch(close_tasks);
                    }
                    // 退出应用前停止应用内试听、中止插件子进程并释放独立音频输出
                    self.close_online_search();
                    self.stop_preview_audio();
                    self.abort_all_plugin_tasks();
                    self.hotkeys.shutdown();
                    self.desktop_lyrics.shutdown();
                    self.tray = None;
                    return iced::exit();
                }
                window::close(id)
            }
            Message::ToggleSettings => {
                // 进入/退出设置页时保留当前联网搜索结果与状态，返回歌曲列表后继续显示；
                // 只有插件本身被禁用/卸载/重载或搜索词变化时才清理。
                if self.show_settings {
                    return self.exit_settings_view();
                }
                self.show_settings = true;
                self.font_picker_open = false;
                self.cancel_shortcut_recording();
                self.settings_tab = SettingsTab::General;
                self.maybe_load_system_fonts()
            }
            Message::FocusSearch => {
                if self.locate_btn_hovered {
                    return Task::none();
                }
                let was_focused = self.search_focused;
                self.search_expanded = true;
                self.search_focused = true;
                self.sync_search_target(true);
                if was_focused {
                    // 已聚焦时不再重复调用 text_input::focus，避免把刚点到前面的光标重设回末尾
                    Task::none()
                } else {
                    text_input::focus(search_input_id())
                }
            }
            Message::SearchBoxHovered(hovered) => {
                self.search_box_hovered = hovered;
                if !hovered {
                    self.locate_btn_hovered = false;
                }
                Task::none()
            }
            Message::LocateBtnHovered(hovered) => {
                self.locate_btn_hovered = hovered;
                Task::none()
            }
            Message::SearchInputChanged(val) => {
                self.state.search_query = val;
                // 搜索词一旦变化且面板打开：关闭面板、停止该提供者试听并取消进行中的在线请求
                if self.online_search.as_ref().is_some_and(|p| {
                    online_search_query_changed(&p.query, &self.state.search_query)
                }) {
                    self.close_online_search();
                }
                self.search_expanded = true;
                self.search_focused = true;
                self.sync_search_target(true);
                if self.can_follow_song_list() {
                    Task::none()
                } else {
                    self.scroll_song_list_programmatically(0.0)
                }
            }
            Message::ClearSearch => {
                self.state.search_query.clear();
                self.close_online_search();
                self.search_expanded = true;
                self.search_focused = true;
                self.sync_search_target(true);
                let scroll_task = if self.can_follow_song_list() {
                    Task::none()
                } else {
                    self.scroll_song_list_programmatically(0.0)
                };
                Task::batch([text_input::focus(search_input_id()), scroll_task])
            }
            Message::LocateCurrent => {
                if self.state.current_track().is_some() {
                    // 无条件切回播放来源视图（来源已删或为 None 则回全部歌曲），清空搜索词并开启自动跟随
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
                    self.close_online_search();
                    self.show_settings = false;
                    // 释放键盘焦点（严禁用 focus_next，否则未聚焦时会反把搜索框聚焦），保持搜索框点击前的展开宽度不变
                    self.search_focused = false;
                    self.song_follow_playback = true;
                    self.song_follow_last_scrolled_id =
                        self.state.current_track().map(|t| t.id.clone());
                    self.rebuild_list_cache();
                    return Task::batch([
                        unfocus_all_inputs(),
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
                self.hovered_handle = None;
                self.state.toggle_main_sidebar();
                self.sync_panel_targets(true);
                self.handle_fade
                    .sync_targets(self.hovered_panel, self.hovered_handle);
                Task::none()
            }
            Message::CollapseSidebar => {
                self.clear_compact_float();
                self.playlist_menu = None;
                self.hovered_handle = None;
                self.state.collapse_sidebar();
                self.sync_panel_targets(true);
                self.handle_fade
                    .sync_targets(self.hovered_panel, self.hovered_handle);
                Task::none()
            }
            Message::EnterLyrics => {
                self.clear_compact_float();
                self.playlist_menu = None;
                self.hovered_handle = None;
                self.state.enter_lyrics();
                self.sync_panel_targets(true);
                self.handle_fade
                    .sync_targets(self.hovered_panel, self.hovered_handle);
                Task::none()
            }
            Message::ExpandPlaylistsOverSongs => {
                self.clear_compact_float();
                self.playlist_menu = None;
                self.hovered_handle = None;
                self.state.expand_playlists_over_songs();
                self.sync_panel_targets(true);
                self.handle_fade
                    .sync_targets(self.hovered_panel, self.hovered_handle);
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
                    self.hovered_track = None;
                    if !self.can_follow_song_list() {
                        return self.scroll_song_list_programmatically(0.0);
                    }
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
                if self.dragging_track_id.is_some() || self.dragging_playlist_id.is_some() {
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
            Message::SidebarDragStart(id) => {
                if self.state.playlists.len() > 1 {
                    let slot = self.state.playlists.iter().position(|p| p.id == id);
                    self.dragging_playlist_id = Some(id);
                    self.drop_playlist_slot = slot;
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
                    storage::save_state_async(self.state.to_persisted());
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
                    storage::save_state_async(self.state.to_persisted());
                }
                Task::none()
            }
            Message::SidebarUndoDelete => {
                if self.state.undo_delete_playlist() {
                    storage::save_state_async(self.state.to_persisted());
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
                    storage::save_state_async(self.state.to_persisted());
                }
                Task::none()
            }
            Message::SidebarCancelCreate => {
                self.creating_playlist = false;
                self.creating_playlist_name.clear();
                self.creating_playlist_error = None;
                Task::none()
            }
            Message::PlaylistPickFiles(playlist_id) => Task::perform(
                async move {
                    let picked = rfd::AsyncFileDialog::new()
                        .add_filter("Audio", &["mp3", "flac", "wav", "m4a", "ogg"])
                        .pick_files()
                        .await
                        .map(|handles| {
                            handles
                                .into_iter()
                                .map(|h| h.path().to_path_buf())
                                .collect::<Vec<_>>()
                        })
                        .unwrap_or_default();
                    let tracks = if picked.is_empty() {
                        Vec::new()
                    } else {
                        scanner::scan_standalone_files_async(picked).await
                    };
                    (playlist_id, tracks)
                },
                |(pl_id, tracks)| Message::PlaylistFilesScanned(pl_id, tracks),
            ),
            Message::PlaylistFilesScanned(playlist_id, tracks) => {
                if tracks.is_empty() {
                    return Task::none();
                }
                let added = self
                    .state
                    .add_standalone_tracks_to_playlist(&playlist_id, tracks);
                if added > 0 {
                    storage::save_state_async(self.state.to_persisted());
                    self.show_toast(self.texts.added_to_playlist(added), "success");
                } else {
                    self.show_toast(self.texts.playlist_no_new_files.to_string(), "info");
                }
                Task::none()
            }
            Message::SidebarScrolled(y) => {
                self.sidebar_scroll_y = y;
                self.sidebar_last_scroll = Some(Instant::now());
                Task::none()
            }
            Message::SongListScrolled(y, vp_h) => {
                let vp_h = vp_h.max(200.0);
                let now = Instant::now();
                let content_h =
                    self.cached_filtered_tracks.len() as f32 * self.song_row_height() + 12.0;
                let echo = is_programmatic_scroll_echo(
                    self.pending_programmatic_scroll,
                    now,
                    y,
                    content_h,
                    vp_h,
                );
                if echo {
                    self.pending_programmatic_scroll = None;
                } else if should_disable_follow_on_scroll(
                    self.can_follow_song_list(),
                    false,
                    self.song_scroll_y,
                    self.song_viewport_h,
                    y,
                    vp_h,
                ) {
                    self.song_follow_playback = false;
                    self.song_follow_last_scrolled_id = None;
                }
                self.song_scroll_y = y;
                self.song_viewport_h = vp_h;
                self.song_last_scroll = Some(now);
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
                        // 双击当前眼前的歌曲起播不强行重滚视口，但保留自动跟随锁定态
                        self.song_follow_last_scrolled_id =
                            self.state.current_track().map(|t| t.id.clone());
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
                if self.dragging_playlist_id.is_some() {
                    let rel_y = (pt.y - 141.0 + self.sidebar_scroll_y).max(0.0);
                    let total = self.state.playlists.len();
                    let slot = ((rel_y / 31.0).round() as usize).min(total);
                    self.drop_playlist_slot = Some(slot);
                } else if self.dragging_track_id.is_some() {
                    self.drag_pointer_y = Some(pt.y);
                    // 标题栏高 36px，列表顶内边距 6px；按四舍五入定位到最近的两个条目缝隙（0..=total）
                    let rel_y = (pt.y - 36.0 - 6.0 + self.song_scroll_y).max(0.0);
                    let total = self.cached_filtered_tracks.len();
                    let slot = ((rel_y / self.song_row_height()).round() as usize).min(total);
                    self.drop_target_slot = Some(slot);
                }
                Task::none()
            }
            Message::GlobalMousePressed(win_id) => {
                let mut tasks: Vec<Task<Message>> = Vec::new();
                if Some(win_id) == self.main_window && !self.show_settings {
                    if self.state.search_visible()
                        && self.search_box_hovered
                        && !self.locate_btn_hovered
                    {
                        if !self.search_expanded {
                            self.search_expanded = true;
                            self.search_focused = true;
                            self.sync_search_target(true);
                        }
                    } else if !self.locate_btn_hovered
                        && (self.search_focused
                            || self.search_expanded
                            || self.online_search.is_some())
                    {
                        // 点击搜索框以外任意区域（含顶部栏、歌曲侧栏、歌曲列表、歌词区、控制栏）即失焦并在无词时收起
                        let had_search_focus = self.search_focused || self.search_expanded;
                        self.search_focused = false;
                        if self.state.search_query.is_empty() && self.search_expanded {
                            self.search_expanded = false;
                            self.sync_search_target(true);
                        }
                        // 在线面板打开时点击面板空白/按钮/遮罩或底层区域：释放标题栏输入框的真实键盘焦点，
                        // 避免随后按空格/方向键仍被 text_input 吞掉并触发 SearchInputChanged 关闭面板
                        if had_search_focus || self.online_search.is_some() {
                            tasks.push(unfocus_all_inputs());
                        }
                    }
                }
                if tasks.is_empty() {
                    Task::none()
                } else {
                    Task::batch(tasks)
                }
            }
            Message::GlobalMouseReleased => {
                self.drag_pointer_y = None;
                if let (Some(from_id), Some(slot)) = (
                    self.dragging_playlist_id.take(),
                    self.drop_playlist_slot.take(),
                ) {
                    if self.state.move_playlist_to_index(&from_id, slot) {
                        storage::save_state_async(self.state.to_persisted());
                    }
                    return Task::none();
                } else {
                    self.dragging_playlist_id = None;
                    self.drop_playlist_slot = None;
                }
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
                                storage::save_state_async(self.state.to_persisted());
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
                // 设置页字体弹窗打开时，触摸非弹窗区域（含遮罩、标题栏或控制栏）立即关闭弹窗
                if self.show_settings && self.font_picker_open {
                    let body_top = 40.0_f32;
                    let body_h = (self.window_size.height - 116.0).max(200.0);
                    let cx = self.window_size.width * 0.5;
                    let cy = body_top + body_h * 0.5;
                    let outside_modal = (pt.x - cx).abs() > 204.0 || (pt.y - cy).abs() > 220.0;
                    if outside_modal {
                        self.font_picker_open = false;
                        return Task::none();
                    }
                }
                let search_visible = !self.show_settings && self.state.search_visible();
                let search_cx = self.window_size.width * 0.5;
                let search_right = search_cx + self.search_anim.current * 0.5;
                let in_search_box = search_visible
                    && pt.y <= 42.0
                    && (pt.x - search_cx).abs() <= self.search_anim.current * 0.5 + 8.0;
                // 搜索框最右侧 32px 为「定位当前播放歌曲」按钮，触摸该按钮不得展开或聚焦搜索框
                let in_locate_btn = in_search_box && pt.x >= search_right - 32.0;
                if in_search_box && !in_locate_btn {
                    if !self.search_expanded {
                        self.search_expanded = true;
                        self.search_focused = true;
                        self.sync_search_target(true);
                    }
                } else if !in_locate_btn
                    && !self.show_settings
                    && (self.search_focused || self.search_expanded)
                {
                    // 触摸搜索框以外任意区域（含顶部栏、列表、歌词与控制栏）即失焦并在无词时收起，同时释放真实键盘焦点
                    self.search_focused = false;
                    if self.state.search_query.is_empty() && self.search_expanded {
                        self.search_expanded = false;
                        self.sync_search_target(true);
                    }
                    return unfocus_all_inputs();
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
                if self.dragging_playlist_id.is_some() {
                    return self.update(Message::GlobalCursorMoved(pt));
                }
                if self.dragging_track_id.is_some() {
                    self.drag_pointer_y = Some(pt.y);
                    let rel_y = (pt.y - 36.0 - 6.0 + self.song_scroll_y).max(0.0);
                    let total = self.cached_filtered_tracks.len();
                    let slot = ((rel_y / self.song_row_height()).round() as usize).min(total);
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
                if self.dragging_track_id.is_some() || self.dragging_playlist_id.is_some() {
                    return self.update(Message::GlobalMouseReleased);
                }
                Task::none()
            }
            Message::WindowUnfocused(id) => {
                if self.focused_window == Some(id) {
                    self.focused_window = None;
                }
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
                self.dragging_playlist_id = None;
                self.drop_playlist_slot = None;
                self.appearance_picker_dragging_sv = false;
                self.appearance_picker_dragging_hue = false;
                self.seeking = false;
                self.volume_dragging = false;
                self.eq_dragging_band = None;
                self.clear_compact_float();
                self.cancel_shortcut_recording();
                Task::none()
            }
            Message::WindowFocused(id) => {
                self.focused_window = Some(id);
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
                storage::save_state_async(self.state.to_persisted());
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
                let rh = self.song_row_height();
                let row_screen_y = 36.0 + 6.0 + (row_idx as f32 * rh) - self.song_scroll_y;
                let menu_w = 168.0_f32;
                let menu_est_h = 210.0_f32;
                let x = if is_compact {
                    (250.0 - 16.0 - menu_w).max(8.0)
                } else {
                    (self.window_size.width - menu_w - 48.0).max(8.0)
                };
                // 下方剩余空间不足 150px 时自动向上弹出
                let y = if self.window_size.height - (row_screen_y + rh) < 150.0 {
                    (row_screen_y - menu_est_h).max(8.0)
                } else {
                    (row_screen_y + rh).min(self.window_size.height - 60.0)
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
                storage::save_state_async(self.state.to_persisted());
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
                    storage::save_state_async(self.state.to_persisted());
                }
                Task::none()
            }
            Message::PlaylistMenuCreateCancel => {
                self.menu_creating = false;
                self.menu_create_name.clear();
                self.menu_create_error = None;
                Task::none()
            }
            Message::SongOpenFolder(path) => Task::perform(
                async move {
                    let _ = tokio::task::spawn_blocking(move || file_ops::reveal_in_folder(&path))
                        .await;
                },
                |_| Message::Noop,
            ),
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
                        storage::save_state_async(self.state.to_persisted());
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
                storage::save_state_async(self.state.to_persisted());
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
                storage::save_state_async(self.state.to_persisted());
                Task::none()
            }
            Message::ToggleFullLyrics => {
                self.clear_compact_float();
                self.playlist_menu = None;
                let was_showing_settings = self.show_settings;
                let was_hiding_songs =
                    self.state.main_is_lyrics && self.state.side_content != SideContent::Songs;
                self.show_settings = self.state.toggle_full_lyrics(self.show_settings);
                if !self.show_settings {
                    self.font_picker_open = false;
                    self.eq_saving_preset = false;
                    self.eq_preset_error = None;
                    self.cancel_shortcut_recording();
                }
                self.sync_panel_targets(true);
                let songs_now_visible = !self.show_settings
                    && (!self.state.main_is_lyrics
                        || self.state.side_content == SideContent::Songs);
                if (was_showing_settings || was_hiding_songs) && songs_now_visible {
                    return self.restore_song_scroll_task();
                }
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
                if self.state.next_up_queue.is_empty() {
                    self.next_up_queue_open = false;
                }
                Task::none()
            }
            Message::ToggleNextUpQueue => {
                self.playlist_menu = None;
                self.next_up_queue_open =
                    !self.next_up_queue_open && !self.state.next_up_queue.is_empty();
                Task::none()
            }
            Message::CloseNextUpQueue => {
                self.next_up_queue_open = false;
                Task::none()
            }
            Message::NextUpPlayAt(queue_idx) => {
                if let Some(idx) = self.state.take_next_up_at(queue_idx) {
                    self.play_track_at(idx, true, true);
                }
                if self.state.next_up_queue.is_empty() {
                    self.next_up_queue_open = false;
                }
                Task::none()
            }
            Message::NextUpRemoveAt(queue_idx) => {
                self.state.remove_next_up_at(queue_idx);
                if self.state.next_up_queue.is_empty() {
                    self.next_up_queue_open = false;
                }
                Task::none()
            }
            Message::NextUpClear => {
                self.state.clear_next_up();
                self.next_up_queue_open = false;
                Task::none()
            }
            Message::CyclePlayMode => {
                self.state.mode = self.state.mode.next_mode();
                storage::save_state_async(self.state.to_persisted());
                Task::none()
            }
            Message::ToggleMute => {
                if self.state.volume <= 0.001 {
                    let restore = if self.state.pre_mute_volume > 0.001 {
                        self.state.pre_mute_volume
                    } else {
                        0.7
                    };
                    self.state.volume = restore.clamp(0.0, 1.0);
                } else {
                    self.state.pre_mute_volume = self.state.volume;
                    self.state.volume = 0.0;
                }
                self.audio.set_volume(self.state.volume);
                self.preview_audio.set_volume(self.state.volume);
                storage::save_state_async(self.state.to_persisted());
                Task::none()
            }
            Message::VolumeChanged(v, dragging) => {
                self.volume_dragging = dragging;
                let clamped = v.clamp(0.0, 1.0);
                if clamped > 0.001 {
                    self.state.pre_mute_volume = clamped;
                }
                self.state.volume = clamped;
                self.audio.set_volume(self.state.volume);
                self.preview_audio.set_volume(self.state.volume);
                if !dragging {
                    storage::save_state_async(self.state.to_persisted());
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
                    * crate::ui::views::lyrics_panel::LYRIC_LINE_HEIGHT;
                self.lyric_scroll_y = (self.lyric_scroll_y + dy).clamp(0.0, max_y);
                self.lyric_anim_started = None;
                self.lyric_manual_scroll_until = Some(Instant::now() + Duration::from_secs(3));
                Task::none()
            }
            Message::SettingsSelectTab(tab) => {
                self.settings_tab = tab;
                self.font_picker_open = false;
                self.eq_saving_preset = false;
                self.eq_preset_error = None;
                if tab != SettingsTab::Shortcuts {
                    self.cancel_shortcut_recording();
                }
                if tab == SettingsTab::DefaultApps {
                    self.default_apps_status = default_apps::get_default_app_status();
                } else if tab == SettingsTab::General {
                    return self.maybe_load_system_fonts();
                }
                Task::none()
            }
            Message::SettingsBack => self.exit_settings_view(),
            Message::SettingsSetTheme(mode) => {
                let prev_dark = self.effective_is_dark();
                self.state.theme = mode.to_string();
                let new_dark = match mode {
                    "dark" => true,
                    "light" => false,
                    _ => self.system_dark,
                };
                if self.appearance_window.is_some() {
                    let same_bound = self.state.appearance.active_profile_id(prev_dark)
                        == self.state.appearance.active_profile_id(new_dark);
                    self.appearance_preview_base = Some(AppearanceBase::from_is_dark(new_dark));
                    if !same_bound || !self.is_appearance_draft_dirty() {
                        self.appearance_draft =
                            self.state.appearance.active_profile(new_dark).cloned();
                        self.appearance_bg_debounce = None;
                        self.clear_studio_naming();
                    }
                }
                self.refresh_visuals();
                if self.appearance_window.is_some() {
                    if let Some(slot) = self.appearance_selected_slot {
                        self.sync_studio_picker_to_slot(slot);
                    }
                }
                storage::save_state_async(self.state.to_persisted());
                self.sync_appearance_background()
            }
            Message::SettingsSelectFont(family) => {
                let normalized = family.map(|s| s.trim().to_string()).filter(|s| {
                    !s.is_empty() && !s.eq_ignore_ascii_case(crate::ui::theme::DEFAULT_FONT_FAMILY)
                });
                self.state.font_family = normalized.clone();
                crate::ui::theme::set_active_font(normalized.as_deref());
                self.push_desktop_lyrics_snapshot();
                storage::save_state_async(self.state.to_persisted());
                Task::none()
            }
            Message::SettingsUiFontScaleChanged(pct) => {
                let normalized = crate::models::normalize_ui_font_scale(pct);
                self.state.ui_font_scale = normalized;
                crate::ui::theme::set_active_font_scale(normalized);
                Task::none()
            }
            Message::SettingsUiFontScaleReleased => {
                storage::save_state_async(self.state.to_persisted());
                Task::none()
            }
            Message::SettingsUiFontScaleReset => {
                self.state.ui_font_scale = crate::models::DEFAULT_UI_FONT_SCALE;
                crate::ui::theme::set_active_font_scale(self.state.ui_font_scale);
                storage::save_state_async(self.state.to_persisted());
                Task::none()
            }
            Message::SettingsOpenFontPicker => {
                self.font_picker_open = true;
                self.font_search.clear();
                self.rebuild_filtered_fonts_cache();
                Task::batch([
                    self.maybe_load_system_fonts(),
                    text_input::focus(font_search_input_id()),
                ])
            }
            Message::SettingsCloseFontPicker => {
                self.font_picker_open = false;
                Task::none()
            }
            Message::SettingsFontSearchInput(q) => {
                self.font_search = q;
                self.rebuild_filtered_fonts_cache();
                Task::none()
            }
            Message::SettingsSetCloseToTray(val) => {
                self.state.close_behavior = if val {
                    "tray".to_string()
                } else {
                    "exit".to_string()
                };
                storage::save_state_async(self.state.to_persisted());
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
                storage::save_state_async(self.state.to_persisted());
                Task::none()
            }
            Message::SettingsDesktopLyricsFontChanged(sz) => {
                self.state.desktop_lyrics_font_size =
                    crate::utils::marquee::normalize_desktop_lyrics_font_size(sz);
                self.push_desktop_lyrics_snapshot();
                Task::none()
            }
            Message::SettingsDesktopLyricsFontReleased => {
                storage::save_state_async(self.state.to_persisted());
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
                storage::save_state_async(self.state.to_persisted());
                let rescan_task = self.start_library_rescan();
                let lyric_task = self.trigger_lyric_index_rebuild();
                Task::batch([rescan_task, lyric_task])
            }
            Message::SettingsRescanMusic => {
                if self.scanning_library {
                    return Task::none();
                }
                let rescan_task = self.start_library_rescan();
                let lyric_task = self.trigger_lyric_index_rebuild();
                Task::batch([rescan_task, lyric_task])
            }
            Message::SettingsMusicScanFinished(scan_res, exists_pairs) => {
                self.scanning_library = false;
                let mut exists_by_path: HashMap<String, bool> = exists_pairs
                    .into_iter()
                    .map(|(p, ok)| (p.to_lowercase(), ok))
                    .collect();
                for tr in &scan_res.tracks {
                    exists_by_path.insert(tr.path.to_lowercase(), true);
                }
                let newly_added = self.state.merge_imported_tracks(&[], scan_res.tracks);
                let aligned_exists: Vec<bool> = self
                    .state
                    .tracks
                    .iter()
                    .map(|t| {
                        exists_by_path
                            .get(&t.path.to_lowercase())
                            .copied()
                            .unwrap_or(true)
                    })
                    .collect();
                let (_, fallback) = self.state.apply_missing_files_mask(&aligned_exists, true);
                if let Some(next_idx) = fallback {
                    self.play_track_at(next_idx, false, true);
                }
                storage::save_state_async(self.state.to_persisted());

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
                storage::save_state_async(self.state.to_persisted());
                self.trigger_lyric_index_rebuild()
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
                storage::save_state_async(self.state.to_persisted());
                self.trigger_lyric_index_rebuild()
            }
            Message::SettingsRemoveLyricFolder(folder) => {
                self.state
                    .lyric_folders
                    .retain(|f| !f.eq_ignore_ascii_case(&folder));
                storage::save_state_async(self.state.to_persisted());
                self.trigger_lyric_index_rebuild()
            }
            Message::SettingsRescanLyrics => self.trigger_lyric_index_rebuild(),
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
                    storage::save_state_async(self.state.to_persisted());
                } else {
                    self.clear_confirm_until = Some(now + Duration::from_secs(3));
                }
                Task::none()
            }
            Message::SettingsToggleEqBypass => {
                self.state.eq.enabled = !self.state.eq.enabled;
                self.audio
                    .update_eq(self.state.eq.enabled, &self.state.eq.gains);
                self.preview_audio
                    .update_eq(self.state.eq.enabled, &self.state.eq.gains);
                storage::save_state_async(self.state.to_persisted());
                Task::none()
            }
            Message::SettingsApplyEqPreset(id) => {
                if self.state.apply_eq_preset(&id) {
                    self.audio
                        .update_eq(self.state.eq.enabled, &self.state.eq.gains);
                    self.preview_audio
                        .update_eq(self.state.eq.enabled, &self.state.eq.gains);
                    storage::save_state_async(self.state.to_persisted());
                }
                Task::none()
            }
            Message::SettingsDeleteEqPreset(id) => {
                self.state.delete_eq_preset(&id);
                storage::save_state_async(self.state.to_persisted());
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
                    storage::save_state_async(self.state.to_persisted());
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
                self.preview_audio
                    .update_eq(self.state.eq.enabled, &self.state.eq.gains);
                if !dragging {
                    storage::save_state_async(self.state.to_persisted());
                }
                Task::none()
            }
            Message::SettingsEqResetFlat => {
                self.state.reset_eq();
                self.audio
                    .update_eq(self.state.eq.enabled, &self.state.eq.gains);
                self.preview_audio
                    .update_eq(self.state.eq.enabled, &self.state.eq.gains);
                storage::save_state_async(self.state.to_persisted());
                Task::none()
            }
            Message::SettingsToggleGlobalHotkeys => {
                self.state.shortcuts.global_enabled = !self.state.shortcuts.global_enabled;
                self.hotkeys.apply_settings(&self.state.shortcuts);
                storage::save_state_async(self.state.to_persisted());
                Task::none()
            }
            Message::SettingsToggleMediaKeys => {
                self.state.shortcuts.media_keys_enabled = !self.state.shortcuts.media_keys_enabled;
                self.hotkeys.apply_settings(&self.state.shortcuts);
                self.sync_smtc();
                storage::save_state_async(self.state.to_persisted());
                Task::none()
            }
            Message::SettingsStartRecordShortcut(action, scope) => {
                if scope == ShortcutScope::Local && !action.supports_local() {
                    return Task::none();
                }
                if self.recording_shortcut == Some((action, scope)) {
                    self.cancel_shortcut_recording();
                } else {
                    self.recording_shortcut = Some((action, scope));
                    self.hotkeys.set_suspended(true);
                }
                Task::none()
            }
            Message::SettingsClearShortcut(action, scope) => {
                if self.recording_shortcut == Some((action, scope)) {
                    self.cancel_shortcut_recording();
                }
                self.state.shortcuts.set(action, scope, None);
                if scope == ShortcutScope::Global {
                    self.failed_global_hotkeys.remove(&action);
                    self.hotkeys.apply_settings(&self.state.shortcuts);
                }
                storage::save_state_async(self.state.to_persisted());
                Task::none()
            }
            Message::SettingsResetShortcuts => {
                self.cancel_shortcut_recording();
                self.state.shortcuts = ShortcutSettings::default();
                self.failed_global_hotkeys.clear();
                self.hotkeys.apply_settings(&self.state.shortcuts);
                self.sync_smtc();
                storage::save_state_async(self.state.to_persisted());
                Task::none()
            }
            Message::SettingsSetLanguage(lang) => {
                self.state.language = lang.to_string();
                self.refresh_visuals();
                storage::save_state_async(self.state.to_persisted());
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
                    // 禁用插件时停止其发起的应用内试听
                    self.stop_preview_for_plugin(&plugin_id);
                    // 在线搜索提供者被禁用时关闭在线结果面板
                    if self
                        .online_search
                        .as_ref()
                        .is_some_and(|p| p.plugin_id == plugin_id)
                    {
                        self.close_online_search();
                    }
                    // 禁用插件时取消其进行中的在线动作或普通槽位前台请求
                    if self
                        .search_action_in_flight
                        .as_ref()
                        .is_some_and(|c| c.plugin_id == plugin_id)
                        || self.active_plugin_id.as_deref() == Some(plugin_id.as_str())
                    {
                        self.cancel_active_plugin_request();
                    }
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
                self.refresh_visuals();
                self.push_desktop_lyrics_snapshot();
                storage::save_state_async(self.state.to_persisted());
                Task::none()
            }
            Message::SettingsPluginConfigChanged(plugin_id, key, value) => {
                self.state
                    .plugins
                    .configs
                    .entry(plugin_id)
                    .or_default()
                    .insert(key, value);
                storage::save_state_async(self.state.to_persisted());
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
                storage::save_state_async(self.state.to_persisted());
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
                // 覆盖安装/重载该插件时停止其发起的应用内试听
                self.stop_preview_for_plugin(&info.plugin_id);
                if self
                    .search_action_in_flight
                    .as_ref()
                    .is_some_and(|c| c.plugin_id == info.plugin_id)
                {
                    self.cancel_active_plugin_request();
                }
                // 重载插件可能改变在线搜索提供者：关闭在线面板并停其试听
                self.close_online_search();
                self.plugin_packs = plugins::scan_plugins();
                self.refresh_visuals();
                self.push_desktop_lyrics_snapshot();
                let lang = resolve_language(&self.state.language).code();
                let pname = info.plugin_name.resolve(lang);
                let msg = if info.upgraded {
                    self.texts.plugin_upgraded(pname)
                } else {
                    self.texts.plugin_installed(pname)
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
                // 卸载插件时停止其发起的应用内试听
                self.stop_preview_for_plugin(&plugin_id);
                if self
                    .online_search
                    .as_ref()
                    .is_some_and(|p| p.plugin_id == plugin_id)
                {
                    self.close_online_search();
                }
                if self
                    .search_action_in_flight
                    .as_ref()
                    .is_some_and(|c| c.plugin_id == plugin_id)
                    || self.active_plugin_id.as_deref() == Some(plugin_id.as_str())
                {
                    self.cancel_active_plugin_request();
                }

                let lang = resolve_language(&self.state.language).code();
                let display_name = self
                    .plugin_packs
                    .iter()
                    .find(|p| p.id == plugin_id)
                    .map(|p| p.manifest.name.resolve(lang).to_string())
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
                        self.preset_plugin_statuses.remove(&plugin_id);
                        self.preset_download_rxs.remove(&plugin_id);
                        self.preset_download_rxs.remove(&plugin_id);
                        self.plugin_packs = plugins::scan_plugins();
                        self.refresh_visuals();
                        self.push_desktop_lyrics_snapshot();
                        storage::save_state_async(self.state.to_persisted());
                        self.show_toast(self.texts.plugin_uninstalled(&display_name), "info");
                    }
                    Err(err) => {
                        self.show_toast(err, "error");
                    }
                }
                Task::none()
            }
            Message::OpenAppearanceStudio => {
                if let Some(id) = self.appearance_window {
                    if let Some(hwnd) = self.appearance_hwnd {
                        win::force_window_foreground(hwnd);
                    }
                    return window::gain_focus(id);
                }
                // 先同步原生窗口状态，拍下主窗口与界面布局快照并禁止临时缩放污染持久化
                self.sync_window_state_from_native();
                self.window_state_save_deadline = None;
                let native_placement = self.main_hwnd.and_then(win::backup_window_placement);
                self.appearance_session_snapshot = Some(AppearanceStudioSessionSnapshot {
                    persisted_window_size: self.state.window_size,
                    native_placement,
                    show_settings: self.show_settings,
                    settings_tab: self.settings_tab,
                    side_content: self.state.side_content,
                    main_is_lyrics: self.state.main_is_lyrics,
                    sidebar_collapsed: self.state.sidebar_collapsed,
                    full_lyrics_snapshot: self.state.full_lyrics_snapshot,
                });

                // 切换主窗口到状态 1：侧边栏为歌单、主区域为歌曲列表，便于同屏预览全部色槽
                self.show_settings = false;
                self.state.side_content = SideContent::Playlists;
                self.state.main_is_lyrics = false;
                self.state.sidebar_collapsed = false;
                self.state.full_lyrics_snapshot = None;
                self.recording_shortcut = None;
                self.eq_saving_preset = false;
                self.font_picker_open = false;

                let mut studio_pos = window::Position::Centered;
                let mut studio_size = Size::new(400.0, 640.0);
                self.appearance_pending_studio_rect = None;
                if let Some(main_hwnd) = self.main_hwnd {
                    if let Some((ml, mt, mr, mb, scale)) = win::get_window_rect_and_scale(main_hwnd)
                    {
                        let (work, _) =
                            win::tray::monitor_work_area_at((ml + mr) / 2, (mt + mb) / 2);
                        let (pref_w, pref_h) = if native_placement.is_some_and(|b| b.is_maximized) {
                            let s = self.state.window_size.sanitized();
                            (
                                (s.width as f32 * scale).round() as i32,
                                (s.height as f32 * scale).round() as i32,
                            )
                        } else {
                            ((mr - ml).max(1), (mb - mt).max(1))
                        };
                        let layout = win::compute_side_by_side_layout(
                            pref_w,
                            pref_h,
                            (crate::models::MIN_WINDOW_WIDTH as f32 * scale).round() as i32,
                            (crate::models::MIN_WINDOW_HEIGHT as f32 * scale).round() as i32,
                            (400.0 * scale).round() as i32,
                            (640.0 * scale).round() as i32,
                            (360.0 * scale).round() as i32,
                            (480.0 * scale).round() as i32,
                            (12.0 * scale).round() as i32,
                            work,
                        );
                        win::set_window_normal_rect(
                            main_hwnd,
                            layout.main_x,
                            layout.main_y,
                            layout.main_w,
                            layout.main_h,
                        );
                        self.is_maximized = false;
                        self.window_size =
                            Size::new(layout.main_w as f32 / scale, layout.main_h as f32 / scale);
                        self.appearance_pending_studio_rect = Some((
                            layout.studio_x,
                            layout.studio_y,
                            layout.studio_w,
                            layout.studio_h,
                        ));
                        studio_size = Size::new(
                            layout.studio_w as f32 / scale,
                            layout.studio_h as f32 / scale,
                        );
                        studio_pos = window::Position::Specific(iced::Point::new(
                            layout.studio_x as f32 / scale,
                            layout.studio_y as f32 / scale,
                        ));
                    }
                }
                self.sync_panel_targets(false);
                self.sync_search_target(false);

                let is_dark = self.effective_is_dark();
                let base = AppearanceBase::from_is_dark(is_dark);
                self.appearance_preview_base = Some(base);
                self.appearance_draft = self.state.appearance.active_profile(is_dark).cloned();
                self.appearance_selected_slot = None;
                self.appearance_bg_debounce = None;
                self.clear_studio_naming();
                let (id, open_task) = window::open(window::Settings {
                    size: studio_size,
                    min_size: Some(Size::new(360.0, 480.0)),
                    position: studio_pos,
                    resizable: true,
                    decorations: false,
                    exit_on_close_request: false,
                    ..Default::default()
                });
                self.appearance_window = Some(id);
                let scroll_task = self.restore_song_scroll_task();
                Task::batch([open_task.map(Message::AppearanceWindowOpened), scroll_task])
            }
            Message::AppearanceWindowOpened(id) => {
                self.appearance_window = Some(id);
                self.focused_window = Some(id);
                window::run_with_handle(id, |handle| {
                    use raw_window_handle::RawWindowHandle;
                    if let RawWindowHandle::Win32(win32) = handle.as_raw() {
                        let hwnd = win32.hwnd.get();
                        win::apply_window_icon(hwnd);
                        win::apply_win11_rounded_corners(hwnd);
                        win::enable_studio_window_ime(hwnd);
                        win::force_window_foreground(hwnd);
                        Some(hwnd)
                    } else {
                        None
                    }
                })
                .map(Message::AppearanceWindowHwndReady)
            }
            Message::AppearanceWindowHwndReady(hwnd) => {
                self.appearance_hwnd = hwnd;
                if let (Some(h), Some((sx, sy, sw, sh))) =
                    (hwnd, self.appearance_pending_studio_rect.take())
                {
                    win::set_window_rect(h, sx, sy, sw, sh);
                }
                Task::none()
            }
            Message::AppearanceDragWindow => {
                if let Some(id) = self.appearance_window {
                    return window::drag(id);
                }
                Task::none()
            }
            Message::CloseAppearanceStudio => {
                if let Some(id) = self.appearance_window {
                    return self.close_appearance_studio_window(id);
                }
                Task::none()
            }
            Message::AppearanceSelectProfile(profile_id) => {
                let is_dark = self.effective_is_dark();
                self.state
                    .appearance
                    .set_active_profile_id(is_dark, profile_id);
                self.appearance_draft = self.state.appearance.active_profile(is_dark).cloned();
                self.appearance_bg_debounce = None;
                self.clear_studio_naming();
                self.refresh_visuals();
                if let Some(slot) = self.appearance_selected_slot {
                    self.sync_studio_picker_to_slot(slot);
                }
                storage::save_state_async(self.state.to_persisted());
                self.sync_appearance_background()
            }
            Message::AppearanceSwitchPreviewBase(base) => {
                let prev_dark = self.effective_is_dark();
                let new_dark = base.is_dark();
                let same_bound = self.state.appearance.active_profile_id(prev_dark)
                    == self.state.appearance.active_profile_id(new_dark);
                self.appearance_preview_base = Some(base);
                if !same_bound || !self.is_appearance_draft_dirty() {
                    self.appearance_draft = self.state.appearance.active_profile(new_dark).cloned();
                    self.appearance_bg_debounce = None;
                }
                self.clear_studio_naming();
                self.refresh_visuals();
                if let Some(slot) = self.appearance_selected_slot {
                    self.sync_studio_picker_to_slot(slot);
                }
                self.sync_appearance_background()
            }
            Message::AppearanceSaveProfile => {
                if !self.is_appearance_draft_dirty() {
                    return Task::none();
                }
                let is_dark = self.studio_base().is_dark();
                let Some(id) = self
                    .state
                    .appearance
                    .active_profile_id(is_dark)
                    .map(str::to_string)
                else {
                    return Task::none();
                };
                // 内置预置方案只读，仅允许另存为，禁止直接保存覆写
                if crate::models::is_builtin_preset_id(&id) {
                    return Task::none();
                }
                if let Some(mut draft) = self.appearance_draft.clone() {
                    if let Err(err) =
                        appearance::materialize_profile_backgrounds_for_active(&mut draft, is_dark)
                    {
                        self.show_toast(
                            format!("{}: {err}", self.texts.appearance_bg_save_failed),
                            "error",
                        );
                        return Task::none();
                    }
                    if let Some(prof) = self.state.appearance.find_profile_mut(&id) {
                        prof.dark = draft.dark;
                        prof.light = draft.light;
                        self.appearance_draft = Some(prof.clone());
                    }
                    appearance::gc_unused_backgrounds(&self.state.appearance.profiles);
                    self.appearance_bg_debounce = None;
                    self.refresh_visuals();
                    storage::save_state_async(self.state.to_persisted());
                    self.show_toast(self.texts.appearance_save_ok.to_string(), "success");
                    return self.sync_appearance_background();
                }
                Task::none()
            }
            Message::AppearanceStartSaveAs => self.start_studio_save_as(),
            Message::AppearanceStartRename => {
                let is_dark = self.studio_base().is_dark();
                if let Some(prof) = self.state.appearance.active_profile(is_dark) {
                    if crate::models::is_builtin_preset_id(&prof.id) {
                        return Task::none();
                    }
                    let id = prof.id.clone();
                    let name = prof.name.clone();
                    self.appearance_naming_mode = Some(AppearanceNamingMode::Renaming(id));
                    self.appearance_name_input = name;
                    self.appearance_name_error = None;
                    return text_input::focus(studio_profile_name_input_id());
                }
                Task::none()
            }
            Message::AppearanceNameInput(v) => {
                self.appearance_name_input = v;
                self.appearance_name_error = None;
                Task::none()
            }
            Message::AppearanceNameConfirm => self.confirm_studio_naming(),
            Message::AppearanceNameCancel => {
                self.clear_studio_naming();
                Task::none()
            }
            Message::AppearanceDeleteProfile => {
                let is_dark = self.studio_base().is_dark();
                if let Some(id) = self
                    .state
                    .appearance
                    .active_profile_id(is_dark)
                    .map(str::to_string)
                {
                    if crate::models::is_builtin_preset_id(&id) {
                        return Task::none();
                    }
                    self.state.appearance.profiles.retain(|p| p.id != id);
                    self.state.appearance.normalize();
                    appearance::gc_unused_backgrounds(&self.state.appearance.profiles);
                    self.appearance_draft = None;
                    self.appearance_bg_debounce = None;
                    self.clear_studio_naming();
                    self.refresh_visuals();
                    if let Some(slot) = self.appearance_selected_slot {
                        self.sync_studio_picker_to_slot(slot);
                    }
                    storage::save_state_async(self.state.to_persisted());
                    return self.sync_appearance_background();
                }
                Task::none()
            }
            Message::AppearanceResetCurrentProfile => {
                // 丢弃未保存草稿，恢复为当前深/浅轨上次保存的方案（或内置默认）
                let is_dark = self.studio_base().is_dark();
                self.appearance_draft = self.state.appearance.active_profile(is_dark).cloned();
                self.appearance_bg_debounce = None;
                self.clear_studio_naming();
                self.refresh_visuals();
                if let Some(slot) = self.appearance_selected_slot {
                    self.sync_studio_picker_to_slot(slot);
                }
                self.sync_appearance_background()
            }
            Message::AppearanceSetBgMode(mode) => {
                let is_dark = self.studio_base().is_dark();
                self.ensure_studio_draft_mut()
                    .variant_mut(is_dark)
                    .background
                    .mode = mode;
                self.refresh_visuals();
                self.sync_appearance_background()
            }
            Message::AppearancePickBgImage => Task::perform(
                async move {
                    rfd::AsyncFileDialog::new()
                        .add_filter("Image", &["png", "jpg", "jpeg", "webp", "bmp"])
                        .pick_file()
                        .await
                        .map(|h| h.path().to_string_lossy().to_string())
                },
                Message::AppearanceBgImagePicked,
            ),
            Message::AppearanceBgImagePicked(Some(path)) => {
                let is_dark = self.studio_base().is_dark();
                let bg = &mut self
                    .ensure_studio_draft_mut()
                    .variant_mut(is_dark)
                    .background;
                bg.mode = BackgroundMode::Image;
                bg.image_path = Some(path);
                self.refresh_visuals();
                self.sync_appearance_background()
            }
            Message::AppearanceBgImagePicked(None) => Task::none(),
            Message::AppearanceRefreshWallpaper => {
                self.active_bg_handle = None;
                self.cached_wallpaper_sig = None;
                self.sync_appearance_background()
            }
            Message::AppearanceBgBlurChanged(blur) => {
                let is_dark = self.studio_base().is_dark();
                self.ensure_studio_draft_mut()
                    .variant_mut(is_dark)
                    .background
                    .blur = blur.clamp(0.0, 40.0);
                self.appearance_bg_debounce = Some(Instant::now() + Duration::from_millis(120));
                Task::none()
            }
            Message::AppearanceBgBlurReleased => {
                self.appearance_bg_debounce = None;
                self.sync_appearance_background()
            }
            Message::AppearanceBgScrimChanged(scrim) => {
                let is_dark = self.studio_base().is_dark();
                self.ensure_studio_draft_mut()
                    .variant_mut(is_dark)
                    .background
                    .scrim = scrim.clamp(0.0, 0.85);
                self.appearance_bg_debounce = Some(Instant::now() + Duration::from_millis(120));
                Task::none()
            }
            Message::AppearanceBgScrimReleased => {
                self.appearance_bg_debounce = None;
                self.sync_appearance_background()
            }
            Message::AppearancePanelOpacityChanged(op) => {
                let is_dark = self.studio_base().is_dark();
                self.ensure_studio_draft_mut()
                    .variant_mut(is_dark)
                    .background
                    .panel_opacity = op.clamp(0.25, 1.0);
                self.palette = self.resolve_current_palette();
                self.cached_iced_theme = self.palette.to_iced_theme();
                Task::none()
            }
            Message::AppearancePanelOpacityReleased => Task::none(),
            Message::AppearanceBgReady(gen, key, source_path, handle) => {
                if gen == self.bg_load_gen {
                    self.active_bg_handle = handle.map(|h| appearance::LoadedBackground {
                        key,
                        handle: h,
                        source_path,
                    });
                }
                Task::none()
            }
            Message::AppearanceSelectColorSlot(slot) => {
                if self.appearance_selected_slot == Some(slot) {
                    return self.close_appearance_picker_window();
                }
                self.appearance_selected_slot = Some(slot);
                self.sync_studio_picker_to_slot(slot);
                self.open_or_move_appearance_picker(true)
            }
            Message::AppearancePickerWindowOpened(id) => {
                self.appearance_picker_window = Some(id);
                self.focused_window = Some(id);
                window::run_with_handle(id, |handle| {
                    use raw_window_handle::RawWindowHandle;
                    if let RawWindowHandle::Win32(win32) = handle.as_raw() {
                        let hwnd = win32.hwnd.get();
                        tray::apply_tool_window_style(hwnd);
                        win::apply_window_icon(hwnd);
                        win::apply_win11_rounded_corners(hwnd);
                        win::enable_mini_window_ime(hwnd);
                        Some(hwnd)
                    } else {
                        None
                    }
                })
                .map(Message::AppearancePickerWindowHwndReady)
            }
            Message::AppearancePickerWindowHwndReady(hwnd) => {
                self.appearance_picker_hwnd = hwnd;
                if let (Some(p_hwnd), Some(s_hwnd)) = (hwnd, self.appearance_hwnd) {
                    win::set_window_owner(p_hwnd, s_hwnd);
                }
                self.open_or_move_appearance_picker(false)
            }
            Message::AppearanceCloseColorPicker => self.close_appearance_picker_window(),
            Message::AppearanceMatchControlsToPrimary => {
                let is_dark = self.studio_base().is_dark();
                // 置为 None 始终保持与 bg_primary 自动同色派生，且后续修改主背景色也会联动
                self.ensure_studio_draft_mut()
                    .variant_mut(is_dark)
                    .colors
                    .set(ColorSlot::BgControls, None);
                self.refresh_visuals();
                if self.appearance_selected_slot == Some(ColorSlot::BgControls) {
                    self.sync_studio_picker_to_slot(ColorSlot::BgControls);
                }
                Task::none()
            }
            Message::AppearanceResetColorSlot(slot) => {
                // 复位为该色槽在已保存方案/预置/默认中的原色值，而非清空为内置默认紫
                let is_dark = self.studio_base().is_dark();
                let saved_hex = self
                    .state
                    .appearance
                    .active_profile(is_dark)
                    .and_then(|p| p.variant(is_dark).colors.get(slot))
                    .map(str::to_string);
                self.ensure_studio_draft_mut()
                    .variant_mut(is_dark)
                    .colors
                    .set(slot, saved_hex);
                self.refresh_visuals();
                if self.appearance_selected_slot == Some(slot) {
                    self.sync_studio_picker_to_slot(slot);
                }
                Task::none()
            }
            Message::AppearanceToggleAdvanced => {
                self.appearance_advanced_open = !self.appearance_advanced_open;
                Task::none()
            }
            Message::AppearanceColorSvChanged(s, v, dragging) => {
                self.appearance_picker_dragging_sv = dragging;
                let (h, _, _) = self.appearance_picker_hsv;
                self.appearance_picker_hsv = (h, s.clamp(0.0, 1.0), v.clamp(0.0, 1.0));
                let rgb_hex = crate::ui::widgets::color_picker::hsv_to_hex(
                    self.appearance_picker_hsv.0,
                    self.appearance_picker_hsv.1,
                    self.appearance_picker_hsv.2,
                );
                let hex = self.merge_picker_alpha(rgb_hex);
                self.appearance_picker_hex = hex.clone();
                self.apply_studio_slot_color(hex, !dragging);
                Task::none()
            }
            Message::AppearanceColorHueChanged(h, dragging) => {
                self.appearance_picker_dragging_hue = dragging;
                let (_, s, v) = self.appearance_picker_hsv;
                self.appearance_picker_hsv = (h.rem_euclid(360.0), s, v);
                let rgb_hex = crate::ui::widgets::color_picker::hsv_to_hex(
                    self.appearance_picker_hsv.0,
                    self.appearance_picker_hsv.1,
                    self.appearance_picker_hsv.2,
                );
                let hex = self.merge_picker_alpha(rgb_hex);
                self.appearance_picker_hex = hex.clone();
                self.apply_studio_slot_color(hex, !dragging);
                Task::none()
            }
            Message::AppearanceColorHexInput(raw) => {
                self.apply_studio_hex_text(&raw, false);
                Task::none()
            }
            Message::AppearanceColorHexSubmit => {
                let raw = self.appearance_picker_hex.clone();
                self.apply_studio_hex_text(&raw, true);
                Task::none()
            }
            Message::AppearanceColorPresetAccent(hex) => {
                self.appearance_picker_hsv = crate::ui::widgets::color_picker::hex_to_hsv(&hex);
                self.appearance_picker_hex = hex.clone();
                self.apply_studio_slot_color(hex, true);
                Task::none()
            }
            Message::AppearanceExportJson => {
                let prof = self
                    .active_appearance_profile()
                    .cloned()
                    .unwrap_or_else(|| self.make_default_studio_draft());
                let file_name = format!(
                    "{}.json",
                    prof.name
                        .replace(['\\', '/', ':', '*', '?', '"', '<', '>', '|'], "_")
                );
                let payload = AppearanceExportFile::from_profile(prof);
                let json = serde_json::to_string_pretty(&payload).unwrap_or_default();
                Task::perform(
                    async move {
                        let handle = rfd::AsyncFileDialog::new()
                            .set_file_name(&file_name)
                            .add_filter("Appearance JSON", &["json"])
                            .save_file()
                            .await?;
                        Some(std::fs::write(handle.path(), json).map_err(|e| e.to_string()))
                    },
                    Message::AppearanceExportDone,
                )
            }
            Message::AppearanceExportDone(Some(Ok(()))) => {
                self.show_toast(self.texts.appearance_export_ok.to_string(), "success");
                Task::none()
            }
            Message::AppearanceExportDone(Some(Err(err))) => {
                self.show_toast(
                    format!("{}: {err}", self.texts.appearance_export_failed),
                    "error",
                );
                Task::none()
            }
            Message::AppearanceExportDone(None) => Task::none(),
            Message::AppearanceImportJson => Task::perform(
                async move {
                    let handle = rfd::AsyncFileDialog::new()
                        .add_filter("Appearance JSON", &["json"])
                        .pick_file()
                        .await?;
                    Some(std::fs::read_to_string(handle.path()).map_err(|e| e.to_string()))
                },
                Message::AppearanceImportLoaded,
            ),
            Message::AppearanceImportLoaded(Some(Ok(raw))) => {
                if self.state.appearance.profiles.len() >= crate::models::MAX_APPEARANCE_PROFILES {
                    self.show_toast(self.texts.appearance_profile_limit.to_string(), "error");
                    return Task::none();
                }
                let Ok(mut file) = serde_json::from_str::<AppearanceExportFile>(&raw) else {
                    self.show_toast(self.texts.appearance_import_failed.to_string(), "error");
                    return Task::none();
                };
                if file.validate().is_err() {
                    self.show_toast(self.texts.appearance_import_failed.to_string(), "error");
                    return Task::none();
                }
                let mut prof = file.profile;
                if let Ok(bg_dir) = storage::appearance_backgrounds_dir() {
                    for variant in [&mut prof.dark, &mut prof.light] {
                        if variant.background.mode == BackgroundMode::Image {
                            let res = variant.background.image_path.clone().and_then(|raw| {
                                let p = std::path::Path::new(&raw);
                                p.is_file().then(|| {
                                    appearance::materialize_background_image_in(p, &bg_dir)
                                })
                            });
                            variant.background.image_path = match res {
                                Some(Ok(managed)) => Some(managed.to_string_lossy().to_string()),
                                _ => None,
                            };
                        } else {
                            variant.background.image_path = None;
                        }
                    }
                } else {
                    prof.dark.background.image_path = None;
                    prof.light.background.image_path = None;
                }
                appearance::gc_unused_backgrounds(&self.state.appearance.profiles);
                prof.id = crate::models::create_profile_id();
                if self.state.appearance.is_name_taken(&prof.name, None) {
                    prof.name = self.state.appearance.unique_profile_name(&prof.name);
                }
                let id = prof.id.clone();
                let is_dark = self.studio_base().is_dark();
                self.appearance_draft = Some(prof.clone());
                self.state.appearance.profiles.push(prof);
                self.state
                    .appearance
                    .set_active_profile_id(is_dark, Some(id));
                self.appearance_bg_debounce = None;
                self.refresh_visuals();
                if let Some(slot) = self.appearance_selected_slot {
                    self.sync_studio_picker_to_slot(slot);
                }
                storage::save_state_async(self.state.to_persisted());
                self.show_toast(self.texts.appearance_import_ok.to_string(), "success");
                self.sync_appearance_background()
            }
            Message::AppearanceImportLoaded(Some(Err(_))) => {
                self.show_toast(self.texts.appearance_import_failed.to_string(), "error");
                Task::none()
            }
            Message::AppearanceImportLoaded(None) => Task::none(),
            Message::AppearanceScrolled => {
                self.appearance_scroll_last = Some(Instant::now());
                Task::none()
            }
            Message::SettingsInstallPresetPlugin(plugin_id) => {
                if matches!(
                    self.preset_plugin_statuses.get(&plugin_id),
                    Some(PresetPluginUiStatus::Checking | PresetPluginUiStatus::Installing { .. })
                ) {
                    return Task::none();
                }
                // 若此前检查更新已缓存可下载版本，直接进入流式下载安装
                if let Some(PresetPluginUiStatus::UpdateAvailable(info)) =
                    self.preset_plugin_statuses.get(&plugin_id).cloned()
                {
                    self.start_preset_plugin_download(plugin_id, info);
                    return Task::none();
                }
                let Some(preset) = plugins::find_preset_plugin(&plugin_id) else {
                    return Task::none();
                };
                self.preset_plugin_statuses
                    .insert(plugin_id.clone(), PresetPluginUiStatus::Checking);
                let owner = preset.repo_owner;
                let repo = preset.repo_name;
                let tpl = preset.asset_template;
                let pid = plugin_id.clone();
                Task::perform(
                    async move {
                        tokio::task::spawn_blocking(move || {
                            updater::check_plugin_release(owner, repo, tpl, None)
                        })
                        .await
                        .unwrap_or_else(|e| Err(format!("获取插件版本失败: {e}")))
                    },
                    move |result| Message::SettingsPresetPluginCheckDone {
                        plugin_id: pid.clone(),
                        auto_install: true,
                        result,
                    },
                )
            }
            Message::SettingsCheckPresetPluginUpdate(plugin_id) => {
                if matches!(
                    self.preset_plugin_statuses.get(&plugin_id),
                    Some(PresetPluginUiStatus::Checking | PresetPluginUiStatus::Installing { .. })
                ) {
                    return Task::none();
                }
                let Some(preset) = plugins::find_preset_plugin(&plugin_id) else {
                    return Task::none();
                };
                let installed_ver = self
                    .plugin_packs
                    .iter()
                    .find(|p| p.id == plugin_id)
                    .map(|p| p.manifest.version.clone());
                self.preset_plugin_statuses
                    .insert(plugin_id.clone(), PresetPluginUiStatus::Checking);
                let owner = preset.repo_owner;
                let repo = preset.repo_name;
                let tpl = preset.asset_template;
                let pid = plugin_id.clone();
                Task::perform(
                    async move {
                        tokio::task::spawn_blocking(move || {
                            updater::check_plugin_release(
                                owner,
                                repo,
                                tpl,
                                installed_ver.as_deref(),
                            )
                        })
                        .await
                        .unwrap_or_else(|e| Err(format!("检查插件更新失败: {e}")))
                    },
                    move |result| Message::SettingsPresetPluginCheckDone {
                        plugin_id: pid.clone(),
                        auto_install: false,
                        result,
                    },
                )
            }
            Message::SettingsPresetPluginCheckDone {
                plugin_id,
                auto_install,
                result,
            } => {
                match result {
                    Ok(UpdateCheckOutcome::UpdateAvailable(info)) => {
                        if auto_install {
                            self.start_preset_plugin_download(plugin_id, info);
                        } else {
                            self.preset_plugin_statuses
                                .insert(plugin_id, PresetPluginUiStatus::UpdateAvailable(info));
                        }
                    }
                    Ok(UpdateCheckOutcome::UpToDate { .. }) => {
                        self.preset_plugin_statuses
                            .insert(plugin_id, PresetPluginUiStatus::UpToDate);
                    }
                    Err(err) => {
                        self.preset_plugin_statuses
                            .insert(plugin_id, PresetPluginUiStatus::Idle);
                        self.show_toast(err, "error");
                    }
                }
                Task::none()
            }
            Message::SettingsPresetPluginArchiveInstalled { plugin_id, result } => {
                match result {
                    Ok(info) => {
                        // 预制插件覆盖安装/重载时停止其发起的应用内试听
                        self.stop_preview_for_plugin(&info.plugin_id);
                        if self
                            .search_action_in_flight
                            .as_ref()
                            .is_some_and(|c| c.plugin_id == info.plugin_id)
                        {
                            self.cancel_active_plugin_request();
                        }
                        self.close_online_search();
                        self.preset_plugin_statuses
                            .insert(plugin_id.clone(), PresetPluginUiStatus::UpToDate);
                        self.plugin_packs = plugins::scan_plugins();
                        // 首次点击「安装」预制插件后自动启用，免去用户再手动开关一次
                        if !info.upgraded
                            && !self
                                .state
                                .plugins
                                .enabled_ids
                                .iter()
                                .any(|id| id == &info.plugin_id)
                        {
                            self.state.plugins.enabled_ids.push(info.plugin_id.clone());
                            storage::save_state_async(self.state.to_persisted());
                            self.dispatch_plugin_hook(&info.plugin_id, PluginHook::OnEnable);
                        }
                        self.refresh_visuals();
                        self.push_desktop_lyrics_snapshot();
                        let lang = resolve_language(&self.state.language).code();
                        let pname = info.plugin_name.resolve(lang);
                        let msg = if info.upgraded {
                            self.texts.plugin_upgraded(pname)
                        } else {
                            self.texts.plugin_installed(pname)
                        };
                        self.show_toast(msg, "success");
                    }
                    Err(err) => {
                        self.preset_plugin_statuses
                            .insert(plugin_id, PresetPluginUiStatus::Idle);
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
                // 刷新即重载全部插件，停止当前应用内试听
                self.close_online_search();
                self.cancel_active_plugin_request();
                self.stop_preview_audio();
                self.plugin_packs = plugins::scan_plugins();
                self.refresh_visuals();
                self.push_desktop_lyrics_snapshot();
                Task::none()
            }
            Message::SettingsToggleAutoCheckUpdates => {
                self.state.auto_check_updates = !self.state.auto_check_updates;
                storage::save_state_async(self.state.to_persisted());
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
                            let lang = resolve_language(&self.state.language).code();
                            let pname = info.plugin_name.resolve(lang);
                            let msg = if info.upgraded {
                                self.texts.plugin_upgraded(pname)
                            } else {
                                self.texts.plugin_installed(pname)
                            };
                            last_ok_msg = Some(msg);
                        }
                        Err(err) => {
                            last_err = Some(err);
                        }
                    }
                }
                if any_ok {
                    self.close_online_search();
                    if self.search_action_in_flight.is_some() {
                        self.cancel_active_plugin_request();
                    }
                    self.plugin_packs = plugins::scan_plugins();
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
                let row_y =
                    36.0 + 6.0 + (row_idx as f32 * self.song_row_height()) - self.song_scroll_y;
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
                // 关闭发起试听的插件弹窗时，停止该插件的应用内试听
                if let Some(pid) = self.plugin_modal.as_ref().map(|m| m.plugin_id.clone()) {
                    self.stop_preview_for_plugin(&pid);
                }
                self.cancel_active_plugin_request();
                self.plugin_modal = None;
                Task::none()
            }
            Message::OnlineSearchSubmit => {
                self.trigger_online_search();
                Task::none()
            }
            Message::OnlineRowClicked(item_id) => {
                if self.online_search.as_ref().is_none_or(|p| p.is_busy()) {
                    return Task::none();
                }
                let now = Instant::now();
                let is_double = self
                    .last_online_click
                    .as_ref()
                    .is_some_and(|(prev_id, prev_t)| {
                        *prev_id == item_id
                            && now.duration_since(*prev_t) < Duration::from_millis(450)
                    });
                if is_double {
                    self.last_online_click = None;
                    self.dispatch_online_row_action(&item_id, "cache");
                } else {
                    self.last_online_click = Some((item_id, now));
                }
                Task::none()
            }
            Message::OnlineRowIconClicked(item_id) => {
                // 点图标 = 直接正式下载，清掉行单击记录避免与双击缓存判定互相干扰
                self.last_online_click = None;
                self.dispatch_online_row_action(&item_id, "download");
                self.search_focused = false;
                unfocus_all_inputs()
            }
            Message::OnlineRowEntered(item_id) => {
                if self.dragging_track_id.is_some() {
                    return Task::none();
                }
                let changed = self.hovered_online_item.as_deref() != Some(item_id.as_str());
                self.hovered_online_item = Some(item_id);
                if changed {
                    self.marquee_started_at = Some(Instant::now());
                }
                Task::none()
            }
            Message::OnlineRowExited(item_id) => {
                if self.hovered_online_item.as_deref() == Some(item_id.as_str()) {
                    self.hovered_online_item = None;
                    if self.hovered_track.is_none() {
                        self.marquee_started_at = None;
                    }
                }
                Task::none()
            }
            Message::PendingDownloadClicked(track_id) => {
                self.dispatch_pending_download_action(&track_id);
                Task::none()
            }
            Message::CloseOnlineSearch => {
                self.close_online_search();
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
                use crate::ui::widgets::splice_ime_at_focused_cursor;
                if let Some(ref mut modal) = self.plugin_modal {
                    if self.focused_window != self.main_window {
                        return Task::none();
                    }
                    if let Some(ref key) = modal.active_input_key {
                        let entry = modal.form.entry(key.clone()).or_default();
                        let pos = splice_ime_at_focused_cursor(entry, &committed);
                        return text_input::move_cursor_to(plugin_modal_input_id(key), pos);
                    }
                    return Task::none();
                } else if self.appearance_window.is_some()
                    && self.focused_window == self.appearance_window
                    && self.appearance_naming_mode.is_some()
                {
                    let pos =
                        splice_ime_at_focused_cursor(&mut self.appearance_name_input, &committed);
                    self.appearance_name_error = None;
                    return text_input::move_cursor_to(studio_profile_name_input_id(), pos);
                } else if self.appearance_picker_window.is_some()
                    && self.focused_window == self.appearance_picker_window
                    && self.appearance_selected_slot.is_some()
                {
                    let normalized_commit = committed.replace('＃', "#");
                    let mut buf = self.appearance_picker_hex.clone();
                    let pos = splice_ime_at_focused_cursor(&mut buf, &normalized_commit);
                    self.apply_studio_hex_text(&buf, false);
                    let clamped_pos = pos.min(self.appearance_picker_hex.chars().count());
                    return text_input::move_cursor_to(studio_hex_input_id(), clamped_pos);
                } else if self.font_picker_open {
                    let pos = splice_ime_at_focused_cursor(&mut self.font_search, &committed);
                    self.rebuild_filtered_fonts_cache();
                    return text_input::move_cursor_to(font_search_input_id(), pos);
                } else if self.eq_saving_preset {
                    let pos = splice_ime_at_focused_cursor(&mut self.eq_preset_name, &committed);
                    if self.eq_preset_name.chars().count() > 24 {
                        self.eq_preset_name = self.eq_preset_name.chars().take(24).collect();
                    }
                    self.eq_preset_error = None;
                    let clamped = pos.min(self.eq_preset_name.chars().count());
                    return text_input::move_cursor_to(eq_preset_input_id(), clamped);
                } else if self.renaming_track_id.is_some() {
                    let pos =
                        splice_ime_at_focused_cursor(&mut self.renaming_track_text, &committed);
                    self.renaming_track_error = None;
                    return text_input::move_cursor_to(rename_track_input_id(), pos);
                } else if self.creating_playlist {
                    let pos =
                        splice_ime_at_focused_cursor(&mut self.creating_playlist_name, &committed);
                    if self.creating_playlist_name.chars().count() > 40 {
                        self.creating_playlist_name =
                            self.creating_playlist_name.chars().take(40).collect();
                    }
                    self.creating_playlist_error = None;
                    let clamped = pos.min(self.creating_playlist_name.chars().count());
                    return text_input::move_cursor_to(create_playlist_input_id(), clamped);
                } else if self.editing_playlist_id.is_some() {
                    let pos =
                        splice_ime_at_focused_cursor(&mut self.editing_playlist_name, &committed);
                    if self.editing_playlist_name.chars().count() > 40 {
                        self.editing_playlist_name =
                            self.editing_playlist_name.chars().take(40).collect();
                    }
                    self.editing_playlist_error = None;
                    let clamped = pos.min(self.editing_playlist_name.chars().count());
                    return text_input::move_cursor_to(rename_playlist_input_id(), clamped);
                } else if self.menu_creating {
                    let pos = splice_ime_at_focused_cursor(&mut self.menu_create_name, &committed);
                    if self.menu_create_name.chars().count() > 40 {
                        self.menu_create_name = self.menu_create_name.chars().take(40).collect();
                    }
                    self.menu_create_error = None;
                    let clamped = pos.min(self.menu_create_name.chars().count());
                    return text_input::move_cursor_to(menu_create_playlist_input_id(), clamped);
                } else if self.search_focused && !self.show_settings {
                    let pos =
                        splice_ime_at_focused_cursor(&mut self.state.search_query, &committed);
                    if !self.search_expanded {
                        self.search_expanded = true;
                        self.sync_search_target(true);
                    }
                    self.song_scroll_y = 0.0;
                    // IME 上屏绕过 text_input on_input，搜索词变化时同样关闭在线面板
                    if self.online_search.as_ref().is_some_and(|p| {
                        online_search_query_changed(&p.query, &self.state.search_query)
                    }) {
                        self.close_online_search();
                    }
                    return Task::batch([
                        text_input::move_cursor_to(search_input_id(), pos),
                        scrollable::scroll_to(
                            song_list_scroll_id(),
                            scrollable::AbsoluteOffset { x: 0.0, y: 0.0 },
                        ),
                    ]);
                }
                Task::none()
            }
            Message::KeyPressed(key, modifiers) => {
                // 快捷键录入态拥有最高优先级：Esc 取消，其他组合键校验并写入绑定
                if let Some((action, scope)) = self.recording_shortcut {
                    if self.show_settings && self.settings_tab == SettingsTab::Shortcuts {
                        if key == Key::Named(Named::Escape) {
                            self.cancel_shortcut_recording();
                            return Task::none();
                        }
                        let Some(combo) = ShortcutCombo::from_iced_key(&key, modifiers) else {
                            return Task::none();
                        };
                        if scope == ShortcutScope::Global && !combo.is_valid_global() {
                            self.show_toast(
                                self.texts.shortcuts_global_need_modifier.to_string(),
                                "error",
                            );
                            return Task::none();
                        }
                        self.state
                            .shortcuts
                            .set(action, scope, Some(combo.format()));
                        self.recording_shortcut = None;
                        self.hotkeys.set_suspended(false);
                        self.hotkeys.apply_settings(&self.state.shortcuts);
                        storage::save_state_async(self.state.to_persisted());
                        return Task::none();
                    }
                    self.cancel_shortcut_recording();
                }
                // 屏蔽系统上下文菜单键与 Shift+F10
                if key == Key::Named(Named::ContextMenu)
                    || (modifiers.shift() && key == Key::Named(Named::F10))
                {
                    return Task::none();
                }
                // 固定保留纯 Ctrl+F（搜索）与纯 Ctrl+,（设置），不吞掉其他含 Ctrl 的自定义应用内快捷键
                if modifiers.command() && !modifiers.alt() && !modifiers.shift() {
                    match key.as_ref() {
                        Key::Character("f") | Key::Character("F") => {
                            if !self.show_settings && self.state.search_visible() {
                                return self.update(Message::FocusSearch);
                            }
                            return Task::none();
                        }
                        Key::Character(",") => {
                            return self.update(Message::ToggleSettings);
                        }
                        _ => {}
                    }
                }
                if key == Key::Named(Named::Escape) {
                    if self.appearance_picker_window.is_some() {
                        return self.close_appearance_picker_window();
                    } else if self.appearance_window.is_some()
                        && self.appearance_naming_mode.is_some()
                    {
                        self.clear_studio_naming();
                        return Task::none();
                    } else if self.lyrics_ctx_menu.is_some() {
                        return self.update(Message::CloseLyricsContextMenu);
                    } else if self.track_slot_menu.is_some() {
                        return self.update(Message::CloseTrackPluginMenu);
                    } else if self.plugin_modal.is_some() {
                        return self.update(Message::PluginModalClose);
                    } else if self.online_search.is_some() {
                        return self.update(Message::CloseOnlineSearch);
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
                    } else if self.font_picker_open {
                        return self.update(Message::SettingsCloseFontPicker);
                    } else if self.show_settings {
                        return self.exit_settings_view();
                    } else if self.search_focused || self.search_expanded {
                        self.search_focused = false;
                        if self.state.search_query.is_empty() {
                            self.search_expanded = false;
                            self.sync_search_target(true);
                        }
                    }
                    return Task::none();
                }
                // 在线面板失败态下，回车（搜索框未聚焦时）重试当前搜索
                if key == Key::Named(Named::Enter)
                    && !self.show_settings
                    && !self.search_focused
                    && self.plugin_modal.is_none()
                    && self
                        .online_search
                        .as_ref()
                        .is_some_and(|p| matches!(p.phase, OnlineSearchPhase::Error(_)))
                {
                    return self.update(Message::OnlineSearchSubmit);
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
                // 以下应用内快捷键仅在无文本输入框聚焦且非设置页时触发
                if !self.has_active_text_input() && !self.show_settings {
                    if let Some(raw_combo) = ShortcutCombo::from_iced_key(&key, modifiers) {
                        // 融合系统实时物理修饰键，防止切窗/聚焦瞬间 winit 修饰键为空把 Ctrl+Alt+M 误判为 M
                        let (lc, la, ls, lw) = win::live_modifier_bits();
                        let combo = raw_combo.with_live_modifiers(lc, la, ls, lw);
                        let now = Instant::now();
                        let suppressed = match self.suppress_local_key_until {
                            Some((ref sk, deadline)) if now < deadline => {
                                sk.is_none() || sk.as_deref() == Some(combo.key.as_str())
                            }
                            _ => {
                                self.suppress_local_key_until = None;
                                false
                            }
                        };
                        if !suppressed {
                            if let Some(action) = self.state.shortcuts.find_local_action(&combo) {
                                let is_list_scroll = combo.is_bare_vertical_arrow()
                                    && matches!(
                                        action,
                                        ShortcutAction::VolumeUp | ShortcutAction::VolumeDown
                                    )
                                    && matches!(
                                        self.hovered_panel,
                                        Some(PanelKind::Songs | PanelKind::Lyrics)
                                    );
                                if !is_list_scroll {
                                    return self.execute_shortcut_action(action);
                                }
                            }
                        }
                    }
                }
                Task::none()
            }
            Message::AnimationTick(now) => {
                self.anim_elapsed_secs = now
                    .saturating_duration_since(self.anim_started_at)
                    .as_secs_f32();
                let prev_songs_mounted = !self.show_settings && self.panel_anim.current[1] >= 2.0;
                self.panel_anim.tick(now, self.window_size.width);
                let now_songs_mounted = !self.show_settings && self.panel_anim.current[1] >= 2.0;
                self.search_anim.tick(now);
                self.handle_fade.tick(now);

                // 同步原生音频实时进度、巡检输出流健康并在自然播完时自动切歌
                if self.state.is_playing {
                    if self.audio.is_finished() {
                        if let Some(next_idx) = self.state.resolve_next_track() {
                            self.play_track_at(next_idx, true, true);
                        } else {
                            self.state.is_playing = false;
                            self.state.position = 0.0;
                            self.audio.stop();
                        }
                    } else {
                        self.audio
                            .poll_health(now, self.state.position, self.state.volume);
                        if !self.seeking {
                            if let Some(pos) = self.audio.current_position() {
                                self.state.position = pos;
                            }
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
                            self.lyric_scroll_target =
                                idx as f32 * crate::ui::views::lyrics_panel::LYRIC_LINE_HEIGHT;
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
                            let rh = self.song_row_height();
                            let content_h = self.cached_filtered_tracks.len() as f32 * rh + 12.0;
                            let max_scroll = (content_h - self.song_viewport_h).max(0.0);
                            let next_y = (self.song_scroll_y + delta).clamp(0.0, max_scroll);
                            if (next_y - self.song_scroll_y).abs() > 0.1 {
                                self.song_scroll_y = next_y;
                                self.song_last_scroll = Some(now);
                                let rel_y = (py - 36.0 - 6.0 + next_y).max(0.0);
                                let total = self.cached_filtered_tracks.len();
                                self.drop_target_slot =
                                    Some(((rel_y / rh).round() as usize).min(total));
                                return scrollable::scroll_to(
                                    song_list_scroll_id(),
                                    scrollable::AbsoluteOffset { x: 0.0, y: next_y },
                                );
                            }
                        }
                    }
                }
                if !prev_songs_mounted && now_songs_mounted {
                    return self.restore_song_scroll_task();
                }
                Task::none()
            }
            Message::BackgroundEventsTick(now) => {
                if win::take_titlebar_pressed() {
                    self.pending_restore_maximize = false;
                    self.search_focused = false;
                    if self.state.search_query.is_empty() && self.search_expanded {
                        self.search_expanded = false;
                        self.sync_search_target(true);
                    }
                }
                if let Some(deadline) = self.window_state_save_deadline {
                    if now >= deadline {
                        self.window_state_save_deadline = None;
                        self.sync_window_state_from_native();
                        storage::save_state_async(self.state.to_persisted());
                    }
                }
                let mut tasks = Vec::new();
                if let Some(deadline) = self.appearance_bg_debounce {
                    if now >= deadline {
                        self.appearance_bg_debounce = None;
                        tasks.push(self.sync_appearance_background());
                    }
                }
                // 应用内试听自然结束（或输出错误导致结束）后仅释放试听引擎，
                // 绝不触发主播放器自动下一首、不修改主进度、不写入 state.json
                if self.preview_plugin_id.is_some() && self.preview_audio.is_finished_or_failed() {
                    self.stop_preview_audio();
                }
                // 托盘常驻（主窗已关闭）播放期间：同步进度、自然播完自动切歌并推送桌面歌词
                if self.main_window.is_none() && self.state.is_playing {
                    if self.audio.is_finished() {
                        if let Some(next_idx) = self.state.resolve_next_track() {
                            self.play_track_at(next_idx, true, true);
                        } else {
                            self.state.is_playing = false;
                            self.sync_tray_and_taskbar(false);
                        }
                    } else {
                        self.audio
                            .poll_health(now, self.state.position, self.state.volume);
                        if !self.seeking {
                            if let Some(pos) = self.audio.current_position() {
                                self.state.position = pos;
                            }
                        }
                    }
                    self.push_desktop_lyrics_snapshot();
                }
                // 迷你窗失焦或鼠标离开托盘图标与迷你窗区域后自动收起（HWND 尚未就绪时暂不计离开）
                if self.mini_window.is_some() && self.mini_hwnd.is_some() {
                    let cursor_inside =
                        tray::is_cursor_near_mini_or_tray(self.mini_hwnd, self.tray_icon_rect);
                    if cursor_inside {
                        self.mini_hover_leave_deadline = None;
                    } else if self.mini_hover_leave_deadline.is_none() {
                        self.mini_hover_leave_deadline = Some(now + Duration::from_millis(320));
                    }
                    let unfocus_due = self
                        .mini_unfocus_deadline
                        .is_some_and(|d| now >= d && !cursor_inside);
                    let hover_due = self.mini_hover_leave_deadline.is_some_and(|d| now >= d);
                    if unfocus_due || hover_due {
                        if let Some(close_task) = self.close_mini_window() {
                            tasks.push(close_task);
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
                        TrayAppEvent::HoverShow { x, y, rect } => {
                            self.tray_icon_rect = Some(rect);
                            tasks.push(self.show_mini_window_at(x, y));
                        }
                        TrayAppEvent::HoverLeave => {
                            if self.mini_window.is_some()
                                && self.mini_hover_leave_deadline.is_none()
                            {
                                self.mini_hover_leave_deadline =
                                    Some(now + Duration::from_millis(320));
                            }
                        }
                        TrayAppEvent::OpenMain => {
                            if let Some(close_task) = self.close_mini_window() {
                                tasks.push(close_task);
                            }
                            tasks.push(self.open_or_focus_main_window());
                        }
                        TrayAppEvent::CloseMini => {
                            if let Some(close_task) = self.close_mini_window() {
                                tasks.push(close_task);
                            }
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
                                self.close_online_search();
                                self.stop_preview_audio();
                                self.abort_all_plugin_tasks();
                                tray::mark_quit_confirmed();
                                self.hotkeys.shutdown();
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
                // 处理系统全局热键、硬件媒体键与 Windows SMTC 事件
                let mut hk_events = Vec::new();
                while let Ok(ev) = self.hotkeys_rx.try_recv() {
                    hk_events.push(ev);
                }
                for ev in hk_events {
                    match ev {
                        HotkeyEvent::Action(action) => {
                            let now = Instant::now();
                            if action == ShortcutAction::ShowHideWindow {
                                // 切出/隐藏主窗瞬间屏蔽尾随单键误触发（如 Ctrl+Alt+M 残留的 M）
                                self.suppress_local_key_until =
                                    Some((None, now + Duration::from_millis(400)));
                            } else {
                                let key_opt = self
                                    .state
                                    .shortcuts
                                    .get(action, ShortcutScope::Global)
                                    .and_then(ShortcutCombo::parse)
                                    .map(|c| c.key);
                                self.suppress_local_key_until =
                                    Some((key_opt, now + Duration::from_millis(350)));
                            }
                            tasks.push(self.execute_shortcut_action(action));
                        }
                        HotkeyEvent::MediaPlay => {
                            if !self.state.is_playing {
                                tasks.push(self.update(Message::TogglePlay));
                            }
                        }
                        HotkeyEvent::MediaPause | HotkeyEvent::MediaStop => {
                            if self.state.is_playing {
                                self.pause_main_playback();
                            }
                        }
                        HotkeyEvent::MediaPlayPause => {
                            tasks.push(self.update(Message::TogglePlay));
                        }
                        HotkeyEvent::MediaNext => {
                            tasks.push(self.update(Message::PlayNextTrack));
                        }
                        HotkeyEvent::MediaPrev => {
                            tasks.push(self.update(Message::PlayPrev));
                        }
                        HotkeyEvent::RegistrationReport {
                            failed_global,
                            smtc_available,
                        } => {
                            self.failed_global_hotkeys = failed_global;
                            self.smtc_available = smtc_available;
                        }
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
                            storage::save_state_async(self.state.to_persisted());
                        }
                        DesktopLyricsEvent::ClosedByUser => {
                            self.state.desktop_lyrics_enabled = false;
                            self.state.desktop_lyrics_unlocked = false;
                            self.sync_tray_and_taskbar(false);
                            storage::save_state_async(self.state.to_persisted());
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
                            self.close_online_search();
                            self.stop_preview_audio();
                            self.abort_all_plugin_tasks();
                            match updater::launch_installer(&setup_path) {
                                Ok(()) => {
                                    tray::mark_quit_confirmed();
                                    self.hotkeys.shutdown();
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

                // 消费官方预制插件流式下载进度与完成事件
                let preset_ids: Vec<String> = self.preset_download_rxs.keys().cloned().collect();
                for pid in preset_ids {
                    let mut p_events = Vec::new();
                    let mut p_disconnected = false;
                    if let Some(rx) = self.preset_download_rxs.get(&pid) {
                        loop {
                            match rx.try_recv() {
                                Ok(ev) => p_events.push(ev),
                                Err(std::sync::mpsc::TryRecvError::Empty) => break,
                                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                                    p_disconnected = true;
                                    break;
                                }
                            }
                        }
                    }
                    for ev in p_events {
                        match ev {
                            DownloadEvent::Progress { downloaded, total } => {
                                let prev_total = match self.preset_plugin_statuses.get(&pid) {
                                    Some(PresetPluginUiStatus::Installing { total: t, .. }) => *t,
                                    _ => None,
                                };
                                self.preset_plugin_statuses.insert(
                                    pid.clone(),
                                    PresetPluginUiStatus::Installing {
                                        downloaded,
                                        total: total.or(prev_total),
                                    },
                                );
                            }
                            DownloadEvent::Finished(archive_path) => {
                                self.preset_download_rxs.remove(&pid);
                                let pid_for_task = pid.clone();
                                let pid_for_check = pid.clone();
                                tasks.push(Task::perform(
                                    async move {
                                        tokio::task::spawn_blocking(move || {
                                            let res =
                                                plugins::install_plugin_from_zip_with_expected_id(
                                                    &archive_path,
                                                    Some(&pid_for_check),
                                                );
                                            let _ = std::fs::remove_file(&archive_path);
                                            res
                                        })
                                        .await
                                        .unwrap_or_else(|e| Err(format!("安装插件任务异常: {e}")))
                                    },
                                    move |result| Message::SettingsPresetPluginArchiveInstalled {
                                        plugin_id: pid_for_task.clone(),
                                        result,
                                    },
                                ));
                            }
                            DownloadEvent::Failed(err) => {
                                self.preset_download_rxs.remove(&pid);
                                self.preset_plugin_statuses
                                    .insert(pid.clone(), PresetPluginUiStatus::Idle);
                                self.show_toast(err, "error");
                            }
                        }
                    }
                    if p_disconnected {
                        self.preset_download_rxs.remove(&pid);
                    }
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
                                self.active_plugin_id = None;
                                self.active_plugin_abort = None;
                                if let Some(ref mut modal) = self.plugin_modal {
                                    if modal.plugin_id == plugin_id {
                                        modal.busy = false;
                                        modal.progress = None;
                                        modal.progress_msg = None;
                                    }
                                }
                                // 在线搜索面板请求同样按 request_id 过滤；记录请求类型供无 search.results 时兜底
                                let panel_was_loading =
                                    self.online_search.as_ref().is_some_and(|p| {
                                        p.plugin_id == plugin_id
                                            && p.phase == OnlineSearchPhase::Loading
                                    });
                                let panel_busy = self
                                    .online_search
                                    .as_ref()
                                    .is_some_and(|p| p.plugin_id == plugin_id && p.is_busy());
                                let action_ctx = self.search_action_in_flight.take();
                                let was_action = action_ctx.is_some();
                                match result {
                                    Ok(effects) => {
                                        let (task, outcome) = self.apply_host_effects(
                                            &plugin_id,
                                            effects,
                                            action_ctx.as_ref(),
                                        );
                                        tasks.push(task);
                                        if let Some(ctx) = action_ctx {
                                            self.finish_search_action(ctx, Some(&outcome), None);
                                        }
                                        // apply_host_effects 已用 search.results 更新面板；
                                        // 若面板仍在等待，说明插件成功返回但没有任何搜索结果
                                        if panel_busy && !was_action {
                                            let no_response = self.texts.online_search_no_response;
                                            if let Some(ref mut panel) = self.online_search {
                                                if panel.plugin_id == plugin_id && panel.is_busy() {
                                                    panel.finish_without_results(
                                                        panel_was_loading,
                                                        no_response,
                                                    );
                                                }
                                            }
                                        }
                                    }
                                    Err(err) => {
                                        if let Some(ctx) = action_ctx {
                                            self.finish_search_action(ctx, None, Some(err));
                                        } else if panel_busy {
                                            if let Some(ref mut panel) = self.online_search {
                                                if panel.plugin_id == plugin_id {
                                                    panel.fail(err);
                                                }
                                            }
                                        } else if let Some(ref mut modal) = self.plugin_modal {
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
                                    let (task, _) =
                                        self.apply_host_effects(&plugin_id, effects, None);
                                    tasks.push(task);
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
                // 系统主题/任务栏/壁纸变更检测（由 WM_SETTINGCHANGE 置位并唤醒，无空闲轮询）
                if win::take_system_theme_changed() {
                    let dark = win::system_uses_dark_theme();
                    let tb_dark = win::system_taskbar_is_dark();
                    if dark != self.system_dark || tb_dark != self.taskbar_is_dark {
                        self.system_dark = dark;
                        self.taskbar_is_dark = tb_dark;
                        self.refresh_visuals();
                    }
                    tasks.push(self.sync_appearance_background());
                }
                // 6 秒删除歌单撤销条自动到期清理，并回收不再被引用的歌单独立曲目
                if let Some(ref undo) = self.state.deleted_playlist_undo {
                    if now >= undo.expires_at {
                        self.state.deleted_playlist_undo = None;
                        let before = self.state.tracks.len();
                        self.state.prune_orphan_standalone_tracks();
                        if self.state.tracks.len() != before {
                            storage::save_state_async(self.state.to_persisted());
                        }
                    }
                }
                // 3 秒「清空列表」二次确认自动超时恢复
                if let Some(deadline) = self.clear_confirm_until {
                    if now >= deadline {
                        self.clear_confirm_until = None;
                    }
                }
                if tasks.is_empty() {
                    Task::none()
                } else {
                    Task::batch(tasks)
                }
            }
            Message::StartupMissingFilesChecked(exists_pairs) => {
                if !exists_pairs.is_empty() && !self.state.tracks.is_empty() {
                    let exists_by_path: HashMap<String, bool> = exists_pairs
                        .into_iter()
                        .map(|(p, ok)| (p.to_lowercase(), ok))
                        .collect();
                    let aligned: Vec<bool> = self
                        .state
                        .tracks
                        .iter()
                        .map(|t| {
                            exists_by_path
                                .get(&t.path.to_lowercase())
                                .copied()
                                .unwrap_or(true)
                        })
                        .collect();
                    let (pruned, _) = self.state.apply_missing_files_mask(&aligned, false);
                    if pruned > 0 {
                        storage::save_state_async(self.state.to_persisted());
                    }
                }
                Task::none()
            }
            Message::SystemFontsLoaded(list) => {
                self.system_fonts = list;
                self.system_fonts_loaded = true;
                self.system_fonts_loading = false;
                self.rebuild_filtered_fonts_cache();
                Task::none()
            }
            Message::LyricIndexBuilt(index) => {
                self.state.lyric_index = index;
                self.state.lyric_index_dirty = false;
                self.state.lyric_index_version = self.state.lyric_index_version.wrapping_add(1);
                if let Some(path) = self.state.current_path.clone() {
                    self.load_lyrics_for_path(&path);
                }
                Task::none()
            }
            Message::ExternalPluginsConfirmed(plugin_paths) => {
                if plugin_paths.is_empty() {
                    return Task::none();
                }
                Task::perform(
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
                )
            }
            Message::Noop => Task::none(),
        }
    }

    /// 启动官方预制插件的后台流式下载
    fn start_preset_plugin_download(&mut self, plugin_id: String, info: updater::ReleaseInfo) {
        let Some(url) = info.download_url else {
            updater::open_url_in_browser(&info.html_url);
            self.preset_plugin_statuses
                .insert(plugin_id, PresetPluginUiStatus::Idle);
            return;
        };
        let asset_name = info.asset_name;
        let asset_size = info.asset_size;
        let (tx, rx) = std::sync::mpsc::channel();
        self.preset_download_rxs.insert(plugin_id.clone(), rx);
        self.preset_plugin_statuses.insert(
            plugin_id,
            PresetPluginUiStatus::Installing {
                downloaded: 0,
                total: asset_size,
            },
        );
        std::thread::spawn(move || {
            updater::download_plugin_archive_streaming(
                &url,
                asset_name.as_deref(),
                asset_size,
                &tx,
            );
        });
    }
}

/// 插件导入的 `reveal` 仅在同时请求自动播放时生效（仅导入不切视图、不滚动）
fn reveal_import_active(reveal: bool, auto_play: bool) -> bool {
    reveal && auto_play
}

fn compute_should_enable_ime(
    recording_shortcut: bool,
    has_active_text_input: bool,
    font_picker_open: bool,
    color_picker_open: bool,
    in_plugins_settings: bool,
) -> bool {
    if recording_shortcut {
        return false;
    }
    has_active_text_input || font_picker_open || color_picker_open || in_plugins_settings
}

/// 安全释放所有输入框的键盘焦点（不会像 `focus_next` 那样在未聚焦时反向聚焦到搜索框）
fn unfocus_all_inputs<T: Send + 'static>() -> Task<T> {
    struct UnfocusAll;
    impl<T> iced::advanced::widget::Operation<T> for UnfocusAll {
        fn focusable(
            &mut self,
            state: &mut dyn iced::advanced::widget::operation::Focusable,
            _id: Option<&iced::advanced::widget::Id>,
        ) {
            if state.is_focused() {
                state.unfocus();
            }
        }
        fn container(
            &mut self,
            _id: Option<&iced::advanced::widget::Id>,
            _bounds: iced::Rectangle,
            operate_on_children: &mut dyn FnMut(&mut dyn iced::advanced::widget::Operation<T>),
        ) {
            operate_on_children(self);
        }
    }
    iced::advanced::widget::operate(UnfocusAll)
}

fn is_programmatic_scroll_echo(
    pending: Option<(f32, Instant)>,
    now: Instant,
    y: f32,
    content_h: f32,
    vp_h: f32,
) -> bool {
    let Some((target_y, deadline)) = pending else {
        return false;
    };
    if now > deadline {
        return false;
    }
    let max_scroll = (content_h - vp_h).max(0.0);
    let clamped_target = target_y.clamp(0.0, max_scroll);
    (y - target_y).abs() <= 2.0 || (y - clamped_target).abs() <= 2.0
}

fn should_disable_follow_on_scroll(
    can_follow: bool,
    programmatic_echo: bool,
    prev_y: f32,
    prev_vp_h: f32,
    new_y: f32,
    new_vp_h: f32,
) -> bool {
    can_follow
        && !programmatic_echo
        && (new_vp_h - prev_vp_h).abs() <= 1.0
        && (new_y - prev_y).abs() > 0.5
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::views::song_list::ROW_HEIGHT;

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

    #[test]
    fn reveal_import_requires_both_reveal_and_auto_play() {
        assert!(reveal_import_active(true, true));
        // reveal=true 但未自动播放：视为仅导入，不切视图不滚动
        assert!(!reveal_import_active(true, false));
        // 普通自动播放导入（旧插件行为）：不切视图不清搜索不滚动
        assert!(!reveal_import_active(false, true));
        assert!(!reveal_import_active(false, false));
    }

    #[test]
    fn scroll_offset_centers_row_and_never_negative() {
        // 首行视口较高时时偏移钳制到 0
        assert_eq!(App::scroll_offset_for_row(0, 500.0, ROW_HEIGHT), 0.0);
        // 第 10 行按 ROW_HEIGHT 居中，且 30/34/40 三档行高均精确
        for rh in [30.0_f32, 34.0, 40.0] {
            let expected = 10.0 * rh - 250.0 + rh * 0.5;
            assert!((App::scroll_offset_for_row(10, 500.0, rh) - expected).abs() < 0.001);
        }
        // 单调递增
        assert!(
            App::scroll_offset_for_row(11, 500.0, ROW_HEIGHT)
                > App::scroll_offset_for_row(10, 500.0, ROW_HEIGHT)
        );
    }

    #[test]
    fn ime_activation_matches_input_and_recording_states() {
        // 常态浏览：关闭 IME，保证中文输入法下单字母快捷键可触发
        assert!(!compute_should_enable_ime(
            false, false, false, false, false
        ));
        // 聚焦输入框 / 字体选择 / 取色器 HEX / 插件配置页：启用 IME
        assert!(compute_should_enable_ime(false, true, false, false, false));
        assert!(compute_should_enable_ime(false, false, true, false, false));
        assert!(compute_should_enable_ime(false, false, false, true, false));
        assert!(compute_should_enable_ime(false, false, false, false, true));
        // 快捷键录制态：强制禁用 IME，防止录入单字母时被输入法截获
        assert!(!compute_should_enable_ime(true, true, true, true, true));
    }

    #[test]
    fn smart_follow_scroll_echo_and_manual_disable_rules() {
        let now = Instant::now();
        let future = now + Duration::from_millis(200);
        let expired = now - Duration::from_millis(1);

        // 程序化 scroll_to 的精确回声与视口钳制回声均应被识别
        assert!(is_programmatic_scroll_echo(
            Some((320.0, future)),
            now,
            320.5,
            1000.0,
            500.0
        ));
        assert!(is_programmatic_scroll_echo(
            Some((600.0, future)),
            now,
            500.0,
            1000.0,
            500.0
        ));
        // 过期或偏差明显的用户滚动不视为回声
        assert!(!is_programmatic_scroll_echo(
            Some((320.0, expired)),
            now,
            320.0,
            1000.0,
            500.0
        ));
        assert!(!is_programmatic_scroll_echo(
            Some((320.0, future)),
            now,
            180.0,
            1000.0,
            500.0
        ));

        // 仅在跟随时、非回声、非视口缩放、且偏移实质变化时解除跟随
        assert!(!should_disable_follow_on_scroll(
            true, true, 100.0, 500.0, 320.0, 500.0
        ));
        assert!(!should_disable_follow_on_scroll(
            true, false, 100.0, 500.0, 320.0, 540.0
        ));
        assert!(!should_disable_follow_on_scroll(
            true, false, 100.0, 500.0, 100.2, 500.0
        ));
        assert!(!should_disable_follow_on_scroll(
            false, false, 100.0, 500.0, 320.0, 500.0
        ));
        assert!(should_disable_follow_on_scroll(
            true, false, 100.0, 500.0, 320.0, 500.0
        ));
    }
}
