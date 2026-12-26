//! 全项目复用的公共矢量与交互小组件

use iced::widget::tooltip;
use iced::Element;

use crate::ui::theme::UiPalette;

pub mod color_picker;
pub mod cursor_tooltip;
pub mod inline_confirm;
pub mod list_ui;
pub mod marquee_text;
pub mod playing_bars;
pub mod sidebar_handle;

pub use cursor_tooltip::CursorTooltip;
pub use inline_confirm::inline_confirm;
pub use list_ui::{
    auto_hide_scroll, nav_item_button, pointer_blocker, sidebar_nav_item_button,
    splice_ime_at_focused_cursor, touch_scroll,
};
pub use marquee_text::{gradient_text, marquee_text, marquee_text_styled};
pub use playing_bars::playing_bars;
pub use sidebar_handle::sidebar_handle;

/// 全项目统一的悬停提示气泡组件（精准定位在鼠标指针右下方，靠近窗口边缘自动防裁切）
pub fn app_tooltip<'a, M: 'a>(
    palette: UiPalette,
    content: impl Into<Element<'a, M>>,
    tip: &'a str,
    _position: tooltip::Position,
) -> Element<'a, M> {
    CursorTooltip::new(palette, content, tip).into()
}
