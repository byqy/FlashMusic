# Step 02：核心纯函数工具集与中/英/俄三语国际化词典

> **目标**：将原项目前端 `src/utils/*.ts` 的全部纯逻辑 1:1 移植为无 UI 耦合的 Rust 纯函数模块，并完整实现中/英/俄三语国际化词典 `src/i18n.rs`。  
> **提交信息**：`feat: 实现核心纯函数工具集与中英俄三语国际化词典`

---

## 1. 模块清单与精确算法规范

在 `src/utils/` 下创建以下 7 个子模块并在 `src/utils/mod.rs` 中导出：

### 1.1 `src/utils/playback.rs`（播放模式、时间格式化、扫描合并）
- **四种播放模式枚举**：
  ```rust
  #[derive(Debug, Clone, Copy, PartialEq, Eq)]
  pub enum PlayMode {
      Sequential, // "sequential"，图标 "⇢"
      LoopAll,    // "loop-all"，图标 "⟳"
      LoopOne,    // "loop-one"，图标 "⟳¹"
      Shuffle,    // "shuffle"，图标 "⇄"
  }
  ```
  - 循环切换顺序：`Sequential → LoopAll → LoopOne → Shuffle → Sequential`。
- **下一首索引推导 `get_next_index(mode: PlayMode, current: isize, total: usize) -> Option<usize>`**：
  - `total == 0` 返回 `None`；
  - `LoopOne`：若 `current < 0` 返回 `None`（防御当前曲已移出队列时的负索引越界！），否则返回 `Some(current as usize)`；
  - `Shuffle`：`total == 1` 返回 `Some(0)`；`total > 1` 时随机生成 `[0, total)` 且不等于 `current` 的索引（可用无外部依赖的线程局部 xorshift64 + 系统纳秒种子，或 `fastrand`）；
  - `Sequential` / `LoopAll`：`next = current + 1`，若 `next < total as isize` 返回 `Some(next as usize)`，否则 `LoopAll` 返回 `Some(0)`、`Sequential` 返回 `None`。
- **上一首索引推导 `get_prev_index(current: isize, total: usize) -> Option<usize>`**：
  - `total == 0` 返回 `None`；`current > 0` 返回 `Some((current - 1) as usize)`，否则回绕到最后一首 `Some(total - 1)`。
- **时间格式化**：
  - `normalize_duration(seconds: f64) -> u64`：有限非负数四舍五入 `seconds.max(0.0).round() as u64`，否则 `0`；
  - `format_time(seconds: f64) -> String`：向下取整 `mins = total / 60`, `secs = total % 60` → `format!("{mins}:{secs:02}")`（负数或非有限值返回 `"0:00"`）。
- **扫描合并 `merge_scanned_tracks(existing: &mut Vec<Track>, scanned: Vec<Track>)`**：
  1. 先对 `existing` 按 `path` 原地去重（保留首次出现的条目与相对顺序，兜底历史重复记录）；
  2. 遍历 `scanned`：若 `path` 已存在，当且仅当旧 `duration == 0 && item.duration > 0` 时回填时长；若不存在则追加到末尾。
- **播放来源指示判定**：
  ```rust
  pub fn is_playback_source_view(
      source_view_id: Option<&str>,
      view_id: Option<&str>,
      has_current_track: bool,
  ) -> bool {
      has_current_track && source_view_id == view_id
  }
  ```

### 1.2 `src/utils/playlist.rs`（歌单与收藏集合操作）
- 常量：`pub const FAVORITES_VIEW_ID: &str = "__favorites__";`、`pub const PLAYLIST_NAME_MAX: usize = 40;`
- `normalize_playlist_name(raw: &str) -> String`：`trim()` 后按字符数（`.chars().take(40)`，注意用 `chars()` 而不是字节切片以免截断中文 panic！）截取前 40 个字符。
- `is_playlist_name_taken(playlists: &[Playlist], name: &str, exclude_id: Option<&str>) -> bool`：精确匹配 `p.name == name`（排除 `exclude_id`）。
- `create_playlist_id() -> String`：`format!("pl_{}_{:06x}", now_millis(), random_u24)`。
- 集合原语（歌单 `track_ids` 与 `favorite_track_ids` 共用）：
  - `add_track_id(ids: &mut Vec<String>, id: &str) -> bool`
  - `remove_track_id(ids: &mut Vec<String>, id: &str) -> bool`
  - `move_id(ids: &mut Vec<String>, from_id: &str, to_id: &str) -> bool`
  - `prune_track_ids(ids: &[String], valid_ids: &HashSet<String>) -> Vec<String>`
  - `replace_track_id(ids: &mut [String], from_id: &str, to_id: &str) -> usize`（就地替换所有匹配项并保持原顺序，`from_id == to_id` 返回 0）
  - `resolve_track_ids<'a>(ids: &[String], tracks: &'a [Track]) -> Vec<&'a Track>`（或克隆 `Vec<Track>`，跳过失效 id）

