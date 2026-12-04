//! Iced 0.13.1 多窗口守护进程应用框架、5 态平滑面板轨道与主窗口视图

pub mod icons;
pub mod theme;
pub mod views;
pub mod widgets;

use std::time::{Duration, Instant};

use iced::keyboard::{self, key::Named, Key, Modifiers};
use iced::mouse;
use iced::widget::{column, container, mouse_area, row, stack, text, text_input, Space};
use iced::{window, Alignment, Background, Element, Length, Size, Subscription, Task, Theme};

use crate::audio::AudioEngine;
use crate::i18n::{resolve_language, texts, Texts};
use crate::state::{PlayerState, SideContent};
use crate::storage;
use crate::ui::theme::UiPalette;
use crate::ui::views::playlist_sidebar::{
    self, create_playlist_input_id, rename_playlist_input_id,
};
use crate::ui::views::title_bar::{self, search_input_id, search_target_widths};
use crate::ui::widgets::sidebar_handle;
use crate::utils::playlist::{is_playlist_name_taken, normalize_playlist_name};
use crate::win;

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
    /// 从窗口边缘拖拽缩放
    DragResize(win::ResizeDirection),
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
    /// 搜索框输入变更
    SearchInputChanged(String),
    /// 点击清空搜索（清空并保持展开与聚焦）
    ClearSearch,
    /// 点击定位当前播放歌曲（切回来源视图、清空搜索、释焦但保持搜索框宽度）
    LocateCurrent,
    /// 点击主体空白区（若搜索词为空则收窄搜索框）
    BodyBackgroundPressed,
    /// 面板悬停进入/离开
    PanelHovered(Option<PanelKind>),
    /// 边缘把手悬停进入/离开
    HandleHovered(Option<HandleSlot>),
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
    /// 侧栏歌单项悬停
    SidebarPlaylistHovered(Option<String>),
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
    /// 全局键盘按键事件
    KeyPressed(Key, Modifiers),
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
    pub window_size: Size,
    pub is_maximized: bool,
    pub close_btn_hovered: bool,
    pub last_titlebar_press: Option<Instant>,
    pub show_settings: bool,
    pub search_expanded: bool,
    pub search_focused: bool,
    pub hovered_panel: Option<PanelKind>,
    pub hovered_handle: Option<HandleSlot>,
    pub hovered_playlist_id: Option<String>,
    pub last_sidebar_click: Option<(Option<String>, Instant)>,
    pub editing_playlist_id: Option<String>,
    pub editing_playlist_name: String,
    pub editing_playlist_error: Option<&'static str>,
    pub creating_playlist: bool,
    pub creating_playlist_name: String,
    pub creating_playlist_error: Option<&'static str>,
    pub sidebar_last_scroll: Option<Instant>,
    panel_anim: PanelWidthAnim,
    search_anim: SearchWidthAnim,
    pub system_dark: bool,
    pub anim_started_at: Instant,
    pub anim_elapsed_secs: f32,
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
        let palette = UiPalette::resolve(&state.theme, system_dark, &state.accent_color);
        let app_texts = texts(resolve_language(&state.language));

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

        let app = Self {
            state,
            audio,
            palette,
            texts: app_texts,
            main_window: Some(main_id),
            main_hwnd: None,
            mini_window: None,
            window_size: init_size,
            is_maximized: false,
            close_btn_hovered: false,
            last_titlebar_press: None,
            show_settings: false,
            search_expanded: false,
            search_focused: false,
            hovered_panel: None,
            hovered_handle: None,
            hovered_playlist_id: None,
            last_sidebar_click: None,
            editing_playlist_id: None,
            editing_playlist_name: String::new(),
            editing_playlist_error: None,
            creating_playlist: false,
            creating_playlist_name: String::new(),
            creating_playlist_error: None,
            sidebar_last_scroll: None,
            panel_anim: PanelWidthAnim::new(init_panels),
            search_anim: SearchWidthAnim::new(collapsed_search),
            system_dark,
            anim_started_at: Instant::now(),
            anim_elapsed_secs: 0.0,
        };

        let init_task = open_task.map(Message::MainWindowOpened);
        (app, init_task)
    }

    /// 刷新缓存色板与文案
    pub fn refresh_visuals(&mut self) {
        self.palette = UiPalette::resolve(
            &self.state.theme,
            self.system_dark,
            &self.state.accent_color,
        );
        self.texts = texts(resolve_language(&self.state.language));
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

    /// 统一音频起播方法（更新状态机、调用原生音频引擎并落盘）
    pub fn play_track_at(&mut self, index: usize, record_history: bool, keep_source: bool) {
        let Some(path) = self
            .state
            .prepare_play_at(index, record_history, keep_source)
        else {
            return;
        };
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
        let _ = storage::save_state(&self.state.to_persisted());
    }

    fn needs_animation_tick(&self) -> bool {
        self.panel_anim.is_animating()
            || self.search_anim.is_animating()
            || (self.state.is_playing && self.main_window.is_some())
    }

    /// Iced 更新函数
    pub fn update(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::MainWindowOpened(id) => {
                self.main_window = Some(id);
                window::run_with_handle(id, |handle| {
                    use raw_window_handle::RawWindowHandle;
                    match handle.as_raw() {
                        RawWindowHandle::Win32(win32) => {
                            let hwnd = win32.hwnd.get();
                            win::apply_win11_rounded_corners(hwnd);
                            Some(hwnd)
                        }
                        _ => None,
                    }
                })
                .map(Message::MainWindowHwndReady)
            }
            Message::MainWindowHwndReady(hwnd) => {
                self.main_hwnd = hwnd;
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
            Message::DragResize(dir) => {
                if let Some(hwnd) = self.main_hwnd {
                    win::begin_window_resize(hwnd, dir);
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
                if Some(id) == self.main_window {
                    let _ = storage::save_state(&self.state.to_persisted());
                    return iced::exit();
                }
                window::close(id)
            }
            Message::ToggleSettings => {
                self.show_settings = !self.show_settings;
                Task::none()
            }
            Message::FocusSearch => {
                self.search_expanded = true;
                self.search_focused = true;
                self.sync_search_target(true);
                text_input::focus(search_input_id())
            }
            Message::SearchInputChanged(val) => {
                self.state.search_query = val;
                self.search_expanded = true;
                self.search_focused = true;
                self.sync_search_target(true);
                Task::none()
            }
            Message::ClearSearch => {
                self.state.search_query.clear();
                self.search_expanded = true;
                self.search_focused = true;
                self.sync_search_target(true);
                text_input::focus(search_input_id())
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
                    return iced::widget::focus_next();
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
            Message::PanelHovered(panel) => {
                self.hovered_panel = panel;
                if panel.is_none() {
                    self.hovered_handle = None;
                }
                Task::none()
            }
            Message::HandleHovered(slot) => {
                self.hovered_handle = slot;
                Task::none()
            }
            Message::ToggleMainSidebar => {
                self.state.toggle_main_sidebar();
                self.sync_panel_targets(true);
                Task::none()
            }
            Message::CollapseSidebar => {
                self.state.collapse_sidebar();
                self.sync_panel_targets(true);
                Task::none()
            }
            Message::EnterLyrics => {
                self.state.enter_lyrics();
                self.sync_panel_targets(true);
                Task::none()
            }
            Message::ExpandPlaylistsOverSongs => {
                self.state.expand_playlists_over_songs();
                self.sync_panel_targets(true);
                Task::none()
            }
            Message::SidebarViewPressed(view_id) => {
                // 单击立即切换浏览视图（严格保留搜索词且不改 playing_from_playlist_id）
                self.state.active_playlist_id = view_id.clone();
                let now = Instant::now();
                let is_double = self
                    .last_sidebar_click
                    .as_ref()
                    .map(|(prev_id, prev_t)| {
                        *prev_id == view_id
                            && now.duration_since(*prev_t) < Duration::from_millis(350)
                    })
                    .unwrap_or(false);
                if is_double {
                    self.last_sidebar_click = None;
                    if let Some(idx) = self.state.prepare_play_view(view_id.as_deref()) {
                        self.play_track_at(idx, true, false);
                    }
                } else {
                    self.last_sidebar_click = Some((view_id, now));
                }
                Task::none()
            }
            Message::SidebarPlaylistHovered(id) => {
                self.hovered_playlist_id = id;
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
            Message::KeyPressed(key, modifiers) => {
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
                } else if key == Key::Named(Named::Escape) {
                    if self.editing_playlist_id.is_some() {
                        return self.update(Message::SidebarCancelRename);
                    } else if self.creating_playlist {
                        return self.update(Message::SidebarCancelCreate);
                    } else if self.show_settings {
                        self.show_settings = false;
                    } else if self.search_focused || self.search_expanded {
                        self.search_focused = false;
                        if self.state.search_query.is_empty() {
                            self.search_expanded = false;
                            self.sync_search_target(true);
                        }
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
                Task::none()
            }
            Message::SystemPollTick(now) => {
                let dark = win::system_uses_dark_theme();
                if dark != self.system_dark {
                    self.system_dark = dark;
                    self.refresh_visuals();
                }
                // 6 秒删除歌单撤销条自动到期清理
                if let Some(ref undo) = self.state.deleted_playlist_undo {
                    if now >= undo.expires_at {
                        self.state.deleted_playlist_undo = None;
                    }
                }
                Task::none()
            }
            Message::Noop => Task::none(),
        }
    }

    /// Iced 视图函数（按 window_id 区分主窗与迷你窗）
    pub fn view(&self, _window_id: window::Id) -> Element<'_, Message> {
        let p = self.palette;
        let t = self.texts;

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
                on_search_input: Message::SearchInputChanged,
                on_clear_search: Message::ClearSearch,
                on_locate_current: Message::LocateCurrent,
            },
        );

        let body: Element<'_, Message> = if self.show_settings {
            self.view_settings_placeholder()
        } else {
            self.view_five_state_track()
        };

        let body_clickable = mouse_area(body).on_press(Message::BodyBackgroundPressed);

        // 底部控制栏占位（Step 09 实现完整 PlayerControls）
        let controls_placeholder = container(
            text(
                self.state
                    .current_track()
                    .map(|tr| tr.title.as_str())
                    .unwrap_or(t.no_songs),
            )
            .size(12)
            .color(p.text_secondary),
        )
        .width(Length::Fill)
        .height(84.0)
        .padding([12, 20])
        .align_y(Alignment::Center)
        .style(move |_theme: &Theme| container::Style {
            background: Some(Background::Color(p.bg_controls)),
            border: iced::Border {
                color: p.border,
                width: 1.0,
                radius: 0.0.into(),
            },
            ..Default::default()
        });

        let main_layout = column![
            titlebar,
            container(body_clickable)
                .width(Length::Fill)
                .height(Length::Fill)
                .style(move |_theme: &Theme| container::Style {
                    background: Some(Background::Color(p.bg_primary)),
                    ..Default::default()
                }),
            controls_placeholder,
        ]
        .width(Length::Fill)
        .height(Length::Fill);

        if self.is_maximized {
            main_layout.into()
        } else {
            stack![main_layout, self.view_resize_borders()]
                .width(Length::Fill)
                .height(Length::Fill)
                .into()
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
                    hovered_playlist_id: self.hovered_playlist_id.as_deref(),
                    editing_playlist_id: self.editing_playlist_id.as_deref(),
                    editing_name: &self.editing_playlist_name,
                    editing_error: self.editing_playlist_error,
                    creating_playlist: self.creating_playlist,
                    creating_name: &self.creating_playlist_name,
                    creating_error: self.creating_playlist_error,
                    deleted_undo: self.state.deleted_playlist_undo.as_ref(),
                    scrollbar_visible: sidebar_scroll_vis,
                },
                playlist_sidebar::PlaylistSidebarCallbacks {
                    on_select_view: Message::SidebarViewPressed,
                    on_hover_playlist: Message::SidebarPlaylistHovered,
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
            .on_enter(Message::PanelHovered(Some(PanelKind::Playlists)))
            .on_exit(Message::PanelHovered(None));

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

            let label = if is_compact {
                format!("{} (Compact 250px)", t.all_songs)
            } else {
                t.all_songs.to_string()
            };
            let content = container(
                column![
                    text(label).size(14).color(p.text_primary),
                    text(t.imported_songs(self.state.tracks.len()))
                        .size(12)
                        .color(p.text_tertiary),
                ]
                .spacing(6)
                .align_x(Alignment::Center),
            )
            .width(Length::Fill)
            .height(Length::Fill)
            .align_x(Alignment::Center)
            .align_y(Alignment::Center);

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
            .on_enter(Message::PanelHovered(Some(PanelKind::Songs)))
            .on_exit(Message::PanelHovered(None));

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

            let content = container(
                column![
                    text(t.lyrics).size(16).color(p.text_primary),
                    text(t.no_lyrics).size(12).color(p.text_tertiary),
                ]
                .spacing(8)
                .align_x(Alignment::Center),
            )
            .width(Length::Fill)
            .height(Length::Fill)
            .align_x(Alignment::Center)
            .align_y(Alignment::Center);

            let panel = mouse_area(
                container(row![left_gutter, content].height(Length::Fill))
                    .width(Length::Fixed(w_lyrics))
                    .height(Length::Fill)
                    .clip(true),
            )
            .on_enter(Message::PanelHovered(Some(PanelKind::Lyrics)))
            .on_exit(Message::PanelHovered(None));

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
        let handle_el: Element<'_, Message> = if visible || hovered {
            let h = sidebar_handle(self.palette, flip, hovered);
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
            .on_enter(Message::HandleHovered(Some(slot)))
            .on_exit(Message::HandleHovered(None))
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

    /// 设置页占位（Step 10 替换为完整 5 分组设置中心）
    fn view_settings_placeholder(&self) -> Element<'_, Message> {
        let p = self.palette;
        let t = self.texts;
        container(
            column![
                text(t.settings).size(18).color(p.text_primary),
                text("Esc / Ctrl+,").size(12).color(p.text_tertiary),
            ]
            .spacing(8)
            .align_x(Alignment::Center),
        )
        .width(Length::Fill)
        .height(Length::Fill)
        .align_x(Alignment::Center)
        .align_y(Alignment::Center)
        .into()
    }

    /// 无边框窗口四周 8 方向 5px 透明缩放热区
    fn view_resize_borders(&self) -> Element<'_, Message> {
        let edge = 5.0_f32;
        let corner = 8.0_f32;

        let strip =
            |w: Length, h: Length, dir: win::ResizeDirection, cursor: mouse::Interaction| {
                mouse_area(Space::new(w, h))
                    .interaction(cursor)
                    .on_press(Message::DragResize(dir))
            };

        let top_row = row![
            strip(
                Length::Fixed(corner),
                Length::Fixed(edge),
                win::ResizeDirection::NorthWest,
                mouse::Interaction::ResizingDiagonallyDown,
            ),
            strip(
                Length::Fill,
                Length::Fixed(edge),
                win::ResizeDirection::North,
                mouse::Interaction::ResizingVertically,
            ),
            strip(
                Length::Fixed(corner),
                Length::Fixed(edge),
                win::ResizeDirection::NorthEast,
                mouse::Interaction::ResizingDiagonallyUp,
            ),
        ];

        let mid_row = row![
            strip(
                Length::Fixed(edge),
                Length::Fill,
                win::ResizeDirection::West,
                mouse::Interaction::ResizingHorizontally,
            ),
            Space::new(Length::Fill, Length::Fill),
            strip(
                Length::Fixed(edge),
                Length::Fill,
                win::ResizeDirection::East,
                mouse::Interaction::ResizingHorizontally,
            ),
        ]
        .height(Length::Fill);

        let bot_row = row![
            strip(
                Length::Fixed(corner),
                Length::Fixed(edge),
                win::ResizeDirection::SouthWest,
                mouse::Interaction::ResizingDiagonallyUp,
            ),
            strip(
                Length::Fill,
                Length::Fixed(edge),
                win::ResizeDirection::South,
                mouse::Interaction::ResizingVertically,
            ),
            strip(
                Length::Fixed(corner),
                Length::Fixed(edge),
                win::ResizeDirection::SouthEast,
                mouse::Interaction::ResizingDiagonallyDown,
            ),
        ];

        column![top_row, mid_row, bot_row]
            .width(Length::Fill)
            .height(Length::Fill)
            .into()
    }

    /// Iced 订阅（按需驱动动画与窗口/键盘事件，空闲低占用）
    pub fn subscription(&self) -> Subscription<Message> {
        let mut subs = vec![
            window::close_requests().map(Message::CloseRequested),
            window::resize_events().map(|(id, size)| Message::WindowResized(id, size)),
            keyboard::on_key_press(|key, modifiers| Some(Message::KeyPressed(key, modifiers))),
            iced::time::every(Duration::from_secs(2)).map(Message::SystemPollTick),
        ];
        if self.needs_animation_tick() {
            let interval = if self.panel_anim.is_animating() || self.search_anim.is_animating() {
                Duration::from_millis(16)
            } else {
                Duration::from_millis(33)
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

#[cfg(test)]
mod tests {
    use super::*;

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
