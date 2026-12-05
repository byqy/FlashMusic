//! 全局唯一动态音柱组件 PlayingBars（3 根 2px 竖条，0.9s 错峰缩放动画）

use iced::mouse;
use iced::widget::canvas::{self, Canvas, Frame, Geometry, Path};
use iced::{Color, Element, Point, Rectangle, Renderer, Size, Theme};

/// 动态音柱 Canvas 程序
#[derive(Debug, Clone, Copy)]
pub struct PlayingBarsProgram {
    pub size: f32,
    pub color: Color,
    pub elapsed_secs: f32,
    pub active: bool,
}

impl<M> canvas::Program<M> for PlayingBarsProgram {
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
        let bar_w = 2.0_f32;
        let gap = 2.0_f32;
        let total_w = bar_w * 3.0 + gap * 2.0; // 10px
        let start_x = ((bounds.width - total_w) * 0.5).max(0.0);
        let bottom_y = bounds.height;

        let base_ratios = [0.5_f32, 1.0_f32, 0.7_f32];
        let phase_delays = [0.0_f32, 0.2_f32, 0.4_f32];
        let period = 0.9_f32;

        for i in 0..3 {
            let scale = if self.active {
                let phase = ((self.elapsed_secs - phase_delays[i]).rem_euclid(period)) / period;
                // 0 -> 0.5 -> 1.0 平滑正弦往返（0.4 ~ 1.0）
                let wave = 0.5 - 0.5 * (phase * std::f32::consts::TAU).cos();
                0.4 + 0.6 * wave
            } else {
                0.55
            };
            let h = (self.size * base_ratios[i] * scale).clamp(2.0, bounds.height.max(2.0));
            let x = start_x + i as f32 * (bar_w + gap);
            let y = bottom_y - h;

            // 2px 细条直接用精确矩形绘制，避免 rounded_rectangle 半径 == 宽度/2 的弧线退化
            let rect = Path::rectangle(Point::new(x, y), Size::new(bar_w, h));
            frame.fill(&rect, self.color);
        }

        vec![frame.into_geometry()]
    }
}

/// 构造 PlayingBars 组件（列表/侧栏 size=12.0，控制栏 size=14.0）
pub fn playing_bars<'a, M: 'a>(
    size: f32,
    color: Color,
    elapsed_secs: f32,
    active: bool,
) -> Element<'a, M> {
    Canvas::new(PlayingBarsProgram {
        size,
        color,
        elapsed_secs,
        active,
    })
    .width(size.max(12.0))
    .height(size)
    .into()
}
