//! 虚拟滚动歌曲列表、紧凑模式悬浮条、整数像素跑马灯、拖拽排序、下一曲动效与 168px 歌单菜单

use std::collections::HashSet;

use iced::mouse;
use iced::widget::canvas::{self, Canvas, Frame, Geometry, Path, Stroke};
use iced::widget::{
    button, column, container, mouse_area, row, scrollable, stack, text, text_input, tooltip, Space,
};
use iced::{
    Alignment, Background, Border, Color, Element, Length, Padding, Point, Rectangle, Renderer,
    Shadow, Theme,
};

use crate::i18n::Texts;
use crate::models::{Playlist, Track};
use crate::services::plugins::ListItemSchema;
use crate::ui::icons::{icon_svg, IconKind};
use crate::ui::plugin_runtime::{OnlineSearchPhase, OnlineSearchRuntime};
use crate::ui::theme::{hex_to_color, scale_alpha, with_alpha, SongActiveStyle, UiPalette};
use crate::ui::widgets::{
    app_tooltip, auto_hide_scroll, inline_confirm, marquee_text, marquee_text_styled,
    nav_item_button, playing_bars, touch_scroll,
};
use crate::utils::playback::{format_time, is_playback_source_view};

/// 歌曲列表标准行高（像素，原生基线默认值；实际行高由 `UiPalette.tokens.song_row_height` 动态提供）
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

/// 计算视口可见区间（上下各留 6 行缓冲，且自动按列表总高夹紧 scroll_y 防止切换短歌单时出现空白）
pub fn compute_virtual_slice(
    total: usize,
    scroll_y: f32,
    viewport_h: f32,
    row_height: f32,
) -> VirtualSlice {
    let vp_h = viewport_h.max(200.0);
    let rh = if row_height.is_finite() {
        row_height.max(20.0)
    } else {
        ROW_HEIGHT
    };
    let max_scroll = (total as f32 * rh - vp_h).max(0.0);
    let clamped_y = scroll_y.clamp(0.0, max_scroll);
    let first = (clamped_y / rh).floor() as usize;
    let start = first.saturating_sub(6).min(total);
    let count = (vp_h / rh).ceil() as usize + 12;
    let end = (start + count).min(total);
    VirtualSlice {
        start,
        end,
        top_spacer: start as f32 * rh,
        bottom_spacer: (total.saturating_sub(end)) as f32 * rh,
    }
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
    pub panel_width: f32,
    pub scroll_y: f32,
    pub viewport_h: f32,
    pub scrollbar_visible: bool,
    pub favorite_ids: &'b HashSet<String>,
    pub hovered_track_id: Option<&'a str>,
    pub dragging_track_id: Option<&'a str>,
    pub drop_target_slot: Option<usize>,
    pub renaming_track_id: Option<&'a str>,
    pub renaming_text: &'a str,
    pub renaming_error: Option<&'a str>,
    pub next_confirm_track_id: Option<&'a str>,
    pub next_confirm_progress: f32,
    pub anim_elapsed_secs: f32,
    pub marquee_elapsed_secs: f32,
    pub has_track_plugin_slots: bool,
    /// 是否存在已启用的在线搜索提供者（本地空结果时显示在线搜索入口）
    pub has_online_search: bool,
    /// 当前在线搜索结果运行时状态（结果为临时的联网行，追加渲染在本地结果之后）
    pub online_runtime: Option<&'a OnlineSearchRuntime>,
    /// 当前悬停的联网结果条目 ID
    pub hovered_online_item: Option<&'a str>,
    /// 可发起正式下载的 pending 缓存曲目 ID 集合
    pub pending_download_ids: &'b HashSet<String>,
    /// 正在正式下载中的 pending 曲目 ID
    pub pending_download_busy: Option<&'a str>,
}

