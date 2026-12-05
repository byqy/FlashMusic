//! 全局复用的单行文本与悬停整数像素往返跑马灯组件（永不换行、超长平时省略号截断、悬停平滑滚动）

use iced::mouse;
use iced::widget::canvas::{self, Canvas, Frame, Geometry, Text as CanvasText};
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

/// 按可用像素宽度截断文本并追加省略号（保证严格单行不溢出）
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

/// 单行截断 / 悬停往返跑马灯 Canvas 程序
struct MarqueeTextProgram {
    content: String,
    color: Color,
    font_size: f32,
    hovered: bool,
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

        let (display_text, offset_x) = if let Some(m) = marquee_metrics(est_w, avail_w) {
            if self.hovered {
                // 悬停且超长：整数像素往返跑马灯滚动（首尾各停顿 16%）
                let period = (m.duration * 2.0).max(0.1);
                let phase = (self.elapsed_secs % period) / period;
                let half = if phase <= 0.5 {
                    phase * 2.0
                } else {
                    (1.0 - phase) * 2.0
                };
                let ratio = if half <= 0.16 {
                    0.0
                } else if half >= 0.84 {
                    1.0
                } else {
                    (half - 0.16) / 0.68
                };
                (self.content.clone(), -(m.distance * ratio).round())
            } else {
                // 未悬停且超长：单行省略号截断
                (
                    truncate_with_ellipsis(&self.content, self.font_size, avail_w),
                    0.0,
                )
            }
        } else {
            (self.content.clone(), 0.0)
        };

        frame.fill_text(CanvasText {
            content: display_text,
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

/// 构造单行文本组件：永远只显示一行，超出宽度时平时显示省略号，悬停时平滑滚动展示完整内容
pub fn marquee_text<'a, M: 'a>(
    content: impl Into<String>,
    font_size: f32,
    color: Color,
    hovered: bool,
    elapsed_secs: f32,
) -> Element<'a, M> {
    Canvas::new(MarqueeTextProgram {
        content: content.into(),
        color,
        font_size,
        hovered,
        elapsed_secs,
    })
    .width(Length::Fill)
    .height((font_size + 8.0).max(20.0))
    .into()
}
