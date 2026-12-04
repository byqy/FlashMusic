//! 虚拟滚动歌曲列表、紧凑模式悬浮条、整数像素跑马灯、拖拽排序、下一曲动效与 168px 歌单菜单

use std::collections::HashSet;

use iced::mouse;
use iced::widget::canvas::{self, Canvas, Frame, Geometry, Path, Stroke, Text as CanvasText};
use iced::widget::{
    button, column, container, mouse_area, row, scrollable, stack, text, text_input, tooltip, Space,
};
use iced::{
    Alignment, Background, Border, Color, Element, Font, Length, Padding, Point, Rectangle,
    Renderer, Shadow, Theme,
};

use crate::i18n::Texts;
use crate::models::{Playlist, Track};
use crate::ui::icons::{icon_svg, IconKind};
use crate::ui::theme::{
    auto_hide_scrollable_style, tooltip_container_style, with_alpha, UiPalette,
};
use crate::ui::widgets::{inline_confirm, playing_bars};
use crate::utils::marquee::marquee_metrics;
use crate::utils::playback::{format_time, is_playback_source_view};

/// 歌曲列表标准行高（像素）
pub const ROW_HEIGHT: f32 = 34.0;

pub fn song_list_scroll_id() -> scrollable::Id {
    scrollable::Id::new("song-list-scrollable")
}

pub fn rename_track_input_id() -> text_input::Id {
    text_input::Id::new("song-list-rename-track-input")
}

pub fn menu_create_playlist_input_id() -> text_input::Id {
    text_input::Id::new("playlist-menu-create-input")
}

/// 虚拟滚动可见区间切片结果
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct VirtualSlice {
    pub start: usize,
    pub end: usize,
    pub top_spacer: f32,
    pub bottom_spacer: f32,
}

/// 计算视口可见区间（上下各留 6 行缓冲）
pub fn compute_virtual_slice(total: usize, scroll_y: f32, viewport_h: f32) -> VirtualSlice {
    let first = (scroll_y.max(0.0) / ROW_HEIGHT).floor() as usize;
    let start = first.saturating_sub(6).min(total);
    let count = (viewport_h.max(200.0) / ROW_HEIGHT).ceil() as usize + 12;
    let end = (start + count).min(total);
    VirtualSlice {
        start,
        end,
        top_spacer: start as f32 * ROW_HEIGHT,
        bottom_spacer: (total.saturating_sub(end)) as f32 * ROW_HEIGHT,
    }
}

/// 估算 12px 中英文混排文本近似像素宽度（用于跑马灯溢出判定）
pub fn estimate_title_width_px(title: &str) -> f32 {
    title
        .chars()
        .map(|c| if c.is_ascii() { 6.8_f32 } else { 12.2_f32 })
        .sum()
}

/// 「添加到下一曲」300ms 确认动效叠加 Canvas（圆环扩散 + 紫底白勾上浮）
struct NextConfirmCanvas {
    accent: Color,
    progress: f32,
}

impl<M> canvas::Program<M> for NextConfirmCanvas {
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
        let p = self.progress.clamp(0.0, 1.0);
        let cx = bounds.width * 0.5;
        let cy = bounds.height * 0.5;

        // 1. 扩散圆环（0.5x -> 1.9x 淡出）
        let ring_r = 10.0 * (0.5 + 1.4 * p);
        let ring_alpha = (1.0 - p).clamp(0.0, 1.0);
        let ring = Path::circle(Point::new(cx, cy), ring_r);
        frame.stroke(
            &ring,
            Stroke::default()
                .with_color(with_alpha(self.accent, ring_alpha * 0.85))
                .with_width(2.0),
        );

        // 2. 18×18 实心主题色圆底 + 白色对勾向上漂浮 -22px 淡出
        let badge_y = cy - 22.0 * p;
        let badge_alpha = if p < 0.7 {
            1.0
        } else {
            ((1.0 - p) / 0.3).clamp(0.0, 1.0)
        };
        let circle = Path::circle(Point::new(cx, badge_y), 9.0);
        frame.fill(&circle, with_alpha(self.accent, badge_alpha));