/// 歌曲列表消息回调
pub struct SongListCallbacks<M> {
    pub on_scroll: fn(f32, f32) -> M,
    pub on_row_click: fn(String) -> M,
    pub on_row_enter: fn(String, usize) -> M,
    pub on_row_exit: fn(String) -> M,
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
    pub on_open_track_plugins: fn(String, usize) -> M,
    pub on_open_library_settings: M,
    pub on_add_files_to_playlist: fn(String) -> M,
    /// 本地无结果时点击「在线搜索」按钮（或按回车）触发在线搜索
    pub on_online_search: M,
    /// 点击/双击联网结果行（双击由 App 判定为缓存入库）
    pub on_online_row_click: fn(String) -> M,
    /// 点击联网结果行右侧下载图标（直接正式下载）
    pub on_online_row_icon_click: fn(String) -> M,
    /// 联网结果行悬停进入
    pub on_online_row_enter: fn(String) -> M,
    /// 联网结果行悬停离开
    pub on_online_row_exit: fn(String) -> M,
    /// 点击 pending 缓存曲目行上的下载按钮（正式下载）
    pub on_pending_download_click: fn(String) -> M,
}

/// 联网结果行右侧图标：常态为网络图标，鼠标悬停该行时变为下载图标
pub fn online_row_icon(hovered: bool) -> IconKind {
    if hovered {
        IconKind::Download
    } else {
        IconKind::Globe
    }
}