### 1.3 `src/utils/search.rs`（三路搜索匹配：原串 + 英文缩写 + 简繁拼音）
**全项目唯一搜索判定函数 `matches_title(title: &str, query: &str) -> bool`**：
1. `raw = query.trim()`，为空返回 `true`；
2. **第一路（原串大小写不敏感子串）**：`title.to_lowercase().contains(&raw.to_lowercase())` 命中即返回 `true`；
3. **第二路（英文词首字母连续缩写 `ascii_initials`）**：
   - `key = raw.to_ascii_lowercase()`；
   - 护栏：仅当 `key.len() >= 2 && key.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit())` 时进入；
   - `ascii_initials(title)`：按非 ASCII 字母数字字符切分，仅提取**以 ASCII 字母开头**的连续字母数字词（即匹配 `[A-Za-z][A-Za-z0-9]*`，跳过纯数字如 `"01"`、`"2002"`，不拆连写词如 `"BIGBANG"` 只取 `"b"`），将各词首字母转小写拼接后检查 `.contains(&key)`。**运行时现算，不缓存**。
4. **第三路（简繁汉字全拼/前缀/首字母）**：
   ```rust
   use ib_pinyin::{matcher::PinyinMatcher, pinyin::PinyinNotation};
   let matcher = PinyinMatcher::builder(raw)
       .pinyin_notations(PinyinNotation::Ascii | PinyinNotation::AsciiFirstLetter)
       .build();
   matcher.is_match(title)
   ```

### 1.4 `src/utils/accent.rs`（主题色 HSL 派生与任务栏图标对比度自适应）
完整复刻 `docs/DESIGN.md` 第 1.2 节公式，并提供：
- `normalize_accent(value: &str) -> String`：校验是否为 `#` + 6 位十六进制字符，合法则转小写，否则返回 `"default"`；
- `derive_accent_palette(value: &str, is_dark: bool) -> AccentPalette`（产出 `accent`, `accent_soft`, `accent_soft_hover`, `brand_from`, `brand_to` 的 RGBA 色值）；
- `taskbar_accent_color(accent: &str, taskbar_dark: bool) -> (u8, u8, u8)`：
  - 计算相对亮度 `lum = (0.299 * r + 0.587 * g + 0.114 * b) / 255.0`；
  - 若 `taskbar_dark` 为真且 `lum < 0.50`：最多循环 24 次每次向白色混合 `8%`（`shade(hex, +0.08)`）提亮；
  - 若 `taskbar_dark` 为假且 `lum > 0.45`：最多循环 24 次每次向黑色混合 `8%`（`shade(hex, -0.08)`）压暗。

### 1.5 `src/utils/equalizer.rs`（10 段均衡器预设与换算）
- `pub const BAND_FREQUENCIES: [u32; 10] = [31, 62, 125, 250, 500, 1000, 2000, 4000, 8000, 16000];`
- `pub const GAIN_MIN: f64 = -12.0;`、`pub const GAIN_MAX: f64 = 12.0;`、`pub const MAX_CUSTOM_PRESETS: usize = 20;`
- **5 个内置预设 `BUILTIN_PRESETS`**：
  - `flat`：`[0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0]`
  - `pop`：`[3.0, 4.0, 3.0, 1.0, -1.0, 1.0, 2.0, 3.0, 3.0, 2.0]`
  - `rock`：`[4.0, 3.0, 1.0, -1.0, -2.0, 1.0, 2.0, 3.0, 4.0, 3.0]`
  - `jazz`：`[2.0, 2.0, 1.0, 1.0, 0.0, 1.0, 2.0, 2.0, 3.0, 2.0]`
  - `vocal`：`[-2.0, -2.0, -1.0, 1.0, 3.0, 4.0, 3.0, 2.0, 1.0, 0.0]`
