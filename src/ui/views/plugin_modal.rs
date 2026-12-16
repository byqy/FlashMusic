//! 通用声明式插件模态弹窗渲染器、底部 Toast 提示条与歌曲行扩展槽位菜单
//!
//! 宿主不理解任何具体业务，仅将 `PluginModalSchema` 里的 10 种通用 UI 原语
//! 渲染为原生 `iced` 组件，并将用户交互原样回传给对应插件。

use std::collections::HashMap;

use iced::overlay::menu;
use iced::widget::{
    button, column, container, mouse_area, opaque, pick_list, row, stack, text_input, Space,
};
use iced::{Alignment, Background, Border, Color, Element, Length, Padding, Shadow, Theme};

use crate::i18n::Texts;
use crate::services::plugins::{ListItemSchema, ModalButton, PluginModalSchema, UiNode};
use crate::ui::icons::{icon_svg, IconKind};
use crate::ui::theme::{font_semibold, hex_to_color, ui_text as text, with_alpha, UiPalette};
use crate::ui::widgets::{auto_hide_scroll, touch_scroll};

/// 通用弹窗输入框 ID（支持焦点管理与 Win32 中文 IME 上屏）
pub fn plugin_modal_input_id(key: &str) -> text_input::Id {
    text_input::Id::new(format!("plugin-modal-input-{key}"))
}

/// 匿名挂载点展示项（用于 titlebar / sidebar / lyrics / track 扩展菜单）
#[derive(Debug, Clone)]
pub struct MountedSlotItem {
    pub plugin_id: String,
    pub slot_id: String,
    pub label: String,
    pub tooltip: Option<String>,
    pub icon: Option<String>,
}

/// 通用插件模态弹窗渲染参数
pub struct PluginModalProps<'a> {
    pub palette: UiPalette,
    pub texts: &'a Texts,
    pub schema: &'a PluginModalSchema,
    pub form: &'a HashMap<String, String>,
    pub busy: bool,
    pub progress: Option<f32>,
    pub progress_msg: Option<&'a str>,
    pub error: Option<&'a str>,
}

/// 通用插件模态弹窗回调
pub struct PluginModalCallbacks<M> {
    pub on_input: fn(String, String) -> M,
    pub on_chip_select: fn(String, String, Option<String>) -> M,
    pub on_action: fn(String, Option<String>) -> M,
    pub on_cancel_busy: M,
    pub on_close: M,
}

