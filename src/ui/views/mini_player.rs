//! 320×190 系统托盘迷你播放器窗口视图

use std::time::{Duration, Instant};

use iced::event;
use iced::mouse;
use iced::touch;
use iced::widget::canvas::{self, Canvas, Frame, Geometry, Gradient, Path};
use iced::widget::text::Wrapping;
use iced::widget::{button, column, container, mouse_area, row, tooltip, Space};
use iced::{
    Alignment, Background, Border, Color, Element, Font, Length, Padding, Point, Rectangle,
    Renderer, Shadow, Size, Theme,
};

use crate::i18n::Texts;
use crate::ui::icons::{icon_svg, IconKind};
use crate::ui::theme::{font_semibold, ui_text as text, with_alpha, UiPalette};
use crate::ui::widgets::app_tooltip;
use crate::utils::playback::{format_time, PlayMode};

/// 迷你播放器视图参数
pub struct MiniPlayerProps<'a> {
    pub palette: UiPalette,
    pub texts: &'a Texts,
    pub track_title: Option<&'a str>,
    pub is_favorite: bool,
    pub is_playing: bool,
    pub position: f64,
    pub duration: f64,
    pub mode: PlayMode,
}

/// 迷你播放器消息回调
pub struct MiniPlayerCallbacks<M> {
    pub on_drag: M,
    pub on_open_main: M,
    pub on_seek: fn(f64) -> M,
    pub on_toggle_favorite: M,
    pub on_prev: M,
    pub on_toggle_play: M,
    pub on_next: M,
    pub on_cycle_mode: M,
}

/// 迷你进度条 Canvas（4px 圆角渐变轨道，支持点击直接 seek）
struct MiniProgressCanvas<M> {
    palette: UiPalette,
    position: f64,
    duration: f64,
    on_seek: fn(f64) -> M,
}

impl<M: Clone> canvas::Program<M> for MiniProgressCanvas<M> {
    type State = ();

    fn update(
        &self,
        _state: &mut Self::State,
        event: canvas::Event,
        bounds: Rectangle,
        cursor: mouse::Cursor,
    ) -> (event::Status, Option<M>) {
        match event {
            canvas::Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) => {
                if let Some(pos) = cursor.position_in(bounds) {
                    if self.duration > 0.0 {
                        let ratio = (pos.x / bounds.width.max(1.0)).clamp(0.0, 1.0) as f64;
                        return (
                            event::Status::Captured,
                            Some((self.on_seek)(ratio * self.duration)),
                        );
                    }
                }
            }
            canvas::Event::Touch(
                touch::Event::FingerPressed { position, .. }
                | touch::Event::FingerMoved { position, .. },
            ) if bounds.contains(position) && self.duration > 0.0 => {
                let ratio =
                    ((position.x - bounds.x) / bounds.width.max(1.0)).clamp(0.0, 1.0) as f64;
                return (
                    event::Status::Captured,
                    Some((self.on_seek)(ratio * self.duration)),
                );
            }
            _ => {}
        }
        (event::Status::Ignored, None)
    }

    fn mouse_interaction(
        &self,
        _state: &Self::State,
        bounds: Rectangle,
        cursor: mouse::Cursor,
    ) -> mouse::Interaction {
        if self.duration > 0.0 && cursor.is_over(bounds) {
            mouse::Interaction::Pointer
        } else {
            mouse::Interaction::default()
        }
    }

    fn draw(
        &self,
        _state: &Self::State,
        renderer: &Renderer,
        _theme: &Theme,
        bounds: Rectangle,
        _cursor: mouse::Cursor,
    ) -> Vec<Geometry> {
        let mut frame = Frame::new(renderer, bounds.size());
        let w = bounds.width.max(1.0);
        let cy = bounds.height * 0.5;
        let h = 4.0_f32;
        let ratio = if self.duration > 0.0 {
            (self.position / self.duration).clamp(0.0, 1.0) as f32
        } else {
            0.0
        };

        let bg =
            Path::rounded_rectangle(Point::new(0.0, cy - h * 0.5), Size::new(w, h), 1.8.into());
        frame.fill(&bg, self.palette.track_bg);

        let fill_w = w * ratio;
        if fill_w > 0.5 {
            let fg_r = 1.8_f32.min(fill_w * 0.45).into();
            let fg =
                Path::rounded_rectangle(Point::new(0.0, cy - h * 0.5), Size::new(fill_w, h), fg_r);
            let grad = canvas::gradient::Linear::new(Point::new(0.0, 0.0), Point::new(w, 0.0))
                .add_stop(0.0, self.palette.brand_from)
                .add_stop(1.0, self.palette.brand_to);
            frame.fill(&fg, Gradient::Linear(grad));
        }

        vec![frame.into_geometry()]
    }
}

