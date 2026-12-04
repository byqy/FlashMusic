# Step 06：无边框窗口缩放拖拽、自定义标题栏与 5 态面板平滑轨道

> **目标**：为无边框主窗口补齐原生四边四角缩放与圆角阴影，实现 `36px` 自定义标题栏（含居中伸缩搜索框、防失焦清空/定位、最大化还原图标同步），并实现横向三面板 5 态平滑推挤轨道。  
> **提交信息**：`feat: 实现自定义无边框标题栏、居中伸缩搜索框与5态面板轨道`

---

## 1. 无边框主窗口的拖拽缩放与圆角（`src/win/mod.rs`）

无系统标题栏窗口（`decorations: false`）在 Windows 上需要注意两点体验细节：
1. **Win11 原生窗口圆角与阴影（Win10 自动静默兼容）**：
   主窗口与迷你窗口打开后，通过 `iced::window::run_with_handle(id, |handle| ...)` 提取 Win32 `HWND`：
   - 调用 `DwmSetWindowAttribute(hwnd, DWMWA_WINDOW_CORNER_PREFERENCE, &DWMWCP_ROUND, 4)`（Win11 自动获得系统级圆角与柔和边框阴影，Win10 返回错误码直接忽略，零副作用）。
2. **窗口边缘 `5px` 拖拽缩放支持**：
   - 方案一（纯 Iced 零钩子，优先推荐）：在主窗口根视图 `stack!` 最外层四周边缘放置透明 `5px` 宽/高的 `mouse_area` 边框带（上、下、左、右、左上、右上、左下、右下 8 个方向），设置对应鼠标指针样式（`mouse::Interaction::ResizingHorizontally` 等），按下时触发 `iced::window::drag_resize(main_id, Direction::...)`！
   - 注意：当窗口处于最大化状态（`is_maximized == true`）时隐藏这 8 条边缘缩放带。

---

## 2. 实现 `src/ui/views/title_bar.rs`（`36px` 标题栏与伸缩搜索框）

### 2.1 三段式水平居中布局（高度固定 `36.0`）
使用 `row![left_region, center_region, right_region]`：
- `left_region`（`Length::FillPortion(1)`）：
  - 包裹在 `mouse_area` 中：左键按下触发 `window::drag(main_id)`，**双击触发 `window::toggle_maximize(main_id)`**；
  - 内部左内边距 `8px`，间距 `9px`：
    1. `Logo`：用 `14×14` `Canvas` 绘制圆角 `4px`、135° 线性渐变（`brand_from` 左上 `(0,0)` → `brand_to` 右下 `(14,14)`）；
    2. 文本 `"FlashMusic"`（`12px` SemiBold）。
- `center_region`（`Length::Shrink`，仅当 `!show_settings && state.search_visible()` 时渲染）：
  - **伸缩宽度动画**：
    - 展开目标宽：`target_expanded = (window_width * 0.38).clamp(200.0, 340.0)`；
    - 收起目标宽：`target_collapsed = (target_expanded * 0.5).max(120.0)`；
    - 当前是否展开：`is_expanded = search_expanded || !state.search_query.is_empty()`；
    - 用 `180ms` 线性/缓动插值平滑驱动当前渲染宽度 `current_search_w`。
  - **防失焦核心交互（复刻 `AGENTS.md` 第 13 条铁律）**：
    - 在 Iced 中，点击搜索框右侧的「清空按钮」(`Message::ClearSearch`) 和「定位当前歌曲按钮」(`Message::LocateCurrent`) 是直接分发 `Message` 的，不会在 `mousedown` 与 `mouseup` 之间因 DOM 重排吞掉点击！
    - 处理 `Message::ClearSearch`：清空 `state.search_query`，保持 `search_expanded = true`，并调用 `iced::widget::text_input::focus(search_input_id())` 保持输入框焦点；
    - 处理 `Message::LocateCurrent`：
      1. 调用 `state.switch_to_track_source()`（无条件切回播放来源视图并清空 `search_query`）；
      2. 若 `show_settings == true`，自动置 `show_settings = false`；
      3. **释放输入框键盘焦点**（以免后续按空格/左右键被输入框当文字吞掉），但**保持 `search_expanded` 在点击前的值不变**（不触发收窄跳动）；
      4. 计算目标歌曲在 `filtered_tracks` 中的行号 `row_idx`，调用 `scrollable::scroll_to` 将其平滑滚到列表视口正中央！
    - 当用户在搜索框外部空白区域点击（或按 `Esc`）且 `search_query.is_empty()` 时，将 `search_expanded` 置 `false` 收窄回一半宽度。