/// 渲染通用原生插件模态弹窗
pub fn view_plugin_modal<'a, M: Clone + 'a>(
    props: PluginModalProps<'a>,
    cb: PluginModalCallbacks<M>,
) -> Element<'a, M> {
    let p = props.palette;
    let t = props.texts;
    let schema = props.schema;

    // 1. 标题行
    let mut title_col = column![text(schema.title.clone())
        .size(crate::ui::theme::fs(14.0))
        .font(font_semibold())
        .color(p.text_primary)]
    .spacing(2)
    .width(Length::Fill);

    if let Some(ref sub) = schema.subtitle {
        if !sub.trim().is_empty() {
            title_col = title_col.push(
                text(sub.clone())
                    .size(crate::ui::theme::fs(11.0))
                    .color(p.text_tertiary),
            );
        }
    }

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

    // 2. 主体通用节点渲染
    let mut body_col = column![].spacing(10).width(Length::Fill);
    for node in &schema.body {
        body_col = body_col.push(render_ui_node(node, &props, &cb));
    }

    let scroll_body = container(touch_scroll(auto_hide_scroll(p, body_col, true, 6.0), true))
        .width(Length::Fill)
        .height(Length::Fill);

    let card_w = schema.width.clamp(320.0, 760.0);
    let card_h = schema.height.clamp(220.0, 560.0);

    let mut card_col = column![header, scroll_body]
        .spacing(12)
        .width(card_w)
        .height(card_h);

    // 若当前处于忙碌态，固定置底展示实时进度条、状态文案与取消按钮（不受列表滚动遮挡）
    if props.busy {
        let label = props.progress_msg.unwrap_or(t.scanning);
        let prog_bar = render_progress_bar(p, props.progress, Some(label));
        let cancel_btn = button(
            text(t.cancel)
                .size(crate::ui::theme::fs(11.0))
                .color(p.text_secondary),
        )
        .padding([4, 10])
        .style(move |_theme: &Theme, status: button::Status| {
            let h = matches!(status, button::Status::Hovered | button::Status::Pressed);
            button::Style {
                background: Some(Background::Color(if h { p.hover } else { p.bg_secondary })),
                text_color: p.text_secondary,
                border: Border {
                    color: p.border_strong,
                    width: 1.0,
                    radius: 5.0.into(),
                },
                shadow: Shadow::default(),
            }
        })
        .on_press(cb.on_cancel_busy.clone());

        card_col = card_col.push(
            row![container(prog_bar).width(Length::Fill), cancel_btn]
                .spacing(8)
                .align_y(Alignment::Center),
        );
    }

    if let Some(err) = props.error {
        card_col = card_col.push(render_alert(p, err, Some("error")));
    }

    // 3. 可选页脚（状态文案 + 动作按钮）
    if let Some(ref footer) = schema.footer {
        let mut footer_row = row![].spacing(8).align_y(Alignment::Center);
        if let Some(ref st) = footer.status {
            let st_color = match footer.status_level.as_deref() {
                Some("error") => p.danger,
                Some("success") => hex_to_color("#10b981"),
                _ => p.text_tertiary,
            };
            footer_row = footer_row.push(
                text(st.clone())
                    .size(crate::ui::theme::fs(11.0))
                    .color(st_color)
                    .width(Length::Fill),
            );
        } else {
            footer_row = footer_row.push(Space::with_width(Length::Fill));
        }
        for btn in &footer.actions {
            footer_row = footer_row.push(render_modal_button(p, btn, props.busy, &cb));
        }
        card_col = card_col.push(footer_row);
    }

    let card = container(card_col)
        .padding(16)
        .style(move |_theme: &Theme| container::Style {
            background: Some(Background::Color(p.bg_elevated)),
            border: Border {
                color: p.border_strong,
                width: 1.0,
                radius: 12.0.into(),
            },
            ..Default::default()
        });

    let backdrop = mouse_area(
        container(Space::new(Length::Fill, Length::Fill))
            .width(Length::Fill)
            .height(Length::Fill)
            .style(|_theme: &Theme| container::Style {
                background: Some(Background::Color(Color::from_rgba(0.0, 0.0, 0.0, 0.38))),
                ..Default::default()
            }),
    )
    .on_press(cb.on_close);

    let centered = container(opaque(card))
        .width(Length::Fill)
        .height(Length::Fill)
        .align_x(Alignment::Center)
        .align_y(Alignment::Center);

    opaque(
        stack![backdrop, centered]
            .width(Length::Fill)
            .height(Length::Fill),
    )
}

