//! 主窗口与迷你小窗视图组装、5 态面板轨道布局、设置页承载及 Iced 订阅流

use std::time::{Duration, Instant};

use iced::event;
use iced::keyboard;
use iced::mouse;
use iced::touch;
use iced::widget::{column, container, mouse_area, row, stack, Space};
use iced::{window, Alignment, Background, Element, Length, Subscription, Task, Theme};

use crate::models::{AppearanceBase, BackgroundMode};
use crate::services::scanner;
use crate::state::SideContent;
use crate::ui::anim::{HandleSlot, PanelKind};
use crate::ui::appearance;
use crate::ui::views::appearance_studio;
use crate::ui::views::lyrics_panel;
use crate::ui::views::mini_player;
use crate::ui::views::player_controls;
use crate::ui::views::playlist_sidebar;
use crate::ui::views::plugin_modal;
use crate::ui::views::settings_view;
use crate::ui::views::song_list;
use crate::ui::views::title_bar;
use crate::ui::widgets::sidebar_handle;
use crate::ui::{App, Message};
use crate::win;

impl App {
    /// Iced 视图函数（按 window_id 区分主窗与迷你窗）
    pub fn view(&self, window_id: window::Id) -> Element<'_, Message> {
        let p = self.palette;
        let t = self.texts;

        if Some(window_id) == self.appearance_picker_window {
            return self.view_appearance_color_picker();
        }
        if Some(window_id) == self.appearance_window {
            return self.view_appearance_studio();
        }

        if Some(window_id) == self.mini_window {
            let cur = self.state.current_track();
            let is_fav = cur
                .map(|tr| self.cached_fav_set.contains(&tr.id))
                .unwrap_or(false);
            return mini_player::view(
                mini_player::MiniPlayerProps {
                    palette: p,
                    texts: t,
                    track_title: cur.map(|tr| tr.title.as_str()),
                    is_favorite: is_fav,
                    is_playing: self.state.is_playing,
                    position: self.state.position,
                    duration: self.state.duration,
                    mode: self.state.mode,
                },
                mini_player::MiniPlayerCallbacks {
                    on_drag: Message::MiniDragWindow,
                    on_open_main: Message::MiniOpenMain,
                    on_seek: Message::SeekCommit,
                    on_toggle_favorite: Message::MiniToggleFavorite,
                    on_prev: Message::PlayPrev,
                    on_toggle_play: Message::TogglePlay,
                    on_next: Message::PlayNextTrack,
                    on_cycle_mode: Message::CyclePlayMode,
                },
            );
        }

        // 同步搜索框与弹窗状态到原生 WM_NCHITTEST 钩子，保证标题栏鼠标/触摸拖动与双击最大化/还原原生跟手
        win::sync_titlebar_hit_state(
            !self.show_settings && self.state.search_visible(),
            self.search_anim.current,
            self.show_settings && self.font_picker_open,
        );
        // 同步当前活动输入框的光标坐标到 Win32 IME，使输入法候选框精准显示在光标正下方
        {
            use crate::ui::widgets::marquee_text::estimate_text_width_px;
            let win_w = self.window_size.width;
            let win_h = self.window_size.height;
            let (caret_x, caret_y) = if self.show_settings && self.font_picker_open {
                let body_h = (win_h - 116.0).max(200.0);
                let cy = 40.0 + body_h * 0.5;
                let text_w = estimate_text_width_px(&self.font_search, 12.0).min(340.0);
                (win_w * 0.5 - 200.0 + 24.0 + text_w, cy - 126.0)
            } else if self.show_settings && self.eq_saving_preset {
                let text_w = estimate_text_width_px(&self.eq_preset_name, 12.0).min(180.0);
                (170.0 + text_w, 220.0)
            } else if !self.show_settings && self.search_focused {
                let sw = self.search_anim.current;
                let text_w = estimate_text_width_px(&self.state.search_query, 12.0)
                    .min((sw - 68.0).max(0.0));
                (win_w * 0.5 - sw * 0.5 + 32.0 + text_w, 36.0)
            } else if self.creating_playlist {
                let text_w = estimate_text_width_px(&self.creating_playlist_name, 12.0).min(170.0);
                (26.0 + text_w, (win_h - 88.0).max(120.0))
            } else if self.editing_playlist_id.is_some() {
                let text_w = estimate_text_width_px(&self.editing_playlist_name, 12.0).min(170.0);
                (32.0 + text_w, 180.0)
            } else if self.renaming_track_id.is_some() {
                let text_w = estimate_text_width_px(&self.renaming_track_text, 13.0).min(300.0);
                let base_x = if self.state.side_content != SideContent::None {
                    274.0
                } else {
                    28.0
                };
                (base_x + text_w, 120.0)
            } else {
                (win_w * 0.5 - 80.0, 36.0)
            };
            win::set_ime_caret_pos(caret_x, caret_y);
        }

        let active_variant = self.active_appearance_variant();
        let show_bg_img =
            active_variant.is_some_and(|v| v.background.mode != BackgroundMode::Solid);
        let custom_input_bg = active_variant.is_some_and(|v| v.colors.bg_input.is_some());

