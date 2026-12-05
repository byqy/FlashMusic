//! 全项目复用的公共矢量与交互小组件

use iced::widget::{container, text, tooltip};
use iced::Element;

use crate::ui::theme::{tooltip_container_style, UiPalette};

pub mod inline_confirm;
pub mod list_ui;
pub mod marquee_text;
pub mod playing_bars;
pub mod sidebar_handle;

pub use inline_confirm::inline_confirm;
pub use list_ui::{auto_hide_scroll, nav_item_button};
pub use marquee_text::marquee_text;
pub use playing_bars::playing_bars;
pub use sidebar_handle::sidebar_handle;

/// 全项目统一的悬停提示气泡组件（统一显示在鼠标指针右下方，自动视口防裁切）
pub fn app_tooltip<'a, M: 'a>(
    palette: UiPalette,
    content: impl Into<Element<'a, M>>,
    tip: &'a str,
    _position: tooltip::Position,
) -> Element<'a, M> {
    tooltip(
        content,
        container(text(tip).size(11).color(palette.text_primary)).padding([3, 6]),
        tooltip::Position::FollowCursor,
    )
    .gap(12.0)
    .snap_within_viewport(true)
    .style(tooltip_container_style(palette))
    .into()
}
