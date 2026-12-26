use crate::models::{
    AppearanceSettings, EqPreset, EqSettings, LyricPosition, PendingDownload, PersistedState,
    Playlist, PluginsState, Track, WindowState,
};
use crate::services::file_ops::RenameResult;
use crate::services::scanner::path_id;
use crate::utils::equalizer::{
    clamp_gain, create_preset_id, find_preset_gains, is_preset_name_taken, normalize_eq_gains,
    normalize_eq_settings, BAND_FREQUENCIES, MAX_CUSTOM_PRESETS,
};
use crate::utils::lyrics::LyricLine;
use crate::utils::marquee::normalize_desktop_lyrics_font_size;
use crate::utils::playback::{
    get_next_index, get_prev_index, merge_scanned_tracks, next_random_usize, PlayMode,
};
use crate::utils::playlist::{
    add_track_id, create_playlist_id, is_playlist_name_taken, move_id, normalize_playlist_name,
    prune_track_ids, remove_track_id, replace_track_id, resolve_track_ids, FAVORITES_VIEW_ID,
};
use crate::utils::search::matches_title;
use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// 侧栏内容（5 态主界面布局状态机）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SideContent {
    None,
    Playlists,
    Songs,
}

/// 控制栏点击歌曲名进入全宽歌词前的布局快照
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LayoutSnapshot {
    pub main_is_lyrics: bool,
    pub side_content: SideContent,
    pub show_settings: bool,
}

/// 删除歌单 6 秒可撤销快照
#[derive(Debug, Clone)]
pub struct DeletedPlaylistRecord {
    pub playlist: Playlist,
    pub index: usize,
    pub was_active: bool,
    pub was_source: bool,
    pub expires_at: Instant,
}

/// 「添加到下一曲」待播放队列条目（记录曲目 ID 与登记时所在的浏览视图）
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NextUpItem {
    pub track_id: String,
    pub view_id: Option<String>,
}

/// 联网缓存曲目正式下载迁移结果（供调用方按需续播与落盘）
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PendingReplaceOutcome {
    pub old_id: String,
    pub new_id: String,
    pub old_path: String,
    pub new_path: String,
    pub title: String,
    /// 迁移的曲目是否正是当前播放曲
    pub is_current: bool,
}

/// 核心业务状态机（完全与 UI 渲染层解耦，便于单元测试全量覆盖）
pub struct PlayerState {
    // ---- 持久化状态 ----
    pub tracks: Vec<Track>,
    pub watched_folders: Vec<String>,
    pub lyric_folders: Vec<String>,
    pub current_path: Option<String>,
    pub current_index: Option<usize>,
    pub position: f64,
    pub duration: f64,
    pub volume: f32,
    pub mode: PlayMode,
    pub language: String,
    pub theme: String,
    pub close_behavior: String,
    pub accent_color: String,
    pub font_family: Option<String>,
    pub ui_font_scale: u32,
    pub playlists: Vec<Playlist>,
    pub favorite_track_ids: Vec<String>,
    pub active_playlist_id: Option<String>,
    pub playing_from_playlist_id: Option<String>,
    pub sidebar_collapsed: bool,
    pub eq: EqSettings,
    pub desktop_lyrics_enabled: bool,
    pub desktop_lyrics_font_size: u32,
    pub desktop_lyrics_position: Option<LyricPosition>,
    pub auto_check_updates: bool,
    pub shortcuts: crate::utils::shortcuts::ShortcutSettings,
    pub window_size: WindowState,
    pub appearance: AppearanceSettings,
    pub plugins: PluginsState,
    /// 联网缓存曲目待正式下载映射：曲目 ID -> pending 元信息
    pub pending_downloads: HashMap<String, PendingDownload>,

    // ---- 非持久化运行时状态 ----
    pub pre_mute_volume: f32,
    pub is_playing: bool,
    pub is_seeking: bool,
    pub is_loading: bool,
    pub needs_resume: bool,
    pub play_token: u64,
    pub search_query: String,
    pub next_up_queue: Vec<NextUpItem>,
    pub play_history: Vec<String>,
    pub main_is_lyrics: bool,
    pub side_content: SideContent,
    pub full_lyrics_snapshot: Option<LayoutSnapshot>,
    pub desktop_lyrics_unlocked: bool,
    pub lyric_index: HashMap<String, String>,
    pub lyric_index_dirty: bool,
    pub lyric_index_version: u64,
    pub current_lyrics: Vec<LyricLine>,
    pub lyrics_loaded: bool,
    pub deleted_playlist_undo: Option<DeletedPlaylistRecord>,
}

impl Default for PlayerState {
    fn default() -> Self {
        Self::from_persisted(PersistedState::default())
    }
}

impl PlayerState {
    pub fn from_persisted(p: PersistedState) -> Self {
        let valid_ids: HashSet<&str> = p.tracks.iter().map(|t| t.id.as_str()).collect();
        let playlists: Vec<Playlist> = p
            .playlists
            .into_iter()
            .map(|mut pl| {
                pl.track_ids = prune_track_ids(&pl.track_ids, &valid_ids);
                pl
            })
            .collect();
        let favorite_track_ids = prune_track_ids(&p.favorite_track_ids, &valid_ids);
        // 启动加载时同步 pending 映射：先建 O(1) ID -> path 索引，仅保留仍存在的曲目
        let path_by_id: HashMap<&str, &str> = p
            .tracks
            .iter()
            .map(|t| (t.id.as_str(), t.path.as_str()))
            .collect();
        let mut pending_downloads = p.pending_downloads;
        pending_downloads.retain(|id, pending| {
            let Some(&actual_path) = path_by_id.get(id.as_str()) else {
                return false;
            };
            pending.cache_path = actual_path.to_string();
            true
        });

        let is_valid_view = |id: &Option<String>| -> bool {
            match id.as_deref() {
                None => true,
                Some(FAVORITES_VIEW_ID) => true,
                Some(pid) => playlists.iter().any(|pl| pl.id == pid),
            }
        };

        let active_playlist_id = if is_valid_view(&p.active_playlist_id) {
            p.active_playlist_id
        } else {
            None
        };
        let playing_from_playlist_id = if is_valid_view(&p.playing_from_playlist_id) {
            p.playing_from_playlist_id
        } else {
            None
        };

        let current_index = p
            .current_path
            .as_deref()
            .and_then(|path| p.tracks.iter().position(|t| t.path == path));
        let (current_path, position, duration) = if let Some(idx) = current_index {
            (
                p.current_path,
                p.position.max(0.0),
                p.tracks.get(idx).map(|t| t.duration as f64).unwrap_or(0.0),
            )
        } else {
            (None, 0.0, 0.0)
        };
        let needs_resume = current_index.is_some() && position > 0.0;
        let side_content = if p.sidebar_collapsed {
            SideContent::None
        } else {
            SideContent::Playlists
        };

        let initial_volume = (p.volume as f32).clamp(0.0, 1.0);
        let mut shortcuts = p.shortcuts;
        shortcuts.normalize();

        let mut appearance = p.appearance;
        appearance.normalize();
        appearance.sync_builtin_presets();
        let mut state = Self {
            tracks: p.tracks,
            watched_folders: p.watched_folders,
            lyric_folders: p.lyric_folders,
            current_path,
            current_index,
            position,
            duration,
            volume: initial_volume,
            mode: PlayMode::from_str_code(&p.mode),
            language: if matches!(p.language.as_str(), "system" | "zh" | "en" | "ru") {
                p.language
            } else {
                "system".to_string()
            },
            theme: if matches!(p.theme.as_str(), "system" | "dark" | "light") {
                p.theme
            } else {
                "system".to_string()
            },
            close_behavior: if matches!(p.close_behavior.as_str(), "tray" | "exit") {
                p.close_behavior
            } else {
                "tray".to_string()
            },
            // 独立「主题色」入口已移除，内置默认方案固定使用默认紫（旧版残留 accentColor 不再生效）
            accent_color: "default".to_string(),
            font_family: p.font_family,
            ui_font_scale: crate::models::normalize_ui_font_scale(p.ui_font_scale),
            playlists,
            favorite_track_ids,
            active_playlist_id,
            playing_from_playlist_id,
            sidebar_collapsed: p.sidebar_collapsed,
            eq: normalize_eq_settings(&p.eq),
            desktop_lyrics_enabled: p.desktop_lyrics_enabled,
            desktop_lyrics_font_size: normalize_desktop_lyrics_font_size(
                p.desktop_lyrics_font_size,
            ),
            auto_check_updates: p.auto_check_updates,
            shortcuts,
            desktop_lyrics_position: p.desktop_lyrics_position,
            window_size: p.window.sanitized(),
            appearance,
            plugins: p.plugins,
            pending_downloads,

            pre_mute_volume: if initial_volume > 0.001 {
                initial_volume
            } else {
                0.7
            },
            is_playing: false,
            is_seeking: false,
            is_loading: false,
            needs_resume,
            play_token: 0,
            search_query: String::new(),
            next_up_queue: Vec::new(),
            play_history: Vec::new(),
            main_is_lyrics: false,
            side_content,
            full_lyrics_snapshot: None,
            desktop_lyrics_unlocked: false,
            lyric_index: HashMap::new(),
            lyric_index_dirty: true,
            lyric_index_version: 0,
            current_lyrics: Vec::new(),
            lyrics_loaded: true,
            deleted_playlist_undo: None,
        };
        state.prune_orphan_standalone_tracks();
        state
    }

