//! 自定义 36px 无边框标题栏与居中伸缩搜索框

use iced::mouse;
use iced::widget::canvas::{self, Canvas, Frame, Geometry, Gradient, Path};
use iced::widget::{button, container, mouse_area, row, text_input, tooltip, Space};
use iced::{
    Alignment, Background, Border, Color, Element, Length, Point, Rectangle, Renderer, Shadow,
    Size, Theme,
};

use crate::i18n::Texts;
use crate::ui::icons::{icon_svg, IconKind};
use crate::ui::theme::{font_semibold, ui_text as text, with_alpha, UiPalette};
use crate::ui::views::plugin_modal::MountedSlotItem;
use crate::ui::widgets::app_tooltip;

/// 搜索输入框全局唯一 ID（用于 Ctrl+F 与清空后重新聚焦）
pub fn search_input_id() -> text_input::Id {
    text_input::Id::new("titlebar-search-input")
}

/// 计算搜索框在当前窗口宽度下的展开/收起目标像素宽度
pub fn search_target_widths(window_width: f32) -> (f32, f32) {
    let expanded = (window_width * 0.38).clamp(200.0, 340.0);
    let collapsed = (expanded * 0.5).max(120.0);
    (collapsed, expanded)
}

/// 14×14 品牌渐变圆角小徽标
struct LogoBadge {
    from: Color,
    to: Color,
}

impl<M> canvas::Program<M> for LogoBadge {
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
        let rect = Path::rounded_rectangle(
            Point::ORIGIN,
            Size::new(bounds.width, bounds.height),
            4.0.into(),
        );
        let grad = canvas::gradient::Linear::new(
            Point::new(0.0, 0.0),
            Point::new(bounds.width, bounds.height),
        )
        .add_stop(0.0, self.from)
        .add_stop(1.0, self.to);
        frame.fill(&rect, Gradient::Linear(grad));
        vec![frame.into_geometry()]
    }
}

/// 标题栏视图参数
pub struct TitleBarProps<'a> {
    pub palette: UiPalette,
    pub texts: &'a Texts,
    pub search_visible: bool,
    pub search_query: &'a str,
    pub search_width: f32,
    pub search_focused: bool,
    pub has_current_track: bool,
    pub show_settings: bool,
    pub is_maximized: bool,
    pub close_hovered: bool,
    pub plugin_slots: &'a [MountedSlotItem],
    /// 是否存在已启用的在线搜索提供者（决定搜索框内在线搜索按钮是否出现）
    pub has_online_search: bool,
}

/// 标题栏消息回调集合
pub struct TitleBarCallbacks<M> {
    pub on_drag: M,
    pub on_toggle_maximize: M,
    pub on_minimize: M,
    pub on_close: M,
    pub on_close_hover: fn(bool) -> M,
    pub on_toggle_settings: M,
    pub on_search_click: M,
    pub on_search_hover: fn(bool) -> M,
    pub on_search_input: fn(String) -> M,
    pub on_search_submit: M,
    pub on_online_search_click: M,
    pub on_clear_search: M,
    pub on_locate_hover: fn(bool) -> M,
    pub on_locate_current: M,
    pub on_plugin_slot: fn(String, String) -> M,
}

