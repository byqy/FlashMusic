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
    pub search_hovered: bool,
    /// 图片 / 壁纸背景模式下启用无描边柔光半透明风格
    pub transparent_search: bool,
    /// 用户是否在高级配色中显式自定义了输入框底色
    pub custom_input_bg: bool,
    pub has_current_track: bool,
    /// 当前是否处于「自动跟随播放滚动」锁定态
    pub locate_following: bool,
    /// 鼠标是否正悬停在定位按钮上
    pub locate_hovered: bool,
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

        let search_active =
            props.search_focused || props.search_hovered || !props.search_query.is_empty();
        let locate_color = locate_button_color(
            p,
            props.has_current_track,
            props.locate_following,
            props.transparent_search,
            props.locate_hovered,
            search_active,
        );
        let locate_tip = if props.locate_following && props.has_current_track {
            t.locate_current_following
        } else {
            t.locate_current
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
            locate_tip,
            tooltip::Position::Bottom,
        ))
        .on_enter((cb.on_locate_hover)(true))
        .on_exit((cb.on_locate_hover)(false));

        bar_row = bar_row.push(locate_area);

        let focused = props.search_focused;
        let (search_bg, search_border_color, search_border_width) = search_box_style_tokens(
            p,
            props.transparent_search,
            props.custom_input_bg,
            focused,
            props.search_hovered,
            !props.search_query.is_empty(),
        );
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
                background: Some(Background::Color(search_bg)),
                text_color: Some(p.text_primary),
                border: Border {
                    color: search_border_color,
                    width: search_border_width,
                    radius: 6.0.into(),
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

    let divider: Element<'_, M> = container(Space::with_width(1.0))
        .width(1.0)
        .height(14.0)
        .style(move |_theme: &Theme| container::Style {
            background: Some(Background::Color(p.border)),
            ..Default::default()
        })
        .into();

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
        background: Some(Background::Color(p.bg_titlebar)),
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

/// 计算标题栏「定位当前播放歌曲」图标颜色（跟随时高亮为主题色；图片背景模式下按交互态跟随半透明）
fn locate_button_color(
    p: UiPalette,
    has_current_track: bool,
    locate_following: bool,
    transparent_search: bool,
    locate_hovered: bool,
    search_active: bool,
) -> Color {
    if !has_current_track {
        return with_alpha(p.text_tertiary, 0.35);
    }
    let base = if locate_following {
        p.accent
    } else {
        p.text_secondary
    };
    if !transparent_search || locate_hovered {
        return base;
    }
    let factor = if locate_following {
        if search_active {
            0.90
        } else {
            0.75
        }
    } else if search_active {
        0.72
    } else {
        0.52
    };
    with_alpha(base, base.a * factor)
}

/// 计算搜索框在不同背景模式与交互态下的 (底色, 边框色, 边框宽度)
fn search_box_style_tokens(
    p: UiPalette,
    transparent_search: bool,
    custom_input_bg: bool,
    focused: bool,
    hovered: bool,
    has_query: bool,
) -> (Color, Color, f32) {
    let (border_color, border_width) = if focused {
        (p.accent, 1.0)
    } else {
        (Color::TRANSPARENT, 0.0)
    };

    if !transparent_search {
        return (p.bg_input, border_color, border_width);
    }

    let bg = if custom_input_bg {
        let a = if focused {
            (p.bg_input.a * 0.55).min(0.65)
        } else if has_query {
            0.42
        } else if hovered {
            0.36
        } else {
            0.28
        };
        with_alpha(p.bg_input, a)
    } else if p.is_dark {
        let a = if focused {
            0.18
        } else if has_query {
            0.15
        } else if hovered {
            0.13
        } else {
            0.08
        };
        Color::from_rgba(1.0, 1.0, 1.0, a)
    } else {
        let a = if focused {
            0.14
        } else if has_query {
            0.12
        } else if hovered {
            0.10
        } else {
            0.06
        };
        Color::from_rgba(0.0, 0.0, 0.0, a)
    };

    (bg, border_color, border_width)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn search_box_style_preserves_solid_mode() {
        let p = UiPalette::resolve("dark", true, "default");
        let (idle_bg, idle_border, idle_w) =
            search_box_style_tokens(p, false, false, false, false, false);
        assert_eq!(idle_bg, p.bg_input);
        assert_eq!(idle_border, Color::TRANSPARENT);
        assert_eq!(idle_w, 0.0);

        let (focus_bg, focus_border, focus_w) =
            search_box_style_tokens(p, false, false, true, false, false);
        assert_eq!(focus_bg, p.bg_input);
        assert_eq!(focus_border, p.accent);
        assert_eq!(focus_w, 1.0);
    }

    #[test]
    fn search_box_style_uses_borderless_soft_tint_on_image_bg() {
        for mode in ["dark", "light"] {
            let p = UiPalette::resolve(mode, mode == "dark", "default");
            let (idle_bg, idle_border, idle_w) =
                search_box_style_tokens(p, true, false, false, false, false);
            assert_eq!(idle_border, Color::TRANSPARENT);
            assert_eq!(idle_w, 0.0);

            let (hover_bg, hover_border, hover_w) =
                search_box_style_tokens(p, true, false, false, true, false);
            assert_eq!(hover_border, Color::TRANSPARENT);
            assert_eq!(hover_w, 0.0);

            let (query_bg, query_border, query_w) =
                search_box_style_tokens(p, true, false, false, false, true);
            assert_eq!(query_border, Color::TRANSPARENT);
            assert_eq!(query_w, 0.0);

            let (focus_bg, focus_border, focus_w) =
                search_box_style_tokens(p, true, false, true, false, false);
            assert_eq!(focus_border, p.accent);
            assert_eq!(focus_w, 1.0);

            assert!(idle_bg.a < hover_bg.a);
            assert!(hover_bg.a < query_bg.a);
            assert!(query_bg.a < focus_bg.a);
        }

        // 高级配色显式自定义 bg_input 时保留其 RGB 并按状态应用半透明
        let p = UiPalette::resolve("dark", true, "default");
        let (custom_idle, custom_border, custom_w) =
            search_box_style_tokens(p, true, true, false, false, false);
        assert_eq!(custom_idle.r, p.bg_input.r);
        assert_eq!(custom_idle.g, p.bg_input.g);
        assert_eq!(custom_idle.b, p.bg_input.b);
        assert!((custom_idle.a - 0.28).abs() < 0.001);
        assert_eq!(custom_border, Color::TRANSPARENT);
        assert_eq!(custom_w, 0.0);
    }

    #[test]
    fn locate_button_color_highlights_when_following() {
        let p = UiPalette::resolve("dark", true, "default");
        assert_eq!(
            locate_button_color(p, false, false, false, false, false),
            with_alpha(p.text_tertiary, 0.35)
        );
        assert_eq!(
            locate_button_color(p, false, true, true, true, true),
            with_alpha(p.text_tertiary, 0.35)
        );
        // 纯色模式保持完全不透明
        assert_eq!(
            locate_button_color(p, true, false, false, false, false),
            p.text_secondary
        );
        assert_eq!(
            locate_button_color(p, true, true, false, false, false),
            p.accent
        );
        // 图片背景模式：未悬停时随搜索框状态半透明，直接悬停时恢复不透明
        let idle = locate_button_color(p, true, false, true, false, false);
        let active = locate_button_color(p, true, false, true, false, true);
        let hovered = locate_button_color(p, true, false, true, true, true);
        assert!((idle.a - 0.52).abs() < 0.001);
        assert!((active.a - 0.72).abs() < 0.001);
        assert_eq!(hovered, p.text_secondary);

        let follow_idle = locate_button_color(p, true, true, true, false, false);
        let follow_active = locate_button_color(p, true, true, true, false, true);
        let follow_hovered = locate_button_color(p, true, true, true, true, true);
        assert!((follow_idle.a - 0.75).abs() < 0.001);
        assert!((follow_active.a - 0.90).abs() < 0.001);
        assert_eq!(follow_hovered, p.accent);
    }
}