/// 渲染虚拟滚动歌曲列表主体
pub fn view<'a, 'b, M: Clone + 'a>(
    props: SongListProps<'a, 'b>,
    cb: SongListCallbacks<M>,
) -> Element<'a, M> {
    let p = props.palette;
    let t = props.texts;

    // 空状态判断（有联网结果/搜索状态时列表仍渲染在线结果区，不显示本地空状态）
    if props.filtered_tracks.is_empty() && props.online_runtime.is_none() {
        return empty_state_view(
            &props,
            cb.on_open_library_settings,
            cb.on_online_search,
            cb.on_add_files_to_playlist,
        );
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
        props.palette.tokens.song_row_height,
    );

    let mut rows = column![].spacing(0).width(Length::Fill);
    if slice.top_spacer > 0.0 {
        rows = rows.push(Space::with_height(slice.top_spacer));
    }

    let total_rows = props.filtered_tracks.len();
    let dragging_from_idx = props
        .dragging_track_id
        .and_then(|did| props.filtered_tracks.iter().position(|t| t.id == did));
    let effective_drop_slot = props.drop_target_slot.filter(|&slot| {
        props.dragging_track_id.is_some()
            && dragging_from_idx
                .map(|from| slot != from && slot != from + 1)
                .unwrap_or(true)
    });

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
        let is_dragging_this = props.dragging_track_id == Some(track.id.as_str());
        // 拖拽排序期间，仅被拖拽行保持悬浮样式，其他行不显示任何悬浮高亮与操作条
        let is_hovered = if props.dragging_track_id.is_some() {
            is_dragging_this
        } else {
            props.hovered_track_id == Some(track.id.as_str())
        };
        let drop_edge = effective_drop_slot.and_then(|slot| {
            if slot == row_idx {
                Some(DropEdge::Top)
            } else if slot == total_rows && row_idx + 1 == total_rows {
                Some(DropEdge::Bottom)
            } else {
                None
            }
        });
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
            drop_edge,
            is_fav,
            next_anim_progress,
        ));
    }

    if slice.bottom_spacer > 0.0 {
        rows = rows.push(Space::with_height(slice.bottom_spacer));
    }

    // 联网结果行（本地结果之后，临时行不进入本地播放队列）
    if let Some(online) = online_section(&props, &cb) {
        rows = rows.push(online);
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

    touch_scroll(
        auto_hide_scroll(
            p,
            container(rows).width(Length::Fill).padding(list_pad),
            props.scrollbar_visible,
            8.0,
        )
        .id(song_list_scroll_id())
        .on_scroll(move |vp| on_scroll_fn(vp.absolute_offset().y, vp.bounds().height)),
        props.dragging_track_id.is_none(),
    )
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum DropEdge {
    Top,
    Bottom,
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
    drop_edge: Option<DropEdge>,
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
    let is_pending = props.pending_download_ids.contains(&track.id);
    let pending_extra = if is_pending { 26.0 } else { 0.0 };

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

    // 歌名区：未悬停用轻量单行截断文本（零 Canvas 开销），悬停且超长时启用跑马灯滚动
    let title_budget = if props.compact {
        let lead_w = if is_hovered || is_dragging_this || is_current_here {
            22.0
        } else {
            0.0
        };
        let right_w = if is_hovered {
            74.0 + pending_extra
        } else {
            pending_extra
        };
        (props.panel_width - 32.0 - 24.0 - lead_w - right_w).max(60.0)
    } else {
        let lead_w = if is_hovered || is_dragging_this || is_current_here {
            22.0
        } else {
            0.0
        };
        let right_w = if is_hovered || next_anim_progress.is_some() {
            168.0 + pending_extra
        } else {
            60.0 + pending_extra
        };
        (props.panel_width - 32.0 - 48.0 - lead_w - right_w).max(80.0)
    };
    let title_gradient = if is_current_here {
        Some((
            scale_alpha(p.brand_from, alpha),
            scale_alpha(p.brand_to, alpha),
        ))
    } else {
        None
    };
    let title_widget: Element<'a, M> = marquee_text_styled(
        &track.title,
        12.0,
        title_color,
        title_gradient,
        is_hovered && props.dragging_track_id.is_none(),
        props.marquee_elapsed_secs,
        title_budget,
    );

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
                is_pending,
                props.pending_download_busy == Some(track.id.as_str()),
                props.is_favorites_view,
                props.active_playlist_id.is_some(),
                next_anim_progress,
                props.has_track_plugin_slots,
                cb,
            ));
        } else {
            if is_pending {
                content_row = content_row.push(pending_download_button(
                    p,
                    t,
                    props.pending_download_busy == Some(track.id.as_str()),
                    (cb.on_pending_download_click)(track.id.clone()),
                ));
            }
            content_row = content_row.push(
                container(
                    text(dur_text)
                        .size(crate::ui::theme::fs(11.0))
                        .color(dur_color),
                )
                .width(52.0)
                .align_x(Alignment::End),
            );
        }
    } else {
        if is_pending {
            content_row = content_row.push(pending_download_button(
                p,
                t,
                props.pending_download_busy == Some(track.id.as_str()),
                (cb.on_pending_download_click)(track.id.clone()),
            ));
        }
        if is_hovered {
            content_row = content_row.push(
                container(
                    text(dur_text)
                        .size(crate::ui::theme::fs(10.0))
                        .color(dur_color),
                )
                .width(36.0)
                .align_x(Alignment::End),
            );
            content_row = content_row.push(Space::with_width(30.0));
        }
    }

    let active_style = p.tokens.song_active_style;
    let row_bg = if is_current_here {
        let bg = match active_style {
            SongActiveStyle::Tint | SongActiveStyle::LeftBar => p.active_row_bg,
            SongActiveStyle::Pill | SongActiveStyle::Border => p.active_row_bg,
        };
        Some(Background::Color(scale_alpha(bg, alpha)))
    } else if is_hovered {
        Some(Background::Color(scale_alpha(p.hover, alpha)))
    } else if let Some(zebra) = p.tokens.zebra_stripe {
        if row_idx % 2 == 1 {
            Some(Background::Color(zebra))
        } else {
            None
        }
    } else {
        None
    };
    let row_radius = match active_style {
        SongActiveStyle::Pill if is_current_here => 999.0,
        _ => p.tokens.radius_md,
    };
    let row_border = if is_current_here && active_style == SongActiveStyle::Border {
        Border {
            radius: row_radius.into(),
            width: p.tokens.border_width,
            color: p.accent,
        }
    } else {
        Border {
            radius: row_radius.into(),
            ..Default::default()
        }
    };

    let h_pad = if props.compact { 8.0 } else { 16.0 };
    let row_box = container(content_row)
        .width(Length::Fill)
        .height(p.tokens.song_row_height)
        .padding([0.0, h_pad])
        .style(move |_theme: &Theme| container::Style {
            background: row_bg,
            border: row_border,
            ..Default::default()
        });

    let wrapped: Element<'a, M> = if let Some(edge) = drop_edge {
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
                .height(Length::Fill)
                .padding([0, 8])
                .align_y(match edge {
                    DropEdge::Top => Alignment::Start,
                    DropEdge::Bottom => Alignment::End,
                })
        ]
        .into()
    } else {
        row_box.into()
    };
    let el: Element<'a, M> = mouse_area(wrapped)
        .on_enter((cb.on_row_enter)(track.id.clone(), row_idx))
        .on_exit((cb.on_row_exit)(track.id.clone()))
        .into();
    if is_current_here && active_style == SongActiveStyle::LeftBar {
        let bar = container(Space::new(3.0, p.tokens.song_row_height))
            .width(3.0)
            .height(p.tokens.song_row_height)
            .style(move |_theme: &Theme| container::Style {
                background: Some(Background::Color(p.active_row_text)),
                border: Border {
                    radius: 1.5.into(),
                    ..Default::default()
                },
                ..Default::default()
            });
        return stack![
            el,
            container(bar)
                .width(Length::Fill)
                .height(Length::Fill)
                .align_x(Alignment::Start)
        ]
        .into();
    }
    el
}