        let titlebar = title_bar::view(
            title_bar::TitleBarProps {
                palette: p,
                texts: t,
                search_visible: !self.show_settings && self.state.search_visible(),
                search_query: &self.state.search_query,
                search_width: self.search_anim.current,
                search_focused: self.search_focused,
                search_hovered: self.search_box_hovered,
                transparent_search: show_bg_img,
                custom_input_bg,
                has_current_track: self.state.current_track().is_some(),
                locate_following: self.song_follow_playback && self.state.current_track().is_some(),
                locate_hovered: self.locate_btn_hovered,
                show_settings: self.show_settings,
                is_maximized: self.is_maximized,
                close_hovered: self.close_btn_hovered,
                plugin_slots: &self.cached_titlebar_slots,
                has_online_search: self.online_search_provider().is_some(),
            },
            title_bar::TitleBarCallbacks {
                on_drag: Message::DragWindow,
                on_toggle_maximize: Message::ToggleMaximize,
                on_minimize: Message::MinimizeWindow,
                on_close: self
                    .main_window
                    .map(Message::CloseRequested)
                    .unwrap_or(Message::Noop),
                on_close_hover: Message::CloseButtonHovered,
                on_toggle_settings: Message::ToggleSettings,
                on_search_click: Message::FocusSearch,
                on_search_hover: Message::SearchBoxHovered,
                on_search_input: Message::SearchInputChanged,
                on_search_submit: Message::OnlineSearchSubmit,
                on_online_search_click: Message::OnlineSearchSubmit,
                on_clear_search: Message::ClearSearch,
                on_locate_hover: Message::LocateBtnHovered,
                on_locate_current: Message::LocateCurrent,
                on_plugin_slot: Message::PluginSlotClicked,
            },
        );

