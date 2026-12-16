//! 主界面在线搜索结果面板（锚定搜索框下方的浮层，复用通用弹窗列表/按钮渲染）
//!
//! 宿主不感知任何具体搜索业务：面板只呈现插件通过 `search.results` 返回的
//! 通用 `items` / `state` / `status` / `empty_text` / `actions`，并把点击原样回传。

use iced::widget::{button, column, container, mouse_area, opaque, row, stack, Space};
use iced::{Alignment, Background, Border, Color, Element, Length, Padding, Shadow, Size, Theme};

use crate::i18n::Texts;
use crate::services::plugins::{ListItemSchema, ModalButton};
use crate::ui::icons::{icon_svg, IconKind};
use crate::ui::plugin_runtime::{OnlineSearchPhase, OnlineSearchRuntime};
use crate::ui::theme::{font_semibold, hex_to_color, ui_text as text, with_alpha, UiPalette};
use crate::ui::views::plugin_modal::{view_search_action_button, view_search_result_item};
use crate::ui::widgets::auto_hide_scroll;

/// 在线搜索结果面板渲染参数
pub struct OnlineSearchProps<'a> {
    pub palette: UiPalette,
    pub texts: &'a Texts,
    pub plugin_name: String,
    pub runtime: &'a OnlineSearchRuntime,
    pub window_size: Size,
    /// 搜索框当前展开宽度（用于在标题栏上留出搜索框点击/输入空洞）
    pub search_width: f32,
}

/// 在线搜索结果面板回调
pub struct OnlineSearchCallbacks<M> {
    pub on_close: M,
    pub on_retry: M,
    pub on_action: fn(String, Option<String>) -> M,
}

