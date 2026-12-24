//! 歌单侧栏视图（全部歌曲、收藏虚拟视图、用户歌单、内联新建/重命名、删除 6 秒撤销）

use iced::widget::text::Wrapping;
use iced::widget::{button, column, container, mouse_area, row, text_input, tooltip, Space};
use iced::{Alignment, Background, Border, Element, Length, Padding, Shadow, Theme};

use crate::i18n::Texts;
use crate::models::Playlist;
use crate::state::DeletedPlaylistRecord;
use crate::ui::icons::{icon_svg, IconKind};
use crate::ui::theme::{font_regular, ui_text as text, with_alpha, UiPalette};
use crate::ui::views::plugin_modal::MountedSlotItem;
use crate::ui::widgets::{
    app_tooltip, auto_hide_scroll, gradient_text, inline_confirm, marquee_text_styled,
    playing_bars, sidebar_nav_item_button, touch_scroll,
};
use crate::utils::playback::is_playback_source_view;
use crate::utils::playlist::FAVORITES_VIEW_ID;

pub fn create_playlist_input_id() -> text_input::Id {
    text_input::Id::new("sidebar-create-playlist-input")
}

pub fn rename_playlist_input_id() -> text_input::Id {
    text_input::Id::new("sidebar-rename-playlist-input")
}

/// 歌单侧栏渲染参数
pub struct PlaylistSidebarProps<'a> {
    pub palette: UiPalette,
    pub texts: &'a Texts,
    pub total_tracks: usize,
    pub favorite_count: usize,
    pub playlists: &'a [Playlist],
    pub active_playlist_id: Option<&'a str>,
    pub playing_from_playlist_id: Option<&'a str>,
    pub has_current_track: bool,
    pub is_playing: bool,
    pub anim_elapsed_secs: f32,
    pub marquee_elapsed_secs: f32,
    pub hovered_playlist_id: Option<&'a str>,
    pub dragging_playlist_id: Option<&'a str>,
    pub drop_playlist_slot: Option<usize>,
    pub editing_playlist_id: Option<&'a str>,
    pub editing_name: &'a str,
    pub editing_error: Option<&'a str>,
    pub creating_playlist: bool,
    pub creating_name: &'a str,
    pub creating_error: Option<&'a str>,
    pub deleted_undo: Option<&'a DeletedPlaylistRecord>,
    pub plugin_slots: &'a [MountedSlotItem],
    pub scrollbar_visible: bool,
}

/// 歌单侧栏消息回调
pub struct PlaylistSidebarCallbacks<M> {
    pub on_select_view: fn(Option<String>) -> M,
    pub on_playlist_enter: fn(String) -> M,
    pub on_playlist_exit: fn(String) -> M,
    pub on_drag_start: fn(String) -> M,
    pub on_start_rename: fn(String) -> M,
    pub on_rename_input: fn(String) -> M,
    pub on_rename_confirm: M,
    pub on_rename_cancel: M,
    pub on_delete_playlist: fn(String) -> M,
    pub on_add_files_to_playlist: fn(String) -> M,
    pub on_undo_delete: M,
    pub on_start_create: M,
    pub on_create_input: fn(String) -> M,
    pub on_create_confirm: M,
    pub on_create_cancel: M,
    pub on_plugin_slot: fn(String, String) -> M,
    pub on_scroll: fn(f32) -> M,
}