        let check = Path::new(|b| {
            b.move_to(Point::new(cx - 4.0, badge_y + 0.2));
            b.line_to(Point::new(cx - 1.2, badge_y + 3.0));
            b.line_to(Point::new(cx + 4.2, badge_y - 2.8));
        });
        frame.stroke(
            &check,
            Stroke::default()
                .with_color(with_alpha(Color::WHITE, badge_alpha))
                .with_width(1.8)
                .with_line_cap(canvas::LineCap::Round)
                .with_line_join(canvas::LineJoin::Round),
        );

        vec![frame.into_geometry()]
    }
}

/// 紧凑模式悬停长歌名整数像素往返跑马灯 Canvas
struct MarqueeTitleCanvas {
    title: String,
    color: Color,
    distance: f32,
    duration: f32,
    elapsed_secs: f32,
}

impl<M> canvas::Program<M> for MarqueeTitleCanvas {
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
        let period = (self.duration * 2.0).max(0.1);
        let phase = (self.elapsed_secs % period) / period; // 0..1 完整往返
        let half = if phase <= 0.5 {
            phase * 2.0
        } else {
            (1.0 - phase) * 2.0
        };
        // 前 16% 停在 0，中间线性过渡到 1，末 16% 停在 1
        let ratio = if half <= 0.16 {
            0.0
        } else if half >= 0.84 {
            1.0
        } else {
            (half - 0.16) / 0.68
        };
        // 严格四舍五入整数像素偏移
        let offset_x = -(self.distance * ratio).round();

        frame.fill_text(CanvasText {
            content: self.title.clone(),
            position: Point::new(offset_x, bounds.height * 0.5),
            color: self.color,
            size: 12.0.into(),
            font: Font::with_name("Microsoft YaHei"),
            horizontal_alignment: iced::alignment::Horizontal::Left,
            vertical_alignment: iced::alignment::Vertical::Center,
            ..Default::default()
        });

        vec![frame.into_geometry()]
    }
}

/// 歌曲列表视图参数（'b 仅用于临时切片与集合借用，与返回的 Element<'a> 解耦）
pub struct SongListProps<'a, 'b> {
    pub palette: UiPalette,
    pub texts: &'a Texts,
    pub filtered_tracks: &'b [Track],
    pub total_library_tracks: usize,
    pub search_query: &'a str,
    pub active_playlist_id: Option<&'a str>,
    pub playing_from_playlist_id: Option<&'a str>,
    pub is_favorites_view: bool,
    pub current_track_id: Option<&'a str>,
    pub is_playing: bool,
    pub compact: bool,
    pub scroll_y: f32,
    pub viewport_h: f32,
    pub scrollbar_visible: bool,
    pub favorite_ids: &'b HashSet<String>,
    pub hovered_track_id: Option<&'a str>,
    pub dragging_track_id: Option<&'a str>,
    pub drop_target_id: Option<&'a str>,
    pub renaming_track_id: Option<&'a str>,
    pub renaming_text: &'a str,
    pub renaming_error: Option<&'a str>,
    pub next_confirm_track_id: Option<&'a str>,
    pub next_confirm_progress: f32,
    pub anim_elapsed_secs: f32,
    pub marquee_elapsed_secs: f32,
}

/// 歌曲列表消息回调
pub struct SongListCallbacks<M> {
    pub on_scroll: fn(f32, f32) -> M,
    pub on_row_click: fn(String) -> M,
    pub on_row_hover: fn(Option<(String, usize)>) -> M,
    pub on_start_drag: fn(String) -> M,
    pub on_play_next: fn(String) -> M,
    pub on_toggle_favorite: fn(String) -> M,
    pub on_open_playlist_menu: fn(String, usize) -> M,
    pub on_open_folder: fn(String) -> M,
    pub on_start_rename: fn(String) -> M,
    pub on_rename_input: fn(String) -> M,
    pub on_rename_confirm: M,
    pub on_rename_cancel: M,
    pub on_remove_track: fn(String) -> M,
    pub on_open_library_settings: M,
}

