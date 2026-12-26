//! 独立可拖出主窗的「自定义外观」调色浮窗视图

use iced::widget::canvas::Canvas;
use iced::widget::text::Wrapping;
use iced::widget::{
    button, column, container, mouse_area, row, scrollable, slider, text_input, Space,
};
use iced::{Alignment, Background, Border, Color, Element, Length, Padding, Shadow, Theme};

use crate::i18n::Texts;
use crate::models::{
    AppearanceBase, AppearanceProfile, AppearanceVariant, BackgroundMode, ColorSlot,
    ADVANCED_ACCENT_SLOTS, ADVANCED_PANEL_SLOTS, ADVANCED_TEXT_SLOTS, CORE_COLOR_SLOTS,
};
use crate::ui::icons::{icon_svg, IconKind};
use crate::ui::theme::{
    color_to_hex, contrast_ratio, font_regular, font_semibold, fs, hex_to_color, ui_text as text,
    with_alpha, UiPalette,
};
use crate::ui::widgets::color_picker::{HueSliderCanvas, SvSquareCanvas};
use crate::ui::widgets::marquee_text::{estimate_text_width_px, truncate_text_to_width};
use crate::ui::widgets::{auto_hide_scroll, inline_confirm, touch_scroll};
use crate::utils::accent::ACCENT_PRESETS;

pub fn studio_profile_name_input_id() -> text_input::Id {
    text_input::Id::new("appearance-studio-profile-name")
}

pub fn studio_hex_input_id() -> text_input::Id {
    text_input::Id::new("appearance-studio-hex-input")
}

/// 浮窗内方案命名操作模式
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AppearanceNamingMode {
    SavingAs,
    Renaming(String),
}

pub struct AppearanceStudioProps<'a> {
    pub palette: UiPalette,
    pub texts: &'a Texts,
    pub preview_base: AppearanceBase,
    pub active_profile_id: Option<&'a str>,
    pub active_variant: Option<&'a AppearanceVariant>,
    pub saved_variant: Option<&'a AppearanceVariant>,
    pub profiles: &'a [AppearanceProfile],
    pub background_source_name: Option<&'a str>,
    pub wallpaper_missing: bool,
    pub selected_slot: Option<ColorSlot>,
    pub advanced_open: bool,
    pub naming_mode: Option<&'a AppearanceNamingMode>,
    pub name_input: &'a str,
    pub name_error: Option<&'a str>,
    pub has_unsaved_changes: bool,
    pub scrollbar_visible: bool,
}

pub struct AppearanceStudioCallbacks<M> {
    pub on_drag: M,
    pub on_close: M,
    pub on_switch_base: fn(AppearanceBase) -> M,
    pub on_select_profile: fn(Option<String>) -> M,
    pub on_save_profile: M,
    pub on_start_save_as: M,
    pub on_start_rename: M,
    pub on_name_input: fn(String) -> M,
    pub on_name_confirm: M,
    pub on_name_cancel: M,
    pub on_delete_profile: M,
    pub on_reset_profile: M,
    pub on_export_json: M,
    pub on_import_json: M,
    pub on_set_bg_mode: fn(BackgroundMode) -> M,
    pub on_pick_bg_image: M,
    pub on_refresh_wallpaper: M,
    pub on_blur_change: fn(f32) -> M,
    pub on_blur_release: M,
    pub on_scrim_change: fn(f32) -> M,
    pub on_scrim_release: M,
    pub on_opacity_change: fn(f32) -> M,
    pub on_opacity_release: M,
    pub on_select_slot: fn(ColorSlot) -> M,
    pub on_reset_slot: fn(ColorSlot) -> M,
    pub on_match_controls_to_primary: M,
    pub on_toggle_advanced: M,
    pub on_scroll: M,
}

/// 独立外置调色板浮窗属性
pub struct AppearanceColorPickerProps<'a> {
    pub palette: UiPalette,
    pub texts: &'a Texts,
    pub slot: ColorSlot,
    pub picker_hsv: (f32, f32, f32),
    pub picker_hex: &'a str,
    pub picker_dragging_sv: bool,
    pub picker_dragging_hue: bool,
}

/// 独立外置调色板浮窗回调
pub struct AppearanceColorPickerCallbacks<M> {
    pub on_close: M,
    pub on_color_sv_change: fn(f32, f32, bool) -> M,
    pub on_color_hue_change: fn(f32, bool) -> M,
    pub on_color_hex_input: fn(String) -> M,
    pub on_color_hex_submit: M,
    pub on_preset_accent: fn(String) -> M,
    pub on_match_controls_to_primary: M,
}