/// 渲染 250px 歌单侧栏主体（不含外层 16px 边缘把手槽与右侧分隔线）
pub fn view<'a, M: Clone + 'a>(
    props: PlaylistSidebarProps<'a>,
    cb: PlaylistSidebarCallbacks<M>,
) -> Element<'a, M> {
    let p = props.palette;
    let t = props.texts;

    // 1. 全部歌曲
    let all_active = props.active_playlist_id.is_none();
    let all_source = is_playback_source_view(
        props.playing_from_playlist_id,
        None,
        props.has_current_track,
    );
    let all_item = fixed_side_item(
        p,
        all_active,
        all_source,
        IconKind::MusicNote,
        t.all_songs,
        props.total_tracks,
        props.is_playing,
        props.anim_elapsed_secs,
        (cb.on_select_view)(None),
    );

    // 2. 收藏虚拟视图
    let fav_active = props.active_playlist_id == Some(FAVORITES_VIEW_ID);
    let fav_source = is_playback_source_view(
        props.playing_from_playlist_id,
        Some(FAVORITES_VIEW_ID),
        props.has_current_track,
    );
    let fav_item = fixed_side_item(
        p,
        fav_active,
        fav_source,
        if fav_active {
            IconKind::HeartFilled
        } else {
            IconKind::HeartOutline
        },
        t.favorites,
        props.favorite_count,
        props.is_playing,
        props.anim_elapsed_secs,
        (cb.on_select_view)(Some(FAVORITES_VIEW_ID.to_string())),
    );

    // 3. 分组小标题 "歌单"
    let section_header = container(
        text(t.playlists)
            .size(crate::ui::theme::fs(10.0))
            .color(p.text_tertiary),
    )
    .padding(Padding {
        top: 12.0,
        right: 7.0,
        bottom: 5.0,
        left: 7.0,
    });

    // 4. 用户歌单滚动列表（支持拖拽调整顺序及 2px 强调色落点指示线）
    let mut pl_col = column![].spacing(1).width(Length::Fill);
    let drop_line = |p: UiPalette| -> Element<'a, M> {
        container(Space::with_height(2.0))
            .width(Length::Fill)
            .height(2.0)
            .style(move |_theme: &Theme| container::Style {
                background: Some(Background::Color(p.accent)),
                border: Border {
                    radius: 1.0.into(),
                    ..Default::default()
                },
                ..Default::default()
            })
            .into()
    };
    for (idx, pl) in props.playlists.iter().enumerate() {
        if props.drop_playlist_slot == Some(idx) {
            pl_col = pl_col.push(drop_line(p));
        }
        let is_editing = props.editing_playlist_id == Some(pl.id.as_str());
        if is_editing {
            pl_col = pl_col.push(editing_playlist_row(
                p,
                t,
                props.editing_name,
                props.editing_error,
                cb.on_rename_input,
                cb.on_rename_cancel.clone(),
                cb.on_rename_confirm.clone(),
            ));
        } else {
            let active = props.active_playlist_id == Some(pl.id.as_str());
            let source = is_playback_source_view(
                props.playing_from_playlist_id,
                Some(pl.id.as_str()),
                props.has_current_track,
            );
            let hovered = props.hovered_playlist_id == Some(pl.id.as_str());
            let is_dragging = props.dragging_playlist_id == Some(pl.id.as_str());
            pl_col = pl_col.push(user_playlist_row(
                p,
                t,
                pl,
                active,
                source,
                hovered,
                is_dragging,
                props.playlists.len() > 1,
                props.is_playing,
                props.anim_elapsed_secs,
                props.marquee_elapsed_secs,
                &cb,
            ));
        }
    }
    if !props.playlists.is_empty() && props.drop_playlist_slot == Some(props.playlists.len()) {
        pl_col = pl_col.push(drop_line(p));
    }

    let on_scroll_fn = cb.on_scroll;
    let pl_scroll = touch_scroll(
        auto_hide_scroll(p, pl_col, props.scrollbar_visible, 8.0)
            .on_scroll(move |vp| on_scroll_fn(vp.absolute_offset().y)),
        true,
    );

    // 5. 底部区：删除 6 秒撤销浮条 + 新建歌单入口
    let mut footer_col = column![].spacing(6).width(Length::Fill);

    if let Some(undo_rec) = props.deleted_undo {
        let undo_msg = t.playlist_deleted(&undo_rec.playlist.name);
        let undo_btn = button(
            container(
                text(t.undo)
                    .size(crate::ui::theme::fs(11.0))
                    .color(p.accent),
            )
            .height(Length::Fill)
            .align_y(Alignment::Center),
        )
        .height(20.0)
        .padding([0, 6])
        .style(move |_theme: &Theme, status: button::Status| {
            let hovered = matches!(status, button::Status::Hovered | button::Status::Pressed);
            button::Style {
                background: Some(Background::Color(if hovered {
                    p.accent_soft_hover
                } else {
                    p.accent_soft
                })),
                text_color: p.accent,
                border: Border {
                    radius: 4.0.into(),
                    ..Default::default()
                },
                shadow: Shadow::default(),
            }
        })
        .on_press(cb.on_undo_delete.clone());

        let undo_bar = container(
            row![
                text(undo_msg)
                    .size(crate::ui::theme::fs(11.0))
                    .color(p.text_secondary)
                    .wrapping(Wrapping::None)
                    .width(Length::Fill),
                undo_btn,
            ]
            .spacing(6)
            .align_y(Alignment::Center),
        )
        .width(Length::Fill)
        .padding(Padding {
            top: 5.0,
            right: 6.0,
            bottom: 5.0,
            left: 8.0,
        })
        .style(move |_theme: &Theme| container::Style {
            background: Some(Background::Color(p.bg_elevated)),
            border: Border {
                color: p.border,
                width: 1.0,
                radius: 6.0.into(),
            },
            shadow: Shadow::default(),
            text_color: Some(p.text_secondary),
        });
        footer_col = footer_col.push(undo_bar);
    }

    if props.creating_playlist {
        footer_col = footer_col.push(creating_playlist_box(
            p,
            t,
            props.creating_name,
            props.creating_error,
            cb.on_create_input,
            cb.on_create_cancel,
            cb.on_create_confirm,
        ));
    } else {
        let create_btn = button(
            row![
                icon_svg(IconKind::Plus, 13.0, p.text_tertiary),
                text(t.new_playlist).size(crate::ui::theme::fs(12.0)),
            ]
            .spacing(6)
            .align_y(Alignment::Center)
            .height(Length::Fill),
        )
        .width(Length::Fill)
        .height(28.0)
        .padding([0, 7])
        .style(move |_theme: &Theme, status: button::Status| {
            let hovered = matches!(status, button::Status::Hovered | button::Status::Pressed);
            button::Style {
                background: if hovered {
                    Some(Background::Color(p.hover))
                } else {
                    None
                },
                text_color: if hovered { p.accent } else { p.text_tertiary },
                border: Border {
                    radius: 6.0.into(),
                    ..Default::default()
                },
                shadow: Shadow::default(),
            }
        })
        .on_press(cb.on_start_create);
        footer_col = footer_col.push(create_btn);
    }

    // 匿名插件挂载点：sidebar.footer（无插件注册时不渲染任何元素）
    for slot in props.plugin_slots {
        let pid = slot.plugin_id.clone();
        let sid = slot.slot_id.clone();
        let slot_btn = button(
            row![
                icon_svg(IconKind::Plug, 13.0, p.text_tertiary),
                text(slot.label.clone()).size(crate::ui::theme::fs(12.0)),
            ]
            .spacing(6)
            .align_y(Alignment::Center)
            .height(Length::Fill),
        )
        .width(Length::Fill)
        .height(28.0)
        .padding([0, 7])
        .style(move |_theme: &Theme, status: button::Status| {
            let hovered = matches!(status, button::Status::Hovered | button::Status::Pressed);
            button::Style {
                background: if hovered {
                    Some(Background::Color(p.hover))
                } else {
                    None
                },
                text_color: if hovered { p.accent } else { p.text_tertiary },
                border: Border {
                    radius: 6.0.into(),
                    ..Default::default()
                },
                shadow: Shadow::default(),
            }
        })
        .on_press((cb.on_plugin_slot)(pid, sid));
        footer_col = footer_col.push(slot_btn);
    }

    let footer = container(footer_col).width(Length::Fill).padding(Padding {
        top: 6.0,
        right: 0.0,
        bottom: 0.0,
        left: 0.0,
    });

    container(
        column![all_item, fav_item, section_header, pl_scroll, footer]
            .spacing(1)
            .width(Length::Fill)
            .height(Length::Fill),
    )
    .width(Length::Fill)
    .height(Length::Fill)
    .padding(Padding {
        top: 8.0,
        right: 4.0,
        bottom: 10.0,
        left: 8.0,
    })
    .into()
}

