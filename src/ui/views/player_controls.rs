//! 底部三段式播放控制栏（进度条与拖动时间气泡、曲目点击占满歌词、48px 渐变圆形主播放键、四态模式与音量）

use std::time::{Duration, Instant};

use iced::event;
use iced::mouse;
use iced::touch;
use iced::widget::canvas::{self, Canvas, Frame, Geometry, Gradient, Path, Text as CanvasText};
use iced::widget::text::Wrapping;
use iced::widget::{button, column, container, mouse_area, opaque, row, stack, tooltip, Space};
use iced::{
    Alignment, Background, Border, Color, Element, Font, Length, Padding, Point, Rectangle,
    Renderer, Shadow, Size, Theme,
};

use crate::i18n::Texts;
use crate::ui::icons::{icon_svg, IconKind};
use crate::ui::theme::{font_semibold, ui_text as text, with_alpha, UiPalette};
use crate::ui::widgets::{app_tooltip, auto_hide_scroll, playing_bars, touch_scroll};
use crate::utils::playback::{format_time, PlayMode};

/// 底部播放控制栏渲染参数
pub struct PlayerControlsProps<'a> {
    pub palette: UiPalette,
    pub texts: &'a Texts,
    pub track_title: Option<&'a str>,
    pub is_playing: bool,
    pub position: f64,
    pub duration: f64,
    pub seeking: bool,
    pub seek_preview: f64,
    pub mode: PlayMode,
    pub volume: f32,
    pub volume_hovered: bool,
    pub volume_dragging: bool,
    pub anim_elapsed_secs: f32,
    pub next_up_count: usize,
    pub next_up_open: bool,
}

/// 底部播放控制栏消息回调
pub struct PlayerControlsCallbacks<M> {
    pub on_seek_start: fn(f64) -> M,
    pub on_seek_move: fn(f64) -> M,
    pub on_seek_commit: fn(f64) -> M,
    pub on_toggle_full_lyrics: M,
    pub on_prev: M,
    pub on_toggle_play: M,
    pub on_next: M,
    pub on_cycle_mode: M,
    pub on_toggle_next_up: M,
    pub on_toggle_mute: M,
    pub on_volume_change: fn(f32, bool) -> M,
    pub on_volume_hover: fn(bool) -> M,
}

/// 进度条交互 Canvas（轨道 4px→6px，渐变填充，圆形拇指，拖动时间气泡，松手提交 seek）
struct ProgressBarCanvas<M> {
    palette: UiPalette,
    position: f64,
    duration: f64,
    seeking: bool,
    seek_preview: f64,
    on_start: fn(f64) -> M,
    on_move: fn(f64) -> M,
    on_commit: fn(f64) -> M,
}

#[derive(Default)]
struct ProgressBarState {
    hovered: bool,
}

impl<M: Clone> canvas::Program<M> for ProgressBarCanvas<M> {
    type State = ProgressBarState;