    /// 构建落盘快照
    pub fn to_persisted(&self) -> PersistedState {
        // 仅持久化「全部歌曲」或仍被歌单/收藏/撤销快照/当前曲引用的独立曲目，避免外部临时播放文件残留进 state.json
        let mut refs: HashSet<&str> = HashSet::new();
        for pl in &self.playlists {
            for id in &pl.track_ids {
                refs.insert(id.as_str());
            }
        }
        for id in &self.favorite_track_ids {
            refs.insert(id.as_str());
        }
        if let Some(ref undo) = self.deleted_playlist_undo {
            for id in &undo.playlist.track_ids {
                refs.insert(id.as_str());
            }
        }
        if let Some(cur) = self.current_track() {
            refs.insert(cur.id.as_str());
        }
        let persisted_tracks: Vec<Track> = self
            .tracks
            .iter()
            .filter(|t| t.in_library || refs.contains(t.id.as_str()))
            .cloned()
            .collect();

        PersistedState {
            version: 1,
            tracks: persisted_tracks,
            watched_folders: self.watched_folders.clone(),
            current_path: self.current_path.clone(),
            position: self.position,
            volume: self.volume as f64,
            mode: self.mode.as_str().to_string(),
            language: self.language.clone(),
            theme: self.theme.clone(),
            close_behavior: self.close_behavior.clone(),
            accent_color: self.accent_color.clone(),
            font_family: self.font_family.clone(),
            ui_font_scale: crate::models::normalize_ui_font_scale(self.ui_font_scale),
            playlists: self.playlists.clone(),
            favorite_track_ids: self.favorite_track_ids.clone(),
            active_playlist_id: self.active_playlist_id.clone(),
            playing_from_playlist_id: self.playing_from_playlist_id.clone(),
            sidebar_collapsed: self.sidebar_collapsed,
            eq: normalize_eq_settings(&self.eq),
            lyric_folders: self.lyric_folders.clone(),
            desktop_lyrics_enabled: self.desktop_lyrics_enabled,
            desktop_lyrics_font_size: normalize_desktop_lyrics_font_size(
                self.desktop_lyrics_font_size,
            ),
            auto_check_updates: self.auto_check_updates,
            shortcuts: self.shortcuts.clone(),
            desktop_lyrics_position: self.desktop_lyrics_position,
            window: self.window_size,
            appearance: self.appearance.clone(),
            plugins: self.plugins.clone(),
            pending_downloads: self.pending_downloads.clone(),
        }
    }

    pub fn current_track(&self) -> Option<&Track> {
        self.current_index.and_then(|i| self.tracks.get(i))
    }

    pub fn is_favorites_view(&self) -> bool {
        self.active_playlist_id.as_deref() == Some(FAVORITES_VIEW_ID)
    }

    /// 「全部歌曲」主曲库数量（不含歌单独立导入与外部双击临时播放曲目）
    pub fn library_track_count(&self) -> usize {
        self.tracks.iter().filter(|t| t.in_library).count()
    }

    pub fn search_visible(&self) -> bool {
        !self.main_is_lyrics || self.side_content == SideContent::Songs
    }

    /// 唯一视图序列解析入口（全部歌曲 / 收藏 / 指定歌单；歌单已删则回退全部歌曲）
    pub fn tracks_for_view(&self, view_id: Option<&str>) -> Vec<Track> {
        match view_id {
            None => self
                .tracks
                .iter()
                .filter(|t| t.in_library)
                .cloned()
                .collect(),
            Some(FAVORITES_VIEW_ID) => resolve_track_ids(&self.favorite_track_ids, &self.tracks),
            Some(pid) => match self.playlists.iter().find(|p| p.id == pid) {
                Some(pl) => resolve_track_ids(&pl.track_ids, &self.tracks),
                None => self
                    .tracks
                    .iter()
                    .filter(|t| t.in_library)
                    .cloned()
                    .collect(),
            },
        }
    }

    /// 当前浏览视图的歌曲序列（仅用于展示与搜索）
    pub fn view_tracks(&self) -> Vec<Track> {
        self.tracks_for_view(self.active_playlist_id.as_deref())
    }

    /// 当前播放队列（严格锁定在 playing_from_playlist_id，不随浏览视图变化）
    pub fn queue_tracks(&self) -> Vec<Track> {
        self.tracks_for_view(self.playing_from_playlist_id.as_deref())
    }

    /// 当前浏览视图经三路搜索过滤后的列表（单次查询只构造一次 TitleMatcher）
    pub fn filtered_tracks(&self) -> Vec<Track> {
        let view = self.view_tracks();
        let matcher = crate::utils::search::TitleMatcher::new(&self.search_query);
        if matcher.is_empty() {
            return view;
        }
        view.into_iter()
            .filter(|t| matcher.matches(&t.title))
            .collect()
    }

    /// 准备起播 tracks[index]；返回目标曲目路径
    pub fn prepare_play_at(
        &mut self,
        index: usize,
        record_history: bool,
        keep_source: bool,
    ) -> Option<String> {
        let target = self.tracks.get(index)?.clone();
        if record_history {
            if let Some(prev) = self.current_track() {
                if prev.id != target.id {
                    self.play_history.push(prev.id.clone());
                    if self.play_history.len() > 100 {
                        self.play_history.remove(0);
                    }
                }
            }
        }
        self.current_index = Some(index);
        self.current_path = Some(target.path.clone());
        if !keep_source {
            self.playing_from_playlist_id = self.active_playlist_id.clone();
            self.next_up_queue.clear();
        }
        self.position = 0.0;
        self.needs_resume = false;
        self.duration = target.duration as f64;
        self.play_token = self.play_token.wrapping_add(1);
        self.prune_orphan_standalone_tracks();
        Some(target.path)
    }

    /// 双击侧栏视图：切换浏览视图并返回该视图应起播的曲目全局索引（空视图只切视图返回 None）
    pub fn prepare_play_view(&mut self, view_id: Option<&str>) -> Option<usize> {
        if let Some(id) = view_id {
            if id != FAVORITES_VIEW_ID && !self.playlists.iter().any(|p| p.id == id) {
                return None;
            }
        }
        self.active_playlist_id = view_id.map(str::to_string);
        let queue = self.tracks_for_view(view_id);
        if queue.is_empty() {
            return None;
        }
        let pos = if self.mode == PlayMode::Shuffle && queue.len() > 1 {
            next_random_usize(queue.len())
        } else {
            0
        };
        let target_id = &queue[pos].id;
        self.tracks.iter().position(|t| &t.id == target_id)
    }

    /// 「添加到下一曲」延迟登记：按先入后出（LIFO）插入待播放队列队首（最新添加的最先播放，去重并置顶），不改原列表顺序与播放来源
    pub fn play_next_track(&mut self, track_id: &str) {
        if let Some(pos) = self
            .next_up_queue
            .iter()
            .position(|item| item.track_id == track_id)
        {
            self.next_up_queue.remove(pos);
        }
        self.next_up_queue.insert(
            0,
            NextUpItem {
                track_id: track_id.to_string(),
                view_id: self.active_playlist_id.clone(),
            },
        );
    }

    /// 从待播放队列移除指定索引项
    pub fn remove_next_up_at(&mut self, queue_idx: usize) {
        if queue_idx < self.next_up_queue.len() {
            self.next_up_queue.remove(queue_idx);
            self.prune_orphan_standalone_tracks();
        }
    }

    /// 清空全部待播放队列
    pub fn clear_next_up(&mut self) {
        self.next_up_queue.clear();
        self.prune_orphan_standalone_tracks();
    }

    /// 消费并取出待播放队列中指定索引项对应的全局曲目索引（同步更新播放来源视图）
    pub fn take_next_up_at(&mut self, queue_idx: usize) -> Option<usize> {
        if queue_idx >= self.next_up_queue.len() {
            return None;
        }
        let item = self.next_up_queue.remove(queue_idx);
        self.activate_next_up_item(item)
    }