- `right_region`（`Length::FillPortion(1)`）：
  - 左侧空白弹性区同样支持 `window::drag` 与双击最大化；
  - 右端排列：设置齿轮按钮（`30×30`，圆角 `6px`）→ `1×14` 分隔竖线（左右各 `6px` 间距）→ 最小化（`36×36`）→ 最大化/还原（`36×36`，订阅 `window::resize_events()` 同步 `window::get_maximized(main_id)` 切换单框与双叠框图标及三语 tooltip）→ 关闭按钮（`36×36`，悬停 `#e81123` 红底白叉，点击走统一关闭落盘流程）。

---

## 3. 实现 5 态面板平滑推挤轨道（`src/ui/mod.rs` 主体区）

严格按 `docs/DESIGN.md` 第 2.3 节状态表实现横向三面板轨道：

1. **计算三块面板的目标像素宽度**（设主窗口当前逻辑内宽为 `total_w`）：
   - `target_w_playlists = if state.side_content == SideContent::Playlists { 250.0 } else { 0.0 }`
   - `target_w_songs = if !state.main_is_lyrics { total_w - target_w_playlists } else if state.side_content == SideContent::Songs { 250.0 } else { 0.0 }`
   - `target_w_lyrics = if !state.main_is_lyrics { 0.0 } else if state.side_content == SideContent::None { total_w } else { total_w - 250.0 }`
2. **`280ms ease` 宽度过渡动画**：
   - 在 `App` 中保存动画插值器 `anim_w_playlists`、`anim_w_songs`、`anim_w_lyrics`；
   - 当目标宽度变化时记录起始值与 `Instant::now()`，在 `280ms` 窗口内以 `16ms` 帧率按三次缓动更新各面板 `Length::Fixed(w)`，保证最后三者之和恒等于 `total_w`（无 1px 抖动缝隙！）；动画结束后停止帧定时订阅（恢复 `0% CPU`）。
   - 任一面板当前动画宽度 `< 2.0` 时不渲染其内部重组件。
3. **边缘把手槽（`.panel-gutter` 固定宽 `16px`）**：
   - 与内容区同级排列（绝不遮盖列表右侧 `8px` 滚动条！）；
   - 使用 `mouse_area` 跟踪鼠标当前悬停在哪块面板上（`hovered_panel: Option<PanelKind>`），悬停在该面板时淡入该面板左/右槽内的 `SidebarHandle`（高 `68px` 热区），离开时隐藏。
   - 歌单侧栏与紧凑歌曲侧栏展开时，在其右侧分界处绘制 `1px` 宽 `palette.accent_soft` 竖向分隔线（收起宽度为 0 时不绘制，防止残留 1px 偏移）。

---

## 4. 本步验证标准

运行 `cargo run`：
1. 拖动标题栏移动窗口、拖四边四角缩放窗口（最小被限制在 `600×400`）、双击标题栏最大化与还原图标实时切换；
2. 点击搜索框平滑展开，失焦空词收窄，`Ctrl+F` 聚焦搜索框，`Ctrl+,` 切换设置占位视图；
3. 点击各面板边缘梯形把手，完整遍历状态 `1 ↔ 2`、`1/2 → 4`、`4 ↔ 3`、`4 ↔ 5`、`5 → 2`、`4 → 1`，切换丝滑无闪烁。
跑通 `cargo fmt --check`、`cargo clippy -- -D warnings`、`cargo test` 后立即提交 Commit。
