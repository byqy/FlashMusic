# Step 09：底部三段式播放控制栏、应用内双色扫描歌词面板与快捷键

> **目标**：实现 `src/ui/views/player_controls.rs` 与 `src/ui/views/lyrics_panel.rs`，精准还原进度条拖动时间气泡、48px 渐变圆形主播放键、曲目点击切换占满歌词、双色硬边界连续扫描卡拉 OK 歌词、360ms 可中断居中缓动滚动、上下 18% 渐隐遮罩及窗口内全局快捷键。  
> **提交信息**：`feat: 实现底部三段式播放控制栏、应用内双色扫描歌词面板与快捷键`

---

## 1. 实现 `src/ui/views/player_controls.rs`（底部控制区）

外层容器：背景 `palette.bg_controls`，顶边框 `1px solid palette.border`，内边距 `Padding { top: 12.0, right: 20.0, bottom: 16.0, left: 20.0 }`。

### 1.1 独立进度行（下间距 `14px`）
- 左时间（`34px` 宽，左对齐，`11px` `text_tertiary`）：若正在拖动进度条（`seeking == true`）显示 `format_time(seek_preview)`，否则显示 `format_time(state.position)`；
- 中间自定义进度条 `Canvas`（宽 `Length::Fill`，分配交互高 `20px` 便于鼠标点按，视觉轨道居中高 `4px`、悬停或拖动时过渡为 `6px`，圆角 `4px`）：
  1. 未播底轨：`palette.track_bg`；
  2. 已播填充（比例 `ratio`）：水平线性渐变 `palette.brand_from → palette.brand_to`；
  3. 圆形拇指：圆心在 `ratio * track_w`，常态直径 `12px`，悬停或拖动时放大至 `14.4px`，填充 `palette.accent`；
  4. **拖动悬浮时间气泡（仅 `seeking == true` 时绘制）**：在拇指正上方 `14px` 处绘制圆角 `4px`、`palette.bg_elevated` 底色气泡，内写 `10px` `text_primary` 预览时间（左右钳制防止超出轨道边缘）；
  5. **防回跳交互**：鼠标左键按下时置 `seeking = true`（暂停音频实时进度覆盖 UI），拖动实时更新 `seek_preview`，**仅在鼠标左键释放（`ButtonReleased`）时一次性调用 `audio.seek(seek_preview)` 并触发 500ms 节流持久化**！
- 右总时长（`34px` 宽，右对齐）：`format_time(state.duration)`。

### 1.2 三段式控制栏（`FillPortion(1) | Shrink | FillPortion(1)`）
1. **左区：曲目信息与点击切换占满歌词**：
   - 有当前曲时：`40×40` 图标区（`is_playing` 时居中显示 `PlayingBars(14.0)`，暂停时显示 `18px` `IconKind::MusicNote`，颜色 `accent`）+ `13px` SemiBold 单行省略歌名；
   - 整块包裹可点击按钮：悬停整体透明度降至 `0.75`，tooltip 显示 `t.lyrics`；点击触发 `Message::ToggleFullLyrics`（执行 `state.toggle_full_lyrics(show_settings)`，在当前布局/设置页与「状态 3 占满全宽歌词」间一键往返！）；
   - 无当前曲时：显示 `12px` `text_tertiary` 文案 `t.no_songs`（不可点击）。
2. **中区：播放三键（间距 `16px`，严格水平居中）**：
   - 上一首 / 下一首：`28×28` 按钮，图标 `18px` `text_secondary`（悬停变 `text_primary` 并微放大 `1.08x`，无当前曲时 `0.35` 透明度禁用）；
   - **主播放/暂停圆形按钮（`48×48`）**：用 `Canvas` 绘制完美抗锯齿实心圆，填充 135° 线性渐变 `brand_from → brand_to`，下方绘制柔和投影光晕（常态 `blur 14px, alpha 0.35`，悬停半径放大 `1.06x` 且光晕增强至 `alpha 0.50`），中心绘制 `20px` 纯白 `#ffffff` `IconKind::Play` 或 `IconKind::Pause`。
3. **右区：单按钮四态模式 + 音量控制（右对齐，间距 `14px`）**：
   - 模式按钮（`30×30`，圆角 `6px`）：文字颜色 `accent`，悬停底 `accent_soft`，居中显示 `state.mode.icon()`（`⇢` / `⟳` / `⟳¹` / `⇄`），tooltip 显示当前模式三语名称，点击循环切换并立即 `persist()`；
   - 音量组合（间距 `6px`）：
     - 喇叭图标按钮（`24×24`）：`volume > 0.5` 显示 `VolumeHigh`、`volume > 0.0` 显示 `VolumeLow`、`volume == 0.0` 显示 `VolumeMute`；点击在 `0.0` 与 `0.7` 间切换；
     - 音量滑轨 `Canvas`（宽 `56px`，轨道高 `4px` 悬停/拖动 `6px`，填充色 `accent`，拇指 `10px` 悬停/拖动 `13px`），支持点击与按住拖动（500ms 节流持久化）；
     - 百分比数值（宽 `20px`，`10px` `text_tertiary`）：仅当鼠标悬停在整个音量组合区域或正在拖动音量时显示 `(volume * 100.0).round() as u32`，其余时刻透明隐藏（保留 `20px` 占位防止布局抖动！）。

---