fn slot_label(t: &Texts, slot: ColorSlot) -> &'static str {
    match slot {
        ColorSlot::Accent => t.slot_accent,
        ColorSlot::BgPrimary => t.slot_bg_primary,
        ColorSlot::BgPanel => t.slot_bg_panel,
        ColorSlot::TextPrimary => t.slot_text_primary,
        ColorSlot::TextSecondary => t.slot_text_secondary,
        ColorSlot::BgTitlebar => t.slot_bg_titlebar,
        ColorSlot::BgSidebar => t.slot_bg_sidebar,
        ColorSlot::BgControls => t.slot_bg_controls,
        ColorSlot::BgLyrics => t.slot_bg_lyrics,
        ColorSlot::BgElevated => t.slot_bg_elevated,
        ColorSlot::BgInput => t.slot_bg_input,
        ColorSlot::TextTertiary => t.slot_text_tertiary,
        ColorSlot::Border => t.slot_border,
        ColorSlot::Hover => t.slot_hover,
        ColorSlot::TrackBg => t.slot_track_bg,
        ColorSlot::ActiveRowBg => t.slot_active_row_bg,
        ColorSlot::ActiveRowText => t.slot_active_row_text,
        ColorSlot::BrandFrom => t.slot_brand_from,
        ColorSlot::BrandTo => t.slot_brand_to,
        ColorSlot::Danger => t.slot_danger,
        ColorSlot::Success => t.slot_success,
    }
}

/// 浮窗内渲染实色不透明基底色，保证调色盘本身永远清晰易读（不受主窗半透明影响）
fn studio_surface_palette(base: UiPalette) -> UiPalette {
    let opaque = |c: Color| Color { a: 1.0, ..c };
    UiPalette {
        bg_primary: opaque(base.bg_primary),
        bg_secondary: opaque(base.bg_secondary),
        bg_sidebar: opaque(base.bg_sidebar),
        bg_lyrics: opaque(base.bg_lyrics),
        bg_titlebar: opaque(base.bg_titlebar),
        bg_controls: opaque(base.bg_controls),
        bg_elevated: opaque(base.bg_elevated),
        bg_input: opaque(base.bg_input),
        ..base
    }
}

fn small_action_btn<'a, M: Clone + 'a>(
    p: UiPalette,
    label: &'a str,
    enabled: bool,
    danger: bool,
    on_press: M,
) -> Element<'a, M> {
    let mut btn = button(
        text(label)
            .size(fs(11.0))
            .color(if !enabled {
                p.text_tertiary
            } else if danger {
                p.danger
            } else {
                p.text_secondary
            })
            .wrapping(Wrapping::None),
    )
    .padding([4, 8])
    .style(move |_theme: &Theme, status: button::Status| {
        let h = enabled && matches!(status, button::Status::Hovered | button::Status::Pressed);
        button::Style {
            background: Some(Background::Color(if h {
                if danger {
                    with_alpha(p.danger, 0.14)
                } else {
                    p.hover
                }
            } else {
                p.bg_primary
            })),
            text_color: if danger { p.danger } else { p.text_primary },
            border: Border {
                color: p.border,
                width: 1.0,
                radius: 5.0.into(),
            },
            shadow: Shadow::default(),
        }
    });
    if enabled {
        btn = btn.on_press(on_press);
    }
    btn.into()
}

fn primary_action_btn<'a, M: Clone + 'a>(
    p: UiPalette,
    label: &'a str,
    enabled: bool,
    on_press: M,
) -> Element<'a, M> {
    let mut btn = button(
        text(label)
            .size(fs(11.0))
            .font(if enabled {
                font_semibold()
            } else {
                font_regular()
            })
            .color(if enabled {
                Color::WHITE
            } else {
                p.text_tertiary
            })
            .wrapping(Wrapping::None),
    )
    .padding([4, 10])
    .style(move |_theme: &Theme, status: button::Status| {
        let h = enabled && matches!(status, button::Status::Hovered | button::Status::Pressed);
        button::Style {
            background: Some(Background::Color(if !enabled {
                p.bg_primary
            } else if h {
                with_alpha(p.accent, 0.88)
            } else {
                p.accent
            })),
            text_color: if enabled {
                Color::WHITE
            } else {
                p.text_tertiary
            },
            border: Border {
                color: if enabled { p.accent } else { p.border },
                width: 1.0,
                radius: 5.0.into(),
            },
            shadow: Shadow::default(),
        }
    });
    if enabled {
        btn = btn.on_press(on_press);
    }
    btn.into()
}

fn segment_btn<'a, M: Clone + 'a>(
    p: UiPalette,
    label: &'a str,
    selected: bool,
    on_press: M,
) -> Element<'a, M> {
    button(
        container(
            text(label)
                .size(fs(11.0))
                .font(if selected {
                    font_semibold()
                } else {
                    font_regular()
                })
                .color(if selected {
                    Color::WHITE
                } else {
                    p.text_secondary
                })
                .wrapping(Wrapping::None),
        )
        .width(Length::Fill)
        .align_x(Alignment::Center),
    )
    .width(Length::Fill)
    .padding([5, 8])
    .style(move |_theme: &Theme, status: button::Status| {
        let h = matches!(status, button::Status::Hovered | button::Status::Pressed);
        button::Style {
            background: Some(Background::Color(if selected {
                p.accent
            } else if h {
                p.hover
            } else {
                Color::TRANSPARENT
            })),
            text_color: if selected {
                Color::WHITE
            } else {
                p.text_secondary
            },
            border: Border {
                radius: 5.0.into(),
                ..Default::default()
            },
            shadow: Shadow::default(),
        }
    })
    .on_press(on_press)
    .into()
}