    fn activate_next_up_item(&mut self, item: NextUpItem) -> Option<usize> {
        let pending_idx = self.tracks.iter().position(|t| t.id == item.track_id)?;
        let effective_view = match item.view_id.as_deref() {
            None => None,
            Some(FAVORITES_VIEW_ID) => Some(FAVORITES_VIEW_ID.to_string()),
            Some(pid) if self.playlists.iter().any(|p| p.id == pid) => Some(pid.to_string()),
            Some(_) => None,
        };
        self.playing_from_playlist_id = effective_view;
        Some(pending_idx)
    }

    /// 自动播完时计算并消费下一曲目标索引（含延迟 next_up 优先判定，单曲循环重播当前曲）
    pub fn resolve_next_track(&mut self) -> Option<usize> {
        self.resolve_next_track_inner(false)
    }

    /// 手动点击「下一首」时计算并消费目标索引（含延迟 next_up 优先判定，单曲循环下也切到下一首）
    pub fn resolve_next_track_manual(&mut self) -> Option<usize> {
        self.resolve_next_track_inner(true)
    }

    fn resolve_next_track_inner(&mut self, manual: bool) -> Option<usize> {
        while !self.next_up_queue.is_empty() {
            let item = self.next_up_queue.remove(0);
            if let Some(pending_idx) = self.activate_next_up_item(item) {
                return Some(pending_idx);
            }
        }

        // 外部双击打开的临时音频不在任何队列中时，单曲循环仍应正确重播当前曲
        if !manual && self.mode == PlayMode::LoopOne && self.current_index.is_some() {
            return self.current_index;
        }

        let queue = self.queue_tracks();
        if queue.is_empty() {
            return None;
        }
        let current_pos = self
            .current_track()
            .and_then(|cur| queue.iter().position(|t| t.id == cur.id))
            .map(|i| i as isize)
            .unwrap_or(-1);
        let effective_mode = if manual && self.mode == PlayMode::LoopOne {
            PlayMode::LoopAll
        } else {
            self.mode
        };
        let pos = get_next_index(effective_mode, current_pos, queue.len())?;
        let target_id = &queue[pos].id;
        self.tracks.iter().position(|t| &t.id == target_id)
    }

    /// 计算上一曲目标索引（取消未生效 next_up；随机模式仅在历史命中队列时弹出）
    pub fn resolve_prev_track(&mut self) -> Option<usize> {
        self.next_up_queue.clear();
        self.prune_orphan_standalone_tracks();
        let queue = self.queue_tracks();
        if self.mode == PlayMode::Shuffle {
            for i in (0..self.play_history.len()).rev() {
                let hist_id = &self.play_history[i];
                if !queue.iter().any(|t| &t.id == hist_id) {
                    continue;
                }
                if let Some(global_idx) = self.tracks.iter().position(|t| &t.id == hist_id) {
                    self.play_history.remove(i);
                    return Some(global_idx);
                }
            }
        }
        if queue.is_empty() {
            return None;
        }
        let current_pos = self
            .current_track()
            .and_then(|cur| queue.iter().position(|t| t.id == cur.id))
            .map(|i| i as isize)
            .unwrap_or(-1);
        let pos = get_prev_index(current_pos, queue.len())?;
        let target_id = &queue[pos].id;
        self.tracks.iter().position(|t| &t.id == target_id)
    }

    /// 定位当前曲目所属视图：仅认 playing_from_playlist_id，绝不反查歌单
    pub fn playlist_for_current_track(&self) -> Option<String> {
        match self.playing_from_playlist_id.as_deref() {
            None => None,
            Some(FAVORITES_VIEW_ID) => Some(FAVORITES_VIEW_ID.to_string()),
            Some(pid) => self
                .playlists
                .iter()
                .find(|p| p.id == pid)
                .map(|p| p.id.clone()),
        }
    }

    /// 显式定位按钮：无条件切回来源视图并清空搜索词
    pub fn switch_to_track_source(&mut self) {
        self.active_playlist_id = self.playlist_for_current_track();
        self.search_query.clear();
    }

    /// 插件显式导入定位（`library.import_file` 的 `reveal=true`）：切回「全部歌曲」并清空搜索词。
    /// 不改变当前播放曲目与播放来源，仅用于后续显式起播前重置浏览视图。
    pub fn switch_to_all_songs_for_reveal(&mut self) {
        self.active_playlist_id = None;
        self.search_query.clear();
    }

    /// 清理既不在「全部歌曲」主曲库、也未被歌单/收藏/撤销快照/下一曲/当前曲引用的孤儿独立曲目
    pub fn prune_orphan_standalone_tracks(&mut self) {
        // 全库均为常规曲库条目时直接 O(N) 快路径返回，零 HashSet 分配
        if self.tracks.iter().all(|t| t.in_library) {
            return;
        }
        let mut referenced: HashSet<String> = HashSet::new();
        for pl in &self.playlists {
            for id in &pl.track_ids {
                referenced.insert(id.clone());
            }
        }
        for id in &self.favorite_track_ids {
            referenced.insert(id.clone());
        }
        if let Some(ref undo) = self.deleted_playlist_undo {
            for id in &undo.playlist.track_ids {
                referenced.insert(id.clone());
            }
        }
        for item in &self.next_up_queue {
            referenced.insert(item.track_id.clone());
        }
        if let Some(cur) = self.current_track() {
            referenced.insert(cur.id.clone());
        }

        let path_before = self.current_path.clone();
        let id_before = self.current_track().map(|t| t.id.clone());
        let mut removed_ids: HashSet<String> = HashSet::new();

        self.tracks.retain(|t| {
            let keep = t.in_library || referenced.contains(&t.id);
            if !keep {
                removed_ids.insert(t.id.clone());
            }
            keep
        });

        if !removed_ids.is_empty() {
            self.play_history.retain(|id| !removed_ids.contains(id));
            self.pending_downloads
                .retain(|id, _| !removed_ids.contains(id));
            self.relocate_current(path_before.as_deref(), id_before.as_deref());
        }
    }

    /// 将用户从磁盘多选的独立音频加入指定歌单（不加入「全部歌曲」；同路径已存在时自动复用引用）
    pub fn add_standalone_tracks_to_playlist(
        &mut self,
        playlist_id: &str,
        incoming: Vec<Track>,
    ) -> usize {
        let Some(pl_idx) = self.playlists.iter().position(|p| p.id == playlist_id) else {
            return 0;
        };
        let mut index_by_path: HashMap<String, usize> = self
            .tracks
            .iter()
            .enumerate()
            .map(|(i, t)| (t.path.to_ascii_lowercase(), i))
            .collect();
        let mut in_playlist: HashSet<String> =
            self.playlists[pl_idx].track_ids.iter().cloned().collect();
        let mut added = 0usize;
        for mut item in incoming {
            let key = item.path.to_ascii_lowercase();
            let target_id = if let Some(&idx) = index_by_path.get(&key) {
                let existing = &mut self.tracks[idx];
                if existing.duration == 0 && item.duration > 0 {
                    existing.duration = item.duration;
                }
                existing.id.clone()
            } else {
                item.in_library = false;
                let id = item.id.clone();
                let new_idx = self.tracks.len();
                self.tracks.push(item);
                index_by_path.insert(key, new_idx);
                id
            };
            if in_playlist.insert(target_id.clone()) {
                self.playlists[pl_idx].track_ids.push(target_id);
                added += 1;
            }
        }
        added
    }

    /// 合并扫描结果并统计真正新增路径数，重定位 current_index
    pub fn merge_imported_tracks(&mut self, folders: &[String], scanned: Vec<Track>) -> usize {
        let before_paths: HashSet<String> = self
            .tracks
            .iter()
            .filter(|t| t.in_library)
            .map(|t| t.path.to_lowercase())
            .collect();
        let path_before = self.current_path.clone();
        let id_before = self.current_track().map(|t| t.id.clone());

        let added_unique: HashSet<String> = scanned
            .iter()
            .filter(|t| t.in_library)
            .map(|t| t.path.to_lowercase())
            .filter(|p| !before_paths.contains(p))
            .collect();
        let added_count = added_unique.len();

        merge_scanned_tracks(&mut self.tracks, scanned);
        self.relocate_current(path_before.as_deref(), id_before.as_deref());

        let norm_folder = |s: &str| {
            s.replace('/', "\\")
                .trim_end_matches('\\')
                .to_ascii_lowercase()
        };
        for folder in folders {
            let nf = norm_folder(folder);
            if !self.watched_folders.iter().any(|f| norm_folder(f) == nf) {
                self.watched_folders.push(folder.clone());
            }
        }
        self.lyric_index_dirty = true;
        self.lyric_index_version = self.lyric_index_version.wrapping_add(1);
        added_count
    }

