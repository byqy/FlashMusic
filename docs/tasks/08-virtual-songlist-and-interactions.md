# Step 08：虚拟滚动歌曲列表、紧凑浮条、跑马灯、拖拽排序与歌单菜单

> **目标**：实现高性能 `src/ui/views/song_list.rs`，支持万首曲库虚拟滚动零卡顿、普通模式与 `250px` 紧凑侧栏双密度布局、长歌名整数像素往返跑马灯、六点手柄拖拽排序、「添加到下一曲」300ms 确认动效、`168px` 歌单归属 Toggle 菜单与磁盘文件行内重命名。  
> **提交信息**：`feat: 实现虚拟滚动歌曲列表、拖拽排序、跑马灯与行内操作体系`

---

## 1. 视口虚拟滚动算法（彻底根治大列表卡顿！）

**严禁把几千首 `filtered_tracks` 一次性塞进 `Column`！** 必须按视口偏移量切片：

1. 标准行高常量：`const ROW_HEIGHT: f32 = 34.0;`（若某行处于 `renaming_id` 且带错误文案，高度为 `52.0`，其余全为 `34.0`）。
2. 在 `scrollable(rows_column).id(song_list_scroll_id()).on_scroll(Message::SongListScrolled)` 中记录：
   - `scroll_y = viewport.absolute_offset().y`
   - `viewport_h = viewport.bounds().height.max(600.0)`
3. 每次渲染 `view` 时计算可见区间（上下各多留 6 行缓冲）：
   ```rust
   let total = filtered.len();
   let first = (scroll_y / ROW_HEIGHT).floor() as usize;
   let start = first.saturating_sub(6).min(total);
   let count = (viewport_h / ROW_HEIGHT).ceil() as usize + 12;
   let end = (start + count).min(total);

   let top_spacer_h = (start as f32) * ROW_HEIGHT;
   let bottom_spacer_h = ((total - end) as f32) * ROW_HEIGHT;
   ```
4. 列表列由 `Space::with_height(top_spacer_h)` + `filtered[start..end]` 的行组件 + `Space::with_height(bottom_spacer_h)` 组成。无论导入 500 首还是 20,000 首歌曲，每帧始终只构建约 25 个轻量组件，内存与帧率恒定！
5. **平滑居中滚动 `scroll_to_current()`**：
   当触发定位当前曲或（在浏览播放来源视图时）自动跟随切歌时，找到 `current_id` 在 `filtered` 中的下标 `idx`：
   - 目标偏移 `target_y = (idx as f32 * ROW_HEIGHT - viewport_h * 0.5 + ROW_HEIGHT * 0.5).max(0.0)`；
   - 启动 `250ms` 缓动任务驱动 `scrollable::scroll_to(song_list_scroll_id(), AbsoluteOffset { x: 0.0, y })`。

---

## 2. 歌曲行视觉与交互细节（普通模式 vs `compact` 紧凑模式）

### 2.1 当前曲高亮与前置图标位（`lead-icon`）
- 预计算 `favorite_set: HashSet<&str>`（将每行收藏判断降为 `O(1)`！）；
- `is_source_here = is_playback_source_view(playing_from, active_view, current_track.is_some())`；
- `is_current_here = is_source_here && current_id == Some(&track.id)`（**预览非来源歌单/收藏时必为 `false`！**）；
- **前置图标位（`14×14`）**：
  - 当 `!is_hovered && !is_dragging_this && !is_current_here` 时：**完全不渲染该节点**（连 `8px` 间距都不产生，歌名紧贴行左内边距！）；
  - 当 `is_hovered || is_dragging_this` 时：渲染 `IconKind::DragSixDots` 六点拖拽手柄（鼠标样式设为 `Grab` / `Grabbing`）；
  - 否则（仅 `is_current_here` 未悬停）：渲染 `PlayingBars(12.0)`。

### 2.2 六点手柄 Pointer 拖拽排序
1. 在六点手柄上按下左键（非重命名态）：记录 `dragging_track_id = Some(track.id.clone())`；
2. 订阅全局鼠标移动与释放事件：
   - 鼠标移动时：根据鼠标在列表容器内的相对 Y 坐标 `(cursor_y - list_rect.y + scroll_y) / ROW_HEIGHT` 直接算出命中的行索引 `hit_idx`，设 `drop_target_id = filtered.get(hit_idx).map(|t| t.id.clone())`；
   - 源行整体文字与背景透明度乘以 `0.45`；目标行（`drop_target_id == Some(&track.id) && drag_id != Some(&track.id)`）顶部绘制 `left: 8px, right: 8px, height: 2px` 的 `palette.accent` 圆角高亮插入线；
   - 左键松开时：若 `from_id != to_id`，调用 `state.move_track_to_id(&from_id, &to_id)`（全部歌曲视图改 `tracks` 顺序并重算 `current_index`，歌单/收藏视图只改各自 `id` 数组顺序，搜索过滤下按 `id` 定位绝不错位！）并立即 `persist()`；窗口失焦时取消拖拽不提交。

### 2.3 六枚行操作按钮与「添加到下一曲」300ms 动效
按钮顺序严格固定为：
1. **添加到下一曲 (`IconKind::PlayNext`)**：
   - 点击调用 `state.play_next_track(&track.id)`（只登记 `next_up_id` + `next_up_view_id`，不改任何列表顺序、不落盘）；
   - 同时记录瞬时动效状态 `next_confirm = Some(NextConfirmAnim { track_id, started_at: Instant::now() })`（持续 `300ms`）：
     - 在按钮中心用 `Canvas` 叠加绘制：① `0~220ms` 按钮图标缩放 `0.86 → 1.08 → 1.0` 回弹；② `0~280ms` `20px` 圆环从 `0.5x` 扩散到 `1.9x` 淡出（`2px` `accent` 描边）；③ `0~280ms` `18×18` 实心 `accent` 圆底 + `11px` 白色对勾徽标向上漂浮 `-22px` 淡出。连续点击同一首会重置 `started_at` 重新播放动画。