#[allow(clippy::too_many_arguments)]
fn normal_row_actions<'a, 'b, M: Clone + 'a>(
    p: UiPalette,
    t: &'a Texts,
    track: &'b Track,
    row_idx: usize,
    is_fav: bool,
    is_pending: bool,
    pending_busy: bool,
    is_favorites_view: bool,
    in_playlist_view: bool,
    next_anim_progress: Option<f32>,
    has_track_plugin_slots: bool,
    cb: &SongListCallbacks<M>,
) -> Element<'a, M> {
    let mut actions = row![].spacing(2).align_y(Alignment::Center);

    // 0. 已缓存未正式下载曲目：常显正式下载按钮（缓存文件转入正式保存目录）
    if is_pending {
        actions = actions.push(pending_download_button(
            p,
            t,
            pending_busy,
            (cb.on_pending_download_click)(track.id.clone()),
        ));
    }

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

    // 5.5 匿名插件挂载点：track.action（仅当至少 1 个插件注册时显示唯一扩展图标）
    if has_track_plugin_slots {
        actions = actions.push(row_action_btn(
            p,
            IconKind::Plug,
            p.text_secondary,
            p.accent_soft,
            t.plugins,
            (cb.on_open_track_plugins)(track.id.clone(), row_idx),
        ));
    }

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
    has_track_plugin_slots: bool,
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
    if has_track_plugin_slots {
        col = col.push(row_action_btn(
            p,
            IconKind::Plug,
            p.text_secondary,
            p.accent_soft,
            t.plugins,
            (cb.on_open_track_plugins)(track.id.clone(), row_idx),
        ));
    }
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
                        color: p.border_strong,
                        width: 1.0,
                        radius: 8.0.into(),
                    },
                    shadow: Shadow::default(),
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
        list_col = list_col.push(
            container(
                text(t.no_playlists)
                    .size(crate::ui::theme::fs(11.0))
                    .color(p.text_tertiary),
            )
            .padding([6, 6]),
        );
    } else {
        for pl in playlists {
            let contains = pl.track_ids.iter().any(|id| id == track_id);
            let mut item_row = row![marquee_text(
                &pl.name,
                12.0,
                if contains { p.accent } else { p.text_primary },
                false,
                0.0,
                124.0,
            )]
            .spacing(6)
            .align_y(Alignment::Center)
            .height(Length::Fill);

            if contains {
                item_row = item_row.push(icon_svg(IconKind::Check, 13.0, p.accent));
            }

            let btn = nav_item_button(
                p,
                item_row,
                26.0,
                6.0,
                5.0,
                false,
                (on_toggle)(pl.id.clone(), track_id.to_string()),
            );

            let tip = if contains {
                t.remove_from_playlist
            } else {
                t.add_to_playlist
            };
            list_col = list_col.push(app_tooltip(p, btn, tip, tooltip::Position::Right));
        }
    }

    let scroll_list = touch_scroll(
        auto_hide_scroll(p, list_col, true, 6.0).height(Length::Shrink),
        true,
    );

    let footer: Element<'a, M> = if creating {
        let input = text_input(t.playlist_name, create_name)
            .id(menu_create_playlist_input_id())
            .on_input(on_create_input)
            .on_submit(on_create_confirm.clone())
            .font(crate::ui::theme::font_regular())
            .size(crate::ui::theme::fs(11.0))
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
            c = c.push(text(err).size(crate::ui::theme::fs(10.0)).color(p.danger));
        }
        c.into()
    } else {
        button(
            row![
                icon_svg(IconKind::Plus, 12.0, p.text_tertiary),
                text(t.new_playlist).size(crate::ui::theme::fs(11.0)),
            ]
            .spacing(5)
            .align_y(Alignment::Center)
            .height(Length::Fill),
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
            container(
                text(t.add_to_playlist)
                    .size(crate::ui::theme::fs(10.0))
                    .color(p.text_tertiary)
            )
            .padding([2, 6]),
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
            color: p.border_strong,
            width: 1.0,
            radius: 8.0.into(),
        },
        shadow: Shadow::default(),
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

    app_tooltip(p, btn, tip, tooltip::Position::Top)
}