## 2. 实现 `src/ui/views/lyrics_panel.rs`（应用内双色连续扫描歌词面板）

### 2.1 双色硬边界连续扫描与上下 18% 渐隐遮罩核心技法

在原生 2D 渲染中，无需任何复杂着色器即可实现**比浏览器 CSS 更精准、零锯齿**的卡拉 OK 扫描与边缘渐隐：

1. **顶部标题栏（高 `40px`，左右内边距 `20px`）**：显示 `13px` SemiBold `text_secondary` 当前曲标题。
2. **歌词主体自定义视口（建议整体使用一个填满剩余空间的交互式 `Canvas` 或 `scrollable` + 行级 `Canvas`）**：
   > **强烈推荐直接使用单个全区域 `LyricsCanvas` 自绘滚动视口**（代码不到 180 行，且天然支持 `360ms` 可中断平滑居中滚动、鼠标滚轮滚动、点击任意行跳转、精确字号插值、双色裁剪扫描与上下 18% 渐隐遮罩，零组件嵌套限制！）：
   - **行高固定 `50.0 px`**，首行前与末行后各留 `0.45 * viewport_h` 空白高度；
   - **切行同步 360ms 动画（复刻原版方案 C）**：
     - 当 `active_index` 变化时，记录 `prev_active_index`、`scroll_start_y`、`scroll_target_y = active_idx as f32 * 50.0`（使当前行正好位于视口垂直正中心！）以及 `anim_started_at = Instant::now()`（若上一段动画未播完，从当前实时 `scroll_y` 无缝重起跑，等价于原版 `cancelAnimationFrame` 可中断缓动！）；
     - 曲线函数：`ease_out_cubic(p) = 1.0 - (1.0 - p).powi(3)`，时长 `360ms`；
     - 字号同步过渡：进入激活态的行字号按 `15.0 + 6.0 * ease(p)` 从 `15px` 平滑过渡到 `21px`，退出激活态的旧行从 `21px` 退回 `15px`；由于每行槽位固定 `50px` 高，字号放大**绝不挤动上下行**！
   - **当前行双色硬边界连续裁剪扫描**：
     - 算出当前行文本总像素宽度 `text_w`（居中起点 `x0 = (canvas_w - text_w) * 0.5`）与扫描进度 `fill = lyric_fill_progress(position, cur.time, next_time)`（`0.0 ~ 1.0`）；
     - 分割横坐标 `split_x = x0 + text_w * fill`；
     - **第一遍裁剪（已唱部分）**：`frame.with_clip(Rectangle { x: x0, y: line_top, width: text_w * fill, height: 50.0 }, |f| { /* 在 (x0, center_y) 绘制完整字符串，颜色 palette.brand_to */ });`
     - **第二遍裁剪（未唱部分）**：`frame.with_clip(Rectangle { x: split_x, y: line_top, width: text_w * (1.0 - fill), height: 50.0 }, |f| { /* 在同一坐标 (x0, center_y) 绘制完整字符串，颜色 palette.text_tertiary */ });`
     - 两遍绘制使用完全相同的起点 `(x0, center_y)` 与字号，字形在 `split_x` 处严丝合缝，连续推进无任何逐字跳变！
   - **邻行透明度层次**：距离当前行 `1` 行的透明度 `0.55`，距离 `>= 2` 行的透明度 `0.32`；鼠标悬停某行时透明度提至 `1.0`、颜色变 `palette.text_secondary`，左键点击该行立即触发 `Message::SeekTo(line.time)`！
   - **上下 `18%` 垂直渐隐遮罩**：
     - 在绘制完所有可见歌词行后，在 `Canvas` 顶部 `[0, 0.18 * h]` 绘制从 `palette.bg_primary`（alpha `1.0`）到透明（alpha `0.0`）的线性渐变矩形；在底部 `[0.82 * h, h]` 绘制从透明（alpha `0.0`）到 `palette.bg_primary`（alpha `1.0`）的线性渐变矩形！数学上与原版 CSS `mask-image` 像素级 100% 等价！

---

## 3. 窗口内全局快捷键（`App::subscription` 键盘监听）

仅在主窗口聚焦时响应（非全局系统热键）：
- `Ctrl + ,`：切换打开/关闭设置页（`show_settings = !show_settings`）；
- `Ctrl + F`：聚焦标题栏搜索框并置 `search_expanded = true`；
- 屏蔽 `ContextMenu` 键与 `Shift + F10`；
- 以下快捷键仅在**当前无文本输入框处于聚焦编辑态**且 **`!show_settings`** 时触发：
  - `Space`：播放 / 暂停（`toggle_play()`）；
  - `ArrowLeft` / `ArrowRight`：上一首 `prev()` / 下一首 `next()`；
  - `ArrowUp` / `ArrowDown`：若鼠标当前未悬停在可滚动的歌曲列表或歌词区域内，则调节音量 `+0.05` / `-0.05`（悬停在可滚动列表内时保留滚轮/方向键滚动习惯）。

---

## 4. 本步验证标准

导入音频与 `.lrc` 歌词播放：验证进度拖动时间气泡、点击左下角歌名进退全宽歌词、卡拉 OK 双色硬边界连续扫描、切行 360ms 居中滚动与点击歌词行跳转、以及全部快捷键。跑通 `cargo fmt --check`、`cargo clippy -- -D warnings`、`cargo test` 后立即提交 Commit。