    fn relocate_current(&mut self, path_before: Option<&str>, id_before: Option<&str>) {
        let Some(p) = path_before else {
            self.current_index = None;
            return;
        };
        let mut idx = self.tracks.iter().position(|t| t.path == p);
        if idx.is_none() {
            if let Some(id) = id_before {
                idx = self.tracks.iter().position(|t| t.id == id);
            }
        }
        self.current_index = idx;
        if let Some(i) = idx {
            self.current_path = Some(self.tracks[i].path.clone());
        }
    }

    /// 根据磁盘存在性掩码清理失效文件及其全量引用；
    /// 返回 (被清理条数, 当 auto_play_next=true 且当前曲失效时应续播的全局索引)
    pub fn apply_missing_files_mask(
        &mut self,
        exists: &[bool],
        auto_play_next: bool,
    ) -> (usize, Option<usize>) {
        if self.tracks.is_empty() || exists.len() != self.tracks.len() {
            return (0, None);
        }
        let mut removed_ids = HashSet::new();
        let mut valid_tracks = Vec::with_capacity(self.tracks.len());
        let current_id = self.current_track().map(|t| t.id.clone());
        let old_current_idx = self.current_index.unwrap_or(0);

        for (track, &ok) in self.tracks.iter().zip(exists.iter()) {
            if ok {
                valid_tracks.push(track.clone());
            } else {
                removed_ids.insert(track.id.clone());
            }
        }

        let removed = removed_ids.len();
        if removed == 0 {
            return (0, None);
        }

        let was_current_removed = current_id
            .as_ref()
            .map(|id| removed_ids.contains(id))
            .unwrap_or(false);

        self.tracks = valid_tracks;
        let valid_ids: HashSet<&str> = self.tracks.iter().map(|t| t.id.as_str()).collect();
        self.pending_downloads
            .retain(|id, _| valid_ids.contains(id.as_str()));
        for pl in &mut self.playlists {
            pl.track_ids = prune_track_ids(&pl.track_ids, &valid_ids);
        }
        self.favorite_track_ids = prune_track_ids(&self.favorite_track_ids, &valid_ids);
        self.play_history
            .retain(|id| valid_ids.contains(id.as_str()));
        self.next_up_queue
            .retain(|item| !removed_ids.contains(&item.track_id));

        if was_current_removed && auto_play_next {
            let queue = self.queue_tracks();
            if let Some(target) = queue.first() {
                if let Some(next_idx) = self.tracks.iter().position(|t| t.id == target.id) {
                    self.current_index = Some(next_idx);
                    self.current_path = Some(self.tracks[next_idx].path.clone());
                    self.position = 0.0;
                    self.duration = self.tracks[next_idx].duration as f64;
                    return (removed, Some(next_idx));
                }
            }
            if old_current_idx < self.tracks.len() && self.tracks[old_current_idx].in_library {
                self.current_index = Some(old_current_idx);
                self.current_path = Some(self.tracks[old_current_idx].path.clone());
                self.position = 0.0;
                self.duration = self.tracks[old_current_idx].duration as f64;
                return (removed, Some(old_current_idx));
            }
            self.is_playing = false;
            self.current_index = None;
            self.current_path = None;
            self.position = 0.0;
            self.duration = 0.0;
            return (removed, None);
        }

        self.current_index = self
            .current_path
            .as_deref()
            .and_then(|p| self.tracks.iter().position(|t| t.path == p));
        if self.current_index.is_none() {
            self.current_path = None;
            self.is_playing = false;
            self.position = 0.0;
            self.duration = 0.0;
        }
        (removed, None)
    }

    /// 应用磁盘重命名结果：保持原序、清除同名幽灵条目、迁移全量引用并判断当前曲是否需无缝重载
    /// 返回 is_current（若为 true 且原在播放，调用方应以新路径在原 position 无缝重载音频）
    pub fn apply_rename_result(&mut self, old_id: &str, result: RenameResult) -> bool {
        self.apply_track_path_change(old_id, result, true, true)
    }

    /// 同步 pending 缓存曲目的路径变更（保留 pending 标记且不清空搜索词）
    pub fn apply_pending_cache_sync(&mut self, old_id: &str, result: RenameResult) -> bool {
        self.apply_track_path_change(old_id, result, false, true)
    }

    /// 联网缓存曲目正式下载迁移：按缓存路径定位 pending 曲目并迁移到正式路径，
    /// 保持列表顺序与全部引用、清除 pending 标记；不清搜索词（与普通文件重命名区分）。
    /// 找不到对应曲目时返回 None（由调用方安全回退），不会删除任何其他曲目。
    pub fn apply_pending_replace(
        &mut self,
        plugin_id: &str,
        cache_path: &str,
        new_path: &str,
    ) -> Option<PendingReplaceOutcome> {
        let cache_trimmed = cache_path.trim();
        if cache_trimmed.is_empty() {
            return None;
        }
        let old_id = self
            .pending_downloads
            .iter()
            .find(|(tid, pd)| {
                pd.plugin_id == plugin_id
                    && pd.cache_path.eq_ignore_ascii_case(cache_trimmed)
                    && self.tracks.iter().any(|t| &t.id == *tid)
            })
            .map(|(tid, _)| tid.clone());
        let Some(old_id) = old_id else {
            // 无对应曲目：仅清理本插件已失效的 pending 记录（不触碰曲库）
            self.pending_downloads.retain(|_, pd| {
                !(pd.plugin_id == plugin_id && pd.cache_path.eq_ignore_ascii_case(cache_trimmed))
            });
            return None;
        };
        let old_path = self
            .tracks
            .iter()
            .find(|t| t.id == old_id)
            .map(|t| t.path.clone())?;
        let title = Path::new(new_path)
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("未知歌曲")
            .to_string();
        let new_id = path_id(new_path);
        let result = RenameResult {
            path: new_path.to_string(),
            title: title.clone(),
            id: new_id.clone(),
        };
        let is_current = self.apply_track_path_change(&old_id, result, false, false);
        Some(PendingReplaceOutcome {
            old_id,
            new_id,
            old_path,
            new_path: new_path.to_string(),
            title,
            is_current,
        })
    }

    /// 路径迁移公共实现：`clear_search_on_title_miss` 控制搜索词是否按普通重命名规则清理；
    /// `keep_pending` 为 true 时 pending 标记随曲目迁移，为 false 时迁移/清除 pending 标记。
    fn apply_track_path_change(
        &mut self,
        old_id: &str,
        result: RenameResult,
        clear_search_on_title_miss: bool,
        keep_pending: bool,
    ) -> bool {
        let Some(pos) = self.tracks.iter().position(|t| t.id == old_id) else {
            return false;
        };
        let old_path = self.tracks[pos].path.clone();
        let new_id = result.id.clone();
        let pending_entry = if keep_pending {
            self.pending_downloads.remove(old_id)
        } else {
            self.pending_downloads.remove(old_id);
            None
        };

        self.tracks[pos].path = result.path.clone();
        self.tracks[pos].title = result.title.clone();

        if new_id == old_id {
            if let Some(mut pending) = pending_entry {
                pending.cache_path = result.path.clone();
                self.pending_downloads.insert(old_id.to_string(), pending);
            }
            if self.current_path.as_deref() == Some(old_path.as_str()) {
                self.current_path = Some(result.path);
            }
            return false;
        }

        // 记录改名前当前曲引用，随后清除除目标条目外与新 path / 新 id 冲突的「幽灵条目」
        let current_was_pos = self.current_index == Some(pos);
        let current_before_id = self.current_track().map(|t| t.id.clone());

        let mut new_tracks = Vec::with_capacity(self.tracks.len());
        let mut target_idx_after = 0usize;
        let mut ghost_ids: Vec<String> = Vec::new();
        for (i, mut t) in self.tracks.drain(..).enumerate() {
            if i == pos {
                t.id = new_id.clone();
                target_idx_after = new_tracks.len();
                new_tracks.push(t);
            } else if t.id != new_id && !t.path.eq_ignore_ascii_case(&result.path) {
                new_tracks.push(t);
            } else {
                ghost_ids.push(t.id);
            }
        }
        self.tracks = new_tracks;
        for ghost_id in &ghost_ids {
            self.pending_downloads.remove(ghost_id);
            if ghost_id != &new_id {
                for pl in &mut self.playlists {
                    remove_track_id(&mut pl.track_ids, ghost_id);
                }
                remove_track_id(&mut self.favorite_track_ids, ghost_id);
                self.play_history.retain(|h| h != ghost_id);
                self.next_up_queue.retain(|item| &item.track_id != ghost_id);
            }
        }

        if current_was_pos {
            self.current_index = Some(target_idx_after);
        } else if let Some(cid) = current_before_id {
            // 若当前曲本身是刚被清除的幽灵（cid == new_id 或位于 ghost_ids），自动指向新改名曲
            self.current_index = self
                .tracks
                .iter()
                .position(|t| t.id == cid)
                .or(Some(target_idx_after));
        }

        let is_current = self.current_index == Some(target_idx_after);

        for pl in &mut self.playlists {
            replace_track_id(&mut pl.track_ids, old_id, &new_id);
        }
        replace_track_id(&mut self.favorite_track_ids, old_id, &new_id);
        replace_track_id(&mut self.play_history, old_id, &new_id);
        let mut seen_next = HashSet::with_capacity(self.next_up_queue.len());
        self.next_up_queue.retain_mut(|item| {
            if item.track_id == old_id {
                item.track_id = new_id.clone();
            }
            seen_next.insert(item.track_id.clone())
        });
        if let Some(ref mut undo) = self.deleted_playlist_undo {
            replace_track_id(&mut undo.playlist.track_ids, old_id, &new_id);
            for ghost_id in &ghost_ids {
                if ghost_id != &new_id {
                    remove_track_id(&mut undo.playlist.track_ids, ghost_id);
                }
            }
        }
        if is_current || self.current_path.as_deref() == Some(old_path.as_str()) {
            self.current_path = Some(result.path.clone());
        }

        // pending 映射：保留时迁移到新 id（路径随新文件更新），不保留时清除旧/新 key
        self.pending_downloads.remove(&new_id);
        if let Some(mut pending) = pending_entry {
            pending.cache_path = result.path.clone();
            self.pending_downloads.insert(new_id.clone(), pending);
        }

        if clear_search_on_title_miss
            && !self.search_query.is_empty()
            && !matches_title(&result.title, &self.search_query)
        {
            self.search_query.clear();
        }
        is_current
    }