/// 渲染 36px 无边框自定义标题栏
pub fn view<'a, M: Clone + 'a>(
    props: TitleBarProps<'a>,
    cb: TitleBarCallbacks<M>,
) -> Element<'a, M> {
    let p = props.palette;
    let t = props.texts;

    // 左区：品牌 Logo + 应用名（可拖动窗口、双击最大化）
    let logo = Canvas::new(LogoBadge {
        from: p.brand_from,
        to: p.brand_to,
    })
    .width(14.0)
    .height(14.0);

    let brand = row![
        Space::with_width(8.0),
        logo,
        text("FlashMusic")
            .size(crate::ui::theme::fs(12.0))
            .font(font_semibold())
            .color(p.text_primary),
    ]
    .spacing(9)
    .align_y(Alignment::Center);

    let left_region = mouse_area(
        container(brand)
            .width(Length::Fill)
            .height(Length::Fill)
            .align_y(Alignment::Center),
    )
    .on_press(cb.on_drag.clone());

    let left_wrap = container(left_region)
        .width(Length::FillPortion(1))
        .height(Length::Fill);

    // 中区：伸缩搜索框（仅在存在歌曲列表且非设置页时显示）
    let center_region: Element<'a, M> = if props.search_visible {
        let input = text_input(t.search, props.search_query)
            .id(search_input_id())
            .on_input(cb.on_search_input)
            .font(crate::ui::theme::font_regular())
            .size(crate::ui::theme::fs(12.0))
            .padding([0, 0])
            .width(Length::Fill)
            .style(
                move |_theme: &Theme, _status: text_input::Status| text_input::Style {
                    background: Background::Color(Color::TRANSPARENT),
                    border: Border::default(),
                    icon: p.text_tertiary,
                    placeholder: p.text_tertiary,
                    value: p.text_primary,
                    selection: p.accent_soft_hover,
                },
            )
            .on_submit(cb.on_search_submit.clone());

        let mut bar_row = row![icon_svg(IconKind::Search, 14.0, p.text_tertiary), input,]
            .spacing(8)
            .align_y(Alignment::Center);

        // 有搜索词且存在在线搜索提供者时，显示搜索框内「在线搜索」小按钮（悬停提示三语）
        if props.has_online_search && !props.search_query.trim().is_empty() {
            let online_btn = button(
                container(icon_svg(IconKind::Globe, 14.0, p.accent))
                    .width(22.0)
                    .height(22.0)
                    .align_x(Alignment::Center)
                    .align_y(Alignment::Center),
            )
            .padding(0)
            .style(move |_theme: &Theme, status: button::Status| {
                let hovered = matches!(status, button::Status::Hovered | button::Status::Pressed);
                button::Style {
                    background: if hovered {
                        Some(Background::Color(p.accent_soft))
                    } else {
                        None
                    },
                    text_color: if hovered { p.accent } else { p.text_secondary },
                    border: Border {
                        radius: 4.0.into(),
                        ..Default::default()
                    },
                    shadow: Shadow::default(),
                }
            })
            .on_press(cb.on_online_search_click.clone());
            bar_row = bar_row.push(app_tooltip(
                p,
                online_btn,
                t.online_search,
                tooltip::Position::Bottom,
            ));
        }

        if !props.search_query.is_empty() {
            let clear_btn = button(
                container(icon_svg(IconKind::Cross, 14.0, p.text_tertiary))
                    .width(22.0)
                    .height(22.0)
                    .align_x(Alignment::Center)
                    .align_y(Alignment::Center),
            )
            .padding(0)
            .style(move |_theme: &Theme, status: button::Status| {
                let hovered = matches!(status, button::Status::Hovered | button::Status::Pressed);
                button::Style {
                    background: if hovered {
                        Some(Background::Color(p.hover))
                    } else {
                        None
                    },
                    text_color: if hovered {
                        p.text_primary
                    } else {
                        p.text_tertiary
                    },
                    border: Border {
                        radius: 4.0.into(),
                        ..Default::default()
                    },
                    shadow: Shadow::default(),
                }
            })
            .on_press(cb.on_clear_search.clone());

            bar_row = bar_row.push(app_tooltip(
                p,
                clear_btn,
                t.clear_search,
                tooltip::Position::Bottom,
            ));
        }

        let locate_color = if props.has_current_track {
            p.text_secondary
        } else {
            with_alpha(p.text_tertiary, 0.35)
        };
        let mut locate_btn = button(
            container(icon_svg(IconKind::Locate, 16.0, locate_color))
                .width(22.0)
                .height(22.0)
                .align_x(Alignment::Center)
                .align_y(Alignment::Center),
        )
        .padding(0)
        .style(move |_theme: &Theme, status: button::Status| {
            let hovered = props.has_current_track
                && matches!(status, button::Status::Hovered | button::Status::Pressed);
            button::Style {
                background: if hovered {
                    Some(Background::Color(p.accent_soft))
                } else {
                    None
                },
                text_color: if hovered { p.accent } else { locate_color },
                border: Border {
                    radius: 4.0.into(),
                    ..Default::default()
                },
                shadow: Shadow::default(),
            }
        });
        if props.has_current_track {
            locate_btn = locate_btn.on_press(cb.on_locate_current.clone());
        }

        let locate_area = mouse_area(app_tooltip(
            p,
            locate_btn,
            t.locate_current,
            tooltip::Position::Bottom,
        ))
        .on_enter((cb.on_locate_hover)(true))
        .on_exit((cb.on_locate_hover)(false));

        bar_row = bar_row.push(locate_area);

        let focused = props.search_focused;
        let search_box = container(bar_row)
            .width(Length::Fixed(props.search_width))
            .height(28.0)
            .padding(iced::Padding {
                top: 0.0,
                right: 8.0,
                bottom: 0.0,
                left: 10.0,
            })
            .align_y(Alignment::Center)
            .style(move |_theme: &Theme| container::Style {
                background: if p.tokens.titlebar_search_style
                    == crate::ui::theme::TitlebarSearchStyle::Underline
                {
                    None
                } else {
                    Some(Background::Color(p.bg_input))
                },
                text_color: Some(p.text_primary),
                border: Border {
                    color: if focused {
                        p.accent
                    } else if p.tokens.titlebar_search_style
                        == crate::ui::theme::TitlebarSearchStyle::Underline
                    {
                        p.border
                    } else {
                        Color::TRANSPARENT
                    },
                    width: if focused
                        || p.tokens.titlebar_search_style
                            == crate::ui::theme::TitlebarSearchStyle::Underline
                    {
                        1.0
                    } else {
                        0.0
                    },
                    radius: match p.tokens.titlebar_search_style {
                        crate::ui::theme::TitlebarSearchStyle::Pill => 999.0.into(),
                        crate::ui::theme::TitlebarSearchStyle::Underline => 0.0.into(),
                        crate::ui::theme::TitlebarSearchStyle::Rounded => 6.0.into(),
                    },
                },
                shadow: Shadow::default(),
            });

        mouse_area(search_box)
            .on_press(cb.on_search_click.clone())
            .on_enter((cb.on_search_hover)(true))
            .on_exit((cb.on_search_hover)(false))
            .into()
    } else {
        Space::with_width(0.0).into()
    };

    // 右区：空白拖动区 + 设置齿轮 + 分隔线 + 最小化/最大化/关闭
    let right_drag = mouse_area(
        container(Space::with_width(Length::Fill))
            .width(Length::Fill)
            .height(Length::Fill),
    )
    .on_press(cb.on_drag);

    let settings_active = props.show_settings;
    let settings_icon_color = if settings_active {
        p.accent
    } else {
        p.text_secondary
    };
    let settings_btn = button(
        container(icon_svg(IconKind::SettingsGear, 15.0, settings_icon_color))
            .width(30.0)
            .height(30.0)
            .align_x(Alignment::Center)
            .align_y(Alignment::Center),
    )
    .padding(0)
    .style(move |_theme: &Theme, status: button::Status| {
        let hovered = matches!(status, button::Status::Hovered | button::Status::Pressed);
        let active = settings_active || hovered;
        button::Style {
            background: if active {
                Some(Background::Color(p.accent_soft))
            } else {
                None
            },
            text_color: if active { p.accent } else { p.text_secondary },
            border: Border {
                radius: 6.0.into(),
                ..Default::default()
            },
            shadow: Shadow::default(),
        }
    })
    .on_press(cb.on_toggle_settings);

    let settings_tip = app_tooltip(p, settings_btn, t.settings, tooltip::Position::Bottom);

    let divider: Element<'_, M> = if p.tokens.titlebar_separator {
        container(Space::with_width(1.0))
            .width(1.0)
            .height(14.0)
            .style(move |_theme: &Theme| container::Style {
                background: Some(Background::Color(p.border)),
                ..Default::default()
            })
            .into()
    } else {
        Space::with_width(0.0).into()
    };

    let min_btn = win_ctrl_button(
        p,
        IconKind::WinMinimize,
        t.minimize,
        cb.on_minimize,
        false,
        false,
    );
    let max_btn = win_ctrl_button(
        p,
        if props.is_maximized {
            IconKind::WinRestore
        } else {
            IconKind::WinMaximize
        },
        if props.is_maximized {
            t.restore
        } else {
            t.maximize
        },
        cb.on_toggle_maximize,
        false,
        false,
    );
    let close_btn = mouse_area(win_ctrl_button(
        p,
        IconKind::WinClose,
        t.close,
        cb.on_close,
        true,
        props.close_hovered,
    ))
    .on_enter((cb.on_close_hover)(true))
    .on_exit((cb.on_close_hover)(false));

    let mut right_row = row![right_drag]
        .align_y(Alignment::Center)
        .height(Length::Fill);

    // 匿名插件挂载点：titlebar.action（无插件注册时不渲染任何元素）
    if !props.show_settings {
        for slot in props.plugin_slots {
            let pid = slot.plugin_id.clone();
            let sid = slot.slot_id.clone();
            let tip_text: &str = slot.tooltip.as_deref().unwrap_or(&slot.label);
            let icon_kind = IconKind::from_slot_name(slot.icon.as_deref());
            let btn = button(
                container(icon_svg(icon_kind, 14.0, p.text_secondary))
                    .width(28.0)
                    .height(28.0)
                    .align_x(Alignment::Center)
                    .align_y(Alignment::Center),
            )
            .padding(0)
            .style(move |_theme: &Theme, status: button::Status| {
                let hovered = matches!(status, button::Status::Hovered | button::Status::Pressed);
                button::Style {
                    background: if hovered {
                        Some(Background::Color(p.accent_soft))
                    } else {
                        None
                    },
                    text_color: if hovered { p.accent } else { p.text_secondary },
                    border: Border {
                        radius: 6.0.into(),
                        ..Default::default()
                    },
                    shadow: Shadow::default(),
                }
            })
            .on_press((cb.on_plugin_slot)(pid, sid));
            right_row = right_row.push(app_tooltip(p, btn, tip_text, tooltip::Position::Bottom));
        }
    }

    right_row = right_row
        .push(settings_tip)
        .push(Space::with_width(6.0))
        .push(divider)
        .push(Space::with_width(6.0))
        .push(min_btn)
        .push(max_btn)
        .push(close_btn);

    let right_region = container(right_row)
        .width(Length::FillPortion(1))
        .height(Length::Fill);

    container(
        row![left_wrap, center_region, right_region]
            .align_y(Alignment::Center)
            .width(Length::Fill)
            .height(Length::Fill),
    )
    .width(Length::Fill)
    .height(36.0)
    .style(move |_theme: &Theme| container::Style {
        background: Some(Background::Color(p.bg_controls)),
        text_color: Some(p.text_primary),
        ..Default::default()
    })
    .into()
}

fn win_ctrl_button<'a, M: Clone + 'a>(
    p: UiPalette,
    icon: IconKind,
    tip: &'a str,
    on_press: M,
    is_close: bool,
    close_hovered: bool,
) -> Element<'a, M> {
    let icon_color = if is_close && close_hovered {
        Color::WHITE
    } else {
        p.text_secondary
    };
    let btn = button(
        container(icon_svg(icon, 11.0, icon_color))
            .width(36.0)
            .height(36.0)
            .align_x(Alignment::Center)
            .align_y(Alignment::Center),
    )
    .padding(0)
    .style(move |_theme: &Theme, status: button::Status| {
        let hovered = matches!(status, button::Status::Hovered | button::Status::Pressed);
        let bg = if hovered {
            if is_close {
                Some(Background::Color(p.danger))
            } else {
                Some(Background::Color(p.hover))
            }
        } else {
            None
        };
        button::Style {
            background: bg,
            text_color: if is_close && hovered {
                Color::WHITE
            } else {
                p.text_secondary
            },
            border: Border::default(),
            shadow: Shadow::default(),
        }
    })
    .on_press(on_press);

    app_tooltip(p, btn, tip, tooltip::Position::Bottom)
}
