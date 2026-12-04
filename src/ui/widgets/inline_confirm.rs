//! 全局唯一内联确认组件 InlineConfirm（5 处内联输入统一复用）

use iced::widget::{button, container, row, text, tooltip};
use iced::{Alignment, Background, Border, Element, Shadow, Theme};

use crate::ui::icons::{icon_svg, IconKind};
use crate::ui::theme::{tooltip_container_style, UiPalette};

/// 渲染间距 2px 的「叉（取消）+ 勾（保存）」24×24 圆角 5px 按钮对
pub fn inline_confirm<'a, M: Clone + 'a>(
    palette: UiPalette,
    cancel_tip: &'a str,
    save_tip: &'a str,
    on_cancel: M,
    on_confirm: M,
) -> Element<'a, M> {
    let cancel_btn = button(
        container(icon_svg(IconKind::Cross, 15.0, palette.text_tertiary))
            .width(24.0)
            .height(24.0)
            .align_x(Alignment::Center)
            .align_y(Alignment::Center),
    )
    .padding(0)
    .style(move |_theme: &Theme, status: button::Status| {
        let hovered = matches!(status, button::Status::Hovered | button::Status::Pressed);
        button::Style {
            background: if hovered {
                Some(Background::Color(palette.hover))
            } else {
                None
            },
            text_color: if hovered {
                palette.text_primary
            } else {
                palette.text_tertiary
            },
            border: Border {
                radius: 5.0.into(),
                ..Default::default()
            },
            shadow: Shadow::default(),
        }
    })
    .on_press(on_cancel);

    let confirm_btn = button(
        container(icon_svg(IconKind::Check, 15.0, palette.accent))
            .width(24.0)
            .height(24.0)
            .align_x(Alignment::Center)
            .align_y(Alignment::Center),
    )
    .padding(0)
    .style(move |_theme: &Theme, status: button::Status| {
        let hovered = matches!(status, button::Status::Hovered | button::Status::Pressed);
        button::Style {
            background: if hovered {
                Some(Background::Color(palette.accent_soft))
            } else {
                None
            },
            text_color: palette.accent,
            border: Border {
                radius: 5.0.into(),
                ..Default::default()
            },
            shadow: Shadow::default(),
        }
    })
    .on_press(on_confirm);

    let cancel_with_tip = tooltip(
        cancel_btn,
        container(text(cancel_tip).size(11)).padding([3, 6]),
        tooltip::Position::Top,
    )
    .style(tooltip_container_style(palette));

    let confirm_with_tip = tooltip(
        confirm_btn,
        container(text(save_tip).size(11)).padding([3, 6]),
        tooltip::Position::Top,
    )
    .style(tooltip_container_style(palette));

    row![cancel_with_tip, confirm_with_tip]
        .spacing(2)
        .align_y(Alignment::Center)
        .into()
}
