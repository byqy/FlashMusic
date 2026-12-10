//! 自定义鼠标右下角悬停提示组件 CursorTooltip（精准定位在指针右下方，边缘自动防裁切）

use iced::advanced::layout::{self, Layout};
use iced::advanced::overlay;
use iced::advanced::renderer;
use iced::advanced::widget::{self, Tree};
use iced::advanced::{Clipboard, Renderer as _, Shell, Widget};
use iced::event;
use iced::mouse;
use iced::widget::{container, text};
use iced::{
    Background, Border, Element, Event, Length, Point, Rectangle, Renderer, Shadow, Size, Theme,
    Vector,
};

use crate::ui::theme::{font_regular, fs, UiPalette};

/// 鼠标指针到提示气泡左上角的默认偏移（右下方，避开标准光标箭头）
const OFFSET_X: f32 = 12.0;
const OFFSET_Y: f32 = 18.0;
const VIEWPORT_MARGIN: f32 = 6.0;

#[derive(Debug, Clone, Copy, Default)]
enum TooltipState {
    #[default]
    Idle,
    Hovered(Point),
}

/// 精准跟随鼠标右下角的悬停提示包装组件
pub struct CursorTooltip<'a, Message> {
    content: Element<'a, Message>,
    tip: Element<'a, Message>,
    palette: UiPalette,
}

impl<'a, Message: 'a> CursorTooltip<'a, Message> {
    pub fn new(palette: UiPalette, content: impl Into<Element<'a, Message>>, tip: &'a str) -> Self {
        let tip_el: Element<'a, Message> = container(
            text(tip)
                .size(fs(11.0))
                .font(font_regular())
                .color(palette.text_primary),
        )
        .padding([3, 6])
        .into();
        Self {
            content: content.into(),
            tip: tip_el,
            palette,
        }
    }
}

impl<'a, Message: 'a> Widget<Message, Theme, Renderer> for CursorTooltip<'a, Message> {
    fn tag(&self) -> widget::tree::Tag {
        widget::tree::Tag::of::<TooltipState>()
    }

    fn state(&self) -> widget::tree::State {
        widget::tree::State::new(TooltipState::default())
    }

    fn children(&self) -> Vec<Tree> {
        vec![Tree::new(&self.content), Tree::new(&self.tip)]
    }

    fn diff(&self, tree: &mut Tree) {
        tree.diff_children(&[&self.content, &self.tip]);
    }

    fn size(&self) -> Size<Length> {
        self.content.as_widget().size()
    }

    fn layout(
        &self,
        tree: &mut Tree,
        renderer: &Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        self.content
            .as_widget()
            .layout(&mut tree.children[0], renderer, limits)
    }

    fn on_event(
        &mut self,
        tree: &mut Tree,
        event: Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        renderer: &Renderer,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, Message>,
        viewport: &Rectangle,
    ) -> event::Status {
        let status = self.content.as_widget_mut().on_event(
            &mut tree.children[0],
            event.clone(),
            layout,
            cursor,
            renderer,
            clipboard,
            shell,
            viewport,
        );

        let state = tree.state.downcast_mut::<TooltipState>();
        match event {
            Event::Mouse(mouse::Event::CursorMoved { .. }) => {
                if let Some(pos) = cursor.position_over(layout.bounds()) {
                    *state = TooltipState::Hovered(pos);
                } else {
                    *state = TooltipState::Idle;
                }
            }
            Event::Mouse(mouse::Event::CursorLeft)
            | Event::Mouse(mouse::Event::ButtonPressed(_))
            | Event::Touch(_) => {
                *state = TooltipState::Idle;
            }
            _ => {}
        }

        status
    }

    fn mouse_interaction(
        &self,
        tree: &Tree,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
        renderer: &Renderer,
    ) -> mouse::Interaction {
        self.content.as_widget().mouse_interaction(
            &tree.children[0],
            layout,
            cursor,
            viewport,
            renderer,
        )
    }

    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut Renderer,
        theme: &Theme,
        style: &renderer::Style,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        self.content.as_widget().draw(
            &tree.children[0],
            renderer,
            theme,
            style,
            layout,
            cursor,
            viewport,
        );
    }

    fn overlay<'b>(
        &'b mut self,
        tree: &'b mut Tree,
        layout: Layout<'_>,
        renderer: &Renderer,
        translation: Vector,
    ) -> Option<overlay::Element<'b, Message, Theme, Renderer>> {
        let state = *tree.state.downcast_ref::<TooltipState>();
        let mut children = tree.children.iter_mut();
        let content_tree = children.next()?;
        let tip_tree = children.next()?;

        let content_overlay =
            self.content
                .as_widget_mut()
                .overlay(content_tree, layout, renderer, translation);

        let tip_overlay = match state {
            TooltipState::Hovered(cursor_pos) => {
                Some(overlay::Element::new(Box::new(CursorTooltipOverlay {
                    cursor_pos: cursor_pos + translation,
                    tip: &self.tip,
                    tree: tip_tree,
                    palette: self.palette,
                })))
            }
            TooltipState::Idle => None,
        };

        match (content_overlay, tip_overlay) {
            (Some(c), Some(t)) => Some(overlay::Group::with_children(vec![c, t]).overlay()),
            (Some(c), None) => Some(c),
            (None, Some(t)) => Some(t),
            (None, None) => None,
        }
    }
}