/// 渲染虚拟滚动歌曲列表主体
pub fn view<'a, 'b, M: Clone + 'a>(
    props: SongListProps<'a, 'b>,
    cb: SongListCallbacks<M>,
) -> Element<'a, M> {
    let p = props.palette;
    let t = props.texts;

    // 空状态判断
    if props.filtered_tracks.is_empty() {
        return empty_state_view(&props, cb.on_open_library_settings);
    }

    let is_source_here = is_playback_source_view(
        props.playing_from_playlist_id,
        props.active_playlist_id,
        props.current_track_id.is_some(),
    );

    let slice = compute_virtual_slice(
        props.filtered_tracks.len(),
        props.scroll_y,
        props.viewport_h,
    );

    let mut rows = column![].spacing(0).width(Length::Fill);
    if slice.top_spacer > 0.0 {
        rows = rows.push(Space::with_height(slice.top_spacer));
    }

    for (offset, track) in props.filtered_tracks[slice.start..slice.end]
        .iter()
        .enumerate()
    {
        let row_idx = slice.start + offset;
        let is_renaming = props.renaming_track_id == Some(track.id.as_str());
        if is_renaming {
            rows = rows.push(renaming_track_row(
                p,
                t,
                props.compact,
                props.renaming_text,
                props.renaming_error,
                cb.on_rename_input,
                cb.on_rename_cancel.clone(),
                cb.on_rename_confirm.clone(),
            ));
            continue;
        }

        let is_current_here = is_source_here && props.current_track_id == Some(track.id.as_str());
        let is_hovered = props.hovered_track_id == Some(track.id.as_str());
        let is_dragging_this = props.dragging_track_id == Some(track.id.as_str());
        let is_drop_target = props.drop_target_id == Some(track.id.as_str())
            && props.dragging_track_id.is_some()
            && !is_dragging_this;
        let is_fav = props.favorite_ids.contains(&track.id);
        let next_anim_progress = if props.next_confirm_track_id == Some(track.id.as_str()) {
            Some(props.next_confirm_progress)
        } else {
            None
        };

        rows = rows.push(song_row(
            &props,
            &cb,
            track,
            row_idx,
            is_current_here,
            is_hovered,
            is_dragging_this,
            is_drop_target,
            is_fav,
            next_anim_progress,
        ));
    }

    if slice.bottom_spacer > 0.0 {
        rows = rows.push(Space::with_height(slice.bottom_spacer));
    }

    let on_scroll_fn = cb.on_scroll;
    let list_pad = if props.compact {
        Padding {
            top: 6.0,
            right: 4.0,
            bottom: 6.0,
            left: 4.0,
        }
    } else {
        Padding {
            top: 6.0,
            right: 8.0,
            bottom: 6.0,
            left: 8.0,
        }
    };

    scrollable(container(rows).width(Length::Fill).padding(list_pad))
        .id(song_list_scroll_id())
        .width(Length::Fill)
        .height(Length::Fill)
        .on_scroll(move |vp| on_scroll_fn(vp.absolute_offset().y, vp.bounds().height))
        .direction(scrollable::Direction::Vertical(
            scrollable::Scrollbar::new().width(8).scroller_width(8),
        ))
        .style(auto_hide_scrollable_style(p, props.scrollbar_visible))
        .into()
}

