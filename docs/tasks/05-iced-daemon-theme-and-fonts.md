# Step 05：Iced 0.13.1 守护进程窗口框架、系统字体、主题样式与公共矢量组件

> **目标**：搭建 `iced::daemon` 多窗口应用主循环，正确加载 Windows 内置中英俄字体，编写符合 **Iced 0.13.1 闭包样式规范** 的主题系统 `src/ui/theme.rs`、全局 SVG 图标库 `src/ui/icons.rs`，以及全项目复用的 `InlineConfirm`、`PlayingBars`、`SidebarHandle` 三个核心小组件。  
> **提交信息**：`feat: 搭建Iced守护进程窗口框架、主题配色与公共矢量组件`

---

## 1. Iced 0.13.1 防幻觉语法铁律（写代码前必看！）

> [!IMPORTANT]
> 编码 AI 极易混淆 `iced 0.10/0.12` 与 `iced 0.13.1` 的 API，请严格对照以下 **0.13.1 唯一合法写法**：

1. **守护进程启动写法（`src/main.rs`）**：
   ```rust
   #![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

   pub fn main() -> iced::Result {
       // 1. 先执行单实例检查（若已有实例运行则转发参数并退出）
       // 2. 在主线程初始化 COM STA（供 ITaskbarList3 与 rfd 使用，全生命周期不反初始化）
       // 3. 读取 Windows 系统字体字节并启动 iced::daemon：
       let mut daemon = iced::daemon("FlashMusic", App::update, App::view)
           .subscription(App::subscription)
           .theme(App::theme)
           .default_font(iced::Font::with_name("Microsoft YaHei"));

       for font_bytes in load_windows_system_fonts() {
           daemon = daemon.font(font_bytes);
       }
       daemon.run_with(App::new)
   }
   ```
   - `App::new() -> (Self, iced::Task<Message>)`（注意：`0.13` 中异步命令类型叫 **`iced::Task<Message>`**，**不再叫 `Command<Message>`**！无操作返回 `Task::none()`，执行异步 Future 用 `Task::perform(future, Message::Variant)`，合并多个用 `Task::batch([...])`）。
   - `App::view(&self, window_id: iced::window::Id) -> iced::Element<'_, Message>`（必须接收第二个参数 `window_id`！据此区分渲染 `MainWindow` 还是 `MiniPlayerWindow`）。
   - `App::theme(&self, _window_id: iced::window::Id) -> iced::Theme`。

2. **组件样式闭包写法（`0.13.1` 废除了 `StyleSheet` Trait！）**：
   ```rust
   use iced::widget::{button, container, scrollable, svg, text_input};
   use iced::{Background, Border, Color, Shadow, Theme, Vector};

   // 容器样式闭包：
   container(content).style(move |_theme: &Theme| container::Style {
       background: Some(Background::Color(palette.bg_controls)),
       text_color: Some(palette.text_primary),
       border: Border {
           color: palette.border,
           width: 1.0,
           radius: 6.0.into(),
       },
       shadow: Shadow::default(),
   })

   // 按钮样式闭包：
   button(content).style(move |_theme: &Theme, status: button::Status| {
       let bg = match status {
           button::Status::Hovered | button::Status::Pressed => Some(Background::Color(palette.hover)),
           _ => None,
       };
       button::Style {
           background: bg,
           text_color: palette.text_secondary,
           border: Border { radius: 6.0.into(), ..Default::default() },
           shadow: Shadow::default(),
       }
   })

   // SVG 着色样式闭包：
   svg(handle)
       .width(15.0)
       .height(15.0)
       .style(move |_theme: &Theme, _status: svg::Status| svg::Style {
           color: Some(icon_color),
       })
   ```

---

## 2. 加载 Windows 系统内置字体（零体积膨胀，完美支持中/英/俄/符号）

在 `src/win/mod.rs` 实现 `load_windows_system_fonts() -> Vec<Vec<u8>>`：
从 `C:\Windows\Fonts\`（用环境变量 `WINDIR` 拼接 `Fonts`）按顺序尝试 `std::fs::read` 以下文件（存在则推入列表）：
1. `segoeui.ttf`、`segoeuib.ttf`（英文与等宽数字渲染）
2. `msyh.ttc`、`msyhbd.ttc`（微软雅黑常规与粗体，完美覆盖简体中文、繁体中文、俄文西里尔字母、日韩假名）
3. `seguisym.ttf`（Segoe UI Symbol，确保播放模式图标 `⇢`、`⟳`、`⟳¹`、`⇄` 清晰显示绝不缺字！）

---

## 3. 实现 `src/ui/theme.rs`（精确色板 `UiPalette` 与滚动条自动隐藏）

1. 按 `docs/DESIGN.md` 第 1.1 & 1.2 节定义 `#[derive(Clone, Copy)] pub struct UiPalette`，在每次 `effective_theme` 或 `accent_color` 变化时计算一次并缓存在 `App` 中，所有视图组件直接传 `palette: UiPalette`（`Copy` 类型，**彻底消除 Rust 生命周期借用冲突**！）。
2. **检测系统深浅色（跟随系统模式）**：
   读取注册表 `HKCU\Software\Microsoft\Windows\CurrentVersion\Themes\Personalize` 下的 `AppsUseLightTheme`（`DWORD == 0` 表示深色 `Dark`，`1` 表示浅色 `Light`），并在定时 Tick（如每 2 秒）或 `WM_SETTINGCHANGE` 时轻量复查，实现系统切换深浅色时应用与任务栏缩略图按钮即时跟随。