        let body_clickable: Element<'_, Message> = if self.show_settings {
            self.view_settings_placeholder()
        } else {
            mouse_area(self.view_five_state_track())
                .on_press(Message::BodyBackgroundPressed)
                .into()
        };

        let controls = player_controls::view(
            player_controls::PlayerControlsProps {
                palette: p,
                texts: t,
                track_title: self.state.current_track().map(|tr| tr.title.as_str()),
                is_playing: self.state.is_playing,
                position: self.state.position,
                duration: self.state.duration,
                seeking: self.seeking,
                seek_preview: self.seek_preview,
                mode: self.state.mode,
                volume: self.state.volume,
                volume_hovered: self.volume_hovered,
                volume_dragging: self.volume_dragging,
                anim_elapsed_secs: self.anim_elapsed_secs,
                next_up_count: self.state.next_up_queue.len(),
                next_up_open: self.next_up_queue_open,
            },
            player_controls::PlayerControlsCallbacks {
                on_seek_start: Message::SeekStart,
                on_seek_move: Message::SeekMove,
                on_seek_commit: Message::SeekCommit,
                on_toggle_full_lyrics: Message::ToggleFullLyrics,
                on_prev: Message::PlayPrev,
                on_toggle_play: Message::TogglePlay,
                on_next: Message::PlayNextTrack,
                on_cycle_mode: Message::CyclePlayMode,
                on_toggle_next_up: Message::ToggleNextUpQueue,
                on_toggle_mute: Message::ToggleMute,
                on_volume_change: Message::VolumeChanged,
                on_volume_hover: Message::VolumeHovered,
            },
        );

        let main_layout = column![
            titlebar,
            container(body_clickable)
                .width(Length::Fill)
                .height(Length::Fill),
            controls,
        ]
        .width(Length::Fill)
        .height(Length::Fill);

        let modal_blocking = self.has_blocking_overlay();
        let mut root_layers: Vec<Element<'_, Message>> = Vec::new();
        if show_bg_img {
            if let Some(ref bg) = self.active_bg_handle {
                root_layers.push(appearance::render_background_layer(&bg.handle));
            }
        }
        root_layers.push(crate::ui::widgets::pointer_blocker(
            main_layout,
            modal_blocking,
        ));

        // 紧凑模式行外纵向悬浮操作条（严格右缘对齐所悬停行右缘，拖拽或弹窗打开期间隐藏）
        if !self.show_settings
            && !modal_blocking
            && self.dragging_track_id.is_none()
            && self.state.main_is_lyrics
            && self.state.side_content == SideContent::Songs
            && self.renaming_track_id.is_none()
        {
            if let Some((ref tid, row_idx)) = self.hovered_track {
                if let Some(tr) = self
                    .cached_track_index
                    .get(tid)
                    .and_then(|&i| self.state.tracks.get(i))
                {
                    let is_fav = self.cached_fav_set.contains(&tr.id);
                    let bar_w = 30.0_f32;
                    let bar_h = if self.state.is_favorites_view() {
                        136.0_f32
                    } else {
                        162.0_f32
                    };
                    // 250px 侧栏扣除右侧 16px 把手槽与 1px 分隔线
                    let x = (250.0 - 16.0 - 1.0 - bar_w).max(8.0);
                    let row_top =
                        36.0 + 6.0 + (row_idx as f32 * song_list::ROW_HEIGHT) - self.song_scroll_y;
                    let y = row_top.clamp(8.0, (self.window_size.height - bar_h - 8.0).max(8.0));
                    let cb = self.song_list_callbacks();
                    root_layers.push(song_list::view_compact_float_actions(
                        p,
                        t,
                        tr,
                        row_idx,
                        is_fav,
                        self.state.is_favorites_view(),
                        self.state.active_playlist_id.is_some(),
                        !self.cached_track_slots.is_empty(),
                        x,
                        y,
                        Message::CompactFloatHovered,
                        &cb,
                    ));
                }
            }
        }

        // 168px 歌单归属 Toggle 弹出菜单
        if let Some((ref tid, mx, my)) = self.playlist_menu {
            root_layers.push(song_list::view_playlist_menu(
                p,
                t,
                tid,
                &self.state.playlists,
                mx,
                my,
                self.menu_creating,
                &self.menu_create_name,
                self.menu_create_error,
                Message::ClosePlaylistMenu,
                Message::PlaylistMenuToggle,
                Message::PlaylistMenuStartCreate,
                Message::PlaylistMenuCreateInput,
                Message::PlaylistMenuCreateConfirm,
                Message::PlaylistMenuCreateCancel,
            ));
        }

        // 底部控制栏「待播放队列」弹出面板
        if self.next_up_queue_open && !self.state.next_up_queue.is_empty() {
            let items: Vec<(usize, String)> = self
                .state
                .next_up_queue
                .iter()
                .enumerate()
                .filter_map(|(i, item)| {
                    self.cached_track_index
                        .get(&item.track_id)
                        .and_then(|&idx| self.state.tracks.get(idx))
                        .map(|tr| (i, tr.title.clone()))
                })
                .collect();
            root_layers.push(player_controls::view_next_up_popover(
                p,
                t,
                items,
                Message::CloseNextUpQueue,
                Message::NextUpPlayAt,
                Message::NextUpRemoveAt,
                Message::NextUpClear,
            ));
        }

        // 歌词面板右键扩展槽位弹出菜单（lyrics.context_menu）
        if let Some((mx, my)) = self.lyrics_ctx_menu {
            if !self.cached_lyrics_ctx_slots.is_empty() {
                root_layers.push(plugin_modal::view_context_slot_menu(
                    p,
                    &self.cached_lyrics_ctx_slots,
                    mx,
                    my,
                    Message::PluginSlotClicked,
                    Message::CloseLyricsContextMenu,
                ));
            }
        }

        // 歌曲行统一扩展槽位弹出菜单（track.action）
        if let Some((ref tid, mx, my)) = self.track_slot_menu {
            if !self.cached_track_slots.is_empty() {
                root_layers.push(plugin_modal::view_track_slot_menu(
                    p,
                    tid,
                    &self.cached_track_slots,
                    mx,
                    my,
                    Message::PluginTrackSlotClicked,
                    Message::CloseTrackPluginMenu,
                ));
            }
        }

        // 通用原生插件模态弹窗
        if let Some(ref modal) = self.plugin_modal {
            root_layers.push(plugin_modal::view_plugin_modal(
                plugin_modal::PluginModalProps {
                    palette: p,
                    texts: t,
                    schema: &modal.schema,
                    form: &modal.form,
                    busy: modal.busy,
                    progress: modal.progress,
                    progress_msg: modal.progress_msg.as_deref(),
                    error: modal.error.as_deref(),
                },
                plugin_modal::PluginModalCallbacks {
                    on_input: Message::PluginModalInput,
                    on_chip_select: Message::PluginModalChipSelect,
                    on_action: Message::PluginModalAction,
                    on_cancel_busy: Message::PluginModalCancelBusy,
                    on_close: Message::PluginModalClose,
                },
            ));
        }

        // 顶层注入触摸实时坐标（enabled = false 仅修正 Windows 触摸屏首次轻触时的过期 cursor，不拦截滚动）
        crate::ui::widgets::touch_scroll(
            stack(root_layers).width(Length::Fill).height(Length::Fill),
            false,
        )
    }

    pub(super) fn song_list_callbacks(&self) -> song_list::SongListCallbacks<Message> {
        song_list::SongListCallbacks {
            on_scroll: Message::SongListScrolled,
            on_row_click: Message::SongRowClicked,
            on_row_enter: Message::SongRowEntered,
            on_row_exit: Message::SongRowExited,
            on_start_drag: Message::SongDragStart,
            on_play_next: Message::SongPlayNext,
            on_toggle_favorite: Message::SongToggleFavorite,
            on_open_playlist_menu: Message::SongOpenPlaylistMenu,
            on_open_folder: Message::SongOpenFolder,
            on_start_rename: Message::SongStartRename,
            on_rename_input: Message::SongRenameInput,
            on_rename_confirm: Message::SongRenameConfirm,
            on_rename_cancel: Message::SongRenameCancel,
            on_remove_track: Message::SongRemove,
            on_open_track_plugins: Message::OpenTrackPluginMenu,
            on_open_library_settings: Message::OpenLibrarySettings,
            on_add_files_to_playlist: Message::PlaylistPickFiles,
            on_online_search: Message::OnlineSearchSubmit,
            on_online_row_click: Message::OnlineRowClicked,
            on_online_row_icon_click: Message::OnlineRowIconClicked,
            on_online_row_enter: Message::OnlineRowEntered,
            on_online_row_exit: Message::OnlineRowExited,
            on_pending_download_click: Message::PendingDownloadClicked,
        }
    }

    /// 5 态横向三面板平滑轨道（歌单 | 歌曲列表 | 歌词）
    pub(super) fn view_five_state_track(&self) -> Element<'_, Message> {
        let p = self.palette;
        let t = self.texts;
        let [w_pl, w_songs, w_lyrics] = self.panel_anim.current;
        let mut track_row = row![].width(Length::Fill).height(Length::Fill);

        // 1. 歌单侧栏面板（固定占 track_row 槽位 0，防止显隐时与歌曲/歌词面板互相串用 MouseArea 状态导致 on_enter 失效）
        let pl_slot: Element<'_, Message> = if w_pl >= 2.0 {
            let show_right_handle = self.hovered_panel == Some(PanelKind::Playlists);
            let right_gutter = self.edge_gutter(
                show_right_handle,
                true,
                HandleSlot::PlaylistsRight,
                Message::CollapseSidebar,
            );

            let sidebar_scroll_vis = self
                .sidebar_last_scroll
                .map(|ts| ts.elapsed() < Duration::from_millis(2000))
                .unwrap_or(false);

            let content = playlist_sidebar::view(
                playlist_sidebar::PlaylistSidebarProps {
                    palette: p,
                    texts: t,
                    total_tracks: self.state.library_track_count(),
                    favorite_count: self.state.favorite_track_ids.len(),
                    playlists: &self.state.playlists,
                    active_playlist_id: self.state.active_playlist_id.as_deref(),
                    playing_from_playlist_id: self.state.playing_from_playlist_id.as_deref(),
                    has_current_track: self.state.current_track().is_some(),
                    is_playing: self.state.is_playing,
                    anim_elapsed_secs: self.anim_elapsed_secs,
                    marquee_elapsed_secs: self
                        .marquee_started_at
                        .map(|t0| t0.elapsed().as_secs_f32())
                        .unwrap_or(0.0),
                    hovered_playlist_id: self.hovered_playlist_id.as_deref(),
                    dragging_playlist_id: self.dragging_playlist_id.as_deref(),
                    drop_playlist_slot: self.drop_playlist_slot,
                    editing_playlist_id: self.editing_playlist_id.as_deref(),
                    editing_name: &self.editing_playlist_name,
                    editing_error: self.editing_playlist_error,
                    creating_playlist: self.creating_playlist,
                    creating_name: &self.creating_playlist_name,
                    creating_error: self.creating_playlist_error,
                    deleted_undo: self.state.deleted_playlist_undo.as_ref(),
                    plugin_slots: &self.cached_sidebar_slots,
                    scrollbar_visible: sidebar_scroll_vis,
                },
                playlist_sidebar::PlaylistSidebarCallbacks {
                    on_select_view: Message::SidebarViewPressed,
                    on_playlist_enter: Message::SidebarPlaylistEntered,
                    on_playlist_exit: Message::SidebarPlaylistExited,
                    on_drag_start: Message::SidebarDragStart,
                    on_start_rename: Message::SidebarStartRename,
                    on_rename_input: Message::SidebarRenameInput,
                    on_rename_confirm: Message::SidebarConfirmRename,
                    on_rename_cancel: Message::SidebarCancelRename,
                    on_delete_playlist: Message::SidebarDeletePlaylist,
                    on_add_files_to_playlist: Message::PlaylistPickFiles,
                    on_undo_delete: Message::SidebarUndoDelete,
                    on_start_create: Message::SidebarStartCreate,
                    on_create_input: Message::SidebarCreateInput,
                    on_create_confirm: Message::SidebarConfirmCreate,
                    on_create_cancel: Message::SidebarCancelCreate,
                    on_plugin_slot: Message::PluginSlotClicked,
                    on_scroll: Message::SidebarScrolled,
                },
            );

            let div_opacity = self.handle_fade.opacity(HandleSlot::PlaylistsRight).max(
                if self.state.main_is_lyrics {
                    self.handle_fade.opacity(HandleSlot::LyricsLeft)
                } else {
                    0.0
                },
            );
            let divider = container(Space::with_width(1.0))
                .width(1.0)
                .height(Length::Fill)
                .style(move |_theme: &Theme| container::Style {
                    background: (div_opacity > 0.005).then(|| {
                        Background::Color(crate::ui::theme::scale_alpha(p.accent_soft, div_opacity))
                    }),
                    ..Default::default()
                });

            let panel = mouse_area(
                container(row![content, right_gutter, divider].height(Length::Fill))
                    .width(Length::Fixed(w_pl))
                    .height(Length::Fill)
                    .style(move |_theme: &Theme| container::Style {
                        background: Some(Background::Color(p.bg_sidebar)),
                        ..Default::default()
                    })
                    .clip(true),
            )
            .on_enter(Message::PanelEntered(PanelKind::Playlists))
            .on_exit(Message::PanelExited(PanelKind::Playlists));

            panel.into()
        } else {
            Space::with_width(0.0).into()
        };
        track_row = track_row.push(pl_slot);

        // 2. 歌曲列表面板（固定占 track_row 槽位 1：全宽/剩余宽 或 250px 紧凑模式）
        let songs_slot: Element<'_, Message> = if w_songs >= 2.0 {
            let is_compact =
                self.state.main_is_lyrics && self.state.side_content == SideContent::Songs;
            let show_handles = self.hovered_panel == Some(PanelKind::Songs);

            let left_gutter: Element<'_, Message> =
                if !self.state.main_is_lyrics && self.state.side_content == SideContent::None {
                    // 状态 1：左缘向右指把手 -> 状态 2 展开歌单
                    self.edge_gutter(
                        show_handles,
                        false,
                        HandleSlot::SongsLeft,
                        Message::ToggleMainSidebar,
                    )
                } else if is_compact {
                    // 状态 4：紧凑侧栏左缘向右指把手 -> 状态 5 切歌单
                    self.edge_gutter(
                        show_handles,
                        false,
                        HandleSlot::SongsLeft,
                        Message::ExpandPlaylistsOverSongs,
                    )
                } else {
                    Space::with_width(0.0).into()
                };

            let right_gutter: Element<'_, Message> = if is_compact {
                // 状态 4：紧凑侧栏右缘向左指把手 -> 状态 3 收起侧栏
                self.edge_gutter(
                    show_handles,
                    true,
                    HandleSlot::SongsRight,
                    Message::CollapseSidebar,
                )
            } else {
                // 状态 1 / 2：右缘向左指把手 -> 状态 4 进入歌词
                self.edge_gutter(
                    show_handles,
                    true,
                    HandleSlot::SongsRight,
                    Message::EnterLyrics,
                )
            };

            let scroll_vis = self
                .song_last_scroll
                .map(|ts| ts.elapsed() < Duration::from_millis(2000))
                .unwrap_or(false);
            let (next_tid, next_prog) = match self.next_confirm_anim {
                Some((ref tid, started)) => (
                    Some(tid.as_str()),
                    (started.elapsed().as_secs_f32() / 0.30).clamp(0.0, 1.0),
                ),
                None => (None, 0.0),
            };
            let marquee_secs = self
                .marquee_started_at
                .map(|t0| t0.elapsed().as_secs_f32())
                .unwrap_or(0.0);

            let content = song_list::view(
                song_list::SongListProps {
                    palette: p,
                    texts: t,
                    filtered_tracks: &self.cached_filtered_tracks,
                    total_library_tracks: self.state.library_track_count(),
                    search_query: &self.state.search_query,
                    active_playlist_id: self.state.active_playlist_id.as_deref(),
                    playing_from_playlist_id: self.state.playing_from_playlist_id.as_deref(),
                    is_favorites_view: self.state.is_favorites_view(),
                    current_track_id: self.state.current_track().map(|tr| tr.id.as_str()),
                    is_playing: self.state.is_playing,
                    compact: is_compact,
                    panel_width: w_songs,
                    scroll_y: self.song_scroll_y,
                    viewport_h: self.song_viewport_h,
                    scrollbar_visible: scroll_vis,
                    favorite_ids: &self.cached_fav_set,
                    hovered_track_id: self.hovered_track.as_ref().map(|(id, _)| id.as_str()),
                    dragging_track_id: self.dragging_track_id.as_deref(),
                    drop_target_slot: self.drop_target_slot,
                    renaming_track_id: self.renaming_track_id.as_deref(),
                    renaming_text: &self.renaming_track_text,
                    renaming_error: self.renaming_track_error,
                    next_confirm_track_id: next_tid,
                    next_confirm_progress: next_prog,
                    anim_elapsed_secs: self.anim_elapsed_secs,
                    marquee_elapsed_secs: marquee_secs,
                    has_track_plugin_slots: !self.cached_track_slots.is_empty(),
                    has_online_search: self.online_search_provider().is_some(),
                    online_runtime: self.online_search.as_ref(),
                    hovered_online_item: self.hovered_online_item.as_deref(),
                    pending_download_ids: &self.cached_pending_ids,
                    pending_download_busy: self.pending_download_busy.as_deref(),
                },
                self.song_list_callbacks(),
            );

            let mut inner = row![left_gutter, content, right_gutter].height(Length::Fill);
            if is_compact {
                let div_opacity = self
                    .handle_fade
                    .opacity(HandleSlot::SongsRight)
                    .max(self.handle_fade.opacity(HandleSlot::LyricsLeft));
                inner = inner.push(
                    container(Space::with_width(1.0))
                        .width(1.0)
                        .height(Length::Fill)
                        .style(move |_theme: &Theme| container::Style {
                            background: (div_opacity > 0.005).then(|| {
                                Background::Color(crate::ui::theme::scale_alpha(
                                    p.accent_soft,
                                    div_opacity,
                                ))
                            }),
                            ..Default::default()
                        }),
                );
            }

            let songs_bg = if is_compact {
                p.bg_sidebar
            } else {
                p.bg_primary
            };
            let panel = mouse_area(
                container(inner)
                    .width(if w_lyrics < 2.0 {
                        Length::Fill
                    } else {
                        Length::Fixed(w_songs)
                    })
                    .height(Length::Fill)
                    .style(move |_theme: &Theme| container::Style {
                        background: Some(Background::Color(songs_bg)),
                        ..Default::default()
                    })
                    .clip(true),
            )
            .on_enter(Message::PanelEntered(PanelKind::Songs))
            .on_exit(Message::PanelExited(PanelKind::Songs));

            panel.into()
        } else {
            Space::with_width(0.0).into()
        };
        track_row = track_row.push(songs_slot);

        // 3. 应用内歌词面板（固定占 track_row 槽位 2）
        let lyrics_slot: Element<'_, Message> = if w_lyrics >= 2.0 {
            let show_left_handle = self.hovered_panel == Some(PanelKind::Lyrics);
            // 状态 3 -> 状态 4，状态 4 -> 状态 1，状态 5 -> 状态 2，均走 ToggleMainSidebar
            let left_gutter = self.edge_gutter(
                show_left_handle,
                false,
                HandleSlot::LyricsLeft,
                Message::ToggleMainSidebar,
            );

            let lyric_anim_p = self
                .lyric_anim_started
                .map(|s| (s.elapsed().as_secs_f32() / 0.36).clamp(0.0, 1.0))
                .unwrap_or(1.0);
            let content = lyrics_panel::view(
                lyrics_panel::LyricsPanelProps {
                    palette: p,
                    texts: t,
                    track_title: self.state.current_track().map(|tr| tr.title.as_str()),
                    lyrics: &self.state.current_lyrics,
                    active_index: self.lyric_active_index,
                    prev_active_index: self.lyric_prev_active_index,
                    anim_progress: lyric_anim_p,
                    scroll_y: self.lyric_scroll_y,
                    position: if self.seeking {
                        self.seek_preview
                    } else {
                        self.state.position
                    },
                    plugin_slots: &self.cached_lyrics_empty_slots,
                    has_context_menu_slots: !self.cached_lyrics_ctx_slots.is_empty(),
                },
                Message::LyricsSeekTo,
                Message::LyricsWheelScrolled,
                Message::OpenLibrarySettings,
                Message::PluginSlotClicked,
                Message::OpenLyricsContextMenu,
            );

            let panel = mouse_area(
                container(row![left_gutter, content].height(Length::Fill))
                    .width(Length::Fill)
                    .height(Length::Fill)
                    .style(move |_theme: &Theme| container::Style {
                        background: Some(Background::Color(p.bg_lyrics)),
                        ..Default::default()
                    })
                    .clip(true),
            )
            .on_enter(Message::PanelEntered(PanelKind::Lyrics))
            .on_exit(Message::PanelExited(PanelKind::Lyrics));

            panel.into()
        } else {
            Space::with_width(0.0).into()
        };
        track_row = track_row.push(lyrics_slot);

        track_row.into()
    }

    /// 16px 边缘把手槽（与列表同级，不遮挡右侧滚动条）
    pub(super) fn edge_gutter(
        &self,
        visible: bool,
        flip: bool,
        slot: HandleSlot,
        on_click: Message,
    ) -> Element<'_, Message> {
        let hovered = self.hovered_handle == Some(slot);
        let opacity = self.handle_fade.opacity(slot);
        let handle_el: Element<'_, Message> = if visible || hovered || opacity > 0.005 {
            let h = sidebar_handle(self.palette, flip, hovered, opacity);
            mouse_area(
                container(h)
                    .width(16.0)
                    .height(68.0)
                    .align_x(if flip {
                        Alignment::End
                    } else {
                        Alignment::Start
                    })
                    .align_y(Alignment::Center),
            )
            .interaction(mouse::Interaction::Pointer)
            .on_enter(Message::HandleEntered(slot))
            .on_exit(Message::HandleExited(slot))
            .on_press(on_click)
            .into()
        } else {
            Space::with_width(16.0).into()
        };

        container(handle_el)
            .width(16.0)
            .height(Length::Fill)
            .align_y(Alignment::Center)
            .into()
    }

    /// 五分组设置中心视图
    pub(super) fn view_settings_placeholder(&self) -> Element<'_, Message> {
        let scroll_vis = self
            .settings_last_scroll
            .map(|ts| ts.elapsed() < Duration::from_millis(2000))
            .unwrap_or(false);
        let clear_armed = self
            .clear_confirm_until
            .map(|deadline| Instant::now() < deadline)
            .unwrap_or(false);

        let uninstall_confirm_plugin_id = self
            .uninstall_confirm
            .as_ref()
            .filter(|(_, deadline)| Instant::now() < *deadline)
            .map(|(id, _)| id.as_str());
        settings_view::view(
            settings_view::SettingsViewProps {
                palette: self.palette,
                texts: self.texts,
                active_tab: self.settings_tab,
                theme: &self.state.theme,
                system_fonts: &self.system_fonts,
                font_family: self.state.font_family.as_deref(),
                ui_font_scale: self.state.ui_font_scale,
                font_picker_open: self.font_picker_open,
                font_search: &self.font_search,
                filtered_font_indices: &self.cached_filtered_fonts,
                default_font_matches: self.cached_default_font_matches,
                close_to_tray: self.state.close_behavior != "exit",
                desktop_lyrics_enabled: self.state.desktop_lyrics_enabled,
                desktop_lyrics_font_size: self.state.desktop_lyrics_font_size,
                default_apps: &self.default_apps_status,
                watched_folders: &self.state.watched_folders,
                lyric_folders: &self.state.lyric_folders,
                total_tracks: self.state.library_track_count(),
                scanning: self.scanning_library,
                clear_confirm_armed: clear_armed,
                eq: &self.state.eq,
                eq_focused_band: self.eq_focused_band,
                eq_dragging_band: self.eq_dragging_band,
                eq_saving_preset: self.eq_saving_preset,
                eq_preset_name: &self.eq_preset_name,
                eq_preset_error: self.eq_preset_error,
                shortcuts: &self.state.shortcuts,
                recording_shortcut: self.recording_shortcut,
                failed_global_hotkeys: &self.failed_global_hotkeys,
                language: &self.state.language,
                plugin_packs: &self.plugin_packs,
                plugins_state: &self.state.plugins,
                expanded_plugin_ids: &self.expanded_plugin_ids,
                uninstall_confirm_plugin_id,
                appearance_active_profile_id: self
                    .state
                    .appearance
                    .active_profile_id(self.effective_is_dark()),
                appearance_dark_profile_id: self.state.appearance.active_dark_profile_id.as_deref(),
                appearance_light_profile_id: self
                    .state
                    .appearance
                    .active_light_profile_id
                    .as_deref(),
                appearance_profiles: &self.state.appearance.profiles,
                preset_plugin_statuses: &self.preset_plugin_statuses,
                auto_check_updates: self.state.auto_check_updates,
                update_status: &self.update_status,
                scrollbar_visible: scroll_vis,
            },
            settings_view::SettingsViewCallbacks {
                on_back: Message::SettingsBack,
                on_select_tab: Message::SettingsSelectTab,
                on_set_theme: Message::SettingsSetTheme,
                on_select_font: Message::SettingsSelectFont,
                on_ui_font_scale_change: Message::SettingsUiFontScaleChanged,
                on_ui_font_scale_release: Message::SettingsUiFontScaleReleased,
                on_ui_font_scale_reset: Message::SettingsUiFontScaleReset,
                on_open_font_picker: Message::SettingsOpenFontPicker,
                on_close_font_picker: Message::SettingsCloseFontPicker,
                on_font_search_input: Message::SettingsFontSearchInput,
                on_set_close_to_tray: Message::SettingsSetCloseToTray,
                on_toggle_desktop_lyrics: Message::SettingsToggleDesktopLyrics,
                on_desktop_lyrics_font_change: Message::SettingsDesktopLyricsFontChanged,
                on_desktop_lyrics_font_release: Message::SettingsDesktopLyricsFontReleased,
                on_set_as_default: Message::SettingsRequestSetDefault,
                on_refresh_default_apps: Message::SettingsRefreshDefaultApps,
                on_add_music_folder: Message::SettingsAddMusicFolder,
                on_remove_music_folder: Message::SettingsRemoveMusicFolder,
                on_rescan_music: Message::SettingsRescanMusic,
                on_add_lyric_folder: Message::SettingsAddLyricFolder,
                on_remove_lyric_folder: Message::SettingsRemoveLyricFolder,
                on_rescan_lyrics: Message::SettingsRescanLyrics,
                on_clear_list_click: Message::SettingsClearListClick,
                on_toggle_eq_bypass: Message::SettingsToggleEqBypass,
                on_apply_eq_preset: Message::SettingsApplyEqPreset,
                on_delete_eq_preset: Message::SettingsDeleteEqPreset,
                on_start_save_eq_preset: Message::SettingsStartSaveEqPreset,
                on_eq_preset_input: Message::SettingsEqPresetInput,
                on_eq_preset_confirm: Message::SettingsEqPresetConfirm,
                on_eq_preset_cancel: Message::SettingsEqPresetCancel,
                on_eq_band_change: Message::SettingsEqBandChanged,
                on_eq_reset_flat: Message::SettingsEqResetFlat,
                on_toggle_global_hotkeys: Message::SettingsToggleGlobalHotkeys,
                on_toggle_media_keys: Message::SettingsToggleMediaKeys,
                on_start_record_shortcut: Message::SettingsStartRecordShortcut,
                on_clear_shortcut: Message::SettingsClearShortcut,
                on_reset_shortcuts: Message::SettingsResetShortcuts,
                on_set_language: Message::SettingsSetLanguage,
                on_toggle_plugin: Message::SettingsTogglePlugin,
                on_toggle_plugin_expanded: Message::SettingsTogglePluginExpanded,
                on_plugin_config_change: Message::SettingsPluginConfigChanged,
                on_pick_plugin_dir: Message::SettingsPickPluginDir,
                on_import_plugin_zip: Message::SettingsImportPluginZip,
                on_uninstall_plugin: Message::SettingsUninstallPlugin,
                on_select_appearance_profile: Message::AppearanceSelectProfile,
                on_open_appearance_studio: Message::OpenAppearanceStudio,
                on_install_preset_plugin: Message::SettingsInstallPresetPlugin,
                on_check_preset_plugin_update: Message::SettingsCheckPresetPluginUpdate,
                on_open_plugins_dir: Message::SettingsOpenPluginsDir,
                on_refresh_plugins: Message::SettingsRefreshPlugins,
                on_toggle_auto_check_updates: Message::SettingsToggleAutoCheckUpdates,
                on_check_updates: Message::SettingsCheckUpdates { silent: false },
                on_start_update_download: Message::SettingsStartUpdateDownload,
                on_open_release_notes: Message::SettingsOpenReleaseNotes,
                on_scroll: Message::SettingsScrolled,
            },
        )
    }

    /// 独立「自定义外观」调色浮窗视图
    pub(super) fn view_appearance_studio(&self) -> Element<'_, Message> {
        let preview_base = self
            .appearance_preview_base
            .unwrap_or_else(|| AppearanceBase::from_is_dark(self.effective_is_dark()));
        let active_profile_id = self
            .state
            .appearance
            .active_profile_id(preview_base.is_dark());
        let active_variant = self
            .active_appearance_profile()
            .map(|p| p.variant(preview_base.is_dark()));
        let saved_variant = self
            .state
            .appearance
            .active_profile(preview_base.is_dark())
            .map(|p| p.variant(preview_base.is_dark()));
        let has_unsaved_changes = self.is_appearance_draft_dirty();
        let wallpaper_missing = active_variant.is_some_and(|v| {
            v.background.mode == BackgroundMode::Wallpaper && self.active_bg_handle.is_none()
        });
        let bg_source_name = self
            .active_bg_handle
            .as_ref()
            .and_then(|bg| bg.source_path.file_name())
            .and_then(|n| n.to_str());
        let scroll_vis = self
            .appearance_scroll_last
            .map(|ts| ts.elapsed() < Duration::from_millis(2000))
            .unwrap_or(false);
        appearance_studio::view(
            appearance_studio::AppearanceStudioProps {
                palette: self.palette,
                texts: self.texts,
                preview_base,
                active_profile_id,
                active_variant,
                saved_variant,
                profiles: &self.state.appearance.profiles,
                background_source_name: bg_source_name,
                wallpaper_missing,
                selected_slot: self.appearance_selected_slot,
                advanced_open: self.appearance_advanced_open,
                naming_mode: self.appearance_naming_mode.as_ref(),
                name_input: &self.appearance_name_input,
                name_error: self.appearance_name_error,
                has_unsaved_changes,
                scrollbar_visible: scroll_vis,
            },
            appearance_studio::AppearanceStudioCallbacks {
                on_drag: Message::AppearanceDragWindow,
                on_close: Message::CloseAppearanceStudio,
                on_switch_base: Message::AppearanceSwitchPreviewBase,
                on_select_profile: Message::AppearanceSelectProfile,
                on_save_profile: Message::AppearanceSaveProfile,
                on_start_save_as: Message::AppearanceStartSaveAs,
                on_start_rename: Message::AppearanceStartRename,
                on_name_input: Message::AppearanceNameInput,
                on_name_confirm: Message::AppearanceNameConfirm,
                on_name_cancel: Message::AppearanceNameCancel,
                on_delete_profile: Message::AppearanceDeleteProfile,
                on_reset_profile: Message::AppearanceResetCurrentProfile,
                on_export_json: Message::AppearanceExportJson,
                on_import_json: Message::AppearanceImportJson,
                on_set_bg_mode: Message::AppearanceSetBgMode,
                on_pick_bg_image: Message::AppearancePickBgImage,
                on_refresh_wallpaper: Message::AppearanceRefreshWallpaper,
                on_blur_change: Message::AppearanceBgBlurChanged,
                on_blur_release: Message::AppearanceBgBlurReleased,
                on_scrim_change: Message::AppearanceBgScrimChanged,
                on_scrim_release: Message::AppearanceBgScrimReleased,
                on_opacity_change: Message::AppearancePanelOpacityChanged,
                on_opacity_release: Message::AppearancePanelOpacityReleased,
                on_select_slot: Message::AppearanceSelectColorSlot,
                on_reset_slot: Message::AppearanceResetColorSlot,
                on_match_controls_to_primary: Message::AppearanceMatchControlsToPrimary,
                on_toggle_advanced: Message::AppearanceToggleAdvanced,
                on_scroll: Message::AppearanceScrolled,
            },
        )
    }

    /// 独立外置调色板浮窗视图
    pub(super) fn view_appearance_color_picker(&self) -> Element<'_, Message> {
        let Some(slot) = self.appearance_selected_slot else {
            return Space::new(0.0, 0.0).into();
        };
        appearance_studio::view_color_picker(
            appearance_studio::AppearanceColorPickerProps {
                palette: self.palette,
                texts: self.texts,
                slot,
                picker_hsv: self.appearance_picker_hsv,
                picker_hex: &self.appearance_picker_hex,
                picker_dragging_sv: self.appearance_picker_dragging_sv,
                picker_dragging_hue: self.appearance_picker_dragging_hue,
            },
            appearance_studio::AppearanceColorPickerCallbacks {
                on_close: Message::AppearanceCloseColorPicker,
                on_color_sv_change: Message::AppearanceColorSvChanged,
                on_color_hue_change: Message::AppearanceColorHueChanged,
                on_color_hex_input: Message::AppearanceColorHexInput,
                on_color_hex_submit: Message::AppearanceColorHexSubmit,
                on_preset_accent: Message::AppearanceColorPresetAccent,
                on_match_controls_to_primary: Message::AppearanceMatchControlsToPrimary,
            },
        )
    }

    pub(super) fn start_library_rescan(&mut self) -> Task<Message> {
        self.scanning_library = true;
        let folders = self.state.watched_folders.clone();
        let existing_paths: Vec<String> =
            self.state.tracks.iter().map(|t| t.path.clone()).collect();
        let existing_durations: std::collections::HashMap<String, u64> = self
            .state
            .tracks
            .iter()
            .filter(|t| t.duration > 0)
            .map(|t| (t.path.to_ascii_lowercase(), t.duration))
            .collect();
        Task::perform(
            async move {
                scanner::scan_folders_with_missing_check_async(
                    folders,
                    existing_paths,
                    existing_durations,
                )
                .await
            },
            |(scan, exists)| Message::SettingsMusicScanFinished(scan, exists),
        )
    }

    /// Iced 订阅（事件驱动唤醒 + 按需动画与拖拽监听，完全空闲时零 CPU 轮询）
    pub fn subscription(&self) -> Subscription<Message> {
        let mut subs = vec![
            window::close_requests().map(Message::CloseRequested),
            window::resize_events().map(|(id, size)| Message::WindowResized(id, size)),
            keyboard::on_key_press(|key, modifiers| Some(Message::KeyPressed(key, modifiers))),
            event::listen_with(|ev, _status, id| match ev {
                iced::Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) => {
                    Some(Message::GlobalMousePressed(id))
                }
                iced::Event::Touch(touch::Event::FingerPressed {
                    id: finger,
                    position,
                }) => Some(Message::GlobalTouchPressed(id, finger, position)),
                iced::Event::Touch(
                    touch::Event::FingerLifted {
                        id: finger,
                        position,
                    }
                    | touch::Event::FingerLost {
                        id: finger,
                        position,
                    },
                ) => Some(Message::GlobalTouchEnded(finger, position)),
                iced::Event::Window(window::Event::Unfocused) => Some(Message::WindowUnfocused(id)),
                iced::Event::Window(window::Event::Focused) => Some(Message::WindowFocused(id)),
                _ => None,
            }),
            Subscription::run(background_wake_stream),
            Subscription::run(ime_commit_stream),
        ];
        if self.needs_background_poll() {
            subs.push(
                iced::time::every(Duration::from_millis(160)).map(Message::BackgroundEventsTick),
            );
        }
        // 仅在外置调色板打开时监听外观窗移动事件，保证实时紧贴左右两侧跟随
        if self.appearance_picker_window.is_some() {
            subs.push(event::listen_with(|ev, _status, id| match ev {
                iced::Event::Window(window::Event::Moved(_)) => Some(Message::WindowMoved(id)),
                _ => None,
            }));
        }
        // 仅在拖拽歌曲或歌单排序时订阅全局鼠标移动与释放，避免平时每次鼠标点击/移动触发全树更新
        if self.dragging_track_id.is_some() || self.dragging_playlist_id.is_some() {
            subs.push(event::listen_with(|ev, _status, _id| match ev {
                iced::Event::Mouse(mouse::Event::CursorMoved { position }) => {
                    Some(Message::GlobalCursorMoved(position))
                }
                iced::Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) => {
                    Some(Message::GlobalMouseReleased)
                }
                _ => None,
            }));
        }
        // 仅在触摸拖拽排序或边缘横滑手势期间订阅全局触摸移动
        if self.dragging_track_id.is_some()
            || self.dragging_playlist_id.is_some()
            || self.touch_swipe.is_some()
        {
            subs.push(event::listen_with(|ev, _status, _id| match ev {
                iced::Event::Touch(touch::Event::FingerMoved {
                    id: finger,
                    position,
                }) => Some(Message::GlobalTouchMoved(finger, position)),
                _ => None,
            }));
        }
        if self.needs_animation_tick() {
            let interval = if self.panel_anim.is_animating()
                || self.search_anim.is_animating()
                || self.handle_fade.is_animating()
                || self.dragging_track_id.is_some()
            {
                Duration::from_millis(16)
            } else if self.lyric_anim_started.is_some()
                || self.next_confirm_anim.is_some()
                || self.compact_float_leave_at.is_some()
                || self.hovered_needs_marquee()
                || (self.state.is_playing && self.state.main_is_lyrics && !self.show_settings)
            {
                Duration::from_millis(50)
            } else {
                Duration::from_millis(120)
            };
            subs.push(iced::time::every(interval).map(Message::AnimationTick));
        }
        Subscription::batch(subs)
    }

    /// Iced 主题函数
    pub fn theme(&self, _window_id: window::Id) -> Theme {
        self.cached_iced_theme.clone()
    }
}

fn background_wake_stream() -> impl iced::futures::Stream<Item = Message> {
    iced::stream::channel(16, |mut output| async move {
        let notifier = win::background_wake_notifier();
        loop {
            notifier.notified().await;
            let _ = iced::futures::SinkExt::send(
                &mut output,
                Message::BackgroundEventsTick(Instant::now()),
            )
            .await;
        }
    })
}

fn ime_commit_stream() -> impl iced::futures::Stream<Item = Message> {
    iced::stream::channel(32, |mut output| async move {
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<String>();
        win::register_ime_sender(tx);
        while let Some(text) = rx.recv().await {
            let _ = iced::futures::SinkExt::send(&mut output, Message::ImeCommit(text)).await;
        }
    })
}