/// 36×36 迷你圆形渐变播放/暂停键
struct MiniPlayCircle<M> {
    palette: UiPalette,
    is_playing: bool,
    on_press: M,
}

#[derive(Default)]
struct MiniPlayCircleState {
    last_touch_press: Option<Instant>,
}

impl<M: Clone> canvas::Program<M> for MiniPlayCircle<M> {
    type State = MiniPlayCircleState;

    fn update(
        &self,
        state: &mut Self::State,
        event: canvas::Event,
        bounds: Rectangle,
        cursor: mouse::Cursor,
    ) -> (event::Status, Option<M>) {
        match event {
            canvas::Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) => {
                if state
                    .last_touch_press
                    .is_some_and(|t| t.elapsed() < Duration::from_millis(180))
                {
                    return (event::Status::Ignored, None);
                }
                if cursor.is_over(bounds) {
                    return (event::Status::Captured, Some(self.on_press.clone()));
                }
            }
            canvas::Event::Touch(touch::Event::FingerPressed { position, .. })
                if bounds.contains(position) =>
            {
                state.last_touch_press = Some(Instant::now());
                return (event::Status::Captured, Some(self.on_press.clone()));
            }
            _ => {}
        }
        (event::Status::Ignored, None)
    }

    fn mouse_interaction(
        &self,
        _state: &Self::State,
        bounds: Rectangle,
        cursor: mouse::Cursor,
    ) -> mouse::Interaction {
        if cursor.is_over(bounds) {
            mouse::Interaction::Pointer
        } else {
            mouse::Interaction::default()
        }
    }

    fn draw(
        &self,
        _state: &Self::State,
        renderer: &Renderer,
        _theme: &Theme,
        bounds: Rectangle,
        _cursor: mouse::Cursor,
    ) -> Vec<Geometry> {
        let mut frame = Frame::new(renderer, bounds.size());
        let cx = bounds.width * 0.5;
        let cy = bounds.height * 0.5;
        let r = 18.0_f32;

        let circle = Path::circle(Point::new(cx, cy), r);
        let grad =
            canvas::gradient::Linear::new(Point::new(cx - r, cy - r), Point::new(cx + r, cy + r))
                .add_stop(0.0, self.palette.brand_from)
                .add_stop(1.0, self.palette.brand_to);
        frame.fill(&circle, Gradient::Linear(grad));

        if self.is_playing {
            let l = Path::rounded_rectangle(
                Point::new(cx - 4.2, cy - 5.0),
                Size::new(2.8, 10.0),
                0.8.into(),
            );
            let r_bar = Path::rounded_rectangle(
                Point::new(cx + 1.4, cy - 5.0),
                Size::new(2.8, 10.0),
                0.8.into(),
            );
            frame.fill(&l, Color::WHITE);
            frame.fill(&r_bar, Color::WHITE);
        } else {
            let tri = Path::new(|b| {
                b.move_to(Point::new(cx - 3.2, cy - 5.0));
                b.line_to(Point::new(cx + 5.4, cy));
                b.line_to(Point::new(cx - 3.2, cy + 5.0));
                b.close();
            });
            frame.fill(&tri, Color::WHITE);
            frame.stroke(
                &tri,
                canvas::Stroke::default()
                    .with_color(Color::WHITE)
                    .with_width(1.3)
                    .with_line_join(canvas::LineJoin::Round),
            );
        }

        vec![frame.into_geometry()]
    }
}

