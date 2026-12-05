//! 全局复用的单行文本与悬停整数像素往返跑马灯组件（未悬停零 Canvas 开销，悬停 0.25s 快速平滑滚动）

use iced::mouse;
use iced::widget::canvas::{self, Canvas, Frame, Geometry, Text as CanvasText};
use iced::widget::text;
use iced::{Color, Element, Font, Length, Point, Rectangle, Renderer, Theme};

use crate::utils::marquee::marquee_metrics;

/// 估算指定字号下中英文混排单行文本的近似像素宽度
pub fn estimate_text_width_px(content: &str, font_size: f32) -> f32 {
    content
        .chars()
        .map(|c| {
            if c == ' ' {
                font_size * 0.34
            } else if c.is_ascii() {
                font_size * 0.56
            } else {
                font_size * 1.02
            }
        })
        .sum()
}

/// 按可用像素宽度截断文本并追加省略号（保证严格单行不折行）
fn truncate_with_ellipsis(content: &str, font_size: f32, max_width: f32) -> String {
    let ellipsis_w = font_size * 0.9;
    let budget = (max_width - ellipsis_w).max(0.0);
    let mut acc = 0.0_f32;
    let mut out = String::new();
    for ch in content.chars() {
        let cw = if ch == ' ' {
            font_size * 0.34
        } else if ch.is_ascii() {
            font_size * 0.56
        } else {
            font_size * 1.02
        };
        if acc + cw > budget {
            break;
        }
        acc += cw;
        out.push(ch);
    }
    out.push('…');
    out
}

/// 悬停态单行往返跑马灯 Canvas 程序（全列表每帧最多仅 1 个实例）
struct MarqueeTextProgram {
    content: String,
    color: Color,
    font_size: f32,
    elapsed_secs: f32,
}

impl<M> canvas::Program<M> for MarqueeTextProgram {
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
        let avail_w = bounds.width.max(1.0);
        let est_w = estimate_text_width_px(&self.content, self.font_size);

        let offset_x = if let Some(m) = marquee_metrics(est_w, avail_w) {
            // 悬停后 0.25s 快速启动匀速往返滚动（36px/s，首尾短暂停顿 0.6s）
            const INITIAL_DELAY: f32 = 0.25;
            const EDGE_PAUSE: f32 = 0.60;
            const SPEED_PX_PER_SEC: f32 = 36.0;
            let travel = (m.distance / SPEED_PX_PER_SEC).max(0.8);
            let t = self.elapsed_secs;
            let ratio = if t <= INITIAL_DELAY {
                0.0
            } else {
                let cycle = travel + EDGE_PAUSE + travel + EDGE_PAUSE;
                let c = (t - INITIAL_DELAY) % cycle;
                if c < travel {
                    c / travel
                } else if c < travel + EDGE_PAUSE {
                    1.0
                } else if c < travel + EDGE_PAUSE + travel {
                    1.0 - (c - travel - EDGE_PAUSE) / travel
                } else {
                    0.0
                }
            };
            -(m.distance * ratio).round()
        } else {
            0.0
        };

        frame.fill_text(CanvasText {
            content: self.content.clone(),
            position: Point::new(offset_x, bounds.height * 0.5),
            color: self.color,
            size: self.font_size.into(),
            font: Font::with_name("Microsoft YaHei"),
            horizontal_alignment: iced::alignment::Horizontal::Left,
            vertical_alignment: iced::alignment::Vertical::Center,
            ..Default::default()
        });

        vec![frame.into_geometry()]
    }
}

/// 构造高性能单行文本组件：
/// - 未悬停时使用原生轻量 `text` 并按 `max_width_hint` 预先省略号截断（零 Canvas 开销，保证快速滑动跟手）；
/// - 悬停且可能超长时切换为 `Canvas` 跑马灯实时按真实宽度平滑滚动展示全文。
pub fn marquee_text<'a, M: 'a>(
    content: impl Into<String>,
    font_size: f32,
    color: Color,
    hovered: bool,
    elapsed_secs: f32,
    max_width_hint: f32,
) -> Element<'a, M> {
    let s = content.into();
    let est_w = estimate_text_width_px(&s, font_size);
    let hint = max_width_hint.max(24.0);

    if hovered && est_w > hint * 0.85 {
        Canvas::new(MarqueeTextProgram {
            content: s,
            color,
            font_size,
            elapsed_secs,
        })
        .width(Length::Fill)
        .height((font_size + 8.0).max(20.0))
        .into()
    } else {
        let display = if est_w > hint {
            truncate_with_ellipsis(&s, font_size, hint)
        } else {
            s
        };
        text(display)
            .size(font_size)
            .color(color)
            .wrapping(text::Wrapping::None)
            .width(Length::Fill)
            .into()
    }
}
