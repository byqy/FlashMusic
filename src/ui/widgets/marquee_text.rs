//! 全局复用的单行文本与悬停整数像素往返跑马灯组件（未悬停零 Canvas 开销，悬停 0.25s 快速平滑滚动）

use iced::mouse;
use iced::widget::canvas::{self, Canvas, Frame, Geometry, Text as CanvasText};
use iced::widget::text;
use iced::{Color, Element, Font, Length, Point, Rectangle, Renderer, Theme};

use crate::ui::theme::{font_regular, fs};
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

/// 仅当估算宽度超出 `max_width` 时截断并追加省略号（保证严格单行不折行）
pub fn truncate_text_to_width(content: &str, font_size: f32, max_width: f32) -> String {
    if estimate_text_width_px(content, font_size) <= max_width {
        content.to_string()
    } else {
        truncate_with_ellipsis(content, font_size, max_width)
    }
}

/// 按插值因子线性混合两色
#[inline]
fn lerp_color(a: Color, b: Color, t: f32) -> Color {
    let t = t.clamp(0.0, 1.0);
    Color {
        r: a.r + (b.r - a.r) * t,
        g: a.g + (b.g - a.g) * t,
        b: a.b + (b.b - a.b) * t,
        a: a.a + (b.a - a.a) * t,
    }
}

/// 在 Canvas 上以水平多段裁剪绘制平滑明度渐变文字（brand_from -> brand_to）
#[allow(clippy::too_many_arguments)]
fn draw_gradient_text(
    frame: &mut Frame,
    content: &str,
    offset_x: f32,
    bounds: Rectangle,
    font_size: f32,
    font: Font,
    from: Color,
    to: Color,
) {
    let w = bounds.width.max(1.0);
    let h = bounds.height.max(1.0);
    let text_w = estimate_text_width_px(content, font_size).min(w).max(1.0);
    const SLICES: usize = 5;
    let slice_w = text_w / SLICES as f32;
    for i in 0..SLICES {
        let x0 = i as f32 * slice_w;
        let x1 = if i + 1 == SLICES {
            w
        } else {
            (i + 1) as f32 * slice_w + 0.5
        };
        let clip = Rectangle {
            x: x0,
            y: 0.0,
            width: (x1 - x0).max(0.5),
            height: h,
        };
        let col = lerp_color(from, to, (i as f32 + 0.5) / SLICES as f32);
        frame.with_clip(clip, |f| {
            f.fill_text(CanvasText {
                content: content.to_string(),
                position: Point::new(offset_x - clip.x, h * 0.5),
                color: col,
                size: font_size.into(),
                font,
                horizontal_alignment: iced::alignment::Horizontal::Left,
                vertical_alignment: iced::alignment::Vertical::Center,
                ..Default::default()
            });
        });
    }
}

/// 悬停态单行往返跑马灯 / 选中渐变文本 Canvas 程序
struct MarqueeTextProgram {
    content: String,
    color: Color,
    gradient: Option<(Color, Color)>,
    font_size: f32,
    font: Font,
    elapsed_secs: f32,
    animate_marquee: bool,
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
        if bounds.width <= 1.0 || bounds.height <= 1.0 {
            return Vec::new();
        }
        let mut frame = Frame::new(renderer, bounds.size());
        let avail_w = bounds.width.max(1.0);
        let est_w = estimate_text_width_px(&self.content, self.font_size);

        let offset_x = if self.animate_marquee {
            if let Some(m) = marquee_metrics(est_w, avail_w) {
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
            }
        } else {
            0.0
        };

        if let Some((from, to)) = self.gradient {
            draw_gradient_text(
                &mut frame,
                &self.content,
                offset_x,
                bounds,
                self.font_size,
                self.font,
                from,
                to,
            );
        } else {
            frame.fill_text(CanvasText {
                content: self.content.clone(),
                position: Point::new(offset_x, bounds.height * 0.5),
                color: self.color,
                size: self.font_size.into(),
                font: self.font,
                horizontal_alignment: iced::alignment::Horizontal::Left,
                vertical_alignment: iced::alignment::Vertical::Center,
                ..Default::default()
            });
        }

        vec![frame.into_geometry()]
    }
}

/// 渲染带主题色明度渐变的单行文本（用于各类列表选中条目）
pub fn gradient_text<'a, M: 'a>(
    content: impl Into<String>,
    font_size: f32,
    from: Color,
    to: Color,
    font: Font,
) -> Element<'a, M> {
    let font_size = fs(font_size);
    let s = content.into();
    let est_w = estimate_text_width_px(&s, font_size).ceil().max(12.0) + 4.0;
    Canvas::new(MarqueeTextProgram {
        content: s,
        color: to,
        gradient: Some((from, to)),
        font_size,
        font,
        elapsed_secs: 0.0,
        animate_marquee: false,
    })
    .width(Length::Fixed(est_w))
    .height((font_size + 8.0).max(20.0))
    .into()
}

/// 构造带可选主题色明度渐变的单行文本/跑马灯组件
#[allow(clippy::too_many_arguments)]
pub fn marquee_text_styled<'a, M: 'a>(
    content: impl Into<String>,
    font_size: f32,
    color: Color,
    gradient: Option<(Color, Color)>,
    hovered: bool,
    elapsed_secs: f32,
    max_width_hint: f32,
) -> Element<'a, M> {
    let font_size = fs(font_size);
    let s = content.into();
    let est_w = estimate_text_width_px(&s, font_size);
    let hint = max_width_hint.max(24.0);
    let needs_marquee = hovered && est_w > hint * 0.85;

    if needs_marquee || gradient.is_some() {
        let display = if !needs_marquee && est_w > hint {
            truncate_with_ellipsis(&s, font_size, hint)
        } else {
            s
        };
        Canvas::new(MarqueeTextProgram {
            content: display,
            color,
            gradient,
            font_size,
            font: font_regular(),
            elapsed_secs,
            animate_marquee: needs_marquee,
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
            .font(font_regular())
            .color(color)
            .wrapping(text::Wrapping::None)
            .width(Length::Fill)
            .into()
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
    marquee_text_styled(
        content,
        font_size,
        color,
        None,
        hovered,
        elapsed_secs,
        max_width_hint,
    )
}
