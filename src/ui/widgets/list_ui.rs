//! 全项目复用的列表项按钮、自动隐藏滚动列表容器与触摸拖拽滚动包装器

use iced::advanced::layout::{self, Layout};
use iced::advanced::renderer;
use iced::advanced::widget::{self, Operation, Tree, Widget};
use iced::advanced::{overlay, Clipboard, Shell};
use iced::event::{self, Event};
use iced::mouse;
use iced::touch;
use iced::widget::{button, container, scrollable};
use iced::{
    Alignment, Background, Border, Element, Length, Padding, Point, Rectangle, Shadow, Size, Theme,
};

use crate::ui::theme::{auto_hide_scrollable_style, SidebarActiveStyle, UiPalette};

/// 通用列表/侧栏导航项按钮（强制垂直居中、统一选中/悬停配色与圆角）
pub fn nav_item_button<'a, M: Clone + 'a>(
    palette: UiPalette,
    content: impl Into<Element<'a, M>>,
    height: f32,
    h_padding: f32,
    radius: f32,
    active: bool,
    on_press: M,
) -> button::Button<'a, M> {
    let inner = container(content)
        .width(Length::Fill)
        .height(Length::Fill)
        .align_y(Alignment::Center);

    button(inner)
        .width(Length::Fill)
        .height(height)
        .padding(Padding {
            top: 0.0,
            right: h_padding,
            bottom: 0.0,
            left: h_padding,
        })
        .style(move |_theme: &Theme, status: button::Status| {
            let hovered = matches!(status, button::Status::Hovered | button::Status::Pressed);
            button::Style {
                background: if active {
                    Some(Background::Color(palette.accent_soft))
                } else if hovered {
                    Some(Background::Color(palette.hover))
                } else {
                    None
                },
                text_color: if active {
                    palette.accent
                } else {
                    palette.text_secondary
                },
                border: Border {
                    radius: radius.into(),
                    ..Default::default()
                },
                shadow: Shadow::default(),
            }
        })
        .on_press(on_press)
}

/// 歌单侧栏导航项按钮（接入主题侧栏选中态、条目圆角与高度；默认严格对齐原生基线）
pub fn sidebar_nav_item_button<'a, M: Clone + 'a>(
    palette: UiPalette,
    content: impl Into<Element<'a, M>>,
    active: bool,
    on_press: M,
) -> button::Button<'a, M> {
    let t = palette.tokens;
    let inner = container(content)
        .width(Length::Fill)
        .height(Length::Fill)
        .align_y(Alignment::Center);

    button(inner)
        .width(Length::Fill)
        .height(t.sidebar_item_height)
        .padding(Padding {
            top: 0.0,
            right: 7.0,
            bottom: 0.0,
            left: 7.0,
        })
        .style(move |_theme: &Theme, status: button::Status| {
            let hovered = matches!(status, button::Status::Hovered | button::Status::Pressed);
            let active_style = t.sidebar_active_style;
            let bg = if active {
                match active_style {
                    SidebarActiveStyle::Pill => Some(Background::Color(palette.accent)),
                    SidebarActiveStyle::LeftBar | SidebarActiveStyle::Tint => {
                        Some(Background::Color(palette.accent_soft))
                    }
                }
            } else if hovered {
                Some(Background::Color(palette.hover))
            } else {
                None
            };
            let text_color = if active {
                match active_style {
                    SidebarActiveStyle::Pill => iced::Color::WHITE,
                    _ => palette.accent,
                }
            } else {
                palette.text_secondary
            };
            let radius = if active && active_style == SidebarActiveStyle::Pill {
                t.sidebar_item_radius.max(15.0)
            } else {
                t.sidebar_item_radius
            };
            let border = if active && active_style == SidebarActiveStyle::LeftBar {
                Border {
                    radius: radius.into(),
                    width: 1.0,
                    color: palette.accent,
                }
            } else {
                Border {
                    radius: radius.into(),
                    ..Default::default()
                }
            };
            button::Style {
                background: bg,
                text_color,
                border,
                shadow: Shadow::default(),
            }
        })
        .on_press(on_press)
}

/// 全项目统一的纵向自动隐藏滚动容器（统一滚动条宽度、隐藏过渡与样式）
pub fn auto_hide_scroll<'a, M: 'a>(
    palette: UiPalette,
    content: impl Into<Element<'a, M>>,
    visible: bool,
    bar_width: f32,
) -> scrollable::Scrollable<'a, M> {
    scrollable(content)
        .width(Length::Fill)
        .height(Length::Fill)
        .direction(scrollable::Direction::Vertical(
            scrollable::Scrollbar::new()
                .width(bar_width)
                .scroller_width(bar_width),
        ))
        .style(auto_hide_scrollable_style(palette, visible))
}

