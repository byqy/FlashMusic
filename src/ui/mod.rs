//! Iced 0.13.1 多窗口守护进程应用框架

pub mod icons;
pub mod theme;
pub mod widgets;

use std::time::{Duration, Instant};

use iced::widget::{column, container, row, text};
use iced::{window, Alignment, Element, Length, Size, Subscription, Task, Theme};

use crate::audio::AudioEngine;
use crate::i18n::{resolve_language, texts, Texts};
use crate::state::PlayerState;
use crate::storage;
use crate::ui::theme::UiPalette;
use crate::ui::widgets::{inline_confirm, playing_bars, sidebar_handle};
use crate::win;

/// 全局应用消息
#[derive(Debug, Clone)]
pub enum Message {
    /// 主窗口打开完成
    MainWindowOpened(window::Id),
    /// 窗口句柄就绪（用于 Win11 圆角与任务栏缩略图）
    MainWindowHwndReady(Option<isize>),
    /// 窗口尺寸变化
    WindowResized(window::Id, Size),
    /// 窗口关闭请求
    CloseRequested(window::Id),
    /// 动画帧心跳（仅在需要动画时启用，空闲 0% CPU）
    AnimationTick(Instant),
    /// 系统主题/状态低频同步心跳
    SystemPollTick(Instant),
    /// 占位交互消息（后续步骤替换为具体业务消息）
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
    pub show_settings: bool,
    pub system_dark: bool,
    pub anim_started_at: Instant,
    pub anim_elapsed_secs: f32,
}

impl App {
    /// 创建应用实例并打开 900×600 无边框居中主窗口
    pub fn new() -> (Self, Task<Message>) {
        let persisted = storage::load_state();
        let state = PlayerState::from_persisted(persisted);
        let audio = AudioEngine::new(state.eq.enabled, &state.eq.gains);

        let system_dark = win::system_uses_dark_theme();
        let palette = UiPalette::resolve(&state.theme, system_dark, &state.accent_color);
        let app_texts = texts(resolve_language(&state.language));

        let (main_id, open_task) = window::open(window::Settings {
            size: Size::new(900.0, 600.0),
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
            window_size: Size::new(900.0, 600.0),
            is_maximized: false,
            show_settings: false,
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
                }
                Task::none()
            }
            Message::CloseRequested(id) => {
                if Some(id) == self.main_window {
                    let _ = storage::save_state(&self.state.to_persisted());
                    return iced::exit();
                }
                window::close(id)
            }
            Message::AnimationTick(now) => {
                self.anim_elapsed_secs = now
                    .saturating_duration_since(self.anim_started_at)
                    .as_secs_f32();
                Task::none()
            }
            Message::SystemPollTick(_) => {
                let dark = win::system_uses_dark_theme();
                if dark != self.system_dark {
                    self.system_dark = dark;
                    self.refresh_visuals();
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

        let preview = column![
            text("FlashMusic").size(20).color(p.text_primary),
            text(format!("{} / English / Русский", t.all_songs))
                .size(13)
                .color(p.text_secondary),
            row![
                playing_bars(14.0, p.accent, self.anim_elapsed_secs, true),
                sidebar_handle(p, false, false),
                sidebar_handle(p, true, true),
                inline_confirm(p, t.cancel, t.save, Message::Noop, Message::Noop),
            ]
            .spacing(16)
            .align_y(Alignment::Center),
        ]
        .spacing(14)
        .align_x(Alignment::Center);

        container(preview)
            .width(Length::Fill)
            .height(Length::Fill)
            .align_x(Alignment::Center)
            .align_y(Alignment::Center)
            .style(move |_theme: &Theme| container::Style {
                background: Some(iced::Background::Color(p.bg_primary)),
                text_color: Some(p.text_primary),
                ..Default::default()
            })
            .into()
    }

    /// Iced 订阅（按需驱动动画与窗口事件，空闲时低占用）
    pub fn subscription(&self) -> Subscription<Message> {
        let mut subs = vec![
            window::close_requests().map(Message::CloseRequested),
            window::resize_events().map(|(id, size)| Message::WindowResized(id, size)),
            iced::time::every(Duration::from_secs(2)).map(Message::SystemPollTick),
        ];
        if self.state.is_playing && self.main_window.is_some() {
            subs.push(iced::time::every(Duration::from_millis(33)).map(Message::AnimationTick));
        }
        Subscription::batch(subs)
    }

    /// Iced 主题函数
    pub fn theme(&self, _window_id: window::Id) -> Theme {
        self.palette.to_iced_theme()
    }
}
