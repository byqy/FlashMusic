//! 应用内双色硬边界连续扫描歌词面板（50px 固定行高、360ms 可中断居中缓动、上下 18% 渐隐遮罩）

use iced::event;
use iced::mouse;
use iced::widget::canvas::{self, Canvas, Frame, Geometry, Gradient, Path, Text as CanvasText};
use iced::widget::{button, column, container, text, Space};
use iced::{
    Alignment, Background, Border, Element, Font, Length, Point, Rectangle, Renderer, Shadow, Size,
    Theme,
};

use crate::i18n::Texts;
use crate::ui::theme::{with_alpha, UiPalette};
use crate::utils::lyrics::{lyric_fill_progress, LyricLine};

/// 歌词行固定槽高（像素）
pub const LYRIC_LINE_HEIGHT: f32 = 50.0;

/// 应用内歌词面板视图参数
pub struct LyricsPanelProps<'a> {
    pub palette: UiPalette,
    pub texts: &'a Texts,
    pub track_title: Option<&'a str>,
    pub lyrics: &'a [LyricLine],
    pub active_index: isize,
    pub prev_active_index: isize,
    pub anim_progress: f32,
    pub scroll_y: f32,
    pub position: f64,
}

/// 歌词主体自绘 Canvas（含双色硬边界裁剪扫描、点击跳转、滚轮滚动与上下 18% 渐隐遮罩）
struct LyricsCanvas<'a, M> {
    palette: UiPalette,
    lyrics: &'a [LyricLine],
    active_index: isize,
    prev_active_index: isize,
    anim_progress: f32,
    scroll_y: f32,
    position: f64,
    on_seek: fn(f64) -> M,
    on_wheel: fn(f32) -> M,
}

#[derive(Default)]
struct LyricsCanvasState {
    hovered_line: Option<usize>,
}

/// 估算指定字号文本的水平像素宽（用于居中与裁剪扫描分割坐标）
fn estimate_text_width(s: &str, font_size: f32) -> f32 {
    s.chars()
        .map(|c| {
            if c.is_ascii() {
                font_size * 0.56
            } else {
                font_size * 1.02
            }
        })
        .sum()
}

impl<M: Clone> canvas::Program<M> for LyricsCanvas<'_, M> {
    type State = LyricsCanvasState;

    fn update(
        &self,
        state: &mut Self::State,
        event: canvas::Event,
        bounds: Rectangle,
        cursor: mouse::Cursor,
    ) -> (event::Status, Option<M>) {
        let hit_line = |pos: Point| -> Option<usize> {
            let rel_y = pos.y - bounds.y;
            let idx_f = ((rel_y - bounds.height * 0.5 + self.scroll_y) / LYRIC_LINE_HEIGHT).round();
            if idx_f >= 0.0 && (idx_f as usize) < self.lyrics.len() {
                Some(idx_f as usize)
            } else {
                None
            }
        };

        match event {
            canvas::Event::Mouse(mouse::Event::CursorMoved { position }) => {
                state.hovered_line = if bounds.contains(position) {
                    hit_line(position)
                } else {
                    None
                };
            }
            canvas::Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) => {
                if let Some(pos) = cursor.position() {
                    if bounds.contains(pos) {
                        if let Some(idx) = hit_line(pos) {
                            return (
                                event::Status::Captured,
                                Some((self.on_seek)(self.lyrics[idx].time)),
                            );
                        }
                    }
                }
            }
            canvas::Event::Mouse(mouse::Event::WheelScrolled { delta })
                if cursor.is_over(bounds) =>
            {
                let dy = match delta {
                    mouse::ScrollDelta::Lines { y, .. } => -y * 50.0,
                    mouse::ScrollDelta::Pixels { y, .. } => -y,
                };
                return (event::Status::Captured, Some((self.on_wheel)(dy)));
            }
            _ => {}
        }
        (event::Status::Ignored, None)
    }

    fn mouse_interaction(
        &self,
        state: &Self::State,
        _bounds: Rectangle,
        _cursor: mouse::Cursor,
    ) -> mouse::Interaction {
        if state.hovered_line.is_some() {
            mouse::Interaction::Pointer
        } else {
            mouse::Interaction::default()
        }
    }

    fn draw(
        &self,
        state: &Self::State,
        renderer: &Renderer,
        _theme: &Theme,
        bounds: Rectangle,
        _cursor: mouse::Cursor,
    ) -> Vec<Geometry> {
        let mut frame = Frame::new(renderer, bounds.size());
        let w = bounds.width;
        let h = bounds.height;
        let p = self.palette;
        let ease = 1.0 - (1.0 - self.anim_progress.clamp(0.0, 1.0)).powi(3);

        for (i, line) in self.lyrics.iter().enumerate() {
            let cy = h * 0.5 + (i as f32 * LYRIC_LINE_HEIGHT - self.scroll_y);
            if cy < -LYRIC_LINE_HEIGHT || cy > h + LYRIC_LINE_HEIGHT {
                continue;
            }
            let is_active = i as isize == self.active_index;
            let is_prev =
                i as isize == self.prev_active_index && self.prev_active_index != self.active_index;
            let is_hovered = state.hovered_line == Some(i) && !is_active;

            let font_size = if is_active {
                15.0 + 6.0 * ease
            } else if is_prev {
                21.0 - 6.0 * ease
            } else {
                15.0
            };
            let font = Font {
                weight: if is_active {
                    iced::font::Weight::Semibold
                } else {
                    iced::font::Weight::Normal
                },
                ..Font::with_name("Microsoft YaHei")
            };

            if is_active {
                let next_time = self.lyrics.get(i + 1).map(|l| l.time);
                let fill = lyric_fill_progress(self.position, line.time, next_time);
                let text_w = estimate_text_width(&line.text, font_size).min(w - 32.0);
                let x0 = ((w - text_w) * 0.5).max(16.0);
                let split_w = (text_w * fill).clamp(0.0, text_w);
                let line_top = cy - LYRIC_LINE_HEIGHT * 0.5;

                // 左半已唱部分（brand_to）
                if split_w > 0.5 {
                    frame.with_clip(
                        Rectangle {
                            x: x0,
                            y: line_top,
                            width: split_w,
                            height: LYRIC_LINE_HEIGHT,
                        },
                        |f| {
                            f.fill_text(CanvasText {
                                content: line.text.clone(),
                                position: Point::new(w * 0.5, cy),
                                color: p.brand_to,
                                size: font_size.into(),
                                font,
                                horizontal_alignment: iced::alignment::Horizontal::Center,
                                vertical_alignment: iced::alignment::Vertical::Center,
                                ..Default::default()
                            });
                        },
                    );
                }
                // 右半未唱部分（text_tertiary）
                if text_w - split_w > 0.5 {
                    frame.with_clip(
                        Rectangle {
                            x: x0 + split_w,
                            y: line_top,
                            width: (w - (x0 + split_w)).max(0.0),
                            height: LYRIC_LINE_HEIGHT,
                        },
                        |f| {
                            f.fill_text(CanvasText {
                                content: line.text.clone(),
                                position: Point::new(w * 0.5, cy),
                                color: p.text_tertiary,
                                size: font_size.into(),
                                font,
                                horizontal_alignment: iced::alignment::Horizontal::Center,
                                vertical_alignment: iced::alignment::Vertical::Center,
                                ..Default::default()
                            });
                        },
                    );
                }
            } else {
                let dist = (i as isize - self.active_index).abs();
                let color = if is_hovered {
                    p.text_secondary
                } else if dist == 1 {
                    with_alpha(p.text_tertiary, 0.55)
                } else {
                    with_alpha(p.text_tertiary, 0.32)
                };
                frame.fill_text(CanvasText {
                    content: line.text.clone(),
                    position: Point::new(w * 0.5, cy),
                    color,
                    size: font_size.into(),
                    font,
                    horizontal_alignment: iced::alignment::Horizontal::Center,
                    vertical_alignment: iced::alignment::Vertical::Center,
                    ..Default::default()
                });
            }
        }

        // 上下 18% 垂直渐隐遮罩（与 CSS mask-image 数学等价）
        let fade_h = (h * 0.18).max(1.0);
        let top_mask = Path::rectangle(Point::ORIGIN, Size::new(w, fade_h));
        let top_grad = canvas::gradient::Linear::new(Point::new(0.0, 0.0), Point::new(0.0, fade_h))
            .add_stop(0.0, p.bg_primary)
            .add_stop(1.0, with_alpha(p.bg_primary, 0.0));
        frame.fill(&top_mask, Gradient::Linear(top_grad));

        let bot_mask = Path::rectangle(Point::new(0.0, h - fade_h), Size::new(w, fade_h));
        let bot_grad =
            canvas::gradient::Linear::new(Point::new(0.0, h - fade_h), Point::new(0.0, h))
                .add_stop(0.0, with_alpha(p.bg_primary, 0.0))
                .add_stop(1.0, p.bg_primary);
        frame.fill(&bot_mask, Gradient::Linear(bot_grad));

        vec![frame.into_geometry()]
    }
}