/// 已缓存曲目行上的正式下载按钮（插件不可用/请求进行中时禁用并保持图标可见）
fn pending_download_button<'a, M: Clone + 'a>(
    p: UiPalette,
    t: &'a Texts,
    busy: bool,
    on_press: M,
) -> Element<'a, M> {
    if busy {
        let btn = button(
            container(text("…").size(crate::ui::theme::fs(12.0)).color(p.accent))
                .width(24.0)
                .height(24.0)
                .align_x(Alignment::Center)
                .align_y(Alignment::Center),
        )
        .padding(0)
        .style(
            move |_theme: &Theme, _status: button::Status| button::Style {
                background: None,
                text_color: p.accent,
                border: Border {
                    radius: 4.0.into(),
                    ..Default::default()
                },
                shadow: Shadow::default(),
            },
        );
        app_tooltip(p, btn, t.online_search_busy, tooltip::Position::Top)
    } else {
        row_action_btn(
            p,
            IconKind::Download,
            p.accent,
            p.accent_soft,
            t.pending_download_tip,
            on_press,
        )
    }
}

fn online_status_color(p: UiPalette, level: Option<&str>) -> Color {
    match level {
        Some("error") => p.danger,
        Some("success") => hex_to_color("#10b981"),
        _ => p.text_tertiary,
    }
}

/// 联网结果区的不可交互状态行（加载中 / 失败重试 / 空结果 / 状态提示）
fn online_status_row<'a, M: Clone + 'a>(
    p: UiPalette,
    t: &'a Texts,
    message: &str,
    color: Color,
    retry: Option<M>,
) -> Element<'a, M> {
    let mut content = row![text(message.to_string())
        .size(crate::ui::theme::fs(11.0))
        .color(color)
        .width(Length::Fill)]
    .spacing(8)
    .align_y(Alignment::Center);
    if let Some(retry_msg) = retry {
        let btn = button(
            text(t.online_search_retry)
                .size(crate::ui::theme::fs(11.0))
                .color(p.accent),
        )
        .padding([3, 10])
        .style(move |_theme: &Theme, status: button::Status| {
            let h = matches!(status, button::Status::Hovered | button::Status::Pressed);
            button::Style {
                background: if h {
                    Some(Background::Color(p.accent_soft))
                } else {
                    None
                },
                text_color: p.accent,
                border: Border {
                    radius: 5.0.into(),
                    ..Default::default()
                },
                shadow: Shadow::default(),
            }
        })
        .on_press(retry_msg);
        content = content.push(btn);
    }
    container(content)
        .width(Length::Fill)
        .height(p.tokens.song_row_height)
        .padding([0.0, 16.0])
        .align_y(Alignment::Center)
        .into()
}

