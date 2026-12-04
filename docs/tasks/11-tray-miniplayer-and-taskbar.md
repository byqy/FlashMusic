# Step 11：系统托盘、320×190 迷你窗口、任务栏缩略图三键与安全退出闭环

> **目标**：实现 `src/win/tray.rs`（含 280ms 单双击分流、工作区防遮挡右键菜单与 Shell `WM_NULL` 协议）、`src/ui/views/mini_player.rs`（320×190 按需开关小窗）、`src/win/taskbar.rs`（`ITaskbarList3` 动态主题色 4×4 超采样三键）及退出前强制落盘机制。  
> **提交信息**：`feat: 实现系统托盘、320x190迷你播放器与任务栏缩略图控制栏`

---

## 1. 实现 `src/win/tray.rs`（系统托盘与通知区菜单协议）

### 1.1 编译期内嵌托盘图标与三语勾选菜单
1. 使用 `png::Decoder` 在启动时解码 `include_bytes!("../../assets/icons/32x32.png")` 得到 RGBA 像素，构造 `tray_icon::Icon::from_rgba(rgba, w, h)`（固定默认紫图标，绝不随主题色改变）。
2. 使用 `tray_icon::menu::{CheckMenuItem, Menu, MenuItem}` 创建三项右键菜单：
   - 索引 0 (`lyric-enabled`)：`CheckMenuItem` — `t.desktop_lyrics`
   - 索引 1 (`lyric-adjust`)：`CheckMenuItem` — `t.tray_adjust_lyrics`
   - 索引 2 (`quit`)：`MenuItem` — `t.tray_exit`
   - 当软件切换语言时，调用各菜单项的 `.set_text(...)` 即时更新右键菜单文案；当桌面歌词开关或解锁态变化时调用 `.set_checked(...)` 同步勾选态（状态唯一真源在 `PlayerState`）。
3. 构建 `TrayIconBuilder::new()`：
   - `.with_tooltip("FlashMusic")`
   - `.with_icon(icon)`
   - `.with_menu(Box::new(menu.clone()))`
   - **同时禁用原生左右键自动弹菜单**：`.with_menu_on_left_click(false)` 且 `.with_menu_on_right_click(false)`！

### 1.2 单双击分流与防遮挡任务栏右键菜单（核心踩坑红线！）
通过 `TrayIconEvent::set_event_handler` 将托盘点击事件转发到异步通道：
1. **左键单击（`MouseButton::Left, MouseButtonState::Up`）**：
   - 置位 `pending_single = true`，启动 `280ms` 延迟任务；
   - 到期后若 `pending_single` 仍为真且距离最近一次双击超过 `600ms`（过滤双击尾随 `Click`！），在托盘点击物理坐标 `(x, y)` 处弹出 `MiniPlayerWindow`（若已打开则重新定位并聚焦，**始终弹出不切换关闭**，防止与失焦关闭抢状态！）。
2. **左键双击（`DoubleClick { button: MouseButton::Left }`）**：
   - 记录 `last_double = Some(Instant::now())`，置 `pending_single = false`；
   - 关闭 `MiniPlayerWindow`，打开（或取消最小化）并聚焦 `MainWindow`！
3. **右键弹起（`MouseButton::Right, MouseButtonState::Up`）—— 防压任务栏手动弹出协议**：
   - 调用 `MonitorFromPoint(POINT { x, y }, MONITOR_DEFAULTTONEAREST)` + `GetMonitorInfoW` 获取托盘所在显示器的**工作区矩形 `rcWork`**（已自动排除上/下/左/右任意一侧的任务栏！）；
   - 将 `(x, y)` 夹紧进工作区内侧 `MENU_GAP = 4px`：`clamp_tray_menu_point(x, y, rcWork)`；
   - **菜单 Owner 窗口句柄铁律**：必须使用 `tray_icon.window_handle() as isize`（即 `tray-icon` 内部自建的隐藏通知窗口 `HWND`），**严禁使用可能已关闭/隐藏的主窗口 `HWND`**！
   - **通知区 Shell 两步强制协议（漏掉第 2 步会导致全系统鼠标左键失灵！）**：
     ```rust
     unsafe {
         let _ = SetForegroundWindow(menu_hwnd);
         let flags = TPM_LEFTALIGN | TPM_RETURNCMD | TPM_RIGHTBUTTON | TPM_WORKAREA;
         let cmd = TrackPopupMenuEx(hmenu, flags.0, left, top, menu_hwnd, None);
         // 关键收尾：必须立刻投递 WM_NULL 释放 Explorer 菜单鼠标捕获！
         let _ = PostMessageW(Some(menu_hwnd), WM_NULL, WPARAM(0), LPARAM(0));
         if cmd.0 != 0 {
             // 用 GetMenuItemID(hmenu, pos) 在 0..=2 反查命中的菜单项并发给 App::update
         }
     }
     ```

---

## 2. 实现 `src/ui/views/mini_player.rs`（`320 × 190` 迷你播放器窗口）