fn render_ui_node<'a, M: Clone + 'a>(
    node: &'a UiNode,
    props: &PluginModalProps<'a>,
    cb: &PluginModalCallbacks<M>,
) -> Element<'a, M> {
    let p = props.palette;
    let t = props.texts;

    match node {
        UiNode::Text { content, variant } => {
            let (size, color, semibold) = match variant.as_deref() {
                Some("title") => (13, p.text_primary, true),
                Some("muted") => (11, p.text_tertiary, false),
                _ => (12, p.text_secondary, false),
            };
            let mut txt = text(content.clone()).size(size).color(color);
            if semibold {
                txt = txt.font(font_semibold());
            }
            txt.into()
        }
        UiNode::Alert { content, level } => render_alert(p, content, level.as_deref()),
        UiNode::Divider => container(Space::with_height(1.0))
            .width(Length::Fill)
            .height(1.0)
            .style(move |_theme: &Theme| container::Style {
                background: Some(Background::Color(p.border)),
                ..Default::default()
            })
            .into(),
        UiNode::Chips {
            key,
            options,
            value,
            action_id,
        } => {
            let cur = props.form.get(key).map(String::as_str).unwrap_or(value);
            let mut r = row![].spacing(6).align_y(Alignment::Center);
            for opt in options {
                let sel = opt.value == cur;
                let k = key.clone();
                let v = opt.value.clone();
                let act = action_id.clone();
                let btn = button(
                    text(opt.label.clone())
                        .size(crate::ui::theme::fs(11.0))
                        .color(if sel { p.accent } else { p.text_secondary }),
                )
                .padding([4, 10])
                .style(move |_theme: &Theme, status: button::Status| {
                    let h = matches!(status, button::Status::Hovered | button::Status::Pressed);
                    button::Style {
                        background: Some(Background::Color(if sel {
                            p.accent_soft
                        } else if h {
                            p.hover
                        } else {
                            p.bg_secondary
                        })),
                        text_color: if sel { p.accent } else { p.text_secondary },
                        border: Border {
                            color: if sel { p.accent } else { p.border },
                            width: 1.0,
                            radius: 6.0.into(),
                        },
                        shadow: Shadow::default(),
                    }
                });
                let btn = if props.busy {
                    btn
                } else {
                    btn.on_press((cb.on_chip_select)(k, v, act))
                };
                r = r.push(btn);
            }
            r.into()
        }
        UiNode::SearchBar {
            key,
            placeholder,
            value,
            button_label,
            action_id,
        } => {
            let cur = props.form.get(key).map(String::as_str).unwrap_or(value);
            let k = key.clone();
            let on_in = cb.on_input;
            let mut input = text_input(placeholder, cur)
                .id(plugin_modal_input_id(key))
                .on_input(move |v| on_in(k.clone(), v))
                .font(crate::ui::theme::font_regular())
                .size(crate::ui::theme::fs(12.0))
                .padding([6, 10])
                .width(Length::Fill)
                .style(move |_theme: &Theme, status: text_input::Status| {
                    let focused = matches!(status, text_input::Status::Focused);
                    text_input::Style {
                        background: Background::Color(p.bg_primary),
                        border: Border {
                            color: if focused { p.accent } else { p.border },
                            width: 1.0,
                            radius: 6.0.into(),
                        },
                        icon: p.text_tertiary,
                        placeholder: p.text_tertiary,
                        value: p.text_primary,
                        selection: p.accent_soft,
                    }
                });
            if !props.busy && !action_id.is_empty() {
                input = input.on_submit((cb.on_action)(action_id.clone(), None));
            }

            let btn_text = button_label.as_deref().unwrap_or(t.confirm);
            let mut submit_btn = button(
                text(btn_text)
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
            });
            if !props.busy && !action_id.is_empty() {
                submit_btn = submit_btn.on_press((cb.on_action)(action_id.clone(), None));
            }

            row![input, submit_btn]
                .spacing(8)
                .align_y(Alignment::Center)
                .into()
        }
        UiNode::Input {
            key,
            label,
            placeholder,
            value,
            secret,
        } => {
            let cur = props.form.get(key).map(String::as_str).unwrap_or(value);
            let k = key.clone();
            let on_in = cb.on_input;
            let input = text_input(placeholder, cur)
                .id(plugin_modal_input_id(key))
                .secure(*secret)
                .on_input(move |v| on_in(k.clone(), v))
                .font(crate::ui::theme::font_regular())
                .size(crate::ui::theme::fs(12.0))
                .padding([6, 10])
                .width(Length::Fill)
                .style(move |_theme: &Theme, status: text_input::Status| {
                    let focused = matches!(status, text_input::Status::Focused);
                    text_input::Style {
                        background: Background::Color(p.bg_primary),
                        border: Border {
                            color: if focused { p.accent } else { p.border },
                            width: 1.0,
                            radius: 6.0.into(),
                        },
                        icon: p.text_tertiary,
                        placeholder: p.text_tertiary,
                        value: p.text_primary,
                        selection: p.accent_soft,
                    }
                });
            if let Some(ref lbl) = label {
                column![
                    text(lbl.clone())
                        .size(crate::ui::theme::fs(11.0))
                        .color(p.text_secondary),
                    input
                ]
                .spacing(4)
                .width(Length::Fill)
                .into()
            } else {
                input.into()
            }
        }
        UiNode::Select {
            key,
            label,
            options,
            value,
        } => {
            let cur = props
                .form
                .get(key)
                .map(String::as_str)
                .unwrap_or(value)
                .to_string();
            let selected = if options.iter().any(|o| o == &cur) {
                Some(cur)
            } else {
                options.first().cloned()
            };
            let k = key.clone();
            let on_input = cb.on_input;
            let dropdown = pick_list(options.clone(), selected, move |v| (on_input)(k.clone(), v))
                .font(crate::ui::theme::font_regular())
                .text_size(crate::ui::theme::fs(11.0))
                .padding([5, 10])
                .style(move |_theme: &Theme, status: pick_list::Status| {
                    let active = matches!(
                        status,
                        pick_list::Status::Hovered | pick_list::Status::Opened
                    );
                    pick_list::Style {
                        text_color: p.text_primary,
                        placeholder_color: p.text_tertiary,
                        handle_color: p.text_secondary,
                        background: Background::Color(if active {
                            p.hover
                        } else {
                            p.bg_secondary
                        }),
                        border: Border {
                            color: if active { p.accent } else { p.border },
                            width: 1.0,
                            radius: 6.0.into(),
                        },
                    }
                })
                .menu_style(move |_theme: &Theme| menu::Style {
                    text_color: p.text_primary,
                    background: Background::Color(p.bg_elevated),
                    border: Border {
                        color: p.border_strong,
                        width: 1.0,
                        radius: 6.0.into(),
                    },
                    selected_text_color: p.accent,
                    selected_background: Background::Color(p.accent_soft),
                });
            if let Some(ref lbl) = label {
                row![
                    text(lbl.clone())
                        .size(crate::ui::theme::fs(12.0))
                        .color(p.text_secondary)
                        .width(Length::Fill),
                    dropdown,
                ]
                .spacing(8)
                .align_y(Alignment::Center)
                .into()
            } else {
                dropdown.into()
            }
        }
        UiNode::ButtonRow { buttons } => {
            let mut r = row![].spacing(8).align_y(Alignment::Center);
            for btn in buttons {
                r = r.push(render_modal_button(p, btn, props.busy, cb));
            }
            r.into()
        }
        UiNode::Progress { value, label } => render_progress_bar(p, *value, label.as_deref()),
        UiNode::List { empty_text, items } => {
            if items.is_empty() {
                let empty = empty_text.as_deref().unwrap_or(t.no_results);
                return container(
                    text(empty)
                        .size(crate::ui::theme::fs(12.0))
                        .color(p.text_tertiary),
                )
                .width(Length::Fill)
                .padding([20, 0])
                .align_x(Alignment::Center)
                .into();
            }
            let mut list_col = column![].spacing(6).width(Length::Fill);
            for item in items {
                let on_action =
                    |action_id: String, item_id: Option<String>| (cb.on_action)(action_id, item_id);
                list_col = list_col.push(render_list_item(p, t, item, props.busy, &on_action));
            }
            list_col.into()
        }
    }
}

