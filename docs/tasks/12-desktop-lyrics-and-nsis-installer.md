# Step 12：Win32 分层透明桌面歌词窗口、NSIS 轻量打包与全量验收

> **目标**：使用纯原生 Win32 `WS_EX_LAYERED` + `Direct2D` / `DirectWrite` + `UpdateLayeredWindow` 实现零黑底 Bug、无锯齿、支持鼠标穿透与高 DPI 拖动的独立桌面歌词窗口 `src/win/desktop_lyrics.rs`，并编写 `xyz.byqy.flashmusic` 专属 NSIS 安装脚本完成最终交付验收。  
> **提交信息**：`feat: 实现Win32透明穿透桌面歌词窗口与NSIS安装包脚本`

---

## 1. 为什么桌面歌词使用独立 Win32 分层窗口 + Direct2D？

不要用普通 GUI 子窗口做全透明桌面悬浮歌词，原因如下：
- DX12/OpenGL 交换链透明窗口在部分 NVIDIA/AMD 驱动下会出现黑底，且多占用数十 MB 显存；
- Win32 原生 **`WS_EX_LAYERED | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE`** 配合 **`ID2D1DCRenderTarget` + `CreateDIBSection`（32 位预乘 Alpha BGRA）+ `UpdateLayeredWindow(ULW_ALPHA)`** 是 Windows 官方标准桌面悬浮层方案：内存占用 **< 1.5 MB**，100% 兼容所有 Win10/11 核显与独显，弹出时绝不抢夺用户当前全屏游戏或编辑器焦点（`ShowWindow(SW_SHOWNA)`）！

---

## 2. 实现 `src/win/desktop_lyrics.rs`（完整渲染与交互规范）

### 2.1 窗口样式与创建参数
- 默认逻辑尺寸：`720 × 132`（乘显示器 DPI 缩放比转为物理像素；若 `state.desktop_lyrics_position` 为 `None`，默认水平居中于主屏幕工作区、距工作区底边 `80px` 处）；
- 窗口扩展样式 `dwExStyle`：
  - 锁定穿透态（默认 `unlocked == false`）：`WS_EX_LAYERED | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_TRANSPARENT`
  - 调整位置态（`unlocked == true`）：去掉 `WS_EX_TRANSPARENT` 与 `WS_EX_NOACTIVATE`（通过 `SetWindowLongPtrW(hwnd, GWL_EXSTYLE, ...)` 动态切换！**严禁在切换解锁态时用旧坐标重设窗口位置，防止窗口弹回原位！**）；
- 窗口基础样式 `dwStyle`：`WS_POPUP`。

### 2.2 无锯齿排版与双色连续扫描 + 360ms 整数像素上卷（1:1 复刻原版）
1. **字体与抗锯齿铁律**：
   - 使用 `IDWriteFactory::CreateTextFormat` 创建 `"Microsoft YaHei"`（回退 `"Segoe UI"`），当前句字重 `DWRITE_FONT_WEIGHT_SEMI_BOLD`（`600`），下一句与空闲标题字重 `NORMAL`；
   - Direct2D 文本抗锯齿模式必须设为 **`D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE`**（透明分层窗口不能用 ClearType 子像素抗锯齿，否则透明边缘会出现彩边；**灰度抗锯齿 + 预乘 Alpha 混合 = 完美顺滑无毛刺边缘**！）；
   - **不加任何描边、不加任何阴影**（与原版完全一致：纯文字展示）；
   - **所有派生字号与位移一律取整数像素（严禁半像素模糊）**：
     - 主字号：`font_px = (font_size as f32 * dpi_scale).round()`；
     - 下一句字号：`next_px = (font_size as f32 * 0.62 * dpi_scale).round()`；
     - 无歌词时歌名字号：`idle_px = (font_size as f32 * 0.75 * dpi_scale).round()`；
     - 切行上卷总距离：`roll_dist = ((font_size as f32 * 1.3 + 4.0) * dpi_scale).round()`。
2. **颜色表**：
   - 已唱部分主色：`palette.brand_to`；
   - 未唱部分与下一句颜色（`pending_color`）：深色主题 `rgba(255, 255, 255, 0.78)`，浅色主题 `rgba(38, 38, 44, 0.72)`；
   - 无歌词时曲名颜色（`idle_color`）：深色主题 `rgba(255, 255, 255, 0.82)`，浅色主题 `rgba(38, 38, 44, 0.80)`；
   - 解锁调整态（`unlocked == true`）视觉提示：沿窗口内侧 `2px` 处绘制 `1px` 宽 `rgba(255, 255, 255, 0.35)` 虚线矩形框，并在右上角 `(right - 10, top + 4)` 绘制 `14px` `"↔"` 提示符，鼠标光标设为 `IDC_SIZEALL` 十字移动光标。