    fn update(
        &self,
        state: &mut Self::State,
        event: canvas::Event,
        bounds: Rectangle,
        cursor: mouse::Cursor,
    ) -> (event::Status, Option<M>) {
        let ratio_from_pos = |pos: Point| -> f64 {
            let w = bounds.width.max(1.0);
            ((pos.x - bounds.x) / w).clamp(0.0, 1.0) as f64
        };

        match event {
            canvas::Event::Mouse(mouse::Event::CursorMoved { position }) => {
                state.hovered = bounds.contains(position);
                if self.seeking && self.duration > 0.0 {
                    let sec = ratio_from_pos(position) * self.duration;
                    return (event::Status::Captured, Some((self.on_move)(sec)));
                }
            }
            canvas::Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) => {
                if let Some(pos) = cursor.position_in(bounds) {
                    if self.duration > 0.0 {
                        let ratio = (pos.x / bounds.width.max(1.0)).clamp(0.0, 1.0) as f64;
                        let sec = ratio * self.duration;
                        return (event::Status::Captured, Some((self.on_start)(sec)));
                    }
                }
            }
            canvas::Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left))
                if self.seeking =>
            {
                let sec = cursor
                    .position()
                    .map(|p| ratio_from_pos(p) * self.duration)
                    .unwrap_or(self.seek_preview);
                return (event::Status::Captured, Some((self.on_commit)(sec)));
            }
            canvas::Event::Touch(touch::Event::FingerPressed { position, .. }) => {
                if bounds.contains(position) && self.duration > 0.0 {
                    state.hovered = true;
                    let sec = ratio_from_pos(position) * self.duration;
                    return (event::Status::Captured, Some((self.on_start)(sec)));
                }
            }
            canvas::Event::Touch(touch::Event::FingerMoved { position, .. })
                if self.seeking && self.duration > 0.0 =>
            {
                let sec = ratio_from_pos(position) * self.duration;
                return (event::Status::Captured, Some((self.on_move)(sec)));
            }
            canvas::Event::Touch(
                touch::Event::FingerLifted { position, .. }
                | touch::Event::FingerLost { position, .. },
            ) if self.seeking => {
                state.hovered = false;
                let sec = ratio_from_pos(position) * self.duration;
                return (event::Status::Captured, Some((self.on_commit)(sec)));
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
        if self.duration > 0.0 && (state.hovered || self.seeking) {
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
        let active = state.hovered || self.seeking;
        let base_track_h = self.palette.tokens.progress_height;
        let track_h = if active {
            base_track_h + 2.0
        } else {
            base_track_h
        };
        let track_y = bounds.height - 10.0 - track_h * 0.5;
        let w = bounds.width.max(1.0);
        let cur = if self.seeking {
            self.seek_preview
        } else {
            self.position
        };
        let ratio = if self.duration > 0.0 {
            (cur / self.duration).clamp(0.0, 1.0) as f32
        } else {
            0.0
        };
        let fill_w = (w * ratio).clamp(0.0, w);

        // 1. 未播底轨（半径取 track_h * 0.45 避免 radius == height/2 的弧线退化）
        let r = (track_h * 0.45).into();
        let bg_track = Path::rounded_rectangle(Point::new(0.0, track_y), Size::new(w, track_h), r);
        frame.fill(&bg_track, self.palette.track_bg);

        // 2. 已播渐变填充
        if fill_w > 0.5 {
            let fg_r = (track_h * 0.45).min(fill_w * 0.45).into();
            let fg_track =
                Path::rounded_rectangle(Point::new(0.0, track_y), Size::new(fill_w, track_h), fg_r);
            let grad = canvas::gradient::Linear::new(Point::new(0.0, 0.0), Point::new(w, 0.0))
                .add_stop(0.0, self.palette.brand_from)
                .add_stop(1.0, self.palette.brand_to);
            frame.fill(&fg_track, Gradient::Linear(grad));
        }

        // 3. 进度条拇指（dot 圆形 / bar 竖条 / hover_only 悬停才露）
        let thumb_style = self.palette.tokens.progress_thumb;
        let show_thumb = thumb_style != crate::ui::theme::ProgressThumb::HoverOnly || active;
        let thumb_r = if active { 7.2_f32 } else { 6.0_f32 };
        let thumb_cx = fill_w.clamp(thumb_r, (w - thumb_r).max(thumb_r));
        let thumb_cy = track_y + track_h * 0.5;
        if show_thumb {
            if thumb_style == crate::ui::theme::ProgressThumb::Bar {
                let bar = Path::rounded_rectangle(
                    Point::new(thumb_cx - 2.0, thumb_cy - 7.0),
                    Size::new(4.0, 14.0),
                    2.0.into(),
                );
                frame.fill(&bar, self.palette.accent);
            } else {
                let thumb = Path::circle(Point::new(thumb_cx, thumb_cy), thumb_r);
                let thumb_grad = canvas::gradient::Linear::new(
                    Point::new(thumb_cx - thumb_r, thumb_cy - thumb_r),
                    Point::new(thumb_cx + thumb_r, thumb_cy + thumb_r),
                )
                .add_stop(0.0, self.palette.brand_from)
                .add_stop(1.0, self.palette.brand_to);
                frame.fill(&thumb, Gradient::Linear(thumb_grad));
            }
        }

        // 4. 拖动悬浮时间预览气泡（仅 seeking == true 时显示）
        if self.seeking && self.duration > 0.0 {
            let label = format_time(self.seek_preview);
            let bubble_w = 42.0_f32;
            let bubble_h = 18.0_f32;
            let bx = (thumb_cx - bubble_w * 0.5).clamp(0.0, (w - bubble_w).max(0.0));
            let by = (thumb_cy - thumb_r - 14.0 - bubble_h * 0.5).max(0.0);
            let bubble = Path::rounded_rectangle(
                Point::new(bx, by),
                Size::new(bubble_w, bubble_h),
                4.0.into(),
            );
            frame.fill(&bubble, self.palette.bg_elevated);
            frame.fill_text(CanvasText {
                content: label,
                position: Point::new(bx + bubble_w * 0.5, by + bubble_h * 0.5),
                color: self.palette.text_primary,
                size: 10.0.into(),
                font: Font::with_name("Segoe UI"),
                horizontal_alignment: iced::alignment::Horizontal::Center,
                vertical_alignment: iced::alignment::Vertical::Center,
                ..Default::default()
            });
        }

        vec![frame.into_geometry()]
    }
}