/// 渲染应用内歌词面板（顶部 40px 标题栏 + 双色连续扫描歌词视口或空状态）
pub fn view<'a, M: Clone + 'a>(
    props: LyricsPanelProps<'a>,
    on_seek: fn(f64) -> M,
    on_wheel: fn(f32) -> M,
    on_add_lyrics_folder: M,
) -> Element<'a, M> {
    let p = props.palette;
    let t = props.texts;

    let header = container(
        text(props.track_title.unwrap_or(t.lyrics))
            .size(13)
            .font(Font {
                weight: iced::font::Weight::Semibold,
                ..Font::with_name("Microsoft YaHei")
            })
            .color(p.text_secondary)
            .wrapping(text::Wrapping::None),
    )
    .width(Length::Fill)
    .height(40.0)
    .padding([0, 20])
    .align_y(Alignment::Center);

    let body: Element<'a, M> = if props.lyrics.is_empty() {
        let add_btn = button(text(t.add_lyrics_folder).size(12).color(p.accent))
            .padding([6, 14])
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
                        color: p.accent,
                        width: 1.0,
                        radius: 6.0.into(),
                    },
                    shadow: Shadow::default(),
                }
            })
            .on_press(on_add_lyrics_folder);

        container(
            column![
                text(t.no_lyrics).size(15).color(p.text_secondary),
                text(t.no_lyrics_hint).size(12).color(p.text_tertiary),
                Space::with_height(6.0),
                add_btn,
            ]
            .spacing(8)
            .align_x(Alignment::Center),
        )
        .width(Length::Fill)
        .height(Length::Fill)
        .align_x(Alignment::Center)
        .align_y(Alignment::Center)
        .into()
    } else {
        Canvas::new(LyricsCanvas {
            palette: p,
            lyrics: props.lyrics,
            active_index: props.active_index,
            prev_active_index: props.prev_active_index,
            anim_progress: props.anim_progress,
            scroll_y: props.scroll_y,
            position: props.position,
            on_seek,
            on_wheel,
        })
        .width(Length::Fill)
        .height(Length::Fill)
        .into()
    };

    column![header, body]
        .width(Length::Fill)
        .height(Length::Fill)
        .into()
}
