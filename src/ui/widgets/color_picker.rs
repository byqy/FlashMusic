//! 可复用的 HSV 调色盘组件（2D 饱和度/明度色板 + 水平色相条 + 色彩空间转换）

use iced::event;
use iced::mouse;
use iced::touch;
use iced::widget::canvas::{self, Frame, Geometry, Gradient, Path, Stroke};
use iced::{Color, Point, Rectangle, Renderer, Size, Theme};

use crate::ui::theme::hex_to_color;

/// HSV (h: 0..360, s: 0..1, v: 0..1) 转 `#rrggbb` 十六进制颜色
pub fn hsv_to_hex(h: f32, s: f32, v: f32) -> String {
    let h = h.rem_euclid(360.0);
    let s = s.clamp(0.0, 1.0);
    let v = v.clamp(0.0, 1.0);
    let c = v * s;
    let x = c * (1.0 - ((h / 60.0) % 2.0 - 1.0).abs());
    let m = v - c;
    let (r1, g1, b1) = match (h / 60.0).floor() as i32 {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    let r = ((r1 + m) * 255.0).round().clamp(0.0, 255.0) as u8;
    let g = ((g1 + m) * 255.0).round().clamp(0.0, 255.0) as u8;
    let b = ((b1 + m) * 255.0).round().clamp(0.0, 255.0) as u8;
    format!("#{r:02x}{g:02x}{b:02x}")
}

/// `#rrggbb` 十六进制颜色转 HSV (h: 0..360, s: 0..1, v: 0..1)
pub fn hex_to_hsv(hex: &str) -> (f32, f32, f32) {
    let col = hex_to_color(hex);
    let r = col.r;
    let g = col.g;
    let b = col.b;
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let d = max - min;
    let h = if d <= 1e-6 {
        0.0
    } else if (max - r).abs() <= 1e-6 {
        60.0 * (((g - b) / d).rem_euclid(6.0))
    } else if (max - g).abs() <= 1e-6 {
        60.0 * ((b - r) / d + 2.0)
    } else {
        60.0 * ((r - g) / d + 4.0)
    };
    let s = if max <= 1e-6 { 0.0 } else { d / max };
    (h.clamp(0.0, 360.0), s.clamp(0.0, 1.0), max.clamp(0.0, 1.0))
}

/// 纯高饱和度色相转 Color
pub fn pure_hue_color(h: f32) -> Color {
    let h = h.rem_euclid(360.0);
    let x = 1.0 - ((h / 60.0) % 2.0 - 1.0).abs();
    let (r, g, b) = match (h / 60.0).floor() as i32 {
        0 => (1.0, x, 0.0),
        1 => (x, 1.0, 0.0),
        2 => (0.0, 1.0, x),
        3 => (0.0, x, 1.0),
        4 => (x, 0.0, 1.0),
        _ => (1.0, 0.0, x),
    };
    Color::from_rgb(r, g, b)
}

/// 彩虹圆环色相转 Color（柔和饱和度）
pub fn hue_to_color(h: f32) -> Color {
    let c = 0.85_f32;
    let x = c * (1.0 - ((h / 60.0) % 2.0 - 1.0).abs());
    let m = 0.12_f32;
    let (r, g, b) = if h < 60.0 {
        (c, x, 0.0)
    } else if h < 120.0 {
        (x, c, 0.0)
    } else if h < 180.0 {
        (0.0, c, x)
    } else if h < 240.0 {
        (0.0, x, c)
    } else if h < 300.0 {
        (x, 0.0, c)
    } else {
        (c, 0.0, x)
    };
    Color::from_rgb(r + m, g + m, b + m)
}

#[derive(Default)]
pub struct PickerDragState {
    mouse_down: bool,
    touch_finger: Option<touch::Finger>,
}

/// 现代 2D 饱和度/明度色板 Canvas（支持鼠标与触摸全区域实时拖动）
pub struct SvSquareCanvas<M> {
    pub hue: f32,
    pub sat: f32,
    pub val: f32,
    pub dragging: bool,
    pub on_change: fn(f32, f32, bool) -> M,
}

impl<M: Clone> canvas::Program<M> for SvSquareCanvas<M> {
    type State = PickerDragState;

    fn update(
        &self,
        state: &mut Self::State,
        event: canvas::Event,
        bounds: Rectangle,
        cursor: mouse::Cursor,
    ) -> (event::Status, Option<M>) {
        let sv_from_pos = |pos: Point| -> (f32, f32) {
            let s = ((pos.x - bounds.x) / bounds.width.max(1.0)).clamp(0.0, 1.0);
            let v = 1.0 - ((pos.y - bounds.y) / bounds.height.max(1.0)).clamp(0.0, 1.0);
            (s, v)
        };
        match event {
            canvas::Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) => {
                if let Some(pos) = cursor.position() {
                    if bounds.contains(pos) {
                        state.mouse_down = true;
                        let (s, v) = sv_from_pos(pos);
                        return (event::Status::Captured, Some((self.on_change)(s, v, true)));
                    }
                }
            }
            canvas::Event::Mouse(mouse::Event::CursorMoved { position })
                if state.mouse_down || self.dragging =>
            {
                let pos = cursor.position().unwrap_or(position);
                let (s, v) = sv_from_pos(pos);
                return (event::Status::Captured, Some((self.on_change)(s, v, true)));
            }
            canvas::Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left))
                if state.mouse_down || self.dragging =>
            {
                state.mouse_down = false;
                let (s, v) = cursor
                    .position()
                    .map(sv_from_pos)
                    .unwrap_or((self.sat, self.val));
                return (event::Status::Captured, Some((self.on_change)(s, v, false)));
            }
            canvas::Event::Touch(touch::Event::FingerPressed { id, position })
                if bounds.contains(position) =>
            {
                state.touch_finger = Some(id);
                let (s, v) = sv_from_pos(position);
                return (event::Status::Captured, Some((self.on_change)(s, v, true)));
            }
            canvas::Event::Touch(touch::Event::FingerMoved { id, position })
                if state.touch_finger == Some(id) || self.dragging =>
            {
                let (s, v) = sv_from_pos(position);
                return (event::Status::Captured, Some((self.on_change)(s, v, true)));
            }
            canvas::Event::Touch(
                touch::Event::FingerLifted { id, position }
                | touch::Event::FingerLost { id, position },
            ) if state.touch_finger == Some(id) || self.dragging => {
                state.touch_finger = None;
                let (s, v) = sv_from_pos(position);
                return (event::Status::Captured, Some((self.on_change)(s, v, false)));
            }
            _ => {}
        }
        (event::Status::Ignored, None)
    }

    fn mouse_interaction(
        &self,
        state: &Self::State,
        bounds: Rectangle,
        cursor: mouse::Cursor,
    ) -> mouse::Interaction {
        if state.mouse_down || self.dragging || cursor.is_over(bounds) {
            mouse::Interaction::Crosshair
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
        let h = bounds.height.max(1.0);
        let rect = Path::rounded_rectangle(Point::ORIGIN, Size::new(w, h), 8.0.into());

        let pure = pure_hue_color(self.hue);
        let h_grad = canvas::gradient::Linear::new(Point::new(0.0, 0.0), Point::new(w, 0.0))
            .add_stop(0.0, Color::WHITE)
            .add_stop(1.0, pure);
        frame.fill(&rect, Gradient::Linear(h_grad));

        let v_grad = canvas::gradient::Linear::new(Point::new(0.0, 0.0), Point::new(0.0, h))
            .add_stop(0.0, Color::from_rgba(0.0, 0.0, 0.0, 0.0))
            .add_stop(1.0, Color::BLACK);
        frame.fill(&rect, Gradient::Linear(v_grad));

        let px = (self.sat.clamp(0.0, 1.0) * w).clamp(6.0, (w - 6.0).max(6.0));
        let py = ((1.0 - self.val.clamp(0.0, 1.0)) * h).clamp(6.0, (h - 6.0).max(6.0));
        let outer = Path::circle(Point::new(px, py), 7.0);
        frame.stroke(
            &outer,
            Stroke::default()
                .with_color(Color::from_rgba(0.0, 0.0, 0.0, 0.35))
                .with_width(1.5),
        );
        let ring = Path::circle(Point::new(px, py), 6.0);
        frame.stroke(
            &ring,
            Stroke::default().with_color(Color::WHITE).with_width(2.0),
        );

        vec![frame.into_geometry()]
    }
}