/// 48px 渐变圆形主播放/暂停按钮 Canvas（含光晕阴影与悬停 1.06x 放大）
struct PlayCircleCanvas<M> {
    palette: UiPalette,
    is_playing: bool,
    on_press: M,
}

#[derive(Default)]
struct PlayCircleState {
    hovered: bool,
    last_touch_press: Option<Instant>,
}

impl<M: Clone> canvas::Program<M> for PlayCircleCanvas<M> {
    type State = PlayCircleState;

    fn update(
        &self,
        state: &mut Self::State,
        event: canvas::Event,
        bounds: Rectangle,
        cursor: mouse::Cursor,
    ) -> (event::Status, Option<M>) {
        let hit_circle = |pos: Point| -> bool {
            let cx = bounds.x + bounds.width * 0.5;
            let cy = bounds.y + bounds.height * 0.5 - 1.0;
            let dx = pos.x - cx;
            let dy = pos.y - cy;
            dx * dx + dy * dy <= 25.5 * 25.5
        };
        match event {
            canvas::Event::Mouse(mouse::Event::CursorMoved { position }) => {
                state.hovered = hit_circle(position);
            }
            canvas::Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) => {
                if state
                    .last_touch_press
                    .is_some_and(|t| t.elapsed() < Duration::from_millis(180))
                {
                    return (event::Status::Ignored, None);
                }
                if let Some(pos) = cursor.position() {
                    if hit_circle(pos) {
                        return (event::Status::Captured, Some(self.on_press.clone()));
                    }
                }
            }
            canvas::Event::Touch(touch::Event::FingerPressed { position, .. })
                if hit_circle(position) =>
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
        state: &Self::State,
        _bounds: Rectangle,
        _cursor: mouse::Cursor,
    ) -> mouse::Interaction {
        if state.hovered {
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
        let cx = bounds.width * 0.5;
        let cy = bounds.height * 0.5 - 1.0;
        let r = if state.hovered { 25.0_f32 } else { 23.5_f32 };
        let tokens = self.palette.tokens;
        let style = tokens.play_button_style;
        let icon_col = match style {
            crate::ui::theme::PlayButtonStyle::Outline => self.palette.accent,
            crate::ui::theme::PlayButtonStyle::Glass => self.palette.text_primary,
            _ => Color::WHITE,
        };

        // 多层同心柔光投影（轻盈通透，无生硬硬边；play_button_glow 0 时与原生基线完全一致）
        let glow_scale = 1.0 + 4.0 * tokens.play_button_glow;
        let max_glow = (if state.hovered { 0.042_f32 } else { 0.026_f32 }) * glow_scale;
        let steps = 6usize;
        for i in 0..steps {
            let t = (i + 1) as f32 / steps as f32;
            let spread = 0.8 + t * 4.0;
            let y_off = 0.8 + t * 2.0;
            let a = max_glow * (1.0 - t * 0.80);
            let glow = Path::circle(Point::new(cx, cy + y_off), r + spread);
            frame.fill(&glow, with_alpha(self.palette.brand_from, a));
        }

        // 播放键主体（默认 135° 品牌渐变实心圆；支持 solid / outline / glass 与自定义圆角）
        let shape = if let Some(rad) = tokens.play_button_radius {
            Path::rounded_rectangle(
                Point::new(cx - r, cy - r),
                Size::new(r * 2.0, r * 2.0),
                rad.into(),
            )
        } else {
            Path::circle(Point::new(cx, cy), r)
        };
        match style {
            crate::ui::theme::PlayButtonStyle::Solid => {
                frame.fill(&shape, self.palette.accent);
            }
            crate::ui::theme::PlayButtonStyle::Outline => {
                frame.stroke(
                    &shape,
                    canvas::Stroke::default()
                        .with_color(self.palette.accent)
                        .with_width(2.0),
                );
            }
            crate::ui::theme::PlayButtonStyle::Glass => {
                frame.fill(&shape, with_alpha(self.palette.glass_highlight, 0.35));
                frame.stroke(
                    &shape,
                    canvas::Stroke::default()
                        .with_color(self.palette.glass_highlight)
                        .with_width(1.0),
                );
            }
            _ => {
                let grad = canvas::gradient::Linear::new(
                    Point::new(cx - r, cy - r),
                    Point::new(cx + r, cy + r),
                )
                .add_stop(0.0, self.palette.brand_from)
                .add_stop(1.0, self.palette.brand_to);
                frame.fill(&shape, Gradient::Linear(grad));
            }
        }

        // 中心圆润播放三角 / 紧凑暂停双竖（与原版视觉重心一致）
        if self.is_playing {
            let left_bar = Path::rounded_rectangle(
                Point::new(cx - 5.2, cy - 6.2),
                Size::new(3.4, 12.4),
                1.0.into(),
            );
            let right_bar = Path::rounded_rectangle(
                Point::new(cx + 1.8, cy - 6.2),
                Size::new(3.4, 12.4),
                1.0.into(),
            );
            frame.fill(&left_bar, icon_col);
            frame.fill(&right_bar, icon_col);
        } else {
            // 视觉重心略偏右居中 + 1.6px 圆角描边柔化三顶点
            let tri = Path::new(|b| {
                b.move_to(Point::new(cx - 4.0, cy - 6.2));
                b.line_to(Point::new(cx + 6.6, cy));
                b.line_to(Point::new(cx - 4.0, cy + 6.2));
                b.close();
            });
            frame.fill(&tri, icon_col);
            frame.stroke(
                &tri,
                canvas::Stroke::default()
                    .with_color(icon_col)
                    .with_width(1.6)
                    .with_line_join(canvas::LineJoin::Round),
            );
        }

        vec![frame.into_geometry()]
    }
}

/// 56px 音量滑轨 Canvas（轨道 4px→6px，拇指 10px→13px）
struct VolumeSliderCanvas<M> {
    palette: UiPalette,
    volume: f32,
    dragging: bool,
    on_change: fn(f32, bool) -> M,
}

#[derive(Default)]
struct VolumeSliderState {
    hovered: bool,
}

impl<M: Clone> canvas::Program<M> for VolumeSliderCanvas<M> {
    type State = VolumeSliderState;