/// 渲染通用列表项（插件弹窗 `list` 节点与主界面在线搜索面板共用同一视觉与多动作逻辑）。
/// 整行不可点击，仅行右侧按钮通过 `on_action(action_id, Some(item_id))` 回传。
fn render_list_item<'a, M: Clone + 'a>(
    p: UiPalette,
    t: &'a Texts,
    item: &'a ListItemSchema,
    busy: bool,
    on_action: &dyn Fn(String, Option<String>) -> M,
) -> Element<'a, M> {
    let mut left_col = column![text(item.title.clone())
        .size(crate::ui::theme::fs(12.0))
        .color(p.text_primary)]
    .spacing(2)
    .width(Length::Fill);
    if let Some(ref sub) = item.subtitle {
        left_col = left_col.push(
            text(sub.clone())
                .size(crate::ui::theme::fs(10.0))
                .color(p.text_tertiary),
        );
    }

    let mut item_row = row![left_col].spacing(8).align_y(Alignment::Center);

    if let Some(ref badge) = item.badge {
        item_row = item_row.push(
            container(
                text(badge.clone())
                    .size(crate::ui::theme::fs(10.0))
                    .color(p.text_secondary),
            )
            .padding([2, 6])
            .style(move |_theme: &Theme| container::Style {
                background: Some(Background::Color(p.bg_primary)),
                border: Border {
                    color: p.border,
                    width: 1.0,
                    radius: 4.0.into(),
                },
                ..Default::default()
            }),
        );
    }

    if !item.actions.is_empty() {
        // 多动作列表：按声明顺序在行右侧渲染按钮，点击回传 action_id=btn.id、item_id=Some(item.id)
        let row_disabled = busy || item.disabled;
        for btn in &item.actions {
            item_row = item_row.push(render_action_button(
                p,
                btn,
                row_disabled,
                on_action,
                Some(item.id.clone()),
            ));
        }
    } else if let Some(ref act_id) = item.action_id {
        let disabled = busy || item.disabled;
        let act_lbl = item.action_label.as_deref().unwrap_or(t.confirm);
        let mut act_btn = button(
            text(act_lbl)
                .size(crate::ui::theme::fs(11.0))
                .color(if disabled { p.text_tertiary } else { p.accent }),
        )
        .padding([4, 10])
        .style(move |_theme: &Theme, status: button::Status| {
            let h = matches!(status, button::Status::Hovered | button::Status::Pressed);
            button::Style {
                background: Some(Background::Color(if h && !disabled {
                    p.accent_soft
                } else {
                    p.bg_primary
                })),
                text_color: if disabled { p.text_tertiary } else { p.accent },
                border: Border {
                    color: if disabled { p.border } else { p.accent },
                    width: 1.0,
                    radius: 5.0.into(),
                },
                shadow: Shadow::default(),
            }
        });
        if !disabled {
            act_btn = act_btn.on_press(on_action(act_id.clone(), Some(item.id.clone())));
        }
        item_row = item_row.push(act_btn);
    }

    let row_card = container(item_row)
        .width(Length::Fill)
        .padding([8, 10])
        .style(move |_theme: &Theme| container::Style {
            background: Some(Background::Color(p.bg_secondary)),
            border: Border {
                color: p.border,
                width: 1.0,
                radius: 6.0.into(),
            },
            ..Default::default()
        });
    row_card.into()
}