3. **双色硬边界连续裁剪扫描与上卷动效**：
   - 用复合键 `line_key = format!("{}|{}|{}|{}", track_id, cur_time_ms, cur_text, next_text)` 检测切行（避免不同歌曲首句同为 `00:00` 时漏刷）；
   - 当 `line_key` 变化（且非首帧、且 `has_lyrics == true`）时：保存旧两行 `leaving_lines` 并启动 `360ms` 动画（曲线 `cubic-bezier(0.22, 0.61, 0.36, 1)`）：
     - 旧两行：垂直位移 `(-roll_dist * p).round()`，整体不透明度 `1.0 - p`；
     - 新两行：垂直位移 `(roll_dist * (1.0 - p)).round()`，整体不透明度 `p`；
   - 当前句双色扫描：用 `IDWriteTextLayout::GetMetrics` 测出居中文字左边界 `text_left` 与实际宽 `text_width`：
     - `rt.PushAxisAlignedClip(left_rect_0_to_fill, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE)` → 用 `brand_to` 画刷 `DrawTextLayout` → `PopAxisAlignedClip()`；
     - `rt.PushAxisAlignedClip(right_rect_fill_to_1, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE)` → 用 `pending_color` 画刷 `DrawTextLayout` → `PopAxisAlignedClip()`；
   - 绘制完毕后调用 `UpdateLayeredWindow(hwnd, None, None, Some(&size), Some(mem_dc), Some(&pt_zero), COLORREF(0), Some(&blend_func), ULW_ALPHA)` 提交到桌面合成器！

### 2.3 Win32 窗口消息处理（拖动、防右键菜单、`Alt+F4` 安全拦截）
在歌词窗口 `WndProc` 中：
- **`WM_LBUTTONDOWN`**（仅 `unlocked` 未穿透时会收到）：记录按下时窗口物理坐标 `(orig_x, orig_y)` 与屏幕光标物理坐标 `GetCursorPos`（物理像素对物理像素，**天然 100% 适配任意高 DPI 与跨多显示器缩放，无半点漂移**！），调用 `SetCapture(hwnd)`；
- **`WM_MOUSEMOVE`**：若持有鼠标捕获，计算新物理坐标 `(orig_x + cur_x - down_x, orig_y + cur_y - down_y)`，调用 `SetWindowPos(hwnd, None, nx, ny, 0, 0, SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE)`；
- **`WM_LBUTTONUP` / `WM_CAPTURECHANGED`**：调用 `ReleaseCapture()`，读取当前窗口最终物理坐标 `(x, y)` 通过通道发回 `App::update` 立即更新 `state.desktop_lyrics_position` 并落盘！（另外在托盘点击退出「调整歌词位置」时再主动读取一次窗口物理位置兜底落盘）；
- **`WM_CONTEXTMENU` / `WM_NCRBUTTONUP`**：直接返回 `LRESULT(0)` 吞掉，禁止弹出任何系统窗口菜单；
- **`WM_CLOSE`（用户按 `Alt + F4`）**：拦截不销毁窗口，只执行 `ShowWindow(hwnd, SW_HIDE)` 并向 `App::update` 发送 `Message::DesktopLyricsClosedByUser`（将 `state.desktop_lyrics_enabled` 置 `false`、同步取消托盘勾选并持久化，绝不影响主窗口！）。

---

## 3. 创建 NSIS 轻量安装包脚本（`installer/flash-music.nsi` 与 `build-installer.ps1`）

### 3.1 `installer/flash-music.nsi` 必备规范（包名 `xyz.byqy.flashmusic`）
编写标准 Unicode NSIS 脚本（`Unicode True`），满足以下全部要求：
1. **基础元数据与安装模式**：
   - `Name "FlashMusic"`
   - `OutFile "..\dist\FlashMusic_0.1.0_x64-setup.exe"`
   - 当前用户级安装（无需管理员提权弹窗：`RequestExecutionLevel user`），默认安装路径 `InstallDir "$LOCALAPPDATA\FlashMusic"`；
   - 安装器与卸载器图标均设为 `..\assets\icons\icon.ico`；
   - 安装前自动检测是否有正在运行的 `flash-music.exe`，提示用户先从托盘退出以免文件被占用。
