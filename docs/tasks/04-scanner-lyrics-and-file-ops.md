# Step 04：曲库扫描、磁盘安全重命名、歌词加载与核心业务状态机

> **目标**：移植并强化原 Rust 后端的文件夹扫描、文件安全改名、多编码歌词读取能力，并在 `src/state.rs` 中完整实现与 UI 解耦的播放器核心业务状态机（100% 覆盖原 `src/stores/player.ts` 的全部边界逻辑）。  
> **提交信息**：`feat: 实现曲库扫描、磁盘安全重命名与核心播放状态机`

---

## 1. 实现 `src/services/scanner.rs`（音频与歌词目录递归扫描）

1. **常量**：`AUDIO_EXTENSIONS = ["mp3", "flac", "wav", "m4a", "ogg"]`，最大递归深度 `MAX_DEPTH = 10`（`depth > 10` 直接返回）。
2. **路径哈希 `path_id(path: &str) -> String`（必须与原版逐字节一致）**：
   ```rust
   pub fn path_id(path: &str) -> String {
       let mut hash: u64 = 0xcbf29ce484222325;
       for byte in path.as_bytes() {
           hash ^= *byte as u64;
           hash = hash.wrapping_mul(0x100000001b3);
       }
       format!("{:016x}", hash)
   }
   ```
3. **`track_from_path(path: &Path) -> Track`**：
   - `title` = `path.file_stem()`（失败回退 `"未知歌曲"`）；
   - `duration` = `lofty::read_from_path(path).map(|f| f.properties().duration().as_secs()).unwrap_or(0)`（只取流时长，不读标签）；
   - `added_at` = 当前 UNIX 毫秒时间戳。
4. **扫描入口（同步内核 + `tokio::task::spawn_blocking` 异步包装，绝不阻塞 UI 线程）**：
   - `scan_folders(folders: Vec<String>) -> ScanResult`（同时兼容传入单个音频文件路径，供 `backfill_durations` 补扫 `duration == 0` 的曲目复用！）
   - `scan_files(paths: Vec<String>) -> Vec<Track>`（不递归，供「打开方式」外部文件导入使用）
   - `scan_lyric_folders(folders: Vec<String>) -> Vec<LyricFile>`（收集 `.lrc` 文件，大小写不敏感）

---

## 2. 实现 `src/services/file_ops.rs`（磁盘重命名、歌词多编码读取、定位目录）

1. **文件名合法性校验 `validate_file_name(name: &str) -> Result<&str, RenameError>`**：
   - 错误枚举：`EmptyName`、`InvalidChars`、`InvalidPath`、`FileNotFound`、`TargetExists`、`RenameFailed`、`TrackNotFound`。
   - 规则（缺一不可）：
     - `trim()` 后为空 → `EmptyName`；
     - 等于 `"."` / `".."`，或含 `['\\', '/', ':', '*', '?', '"', '<', '>', '|']` 或 `c.is_control()`，或原始去首空白后以 `.` / `' '` 结尾 → `InvalidChars`；
     - 取首个 `.` 之前的主体转大写，拦截 Windows 保留设备名 `CON`、`PRN`、`AUX`、`NUL`、`COM1..=COM9`、`LPT1..=LPT9`（含 `con.txt`、`LPT1.mp3` 等变形）→ `InvalidChars`。
2. **磁盘重命名 `rename_track_file_on_disk(path: &str, new_name: &str) -> Result<RenameResult, RenameError>`**：
   - 保留原文件扩展名拼接 `new_path`；
   - **Windows 大小写改名保护**：先用 `new_path.canonicalize()` 与 `old.canonicalize()` 比较是否指向同一磁盘文件；若 `new_path == old || same_file`，直接返回原 `path / title / id`（no-op，严禁误判 `TargetExists`！）；
   - 若 `new_path.exists()` 返回 `Err(TargetExists)`；
   - 执行 `fs::rename(&old, &new_path)`，返回新 `path`、新 `title` 与新 `path_id(&new_path)`。
3. **在资源管理器中选中文件 `reveal_in_folder(path: &str) -> Result<(), String>`**：
   - 先检查 `Path::new(path).exists()`；
   - 执行 `Command::new("explorer").args(["/select,", path]).spawn()`。
4. **歌词字节多编码解码 `decode_lyric_bytes(bytes: &[u8]) -> String`**：
   - 以 `[0xFF, 0xFE]` 开头 → UTF-16 LE 解码；
   - 以 `[0xFE, 0xFF]` 开头 → UTF-16 BE 解码；
   - `std::str::from_utf8(bytes)` 成功 → 去掉开头 `\u{feff}` BOM 返回；
   - 否则使用 `encoding_rs::GBK.decode(bytes)` 回退解码（解决 Windows 记事本 ANSI 另存 `.lrc` 乱码）。

---

## 3. 实现 `src/state.rs`（核心业务状态机 `PlayerState`）

将原前端 Pinia Store 的全部状态与业务规则封装为纯 Rust 结构体 `pub struct PlayerState`，方便在单元测试中脱离窗口环境 100% 自动化测试！