/// 在线搜索面板复用弹窗列表项渲染（与 `PluginModalSchema` 的 `list` 完全同款）
pub fn view_search_result_item<'a, M: Clone + 'a>(
    p: UiPalette,
    t: &'a Texts,
    item: &'a ListItemSchema,
    busy: bool,
    on_action: fn(String, Option<String>) -> M,
) -> Element<'a, M> {
    render_list_item(p, t, item, busy, &|action_id, item_id| {
        on_action(action_id, item_id)
    })
}

fn render_modal_button<'a, M: Clone + 'a>(
    p: UiPalette,
    btn: &'a ModalButton,
    busy: bool,
    cb: &PluginModalCallbacks<M>,
) -> Element<'a, M> {
    render_modal_button_with_item(p, btn, busy, cb, None)
}

/// 渲染通用动作按钮；`item_id` 非空时作为列表项动作回传（`ui_action` 的 `item_id` 字段）
fn render_modal_button_with_item<'a, M: Clone + 'a>(
    p: UiPalette,
    btn: &'a ModalButton,
    busy: bool,
    cb: &PluginModalCallbacks<M>,
    item_id: Option<String>,
) -> Element<'a, M> {
    render_action_button(
        p,
        btn,
        busy,
        &|action_id, item_id| (cb.on_action)(action_id, item_id),
        item_id,
    )
}

/// 通用动作按钮渲染（弹窗按钮与在线搜索面板共用同一视觉/禁用逻辑）
fn render_action_button<'a, M: Clone + 'a>(
    p: UiPalette,
    btn: &'a ModalButton,
    busy: bool,
    on_action: &dyn Fn(String, Option<String>) -> M,
    item_id: Option<String>,
) -> Element<'a, M> {
    let disabled = busy || btn.disabled;
    let style_kind = btn.style.as_deref().unwrap_or("secondary");
    let text_col = match style_kind {
        "primary" => Color::WHITE,
        "danger" => p.danger,
        _ => p.text_secondary,
    };
    let mut b = button(
        text(btn.label.clone())
            .size(crate::ui::theme::fs(12.0))
            .color(if disabled { p.text_tertiary } else { text_col }),
    )
    .padding([6, 12])
    .style(move |_theme: &Theme, status: button::Status| {
        let h = matches!(status, button::Status::Hovered | button::Status::Pressed);
        let (bg, border_col) = match style_kind {
            "primary" => (
                if disabled {
                    p.track_bg
                } else if h {
                    p.brand_from
                } else {
                    p.accent
                },
                Color::TRANSPARENT,
            ),
            "danger" => (
                if h && !disabled {
                    with_alpha(p.danger, 0.14)
                } else {
                    p.bg_secondary
                },
                p.danger,
            ),
            _ => (
                if h && !disabled {
                    p.hover
                } else {
                    p.bg_secondary
                },
                p.border_strong,
            ),
        };
        button::Style {
            background: Some(Background::Color(bg)),
            text_color: if disabled { p.text_tertiary } else { text_col },
            border: Border {
                color: border_col,
                width: if style_kind == "primary" { 0.0 } else { 1.0 },
                radius: 6.0.into(),
            },
            shadow: Shadow::default(),
        }
    });
    if !disabled {
        b = b.on_press(on_action(btn.id.clone(), item_id));
    }
    b.into()
}

