//! 侧栏边缘 14×64 二次贝塞尔梯形把手 SidebarHandle

use iced::mouse;
use iced::widget::canvas::{self, Canvas, Frame, Geometry, Path, Stroke};
use iced::{Element, Point, Rectangle, Renderer, Theme};

use crate::ui::theme::{with_alpha, UiPalette};

/// 梯形把手 Canvas 程序
#[derive(Debug, Clone, Copy)]
pub struct SidebarHandleProgram {
    pub palette: UiPalette,
    /// `false` 表示位于面板左缘（向右凸出、箭头向右）；`true` 表示位于面板右缘（向左凸出、箭头向左）
    pub flip: bool,
    pub hovered: bool,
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
        let mut frame = Frame::new(renderer, bounds.size());
        let w = 14.0_f32;
        let map_x = |x: f32| if self.flip { w - x } else { x };

        // M(0,2) -> L(9,8.4) -> Q((14,12), (14,17)) -> L(14,47) -> Q((14,52), (9,55.6)) -> L(0,62) -> Close
        let trapezoid = Path::new(|b| {
            b.move_to(Point::new(map_x(0.0), 2.0));
            b.line_to(Point::new(map_x(9.0), 8.4));
            b.quadratic_curve_to(Point::new(map_x(14.0), 12.0), Point::new(map_x(14.0), 17.0));
            b.line_to(Point::new(map_x(14.0), 47.0));
            b.quadratic_curve_to(Point::new(map_x(14.0), 52.0), Point::new(map_x(9.0), 55.6));
            b.line_to(Point::new(map_x(0.0), 62.0));
            b.close();
        });

        let fill_color = if self.hovered {
            self.palette.accent_soft_hover
        } else {
            self.palette.accent_soft
        };
        let stroke_color = if self.hovered {
            self.palette.accent
        } else {
            with_alpha(self.palette.accent, 0.30)
        };
        let arrow_color = if self.hovered {
            self.palette.accent
        } else {
            with_alpha(self.palette.accent, 0.60)
        };

        frame.fill(&trapezoid, fill_color);
        frame.stroke(
            &trapezoid,
            Stroke::default().with_color(stroke_color).with_width(1.0),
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
pub fn sidebar_handle<'a, M: 'a>(palette: UiPalette, flip: bool, hovered: bool) -> Element<'a, M> {
    Canvas::new(SidebarHandleProgram {
        palette,
        flip,
        hovered,
    })
    .width(14.0)
    .height(64.0)
    .into()
}