    fn update(
        &self,
        state: &mut Self::State,
        event: canvas::Event,
        bounds: Rectangle,
        cursor: mouse::Cursor,
    ) -> (event::Status, Option<M>) {
        let vol_from_x =
            |x: f32| -> f32 { ((x - bounds.x) / bounds.width.max(1.0)).clamp(0.0, 1.0) };
        match event {
            canvas::Event::Mouse(mouse::Event::CursorMoved { position }) => {
                state.hovered = bounds.contains(position);
                if self.dragging {
                    return (
                        event::Status::Captured,
                        Some((self.on_change)(vol_from_x(position.x), true)),
                    );
                }
            }
            canvas::Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) => {
                if let Some(pos) = cursor.position() {
                    if bounds.contains(pos) {
                        return (
                            event::Status::Captured,
                            Some((self.on_change)(vol_from_x(pos.x), true)),
                        );
                    }
                }
            }
            canvas::Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left))
                if self.dragging =>
            {
                let v = cursor
                    .position()
                    .map(|p| vol_from_x(p.x))
                    .unwrap_or(self.volume);
                return (event::Status::Captured, Some((self.on_change)(v, false)));
            }
            canvas::Event::Touch(touch::Event::FingerPressed { position, .. }) => {
                if bounds.contains(position) {
                    state.hovered = true;
                    return (
                        event::Status::Captured,
                        Some((self.on_change)(vol_from_x(position.x), true)),
                    );
                }
            }
            canvas::Event::Touch(touch::Event::FingerMoved { position, .. }) if self.dragging => {
                return (
                    event::Status::Captured,
                    Some((self.on_change)(vol_from_x(position.x), true)),
                );
            }
            canvas::Event::Touch(
                touch::Event::FingerLifted { position, .. }
                | touch::Event::FingerLost { position, .. },
            ) if self.dragging => {
                state.hovered = false;
                return (
                    event::Status::Captured,
                    Some((self.on_change)(vol_from_x(position.x), false)),
                );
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
        if state.hovered || self.dragging {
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
        let active = state.hovered || self.dragging;
        let track_h = if active { 6.0_f32 } else { 4.0_f32 };
        let cy = bounds.height * 0.5;
        let w = bounds.width.max(1.0);
        let fill_w = (w * self.volume.clamp(0.0, 1.0)).clamp(0.0, w);

        let r = (track_h * 0.45).into();
        let bg = Path::rounded_rectangle(
            Point::new(0.0, cy - track_h * 0.5),
            Size::new(w, track_h),
            r,
        );
        frame.fill(&bg, self.palette.track_bg);

        if fill_w > 0.5 {
            let fg_r = (track_h * 0.45).min(fill_w * 0.45).into();
            let fg = Path::rounded_rectangle(
                Point::new(0.0, cy - track_h * 0.5),
                Size::new(fill_w, track_h),
                fg_r,
            );
            let fg_grad = canvas::gradient::Linear::new(Point::new(0.0, 0.0), Point::new(w, 0.0))
                .add_stop(0.0, self.palette.brand_from)
                .add_stop(1.0, self.palette.brand_to);
            frame.fill(&fg, Gradient::Linear(fg_grad));
        }

        let thumb_r = if active { 6.5_f32 } else { 5.0_f32 };
        let cx = fill_w.clamp(thumb_r, (w - thumb_r).max(thumb_r));
        let thumb_grad = canvas::gradient::Linear::new(
            Point::new(cx - thumb_r, cy - thumb_r),
            Point::new(cx + thumb_r, cy + thumb_r),
        )
        .add_stop(0.0, self.palette.brand_from)
        .add_stop(1.0, self.palette.brand_to);
        frame.fill(
            &Path::circle(Point::new(cx, cy), thumb_r),
            Gradient::Linear(thumb_grad),
        );

        vec![frame.into_geometry()]
    }
}

/// 控制区左侧 18×18 主题色 135° 明度渐变音符 Canvas
struct MusicNoteGradientCanvas {
    brand_from: Color,
    brand_to: Color,
}

impl<M> canvas::Program<M> for MusicNoteGradientCanvas {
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
        let s = bounds.width.min(bounds.height) / 24.0;
        let grad = canvas::gradient::Linear::new(
            Point::new(0.0, 0.0),
            Point::new(bounds.width, bounds.height),
        )
        .add_stop(0.0, self.brand_from)
        .add_stop(1.0, self.brand_to);
        let stroke = canvas::Stroke {
            style: canvas::Style::Gradient(Gradient::Linear(grad)),
            width: 1.7 * s,
            line_cap: canvas::LineCap::Round,
            line_join: canvas::LineJoin::Round,
            ..Default::default()
        };