2. **安装阶段（Section "Install"）**：
   - 释放 `..\target\release\flash-music.exe` 与 `WriteUninstaller "$INSTDIR\uninstall.exe"`；
   - 创建开始菜单快捷方式与桌面快捷方式 `FlashMusic.lnk`；
   - 写入卸载注册表 `HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\xyz.byqy.flashmusic"`；
   - **注册音频文件关联与 Windows 默认应用候选资格（核心！）**：
     - 注册 ProgID `HKCU "Software\Classes\xyz.byqy.flashmusic.audio"`（默认值为 `"FlashMusic Audio"`，`DefaultIcon` 为 `"$INSTDIR\flash-music.exe,0"`，`shell\open\command` 为 `"\"$INSTDIR\flash-music.exe\" \"%1\""`）；
     - 注册 Capabilities `HKCU "Software\Classes\xyz.byqy.flashmusic.Capabilities"`：
       - `"ApplicationName" = "FlashMusic"`
       - `"ApplicationDescription" = "FlashMusic local music player"`
       - `"ApplicationIcon" = "$INSTDIR\flash-music.exe,0"`
       - 子键 `FileAssociations` 下为 `.mp3 / .flac / .wav / .m4a / .ogg` 写入 `"xyz.byqy.flashmusic.audio"`；
     - 为 5 个扩展名的 `HKCU "Software\Classes\<ext>\OpenWithProgids"` 写入空值项 `"xyz.byqy.flashmusic.audio"`（**严禁触碰 `UserChoice`！**）；
     - 写入 `HKCU "Software\RegisteredApplications"`：`"xyz.byqy.flashmusic" = "Software\Classes\xyz.byqy.flashmusic.Capabilities"`；
     - 调用 `System::Call 'shell32::SHChangeNotify(i 0x08000000, i 0, p 0, p 0)'` 刷新资源管理器图标与打开方式列表。
3. **卸载阶段（Section "Uninstall"）**：
   - 提供可选勾选框（或询问项）「删除应用数据（歌单、收藏、播放记录与设置）」：
     - **仅当用户勾选确认删除应用数据时**，执行 `RMDir /r "$APPDATA\xyz.byqy.flashmusic"` 与 `RMDir /r "$LOCALAPPDATA\xyz.byqy.flashmusic"`；
     - 直接覆盖升级安装时**绝不删除** `$APPDATA\xyz.byqy.flashmusic`！
   - 清理上述全部 `xyz.byqy.flashmusic` 注册表键值、快捷方式与 `$INSTDIR`，并再次调用 `SHChangeNotify`。

### 3.2 `installer/build-installer.ps1` 一键打包脚本
编写 PowerShell 脚本：
1. 执行 `cargo test` 与 `cargo build --release`；
2. 自动探测本机 `makensis.exe`（依次查找环境变量 `PATH`、`C:\Program Files (x86)\NSIS\makensis.exe`、`C:\Program Files\NSIS\makensis.exe`、`$env:LOCALAPPDATA\tauri\NSIS\makensis.exe`）；
3. 创建 `dist/` 目录并调用 `makensis installer\flash-music.nsi`，打印产出的安装包绝对路径与体积（预期约 **3 ~ 5 MB**）。

---

## 4. 最终全量交付验收清单（Definition of Done）

完成本步后，逐条核验以下指标并在最终回复中汇报：
- [ ] **零 WebView 依赖验证**：使用任务管理器 / Process Explorer 查看运行中的 `flash-music.exe`，无任何 `msedgewebview2.exe` 子进程；主界面常驻工作集内存 `< 35 MB`，关闭到托盘后工作集内存 `< 18 MB`，暂停时空闲 CPU `0%`。
- [ ] **包名与存储隔离验证**：状态文件准确生成于 `%APPDATA%\xyz.byqy.flashmusic\state.json`，代码库全文搜索 `com.flashmusic.app` 结果为 0。
- [ ] **UI/UX 一比一对照验收**：可同时启动本机参考程序 `C:\Users\byqy\AppData\Local\FlashMusic\flash-music.exe`（或对照 `docs/screenshots/` 五张截图），逐页比对深浅主题、6 种预设主题色与取色器、标题栏居中伸缩搜索框、5 态面板推挤与梯形把手、歌单 6 秒撤销、收藏唯一心形入口、虚拟列表拖拽排序与紧凑浮条跑马灯、控制栏进度气泡、主歌词与桌面歌词双色硬边界连续扫描、10 段真旁通均衡器、三语即时切换、托盘小窗与任务栏缩略图三键。
- [ ] **代码质量与构建验收**：`cargo fmt --check`、`cargo clippy -- -D warnings`、`cargo test`、`cargo build --release` 全部零警告通过，`git status` 干净，所有逻辑变更均已按步骤独立提交。