#[allow(clippy::too_many_arguments)]
fn fixed_side_item<'a, M: Clone + 'a>(
    p: UiPalette,
    active: bool,
    is_source: bool,
    icon: IconKind,
    label: &'a str,
    count: usize,
    is_playing: bool,
    elapsed_secs: f32,
    on_press: M,
) -> Element<'a, M> {
    let fg = if active { p.accent } else { p.text_secondary };
    let count_color = if active {
        with_alpha(p.accent, 0.75)
    } else {
        p.text_tertiary
    };
    let lead: Element<'a, M> = if is_source {
        playing_bars(12.0, p.accent, elapsed_secs, is_playing)
    } else {
        icon_svg(icon, 14.0, fg).into()
    };

    let label_el: Element<'a, M> = if active {
        container(gradient_text(
            label,
            12.0,
            p.brand_from,
            p.brand_to,
            font_regular(),
        ))
        .width(Length::Fill)
        .align_y(Alignment::Center)
        .into()
    } else {
        text(label)
            .size(crate::ui::theme::fs(12.0))
            .font(font_regular())
            .color(fg)
            .wrapping(Wrapping::None)
            .width(Length::Fill)
            .into()
    };

    let content = row![
        container(lead)
            .width(14.0)
            .height(14.0)
            .align_x(Alignment::Center)
            .align_y(Alignment::Center),
        label_el,
        text(count.to_string())
            .size(crate::ui::theme::fs(10.0))
            .color(count_color),
    ]
    .spacing(7)
    .align_y(Alignment::Center)
    .height(Length::Fill);

    sidebar_nav_item_button(p, content, active, on_press).into()
}