/// 在线搜索面板复用弹窗动作按钮渲染（`item_id` 为 `None` 表示底部动作）
pub fn view_search_action_button<'a, M: Clone + 'a>(
    p: UiPalette,
    btn: &'a ModalButton,
    busy: bool,
    on_action: fn(String, Option<String>) -> M,
    item_id: Option<String>,
) -> Element<'a, M> {
    render_action_button(
        p,
        btn,
        busy,
        &|action_id, item_id| on_action(action_id, item_id),
        item_id,
    )
}

fn render_alert<'a, M: 'a>(p: UiPalette, content: &str, level: Option<&str>) -> Element<'a, M> {
    let accent = match level {
        Some("error") => p.danger,
        Some("success") => hex_to_color("#10b981"),
        _ => p.accent,
    };
    container(
        text(content.to_string())
            .size(crate::ui::theme::fs(11.0))
            .color(accent),
    )
    .width(Length::Fill)
    .padding([8, 10])
    .style(move |_theme: &Theme| container::Style {
        background: Some(Background::Color(with_alpha(accent, 0.12))),
        border: Border {
            color: with_alpha(accent, 0.35),
            width: 1.0,
            radius: 6.0.into(),
        },
        ..Default::default()
    })
    .into()
}

fn render_progress_bar<'a, M: 'a>(
    p: UiPalette,
    value: Option<f32>,
    label: Option<&str>,
) -> Element<'a, M> {
    let mut col = column![].spacing(4).width(Length::Fill);
    if let Some(lbl) = label {
        col = col.push(
            text(lbl.to_string())
                .size(crate::ui::theme::fs(11.0))
                .color(p.text_secondary),
        );
    }
    if let Some(v) = value {
        let ratio = v.clamp(0.0, 1.0);
        let fill_w = (ratio * 1000.0).round() as u16;
        let rest_w = 1000u16.saturating_sub(fill_w);
        let bar = row![
            container(Space::new(Length::Fill, 4.0))
                .width(Length::FillPortion(fill_w.max(1)))
                .height(4.0)
                .style(move |_theme: &Theme| container::Style {
                    background: Some(Background::Color(p.accent)),
                    border: Border {
                        radius: 2.0.into(),
                        ..Default::default()
                    },
                    ..Default::default()
                }),
            Space::new(Length::FillPortion(rest_w.max(1)), 4.0),
        ]
        .width(Length::Fill);
        let track = container(bar)
            .width(Length::Fill)
            .height(4.0)
            .style(move |_theme: &Theme| container::Style {
                background: Some(Background::Color(p.track_bg)),
                border: Border {
                    radius: 2.0.into(),
                    ..Default::default()
                },
                ..Default::default()
            });
        col = col.push(track);
    }
    col.into()
}

/// 底部居中轻量 Toast 提示条
pub fn view_toast<'a, M: 'a>(p: UiPalette, message: &str, level: &str) -> Element<'a, M> {
    let border_col = match level {
        "error" => p.danger,
        "success" => hex_to_color("#10b981"),
        _ => p.accent,
    };
    let pill = container(
        text(message.to_string())
            .size(crate::ui::theme::fs(12.0))
            .color(p.text_primary),
    )
    .padding([7, 14])
    .style(move |_theme: &Theme| container::Style {
        background: Some(Background::Color(p.bg_elevated)),
        border: Border {
            color: border_col,
            width: 1.0,
            radius: 8.0.into(),
        },
        ..Default::default()
    });

    container(pill)
        .width(Length::Fill)
        .height(Length::Fill)
        .padding(Padding {
            top: 0.0,
            right: 16.0,
            bottom: 84.0,
            left: 16.0,
        })
        .align_x(Alignment::Center)
        .align_y(Alignment::End)
        .into()
}