/// 渲染锚定搜索框下方的在线搜索结果浮层（返回整窗顶层元素：遮罩 + 定位卡片）
pub fn view<'a, M: Clone + 'a>(
    props: OnlineSearchProps<'a>,
    cb: OnlineSearchCallbacks<M>,
) -> Element<'a, M> {
    let p = props.palette;
    let t = props.texts;
    let runtime = props.runtime;
    let win_w = props.window_size.width;
    let win_h = props.window_size.height;
    let busy = runtime.is_busy();

    let panel_w = (win_w - 32.0).clamp(280.0, 620.0);
    let max_h = (win_h * 0.62)
        .min((win_h - 42.0 - 84.0).max(160.0))
        .max(160.0);

    // 1. 标题行：在线搜索『query』 + 来源插件 + 关闭按钮
    let title_col = column![
        text(t.online_search_title(&runtime.query))
            .size(crate::ui::theme::fs(14.0))
            .font(font_semibold())
            .color(p.text_primary),
        text(t.online_search_source(&props.plugin_name))
            .size(crate::ui::theme::fs(10.5))
            .color(p.text_tertiary),
    ]
    .spacing(2)
    .width(Length::Fill);

    let close_btn = button(
        container(icon_svg(IconKind::Cross, 14.0, p.text_secondary))
            .width(24.0)
            .height(24.0)
            .align_x(Alignment::Center)
            .align_y(Alignment::Center),
    )
    .padding(0)
    .style(move |_theme: &Theme, status: button::Status| {
        let h = matches!(status, button::Status::Hovered | button::Status::Pressed);
        button::Style {
            background: if h {
                Some(Background::Color(p.hover))
            } else {
                None
            },
            text_color: p.text_secondary,
            border: Border {
                radius: 5.0.into(),
                ..Default::default()
            },
            shadow: Shadow::default(),
        }
    })
    .on_press(cb.on_close.clone());

    let header = row![title_col, close_btn]
        .spacing(8)
        .align_y(Alignment::Center);

    // 2. 主体：加载 / 失败重试 / 结果列表与空结果
    let mut card_col = column![header].spacing(10).width(Length::Fill);
    match &runtime.phase {
        OnlineSearchPhase::Loading => {
            card_col = card_col.push(
                container(
                    text(t.online_search_loading)
                        .size(crate::ui::theme::fs(12.0))
                        .color(p.text_secondary),
                )
                .width(Length::Fill)
                .padding([22, 0])
                .align_x(Alignment::Center),
            );
        }
        OnlineSearchPhase::Error(err) => {
            let err_box = container(
                text(t.online_search_failed(err))
                    .size(crate::ui::theme::fs(11.0))
                    .color(p.danger),
            )
            .width(Length::Fill)
            .padding([8, 10])
            .style(move |_theme: &Theme| container::Style {
                background: Some(Background::Color(with_alpha(p.danger, 0.12))),
                border: Border {
                    color: with_alpha(p.danger, 0.35),
                    width: 1.0,
                    radius: 6.0.into(),
                },
                ..Default::default()
            });
            let retry_btn = button(
                text(t.online_search_retry)
                    .size(crate::ui::theme::fs(12.0))
                    .color(Color::WHITE),
            )
            .padding([6, 14])
            .style(move |_theme: &Theme, status: button::Status| {
                let h = matches!(status, button::Status::Hovered | button::Status::Pressed);
                button::Style {
                    background: Some(Background::Color(if h { p.brand_from } else { p.accent })),
                    text_color: Color::WHITE,
                    border: Border {
                        radius: 6.0.into(),
                        ..Default::default()
                    },
                    shadow: Shadow::default(),
                }
            })
            .on_press(cb.on_retry.clone());
            card_col = card_col.push(
                column![
                    err_box,
                    container(retry_btn)
                        .width(Length::Fill)
                        .align_x(Alignment::Center)
                ]
                .spacing(8)
                .width(Length::Fill),
            );
        }
        OnlineSearchPhase::Ready | OnlineSearchPhase::ActionBusy => {
            if runtime.items.is_empty() {
                let empty_text = runtime
                    .empty_text
                    .as_deref()
                    .filter(|s| !s.trim().is_empty())
                    .unwrap_or(t.online_search_no_results);
                card_col = card_col.push(
                    container(
                        text(empty_text.to_string())
                            .size(crate::ui::theme::fs(12.0))
                            .color(p.text_tertiary),
                    )
                    .width(Length::Fill)
                    .padding([22, 0])
                    .align_x(Alignment::Center),
                );
            } else {
                let mut list_col = column![].spacing(6).width(Length::Fill);
                for item in &runtime.items {
                    list_col = list_col.push(render_result_item(p, t, item, busy, cb.on_action));
                }
                // 列表高度按条目数自适应，但不超过面板最大高度（超出后面板内滚动）
                let reserved_h = 118.0;
                let list_max_h = (max_h - reserved_h).max(80.0);
                let list_h = ((runtime.items.len() as f32) * 56.0)
                    .min(list_max_h)
                    .max(44.0);
                card_col = card_col.push(
                    container(auto_hide_scroll(p, list_col, true, 6.0))
                        .width(Length::Fill)
                        .height(Length::Fixed(list_h)),
                );
            }
        }
    }

    // 3. 状态行 + 底部动作（插件可用底部动作放「停止试听」等）
    let status_line: Option<(String, Option<&str>)> = match &runtime.phase {
        OnlineSearchPhase::ActionBusy => Some((
            runtime
                .status
                .clone()
                .filter(|s| !s.trim().is_empty())
                .unwrap_or_else(|| t.online_search_busy.to_string()),
            runtime.status_level.as_deref(),
        )),
        _ => runtime
            .status
            .clone()
            .filter(|s| !s.trim().is_empty())
            .map(|s| (s, runtime.status_level.as_deref())),
    };
    let actions_visible = matches!(
        runtime.phase,
        OnlineSearchPhase::Ready | OnlineSearchPhase::ActionBusy
    );
    if status_line.is_some() || (actions_visible && !runtime.actions.is_empty()) {
        let mut footer = row![].spacing(8).align_y(Alignment::Center);
        if let Some((st, level)) = status_line {
            let st_color = match level {
                Some("error") => p.danger,
                Some("success") => hex_to_color("#10b981"),
                _ => p.text_tertiary,
            };
            footer = footer.push(
                text(st)
                    .size(crate::ui::theme::fs(11.0))
                    .color(st_color)
                    .width(Length::Fill),
            );
        } else {
            footer = footer.push(Space::with_width(Length::Fill));
        }
        if actions_visible {
            for btn in &runtime.actions {
                footer = footer.push(render_footer_button(p, btn, busy, cb.on_action));
            }
        }
        card_col = card_col.push(footer);
    }

    let card = container(card_col)
        .width(Length::Fixed(panel_w))
        .padding(14)
        .style(move |_theme: &Theme| container::Style {
            background: Some(Background::Color(p.bg_elevated)),
            border: Border {
                color: p.border_strong,
                width: 1.0,
                radius: 12.0.into(),
            },
            shadow: Shadow {
                color: Color::from_rgba(0.0, 0.0, 0.0, 0.42),
                offset: iced::Vector::new(0.0, 5.0),
                blur_radius: 18.0,
            },
            ..Default::default()
        });

    // 4. 遮罩：标题栏上为搜索框留空洞（点搜索框不关闭面板），其余区域点击即关闭
    let hole_w = (props.search_width + 12.0).min(win_w);
    let side_w = ((win_w - hole_w) * 0.5).max(0.0);
    let left_side = mouse_area(
        container(Space::new(Length::Fixed(side_w), 36.0))
            .width(Length::Fixed(side_w))
            .height(36.0),
    )
    .on_press(cb.on_close.clone());
    let right_side = mouse_area(
        container(Space::new(Length::Fill, 36.0))
            .width(Length::Fill)
            .height(36.0),
    )
    .on_press(cb.on_close.clone());
    let top_bar = row![
        left_side,
        Space::with_width(Length::Fixed(hole_w)),
        right_side
    ]
    .width(Length::Fill)
    .height(36.0);
    let below = mouse_area(
        container(Space::new(Length::Fill, Length::Fill))
            .width(Length::Fill)
            .height(Length::Fill),
    )
    .on_press(cb.on_close);
    let backdrop = column![top_bar, below]
        .width(Length::Fill)
        .height(Length::Fill);

    // 5. 卡片锚定在搜索框下方并水平居中
    let left = ((win_w - panel_w) * 0.5).max(8.0);
    let positioned = container(opaque(card))
        .width(Length::Fill)
        .height(Length::Fill)
        .padding(Padding {
            top: 42.0,
            right: 0.0,
            bottom: 0.0,
            left,
        });

    stack![backdrop, positioned]
        .width(Length::Fill)
        .height(Length::Fill)
        .into()
}

/// 渲染结果行（复用弹窗列表项渲染，点击回传 action_id + item_id）
fn render_result_item<'a, M: Clone + 'a>(
    p: UiPalette,
    t: &'a Texts,
    item: &'a ListItemSchema,
    busy: bool,
    on_action: fn(String, Option<String>) -> M,
) -> Element<'a, M> {
    view_search_result_item(p, t, item, busy, on_action)
}

/// 渲染面板底部动作按钮（item_id 恒为 None）
fn render_footer_button<'a, M: Clone + 'a>(
    p: UiPalette,
    btn: &'a ModalButton,
    busy: bool,
    on_action: fn(String, Option<String>) -> M,
) -> Element<'a, M> {
    view_search_action_button(p, btn, busy, on_action, None)
}
