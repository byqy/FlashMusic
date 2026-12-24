//! 应用内双色硬边界连续扫描歌词面板（50px 固定行高、360ms 可中断居中缓动、上下 18% 渐隐遮罩）

use std::time::{Duration, Instant};

use iced::event;
use iced::mouse;
use iced::touch;
use iced::widget::canvas::{self, Canvas, Frame, Geometry, Text as CanvasText};
use iced::widget::text::Wrapping;
use iced::widget::{button, column, container, row, Space};
use iced::{
    Alignment, Background, Border, Element, Length, Point, Rectangle, Renderer, Shadow, Theme,
};

use crate::i18n::Texts;
use crate::ui::theme::{
    font_regular, font_semibold, scale_alpha, ui_text as text, LyricAlign, LyricHighlightMode,
    UiPalette,
};
use crate::ui::views::plugin_modal::MountedSlotItem;
use crate::utils::lyrics::{lyric_fill_progress, LyricLine};

/// 歌词行固定槽高（像素，原生基线默认值；实际行高由 `UiPalette.tokens.lyric_line_height` 动态提供）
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
    pub plugin_slots: &'a [MountedSlotItem],
    pub has_context_menu_slots: bool,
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
    has_context_menu_slots: bool,
    on_context_menu: fn(f32, f32) -> M,
    /// 当前主题动态行高（默认 50px）
    line_height: f32,
}