#[allow(clippy::too_many_arguments)]
fn song_row<'a, 'b, M: Clone + 'a>(
    props: &SongListProps<'a, 'b>,
    cb: &SongListCallbacks<M>,
    track: &'b Track,
    row_idx: usize,
    is_current_here: bool,
    is_hovered: bool,
    is_dragging_this: bool,
    is_drop_target: bool,
    is_fav: bool,
    next_anim_progress: Option<f32>,
) -> Element<'a, M> {
    let p = props.palette;
    let t = props.texts;
    let alpha = if is_dragging_this { 0.45 } else { 1.0 };

    let title_color = with_alpha(
        if is_current_here {
            p.accent
        } else {
            p.text_primary
        },
        alpha,
    );
    let dur_color = with_alpha(p.text_secondary, alpha);

    let mut content_row = row![]
        .spacing(8)
        .align_y(Alignment::Center)
        .height(Length::Fill);

    // 前置图标位：平时完全不渲染（连 8px 间距都不占！）
    if is_hovered || is_dragging_this {
        let handle = mouse_area(
            container(icon_svg(IconKind::DragSixDots, 14.0, p.text_tertiary))
                .width(14.0)
                .height(14.0)
                .align_x(Alignment::Center)
                .align_y(Alignment::Center),
        )
        .interaction(if is_dragging_this {
            mouse::Interaction::Grabbing
        } else {
            mouse::Interaction::Grab
        })
        .on_press((cb.on_start_drag)(track.id.clone()));

        content_row = content_row.push(handle);
    } else if is_current_here {
        content_row = content_row.push(
            container(playing_bars(
                12.0,
                p.accent,
                props.anim_elapsed_secs,
                props.is_playing,
            ))
            .width(14.0)
            .height(14.0)
            .align_x(Alignment::Center)
            .align_y(Alignment::Center),
        );
    }

    // 歌名区（紧凑模式悬停且溢出时启用整数像素跑马灯）
    let title_widget: Element<'a, M> = if props.compact && is_hovered {
        let avail_w = 136.0_f32;
        let est_w = estimate_title_width_px(&track.title);
        if let Some(m) = marquee_metrics(est_w, avail_w) {
            Canvas::new(MarqueeTitleCanvas {
                title: track.title.clone(),
                color: title_color,
                distance: m.distance,
                duration: m.duration,
                elapsed_secs: props.marquee_elapsed_secs,
            })
            .width(Length::Fill)
            .height(20.0)
            .into()
        } else {
            text(track.title.clone())
                .size(12)
                .color(title_color)
                .wrapping(text::Wrapping::None)
                .width(Length::Fill)
                .into()
        }
    } else {
        text(track.title.clone())
            .size(12)
            .color(title_color)
            .wrapping(text::Wrapping::None)
            .width(Length::Fill)
            .into()
    };

    let title_click = mouse_area(
        container(title_widget)
            .width(Length::Fill)
            .height(Length::Fill)
            .align_y(Alignment::Center)
            .clip(true),
    )
    .on_press((cb.on_row_click)(track.id.clone()));

    content_row = content_row.push(title_click);

    // 右侧：普通模式（时长 或 悬停操作条）；紧凑模式（平时隐藏，悬停让位并显示时长）
    let dur_text = if track.duration == 0 {
        "--".to_string()
    } else {
        format_time(track.duration as f64)
    };

    if !props.compact {
        if is_hovered || next_anim_progress.is_some() {
            content_row = content_row.push(normal_row_actions(
                p,
                t,
                track,
                row_idx,
                is_fav,
                props.is_favorites_view,
                props.active_playlist_id.is_some(),
                next_anim_progress,
                cb,
            ));
        } else {
            content_row = content_row.push(
                container(text(dur_text).size(11).color(dur_color))
                    .width(52.0)
                    .align_x(Alignment::End),
            );
        }
    } else if is_hovered {
        content_row = content_row.push(
            container(text(dur_text).size(10).color(dur_color))
                .width(36.0)
                .align_x(Alignment::End),
        );
        content_row = content_row.push(Space::with_width(30.0));
    }

    let row_bg = if is_current_here {
        Some(Background::Color(with_alpha(p.accent_soft, alpha)))
    } else if is_hovered {
        Some(Background::Color(with_alpha(p.hover, alpha)))
    } else {
        None
    };

    let h_pad = if props.compact { 8.0 } else { 16.0 };
    let row_box = container(content_row)
        .width(Length::Fill)
        .height(ROW_HEIGHT)
        .padding([0.0, h_pad])
        .style(move |_theme: &Theme| container::Style {
            background: row_bg,
            border: Border {
                radius: 6.0.into(),
                ..Default::default()
            },
            ..Default::default()
        });

    let wrapped: Element<'a, M> = if is_drop_target {
        let drop_line = container(Space::with_width(Length::Fill))
            .width(Length::Fill)
            .height(2.0)
            .style(move |_theme: &Theme| container::Style {
                background: Some(Background::Color(p.accent)),
                border: Border {
                    radius: 1.0.into(),
                    ..Default::default()
                },
                ..Default::default()
            });
        stack![
            row_box,
            container(drop_line)
                .width(Length::Fill)
                .padding([0, 8])
                .align_y(Alignment::Start)
        ]
        .into()
    } else {
        row_box.into()
    };

    mouse_area(wrapped)
        .on_enter((cb.on_row_hover)(Some((track.id.clone(), row_idx))))
        .on_exit((cb.on_row_hover)(None))
        .into()
}