    /// 从全库删除歌曲本体并同步清理歌单/收藏/历史/下一曲引用；
    /// 若删除的是当前曲且库未空，返回应兜底播放的全局索引
    pub fn remove_track(&mut self, id: &str) -> Option<usize> {
        let idx = self.tracks.iter().position(|t| t.id == id)?;
        self.pending_downloads.remove(id);
        for pl in &mut self.playlists {
            remove_track_id(&mut pl.track_ids, id);
        }
        remove_track_id(&mut self.favorite_track_ids, id);
        self.play_history.retain(|h| h != id);
        self.next_up_queue.retain(|item| item.track_id != id);
        let was_current = self.current_index == Some(idx);
        self.tracks.remove(idx);

        if was_current {
            let queue = self.queue_tracks();
            if let Some(target) = queue.first() {
                if let Some(next_idx) = self.tracks.iter().position(|t| t.id == target.id) {
                    self.current_index = Some(next_idx);
                    self.current_path = Some(self.tracks[next_idx].path.clone());
                    self.position = 0.0;
                    self.duration = self.tracks[next_idx].duration as f64;
                    return Some(next_idx);
                }
            }
            self.is_playing = false;
            self.current_index = None;
            self.current_path = None;
            self.position = 0.0;
            self.duration = 0.0;
            None
        } else {
            if let Some(cur) = self.current_index {
                if idx < cur {
                    self.current_index = Some(cur - 1);
                }
            }
            None
        }
    }

    /// 移除监控文件夹并清理其下歌曲及全部引用；返回当前曲是否被删除（需停止音频）
    pub fn remove_folder(&mut self, folder: &str) -> bool {
        let norm_dir = |s: &str| {
            format!(
                "{}\\",
                s.replace('/', "\\")
                    .trim_end_matches('\\')
                    .to_ascii_lowercase()
            )
        };
        let target_prefix = norm_dir(folder);
        self.watched_folders
            .retain(|f| norm_dir(f) != target_prefix);
        let remaining_prefixes: Vec<String> =
            self.watched_folders.iter().map(|f| norm_dir(f)).collect();
        let should_remove = |t: &Track| {
            if !t.in_library {
                return false;
            }
            let p_norm = t.path.replace('/', "\\").to_ascii_lowercase();
            p_norm.starts_with(&target_prefix)
                && !remaining_prefixes.iter().any(|rp| p_norm.starts_with(rp))
        };
        let removed_ids: HashSet<String> = self
            .tracks
            .iter()
            .filter(|t| should_remove(t))
            .map(|t| t.id.clone())
            .collect();
        let current_before = self.current_track().map(|t| t.id.clone());

        self.tracks.retain(|t| !should_remove(t));
        let valid_ids: HashSet<&str> = self.tracks.iter().map(|t| t.id.as_str()).collect();
        self.pending_downloads
            .retain(|id, _| valid_ids.contains(id.as_str()));
        for pl in &mut self.playlists {
            pl.track_ids = prune_track_ids(&pl.track_ids, &valid_ids);
        }
        self.favorite_track_ids = prune_track_ids(&self.favorite_track_ids, &valid_ids);
        self.play_history.retain(|id| !removed_ids.contains(id));
        self.next_up_queue
            .retain(|item| !removed_ids.contains(&item.track_id));
        self.lyric_index_dirty = true;
        self.lyric_index_version = self.lyric_index_version.wrapping_add(1);

        self.current_index = self
            .current_path
            .as_deref()
            .and_then(|p| self.tracks.iter().position(|t| t.path == p));

        let current_removed = current_before
            .as_ref()
            .map(|id| removed_ids.contains(id))
            .unwrap_or(false);
        if current_removed {
            self.is_playing = false;
            self.current_index = None;
            self.current_path = None;
            self.position = 0.0;
            self.duration = 0.0;
        }
        current_removed
    }

    pub fn clear_tracks(&mut self) {
        self.is_playing = false;
        self.next_up_queue.clear();
        self.play_history.clear();
        self.tracks.clear();
        self.pending_downloads.clear();
        for pl in &mut self.playlists {
            pl.track_ids.clear();
        }
        self.favorite_track_ids.clear();
        self.current_index = None;
        self.current_path = None;
        self.position = 0.0;
        self.duration = 0.0;
        self.playing_from_playlist_id = None;
    }

    /// 拖拽排序（按 id 移动，搜索过滤时绝不错位）
    /// 拖拽调整自定义歌单顺序：将 `from_id` 移动到目标槽位 `target_slot`（0..=playlists.len()）
    pub fn move_playlist_to_index(&mut self, from_id: &str, target_slot: usize) -> bool {
        let Some(from) = self.playlists.iter().position(|p| p.id == from_id) else {
            return false;
        };
        let slot = target_slot.min(self.playlists.len());
        let dest = if slot > from { slot - 1 } else { slot };
        if dest == from {
            return false;
        }
        let item = self.playlists.remove(from);
        self.playlists.insert(dest, item);
        true
    }

    pub fn move_track_to_id(&mut self, from_id: &str, to_id: &str) -> bool {
        if self.is_favorites_view() {
            return move_id(&mut self.favorite_track_ids, from_id, to_id);
        }
        if let Some(pid) = self.active_playlist_id.as_deref() {
            if let Some(pl) = self.playlists.iter_mut().find(|p| p.id == pid) {
                return move_id(&mut pl.track_ids, from_id, to_id);
            }
        }
        let from = match self.tracks.iter().position(|t| t.id == from_id) {
            Some(i) => i,
            None => return false,
        };
        let to = match self.tracks.iter().position(|t| t.id == to_id) {
            Some(i) => i,
            None => return false,
        };
        if from == to {
            return false;
        }
        let current_id = self.current_track().map(|t| t.id.clone());
        let item = self.tracks.remove(from);
        self.tracks.insert(to, item);
        self.current_index = current_id
            .as_deref()
            .and_then(|cid| self.tracks.iter().position(|t| t.id == cid));
        true
    }

    // ---- 歌单与收藏操作 ----