fn card_style(p: UiPalette) -> impl Fn(&Theme) -> container::Style {
    move |_theme: &Theme| container::Style {
        background: Some(Background::Color(p.bg_secondary)),
        border: Border {
            color: p.border,
            width: 1.0,
            radius: 8.0.into(),
        },
        ..Default::default()
    }
}

fn section_label<'a, M: 'a>(p: UiPalette, label: &'a str) -> Element<'a, M> {
    text(label)
        .size(fs(11.0))
        .font(font_semibold())
        .color(p.text_secondary)
        .into()
}

pub fn view<'a, M: Clone + 'a>(
    props: AppearanceStudioProps<'a>,
    cb: AppearanceStudioCallbacks<M>,
) -> Element<'a, M> {
    let p = studio_surface_palette(props.palette);
    let t = props.texts;
    let is_user_custom = props
        .active_profile_id
        .is_some_and(|id| !crate::models::is_builtin_preset_id(id));

    // 1. 顶部无边框标题栏（38px）
    let header_drag = mouse_area(
        row![
            text(t.appearance_studio_title)
                .size(fs(13.0))
                .font(font_semibold())
                .color(p.text_primary),
            Space::with_width(Length::Fill),
        ]
        .align_y(Alignment::Center)
        .padding([0, 12])
        .width(Length::Fill)
        .height(Length::Fill),
    )
    .on_press(cb.on_drag.clone());

    let close_btn = button(
        container(icon_svg(IconKind::Cross, 14.0, p.text_secondary))
            .width(34.0)
            .height(34.0)
            .align_x(Alignment::Center)
            .align_y(Alignment::Center),
    )
    .padding(0)
    .style(move |_theme: &Theme, status: button::Status| {
        let h = matches!(status, button::Status::Hovered | button::Status::Pressed);
        button::Style {
            background: if h {
                Some(Background::Color(p.danger))
            } else {
                None
            },
            text_color: if h { Color::WHITE } else { p.text_secondary },
            border: Border {
                radius: 5.0.into(),
                ..Default::default()
            },
            shadow: Shadow::default(),
        }
    })
    .on_press(cb.on_close.clone());

    let header = container(
        row![header_drag, close_btn]
            .align_y(Alignment::Center)
            .padding(Padding {
                top: 0.0,
                right: 4.0,
                bottom: 0.0,
                left: 0.0,
            })
            .height(38.0),
    )
    .width(Length::Fill)
    .style(move |_theme: &Theme| container::Style {
        background: Some(Background::Color(p.bg_titlebar)),
        border: Border {
            color: p.border,
            width: 0.0,
            radius: 0.0.into(),
        },
        ..Default::default()
    });

    let header_divider = container(Space::with_height(1.0))
        .width(Length::Fill)
        .height(1.0)
        .style(move |_theme: &Theme| container::Style {
            background: Some(Background::Color(p.border)),
            ..Default::default()
        });

    // 2. 固定顶部控制区（通用方案列表 + 操作条 + 当前方案深/浅变体切换）
    let mut profile_rows: Vec<Element<'a, M>> = Vec::new();
    let mut cur_row = row![].spacing(6).align_y(Alignment::Center);
    let mut used_w = 0.0_f32;

    let mut chip_items: Vec<(String, bool, M)> = Vec::with_capacity(1 + props.profiles.len());
    chip_items.push((
        t.appearance_default_profile.to_string(),
        props.active_profile_id.is_none(),
        (cb.on_select_profile)(None),
    ));
    for prof in props.profiles {
        let sel = props.active_profile_id == Some(prof.id.as_str());
        let label = t
            .builtin_preset_name(&prof.id)
            .map(str::to_string)
            .unwrap_or_else(|| prof.name.clone());
        chip_items.push((label, sel, (cb.on_select_profile)(Some(prof.id.clone()))));
    }
    let chip_font = fs(11.0);
    let max_row_w = 332.0_f32;
    for (label, selected, msg) in chip_items {
        let display = truncate_text_to_width(&label, chip_font, 140.0);
        let est_w = estimate_text_width_px(&display, chip_font) + 22.0;
        if used_w > 0.0 && used_w + est_w > max_row_w {
            let full =
                std::mem::replace(&mut cur_row, row![].spacing(6).align_y(Alignment::Center));
            profile_rows.push(full.into());
            used_w = 0.0;
        }
        cur_row = cur_row.push(
            button(
                text(display)
                    .size(chip_font)
                    .color(if selected { p.accent } else { p.text_secondary })
                    .wrapping(Wrapping::None),
            )
            .padding([4, 9])
            .style(move |_theme: &Theme, status: button::Status| {
                let h = matches!(status, button::Status::Hovered | button::Status::Pressed);
                button::Style {
                    background: Some(Background::Color(if selected {
                        p.accent_soft
                    } else if h {
                        p.hover
                    } else {
                        p.bg_primary
                    })),
                    text_color: if selected { p.accent } else { p.text_secondary },
                    border: Border {
                        color: if selected { p.accent } else { p.border },
                        width: 1.0,
                        radius: 6.0.into(),
                    },
                    shadow: Shadow::default(),
                }
            })
            .on_press(msg),
        );
        used_w += est_w + 6.0;
    }
    if used_w > 0.0 {
        profile_rows.push(cur_row.into());
    }
    let needs_profile_scroll = profile_rows.len() > 3;
    let profiles_col = column(profile_rows).spacing(5).width(Length::Fill);
    let profiles_box: Element<'a, M> = if needs_profile_scroll {
        auto_hide_scroll(p, profiles_col, props.scrollbar_visible, 4.0)
            .height(Length::Fixed(96.0))
            .into()
    } else {
        profiles_col.into()
    };

    let action_bar = row![
        small_action_btn(
            p,
            t.rename,
            is_user_custom,
            false,
            cb.on_start_rename.clone()
        ),
        small_action_btn(
            p,
            t.appearance_delete,
            is_user_custom,
            true,
            cb.on_delete_profile.clone(),
        ),
        Space::with_width(Length::Fill),
        small_action_btn(
            p,
            t.appearance_import,
            true,
            false,
            cb.on_import_json.clone(),
        ),
        small_action_btn(
            p,
            t.appearance_export,
            true,
            false,
            cb.on_export_json.clone(),
        ),
    ]
    .spacing(4)
    .align_y(Alignment::Center);

    let base_seg = container(
        row![
            segment_btn(
                p,
                t.appearance_dark_track,
                props.preview_base == AppearanceBase::Dark,
                (cb.on_switch_base)(AppearanceBase::Dark),
            ),
            segment_btn(
                p,
                t.appearance_light_track,
                props.preview_base == AppearanceBase::Light,
                (cb.on_switch_base)(AppearanceBase::Light),
            ),
        ]
        .spacing(2),
    )
    .padding(2)
    .width(Length::Fixed(188.0))
    .style(move |_theme: &Theme| container::Style {
        background: Some(Background::Color(p.bg_primary)),
        border: Border {
            color: p.border,
            width: 1.0,
            radius: 7.0.into(),
        },
        ..Default::default()
    });

    let mut fixed_top = column![profiles_box, action_bar, base_seg]
        .spacing(8)
        .padding([10, 14])
        .width(Length::Fill);

    if let Some(_mode) = props.naming_mode {
        let name_input = text_input(t.appearance_profile_name_placeholder, props.name_input)
            .id(studio_profile_name_input_id())
            .on_input(cb.on_name_input)
            .on_submit(cb.on_name_confirm.clone())
            .font(font_regular())
            .size(fs(12.0))
            .padding([5, 8])
            .width(Length::Fill)
            .style(move |_theme: &Theme, status: text_input::Status| {
                let focused = matches!(status, text_input::Status::Focused);
                text_input::Style {
                    background: Background::Color(p.bg_primary),
                    border: Border {
                        color: if focused { p.accent } else { p.border },
                        width: 1.0,
                        radius: 5.0.into(),
                    },
                    icon: p.text_tertiary,
                    placeholder: p.text_tertiary,
                    value: p.text_primary,
                    selection: p.accent_soft,
                }
            });
        let inline_row = row![
            name_input,
            inline_confirm(
                p,
                t.cancel,
                t.confirm,
                cb.on_name_cancel.clone(),
                cb.on_name_confirm.clone(),
            ),
        ]
        .spacing(6)
        .align_y(Alignment::Center);
        fixed_top = fixed_top.push(inline_row);
        if let Some(err) = props.name_error {
            fixed_top = fixed_top.push(text(err).size(fs(10.0)).color(p.danger));
        }
    }

    let fixed_top_box = container(fixed_top)
        .width(Length::Fill)
        .style(move |_theme: &Theme| container::Style {
            background: Some(Background::Color(p.bg_secondary)),
            ..Default::default()
        });

    let top_divider = container(Space::with_height(1.0))
        .width(Length::Fill)
        .height(1.0)
        .style(move |_theme: &Theme| container::Style {
            background: Some(Background::Color(p.border)),
            ..Default::default()
        });

    // 3. 可滚动编辑正文
    let bg_cfg = props
        .active_variant
        .map(|v| v.background.clone())
        .unwrap_or_default();

    let bg_seg = container(
        row![
            segment_btn(
                p,
                t.appearance_bg_solid,
                bg_cfg.mode == BackgroundMode::Solid,
                (cb.on_set_bg_mode)(BackgroundMode::Solid),
            ),
            segment_btn(
                p,
                t.appearance_bg_image,
                bg_cfg.mode == BackgroundMode::Image,
                (cb.on_set_bg_mode)(BackgroundMode::Image),
            ),
            segment_btn(
                p,
                t.appearance_bg_wallpaper,
                bg_cfg.mode == BackgroundMode::Wallpaper,
                (cb.on_set_bg_mode)(BackgroundMode::Wallpaper),
            ),
        ]
        .spacing(2),
    )
    .padding(2)
    .width(Length::Fill)
    .style(move |_theme: &Theme| container::Style {
        background: Some(Background::Color(p.bg_primary)),
        border: Border {
            color: p.border,
            width: 1.0,
            radius: 7.0.into(),
        },
        ..Default::default()
    });

    let mut bg_col = column![section_label(p, t.appearance_bg_section), bg_seg]
        .spacing(8)
        .width(Length::Fill);

    match bg_cfg.mode {
        BackgroundMode::Solid => {}
        BackgroundMode::Image => {
            let file_label = bg_cfg
                .image_path
                .as_deref()
                .map(crate::ui::appearance::display_background_file_name)
                .unwrap_or_else(|| t.appearance_bg_no_image.to_string());
            bg_col = bg_col.push(
                row![
                    text(file_label)
                        .size(fs(11.0))
                        .color(p.text_secondary)
                        .wrapping(Wrapping::None)
                        .width(Length::Fill),
                    small_action_btn(
                        p,
                        t.appearance_pick_image,
                        true,
                        false,
                        cb.on_pick_bg_image.clone(),
                    ),
                ]
                .spacing(8)
                .align_y(Alignment::Center),
            );
        }
        BackgroundMode::Wallpaper => {
            let status_text = if props.wallpaper_missing {
                t.appearance_wallpaper_missing.to_string()
            } else if let Some(name) = props.background_source_name {
                t.appearance_wallpaper_synced.replace("{name}", name)
            } else {
                t.appearance_wallpaper_synced.replace("{name}", "Windows")
            };
            bg_col = bg_col.push(
                row![
                    text(status_text)
                        .size(fs(11.0))
                        .color(if props.wallpaper_missing {
                            p.danger
                        } else {
                            p.text_secondary
                        })
                        .wrapping(Wrapping::None)
                        .width(Length::Fill),
                    small_action_btn(
                        p,
                        t.appearance_refresh_wallpaper,
                        true,
                        false,
                        cb.on_refresh_wallpaper.clone(),
                    ),
                ]
                .spacing(8)
                .align_y(Alignment::Center),
            );
        }
    }

    if bg_cfg.mode != BackgroundMode::Solid {
        let blur_row = row![
            text(t.appearance_bg_blur)
                .size(fs(11.0))
                .color(p.text_secondary)
                .width(Length::Fixed(64.0)),
            slider(0.0..=40.0, bg_cfg.blur, cb.on_blur_change)
                .step(1.0_f32)
                .width(Length::Fill)
                .on_release(cb.on_blur_release.clone()),
            container(
                text(format!("{:.0}", bg_cfg.blur))
                    .size(fs(11.0))
                    .color(p.text_tertiary),
            )
            .width(Length::Fixed(34.0))
            .align_x(Alignment::End),
        ]
        .spacing(8)
        .align_y(Alignment::Center);

        let scrim_pct = (bg_cfg.scrim * 100.0).round() as u32;
        let scrim_row = row![
            text(t.appearance_bg_scrim)
                .size(fs(11.0))
                .color(p.text_secondary)
                .width(Length::Fixed(64.0)),
            slider(0.0..=0.85, bg_cfg.scrim, cb.on_scrim_change)
                .step(0.01_f32)
                .width(Length::Fill)
                .on_release(cb.on_scrim_release.clone()),
            container(
                text(format!("{scrim_pct}%"))
                    .size(fs(11.0))
                    .color(p.text_tertiary),
            )
            .width(Length::Fixed(34.0))
            .align_x(Alignment::End),
        ]
        .spacing(8)
        .align_y(Alignment::Center);

        let op_pct = (bg_cfg.panel_opacity * 100.0).round() as u32;
        let op_row = row![
            text(t.appearance_panel_opacity)
                .size(fs(11.0))
                .color(p.text_secondary)
                .width(Length::Fixed(64.0)),
            slider(0.25..=1.0, bg_cfg.panel_opacity, cb.on_opacity_change)
                .step(0.01_f32)
                .width(Length::Fill)
                .on_release(cb.on_opacity_release.clone()),
            container(
                text(format!("{op_pct}%"))
                    .size(fs(11.0))
                    .color(p.text_tertiary),
            )
            .width(Length::Fixed(34.0))
            .align_x(Alignment::End),
        ]
        .spacing(8)
        .align_y(Alignment::Center);

        bg_col = bg_col.push(blur_row).push(scrim_row).push(op_row);
    }

    let bg_card = container(bg_col)
        .width(Length::Fill)
        .padding([11, 12])
        .style(card_style(p));

    // 基础 6 色卡片
    let mut core_col = column![section_label(p, t.appearance_core_colors)]
        .spacing(4)
        .width(Length::Fill);

    let ratio = contrast_ratio(props.palette.bg_primary, props.palette.text_primary);
    if ratio < 3.0 {
        core_col = core_col.push(
            container(
                text(
                    t.appearance_low_contrast_warn
                        .replace("{ratio}", &format!("{ratio:.1}")),
                )
                .size(fs(10.0))
                .color(p.danger),
            )
            .width(Length::Fill)
            .padding([5, 8])
            .style(move |_theme: &Theme| container::Style {
                background: Some(Background::Color(with_alpha(p.danger, 0.10))),
                border: Border {
                    color: with_alpha(p.danger, 0.35),
                    width: 1.0,
                    radius: 5.0.into(),
                },
                ..Default::default()
            }),
        );
    }

    for &slot in &CORE_COLOR_SLOTS {
        core_col = core_col.push(color_slot_row(p, &props, &cb, slot));
    }
    let core_card = container(core_col)
        .width(Length::Fill)
        .padding([11, 12])
        .style(card_style(p));

    // 高级 15 色槽折叠区
    let override_count = props
        .active_variant
        .map(|v| v.colors.advanced_override_count())
        .unwrap_or(0);
    let adv_title = if props.advanced_open {
        format!(
            "▾ {}",
            t.appearance_advanced_colors
                .replace("{count}", &override_count.to_string())
        )
    } else {
        format!(
            "▸ {}",
            t.appearance_advanced_colors
                .replace("{count}", &override_count.to_string())
        )
    };
    let adv_header = button(
        text(adv_title)
            .size(fs(11.0))
            .font(font_semibold())
            .color(p.text_secondary)
            .width(Length::Fill),
    )
    .width(Length::Fill)
    .padding([4, 2])
    .style(move |_theme: &Theme, status: button::Status| {
        let h = matches!(status, button::Status::Hovered | button::Status::Pressed);
        button::Style {
            background: if h {
                Some(Background::Color(p.hover))
            } else {
                None
            },
            text_color: if h { p.text_primary } else { p.text_secondary },
            border: Border {
                radius: 5.0.into(),
                ..Default::default()
            },
            shadow: Shadow::default(),
        }
    })
    .on_press(cb.on_toggle_advanced.clone());

    let mut adv_col = column![adv_header].spacing(6).width(Length::Fill);
    if props.advanced_open {
        adv_col = adv_col.push(
            text(t.appearance_group_panels)
                .size(fs(10.0))
                .color(p.text_tertiary),
        );
        for &slot in &ADVANCED_PANEL_SLOTS {
            adv_col = adv_col.push(color_slot_row(p, &props, &cb, slot));
        }
        adv_col = adv_col.push(Space::with_height(2.0)).push(
            text(t.appearance_group_text)
                .size(fs(10.0))
                .color(p.text_tertiary),
        );
        for &slot in &ADVANCED_TEXT_SLOTS {
            adv_col = adv_col.push(color_slot_row(p, &props, &cb, slot));
        }
        adv_col = adv_col.push(Space::with_height(2.0)).push(
            text(t.appearance_group_accent)
                .size(fs(10.0))
                .color(p.text_tertiary),
        );
        for &slot in &ADVANCED_ACCENT_SLOTS {
            adv_col = adv_col.push(color_slot_row(p, &props, &cb, slot));
        }
    }
    let adv_card = container(adv_col)
        .width(Length::Fill)
        .padding([9, 12])
        .style(card_style(p));

    let body_content = column![bg_card, core_card, adv_card]
        .spacing(10)
        .padding([10, 14])
        .width(Length::Fill);

    let on_scroll_msg = cb.on_scroll.clone();
    let body_scroll = touch_scroll(
        auto_hide_scroll(p, body_content, props.scrollbar_visible, 4.0)
            .id(scrollable::Id::new("appearance-studio-scroll"))
            .on_scroll(move |_| on_scroll_msg.clone()),
        true,
    );

    // 4. 底部操作栏
    let footer_divider = container(Space::with_height(1.0))
        .width(Length::Fill)
        .height(1.0)
        .style(move |_theme: &Theme| container::Style {
            background: Some(Background::Color(p.border)),
            ..Default::default()
        });
    let footer = container(
        row![
            small_action_btn(
                p,
                t.appearance_reset_profile,
                props.has_unsaved_changes,
                false,
                cb.on_reset_profile.clone(),
            ),
            Space::with_width(Length::Fill),
            small_action_btn(
                p,
                t.appearance_save,
                is_user_custom && props.has_unsaved_changes,
                false,
                cb.on_save_profile.clone(),
            ),
            primary_action_btn(p, t.appearance_save_as, true, cb.on_start_save_as.clone()),
        ]
        .spacing(6)
        .align_y(Alignment::Center),
    )
    .width(Length::Fill)
    .padding([8, 14])
    .style(move |_theme: &Theme| container::Style {
        background: Some(Background::Color(p.bg_controls)),
        ..Default::default()
    });

    touch_scroll(
        container(
            column![
                header,
                header_divider,
                fixed_top_box,
                top_divider,
                body_scroll,
                footer_divider,
                footer,
            ]
            .width(Length::Fill)
            .height(Length::Fill),
        )
        .width(Length::Fill)
        .height(Length::Fill)
        .style(move |_theme: &Theme| container::Style {
            background: Some(Background::Color(p.bg_primary)),
            ..Default::default()
        }),
        false,
    )
}