#[allow(clippy::too_many_arguments)]
fn normal_row_actions<'a, 'b, M: Clone + 'a>(
    p: UiPalette,
    t: &'a Texts,
    track: &'b Track,
    row_idx: usize,
    is_fav: bool,
    is_favorites_view: bool,
    in_playlist_view: bool,
    next_anim_progress: Option<f32>,
    cb: &SongListCallbacks<M>,
) -> Element<'a, M> {
    let mut actions = row![].spacing(2).align_y(Alignment::Center);

    // 1. 添加到下一曲（含 300ms 圆环扩散 + 紫底白勾上浮）
    let play_next_btn = row_action_btn(
        p,
        IconKind::PlayNext,
        if next_anim_progress.is_some() {
            p.accent
        } else {
            p.text_secondary
        },
        p.hover,
        t.play_next,
        (cb.on_play_next)(track.id.clone()),
    );
    let play_next_el: Element<'a, M> = if let Some(prog) = next_anim_progress {
        stack![
            play_next_btn,
            Canvas::new(NextConfirmCanvas {
                accent: p.accent,
                progress: prog,
            })
            .width(24.0)
            .height(24.0)
        ]
        .into()
    } else {
        play_next_btn
    };
    actions = actions.push(play_next_el);

    // 2. 收藏心形
    actions = actions.push(row_action_btn(
        p,
        if is_fav {
            IconKind::HeartFilled
        } else {
            IconKind::HeartOutline
        },
        if is_fav { p.accent } else { p.text_tertiary },
        p.hover,
        if is_fav { t.unfavorite } else { t.favorite },
        (cb.on_toggle_favorite)(track.id.clone()),
    ));

    // 3. 添加到歌单
    actions = actions.push(row_action_btn(
        p,
        IconKind::Bookmark,
        p.text_secondary,
        p.hover,
        t.add_to_playlist,
        (cb.on_open_playlist_menu)(track.id.clone(), row_idx),
    ));

    // 4. 打开所在目录
    actions = actions.push(row_action_btn(
        p,
        IconKind::OpenFolder,
        p.text_secondary,
        p.hover,
        t.open_folder,
        (cb.on_open_folder)(track.path.clone()),
    ));

    // 5. 重命名文件
    actions = actions.push(row_action_btn(
        p,
        IconKind::RenamePencil,
        p.text_secondary,
        p.hover,
        t.rename_file,
        (cb.on_start_rename)(track.id.clone()),
    ));

    // 6. 移除按钮（收藏视图下必须隐藏！）
    if !is_favorites_view {
        let (icon, tip, hover_bg) = if in_playlist_view {
            (IconKind::RemoveMinus, t.remove_from_playlist, p.accent_soft)
        } else {
            (IconKind::Cross, t.remove, with_alpha(p.danger, 0.14))
        };
        actions = actions.push(row_action_btn(
            p,
            icon,
            p.text_secondary,
            hover_bg,
            tip,
            (cb.on_remove_track)(track.id.clone()),
        ));
    }

    container(actions)
        .padding([2, 4])
        .style(move |_theme: &Theme| container::Style {
            background: Some(Background::Color(p.bg_elevated)),
            border: Border {
                color: p.border,
                width: 1.0,
                radius: 6.0.into(),
            },
            shadow: Shadow::default(),
            ..Default::default()
        })
        .into()
}