2. **收藏按钮 (`HeartIcon` `16px`)**：已收藏常驻 `accent` 实心，点击 `toggle_favorite(&track.id)`。
3. **添加到歌单 (`IconKind::Bookmark`)**：点击打开/关闭 `168px` 歌单菜单。
4. **打开所在目录 (`IconKind::OpenFolder`)**：异步调用 `reveal_in_folder(&track.path)`。
5. **重命名文件 (`IconKind::RenamePencil`)**：进入行内磁盘改名态（关闭紧凑浮条，输入框预填 `track.title` 并全选聚焦；按 `Enter` 或点勾提交 `rename_track_file`，按 `Esc` 或点叉取消；**禁止失焦自动保存**！）。
6. **移除按钮**（**仅当 `!state.is_favorites_view()` 时渲染！**）：歌单视图显示 `IconKind::RemoveMinus`（移出歌单），全部歌曲视图显示 `ActionIcon::Cross`（悬停 `#e81123`，从曲库移除但**不删磁盘文件**）。
- **防误触**：所有操作按钮点击/双击均独立消费消息，不得触发行双击播放！

### 2.4 `250px` 紧凑模式（`compact = true`）专属交互
1. **行外纵向悬浮操作条 (`float-actions`)**：
   - 悬停某行时记录该行在主窗口内的屏幕矩形 `row_bounds`；
   - 在主窗口根 `stack!` 顶层浮出纵向排列的 6 枚按钮浮条（内边距 `3px`，圆角 `8px`，`bg_elevated` 底 + `1px border` + 阴影）：
     - **右边缘严格对齐所悬停条目的右边缘**（即 `float_right = row_bounds.right()`，绝不跟随鼠标 X 坐标左右乱晃！）；
     - 顶边与 `row_bounds.y` 对齐，并限制在 `[8.0, window_h - bar_h - 8.0]` 内；
   - 鼠标移出该行时启动 `150ms` 延迟关闭定时器，若期间鼠标移入 `float-actions` 则取消关闭，移出 `float-actions` 再延迟 `150ms` 关闭；列表发生滚动或面板切换时立即关闭。
   - 面板 `280ms` 宽度过渡完成时（`320ms` 后）及窗口缩放时自动重算行右边缘坐标。
2. **长歌名整数像素往返跑马灯**：
   - 悬停紧凑行时，时长文字显示在 `right: 40px` 处，歌名可用宽度让出 `68px`；
   - 测量歌名真实像素宽度 `text_w` 与可用容器宽度 `avail_w`，调用 `marquee_metrics(text_w, avail_w)`：
   - 若返回 `Some({ distance, duration })`（溢出 `> 2px`），用裁剪 `Canvas` 绘制歌名，按周期 `duration` 往返（前 16% 停在 `0px`，中间平滑过渡到 `-distance` **四舍五入整数像素**，末 16% 停在 `-distance` 再折返），鼠标移开或列表滚动立即清零复位！

---

## 3. `168px` 歌单归属 Toggle 弹出菜单

在主窗口根 `stack!` 顶层按按钮坐标定位渲染（宽 `168px`，圆角 `8px`，`bg_elevated` 底，内边距 `6px`；若按钮下方剩余高度 `< 150px` 则在按钮上方弹出）：
- 标题：`t.add_to_playlist`（`10px` `text_tertiary`）；
- 歌单列表（最大高 `168px` 可滚动）：每项高 `26px`，左歌单名，右在已包含该曲时显示 `13px` `accent` `ActionIcon::Check`；
  - 悬停 tooltip：已包含显示 `t.remove_from_playlist`，未包含显示 `t.add_to_playlist`；
  - 点击调用 `state.toggle_playlist_track(&pl.id, &menu_track_id)` 并关闭菜单！
- 底部 `"+ 新建歌单"`：点击就地展开 `24px` 输入框 + `InlineConfirm`（宽 `168px` 不变，输入框自适应剩余宽度）；确认后新建歌单并调用 `add_to_playlist` 加入当前歌曲后关闭菜单；点叉只收起输入框、菜单保持打开；点击菜单外部任意区域关闭菜单。

---

## 4. 空状态展示规则

当 `filtered_tracks.is_empty()` 时居中显示：
- `64×64` `IconKind::EmptyMusic`（`50%` 透明 `text_tertiary`）；
- 主标题：有搜索词 → `t.no_results`；收藏视图 → `t.empty_favorites`；歌单视图 → `t.empty_playlist`；全部歌曲 → `t.no_songs`；
- 副标题（仅无搜索词时显示对应 Hint）；
- **「＋ 添加歌曲」实心主题色按钮**：仅当 `state.tracks.is_empty() && state.search_query.trim().is_empty()` 时显示，点击打开设置页并直接落到 `"library"`（音乐库）分组！

---

## 5. 本步验证标准

测试虚拟列表滚动、紧凑侧栏悬浮条右边缘对齐、长歌名整数像素跑马灯、六点手柄拖拽排序、下一曲 300ms 徽标动画、歌单 Toggle 加减与行内文件重命名。跑通 `cargo fmt --check`、`cargo clippy -- -D warnings`、`cargo test` 后立即提交 Commit。