- `clamp_gain(v: f64) -> f64`：钳制到 `[-12.0, 12.0]` 并保留 1 位小数 `(clamped * 10.0).round() / 10.0`；
- `gain_to_percent(gain: f64) -> f32`：`((12.0 - clamp_gain(gain)) / 24.0 * 100.0) as f32`（`+12dB` 对应顶部 `0%`，`-12dB` 对应底部 `100%`）；
- `percent_to_gain(ratio_0_to_1: f64) -> f64`：`clamp_gain(12.0 - ratio.clamp(0.0, 1.0) * 24.0)`；
- `is_preset_name_taken(name: &str, custom: &[EqPreset]) -> bool`：忽略大小写检查自定义预设名以及内置预设的三语显示名（`flat/平坦/плоский`, `pop/流行/поп`, `rock/摇滚/рок`, `jazz/爵士/джаз`, `vocal/人声/вокал`）。

### 1.6 `src/utils/lyrics.rs`（LRC 解析、偏移与卡拉 OK 填充率）
- **`parse_lrc(raw: &str) -> Vec<LyricLine>`**：
  - 识别 `[offset: ±ms]`（忽略大小写与内部空格），记录 `offset_ms: i64`；
  - 识别一行内一个或多个时间标签 `[mm:ss]` / `[mm:ss.xx]` / `[mm:ss.xxx]` / `[mm:ss:xx]`；
  - 将去除全部时间标签后 `trim()` 的文本按每个时间点生成 `LyricLine { time: (t + offset_ms as f64 / 1000.0).max(0.0), text }`（**正 offset 延后、负 offset 提前，严禁反转符号**）；
  - 按 `time` 升序稳定排序。
- `find_active_line_index(lines: &[LyricLine], time: f64) -> Option<usize>`：返回最后一个满足 `line.time <= time + 1e-3` 的下标。
- `lyric_fill_progress(position: f64, line_time: f64, next_time: Option<f64>) -> f32`：
  - `dur = next_time.filter(|&nt| nt > line_time).map(|nt| nt - line_time).unwrap_or(5.0)`（末行默认 5 秒扫描窗口）；
  - `((position - line_time) / dur).clamp(0.0, 1.0) as f32`。
- `to_lrc_path(audio_path: &str) -> String` 与 `lyric_base_name(path: &str) -> String`。

### 1.7 `src/utils/marquee.rs` & 桌面歌词缩放辅助
- `marquee_metrics(scroll_width: f32, client_width: f32) -> Option<MarqueeMetrics>`：
  - `distance = (scroll_width - client_width).round()`；若 `distance <= 2.0` 返回 `None`；
  - `duration = (distance / 28.0).max(2.4)`（保留 2 位小数，`distance` 为整数像素）。
- `normalize_desktop_lyrics_font_size(v: u32) -> u32`：`v.clamp(16, 48)`；
- `scaled_lyric_font_size(base: u32, ratio: f32) -> u32`：`(base as f32 * ratio).round() as u32`。

---

## 2. 实现 `src/i18n.rs`（完整中 / 英 / 俄三语词典）

### 2.1 系统语言检测
使用 Win32 `GetUserDefaultUILanguage()`：取低 10 位主语言 ID `lang_id & 0x3ff`：
- `0x04` → `ResolvedLang::Zh`
- `0x09` → `ResolvedLang::En`
- `0x19` → `ResolvedLang::Ru`
- 其他未覆盖语言一律回退 `ResolvedLang::Zh`（与原项目完全一致）。

### 2.2 全量三语文案对照表（共 120+ 词条，不得遗漏）

建议用强类型结构体 `pub struct Texts` 静态常量 `ZH` / `EN` / `RU`（零运行时哈希查找开销，且编译器强制保证三语字段 100% 对齐不漏翻！），动态插值提供辅助方法如 `t.imported_songs(count)`、`t.playlist_deleted(name)`、`t.default_by(name)`、`t.import_success(count)`：