/// 为任意 `scrollable` 容器包装单指上下拖拽滚动支持（不影响键鼠滚轮，且在 `enabled == false` 时让位于拖拽排序）
pub fn touch_scroll<'a, M: 'a>(
    content: impl Into<Element<'a, M>>,
    enabled: bool,
) -> Element<'a, M> {
    Element::new(TouchScroll {
        content: content.into(),
        enabled,
    })
}

#[derive(Debug, Default)]
struct TouchScrollState {
    finger: Option<touch::Finger>,
    start: Point,
    last_y: f32,
    dragging: bool,
}

struct TouchScroll<'a, Message> {
    content: Element<'a, Message>,
    enabled: bool,
}

impl<Message> Widget<Message, Theme, iced::Renderer> for TouchScroll<'_, Message> {
    fn tag(&self) -> widget::tree::Tag {
        widget::tree::Tag::of::<TouchScrollState>()
    }

    fn state(&self) -> widget::tree::State {
        widget::tree::State::new(TouchScrollState::default())
    }

    fn children(&self) -> Vec<Tree> {
        vec![Tree::new(&self.content)]
    }

    fn diff(&self, tree: &mut Tree) {
        tree.diff_children(std::slice::from_ref(&self.content));
    }

    fn size(&self) -> Size<Length> {
        self.content.as_widget().size()
    }

    fn layout(
        &self,
        tree: &mut Tree,
        renderer: &iced::Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        self.content
            .as_widget()
            .layout(&mut tree.children[0], renderer, limits)
    }

    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut iced::Renderer,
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

    fn on_event(
        &mut self,
        tree: &mut Tree,
        event: Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        renderer: &iced::Renderer,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, Message>,
        viewport: &Rectangle,
    ) -> event::Status {
        // Windows 触摸屏首次 FingerPressed 时鼠标光标往往仍停在上一次触摸位置；
        // 将触摸坐标注入 eff_cursor 传给子组件，确保内部 button 首次轻触即精准命中！
        let eff_cursor = match event {
            Event::Touch(
                touch::Event::FingerPressed { position, .. }
                | touch::Event::FingerMoved { position, .. }
                | touch::Event::FingerLifted { position, .. },
            ) => mouse::Cursor::Available(position),
            _ => cursor,
        };

        let state = tree.state.downcast_mut::<TouchScrollState>();
        if !self.enabled {
            state.finger = None;
            state.dragging = false;
            let should_sync_cursor = matches!(
                event,
                Event::Keyboard(_)
                    | Event::Mouse(
                        mouse::Event::ButtonPressed(_) | mouse::Event::ButtonReleased(_)
                    )
                    | Event::Touch(
                        touch::Event::FingerPressed { .. } | touch::Event::FingerLifted { .. }
                    )
            );
            let status = self.content.as_widget_mut().on_event(
                &mut tree.children[0],
                event,
                layout,
                eff_cursor,
                renderer,
                clipboard,
                shell,
                viewport,
            );
            if should_sync_cursor {
                sync_focused_text_input_cursor(&tree.children[0]);
            }
            return status;
        }

        match event {
            Event::Touch(touch::Event::FingerPressed { id, position }) => {
                if layout.bounds().contains(position) {
                    state.finger = Some(id);
                    state.start = position;
                    state.last_y = position.y;
                    state.dragging = false;
                }
            }
            Event::Touch(touch::Event::FingerMoved { id, position })
                if state.finger == Some(id) =>
            {
                let total_dy = (position.y - state.start.y).abs();
                let total_dx = (position.x - state.start.x).abs();
                if !state.dragging && total_dy > 8.0 && total_dy >= total_dx {
                    state.dragging = true;
                    // 进入触摸拖拽滚动瞬间向内部 Scrollable 与 Button 发送 FingerLost，
                    // 立即清除 Scrollable 的 scroll_area_touched_at 与 Button 的 is_pressed，
                    // 彻底避免滑完之后下一次轻触被残留拖拽态吞掉！
                    let _ = self.content.as_widget_mut().on_event(
                        &mut tree.children[0],
                        Event::Touch(touch::Event::FingerLost { id, position }),
                        layout,
                        mouse::Cursor::Available(position),
                        renderer,
                        clipboard,
                        shell,
                        viewport,
                    );
                }
                if state.dragging {
                    let dy = position.y - state.last_y;
                    state.last_y = position.y;
                    let wheel = Event::Mouse(mouse::Event::WheelScrolled {
                        delta: mouse::ScrollDelta::Pixels { x: 0.0, y: dy },
                    });
                    let _ = self.content.as_widget_mut().on_event(
                        &mut tree.children[0],
                        wheel,
                        layout,
                        mouse::Cursor::Available(position),
                        renderer,
                        clipboard,
                        shell,
                        viewport,
                    );
                    return event::Status::Captured;
                }
            }
            Event::Touch(
                touch::Event::FingerLifted { id, position }
                | touch::Event::FingerLost { id, position },
            ) if state.finger == Some(id) => {
                let was_dragging = state.dragging;
                state.finger = None;
                state.dragging = false;
                if was_dragging {
                    let _ = self.content.as_widget_mut().on_event(
                        &mut tree.children[0],
                        Event::Touch(touch::Event::FingerLost { id, position }),
                        layout,
                        mouse::Cursor::Available(position),
                        renderer,
                        clipboard,
                        shell,
                        viewport,
                    );
                    return event::Status::Captured;
                }
            }
            _ => {}
        }

        self.content.as_widget_mut().on_event(
            &mut tree.children[0],
            event,
            layout,
            eff_cursor,
            renderer,
            clipboard,
            shell,
            viewport,
        )
    }

    fn mouse_interaction(
        &self,
        tree: &Tree,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
        renderer: &iced::Renderer,
    ) -> mouse::Interaction {
        self.content.as_widget().mouse_interaction(
            &tree.children[0],
            layout,
            cursor,
            viewport,
            renderer,
        )
    }

    fn operate(
        &self,
        tree: &mut Tree,
        layout: Layout<'_>,
        renderer: &iced::Renderer,
        operation: &mut dyn Operation,
    ) {
        self.content
            .as_widget()
            .operate(&mut tree.children[0], layout, renderer, operation);
        if !self.enabled {
            sync_focused_text_input_cursor(&tree.children[0]);
        }
    }

    fn overlay<'b>(
        &'b mut self,
        tree: &'b mut Tree,
        layout: Layout<'_>,
        renderer: &iced::Renderer,
        translation: iced::Vector,
    ) -> Option<overlay::Element<'b, Message, Theme, iced::Renderer>> {
        self.content
            .as_widget_mut()
            .overlay(&mut tree.children[0], layout, renderer, translation)
    }
}