#[derive(Default)]
struct LyricsCanvasState {
    hovered_line: Option<usize>,
    touch_id: Option<touch::Finger>,
    touch_start: Point,
    touch_last_y: f32,
    touch_dragged: bool,
    last_touch_at: Option<Instant>,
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
            let idx_f = ((rel_y - bounds.height * 0.5 + self.scroll_y) / self.line_height).round();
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
                if state
                    .last_touch_at
                    .is_some_and(|t| t.elapsed() < Duration::from_millis(180))
                {
                    return (event::Status::Ignored, None);
                }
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
            canvas::Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Right))
                if self.has_context_menu_slots =>
            {
                if let Some(pos) = cursor.position() {
                    if bounds.contains(pos) {
                        return (
                            event::Status::Captured,
                            Some((self.on_context_menu)(pos.x, pos.y)),
                        );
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
            canvas::Event::Touch(touch::Event::FingerPressed { id, position }) => {
                if bounds.contains(position) {
                    state.touch_id = Some(id);
                    state.touch_start = position;
                    state.touch_last_y = position.y;
                    state.touch_dragged = false;
                    state.last_touch_at = Some(Instant::now());
                }
            }
            canvas::Event::Touch(touch::Event::FingerMoved { id, position })
                if state.touch_id == Some(id) =>
            {
                let total_dy = (position.y - state.touch_start.y).abs();
                let total_dx = (position.x - state.touch_start.x).abs();
                if !state.touch_dragged && total_dy > 8.0 && total_dy >= total_dx {
                    state.touch_dragged = true;
                }
                if state.touch_dragged {
                    let dy = state.touch_last_y - position.y;
                    state.touch_last_y = position.y;
                    state.last_touch_at = Some(Instant::now());
                    return (event::Status::Captured, Some((self.on_wheel)(dy)));
                }
            }
            canvas::Event::Touch(touch::Event::FingerLifted { id, position })
                if state.touch_id == Some(id) =>
            {
                let dragged = state.touch_dragged;
                state.touch_id = None;
                state.touch_dragged = false;
                state.last_touch_at = Some(Instant::now());
                if dragged {
                    return (event::Status::Captured, None);
                }
                if bounds.contains(position) {
                    if let Some(idx) = hit_line(position) {
                        return (
                            event::Status::Captured,
                            Some((self.on_seek)(self.lyrics[idx].time)),
                        );
                    }
                }
            }
            canvas::Event::Touch(touch::Event::FingerLost { id, .. })
                if state.touch_id == Some(id) =>
            {
                state.touch_id = None;
                state.touch_dragged = false;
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
        cursor: mouse::Cursor,
    ) -> Vec<Geometry> {
        if bounds.width <= 1.0 || bounds.height <= 1.0 {
            return Vec::new();
        }
        let mut frame = Frame::new(renderer, bounds.size());
        let w = bounds.width;
        let h = bounds.height;
        let p = self.palette;
        let ease = 1.0 - (1.0 - self.anim_progress.clamp(0.0, 1.0)).powi(3);

        let fade_h = (h * p.tokens.lyric_fade_mask_ratio).max(1.0);
        let line_h = self.line_height;
        let played_from = p.lyric_played_from.unwrap_or(p.brand_from);
        let played_to = p.lyric_played_to.unwrap_or(p.brand_to);
        let inactive_col = p.lyric_inactive_color.unwrap_or(p.text_tertiary);
        let active_col = p.lyric_active_color.unwrap_or(played_to);
        let inactive_op_scale = p.tokens.lyric_inactive_opacity / 0.42;
        let left_align = p.tokens.lyric_align == LyricAlign::Left;
        let solid_highlight = p.tokens.lyric_highlight_mode == LyricHighlightMode::SolidHighlight;
        let h_align = if left_align {
            iced::alignment::Horizontal::Left
        } else {
            iced::alignment::Horizontal::Center
        };
        let edge_fade = |cy: f32| -> f32 {
            let d = cy.min(h - cy);
            if d <= 0.0 {
                0.0
            } else if d < fade_h {
                (d / fade_h).clamp(0.0, 1.0)
            } else {
                1.0
            }
        };

        let start_idx = ((self.scroll_y - h * 0.5) / line_h).floor().max(0.0) as usize;
        let end_idx = (((self.scroll_y + h * 0.5) / line_h).ceil() as isize + 1).max(0) as usize;
        let end_idx = end_idx.min(self.lyrics.len());
        let start_idx = start_idx.min(end_idx);

        for (i, line) in self.lyrics[start_idx..end_idx]
            .iter()
            .enumerate()
            .map(|(off, l)| (start_idx + off, l))
        {
            let cy = h * 0.5 + (i as f32 * line_h - self.scroll_y);
            if cy < 0.0 || cy > h {
                continue;
            }
            let fade = edge_fade(cy);
            if fade <= 0.01 {
                continue;
            }
            let is_active = i as isize == self.active_index;
            let is_prev =
                i as isize == self.prev_active_index && self.prev_active_index != self.active_index;
            let is_hovered =
                cursor.position().is_some() && state.hovered_line == Some(i) && !is_active;

            let base_font_size = if is_active {
                15.0 * (1.0 + (p.tokens.lyric_active_scale - 1.0) * ease)
            } else if is_prev {
                15.0 * (1.0 + (p.tokens.lyric_active_scale - 1.0) * (1.0 - ease))
            } else {
                15.0
            };
            let font_size = crate::ui::theme::fs(base_font_size);
            let font = if is_active {
                font_semibold()
            } else {
                font_regular()
            };

            let anchor_x = if left_align { 16.0 } else { w * 0.5 };
            if is_active {
                let next_time = self.lyrics.get(i + 1).map(|l| l.time);
                let fill = lyric_fill_progress(self.position, line.time, next_time);
                let max_text_w = (w - 32.0).max(0.0);
                let text_w = estimate_text_width(&line.text, font_size).min(max_text_w);
                let x0 = if left_align {
                    16.0
                } else {
                    ((w - text_w) * 0.5).max(0.0)
                };
                let split_w = (text_w * fill).clamp(0.0, text_w);
                let line_top = cy - line_h * 0.5;

                if solid_highlight {
                    // 整句高亮模式：不做双色硬边界扫描
                    frame.fill_text(CanvasText {
                        content: line.text.clone(),
                        position: Point::new(anchor_x, cy),
                        color: scale_alpha(active_col, fade),
                        size: font_size.into(),
                        font,
                        horizontal_alignment: h_align,
                        vertical_alignment: iced::alignment::Vertical::Center,
                        ..Default::default()
                    });
                    continue;
                }

                // 左半已唱部分（played_from -> played_to 水平多段裁剪渐变，右边界严格对齐 x0 + split_w）
                if split_w > 0.5 && text_w > 0.5 {
                    const SLICES: usize = 5;
                    let sweep_end = x0 + split_w;
                    let slice_w = text_w / SLICES as f32;
                    for s in 0..SLICES {
                        let sx0 = x0 + s as f32 * slice_w;
                        if sx0 >= sweep_end {
                            break;
                        }
                        let raw_sx1 = if s + 1 == SLICES {
                            x0 + text_w
                        } else {
                            x0 + (s + 1) as f32 * slice_w + 0.5
                        };
                        let sx1 = raw_sx1.min(sweep_end);
                        let seg_w = sx1 - sx0;
                        if seg_w <= 0.25 {
                            continue;
                        }
                        let t = (s as f32 + 0.5) / SLICES as f32;
                        let grad_col = iced::Color {
                            r: played_from.r + (played_to.r - played_from.r) * t,
                            g: played_from.g + (played_to.g - played_from.g) * t,
                            b: played_from.b + (played_to.b - played_from.b) * t,
                            a: played_from.a + (played_to.a - played_from.a) * t,
                        };
                        let left_clip = Rectangle {
                            x: sx0,
                            y: line_top,
                            width: seg_w,
                            height: line_h,
                        };
                        frame.with_clip(left_clip, |f| {
                            f.fill_text(CanvasText {
                                content: line.text.clone(),
                                position: Point::new(anchor_x - left_clip.x, cy - left_clip.y),
                                color: scale_alpha(grad_col, fade),
                                size: font_size.into(),
                                font,
                                horizontal_alignment: h_align,
                                vertical_alignment: iced::alignment::Vertical::Center,
                                ..Default::default()
                            });
                        });
                    }
                }
                // 右半未唱部分（inactive_color）
                if text_w - split_w > 0.5 {
                    let right_clip = Rectangle {
                        x: x0 + split_w,
                        y: line_top,
                        width: (w - (x0 + split_w)).max(0.0),
                        height: line_h,
                    };
                    frame.with_clip(right_clip, |f| {
                        f.fill_text(CanvasText {
                            content: line.text.clone(),
                            position: Point::new(anchor_x - right_clip.x, cy - right_clip.y),
                            color: scale_alpha(inactive_col, fade),
                            size: font_size.into(),
                            font,
                            horizontal_alignment: h_align,
                            vertical_alignment: iced::alignment::Vertical::Center,
                            ..Default::default()
                        });
                    });
                }
            } else {
                let dist = (i as isize - self.active_index).abs();
                let base = if is_hovered {
                    p.text_secondary
                } else {
                    inactive_col
                };
                let alpha = if is_hovered {
                    fade
                } else if dist == 1 {
                    (0.55 * fade * inactive_op_scale).min(1.0)
                } else {
                    (0.32 * fade * inactive_op_scale).min(1.0)
                };
                frame.fill_text(CanvasText {
                    content: line.text.clone(),
                    position: Point::new(anchor_x, cy),
                    color: scale_alpha(base, alpha),
                    size: font_size.into(),
                    font,
                    horizontal_alignment: h_align,
                    vertical_alignment: iced::alignment::Vertical::Center,
                    ..Default::default()
                });
            }
        }

        vec![frame.into_geometry()]
    }
}

/// 渲染应用内歌词面板（顶部 40px 标题栏 + 双色连续扫描歌词视口或空状态）
pub fn view<'a, M: Clone + 'a>(
    props: LyricsPanelProps<'a>,
    on_seek: fn(f64) -> M,
    on_wheel: fn(f32) -> M,
    on_add_lyrics_folder: M,
    on_plugin_slot: fn(String, String) -> M,
    on_context_menu: fn(f32, f32) -> M,
) -> Element<'a, M> {
    let p = props.palette;
    let t = props.texts;

    let header = container(
        text(props.track_title.unwrap_or(t.lyrics))
            .size(crate::ui::theme::fs(13.0))
            .font(font_semibold())
            .color(p.text_secondary)
            .wrapping(Wrapping::None),
    )
    .width(Length::Fill)
    .height(40.0)
    .padding([0, 20])
    .align_y(Alignment::Center);

    let body: Element<'a, M> = if props.lyrics.is_empty() {
        let add_btn = button(
            text(t.add_lyrics_folder)
                .size(crate::ui::theme::fs(12.0))
                .color(p.accent),
        )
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

        let mut action_row = row![add_btn].spacing(8).align_y(Alignment::Center);
        // 匿名插件挂载点：lyrics.empty（无插件注册时不渲染任何元素）
        for slot in props.plugin_slots {
            let pid = slot.plugin_id.clone();
            let sid = slot.slot_id.clone();
            let slot_btn = button(
                text(slot.label.clone())
                    .size(crate::ui::theme::fs(12.0))
                    .color(p.accent),
            )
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
            .on_press(on_plugin_slot(pid, sid));
            action_row = action_row.push(slot_btn);
        }

        container(
            column![
                text(t.no_lyrics)
                    .size(crate::ui::theme::fs(15.0))
                    .color(p.text_secondary),
                text(t.no_lyrics_hint)
                    .size(crate::ui::theme::fs(12.0))
                    .color(p.text_tertiary),
                Space::with_height(6.0),
                action_row,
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
            has_context_menu_slots: props.has_context_menu_slots,
            on_context_menu,
            line_height: p.tokens.lyric_line_height,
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
