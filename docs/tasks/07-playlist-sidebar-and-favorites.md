# Step 07：歌单侧栏、收藏虚拟视图与删除 6 秒撤销交互

> **目标**：完整实现 `src/ui/views/playlist_sidebar.rs`，1:1 复刻「全部歌曲 + 收藏虚拟视图 + 用户歌单列表」、单击浏览与双击起播解耦、动态音柱来源指示、内联新建/重命名，以及删除歌单后的底部 6 秒可撤销浮条。  
> **提交信息**：`feat: 实现歌单侧栏、收藏虚拟视图与删除6秒撤销交互`

---

## 1. 界面结构与尺寸参数（严格对照 `docs/DESIGN.md` 第 3.2 节）

侧栏容器宽 `250px`（由外层 5 态面板轨道控制），背景 `palette.bg_primary`，内边距 `Padding { top: 8.0, right: 8.0, bottom: 10.0, left: 8.0 }`，纵向排列四块区域：

1. **固定项 1：「全部歌曲」**（高 `30px`，圆角 `6px`，左右内边距 `7px`，间距 `7px`）：
   - 激活条件：`state.active_playlist_id.is_none()`（底色 `accent_soft`，字色与图标色 `accent`）；
   - 前置图标（`14×14`）：若 `is_playback_source_view(playing_from, None, has_current)` 为真则显示 `PlayingBars(12.0)`，否则显示 `IconKind::MusicNote`；
   - 右侧计数：`state.tracks.len()`（`10px` `text_tertiary`，激活时 `accent` 75% 透明度；**悬停时不隐藏计数**）。
   - 交互：**单击** `set_active_playlist(None)`（保留搜索词！）；**双击** `play_view(None)`。

2. **固定项 2：「收藏」虚拟视图**（同规格高 `30px`）：
   - 常量 ID：`FAVORITES_VIEW_ID`（`"__favorites__"`）；
   - 激活条件：`state.active_playlist_id.as_deref() == Some(FAVORITES_VIEW_ID)`；
   - 前置图标（`14×14`）：若为当前播放来源显示 `PlayingBars(12.0)`；否则显示 `HeartIcon`（当处于收藏视图时为实心 `HeartFilled`，否则为描边 `HeartOutline`）；
   - 右侧计数：`state.favorite_track_ids.len()`（无重命名/删除按钮，悬停不隐藏计数）；
   - 交互：**单击** `set_active_playlist(Some("__favorites__"))`；**双击** `play_view(Some("__favorites__"))`。

3. **歌单分组标题与可滚动用户歌单列表**：
   - 分组小标题：`t.playlists`，内边距 `top: 12.0, right: 7.0, bottom: 5.0, left: 7.0`，字号 `10px`，颜色 `text_tertiary`。
   - 滚动区（`Length::Fill`，行间距 `1px`）：遍历 `state.playlists`：
     - **编辑重命名态（`editing_playlist_id == Some(&pl.id)`）**：
       - 自适应高度（最小 `30px`，上下内边距 `3px`）；
       - 第一行：`24px` 高输入框（最大 40 字符，`1px solid accent` 边框，自动全选聚焦，支持 `Enter` 提交、`Esc` 取消）+ 右侧 `InlineConfirm`；
       - 第二行（若有错误）：`10px` `#e81123` 红字错误提示（空名显示 `t.playlist_name`，重名显示 `t.playlist_exists`，失败时保持编辑态不静默丢失用户输入）。
     - **常规展示态**：
       - 前置图标（`14×14`）：若为播放来源显示 `PlayingBars(12.0)`，否则显示 `IconKind::Bookmark`；
       - 歌单名：单行省略；
       - 右侧区域：
         - **未悬停时**：显示 `pl.track_ids.len()` 数量；
         - **鼠标悬停该歌单项时**：隐藏曲目数，显示两个 `24×24`（圆角 `5px`，图标 `15px`）按钮：**重命名铅笔按钮**（点击进入重命名态）与**删除垃圾桶按钮**（悬停字色变 `#e81123`，点击立即触发删除并生成 6 秒撤销记录）。
       - **防双击误播铁律**：在重命名按钮、删除按钮以及编辑态输入框上点击/双击时，**绝不可冒泡触发歌单项的 `play_view` 双击起播**！

4. **侧栏底部区（`side-footer`，上内边距 `6px`）**：
   - **删除歌单 6 秒撤销浮条（当 `state.deleted_playlist_undo` 未过期时显示）**：
     - 圆角 `6px`，背景 `palette.bg_elevated`，内边距 `top: 5.0, right: 6.0, bottom: 5.0, left: 8.0`，下外边距 `6px`；
     - 左侧单行省略文本（`11px` `text_secondary`）：`t.playlist_deleted(&record.playlist.name)`；
     - 右侧按钮（高 `20px`，左右内边距 `6px`，圆角 `4px`，底 `accent_soft`，悬停 `accent_soft_hover`，字 `11px` `accent`）：`t.undo`；
     - 点击「撤销」：按原 `index` 插回 `playlists`（深拷贝 `track_ids`），若 `record.was_active` 则恢复 `active_playlist_id = Some(id)`，**若 `record.was_source` 则恢复 `playing_from_playlist_id = Some(id)`**，清除定时器并立即 `persist()`！
     - 6 秒到期后由定时订阅自动清空 `deleted_playlist_undo`。
   - **新建歌单入口**：
     - 默认态：高 `28px` 按钮 `"＋ " + t.new_playlist`（`12px` `text_tertiary`，悬停底 `hover` + 字 `accent`）；
     - 创建态：`24px` 输入框（占位符 `t.playlist_name`，最大 40 字符，`Enter` 提交、`Esc` 取消）+ `InlineConfirm` + 错误红字；
     - 注意：输入纯空白点确认时直接取消收起（不报错）；重名时报错 `t.playlist_exists`；创建成功后自动切换到新歌单视图 `set_active_playlist(Some(new_id))`！

---

## 2. 双击检测实现提示（Iced 0.13）

在 Iced 0.13 中，`mouse_area(item_widget).on_press(Message::SidebarItemClicked(view_id)).on_double_click(Message::SidebarItemDoubleClicked(view_id))` 原生支持双击事件！
- 单击立即切换 `active_playlist_id`（用户感知零延迟）；
- 双击紧接着触发 `play_view(view_id)`（因为 `play_view` 本身的第一步也是切换到 `view_id` 并起播第一首或随机一首，单击先执行一次 `set_active_playlist` 完全幂等、体验丝滑自然！空歌单双击只切视图，不中断当前正在播放的其他歌曲）。

---

## 3. 本步验证标准

1. 新建歌单（含空名收起、重名拦截、40 字截断）、重命名歌单、删除歌单并在 6 秒内点「撤销」还原位置与播放来源；
2. 单击「全部歌曲 / 收藏 / 歌单」只切浏览列表且保留标题栏搜索词；双击立即以该视图为播放队列起播，侧栏前置图标变为跳动的 `PlayingBars`。
跑通 `cargo fmt --check`、`cargo clippy -- -D warnings`、`cargo test` 后立即提交 Commit。