#[allow(clippy::too_many_arguments)]
fn user_playlist_row<'a, M: Clone + 'a>(
    p: UiPalette,
    t: &'a Texts,
    pl: &'a Playlist,
    active: bool,
    is_source: bool,
    hovered: bool,
    is_dragging: bool,
    can_drag: bool,
    is_playing: bool,
    elapsed_secs: f32,
    marquee_elapsed_secs: f32,
    cb: &PlaylistSidebarCallbacks<M>,
) -> Element<'a, M> {
    let fg = if active { p.accent } else { p.text_secondary };
    let count_color = if active {
        with_alpha(p.accent, 0.75)
    } else {
        p.text_tertiary
    };
    let show_drag_handle = can_drag && (hovered || is_dragging);
    let lead_el: Element<'a, M> = if show_drag_handle {
        mouse_area(
            container(icon_svg(IconKind::DragSixDots, 14.0, p.text_tertiary))
                .width(16.0)
                .height(24.0)
                .align_x(Alignment::Center)
                .align_y(Alignment::Center),
        )
        .interaction(iced::mouse::Interaction::Grab)
        .on_press((cb.on_drag_start)(pl.id.clone()))
        .into()
    } else {
        let icon: Element<'a, M> = if is_source {
            playing_bars(12.0, p.accent, elapsed_secs, is_playing)
        } else {
            icon_svg(IconKind::Bookmark, 14.0, fg).into()
        };
        container(icon)
            .width(16.0)
            .height(24.0)
            .align_x(Alignment::Center)
            .align_y(Alignment::Center)
            .into()
    };

    // 左侧标题区独立捕获单击/双击，不包裹最左侧拖拽把手与右侧重命名/删除按钮，防止拖拽或点按钮误播
    let main_click = mouse_area(
        container(marquee_text_styled(
            &pl.name,
            12.0,
            fg,
            if active {
                Some((p.brand_from, p.brand_to))
            } else {
                None
            },
            hovered,
            marquee_elapsed_secs,
            if hovered { 92.0 } else { 155.0 },
        ))
        .align_y(Alignment::Center)
        .height(Length::Fill)
        .width(Length::Fill),
    )
    .on_press((cb.on_select_view)(Some(pl.id.clone())));

    let right_slot: Element<'a, M> = if hovered {
        let add_files_btn = button(
            container(icon_svg(IconKind::Plus, 14.0, p.text_secondary))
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
                text_color: if h { p.accent } else { p.text_secondary },
                border: Border {
                    radius: 5.0.into(),
                    ..Default::default()
                },
                shadow: Shadow::default(),
            }
        })
        .on_press((cb.on_add_files_to_playlist)(pl.id.clone()));

        let rename_btn = button(
            container(icon_svg(IconKind::RenamePencil, 15.0, p.text_secondary))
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
                text_color: if h { p.text_primary } else { p.text_secondary },
                border: Border {
                    radius: 5.0.into(),
                    ..Default::default()
                },
                shadow: Shadow::default(),
            }
        })
        .on_press((cb.on_start_rename)(pl.id.clone()));

        let delete_btn = button(
            container(icon_svg(IconKind::Trash, 15.0, p.text_secondary))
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
                    Some(Background::Color(with_alpha(p.danger, 0.14)))
                } else {
                    None
                },
                text_color: if h { p.danger } else { p.text_secondary },
                border: Border {
                    radius: 5.0.into(),
                    ..Default::default()
                },
                shadow: Shadow::default(),
            }
        })
        .on_press((cb.on_delete_playlist)(pl.id.clone()));

        row![
            app_tooltip(
                p,
                add_files_btn,
                t.add_files_to_playlist,
                tooltip::Position::Top
            ),
            app_tooltip(p, rename_btn, t.rename, tooltip::Position::Top),
            app_tooltip(p, delete_btn, t.delete_playlist, tooltip::Position::Top),
        ]
        .spacing(1)
        .align_y(Alignment::Center)
        .into()
    } else {
        text(pl.track_ids.len().to_string())
            .size(crate::ui::theme::fs(10.0))
            .color(count_color)
            .into()
    };

    let bg = if is_dragging || active {
        Some(Background::Color(p.accent_soft))
    } else if hovered {
        Some(Background::Color(p.hover))
    } else {
        None
    };

    let item_box = container(
        row![lead_el, main_click, right_slot]
            .spacing(5)
            .align_y(Alignment::Center)
            .height(Length::Fill),
    )
    .width(Length::Fill)
    .height(p.tokens.sidebar_item_height)
    .padding([0, 7])
    .style(move |_theme: &Theme| container::Style {
        background: bg,
        border: Border {
            radius: p.tokens.sidebar_item_radius.into(),
            ..Default::default()
        },
        ..Default::default()
    });

    mouse_area(item_box)
        .on_enter((cb.on_playlist_enter)(pl.id.clone()))
        .on_exit((cb.on_playlist_exit)(pl.id.clone()))
        .into()
}