/// 联网歌曲行：与本地歌曲行同为 34px 单行，只显示标题与右侧图标（常态网络图标 / 悬停下载图标）
fn online_row<'a, 'b, M: Clone + 'a>(
    props: &SongListProps<'a, 'b>,
    cb: &SongListCallbacks<M>,
    item: &'b ListItemSchema,
    is_hovered: bool,
    can_act: bool,
) -> Element<'a, M> {
    let p = props.palette;
    let compact = props.compact;
    let title_budget = if compact {
        (props.panel_width - 32.0 - 24.0 - 28.0).max(60.0)
    } else {
        (props.panel_width - 32.0 - 48.0 - 28.0).max(80.0)
    };
    let title = marquee_text_styled(
        &item.title,
        12.0,
        p.text_primary,
        None,
        is_hovered,
        props.marquee_elapsed_secs,
        title_budget,
    );
    let title_click = mouse_area(
        container(title)
            .width(Length::Fill)
            .height(Length::Fill)
            .align_y(Alignment::Center)
            .clip(true),
    )
    .on_press((cb.on_online_row_click)(item.id.clone()));

    let icon_el: Element<'a, M> = if is_hovered {
        let mut icon_btn = button(
            container(icon_svg(
                online_row_icon(true),
                16.0,
                if can_act {
                    p.accent
                } else {
                    with_alpha(p.text_tertiary, 0.45)
                },
            ))
            .width(24.0)
            .height(24.0)
            .align_x(Alignment::Center)
            .align_y(Alignment::Center),
        )
        .padding(0)
        .style(move |_theme: &Theme, status: button::Status| {
            let h = can_act && matches!(status, button::Status::Hovered | button::Status::Pressed);
            button::Style {
                background: if h {
                    Some(Background::Color(p.accent_soft))
                } else {
                    None
                },
                text_color: p.accent,
                border: Border {
                    radius: 4.0.into(),
                    ..Default::default()
                },
                shadow: Shadow::default(),
            }
        });
        if can_act {
            icon_btn = icon_btn.on_press((cb.on_online_row_icon_click)(item.id.clone()));
        }
        app_tooltip(
            p,
            icon_btn,
            props.texts.online_download_tip,
            tooltip::Position::Top,
        )
    } else {
        container(icon_svg(
            online_row_icon(false),
            16.0,
            with_alpha(p.text_secondary, if can_act { 1.0 } else { 0.45 }),
        ))
        .width(24.0)
        .height(24.0)
        .align_x(Alignment::Center)
        .align_y(Alignment::Center)
        .into()
    };

    let content = row![title_click, icon_el]
        .spacing(8)
        .align_y(Alignment::Center)
        .height(Length::Fill);
    let h_pad = if compact { 8.0 } else { 16.0 };
    let row_box = container(content)
        .width(Length::Fill)
        .height(p.tokens.song_row_height)
        .padding([0.0, h_pad])
        .style(move |_theme: &Theme| container::Style {
            background: if is_hovered {
                Some(Background::Color(p.hover))
            } else {
                None
            },
            border: Border {
                radius: 6.0.into(),
                ..Default::default()
            },
            ..Default::default()
        });
    mouse_area(row_box)
        .on_enter((cb.on_online_row_enter)(item.id.clone()))
        .on_exit((cb.on_online_row_exit)(item.id.clone()))
        .into()
}