#[derive(Debug, Clone, Copy)]
enum TrackedCursor {
    Iced(iced::widget::text_input::Cursor),
    Index(usize),
}

static FOCUSED_TEXT_INPUT_CURSOR: std::sync::Mutex<Option<TrackedCursor>> =
    std::sync::Mutex::new(None);

fn find_focused_cursor_in_tree(node: &Tree) -> Option<iced::widget::text_input::Cursor> {
    type TiState = iced::widget::text_input::State<
        <iced::Renderer as iced::advanced::text::Renderer>::Paragraph,
    >;
    if node.tag == iced::advanced::widget::tree::Tag::of::<TiState>() {
        let st = node.state.downcast_ref::<TiState>();
        if st.is_focused() {
            return Some(st.cursor());
        }
    }
    for child in &node.children {
        if let Some(c) = find_focused_cursor_in_tree(child) {
            return Some(c);
        }
    }
    None
}

fn sync_focused_text_input_cursor(root: &Tree) {
    if let Some(cursor) = find_focused_cursor_in_tree(root) {
        if let Ok(mut guard) = FOCUSED_TEXT_INPUT_CURSOR.lock() {
            *guard = Some(TrackedCursor::Iced(cursor));
        }
    }
}

/// 将 IME 上屏文本插入到当前聚焦输入框的光标/选区位置（而非无脑追加到末尾），并返回插入后的新字符光标索引
pub fn splice_ime_at_focused_cursor(buf: &mut String, committed: &str) -> usize {
    use iced::widget::text_input::{cursor, Value};

    let char_len = buf.chars().count();
    let (start_char, end_char) = FOCUSED_TEXT_INPUT_CURSOR
        .lock()
        .ok()
        .and_then(|g| *g)
        .map(|tracked| match tracked {
            TrackedCursor::Iced(c) => {
                let val = Value::new(buf);
                match c.state(&val) {
                    cursor::State::Index(idx) => (idx.min(char_len), idx.min(char_len)),
                    cursor::State::Selection { start, end } => {
                        let s = start.min(end).min(char_len);
                        let e = start.max(end).min(char_len);
                        (s, e)
                    }
                }
            }
            TrackedCursor::Index(idx) => (idx.min(char_len), idx.min(char_len)),
        })
        .unwrap_or((char_len, char_len));

    let char_to_byte = |s: &str, char_idx: usize| -> usize {
        s.char_indices()
            .nth(char_idx)
            .map(|(b, _)| b)
            .unwrap_or(s.len())
    };
    let b_start = char_to_byte(buf, start_char);
    let b_end = char_to_byte(buf, end_char);
    buf.replace_range(b_start..b_end, committed);

    let new_pos = start_char + committed.chars().count();
    // 立即推进追踪光标，确保同帧连续多次 IME 上屏也按序插入而不跳回末尾
    if let Ok(mut guard) = FOCUSED_TEXT_INPUT_CURSOR.lock() {
        *guard = Some(TrackedCursor::Index(new_pos));
    }
    new_pos
}