fn editing_playlist_row<'a, M: Clone + 'a>(
    p: UiPalette,
    t: &'a Texts,
    value: &'a str,
    error: Option<&'a str>,
    on_input: fn(String) -> M,
    on_cancel: M,
    on_confirm: M,
) -> Element<'a, M> {
    inline_input_box(
        p,
        t,
        rename_playlist_input_id(),
        t.playlist_name,
        value,
        error,
        on_input,
        on_cancel,
        on_confirm,
    )
}

fn creating_playlist_box<'a, M: Clone + 'a>(
    p: UiPalette,
    t: &'a Texts,
    value: &'a str,
    error: Option<&'a str>,
    on_input: fn(String) -> M,
    on_cancel: M,
    on_confirm: M,
) -> Element<'a, M> {
    inline_input_box(
        p,
        t,
        create_playlist_input_id(),
        t.playlist_name,
        value,
        error,
        on_input,
        on_cancel,
        on_confirm,
    )
}

#[allow(clippy::too_many_arguments)]
fn inline_input_box<'a, M: Clone + 'a>(
    p: UiPalette,
    t: &'a Texts,
    id: text_input::Id,
    placeholder: &'a str,
    value: &'a str,
    error: Option<&'a str>,
    on_input: fn(String) -> M,
    on_cancel: M,
    on_confirm: M,
) -> Element<'a, M> {
    let input = text_input(placeholder, value)
        .id(id)
        .on_input(on_input)
        .on_submit(on_confirm.clone())
        .font(crate::ui::theme::font_regular())
        .size(crate::ui::theme::fs(12.0))
        .padding([3, 6])
        .width(Length::Fill)
        .style(
            move |_theme: &Theme, _status: text_input::Status| text_input::Style {
                background: Background::Color(p.bg_input),
                border: Border {
                    color: p.accent,
                    width: 1.0,
                    radius: 5.0.into(),
                },
                icon: p.text_tertiary,
                placeholder: p.text_tertiary,
                value: p.text_primary,
                selection: p.accent_soft_hover,
            },
        );

    let top = row![
        input,
        inline_confirm(p, t.cancel, t.save, on_cancel, on_confirm),
    ]
    .spacing(4)
    .align_y(Alignment::Center);

    let mut col = column![top].spacing(3).width(Length::Fill);
    if let Some(err) = error {
        col = col.push(
            row![
                Space::with_width(4.0),
                text(err).size(crate::ui::theme::fs(10.0)).color(p.danger)
            ]
            .align_y(Alignment::Center),
        );
    }

    container(col).width(Length::Fill).padding([3, 4]).into()
}