/// 渲染 320×190 迷你播放器窗口
pub fn view<'a, M: Clone + 'a>(
    props: MiniPlayerProps<'a>,
    cb: MiniPlayerCallbacks<M>,
) -> Element<'a, M> {
    let p = props.palette;
    let t = props.texts;
    let has_track = props.track_title.is_some();

    // 1. 顶部 30px 可拖拽标题栏（仅含应用名与右上角打开主窗按钮）
    let drag_title = mouse_area(
        container(
            text("FlashMusic")
                .size(crate::ui::theme::fs(11.0))
                .font(font_semibold())
                .color(p.text_secondary),
        )
        .width(Length::Fill)
        .height(Length::Fill)
        .align_y(Alignment::Center),
    )
    .on_press(cb.on_drag);

    let open_main_btn = app_tooltip(
        p,
        button(
            container(icon_svg(IconKind::OpenMain, 13.0, p.text_secondary))
                .width(22.0)
                .height(22.0)
                .align_x(Alignment::Center)
                .align_y(Alignment::Center),
        )
        .padding(0)
        .style(move |_theme: &Theme, status: button::Status| {
            let h = matches!(status, button::Status::Hovered | button::Status::Pressed);
            button::Style {
                background: if h {
                    Some(Background::Color(p.hover))
                } else {
                    None
                },
                text_color: if h { p.text_primary } else { p.text_secondary },
                border: Border {
                    radius: 5.0.into(),
                    ..Default::default()
                },
                shadow: Shadow::default(),
            }
        })
        .on_press(cb.on_open_main),
        t.open_main,
        tooltip::Position::Bottom,
    );

    let header = container(row![drag_title, open_main_btn].align_y(Alignment::Center))
        .width(Length::Fill)
        .height(30.0)
        .padding(Padding {
            top: 0.0,
            right: 6.0,
            bottom: 0.0,
            left: 12.0,
        });

    // 2. 歌曲标题行
    let title_row = container(
        text(props.track_title.unwrap_or(t.no_songs))
            .size(crate::ui::theme::fs(12.0))
            .font(font_semibold())
            .color(if has_track {
                p.text_primary
            } else {
                p.text_tertiary
            })
            .wrapping(Wrapping::None),
    )
    .width(Length::Fill)
    .padding(Padding {
        top: 6.0,
        right: 14.0,
        bottom: 0.0,
        left: 14.0,
    });

    // 3. 迷你进度行
    let progress_row = container(
        row![
            container(
                text(format_time(props.position))
                    .size(crate::ui::theme::fs(10.0))
                    .font(Font::with_name("Segoe UI"))
                    .color(p.text_tertiary),
            )
            .width(30.0)
            .align_x(Alignment::Start),
            Canvas::new(MiniProgressCanvas {
                palette: p,
                position: props.position,
                duration: props.duration,
                on_seek: cb.on_seek,
            })
            .width(Length::Fill)
            .height(16.0),
            container(
                text(format_time(props.duration))
                    .size(crate::ui::theme::fs(10.0))
                    .font(Font::with_name("Segoe UI"))
                    .color(p.text_tertiary),
            )
            .width(30.0)
            .align_x(Alignment::End),
        ]
        .spacing(8)
        .align_y(Alignment::Center),
    )
    .width(Length::Fill)
    .padding(Padding {
        top: 12.0,
        right: 14.0,
        bottom: 6.0,
        left: 14.0,
    });

    // 4. 底部三等分控制栏
    let fav_color = if !has_track {
        with_alpha(p.text_tertiary, 0.35)
    } else if props.is_favorite {
        p.accent
    } else {
        p.text_tertiary
    };
    let mut fav_btn = button(
        container(icon_svg(
            if props.is_favorite {
                IconKind::HeartFilled
            } else {
                IconKind::HeartOutline
            },
            16.0,
            fav_color,
        ))
        .width(26.0)
        .height(26.0)
        .align_x(Alignment::Center)
        .align_y(Alignment::Center),
    )
    .padding(0)
    .style(move |_theme: &Theme, status: button::Status| {
        let h = has_track && matches!(status, button::Status::Hovered | button::Status::Pressed);
        button::Style {
            background: if h {
                Some(Background::Color(p.hover))
            } else {
                None
            },
            text_color: fav_color,
            border: Border {
                radius: 5.0.into(),
                ..Default::default()
            },
            shadow: Shadow::default(),
        }
    });
    if has_track {
        fav_btn = fav_btn.on_press(cb.on_toggle_favorite);
    }

    let skip_btn = |icon: IconKind, msg: M| -> Element<'a, M> {
        let col = if has_track {
            p.text_secondary
        } else {
            with_alpha(p.text_tertiary, 0.35)
        };
        let mut b = button(
            container(icon_svg(icon, 16.0, col))
                .width(26.0)
                .height(26.0)
                .align_x(Alignment::Center)
                .align_y(Alignment::Center),
        )
        .padding(0)
        .style(move |_theme: &Theme, status: button::Status| {
            let h =
                has_track && matches!(status, button::Status::Hovered | button::Status::Pressed);
            button::Style {
                background: if h {
                    Some(Background::Color(p.hover))
                } else {
                    None
                },
                text_color: if h { p.text_primary } else { col },
                border: Border {
                    radius: 5.0.into(),
                    ..Default::default()
                },
                shadow: Shadow::default(),
            }
        });
        if has_track {
            b = b.on_press(msg);
        }
        b.into()
    };

    let center_play = row![
        skip_btn(IconKind::Prev, cb.on_prev),
        Canvas::new(MiniPlayCircle {
            palette: p,
            is_playing: props.is_playing,
            on_press: cb.on_toggle_play,
        })
        .width(38.0)
        .height(38.0),
        skip_btn(IconKind::Next, cb.on_next),
    ]
    .spacing(16)
    .align_y(Alignment::Center);

    let mode_btn = button(
        container(
            text(props.mode.icon())
                .size(15)
                .font(Font::with_name("Segoe UI Symbol"))
                .color(p.accent),
        )
        .width(24.0)
        .height(24.0)
        .align_x(Alignment::Center)
        .align_y(Alignment::Center),
    )
    .padding(0)
    .style(move |_theme: &Theme, status: button::Status| {
        let h = matches!(status, button::Status::Hovered | button::Status::Pressed);
        button::Style {
            background: if h {
                Some(Background::Color(p.accent_soft))
            } else {
                None
            },
            text_color: p.accent,
            border: Border {
                radius: 5.0.into(),
                ..Default::default()
            },
            shadow: Shadow::default(),
        }
    })
    .on_press(cb.on_cycle_mode);

    let controls_row = container(
        row![
            container(fav_btn)
                .width(Length::FillPortion(1))
                .align_x(Alignment::Start),
            center_play,
            container(mode_btn)
                .width(Length::FillPortion(1))
                .align_x(Alignment::End),
        ]
        .align_y(Alignment::Center),
    )
    .width(Length::Fill)
    .padding(Padding {
        top: 6.0,
        right: 12.0,
        bottom: 10.0,
        left: 12.0,
    });

    let opaque_bg = Color {
        a: 1.0,
        ..p.bg_controls
    };
    container(
        column![
            header,
            title_row,
            progress_row,
            Space::with_height(Length::Fill),
            controls_row,
        ]
        .width(Length::Fill)
        .height(Length::Fill),
    )
    .width(Length::Fill)
    .height(Length::Fill)
    .style(move |_theme: &Theme| container::Style {
        background: Some(Background::Color(opaque_bg)),
        border: Border {
            color: p.border,
            width: 1.0,
            radius: 0.0.into(),
        },
        ..Default::default()
    })
    .into()
}
