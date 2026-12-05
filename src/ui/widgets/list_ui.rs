//! 全项目复用的列表项按钮与自动隐藏滚动列表容器

use iced::widget::{button, container, scrollable};
use iced::{Alignment, Background, Border, Element, Length, Padding, Shadow, Theme};

use crate::ui::theme::{auto_hide_scrollable_style, UiPalette};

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