        let stem = Path::new(|b| {
            b.move_to(Point::new(9.0 * s, 18.0 * s));
            b.line_to(Point::new(9.0 * s, 5.0 * s));
            b.line_to(Point::new(21.0 * s, 3.0 * s));
            b.line_to(Point::new(21.0 * s, 16.0 * s));
        });
        frame.stroke(&stem, stroke);
        frame.stroke(
            &Path::circle(Point::new(6.0 * s, 18.0 * s), 3.0 * s),
            stroke,
        );
        frame.stroke(
            &Path::circle(Point::new(18.0 * s, 16.0 * s), 3.0 * s),
            stroke,
        );

        vec![frame.into_geometry()]
    }
}

/// 渲染底部三段式播放控制栏
pub fn view<'a, M: Clone + 'a>(
    props: PlayerControlsProps<'a>,
    cb: PlayerControlsCallbacks<M>,
) -> Element<'a, M> {
    let p = props.palette;
    let t = props.texts;
    let has_track = props.track_title.is_some();

    // ---- 第一行：独立进度行 ----
    let display_pos = if props.seeking {
        props.seek_preview
    } else {
        props.position
    };
    let progress_row = row![
        container(
            text(format_time(display_pos))
                .size(crate::ui::theme::fs(11.0))
                .font(Font::with_name("Segoe UI"))
                .color(p.text_tertiary),
        )
        .width(34.0)
        .align_x(Alignment::Start)
        .padding(Padding {
            top: 10.0,
            right: 0.0,
            bottom: 0.0,
            left: 0.0,
        }),
        Canvas::new(ProgressBarCanvas {
            palette: p,
            position: props.position,
            duration: props.duration,
            seeking: props.seeking,
            seek_preview: props.seek_preview,
            on_start: cb.on_seek_start,
            on_move: cb.on_seek_move,
            on_commit: cb.on_seek_commit,
        })
        .width(Length::Fill)
        .height(28.0),
        container(
            text(format_time(props.duration))
                .size(crate::ui::theme::fs(11.0))
                .font(Font::with_name("Segoe UI"))
                .color(p.text_tertiary),
        )
        .width(34.0)
        .align_x(Alignment::End)
        .padding(Padding {
            top: 10.0,
            right: 0.0,
            bottom: 0.0,
            left: 0.0,
        }),
    ]
    .spacing(12)
    .align_y(Alignment::Center);

    // ---- 第二行：三段式控制栏 ----
    // 1. 左区：曲目信息（有曲时点击切换状态 3 占满歌词）
    let left_info: Element<'a, M> = if let Some(title) = props.track_title {
        let icon_box: Element<'a, M> = if props.is_playing {
            playing_bars(14.0, p.accent, props.anim_elapsed_secs, true)
        } else {
            Canvas::new(MusicNoteGradientCanvas {
                brand_from: p.brand_from,
                brand_to: p.brand_to,
            })
            .width(18.0)
            .height(18.0)
            .into()
        };
        let info_btn = button(
            row![
                container(icon_box)
                    .width(22.0)
                    .height(22.0)
                    .align_x(Alignment::Center)
                    .align_y(Alignment::Center),
                text(title)
                    .size(crate::ui::theme::fs(13.0))
                    .font(font_semibold())
                    .color(p.text_primary)
                    .wrapping(Wrapping::None)
                    .width(Length::Fill),
            ]
            .spacing(10)
            .align_y(Alignment::Center),
        )
        .padding(0)
        .style(move |_theme: &Theme, status: button::Status| {
            let hovered = matches!(status, button::Status::Hovered | button::Status::Pressed);
            button::Style {
                background: None,
                text_color: if hovered {
                    with_alpha(p.text_primary, 0.75)
                } else {
                    p.text_primary
                },
                border: Border::default(),
                shadow: Shadow::default(),
            }
        })
        .on_press(cb.on_toggle_full_lyrics);

        app_tooltip(p, info_btn, t.lyrics, tooltip::Position::Top)
    } else {
        container(
            text(t.no_songs)
                .size(crate::ui::theme::fs(12.0))
                .color(p.text_tertiary),
        )
        .height(40.0)
        .align_y(Alignment::Center)
        .into()
    };

    let left_col = container(left_info)
        .width(Length::FillPortion(1))
        .align_x(Alignment::Start);

    // 2. 中区：上一首 + 48px 渐变圆钮 + 下一首
    let skip_btn = |icon: IconKind, tip: &'a str, msg: M| -> Element<'a, M> {
        let color = if has_track {
            p.text_secondary
        } else {
            with_alpha(p.text_tertiary, 0.35)
        };
        let mut b = button(
            container(icon_svg(icon, 18.0, color))
                .width(28.0)
                .height(28.0)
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
                text_color: if h { p.text_primary } else { color },
                border: Border {
                    radius: 6.0.into(),
                    ..Default::default()
                },
                shadow: Shadow::default(),
            }
        });
        if has_track {
            b = b.on_press(msg);
        }
        app_tooltip(p, b, tip, tooltip::Position::Top)
    };

    let play_circle = app_tooltip(
        p,
        Canvas::new(PlayCircleCanvas {
            palette: p,
            is_playing: props.is_playing,
            on_press: cb.on_toggle_play,
        })
        .width(64.0)
        .height(60.0),
        if props.is_playing { t.pause } else { t.play },
        tooltip::Position::Top,
    );

    let center_controls = row![
        skip_btn(IconKind::Prev, t.previous, cb.on_prev),
        play_circle,
        skip_btn(IconKind::Next, t.next, cb.on_next),
    ]
    .spacing(8)
    .align_y(Alignment::Center);

    // 3. 右区：单按钮三态模式 + 音量组
    let mode_tip = match props.mode {
        PlayMode::LoopAll => t.mode_loop_all,
        PlayMode::LoopOne => t.mode_loop_one,
        PlayMode::Shuffle => t.mode_shuffle,
    };
    let mode_btn = app_tooltip(
        p,
        button(
            container(
                text(props.mode.icon())
                    .size(15)
                    .font(Font::with_name("Segoe UI Symbol"))
                    .color(p.accent),
            )
            .width(30.0)
            .height(30.0)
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
                    radius: 6.0.into(),
                    ..Default::default()
                },
                shadow: Shadow::default(),
            }
        })
        .on_press(cb.on_cycle_mode),
        mode_tip,
        tooltip::Position::Top,
    );

    let vol_icon = if props.volume <= 0.001 {
        IconKind::VolumeMute
    } else if props.volume <= 0.5 {
        IconKind::VolumeLow
    } else {
        IconKind::VolumeHigh
    };
    let vol_btn = app_tooltip(
        p,
        button(
            container(icon_svg(vol_icon, 16.0, p.text_secondary))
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
        .on_press(cb.on_toggle_mute),
        if props.volume <= 0.001 {
            t.volume
        } else {
            t.mute
        },
        tooltip::Position::Top,
    );

    let vol_pct_text = if props.volume_hovered || props.volume_dragging {
        format!("{}", (props.volume * 100.0).round() as u32)
    } else {
        String::new()
    };

    let vol_group = mouse_area(
        row![
            vol_btn,
            Canvas::new(VolumeSliderCanvas {
                palette: p,
                volume: props.volume,
                dragging: props.volume_dragging,
                on_change: cb.on_volume_change,
            })
            .width(56.0)
            .height(20.0),
            container(
                text(vol_pct_text)
                    .size(crate::ui::theme::fs(10.0))
                    .font(Font::with_name("Segoe UI"))
                    .color(p.text_tertiary),
            )
            .width(22.0)
            .align_x(Alignment::End),
        ]
        .spacing(6)
        .align_y(Alignment::Center),
    )
    .on_enter((cb.on_volume_hover)(true))
    .on_exit((cb.on_volume_hover)(false));

    let mut right_row = row![].spacing(10).align_y(Alignment::Center);
    if props.next_up_count > 0 {
        let is_open = props.next_up_open;
        let queue_btn = app_tooltip(
            p,
            button(
                row![
                    icon_svg(IconKind::PlayNext, 14.0, p.accent),
                    text(props.next_up_count.to_string())
                        .size(crate::ui::theme::fs(11.0))
                        .font(font_semibold())
                        .color(p.accent),
                ]
                .spacing(4)
                .align_y(Alignment::Center),
            )
            .padding([4, 8])
            .style(move |_theme: &Theme, status: button::Status| {
                let h =
                    is_open || matches!(status, button::Status::Hovered | button::Status::Pressed);
                button::Style {
                    background: Some(Background::Color(if h {
                        p.accent_soft
                    } else {
                        with_alpha(p.accent, 0.10)
                    })),
                    text_color: p.accent,
                    border: Border {
                        radius: 6.0.into(),
                        ..Default::default()
                    },
                    shadow: Shadow::default(),
                }
            })
            .on_press(cb.on_toggle_next_up),
            t.next_up_queue_title,
            tooltip::Position::Top,
        );
        right_row = right_row.push(queue_btn);
    }
    right_row = right_row.push(mode_btn).push(vol_group);

    let right_col = container(right_row)
        .width(Length::FillPortion(1))
        .align_x(Alignment::End);

    let main_row = row![left_col, center_controls, right_col]
        .align_y(Alignment::Center)
        .width(Length::Fill);

    let top_border = container(Space::with_height(1.0))
        .width(Length::Fill)
        .height(1.0)
        .style(move |_theme: &Theme| container::Style {
            background: Some(Background::Color(p.border)),
            ..Default::default()
        });

    column![
        top_border,
        container(column![progress_row, main_row].spacing(6))
            .width(Length::Fill)
            .padding(Padding {
                top: 4.0,
                right: 20.0,
                bottom: 14.0,
                left: 20.0,
            })
            .style(move |_theme: &Theme| container::Style {
                background: Some(Background::Color(p.bg_controls)),
                ..Default::default()
            }),
    ]
    .width(Length::Fill)
    .into()
}