/// 当上层模态弹窗打开时彻底隔离底层内容的所有鼠标/触摸事件、悬停态与提示气泡，杜绝任何穿透
pub fn pointer_blocker<'a, M: 'a>(
    content: impl Into<Element<'a, M>>,
    blocked: bool,
) -> Element<'a, M> {
    Element::new(PointerBlocker {
        content: content.into(),
        blocked,
    })
}

struct PointerBlocker<'a, M> {
    content: Element<'a, M>,
    blocked: bool,
}

impl<'a, M> Widget<M, Theme, iced::Renderer> for PointerBlocker<'a, M> {
    fn size(&self) -> Size<Length> {
        self.content.as_widget().size()
    }

    fn children(&self) -> Vec<Tree> {
        vec![Tree::new(&self.content)]
    }

    fn diff(&self, tree: &mut Tree) {
        tree.diff_children(std::slice::from_ref(&self.content));
    }

    fn layout(
        &self,
        tree: &mut Tree,
        renderer: &iced::Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        self.content
            .as_widget()
            .layout(&mut tree.children[0], renderer, limits)
    }

    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut iced::Renderer,
        theme: &Theme,
        style: &renderer::Style,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        let eff_cursor = if self.blocked {
            mouse::Cursor::Unavailable
        } else {
            cursor
        };
        self.content.as_widget().draw(
            &tree.children[0],
            renderer,
            theme,
            style,
            layout,
            eff_cursor,
            viewport,
        );
    }

    fn on_event(
        &mut self,
        tree: &mut Tree,
        event: Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        renderer: &iced::Renderer,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, M>,
        viewport: &Rectangle,
    ) -> event::Status {
        if self.blocked && matches!(event, Event::Mouse(_) | Event::Touch(_)) {
            return event::Status::Ignored;
        }
        let eff_cursor = if self.blocked {
            mouse::Cursor::Unavailable
        } else {
            cursor
        };
        self.content.as_widget_mut().on_event(
            &mut tree.children[0],
            event,
            layout,
            eff_cursor,
            renderer,
            clipboard,
            shell,
            viewport,
        )
    }

    fn mouse_interaction(
        &self,
        tree: &Tree,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
        renderer: &iced::Renderer,
    ) -> mouse::Interaction {
        if self.blocked {
            return mouse::Interaction::None;
        }
        self.content.as_widget().mouse_interaction(
            &tree.children[0],
            layout,
            cursor,
            viewport,
            renderer,
        )
    }

    fn operate(
        &self,
        tree: &mut Tree,
        layout: Layout<'_>,
        renderer: &iced::Renderer,
        operation: &mut dyn Operation,
    ) {
        self.content
            .as_widget()
            .operate(&mut tree.children[0], layout, renderer, operation);
    }

    fn overlay<'b>(
        &'b mut self,
        tree: &'b mut Tree,
        layout: Layout<'_>,
        renderer: &iced::Renderer,
        translation: iced::Vector,
    ) -> Option<overlay::Element<'b, M, Theme, iced::Renderer>> {
        if self.blocked {
            return None;
        }
        self.content
            .as_widget_mut()
            .overlay(&mut tree.children[0], layout, renderer, translation)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ime_splice_inserts_at_front_middle_and_advances_sequentially() {
        let mut s = "世界".to_string();
        if let Ok(mut guard) = FOCUSED_TEXT_INPUT_CURSOR.lock() {
            *guard = Some(TrackedCursor::Index(0));
        }
        let pos1 = splice_ime_at_focused_cursor(&mut s, "你好");
        assert_eq!(s, "你好世界");
        assert_eq!(pos1, 2);

        // 连续第二次上屏应紧接在索引 2 后插入，而不是跳到末尾
        let pos2 = splice_ime_at_focused_cursor(&mut s, "呀");
        assert_eq!(s, "你好呀世界");
        assert_eq!(pos2, 3);
    }
}