| 字段名 | 中文 (`Zh`) | 英文 (`En`) | 俄文 (`Ru`) |
| --- | --- | --- | --- |
| `app_name` | `FlashMusic` | `FlashMusic` | `FlashMusic` |
| `search` | `搜索歌曲...` | `Search songs...` | `Поиск музыки...` |
| `clear_search` | `清空搜索` | `Clear search` | `Очистить поиск` |
| `locate_current` | `定位当前播放歌曲` | `Locate current song` | `Найти текущую песню` |
| `play_next` | `添加到下一曲` | `Play next` | `Воспроизвести следующей` |
| `drag_to_reorder` | `按住拖动排序` | `Drag to reorder` | `Перетащите для сортировки` |
| `lyrics` | `歌词` | `Lyrics` | `Текст песни` |
| `no_lyrics` | `暂无歌词` | `No lyrics` | `Нет текста песни` |
| `no_lyrics_hint` | `未找到歌词，添加歌词文件夹后按文件名自动匹配` | `No lyrics found. Add lyrics folders to auto-match by file name.` | `Текст не найден. Добавьте папки с текстами для сопоставления по имени файла.` |
| `open_folder` | `打开所在目录` | `Open containing folder` | `Открыть папку с файлом` |
| `all_songs` | `全部歌曲` | `All songs` | `Все песни` |
| `favorites` | `收藏` | `Favorites` | `Избранное` |
| `favorite` | `收藏` | `Add to favorites` | `В избранное` |
| `unfavorite` | `取消收藏` | `Remove from favorites` | `Убрать из избранного` |
| `empty_favorites` | `收藏夹还是空的` | `No favorites yet` | `В избранном пока пусто` |
| `empty_favorites_hint` | `在歌曲行点心形即可收藏` | `Click the heart on a song to add it here` | `Нажмите на сердечко у песни, чтобы добавить её сюда` |
| `playlists` | `歌单` | `Playlists` | `Плейлисты` |
| `new_playlist` | `新建歌单` | `New playlist` | `Новый плейлист` |
| `playlist_name` | `歌单名称` | `Playlist name` | `Название плейлиста` |
| `playlist_exists` | `已有同名歌单` | `A playlist with this name already exists` | `Плейлист с таким названием уже есть` |
| `no_playlists` | `还没有歌单` | `No playlists yet` | `Плейлистов пока нет` |
| `add_to_playlist` | `添加到歌单` | `Add to playlist` | `Добавить в плейлист` |
| `remove_from_playlist` | `从歌单移除` | `Remove from playlist` | `Удалить из плейлиста` |
| `rename` | `重命名` | `Rename` | `Переименовать` |
| `rename_file` | `重命名文件` | `Rename file` | `Переименовать файл` |
| `rename_file_placeholder` | `新文件名（不含扩展名）` | `New name (without extension)` | `Новое имя (без расширения)` |
| `invalid_file_name` | `文件名不能为空，且不能包含 \ / : * ? " < > \|` | `Name cannot be empty or contain \ / : * ? " < > \|` | `Имя не может быть пустым или содержать \ / : * ? " < > \|` |
| `file_already_exists` | `同名文件已存在` | `A file with this name already exists` | `Файл с таким именем уже существует` |
| `rename_failed` | `重命名失败，文件可能不存在或正被占用` | `Rename failed: file may be missing or in use` | `Не удалось переименовать: файл отсутствует или занят` |
| `delete_playlist` | `删除歌单` | `Delete playlist` | `Удалить плейлист` |
| `collapse_sidebar` | `收起歌单栏` | `Collapse playlists` | `Свернуть плейлисты` |
| `expand_sidebar` | `展开歌单栏` | `Expand playlists` | `Развернуть плейлисты` |
| `minimize` | `最小化` | `Minimize` | `Свернуть` |
| `maximize` | `最大化` | `Maximize` | `Развернуть` |
| `restore` | `还原` | `Restore` | `Восстановить` |
| `close` | `关闭` | `Close` | `Закрыть` |
| `playlist_deleted_tpl` | `已删除「{name}」` | `Deleted "{name}"` | `Удалён «{name}»` |
| `undo` | `撤销` | `Undo` | `Отменить` |
| `empty_playlist` | `这个歌单还没有歌曲` | `This playlist is empty` | `В плейлисте пока нет песен` |
| `empty_playlist_hint` | `在「全部歌曲」里悬停歌曲，点击书签图标添加` | `Hover a song in All songs and click the bookmark icon` | `Наведите на песню в «Все песни» и нажмите значок закладки` |
| `no_songs` | `还没有歌曲` | `No songs yet` | `Нет песен` |
| `no_songs_hint` | `添加音乐文件夹后会自动导入歌曲` | `Add a music folder to import songs automatically` | `Добавьте папку с музыкой — песни импортируются автоматически` |
| `add_songs` | `添加歌曲` | `Add songs` | `Добавить песни` |
| `no_results` | `没有找到匹配的歌曲` | `No matching songs found` | `Песни не найдены` |
| `play` / `pause` / `previous` / `next` | `播放` / `暂停` / `上一首` / `下一首` | `Play` / `Pause` / `Previous` / `Next` | `Воспроизвести` / `Пауза` / `Предыдущая` / `Следующая` |
| `volume` / `mute` | `音量` / `静音` | `Volume` / `Mute` | `Громкость` / `Без звука` |
| `settings` / `settings_title` | `设置` / `设置` | `Settings` / `Settings` | `Настройки` / `Настройки` |
| `general` / `default_apps` / `library` / `sound` / `language` | `常规` / `默认程序` / `音乐库` / `音效` / `语言` | `General` / `Default apps` / `Library` / `Sound` / `Language` | `Общие` / `Приложения по умолчанию` / `Медиатека` / `Звук` / `Язык` |
| `default_apps_hint` | `Windows 要求你本人在系统设置中确认默认应用，FlashMusic 无法代替你修改。` | `Windows requires you to confirm default apps in its own settings. FlashMusic cannot change them for you.` | `Windows требует подтвердить приложения по умолчанию в собственных настройках. FlashMusic не может изменить их за вас.` |
| `default_apps_formats` | `支持的音频格式` | `Supported audio formats` | `Поддерживаемые форматы` |
| `default_yes` | `FlashMusic 已是默认` | `FlashMusic is the default` | `FlashMusic — приложение по умолчанию` |
| `default_none` | `未关联` | `Not associated` | `Не связано` |
| `default_by_tpl` | `当前默认：{name}` | `Current default: {name}` | `Сейчас по умолчанию: {name}` |
| `default_apps_unavailable` | `无法读取当前默认程序` | `Unable to read current defaults` | `Не удалось прочитать текущие настройки` |
| `set_as_default` | `设为默认音乐播放器` | `Set FlashMusic as default` | `Сделать FlashMusic приложением по умолчанию` |
| `refresh_status` | `重新检测` | `Re-check` | `Проверить снова` |
| `default_apps_note` | `如果打开的是通用页面，请在列表中找到 FlashMusic。` | `If the generic page opens, find FlashMusic in the list.` | `Если открылась общая страница, найдите FlashMusic в списке.` |
| `default_apps_open_failed` | `无法打开 Windows 默认应用设置，请从系统设置中手动进入。` | `Could not open Windows default app settings. Please open Settings manually.` | `Не удалось открыть настройки приложений по умолчанию. Откройте их вручную.` |
| `language_hint` | `界面语言即时生效；「跟随系统」按系统显示语言自动选择，设置会自动保存。` | `Changes apply instantly. "Follow system" uses your system display language. Settings save automatically.` | `Язык меняется сразу. «Как в системе» использует язык системы. Настройки сохраняются автоматически.` |
| `watched_folders` / `add_folder` | `监控文件夹` / `添加文件夹` | `Watched folders` / `Add folder` | `Папки` / `Добавить папку` |
| `lyrics_folders` / `add_lyrics_folder` | `歌词文件夹` / `添加歌词文件夹` | `Lyrics folders` / `Add lyrics folder` | `Папки с текстами` / `Добавить папку с текстами` |
| `no_lyrics_folders_hint` | `添加歌词文件夹后，会按文件名自动匹配歌曲的 .lrc 歌词` | `Add lyrics folders to auto-match .lrc files to songs by file name` | `Добавьте папки с текстами — .lrc будут сопоставлены песням по имени файла` |
| `remove` / `rescan` / `clear_list` | `移除` / `重新扫描` / `清空列表` | `Remove` / `Rescan` / `Clear list` | `Удалить` / `Пересканировать` / `Очистить список` |
| `imported_songs_tpl` | `已导入 {count} 首歌曲` | `{count} songs imported` | `Импортировано песен: {count}` |
| `save` / `confirm` / `cancel` | `保存` / `确认` / `取消` | `Save` / `Confirm` / `Cancel` | `Сохранить` / `Подтвердить` / `Отмена` |
| `about` / `about_desc` | `关于` / `Windows 本地音乐播放器` | `About` / `Windows local music player` | `О программе` / `Локальный аудиоплеер для Windows` |
| `theme` / `accent_color` | `主题` / `主题色` | `Theme` / `Accent color` | `Тема` / `Акцентный цвет` |
| `accent_hint` | `仅界面强调色即时跟随；托盘、任务栏、窗口与安装包图标是固定资源，不会随设置变化。` | `Only UI accents update instantly. Tray, taskbar, window and installer icons are fixed resources.` | `Сразу меняется только цвет интерфейса. Значки в трее, на панели задач, в окне, в установщике и ярлыке — фиксированные ресурсы.` |
| `custom_color` / `reset_color` | `自定义颜色` / `恢复默认` | `Custom color` / `Reset` | `Свой цвет` / `Сбросить` |
| `accent_violet..rose` | `紫罗兰/蓝/青/绿/琥珀/玫红` | `Violet/Blue/Cyan/Green/Amber/Rose` | `Фиолетовый/Синий/Голубой/Зелёный/Янтарный/Розовый` |
| `close_behavior` / `close_exit` / `close_tray` | `关闭窗口时` / `直接退出` / `最小化到托盘` | `On window close` / `Exit` / `Minimize to tray` | `При закрытии окна` / `Выход` / `Свернуть в трей` |
| `desktop_lyrics` / `desktop_lyrics_font_size` | `桌面歌词` / `歌词字号` | `Desktop lyrics` / `Lyric font size` | `Настенные тексты` / `Размер текста` |
| `desktop_lyrics_hint` | `在桌面显示当前句与下一句；默认鼠标穿透，需调整位置时从托盘菜单选择「调整歌词位置」。` | `Show the current and next line on your desktop. Mouse clicks pass through by default; use the tray menu to adjust its position.` | `Показывать текущую и следующую строку на рабочем столе. По умолчанию клики проходят насквозь; положение меняется в меню трея.` |
| `tray_adjust_lyrics` | `调整歌词位置` | `Adjust lyrics position` | `Положение текстов` |
| `tray_exit` | `退出` | `Exit` | `Выход` |
| `open_main` | `打开主界面` | `Open main window` | `Открыть окно` |
| `follow_system` / `dark` / `light` | `跟随系统` / `深色` / `浅色` | `Follow system` / `Dark` / `Light` | `Как в системе` / `Тёмная` / `Светлая` |
| `scanning` / `import_success_tpl` / `no_new_songs` | `正在扫描...` / `成功导入 {count} 首歌曲` / `没有发现新歌曲` | `Scanning...` / `Imported {count} songs` / `No new songs found` | `Сканирование...` / `Импортировано песен: {count}` / `Новых песен не найдено` |
| `confirm_clear` / `save_failed` | `确定要清空播放列表吗？` / `保存失败，应用未退出，请重试` | `Clear the playlist?` / `Save failed. The app is still running. Please try again.` | `Очистить список воспроизведения?` / `Не удалось сохранить. Приложение не закрыто, попробуйте ещё раз.` |
| `mode_sequential..shuffle` | `顺序播放` / `列表循环` / `单曲循环` / `随机播放` | `Sequential` / `Loop all` / `Loop one` / `Shuffle` | `По порядку` / `Повтор всех` / `Повтор одной` / `Перемешать` |
| `eq_bypass` / `eq_bypass_hint` | `旁通` / `旁通时推子不可调，声音绕过均衡器` | `Bypass` / `While bypassed, sliders are disabled and audio skips the equalizer` | `Обход` / `При обходе ползунки недоступны, звук минует эквалайзер` |
| `eq_presets` / `eq_save_current` / `eq_preset_name` | `预设` / `保存当前` / `预设名称` | `Presets` / `Save current` / `Preset name` | `Пресеты` / `Сохранить текущий` / `Название пресета` |
| `eq_preset_exists` / `eq_preset_limit` | `已有同名预设` / `最多保存 20 个预设` | `A preset with this name already exists` / `Up to 20 presets can be saved` | `Пресет с таким названием уже есть` / `Можно сохранить до 20 пресетов` |
| `eq_delete_preset` / `eq_reset_flat` | `删除预设` / `重置为平坦` | `Delete preset` / `Reset to flat` | `Удалить пресет` / `Сбросить на плоский` |
| `eq_flat..vocal` | `平坦/流行/摇滚/爵士/人声` | `Flat/Pop/Rock/Jazz/Vocal` | `Плоский/Поп/Рок/Джаз/Вокал` |

---

## 3. 本步单元测试要求

为全部 7 个 `utils` 子模块与 `i18n` 编写完整单测（尤其覆盖：`id` 命中 `"Imagine Dragons"`、`bb` 不命中 `"BIGBANG"`、繁体 `"夜曲"` 简拼 `"yq"` 命中、LRC `[offset:+500]` 延后 `0.5s`、`replace_track_id` 顺序不变、`taskbar_accent_color` 深浅背景自动收敛），运行 `cargo test`、`cargo clippy -- -D warnings` 通过后立即提交。