/// 渲染追加在本地结果之后的联网结果区（结果行 + 状态行）
fn online_section<'a, 'b, M: Clone + 'a>(
    props: &SongListProps<'a, 'b>,
    cb: &SongListCallbacks<M>,
) -> Option<Element<'a, M>> {
    let runtime = props.online_runtime?;
    let p = props.palette;
    let t = props.texts;
    let busy = runtime.is_busy();
    let mut col = column![].spacing(0).width(Length::Fill);
    for item in &runtime.items {
        let is_hovered = props.hovered_online_item == Some(item.id.as_str());
        col = col.push(online_row(props, cb, item, is_hovered, !busy));
    }
    match &runtime.phase {
        OnlineSearchPhase::Loading => {
            col = col.push(online_status_row(
                p,
                t,
                t.online_search_loading,
                p.text_secondary,
                None,
            ));
        }
        OnlineSearchPhase::Error(err) => {
            let msg = t.online_search_failed(err);
            col = col.push(online_status_row(
                p,
                t,
                &msg,
                p.danger,
                Some(cb.on_online_search.clone()),
            ));
        }
        OnlineSearchPhase::Ready | OnlineSearchPhase::ActionBusy => {
            if runtime.items.is_empty() {
                let empty_text = runtime
                    .empty_text
                    .as_deref()
                    .filter(|s| !s.trim().is_empty())
                    .unwrap_or(t.online_search_no_results);
                col = col.push(online_status_row(p, t, empty_text, p.text_tertiary, None));
            }
            let status_line: Option<(String, Color)> = match &runtime.phase {
                OnlineSearchPhase::ActionBusy => {
                    Some((t.online_search_busy.to_string(), p.text_secondary))
                }
                _ => runtime
                    .status
                    .clone()
                    .filter(|s| !s.trim().is_empty())
                    .map(|s| (s, online_status_color(p, runtime.status_level.as_deref()))),
            };
            if let Some((msg, color)) = status_line {
                col = col.push(online_status_row(p, t, &msg, color, None));
            }
        }
    }
    Some(col.into())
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
    let height = if let Some(err) = error {
        col = col.push(text(err).size(crate::ui::theme::fs(10.0)).color(p.danger));
        52.0
    } else {
        p.tokens.song_row_height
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
    on_online_search: M,
    on_add_files_to_playlist: fn(String) -> M,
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
        text(title)
            .size(crate::ui::theme::fs(14.0))
            .color(p.text_secondary),
    ]
    .spacing(10)
    .align_x(Alignment::Center);

    if let Some(h) = hint {
        col = col.push(
            text(h)
                .size(crate::ui::theme::fs(12.0))
                .color(p.text_tertiary),
        );
    }

    // 本地搜索无结果且存在在线搜索提供者：提示并给出可点击的在线搜索按钮
    if has_search && props.has_online_search {
        col = col.push(
            text(t.online_search_empty_hint(props.search_query.trim()))
                .size(crate::ui::theme::fs(12.0))
                .color(p.text_tertiary),
        );
        let online_btn = button(
            row![
                icon_svg(IconKind::Globe, 14.0, Color::WHITE),
                text(t.online_search)
                    .size(crate::ui::theme::fs(12.0))
                    .color(Color::WHITE),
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
        .on_press(on_online_search);
        col = col.push(Space::with_height(4.0));
        col = col.push(online_btn);
    }

    // 空歌单（非收藏视图且无搜索词）时直接提供「＋ 添加本地音频」入口（所选文件隔离于「全部歌曲」）
    if let Some(pid) = props.active_playlist_id {
        if !props.is_favorites_view && !has_search {
            let pick_btn = button(
                row![
                    icon_svg(IconKind::Plus, 14.0, Color::WHITE),
                    text(t.add_files_to_playlist)
                        .size(crate::ui::theme::fs(12.0))
                        .color(Color::WHITE),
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
            .on_press((on_add_files_to_playlist)(pid.to_string()));

            col = col.push(Space::with_height(4.0));
            col = col.push(pick_btn);
        }
    } else if props.total_library_tracks == 0 && !has_search {
        // 仅当在「全部歌曲」视图、曲库为空且无搜索词时显示「＋ 添加歌曲」实心主题色按钮
        let add_btn = button(
            row![
                icon_svg(IconKind::Plus, 14.0, Color::WHITE),
                text(t.add_songs)
                    .size(crate::ui::theme::fs(12.0))
                    .color(Color::WHITE),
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
        let slice = compute_virtual_slice(10_000, 3400.0, 600.0, ROW_HEIGHT);
        assert_eq!(slice.start, 94);
        assert!(slice.end - slice.start <= 36);
        assert!((slice.top_spacer - 94.0 * ROW_HEIGHT).abs() < 0.01);
        assert!((slice.bottom_spacer - (10_000 - slice.end) as f32 * ROW_HEIGHT).abs() < 0.01);

        // 从大列表深处切到短歌单（总高小于视口）时，应自动夹紧回顶部，绝不出现空白
        let short = compute_virtual_slice(7, 3400.0, 600.0, ROW_HEIGHT);
        assert_eq!(short.start, 0);
        assert_eq!(short.end, 7);
        assert_eq!(short.top_spacer, 0.0);
        assert_eq!(short.bottom_spacer, 0.0);
    }

    #[test]
    fn virtual_slice_is_exact_for_compact_normal_comfortable_row_heights() {
        for rh in [30.0_f32, 34.0, 40.0] {
            let slice = compute_virtual_slice(10_000, 3400.0, 600.0, rh);
            let first = ((3400.0 / rh).floor() as usize).saturating_sub(6);
            let expected_end = (first + (600.0 / rh).ceil() as usize + 12).min(10_000);
            assert_eq!(slice.start, first);
            assert_eq!(slice.end, expected_end);
            assert!((slice.top_spacer - slice.start as f32 * rh).abs() < 0.01);
            assert!((slice.bottom_spacer - (10_000 - slice.end) as f32 * rh).abs() < 0.01);
            assert!(slice.top_spacer <= 3400.0 + rh);
            assert!(
                slice.top_spacer + slice.bottom_spacer + (slice.end - slice.start) as f32 * rh
                    <= 10_000.0 * rh + 0.01
            );
        }
    }

    #[test]
    fn online_row_icon_switches_between_globe_and_download_on_hover() {
        assert_eq!(online_row_icon(false), IconKind::Globe);
        assert_eq!(online_row_icon(true), IconKind::Download);
    }
}