/// 紧凑模式行外纵向悬浮操作条（在根 stack! 顶层渲染，右边缘严格对齐所悬停行右缘）
#[allow(clippy::too_many_arguments)]
pub fn view_compact_float_actions<'a, M: Clone + 'a>(
    p: UiPalette,
    t: &'a Texts,
    track: &'a Track,
    row_idx: usize,
    is_fav: bool,
    is_favorites_view: bool,
    in_playlist_view: bool,
    x: f32,
    y: f32,
    on_hover_bar: fn(bool) -> M,
    cb: &SongListCallbacks<M>,
) -> Element<'a, M> {
    let mut col = column![].spacing(2).align_x(Alignment::Center);

    col = col.push(row_action_btn(
        p,
        IconKind::PlayNext,
        p.text_secondary,
        p.hover,
        t.play_next,
        (cb.on_play_next)(track.id.clone()),
    ));
    col = col.push(row_action_btn(
        p,
        if is_fav {
            IconKind::HeartFilled
        } else {
            IconKind::HeartOutline
        },
        if is_fav { p.accent } else { p.text_tertiary },
        p.hover,
        if is_fav { t.unfavorite } else { t.favorite },
        (cb.on_toggle_favorite)(track.id.clone()),
    ));
    col = col.push(row_action_btn(
        p,
        IconKind::Bookmark,
        p.text_secondary,
        p.hover,
        t.add_to_playlist,
        (cb.on_open_playlist_menu)(track.id.clone(), row_idx),
    ));
    col = col.push(row_action_btn(
        p,
        IconKind::OpenFolder,
        p.text_secondary,
        p.hover,
        t.open_folder,
        (cb.on_open_folder)(track.path.clone()),
    ));
    col = col.push(row_action_btn(
        p,
        IconKind::RenamePencil,
        p.text_secondary,
        p.hover,
        t.rename_file,
        (cb.on_start_rename)(track.id.clone()),
    ));
    if !is_favorites_view {
        let (icon, tip, hover_bg) = if in_playlist_view {
            (IconKind::RemoveMinus, t.remove_from_playlist, p.accent_soft)
        } else {
            (IconKind::Cross, t.remove, with_alpha(p.danger, 0.14))
        };
        col = col.push(row_action_btn(
            p,
            icon,
            p.text_secondary,
            hover_bg,
            tip,
            (cb.on_remove_track)(track.id.clone()),
        ));
    }

    let card =
        mouse_area(
            container(col)
                .padding(3)
                .style(move |_theme: &Theme| container::Style {
                    background: Some(Background::Color(p.bg_elevated)),
                    border: Border {
                        color: p.border,
                        width: 1.0,
                        radius: 8.0.into(),
                    },
                    shadow: Shadow {
                        color: Color::from_rgba(0.0, 0.0, 0.0, 0.30),
                        offset: iced::Vector::new(0.0, 4.0),
                        blur_radius: 12.0,
                    },
                    ..Default::default()
                }),
        )
        .on_enter((on_hover_bar)(true))
        .on_exit((on_hover_bar)(false));

    container(card)
        .width(Length::Fill)
        .height(Length::Fill)
        .padding(Padding {
            top: y.max(8.0),
            right: 0.0,
            bottom: 0.0,
            left: x.max(8.0),
        })
        .into()
}

