//! 侧栏边缘 14×64 二次贝塞尔梯形把手 SidebarHandle（支持 1.5s 淡入淡出、无贴边残影竖线）

use iced::mouse;
use iced::widget::canvas::{self, Canvas, Frame, Geometry, Path, Stroke};
use iced::{Element, Point, Rectangle, Renderer, Theme};

use crate::ui::theme::{scale_alpha, with_alpha, UiPalette};

/// 梯形把手 Canvas 程序
#[derive(Debug, Clone, Copy)]
pub struct SidebarHandleProgram {
    pub palette: UiPalette,
    /// `false` 表示位于面板左缘（向右凸出、箭头向右）；`true` 表示位于面板右缘（向左凸出、箭头向左）
    pub flip: bool,
    pub hovered: bool,
    /// 淡入淡出不透明度（0.0 ~ 1.0）
    pub opacity: f32,
}

impl<M> canvas::Program<M> for SidebarHandleProgram {
    type State = ();

    fn draw(
        &self,
        _state: &Self::State,
        renderer: &Renderer,
        _theme: &Theme,
        bounds: Rectangle,
        _cursor: mouse::Cursor,
    ) -> Vec<Geometry> {
        let opacity = self.opacity.clamp(0.0, 1.0);
        if opacity <= 0.005 {
            return Vec::new();
        }

        let mut frame = Frame::new(renderer, bounds.size());
        let w = 14.0_f32;
        let map_x = |x: f32| if self.flip { w - x } else { x };

        // 封闭填充路径（外侧内缩 0.5px 避免 1px 描边抗锯齿溢出画布边缘）
        let fill_path = Path::new(|b| {
            b.move_to(Point::new(map_x(0.0), 2.0));
            b.line_to(Point::new(map_x(8.8), 8.4));
            b.quadratic_curve_to(Point::new(map_x(13.5), 12.0), Point::new(map_x(13.5), 17.0));
            b.line_to(Point::new(map_x(13.5), 47.0));
            b.quadratic_curve_to(Point::new(map_x(13.5), 52.0), Point::new(map_x(8.8), 55.6));
            b.line_to(Point::new(map_x(0.0), 62.0));
            b.close();
        });

        // 开放外轮廓描边路径：只描外侧 3 边，不描贴合面板边界的直边，彻底避免深色竖线
        let outline_path = Path::new(|b| {
            b.move_to(Point::new(map_x(0.5), 2.4));
            b.line_to(Point::new(map_x(8.8), 8.4));
            b.quadratic_curve_to(Point::new(map_x(13.5), 12.0), Point::new(map_x(13.5), 17.0));
            b.line_to(Point::new(map_x(13.5), 47.0));
            b.quadratic_curve_to(Point::new(map_x(13.5), 52.0), Point::new(map_x(8.8), 55.6));
            b.line_to(Point::new(map_x(0.5), 61.6));
        });

        let fill_color = scale_alpha(
            if self.hovered {
                self.palette.accent_soft_hover
            } else {
                self.palette.accent_soft
            },
            opacity,
        );
        let stroke_color = scale_alpha(
            if self.hovered {
                self.palette.accent
            } else {
                with_alpha(self.palette.accent, 0.30)
            },
            opacity,
        );
        let arrow_color = scale_alpha(
            if self.hovered {
                self.palette.accent
            } else {
                with_alpha(self.palette.accent, 0.60)
            },
            opacity,
        );

        frame.fill(&fill_path, fill_color);
        frame.stroke(
            &outline_path,
            Stroke::default()
                .with_color(stroke_color)
                .with_width(1.0)
                .with_line_cap(canvas::LineCap::Round)
                .with_line_join(canvas::LineJoin::Round),
        );

        // 居中方向小箭头（宽 4px, 高 8px）
        let arrow = Path::new(|b| {
            if self.flip {
                // 向左指
                b.move_to(Point::new(8.5, 28.0));
                b.line_to(Point::new(4.5, 32.0));
                b.line_to(Point::new(8.5, 36.0));
            } else {
                // 向右指
                b.move_to(Point::new(5.5, 28.0));
                b.line_to(Point::new(9.5, 32.0));
                b.line_to(Point::new(5.5, 36.0));
            }
        });
        frame.stroke(
            &arrow,
            Stroke::default()
                .with_color(arrow_color)
                .with_width(1.5)
                .with_line_cap(canvas::LineCap::Round)
                .with_line_join(canvas::LineJoin::Round),
        );

        vec![frame.into_geometry()]
    }
}

/// 构造 14×64 侧栏梯形把手组件
pub fn sidebar_handle<'a, M: 'a>(
    palette: UiPalette,
    flip: bool,
    hovered: bool,
    opacity: f32,
) -> Element<'a, M> {
    Canvas::new(SidebarHandleProgram {
        palette,
        flip,
        hovered,
        opacity,
    })
    .width(14.0)
    .height(64.0)
    .into()
}