3. **滚动条平时透明、滚动后显示 2000ms 隐藏**：
   - 在 `App` 中维护每个滚动区域最近滚动时间 `last_scroll_at: Option<Instant>`；
   - 若 `last_scroll_at.map(|t| t.elapsed() < Duration::from_millis(2000)).unwrap_or(false)` 为真，`scrollable::Style` 的 `vertical_rail.scroller.color` 设为 `palette.scrollbar_thumb`（悬停 `scrollbar_hover`，宽 `8.0`，圆角 `4.0`），否则设为 `Color::TRANSPARENT`！

---

## 4. 实现 `src/ui/icons.rs`（全局唯一 SVG 图标静态缓存）

- 使用 `std::sync::OnceLock` 缓存 `iced::widget::svg::Handle::from_memory(svg_str.as_bytes().to_vec())`，避免每帧重复解析 XML！
- 将 `docs/DESIGN.md` 第 4 节表格中的**全部 25 个 SVG 图标**完整定义为枚举 `pub enum IconKind`，并提供辅助构造函数：
  ```rust
  pub fn icon_svg<'a>(kind: IconKind, size: f32, color: Color) -> iced::widget::Svg<'a>
  ```
- 注意：SVG 字符串中颜色统一写 `stroke="currentColor"` / `fill="currentColor"`（或白色 `#ffffff`），由 `svg::Style { color: Some(color) }` 在渲染期动态替换为精确主题色！
- 对于 `HeartIcon`，分别缓存 `HeartOutline`（`fill="none" stroke-width="1.7"`）与 `HeartFilled`（`fill="#000000" stroke="#000000" stroke-width="1.2"`），通过 `svg::Style { color: Some(c) }` 动态染成 `text_tertiary` 或 `accent`。

---

## 5. 实现三个全局公共小组件（`src/ui/widgets/`）

1. **`inline_confirm.rs`**：
   - 函数签名：`pub fn inline_confirm<'a, M: Clone + 'a>(palette: UiPalette, cancel_tip: &'a str, save_tip: &'a str, on_cancel: M, on_confirm: M) -> Element<'a, M>`
   - 渲染两个间距 `2px` 的 `24×24` 圆角 `5px` 按钮：左为 `ActionIcon::Cross`（`15px`，`text_tertiary`，悬停变 `text_primary` + `hover` 底），右为 `ActionIcon::Check`（`15px`，常驻 `accent`，悬停加 `accent_soft` 底），外包 `tooltip`。
2. **`playing_bars.rs`**：
   - 基于 `canvas::Program` 绘制 3 根宽 `2px`、间距 `2px`、圆角 `1px`、底部对齐的 `accent` 竖条；
   - 接收 `size: f32`（列表/侧栏 `12.0`，控制栏 `14.0`）与全局动画时间 `elapsed_secs: f32`；
   - 基准高度分别为 `0.5 * size`、`1.0 * size`、`0.7 * size`，按周期 `0.9s` 往返正弦/三角缓动（相位延迟 `0.0s`、`0.2s`、`0.4s`）在 `0.4 ~ 1.0` 倍高度间平滑缩放（仅当窗口可见且有播放曲目时每 `33ms` 驱动帧刷新，暂停或隐藏时 `0% CPU`）。
3. **`sidebar_handle.rs`**：
   - 基于 `canvas::Program` 精确绘制 `14 × 64 px` 二次贝塞尔梯形路径：`M(0,2) → L(9,8.4) → Q((14,12), (14,17)) → L(14,47) → Q((14,52), (9,55.6)) → L(0,62) → Close`；
   - 支持 `flip: bool`（水平镜像 `x' = 14.0 - x`）、`hovered: bool`（常态填充 `accent_soft` + `30%` 透明 `accent` 描边 + `60%` 箭头；悬停填充 `accent_soft_hover` + `100%` `accent` 描边与箭头）。

---

## 6. 本步验证标准

启动 `cargo run` 能打开 `900×600` 无边框主窗口，正确呈现深/浅主题背景，中文、英文、俄文及 `PlayingBars` / `SidebarHandle` / `InlineConfirm` 清晰无锯齿。跑通 `cargo fmt --check`、`cargo clippy -- -D warnings`、`cargo test` 后立即提交 Commit。