/// 168px 歌单归属 Toggle 弹出菜单（在根 stack! 顶层渲染）
#[allow(clippy::too_many_arguments)]
pub fn view_playlist_menu<'a, M: Clone + 'a>(
    p: UiPalette,
    t: &'a Texts,
    track_id: &'a str,
    playlists: &'a [Playlist],
    x: f32,
    y: f32,
    creating: bool,
    create_name: &'a str,
    create_error: Option<&'a str>,
    on_close: M,
    on_toggle: fn(String, String) -> M,
    on_start_create: M,
    on_create_input: fn(String) -> M,
    on_create_confirm: M,
    on_create_cancel: M,
) -> Element<'a, M> {
    let mut list_col = column![].spacing(1).width(Length::Fill);

    if playlists.is_empty() {
        list_col = list_col
            .push(container(text(t.no_playlists).size(11).color(p.text_tertiary)).padding([6, 6]));
    } else {
        for pl in playlists {
            let contains = pl.track_ids.iter().any(|id| id == track_id);
            let mut item_row = row![text(pl.name.as_str())
                .size(12)
                .color(if contains { p.accent } else { p.text_primary })
                .wrapping(text::Wrapping::None)
                .width(Length::Fill),]
            .spacing(6)
            .align_y(Alignment::Center);

            if contains {
                item_row = item_row.push(icon_svg(IconKind::Check, 13.0, p.accent));
            }

            let btn = button(item_row)
                .width(Length::Fill)
                .height(26.0)
                .padding([0, 6])
                .style(move |_theme: &Theme, status: button::Status| {
                    let h = matches!(status, button::Status::Hovered | button::Status::Pressed);
                    button::Style {
                        background: if h {
                            Some(Background::Color(p.hover))
                        } else {
                            None
                        },
                        text_color: if contains { p.accent } else { p.text_primary },
                        border: Border {
                            radius: 5.0.into(),
                            ..Default::default()
                        },
                        shadow: Shadow::default(),
                    }
                })
                .on_press((on_toggle)(pl.id.clone(), track_id.to_string()));

            let tip = if contains {
                t.remove_from_playlist
            } else {
                t.add_to_playlist
            };
            list_col = list_col.push(
                tooltip(
                    btn,
                    container(text(tip).size(11)).padding([3, 6]),
                    tooltip::Position::Right,
                )
                .style(tooltip_container_style(p)),
            );
        }
    }

    let scroll_list = scrollable(list_col)
        .width(Length::Fill)
        .height(Length::Shrink)
        .direction(scrollable::Direction::Vertical(
            scrollable::Scrollbar::new().width(6).scroller_width(6),
        ))
        .style(auto_hide_scrollable_style(p, true));

    let footer: Element<'a, M> = if creating {
        let input = text_input(t.playlist_name, create_name)
            .id(menu_create_playlist_input_id())
            .on_input(on_create_input)
            .on_submit(on_create_confirm.clone())
            .size(11)
            .padding([3, 5])
            .width(Length::Fill)
            .style(
                move |_theme: &Theme, _status: text_input::Status| text_input::Style {
                    background: Background::Color(p.bg_input),
                    border: Border {
                        color: p.accent,
                        width: 1.0,
                        radius: 4.0.into(),
                    },
                    icon: p.text_tertiary,
                    placeholder: p.text_tertiary,
                    value: p.text_primary,
                    selection: p.accent_soft_hover,
                },
            );
        let mut c = column![row![
            input,
            inline_confirm(p, t.cancel, t.save, on_create_cancel, on_create_confirm),
        ]
        .spacing(3)
        .align_y(Alignment::Center)]
        .spacing(2);
        if let Some(err) = create_error {
            c = c.push(text(err).size(10).color(p.danger));
        }
        c.into()
    } else {
        button(
            row![
                icon_svg(IconKind::Plus, 12.0, p.text_tertiary),
                text(t.new_playlist).size(11),
            ]
            .spacing(5)
            .align_y(Alignment::Center),
        )
        .width(Length::Fill)
        .height(26.0)
        .padding([0, 6])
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
        .on_press(on_start_create)
        .into()
    };

    let menu_card = container(
        column![
            container(text(t.add_to_playlist).size(10).color(p.text_tertiary)).padding([2, 6]),
            container(scroll_list).max_height(168.0),
            container(Space::with_height(1.0))
                .width(Length::Fill)
                .height(1.0)
                .style(move |_theme: &Theme| container::Style {
                    background: Some(Background::Color(p.border)),
                    ..Default::default()
                }),
            footer,
        ]
        .spacing(4),
    )
    .width(168.0)
    .padding(6)
    .style(move |_theme: &Theme| container::Style {
        background: Some(Background::Color(p.bg_elevated)),
        border: Border {
            color: p.border,
            width: 1.0,
            radius: 8.0.into(),
        },
        shadow: Shadow {
            color: Color::from_rgba(0.0, 0.0, 0.0, 0.35),
            offset: iced::Vector::new(0.0, 6.0),
            blur_radius: 16.0,
        },
        ..Default::default()
    });

    // 透明背景遮罩用于点击菜单外部自动关闭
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