struct CursorTooltipOverlay<'a, 'b, Message> {
    cursor_pos: Point,
    tip: &'b Element<'a, Message>,
    tree: &'b mut Tree,
    palette: UiPalette,
}

impl<'a, 'b, Message> overlay::Overlay<Message, Theme, Renderer>
    for CursorTooltipOverlay<'a, 'b, Message>
{
    fn layout(&mut self, renderer: &Renderer, bounds: Size) -> layout::Node {
        let limits = layout::Limits::new(Size::ZERO, bounds);
        let node = self.tip.as_widget().layout(self.tree, renderer, &limits);
        let size = node.size();

        // 默认严格放在鼠标指针右下方 (cursor.x + 12, cursor.y + 18)
        let mut x = self.cursor_pos.x + OFFSET_X;
        let mut y = self.cursor_pos.y + OFFSET_Y;

        // 靠近窗口右缘或底缘时自动翻转/夹紧，保证气泡完整可见不被裁切
        if x + size.width + VIEWPORT_MARGIN > bounds.width {
            x = (self.cursor_pos.x - size.width - 8.0).clamp(
                VIEWPORT_MARGIN,
                (bounds.width - size.width - VIEWPORT_MARGIN).max(VIEWPORT_MARGIN),
            );
        }
        if y + size.height + VIEWPORT_MARGIN > bounds.height {
            y = (self.cursor_pos.y - size.height - 8.0).clamp(
                VIEWPORT_MARGIN,
                (bounds.height - size.height - VIEWPORT_MARGIN).max(VIEWPORT_MARGIN),
            );
        }

        node.move_to(Point::new(x.round(), y.round()))
    }

    fn draw(
        &self,
        renderer: &mut Renderer,
        theme: &Theme,
        style: &renderer::Style,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
    ) {
        let bounds = layout.bounds();
        let p = self.palette;
        renderer.fill_quad(
            renderer::Quad {
                bounds,
                border: Border {
                    color: p.border_strong,
                    width: 1.0,
                    radius: 5.0.into(),
                },
                shadow: Shadow::default(),
            },
            Background::Color(p.bg_elevated),
        );
        self.tip
            .as_widget()
            .draw(self.tree, renderer, theme, style, layout, cursor, &bounds);
    }

    fn is_over(&self, _layout: Layout<'_>, _renderer: &Renderer, _cursor_position: Point) -> bool {
        false
    }
}

impl<'a, Message: 'a> From<CursorTooltip<'a, Message>> for Element<'a, Message> {
    fn from(value: CursorTooltip<'a, Message>) -> Self {
        Element::new(value)
    }
}