### 2.1 按需窗口生命周期（零后台闲置内存）
- 使用 `iced::window::open` 按需打开迷你窗口：
  - 逻辑尺寸固定 `320.0 × 190.0`，`resizable: false`，`decorations: false`，`level: window::Level::AlwaysOnTop`；
  - 位置计算：根据显示器 DPI 缩放与工作区 `rcWork`，水平居中于托盘点击点 `x - win_w / 2`、垂直贴在 `y - win_h` 上方，整体夹紧在 `[rcWork + 8px]` 内，绝不压任务栏；
  - 打开后在 `window::run_with_handle(mini_id, ...)` 中为该 `HWND` 加上 `WS_EX_TOOLWINDOW` 扩展样式（使其不在任务栏出现独立图标）及 Win11 圆角属性；
  - **失焦 `320ms` 自动收起**：监听 `window::Event::Unfocused` 针对 `mini_id` 启动 `320ms` 延迟定时器（若期间收到 `Focused` 则取消定时器，让托盘 `280ms` 单击重聚焦平稳衔接），到期调用 `window::close(mini_id)` 彻底释放小窗缓冲！
  - 注意：由于与主程序同属一个 `iced::daemon` 进程，迷你窗口直接读取 `&self.state` 渲染并发送 `Message`，**不创建第二个音频实例，也无需任何跨进程序列化广播**！

### 2.2 界面布局（严格对照 `docs/DESIGN.md` 与原 `MiniPlayer.vue`）
外层 `320×190`，背景 `palette.bg_controls`：
1. **顶部可拖拽标题栏（高 `30px`，内边距 `左 12px, 右 6px`）**：
   - 左 `"FlashMusic"`（`11px` SemiBold `text_secondary`），空白区按下调 `window::drag(mini_id)`；
   - 右上角唯一一枚 `22×22` 按钮 `IconKind::OpenMain`（`13px`，tooltip `t.open_main`，点击打开并聚焦主窗、关闭迷你窗；**小窗不设音量条与关闭叉**）。
2. **歌曲标题行**（内边距 `top: 2px, left/right: 14px`，`12px` SemiBold 单行省略）：有曲目显示 `track.title`，无曲目显示 `t.no_songs`。
3. **迷你进度行**（内边距 `top: 8px, left/right: 14px, bottom: 4px`，间距 `8px`）：左 `30px` 已播时间 + 中间 `4px` 高圆角渐变进度条（支持点击直接 `Seek`）+ 右 `30px` 总时长。
4. **底部三等分控制栏**（`FillPortion(1) | Shrink | FillPortion(1)`，内边距 `left/right: 12px, bottom: 10px`）：
   - 左列靠左：`26×26` 当前曲收藏按钮（`HeartIcon` `16px`，已收藏为 `accent` 实心，无当前曲时禁用）；
   - 中列严格居中（间距 `18px`）：上一首（`26×26`）+ **圆形渐变播放/暂停键（`36×36`，图标 `17px` 纯白）** + 下一首（`26×26`）；
   - 右列靠右：`24×24` 模式循环切换按钮（`15px` `accent` 字符图标）。

---

## 3. 实现 `src/win/taskbar.rs`（`ITaskbarList3` 任务栏缩略图工具栏）

当主窗口打开时（注意：若主窗口关闭隐藏到托盘再重新 `window::open` 打开新 `HWND` 时，对新 `HWND` 重新挂载一次即可！）：
1. 复用主线程在 `main()` 已初始化的 `COINIT_APARTMENTTHREADED` STA 套间（**严禁在每次更新图标/状态函数中重复调用 `CoInitializeEx` / `CoUninitialize`**！）；
2. 用 `4×4` 超采样抗锯齿在内存中生成 `32×32` 32位带 Alpha 通道的 `Prev`、`Play`、`Pause`、`Next` 四枚 `HICON`（颜色取 `taskbar_accent_color(&state.accent_color, system_prefers_dark)`）；
3. 调用 `ITaskbarList3::ThumbBarAddButtons` 注册三枚按钮（左上一首、中播放/暂停、右下一首），并用 `SetWindowSubclass` 拦截 `WM_COMMAND`（`HIWORD(wparam) == THBN_CLICKED`）将点击转发回 `App::update`，在 `WM_NCDESTROY` 时自动卸载子类化与释放 `HICON`；
4. 当播放状态、主题色/系统深浅色或界面语言变化时，分别调用 `ThumbBarUpdateButtons` 同步中间按钮图标、三键颜色与本地化 tooltip。

---

## 4. 窗口关闭与托盘安全退出闭环（防截断 `state.json`）

1. 在 `iced::daemon` 中配置主窗口 `exit_on_close_request: false`，通过订阅 `window::close_requests()` 拦截主窗口关闭按钮（及 `Alt+F4`）：
   - 先同步采样音频实时秒数（仅当 `!state.needs_resume && audio.has_active_track()` 时更新 `state.position`），取消待执行的节流保存定时器，立即执行同步原子落盘 `flush_persist()`；
   - 若落盘失败（返回 `Err`）：弹出原生错误框 `t.save_failed`，**保持窗口开启不退出**；
   - 若落盘成功：
     - 当 `state.close_behavior == "tray"` 时：调用 `window::close(main_id)` 关闭主窗口（`iced::daemon` 继续在后台运行，内存瞬间回落至 ~12MB！）；
     - 当 `state.close_behavior == "exit"` 时：销毁桌面歌词与托盘图标，调用 `iced::exit()` 干净退出进程。
2. 托盘右键点击「退出」：同样先执行 `flush_persist()`（附带 10 秒后台看门狗兜底线程，确认落盘后置位 `QUIT_CONFIRMED` 并 `iced::exit()`）。

---

## 5. 本步验证标准

1. 验证 `tray.rs` 坐标夹紧单元测试（任务栏在上下左右四侧时菜单与迷你小窗均不越界）；
2. 手动验证：关主窗最小化到托盘后音乐继续播放、左键单击托盘 280ms 弹出迷你窗且点外部自动收起、双击托盘恢复主窗、右键托盘弹菜单且点击桌面其他地方左键正常、悬停任务栏图标出现主题色三键并可切歌暂停。
跑通 `cargo fmt --check`、`cargo clippy -- -D warnings`、`cargo test` 后立即提交 Commit。