/// 现代水平彩虹色相条 Canvas（支持鼠标与触摸实时拖动）
pub struct HueSliderCanvas<M> {
    pub hue: f32,
    pub dragging: bool,
    pub on_change: fn(f32, bool) -> M,
}

impl<M: Clone> canvas::Program<M> for HueSliderCanvas<M> {
    type State = PickerDragState;

    fn update(
        &self,
        state: &mut Self::State,
        event: canvas::Event,
        bounds: Rectangle,
        cursor: mouse::Cursor,
    ) -> (event::Status, Option<M>) {
        let hue_from_x = |x: f32| -> f32 {
            let ratio = ((x - bounds.x) / bounds.width.max(1.0)).clamp(0.0, 1.0);
            ratio * 360.0
        };
        match event {
            canvas::Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) => {
                if let Some(pos) = cursor.position() {
                    if bounds.contains(pos) {
                        state.mouse_down = true;
                        return (
                            event::Status::Captured,
                            Some((self.on_change)(hue_from_x(pos.x), true)),
                        );
                    }
                }
            }
            canvas::Event::Mouse(mouse::Event::CursorMoved { position })
                if state.mouse_down || self.dragging =>
            {
                let pos = cursor.position().unwrap_or(position);
                return (
                    event::Status::Captured,
                    Some((self.on_change)(hue_from_x(pos.x), true)),
                );
            }
            canvas::Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left))
                if state.mouse_down || self.dragging =>
            {
                state.mouse_down = false;
                let h = cursor
                    .position()
                    .map(|p| hue_from_x(p.x))
                    .unwrap_or(self.hue);
                return (event::Status::Captured, Some((self.on_change)(h, false)));
            }
            canvas::Event::Touch(touch::Event::FingerPressed { id, position })
                if bounds.contains(position) =>
            {
                state.touch_finger = Some(id);
                return (
                    event::Status::Captured,
                    Some((self.on_change)(hue_from_x(position.x), true)),
                );
            }
            canvas::Event::Touch(touch::Event::FingerMoved { id, position })
                if state.touch_finger == Some(id) || self.dragging =>
            {
                return (
                    event::Status::Captured,
                    Some((self.on_change)(hue_from_x(position.x), true)),
                );
            }
            canvas::Event::Touch(
                touch::Event::FingerLifted { id, position }
                | touch::Event::FingerLost { id, position },
            ) if state.touch_finger == Some(id) || self.dragging => {
                state.touch_finger = None;
                return (
                    event::Status::Captured,
                    Some((self.on_change)(hue_from_x(position.x), false)),
                );
            }
            _ => {}
        }
        (event::Status::Ignored, None)
    }

    fn mouse_interaction(
        &self,
        state: &Self::State,
        bounds: Rectangle,
        cursor: mouse::Cursor,
    ) -> mouse::Interaction {
        if state.mouse_down || self.dragging || cursor.is_over(bounds) {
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
        let bar_h = 12.0_f32;
        let bar = Path::rounded_rectangle(
            Point::new(0.0, cy - bar_h * 0.5),
            Size::new(w, bar_h),
            6.0.into(),
        );
        let grad = canvas::gradient::Linear::new(Point::new(0.0, 0.0), Point::new(w, 0.0))
            .add_stop(0.0 / 6.0, Color::from_rgb(1.0, 0.0, 0.0))
            .add_stop(1.0 / 6.0, Color::from_rgb(1.0, 1.0, 0.0))
            .add_stop(2.0 / 6.0, Color::from_rgb(0.0, 1.0, 0.0))
            .add_stop(3.0 / 6.0, Color::from_rgb(0.0, 1.0, 1.0))
            .add_stop(4.0 / 6.0, Color::from_rgb(0.0, 0.0, 1.0))
            .add_stop(5.0 / 6.0, Color::from_rgb(1.0, 0.0, 1.0))
            .add_stop(1.0, Color::from_rgb(1.0, 0.0, 0.0));
        frame.fill(&bar, Gradient::Linear(grad));

        let thumb_r = 7.5_f32;
        let tx =
            ((self.hue.rem_euclid(360.0) / 360.0) * w).clamp(thumb_r, (w - thumb_r).max(thumb_r));
        let outer = Path::circle(Point::new(tx, cy), thumb_r + 1.0);
        frame.fill(&outer, Color::from_rgba(0.0, 0.0, 0.0, 0.28));
        let thumb = Path::circle(Point::new(tx, cy), thumb_r);
        frame.fill(&thumb, pure_hue_color(self.hue));
        frame.stroke(
            &thumb,
            Stroke::default().with_color(Color::WHITE).with_width(2.0),
        );

        vec![frame.into_geometry()]
    }
}