    pub fn create_playlist(&mut self, raw_name: &str) -> Option<Playlist> {
        let name = normalize_playlist_name(raw_name);
        if name.is_empty() || is_playlist_name_taken(&self.playlists, &name, None) {
            return None;
        }
        let created_at = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_millis() as u64)
            .unwrap_or(0);
        let pl = Playlist {
            id: create_playlist_id(),
            name,
            track_ids: Vec::new(),
            created_at,
        };
        self.playlists.push(pl.clone());
        Some(pl)
    }

    pub fn rename_playlist(&mut self, id: &str, raw_name: &str) -> bool {
        let name = normalize_playlist_name(raw_name);
        if name.is_empty() || is_playlist_name_taken(&self.playlists, &name, Some(id)) {
            return false;
        }
        if let Some(pl) = self.playlists.iter_mut().find(|p| p.id == id) {
            pl.name = name;
            return true;
        }
        false
    }

    /// 删除歌单并记录 6 秒撤销快照（含 active 与 playing_from 状态）
    pub fn delete_playlist_with_undo(&mut self, id: &str) -> bool {
        let Some(index) = self.playlists.iter().position(|p| p.id == id) else {
            return false;
        };
        if self.deleted_playlist_undo.is_some() {
            self.deleted_playlist_undo = None;
            self.prune_orphan_standalone_tracks();
        }
        let snapshot = self.playlists.remove(index);
        let was_active = self.active_playlist_id.as_deref() == Some(id);
        let was_source = self.playing_from_playlist_id.as_deref() == Some(id);
        if was_active {
            self.active_playlist_id = None;
        }
        if was_source {
            self.playing_from_playlist_id = None;
        }
        self.deleted_playlist_undo = Some(DeletedPlaylistRecord {
            playlist: snapshot,
            index,
            was_active,
            was_source,
            expires_at: Instant::now() + Duration::from_secs(6),
        });
        true
    }

    /// 6 秒内撤销删除歌单：原位置、原曲序、原激活态与原播放来源一并恢复
    pub fn undo_delete_playlist(&mut self) -> bool {
        let Some(rec) = self.deleted_playlist_undo.take() else {
            return false;
        };
        if self.playlists.iter().any(|p| p.id == rec.playlist.id) {
            return false;
        }
        let at = rec.index.min(self.playlists.len());
        let id = rec.playlist.id.clone();
        self.playlists.insert(at, rec.playlist);
        if rec.was_active {
            self.active_playlist_id = Some(id.clone());
        }
        if rec.was_source {
            self.playing_from_playlist_id = Some(id);
        }
        true
    }

    pub fn add_to_playlist(&mut self, playlist_id: &str, track_id: &str) -> bool {
        if let Some(pl) = self.playlists.iter_mut().find(|p| p.id == playlist_id) {
            add_track_id(&mut pl.track_ids, track_id)
        } else {
            false
        }
    }

    pub fn remove_from_playlist(&mut self, playlist_id: &str, track_id: &str) -> bool {
        let removed = if let Some(pl) = self.playlists.iter_mut().find(|p| p.id == playlist_id) {
            remove_track_id(&mut pl.track_ids, track_id)
        } else {
            false
        };
        if removed {
            self.prune_orphan_standalone_tracks();
        }
        removed
    }

    /// 歌单菜单 Toggle：已加入则移出，未加入则加入；返回操作后是否仍在歌单内
    pub fn toggle_playlist_track(&mut self, playlist_id: &str, track_id: &str) -> bool {
        let Some(pl) = self.playlists.iter_mut().find(|p| p.id == playlist_id) else {
            return false;
        };
        if pl.track_ids.iter().any(|id| id == track_id) {
            remove_track_id(&mut pl.track_ids, track_id);
            self.prune_orphan_standalone_tracks();
            false
        } else {
            add_track_id(&mut pl.track_ids, track_id);
            true
        }
    }

    pub fn is_favorite(&self, track_id: &str) -> bool {
        self.favorite_track_ids.iter().any(|id| id == track_id)
    }

    pub fn toggle_favorite(&mut self, track_id: &str) -> bool {
        if add_track_id(&mut self.favorite_track_ids, track_id) {
            true
        } else {
            remove_track_id(&mut self.favorite_track_ids, track_id);
            self.prune_orphan_standalone_tracks();
            false
        }
    }

    // ---- 5 态面板布局与控制栏点击占满歌词 ----

    pub fn enter_lyrics(&mut self) {
        self.main_is_lyrics = true;
        self.side_content = SideContent::Songs;
        self.clear_full_lyrics_snapshot();
    }

    pub fn toggle_main_sidebar(&mut self) {
        if !self.main_is_lyrics {
            if self.side_content == SideContent::None {
                self.side_content = SideContent::Playlists;
                self.sidebar_collapsed = false;
            }
        } else {
            match self.side_content {
                SideContent::None => self.side_content = SideContent::Songs,
                SideContent::Songs => {
                    self.main_is_lyrics = false;
                    self.side_content = SideContent::None;
                }
                SideContent::Playlists => {
                    self.main_is_lyrics = false;
                    self.sidebar_collapsed = false;
                }
            }
        }
        self.clear_full_lyrics_snapshot();
    }

    pub fn collapse_sidebar(&mut self) {
        match self.side_content {
            SideContent::Songs => self.side_content = SideContent::None,
            SideContent::Playlists => {
                if self.main_is_lyrics {
                    self.side_content = SideContent::Songs;
                } else {
                    self.side_content = SideContent::None;
                    self.sidebar_collapsed = true;
                }
            }
            SideContent::None => {}
        }
        self.clear_full_lyrics_snapshot();
    }

    pub fn expand_playlists_over_songs(&mut self) {
        if self.side_content == SideContent::Songs {
            self.side_content = SideContent::Playlists;
        }
        self.clear_full_lyrics_snapshot();
    }

    /// 控制栏曲目点击：严格按「当前是否正处于状态 3（非设置页）」判断进入或恢复
    /// 返回更新后的 show_settings
    pub fn toggle_full_lyrics(&mut self, show_settings: bool) -> bool {
        if self.main_is_lyrics && self.side_content == SideContent::None && !show_settings {
            let prev = self.full_lyrics_snapshot.take();
            self.main_is_lyrics = prev.map(|s| s.main_is_lyrics).unwrap_or(false);
            self.side_content = prev.map(|s| s.side_content).unwrap_or(SideContent::None);
            prev.map(|s| s.show_settings).unwrap_or(false)
        } else {
            self.full_lyrics_snapshot = Some(LayoutSnapshot {
                main_is_lyrics: self.main_is_lyrics,
                side_content: self.side_content,
                show_settings,
            });
            self.main_is_lyrics = true;
            self.side_content = SideContent::None;
            false
        }
    }

    pub fn clear_full_lyrics_snapshot(&mut self) {
        self.full_lyrics_snapshot = None;
    }

    // ---- 均衡器操作 ----

    pub fn set_eq_band(&mut self, index: usize, gain: f64) {
        if index >= BAND_FREQUENCIES.len() {
            return;
        }
        if self.eq.gains.len() < 10 {
            self.eq.gains.resize(10, 0.0);
        }
        self.eq.gains[index] = clamp_gain(gain);
        self.eq.active_preset_id = None;
    }

    pub fn apply_eq_preset(&mut self, id: &str) -> bool {
        let Some(gains) = find_preset_gains(id, &self.eq.custom_presets) else {
            return false;
        };
        self.eq.gains = gains;
        self.eq.active_preset_id = Some(id.to_string());
        true
    }

    pub fn save_eq_preset(&mut self, raw_name: &str) -> bool {
        let trimmed = raw_name.trim();
        if trimmed.is_empty()
            || is_preset_name_taken(trimmed, &self.eq.custom_presets)
            || self.eq.custom_presets.len() >= MAX_CUSTOM_PRESETS
        {
            return false;
        }
        let id = create_preset_id();
        self.eq.custom_presets.push(EqPreset {
            id: id.clone(),
            name: trimmed.to_string(),
            gains: normalize_eq_gains(&self.eq.gains),
            builtin: false,
        });
        self.eq.active_preset_id = Some(id);
        true
    }

    pub fn delete_eq_preset(&mut self, id: &str) {
        self.eq.custom_presets.retain(|p| p.id != id);
        if self.eq.active_preset_id.as_deref() == Some(id) {
            self.eq.active_preset_id = None;
        }
    }

    pub fn reset_eq(&mut self) {
        self.eq.gains = vec![0.0; 10];
        self.eq.active_preset_id = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mk_track(id: &str, path: &str, title: &str, dur: u64) -> Track {
        Track {
            id: id.into(),
            path: path.into(),
            title: title.into(),
            duration: dur,
            added_at: 100,
            in_library: true,
        }
    }

    fn state_with_tracks() -> PlayerState {
        let p = PersistedState {
            tracks: vec![
                mk_track("t1", r"D:\M\a.mp3", "a", 180),
                mk_track("t2", r"D:\M\b.mp3", "b", 200),
                mk_track("t3", r"D:\M\c.mp3", "c", 220),
            ],
            ..Default::default()
        };
        PlayerState::from_persisted(p)
    }

    #[test]
    fn queue_is_decoupled_from_active_browse_view() {
        let mut s = state_with_tracks();
        let pl = s.create_playlist("夜晚").unwrap();
        s.add_to_playlist(&pl.id, "t3");

        // 从「全部歌曲」起播 t1
        s.prepare_play_at(0, true, false);
        assert_eq!(s.playing_from_playlist_id, None);

        // 单击切去浏览歌单，不改播放来源，next 仍沿全部歌曲走到 t2
        s.active_playlist_id = Some(pl.id.clone());
        assert_eq!(s.resolve_next_track(), Some(1));
        assert_eq!(s.playing_from_playlist_id, None);
    }

    #[test]
    fn play_next_is_delayed_overrides_loop_one_and_does_not_reorder() {
        let mut s = state_with_tracks();
        s.mode = PlayMode::LoopOne;
        s.prepare_play_at(0, true, false);

        // 连续点击「添加到下一曲」先登记 t3、再登记 t2，按先入后出（LIFO）依次播放 t2 -> t3，且原列表顺序保持 [t1, t2, t3] 不变
        s.play_next_track("t3");
        s.play_next_track("t2");
        assert_eq!(s.next_up_queue.len(), 2);
        assert_eq!(
            s.tracks.iter().map(|t| t.id.as_str()).collect::<Vec<_>>(),
            vec!["t1", "t2", "t3"]
        );

        // 第一次 next 优先命中后加入的 t2，第二次命中先加入的 t3，列表顺序依然不变
        assert_eq!(s.resolve_next_track(), Some(1));
        assert_eq!(s.resolve_next_track(), Some(2));
        assert!(s.next_up_queue.is_empty());
        assert_eq!(
            s.tracks.iter().map(|t| t.id.as_str()).collect::<Vec<_>>(),
            vec!["t1", "t2", "t3"]
        );
    }

    #[test]
    fn delete_playlist_undo_restores_index_active_and_source() {
        let mut s = state_with_tracks();
        let pl1 = s.create_playlist("一").unwrap();
        let pl2 = s.create_playlist("二").unwrap();
        s.add_to_playlist(&pl1.id, "t1");
        s.active_playlist_id = Some(pl1.id.clone());
        s.playing_from_playlist_id = Some(pl1.id.clone());

        assert!(s.delete_playlist_with_undo(&pl1.id));
        assert_eq!(s.playlists.len(), 1);
        assert_eq!(s.active_playlist_id, None);
        assert_eq!(s.playing_from_playlist_id, None);

        assert!(s.undo_delete_playlist());
        assert_eq!(s.playlists.len(), 2);
        assert_eq!(s.playlists[0].id, pl1.id);
        assert_eq!(s.playlists[1].id, pl2.id);
        assert_eq!(s.active_playlist_id.as_deref(), Some(pl1.id.as_str()));
        assert_eq!(s.playing_from_playlist_id.as_deref(), Some(pl1.id.as_str()));
    }

    #[test]
    fn move_playlist_to_index_reorders_cleanly() {
        let mut s = state_with_tracks();
        let p1 = s.create_playlist("A").unwrap();
        let p2 = s.create_playlist("B").unwrap();
        let p3 = s.create_playlist("C").unwrap();
        // 将 A(0) 拖到末尾槽位 3 -> [B, C, A]
        assert!(s.move_playlist_to_index(&p1.id, 3));
        assert_eq!(
            s.playlists
                .iter()
                .map(|p| p.id.as_str())
                .collect::<Vec<_>>(),
            vec![p2.id.as_str(), p3.id.as_str(), p1.id.as_str()]
        );
        // 将 A(2) 拖回首位槽位 0 -> [A, B, C]
        assert!(s.move_playlist_to_index(&p1.id, 0));
        assert_eq!(
            s.playlists
                .iter()
                .map(|p| p.id.as_str())
                .collect::<Vec<_>>(),
            vec![p1.id.as_str(), p2.id.as_str(), p3.id.as_str()]
        );
        // 原地拖拽返回 false
        assert!(!s.move_playlist_to_index(&p2.id, 1));
        assert!(!s.move_playlist_to_index(&p2.id, 2));
    }

    #[test]
    fn rename_removes_ghost_and_migrates_all_references() {
        let mut s = state_with_tracks();
        let pl = s.create_playlist("P").unwrap();
        s.add_to_playlist(&pl.id, "t2");
        s.toggle_favorite("t2");
        s.prepare_play_at(1, false, false);
        s.play_history.push("t2".into());
        s.play_next_track("t2");

        // 把 t2 改名成与 t1 相同的路径/id（模拟磁盘删 A 后将 B 改名为 A）
        let is_cur = s.apply_rename_result(
            "t2",
            RenameResult {
                path: r"D:\M\a.mp3".into(),
                title: "a".into(),
                id: "t1".into(),
            },
        );
        assert!(is_cur);
        // 幽灵条目 t1 被清除，仅剩 2 首歌，当前曲指向新条目且 duration 为原 t2 的 200
        assert_eq!(s.tracks.len(), 2);
        assert_eq!(s.current_track().unwrap().duration, 200);
        assert_eq!(s.playlists[0].track_ids, vec!["t1"]);
        assert_eq!(s.favorite_track_ids, vec!["t1"]);
        assert_eq!(s.play_history, vec!["t1"]);
        assert_eq!(
            s.next_up_queue.first().map(|x| x.track_id.as_str()),
            Some("t1")
        );
    }

    #[test]
    fn full_lyrics_toggle_checks_current_state_and_restores_settings() {
        let mut s = state_with_tracks();
        // 从设置页点击曲目名进入占满歌词
        let show_settings = s.toggle_full_lyrics(true);
        assert!(!show_settings);
        assert!(s.main_is_lyrics);
        assert_eq!(s.side_content, SideContent::None);

        // 再点一次恢复到设置页
        let restored = s.toggle_full_lyrics(false);
        assert!(restored);
        assert!(!s.main_is_lyrics);

        // 若经把手切离状态 3，快照被清空，下次点击应重新进入状态 3
        let _ = s.toggle_full_lyrics(false);
        s.toggle_main_sidebar(); // 3 -> 4，清空快照
        assert!(s.full_lyrics_snapshot.is_none());
        let _ = s.toggle_full_lyrics(false);
        assert!(s.main_is_lyrics);
        assert_eq!(s.side_content, SideContent::None);
    }

    #[test]
    fn toggle_playlist_track_adds_and_removes() {
        let mut s = state_with_tracks();
        let pl = s.create_playlist("Mix").unwrap();
        assert!(s.toggle_playlist_track(&pl.id, "t1"));
        assert!(!s.toggle_playlist_track(&pl.id, "t1"));
        assert!(s.playlists[0].track_ids.is_empty());
    }

    #[test]
    fn reveal_resets_browse_view_and_search_without_touching_playback_source() {
        let mut s = state_with_tracks();
        let pl = s.create_playlist("夜晚").unwrap();
        s.add_to_playlist(&pl.id, "t2");
        s.active_playlist_id = Some(pl.id.clone());
        s.playing_from_playlist_id = Some(pl.id.clone());
        s.search_query = "a".to_string();
        s.prepare_play_at(1, false, true);
        let cur_before = s.current_track().map(|t| t.id.clone());

        s.switch_to_all_songs_for_reveal();

        // 浏览视图切回全部歌曲、搜索词清空，但当前曲目与播放来源保持不变
        assert_eq!(s.active_playlist_id, None);
        assert!(s.search_query.is_empty());
        assert_eq!(s.playing_from_playlist_id, Some(pl.id));
        assert_eq!(s.current_track().map(|t| t.id.clone()), cur_before);
        assert_eq!(s.queue_tracks().len(), 1);
        assert_eq!(s.view_tracks().len(), 3);
    }

    fn mk_pending(plugin_id: &str, item_id: &str, cache_path: &str) -> PendingDownload {
        PendingDownload {
            plugin_id: plugin_id.into(),
            item_id: item_id.into(),
            query: "晴天".into(),
            state: serde_json::json!({ "page": 1 }),
            download_action_id: "download_track".into(),
            cache_path: cache_path.into(),
        }
    }

    #[test]
    fn pending_downloads_persist_prune_stale_and_clear_on_remove_or_missing() {
        let mut p = PersistedState {
            tracks: vec![
                mk_track("t1", r"D:\Cache\a.mp3", "a", 180),
                mk_track("t2", r"D:\Cache\b.mp3", "b", 200),
            ],
            ..Default::default()
        };
        p.pending_downloads
            .insert("t1".into(), mk_pending("plug", "item-1", r"D:\Old\a.mp3"));
        // 没有对应曲目的陈旧 pending 条目应在加载时被清理
        p.pending_downloads.insert(
            "ghost".into(),
            mk_pending("plug", "item-x", r"D:\Cache\x.mp3"),
        );
        let mut s = PlayerState::from_persisted(p);
        assert_eq!(s.pending_downloads.len(), 1);
        // 路径变化时以曲目实际路径为准
        assert_eq!(s.pending_downloads["t1"].cache_path, r"D:\Cache\a.mp3");
        let persisted = s.to_persisted();
        assert_eq!(persisted.pending_downloads.len(), 1);
        assert_eq!(persisted.pending_downloads["t1"].item_id, "item-1");
        assert_eq!(persisted.pending_downloads["t1"].state["page"], 1);

        // 移除歌曲 / 缺失文件掩码清理时同步移除 pending 映射
        s.pending_downloads
            .insert("t2".into(), mk_pending("plug", "item-2", r"D:\Cache\b.mp3"));
        let _ = s.remove_track("t1");
        assert!(!s.pending_downloads.contains_key("t1"));
        assert!(s.pending_downloads.contains_key("t2"));
        let exists = s
            .tracks
            .iter()
            .map(|t| t.path != r"D:\Cache\b.mp3")
            .collect::<Vec<_>>();
        let _ = s.apply_missing_files_mask(&exists, false);
        assert!(s.pending_downloads.is_empty());
        s.pending_downloads
            .insert("t9".into(), mk_pending("plug", "item-9", r"D:\Cache\z.mp3"));
        s.clear_tracks();
        assert!(s.pending_downloads.is_empty());
    }

    #[test]
    fn pending_replace_migrates_track_references_keeps_order_and_search() {
        let p = PersistedState {
            tracks: vec![
                mk_track("t1", r"D:\M\a.mp3", "a", 180),
                mk_track("t2", r"D:\Cache\b.mp3", "b", 200),
                mk_track("t3", r"D:\M\c.mp3", "c", 220),
            ],
            ..Default::default()
        };
        let mut s = PlayerState::from_persisted(p);
        let pl = s.create_playlist("P").unwrap();
        s.add_to_playlist(&pl.id, "t2");
        s.add_to_playlist(&pl.id, "t1");
        s.toggle_favorite("t2");
        s.play_history.push("t2".into());
        s.prepare_play_at(1, false, false);
        s.play_next_track("t2");
        s.search_query = "b".to_string();
        s.pending_downloads
            .insert("t2".into(), mk_pending("plug", "item-2", r"D:\Cache\b.mp3"));

        // 其他插件不能迁移该 pending 曲目
        assert!(s
            .apply_pending_replace("other-plug", r"D:\Cache\b.mp3", r"D:\M\final.mp3")
            .is_none());
        assert!(s.pending_downloads.contains_key("t2"));
        assert_eq!(s.tracks.len(), 3);

        let new_path = r"D:\M\final.mp3";
        let new_id = crate::services::scanner::path_id(new_path);
        let out = s
            .apply_pending_replace("plug", r"D:\Cache\b.mp3", new_path)
            .unwrap();
        assert_eq!(out.old_id, "t2");
        assert_eq!(out.new_id, new_id);
        assert_eq!(out.title, "final");
        assert!(out.is_current);
        // 保持原列表顺序与时长，仅原地更新路径/标题/ID
        assert_eq!(
            s.tracks.iter().map(|t| t.id.as_str()).collect::<Vec<_>>(),
            vec!["t1", new_id.as_str(), "t3"]
        );
        assert_eq!(s.tracks[1].title, "final");
        assert_eq!(s.tracks[1].duration, 200);
        // 全量引用迁移
        assert_eq!(
            s.playlists[0].track_ids,
            vec![new_id.clone(), "t1".to_string()]
        );
        assert_eq!(s.favorite_track_ids, vec![new_id.clone()]);
        assert_eq!(s.play_history, vec![new_id.clone()]);
        assert_eq!(
            s.next_up_queue.first().map(|i| i.track_id.as_str()),
            Some(new_id.as_str())
        );
        assert_eq!(s.current_index, Some(1));
        assert_eq!(s.current_path.as_deref(), Some(new_path));
        assert_eq!(
            s.current_track().map(|t| t.id.as_str()),
            Some(new_id.as_str())
        );
        // 正式下载迁移不清空搜索词（与普通重命名区分）
        assert_eq!(s.search_query, "b");
        // pending 标记清除、映射同步
        assert!(s.pending_downloads.is_empty());
    }

    #[test]
    fn rename_updates_pending_cache_path_and_id_mapping() {
        let p = PersistedState {
            tracks: vec![mk_track("t1", r"D:\Cache\a.mp3", "a", 180)],
            ..Default::default()
        };
        let mut s = PlayerState::from_persisted(p);
        s.pending_downloads
            .insert("t1".into(), mk_pending("plug", "item-1", r"D:\Cache\a.mp3"));
        let is_cur = s.apply_rename_result(
            "t1",
            RenameResult {
                path: r"D:\Cache\renamed.mp3".into(),
                title: "renamed".into(),
                id: crate::services::scanner::path_id(r"D:\Cache\renamed.mp3"),
            },
        );
        assert!(!is_cur);
        assert!(!s.pending_downloads.contains_key("t1"));
        let new_id = crate::services::scanner::path_id(r"D:\Cache\renamed.mp3");
        assert_eq!(
            s.pending_downloads[&new_id].cache_path,
            r"D:\Cache\renamed.mp3"
        );
        assert_eq!(s.pending_downloads[&new_id].item_id, "item-1");
    }

    #[test]
    fn standalone_playlist_tracks_isolate_favorite_promote_and_prune() {
        let mut s = state_with_tracks();
        let pl = s.create_playlist("英语听力").unwrap();
        let mut ext = mk_track("ext1", r"D:\Audio\Lesson1.mp3", "Lesson1", 120);
        ext.in_library = false;

        // 1. 导入独立音频到歌单：不出现在「全部歌曲」，只出现在该歌单
        let added = s.add_standalone_tracks_to_playlist(&pl.id, vec![ext.clone()]);
        assert_eq!(added, 1);
        assert_eq!(s.library_track_count(), 3);
        assert_eq!(s.tracks_for_view(None).len(), 3);
        assert_eq!(s.tracks_for_view(Some(&pl.id)).len(), 1);

        // 重复导入同路径不重复新增
        assert_eq!(s.add_standalone_tracks_to_playlist(&pl.id, vec![ext]), 0);

        // 2. 收藏后出现在「收藏」视图，仍不出现在「全部歌曲」
        assert!(s.toggle_favorite("ext1"));
        assert_eq!(s.tracks_for_view(Some(FAVORITES_VIEW_ID)).len(), 1);
        assert_eq!(s.tracks_for_view(None).len(), 3);

        // 3. 移出歌单后因仍在「收藏」中，不被清理
        assert!(s.remove_from_playlist(&pl.id, "ext1"));
        assert_eq!(s.tracks_for_view(Some(&pl.id)).len(), 0);
        assert_eq!(s.tracks_for_view(Some(FAVORITES_VIEW_ID)).len(), 1);

        // 取消收藏后成为孤儿独立曲目，自动清理
        assert!(!s.toggle_favorite("ext1"));
        assert!(!s.tracks.iter().any(|t| t.id == "ext1"));

        // 4. 重新加入歌单后，后续扫描同一路径入库会原地晋升，无重复且计数正确
        let mut ext2 = mk_track("ext2", r"D:\Audio\Lesson2.mp3", "Lesson2", 0);
        ext2.in_library = false;
        assert_eq!(s.add_standalone_tracks_to_playlist(&pl.id, vec![ext2]), 1);
        assert!(s.toggle_favorite("ext2"));
        let scanned_lib = vec![mk_track("new_id", r"d:\audio\lesson2.mp3", "Lesson2", 240)];
        let newly_added = s.merge_imported_tracks(&[], scanned_lib);
        assert_eq!(newly_added, 1);
        assert_eq!(s.library_track_count(), 4);
        assert_eq!(s.tracks.iter().filter(|t| t.title == "Lesson2").count(), 1);
        assert_eq!(s.tracks_for_view(Some(&pl.id))[0].id, "ext2");
        assert_eq!(s.tracks_for_view(Some(&pl.id))[0].duration, 240);
        assert!(s.is_favorite("ext2"));

        // 5. 删除歌单 6 秒内撤销可完整恢复未收藏独立曲目，撤销过期清理后回收孤儿
        let mut ext3 = mk_track("ext3", r"D:\Audio\Lesson3.mp3", "Lesson3", 90);
        ext3.in_library = false;
        let pl2 = s.create_playlist("临时").unwrap();
        assert_eq!(s.add_standalone_tracks_to_playlist(&pl2.id, vec![ext3]), 1);
        assert!(s.delete_playlist_with_undo(&pl2.id));
        s.prune_orphan_standalone_tracks();
        assert!(s.tracks.iter().any(|t| t.id == "ext3"));
        assert!(s.undo_delete_playlist());
        assert_eq!(s.tracks_for_view(Some(&pl2.id)).len(), 1);

        assert!(s.delete_playlist_with_undo(&pl2.id));
        s.deleted_playlist_undo = None;
        s.prune_orphan_standalone_tracks();
        assert!(!s.tracks.iter().any(|t| t.id == "ext3"));
    }
}