/// 底部控制栏上方浮出的「待播放队列」弹出面板（支持查看顺序、点击立即播、单条移除与一键清空）
#[allow(clippy::too_many_arguments)]
pub fn view_next_up_popover<'a, M: Clone + 'a>(
    p: UiPalette,
    t: &'a Texts,
    items: Vec<(usize, String)>,
    on_close: M,
    on_play_at: fn(usize) -> M,
    on_remove_at: fn(usize) -> M,
    on_clear: M,
) -> Element<'a, M> {
    let count = items.len();
    let header_title = text(format!("{} ({})", t.next_up_queue_title, count))
        .size(crate::ui::theme::fs(12.0))
        .font(font_semibold())
        .color(p.text_primary);

    let mut header = row![header_title, Space::with_width(Length::Fill)]
        .align_y(Alignment::Center)
        .padding(Padding {
            top: 8.0,
            right: 10.0,
            bottom: 6.0,
            left: 12.0,
        });
    if count > 0 {
        let clear_btn = button(
            text(t.next_up_clear)
                .size(crate::ui::theme::fs(11.0))
                .color(p.accent),
        )
        .padding([2, 6])
        .style(move |_t, status| button::Style {
            background: if matches!(status, button::Status::Hovered | button::Status::Pressed) {
                Some(Background::Color(p.accent_soft))
            } else {
                None
            },
            text_color: p.accent,
            border: Border {
                radius: 4.0.into(),
                ..Default::default()
            },
            shadow: Shadow::default(),
        })
        .on_press(on_clear);
        header = header.push(clear_btn);
    }

    let list_body: Element<'a, M> = if items.is_empty() {
        container(
            text(t.next_up_empty)
                .size(crate::ui::theme::fs(12.0))
                .color(p.text_tertiary),
        )
        .width(Length::Fill)
        .padding([18, 12])
        .align_x(Alignment::Center)
        .into()
    } else {
        let mut col = column![].spacing(2).padding([4, 6]).width(Length::Fill);
        for (idx, title) in items {
            let play_btn = button(
                row![
                    text(format!("{}.", idx + 1))
                        .size(crate::ui::theme::fs(11.0))
                        .color(p.text_tertiary),
                    text(title)
                        .size(crate::ui::theme::fs(12.0))
                        .color(p.text_primary)
                        .wrapping(Wrapping::None)
                        .width(Length::Fill),
                ]
                .spacing(6)
                .align_y(Alignment::Center)
                .width(Length::Fill),
            )
            .width(Length::Fill)
            .padding([5, 6])
            .style(move |_t, status| button::Style {
                background: if matches!(status, button::Status::Hovered | button::Status::Pressed) {
                    Some(Background::Color(p.hover))
                } else {
                    None
                },
                text_color: p.text_primary,
                border: Border {
                    radius: 5.0.into(),
                    ..Default::default()
                },
                shadow: Shadow::default(),
            })
            .on_press(on_play_at(idx));

            let del_btn = button(
                container(icon_svg(IconKind::Cross, 13.0, p.text_tertiary))
                    .width(22.0)
                    .height(22.0)
                    .align_x(Alignment::Center)
                    .align_y(Alignment::Center),
            )
            .padding(0)
            .style(move |_t, status| button::Style {
                background: if matches!(status, button::Status::Hovered | button::Status::Pressed) {
                    Some(Background::Color(p.hover))
                } else {
                    None
                },
                text_color: p.text_tertiary,
                border: Border {
                    radius: 4.0.into(),
                    ..Default::default()
                },
                shadow: Shadow::default(),
            })
            .on_press(on_remove_at(idx));

            col = col.push(
                row![play_btn, del_btn]
                    .spacing(4)
                    .align_y(Alignment::Center)
                    .width(Length::Fill),
            );
        }
        touch_scroll(
            auto_hide_scroll(p, col, true, 6.0).height(Length::Shrink),
            true,
        )
    };

    let divider = container(Space::with_height(1.0))
        .width(Length::Fill)
        .height(1.0)
        .style(move |_t| container::Style {
            background: Some(Background::Color(p.border)),
            ..Default::default()
        });

    // 与歌单弹出菜单/右键菜单保持一致：使用 bg_elevated + border_strong + Shadow::default()
    // 避免 iced_tiny_skia 在非零 Shadow blur_radius 下的软件阴影覆盖与高 DPI 渲染异常
    let card = opaque(
        container(column![header, divider, container(list_body).max_height(220.0)].width(268.0))
            .style(move |_t| container::Style {
                background: Some(Background::Color(p.bg_elevated)),
                border: Border {
                    color: p.border_strong,
                    width: 1.0,
                    radius: 8.0.into(),
                },
                shadow: Shadow::default(),
                ..Default::default()
            }),
    );

    // 透明遮罩用于点击外部自动关闭，卡片置于独立的 Stack 顶层并抬高至控制栏（约 105px）之上
    let backdrop = mouse_area(
        container(Space::new(Length::Fill, Length::Fill))
            .width(Length::Fill)
            .height(Length::Fill),
    )
    .on_press(on_close);

    let positioned = container(card)
        .width(Length::Fill)
        .height(Length::Fill)
        .align_x(Alignment::End)
        .align_y(Alignment::End)
        .padding(Padding {
            top: 8.0,
            right: 20.0,
            bottom: 108.0,
            left: 8.0,
        });

    stack![backdrop, positioned]
        .width(Length::Fill)
        .height(Length::Fill)
        .into()
}