fn color_slot_row<'a, M: Clone + 'a>(
    p: UiPalette,
    props: &AppearanceStudioProps<'a>,
    cb: &AppearanceStudioCallbacks<M>,
    slot: ColorSlot,
) -> Element<'a, M> {
    let t = props.texts;
    let is_selected = props.selected_slot == Some(slot);
    let override_hex = props.active_variant.and_then(|v| v.colors.get(slot));
    let saved_hex = props.saved_variant.and_then(|v| v.colors.get(slot));
    let is_slot_dirty = override_hex != saved_hex;
    let current_col = props.palette.resolved_slot_color(slot);
    let display_hex = override_hex
        .map(|s| s.to_string())
        .unwrap_or_else(|| color_to_hex(current_col));
    let swatch_col = Color {
        a: 1.0,
        ..current_col
    };

    let swatch = container(Space::new(18.0, 18.0)).style(move |_theme: &Theme| container::Style {
        background: Some(Background::Color(swatch_col)),
        border: Border {
            color: p.border_strong,
            width: 1.0,
            radius: 4.0.into(),
        },
        ..Default::default()
    });

    let mut row_items = row![
        swatch,
        text(slot_label(t, slot))
            .size(fs(11.0))
            .color(if is_selected {
                p.accent
            } else {
                p.text_primary
            })
            .width(Length::Fill),
    ]
    .spacing(8)
    .align_y(Alignment::Center);

    if slot == ColorSlot::BgControls {
        row_items = row_items.push(
            button(
                text(t.appearance_match_bg_primary)
                    .size(fs(10.0))
                    .color(p.text_secondary)
                    .wrapping(Wrapping::None),
            )
            .padding([2, 6])
            .style(move |_theme: &Theme, status: button::Status| {
                let h = matches!(status, button::Status::Hovered | button::Status::Pressed);
                button::Style {
                    background: Some(Background::Color(if h { p.hover } else { p.bg_primary })),
                    text_color: if h { p.accent } else { p.text_secondary },
                    border: Border {
                        color: if h { p.accent } else { p.border },
                        width: 1.0,
                        radius: 4.0.into(),
                    },
                    shadow: Shadow::default(),
                }
            })
            .on_press(cb.on_match_controls_to_primary.clone()),
        );
    }

    row_items = row_items.push(text(display_hex).size(fs(10.0)).color(p.text_tertiary));

    if is_slot_dirty {
        row_items = row_items.push(
            button(
                text(t.appearance_reset_slot)
                    .size(fs(10.0))
                    .color(p.text_secondary),
            )
            .padding([2, 6])
            .style(move |_theme: &Theme, status: button::Status| {
                let h = matches!(status, button::Status::Hovered | button::Status::Pressed);
                button::Style {
                    background: Some(Background::Color(if h {
                        p.hover
                    } else {
                        Color::TRANSPARENT
                    })),
                    text_color: if h { p.accent } else { p.text_secondary },
                    border: Border {
                        radius: 4.0.into(),
                        ..Default::default()
                    },
                    shadow: Shadow::default(),
                }
            })
            .on_press((cb.on_reset_slot)(slot)),
        );
    }

    button(row_items)
        .width(Length::Fill)
        .padding([5, 6])
        .style(move |_theme: &Theme, status: button::Status| {
            let h = matches!(status, button::Status::Hovered | button::Status::Pressed);
            button::Style {
                background: Some(Background::Color(if is_selected {
                    p.accent_soft
                } else if h {
                    p.hover
                } else {
                    Color::TRANSPARENT
                })),
                text_color: p.text_primary,
                border: Border {
                    radius: 5.0.into(),
                    ..Default::default()
                },
                shadow: Shadow::default(),
            }
        })
        .on_press((cb.on_select_slot)(slot))
        .into()
}