### 3.1 必须包含的核心字段
- 持久化映射字段：`tracks`, `watched_folders`, `lyric_folders`, `current_path`, `current_index: Option<usize>`, `position: f64`, `duration: f64`, `volume: f32`, `mode: PlayMode`, `language`, `theme`, `close_behavior`, `accent_color`, `playlists`, `favorite_track_ids`, `active_playlist_id: Option<String>`, `playing_from_playlist_id: Option<String>`, `sidebar_collapsed: bool`, `eq: EqSettings`, `desktop_lyrics_enabled`, `desktop_lyrics_font_size`, `desktop_lyrics_position`, `window_size: (u32, u32)`。
- 非持久化运行时字段：
  - `is_playing: bool`、`is_seeking: bool`、`is_loading: bool`、`needs_resume: bool`、`play_token: u64`；
  - `search_query: String`；
  - `next_up_id: Option<String>`、`next_up_view_id: Option<String>`（待生效下一曲及其登记视图）；
  - `play_history: Vec<String>`（上限 100 条，供随机模式 `prev()` 回退）；
  - `main_is_lyrics: bool`、`side_content: SideContent`（`None | Playlists | Songs`）；
  - `full_lyrics_snapshot: Option<LayoutSnapshot>`（含 `main_is_lyrics`, `side_content`, `show_settings`）；
  - `desktop_lyrics_unlocked: bool`；
  - `lyric_index: HashMap<String, String>`、`lyric_index_dirty: bool`、`lyric_index_version: u64`；
  - 当前曲已解析歌词：`current_lyrics: Vec<LyricLine>`、`lyrics_loaded: bool`；
  - 歌单删除 6 秒撤销缓存：`deleted_playlist_undo: Option<DeletedPlaylistRecord>`（记录 `playlist`, `index`, `was_active`, `was_source`, `expires_at: Instant`）。

### 3.2 关键业务方法核对表（逐一实现并写单测）
1. **初始化恢复 `from_persisted(state: PersistedState) -> Self`**：
   - 按 `current_path` 查找 `current_index`，**同步把 `tracks[idx].duration` 赋给 `self.duration`**（防止启动未点播放前进度条停在 0！）；
   - 若 `current_index.is_some() && position > 0.0`，置 `needs_resume = true`；
   - 用 `valid_ids` 清理所有歌单 `track_ids` 与 `favorite_track_ids`；
   - 校验 `active_playlist_id` 与 `playing_from_playlist_id`（`FAVORITES_VIEW_ID` 单独视为有效视图！）；
   - 初始侧栏布局：`side_content = if sidebar_collapsed { SideContent::None } else { SideContent::Playlists }`。
2. **序列解析 `tracks_for_view(&self, view_id: Option<&str>) -> Vec<Track>`**：
   - `view_tracks()` 调用 `tracks_for_view(self.active_playlist_id.as_deref())`；
   - `queue_tracks()` 调用 `tracks_for_view(self.playing_from_playlist_id.as_deref())`；
   - `filtered_tracks()` 在 `view_tracks()` 基础上按 `matches_title(&t.title, &self.search_query)` 过滤。
3. **起播与切歌规则**：
   - `prepare_play_at(index, record_history, keep_source)`：
     - `record_history && prev_id != new_id` 时压入 `play_history`（超 100 条移除队首）；
     - `!keep_source`（显式起播）时：`playing_from_playlist_id = active_playlist_id.clone()`，并清空 `next_up_id = None; next_up_view_id = None`；
     - `position = 0.0; needs_resume = false; duration = track.duration as f64; play_token += 1`。
   - `resolve_next_track(&mut self) -> Option<usize>`：
     - 若 `next_up_id` 存在且在 `tracks` 中找到：将 `playing_from_playlist_id` 切到 `next_up_view_id`（若登记歌单已被删则回退 `None`），清空登记，直接按 `keep_source = true` 播放该曲，**绝不重排任何列表顺序**；
     - 否则在 `queue_tracks()` 中定位当前曲位置 `current_pos`，调 `get_next_index(mode, current_pos, queue.len())`。
   - `resolve_prev_track(&mut self) -> Option<usize>`：
     - 先清空未生效的 `next_up_id / next_up_view_id`；
     - 随机模式下从后往前遍历 `play_history`，找到第一首仍在当前 `queue_tracks()` 中的歌曲，**仅在命中时 `remove(i)`** 并以 `record_history = false, keep_source = true` 播放；未命中则回落 `get_prev_index`。
4. **移除歌曲 / 移除文件夹 / 清理缺失文件 / 重命名文件**：
   - `remove_track(id)`、`remove_folder(folder)`、`apply_missing_files_mask(exists: &[bool], auto_play_next: bool)`、`apply_rename_result(old_id, RenameResult)` 必须严格遵循 `AGENTS.md` 第 10、11 条铁律（幽灵条目清除、全量引用迁移、`current_index` 无条件按存活对象重定位）。
5. **5 态面板切换方法**：
   - `enter_lyrics()`（1/2 → 4：`main_is_lyrics = true; side_content = Songs`）
   - `toggle_main_sidebar()`（列表态 `None → Playlists`；歌词态 `None → Songs`、`Songs → 退出歌词且 None`、`Playlists → 退出歌词保留 Playlists`）
   - `collapse_sidebar()`（`Songs → None`；`Playlists → if main_is_lyrics { Songs } else { None }`，并同步更新 `sidebar_collapsed`）
   - `expand_playlists_over_songs()`（4 → 5：`Songs → Playlists`）
   - `toggle_full_lyrics(current_show_settings: bool) -> bool`（返回新的 `show_settings`：按「当前是否正处于 `main_is_lyrics && side_content == None && !current_show_settings`」分支，非状态 3 则拍快照进入状态 3，已是状态 3 则恢复快照！外部把手动作一律调用 `clear_full_lyrics_snapshot()`）。

---

## 4. 本步单元测试要求

对标原项目 `tests/playback-queue.test.ts`、`playlist.test.ts`、`favorites.test.ts`、`full-lyrics.test.ts`、`state-consistency.test.ts`，在 `src/state.rs` 与 `src/services/file_ops.rs` 中编写不少于 **15 个核心业务单测**，跑通 `cargo fmt --check`、`cargo clippy -- -D warnings`、`cargo test` 后立即提交 Commit。