fn row_action_btn<'a, M: Clone + 'a>(
    p: UiPalette,
    icon: IconKind,
    icon_color: Color,
    hover_bg: Color,
    tip: &'a str,
    on_press: M,
) -> Element<'a, M> {
    let btn = button(
        container(icon_svg(icon, 16.0, icon_color))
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
                Some(Background::Color(hover_bg))
            } else {
                None
            },
            text_color: icon_color,
            border: Border {
                radius: 4.0.into(),
                ..Default::default()
            },
            shadow: Shadow::default(),
        }
    })
    .on_press(on_press);

    tooltip(
        btn,
        container(text(tip).size(11)).padding([3, 6]),
        tooltip::Position::Top,
    )
    .style(tooltip_container_style(p))
    .into()
}

#[allow(clippy::too_many_arguments)]
fn renaming_track_row<'a, M: Clone + 'a>(
    p: UiPalette,
    t: &'a Texts,
    compact: bool,
    value: &'a str,
    error: Option<&'a str>,
    on_input: fn(String) -> M,
    on_cancel: M,
    on_confirm: M,
) -> Element<'a, M> {
    let input = text_input(t.rename_file_placeholder, value)
        .id(rename_track_input_id())
        .on_input(on_input)
        .on_submit(on_confirm.clone())
        .size(12)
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
    let height = if let Some(err) = error {
        col = col.push(text(err).size(10).color(p.danger));
        52.0
    } else {
        ROW_HEIGHT
    };

    let h_pad = if compact { 8.0 } else { 16.0 };
    container(col)
        .width(Length::Fill)
        .height(height)
        .padding([4.0, h_pad])
        .align_y(Alignment::Center)
        .into()
}

fn empty_state_view<'a, 'b, M: Clone + 'a>(
    props: &SongListProps<'a, 'b>,
    on_add_songs: M,
) -> Element<'a, M> {
    let p = props.palette;
    let t = props.texts;
    let has_search = !props.search_query.trim().is_empty();

    let (title, hint) = if has_search {
        (t.no_results, None)
    } else if props.is_favorites_view {
        (t.empty_favorites, Some(t.empty_favorites_hint))
    } else if props.active_playlist_id.is_some() {
        (t.empty_playlist, Some(t.empty_playlist_hint))
    } else {
        (t.no_songs, Some(t.no_songs_hint))
    };

    let mut col = column![
        icon_svg(
            IconKind::EmptyMusic,
            64.0,
            with_alpha(p.text_tertiary, 0.50)
        ),
        text(title).size(14).color(p.text_secondary),
    ]
    .spacing(10)
    .align_x(Alignment::Center);

    if let Some(h) = hint {
        col = col.push(text(h).size(12).color(p.text_tertiary));
    }

    // 仅当曲库完全为空且无搜索词时显示「＋ 添加歌曲」实心主题色按钮
    if props.total_library_tracks == 0 && !has_search {
        let add_btn = button(
            row![
                icon_svg(IconKind::Plus, 14.0, Color::WHITE),
                text(t.add_songs).size(12).color(Color::WHITE),
            ]
            .spacing(6)
            .align_y(Alignment::Center),
        )
        .padding([7, 16])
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
        .on_press(on_add_songs);

        col = col.push(Space::with_height(4.0));
        col = col.push(add_btn);
    }

    container(col)
        .width(Length::Fill)
        .height(Length::Fill)
        .align_x(Alignment::Center)
        .align_y(Alignment::Center)
        .into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn virtual_slice_handles_ten_thousand_tracks_with_bounded_window() {
        let slice = compute_virtual_slice(10_000, 3400.0, 600.0);
        assert_eq!(slice.start, 94);
        assert!(slice.end - slice.start <= 36);
        assert!((slice.top_spacer - 94.0 * ROW_HEIGHT).abs() < 0.01);
        assert!((slice.bottom_spacer - (10_000 - slice.end) as f32 * ROW_HEIGHT).abs() < 0.01);
    }
}