/// 渲染独立外置调色板浮窗视图
pub fn view_color_picker<'a, M: Clone + 'a>(
    props: AppearanceColorPickerProps<'a>,
    cb: AppearanceColorPickerCallbacks<M>,
) -> Element<'a, M> {
    let p = studio_surface_palette(props.palette);
    let t = props.texts;
    let current_col = props.palette.resolved_slot_color(props.slot);
    let swatch_col = Color {
        a: 1.0,
        ..current_col
    };
    let primary_dot = Color {
        a: 1.0,
        ..props.palette.bg_primary
    };

    let header_swatch =
        container(Space::new(14.0, 14.0)).style(move |_theme: &Theme| container::Style {
            background: Some(Background::Color(swatch_col)),
            border: Border {
                color: p.border_strong,
                width: 1.0,
                radius: 3.0.into(),
            },
            ..Default::default()
        });

    let close_btn = button(
        container(icon_svg(IconKind::Cross, 12.0, p.text_secondary))
            .width(26.0)
            .height(26.0)
            .align_x(Alignment::Center)
            .align_y(Alignment::Center),
    )
    .padding(0)
    .style(move |_theme: &Theme, status: button::Status| {
        let h = matches!(status, button::Status::Hovered | button::Status::Pressed);
        button::Style {
            background: if h {
                Some(Background::Color(p.danger))
            } else {
                None
            },
            text_color: if h { Color::WHITE } else { p.text_secondary },
            border: Border {
                radius: 5.0.into(),
                ..Default::default()
            },
            shadow: Shadow::default(),
        }
    })
    .on_press(cb.on_close);

    let header = container(
        row![
            header_swatch,
            text(slot_label(t, props.slot))
                .size(fs(12.0))
                .font(font_semibold())
                .color(p.text_primary)
                .wrapping(Wrapping::None),
            Space::with_width(Length::Fill),
            close_btn,
        ]
        .spacing(8)
        .align_y(Alignment::Center)
        .padding([0, 8])
        .height(34.0),
    )
    .width(Length::Fill)
    .style(move |_theme: &Theme| container::Style {
        background: Some(Background::Color(p.bg_titlebar)),
        ..Default::default()
    });

    let divider = container(Space::with_height(1.0))
        .width(Length::Fill)
        .height(1.0)
        .style(move |_theme: &Theme| container::Style {
            background: Some(Background::Color(p.border)),
            ..Default::default()
        });

    let (h, s, v) = props.picker_hsv;
    let sv_canvas = Canvas::new(SvSquareCanvas {
        hue: h,
        sat: s,
        val: v,
        dragging: props.picker_dragging_sv,
        on_change: cb.on_color_sv_change,
    })
    .width(Length::Fill)
    .height(150.0);

    let hue_canvas = Canvas::new(HueSliderCanvas {
        hue: h,
        dragging: props.picker_dragging_hue,
        on_change: cb.on_color_hue_change,
    })
    .width(Length::Fill)
    .height(18.0);

    let hex_body = props
        .picker_hex
        .trim()
        .strip_prefix('#')
        .or_else(|| props.picker_hex.trim().strip_prefix('＃'))
        .unwrap_or(props.picker_hex.trim());
    let hex_has_invalid_char = !hex_body.bytes().all(|b| b.is_ascii_hexdigit());

    let hex_input = text_input("#8b5cf6", props.picker_hex)
        .id(studio_hex_input_id())
        .on_input(cb.on_color_hex_input)
        .on_submit(cb.on_color_hex_submit)
        .font(font_regular())
        .size(fs(11.0))
        .padding([4, 7])
        .width(92.0)
        .style(move |_theme: &Theme, status: text_input::Status| {
            let focused = matches!(status, text_input::Status::Focused);
            let border_color = if hex_has_invalid_char {
                p.danger
            } else if focused {
                p.accent
            } else {
                p.border
            };
            text_input::Style {
                background: Background::Color(p.bg_secondary),
                border: Border {
                    color: border_color,
                    width: 1.0,
                    radius: 5.0.into(),
                },
                icon: p.text_tertiary,
                placeholder: p.text_tertiary,
                value: p.text_primary,
                selection: p.accent_soft,
            }
        });

    let mut bottom_row = row![
        text("HEX").size(fs(10.0)).color(p.text_tertiary),
        hex_input,
        Space::with_width(Length::Fill),
    ]
    .spacing(6)
    .align_y(Alignment::Center);

    if props.slot == ColorSlot::Accent {
        let mut dots = row![].spacing(4).align_y(Alignment::Center);
        for &(_, hex) in &ACCENT_PRESETS {
            let c = hex_to_color(hex);
            dots = dots.push(
                button(
                    container(Space::new(16.0, 16.0)).style(move |_theme: &Theme| {
                        container::Style {
                            background: Some(Background::Color(c)),
                            border: Border {
                                color: p.border,
                                width: 1.0,
                                radius: 8.0.into(),
                            },
                            ..Default::default()
                        }
                    }),
                )
                .padding(0)
                .style(|_theme: &Theme, _status: button::Status| button::Style {
                    background: None,
                    ..Default::default()
                })
                .on_press((cb.on_preset_accent)(hex.to_string())),
            );
        }
        bottom_row = bottom_row.push(dots);
    } else if props.slot == ColorSlot::BgControls {
        let dot = container(Space::new(10.0, 10.0)).style(move |_theme: &Theme| container::Style {
            background: Some(Background::Color(primary_dot)),
            border: Border {
                color: p.border_strong,
                width: 1.0,
                radius: 3.0.into(),
            },
            ..Default::default()
        });
        bottom_row = bottom_row.push(
            button(
                row![
                    dot,
                    text(t.appearance_match_bg_primary)
                        .size(fs(10.0))
                        .color(p.text_secondary)
                        .wrapping(Wrapping::None),
                ]
                .spacing(4)
                .align_y(Alignment::Center),
            )
            .padding([3, 7])
            .style(move |_theme: &Theme, status: button::Status| {
                let h = matches!(status, button::Status::Hovered | button::Status::Pressed);
                button::Style {
                    background: Some(Background::Color(if h { p.hover } else { p.bg_secondary })),
                    text_color: if h { p.accent } else { p.text_secondary },
                    border: Border {
                        color: if h { p.accent } else { p.border },
                        width: 1.0,
                        radius: 4.0.into(),
                    },
                    shadow: Shadow::default(),
                }
            })
            .on_press(cb.on_match_controls_to_primary),
        );
    }

    let body = column![sv_canvas, hue_canvas, bottom_row]
        .spacing(8)
        .padding(10)
        .width(Length::Fill);

    touch_scroll(
        container(
            column![header, divider, body]
                .width(Length::Fill)
                .height(Length::Fill),
        )
        .width(Length::Fill)
        .height(Length::Fill)
        .style(move |_theme: &Theme| container::Style {
            background: Some(Background::Color(p.bg_primary)),
            border: Border {
                color: p.border_strong,
                width: 1.0,
                radius: 0.0.into(),
            },
            ..Default::default()
        }),
        false,
    )
}