/// 歌曲行 `track.action` 统一扩展槽位弹出菜单
pub fn view_track_slot_menu<'a, M: Clone + 'a>(
    p: UiPalette,
    track_id: &str,
    slots: &'a [MountedSlotItem],
    x: f32,
    y: f32,
    on_pick: fn(String, String, String) -> M,
    on_close: M,
) -> Element<'a, M> {
    let mut items_col = column![].spacing(2).width(168.0);
    for slot in slots {
        let pid = slot.plugin_id.clone();
        let sid = slot.slot_id.clone();
        let tid = track_id.to_string();
        items_col = items_col.push(
            button(
                row![
                    icon_svg(IconKind::Plug, 12.0, p.text_secondary),
                    text(slot.label.clone())
                        .size(crate::ui::theme::fs(12.0))
                        .color(p.text_primary),
                ]
                .spacing(6)
                .align_y(Alignment::Center),
            )
            .width(Length::Fill)
            .padding([6, 10])
            .style(move |_theme: &Theme, status: button::Status| {
                let h = matches!(status, button::Status::Hovered | button::Status::Pressed);
                button::Style {
                    background: if h {
                        Some(Background::Color(p.hover))
                    } else {
                        None
                    },
                    text_color: p.text_primary,
                    border: Border {
                        radius: 5.0.into(),
                        ..Default::default()
                    },
                    shadow: Shadow::default(),
                }
            })
            .on_press(on_pick(pid, sid, tid)),
        );
    }

    let menu_card = container(items_col)
        .padding(5)
        .style(move |_theme: &Theme| container::Style {
            background: Some(Background::Color(p.bg_elevated)),
            border: Border {
                color: p.border_strong,
                width: 1.0,
                radius: 8.0.into(),
            },
            ..Default::default()
        });

    let backdrop = mouse_area(
        container(Space::new(Length::Fill, Length::Fill))
            .width(Length::Fill)
            .height(Length::Fill),
    )
    .on_press(on_close);

    let positioned = container(menu_card)
        .width(Length::Fill)
        .height(Length::Fill)
        .padding(Padding {
            top: y.max(8.0),
            right: 0.0,
            bottom: 0.0,
            left: x.max(8.0),
        });

    stack![backdrop, positioned]
        .width(Length::Fill)
        .height(Length::Fill)
        .into()
}

/// 通用右键扩展槽位弹出菜单（用于 `lyrics.context_menu` 等匿名右键挂载点）
pub fn view_context_slot_menu<'a, M: Clone + 'a>(
    p: UiPalette,
    slots: &'a [MountedSlotItem],
    x: f32,
    y: f32,
    on_pick: fn(String, String) -> M,
    on_close: M,
) -> Element<'a, M> {
    let mut items_col = column![].spacing(2).width(168.0);
    for slot in slots {
        let pid = slot.plugin_id.clone();
        let sid = slot.slot_id.clone();
        items_col = items_col.push(
            button(
                row![
                    icon_svg(IconKind::Plug, 12.0, p.text_secondary),
                    text(slot.label.clone())
                        .size(crate::ui::theme::fs(12.0))
                        .color(p.text_primary),
                ]
                .spacing(6)
                .align_y(Alignment::Center),
            )
            .width(Length::Fill)
            .padding([6, 10])
            .style(move |_theme: &Theme, status: button::Status| {
                let h = matches!(status, button::Status::Hovered | button::Status::Pressed);
                button::Style {
                    background: if h {
                        Some(Background::Color(p.hover))
                    } else {
                        None
                    },
                    text_color: p.text_primary,
                    border: Border {
                        radius: 5.0.into(),
                        ..Default::default()
                    },
                    shadow: Shadow::default(),
                }
            })
            .on_press(on_pick(pid, sid)),
        );
    }

    let menu_card = container(items_col)
        .padding(5)
        .style(move |_theme: &Theme| container::Style {
            background: Some(Background::Color(p.bg_elevated)),
            border: Border {
                color: p.border_strong,
                width: 1.0,
                radius: 8.0.into(),
            },
            ..Default::default()
        });

    let backdrop = mouse_area(
        container(Space::new(Length::Fill, Length::Fill))
            .width(Length::Fill)
            .height(Length::Fill),
    )
    .on_press(on_close);

    let positioned = container(menu_card)
        .width(Length::Fill)
        .height(Length::Fill)
        .padding(Padding {
            top: y.max(8.0),
            right: 0.0,
            bottom: 0.0,
            left: x.max(8.0),
        });

    stack![backdrop, positioned]
        .width(Length::Fill)
        .height(Length::Fill)
        .into()
}
