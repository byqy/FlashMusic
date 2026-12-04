# FlashMusic 纯原生 Rust 重构总纲（REFACTOR_PLAN.md）

> **目标读者**：负责执行编码任务的 AI 助手及项目维护者  
> **重构基线**：一比一复刻原 `FlashMusic1`（Tauri 2 + Vue 3）的全部功能、UI 视觉与交互细节，包名统一变更为 `xyz.byqy.flashmusic`，彻底移除 WebView2。

---

## 1. 为什么要这样重构？（原项目痛点与根治方案）

### 1.1 原项目（Tauri 2 + WebView2）性能瓶颈剖析
1. **三实例 Chromium 内存膨胀**：原项目在启动时预创建了 `main`（主界面）、`mini`（托盘迷你窗）、`lyric`（桌面歌词）**3 个独立 WebView2 实例**，连同 Edge Browser Process、GPU Process、Audio Utility Process，静态常驻内存高达 **350 ~ 550 MB**。
2. **大曲库无虚拟滚动导致重排卡顿**：歌曲列表全量渲染 DOM 节点与多枚行内 SVG，导入数千首歌曲后，5 态面板宽度推挤动画（`0.28s`）每一帧都触发浏览器全量回流（Reflow）。
3. **跨进程高频 IPC 开销**：播放进度更新与桌面歌词卡拉 OK 扫描依赖主窗口向 `mini` / `lyric` 两个 WebView 进程持续序列化广播 JSON。

### 1.2 新架构收益对比

| 维度 | 旧版（Tauri 2 + 3×WebView2） | 重构版（纯 Rust：`iced` + `tiny-skia` + `Win32 D2D` + `rodio`） |
| --- | --- | --- |
| 运行时依赖 | 依赖系统安装 Edge WebView2 Runtime | **零外部依赖**（纯原生编译单 `flash-music.exe`，支持纯净 Win10 1809+ / Win11） |
| 主界面运行内存 | ~350 - 550 MB | **~18 - 30 MB**（降低 **92%+**） |
| 最小化到托盘内存 | ~250 - 400 MB（后台驻留 WebView） | **~10 - 15 MB**（`iced::daemon` 销毁主窗帧缓冲，仅保留音频流与状态） |
| 桌面歌词渲染 | 独立 WebView2 分层透明进程（~120 MB） | 原生 Win32 `WS_EX_LAYERED` + Direct2D/DirectWrite（**< 1.5 MB**，零显卡驱动黑底 Bug） |
| 5000 首列表滚动与面板动画 | 全量 DOM 重排掉帧 | 视口虚拟切片（仅渲染可见 ~25 行），CPU 光栅化稳定满帧 |
| NSIS 安装包体积 | 含前端构建产物与桥接层 | **~3 - 5 MB**（开启 LTO + Strip 单二进制打包） |

---

## 2. 整体系统架构设计

```text
┌────────────────────────────────────────────────────────────────────────────┐
│                     flash-music.exe (xyz.byqy.flashmusic)                  │
│                    单进程守护架构 (iced::daemon + tokio)                    │
├────────────────────────────────────────────────────────────────────────────┤
│  [UI 表现层]                                                                │
│   ├─ MainWindow (iced + tiny-skia, 900×600 无边框自定义标题栏)              │
│   │   ├─ TitleBar (品牌 Logo / 居中伸缩搜索框 / 设置齿轮 / 最小化最大化关闭) │
│   │   ├─ FiveStateTrack (歌单侧栏 250px | 虚拟歌曲列表 | 应用内双色扫描歌词) │
│   │   ├─ SettingsView (常规 / 默认程序 / 音乐库 / 10段音效EQ / 语言)         │
│   │   └─ PlayerControls (悬浮气泡进度条 + 曲目点击进歌词 + 播放组 + 模式音量)│
│   ├─ MiniPlayerWindow (iced 按需开关窗口, 320×190 置顶无任务栏, 失焦自动收起) │
│   └─ DesktopLyricsWindow (独立 Win32 WS_EX_LAYERED + Direct2D/DirectWrite) │
│       └─ 鼠标穿透切换 / 高DPI指针捕获拖动 / 整数像素无锯齿 / 双色扫描与上卷   │
├────────────────────────────────────────────────────────────────────────────┤
│  [核心状态层 AppCore / Store (单进程内存直接共享，零跨进程 IPC)]             │
│   ├─ 曲库 tracks + 视图序列 view_tracks + 独立播放队列 queue_tracks         │
│   ├─ 歌单 playlists (含6秒删除撤销快照) + 收藏 favorite_track_ids           │
│   ├─ 搜索器 SearchMatcher (原串 + ASCII词首字母缩写 + ib-pinyin 简繁拼音)    │
│   ├─ 歌词器 LyricManager (LRC解析 + offset偏移 + 同目录/多歌词目录索引匹配)  │
│   └─ 主题与国际化 (Dark/Light/System + HSL强调色派生 + zh/en/ru 实时切换)    │
├────────────────────────────────────────────────────────────────────────────┤
│  [原生音频与系统服务层]                                                     │
│   ├─ AudioEngine (rodio 0.20.1 + symphonia 全格式解码 + 10段 RBJ Biquad EQ)│
│   ├─ Storage (%APPDATA%\xyz.byqy.flashmusic\state.json 临时文件原子替换+备份)│
│   ├─ Scanner & FileOps (lofty 流时长提取 / 磁盘安全改名与全量引用迁移)       │
│   ├─ SystemTray (tray-icon + Win32 工作区防遮挡菜单 + WM_NULL 协议)         │
│   ├─ TaskbarThumbBar (ITaskbarList3 COM 4×4超采样动态主题色三键)            │
│   └─ SingleInstance & DefaultApps (Named Mutex + Named Pipe + AssocQuery)  │
└────────────────────────────────────────────────────────────────────────────┘
```

---

## 3. 目标仓库完整目录结构

编码完成后，项目结构必须严格如下（当前 `assets/`、`docs/`、`LICENSE`、`.gitignore`、`AGENTS.md` 已就位）：

```text
FlashMusic/
├── Cargo.toml                  # 精确锁定的依赖与 Release 编译优化配置
├── build.rs                    # 使用 winres 将 assets/icons/icon.ico 嵌入 exe
├── LICENSE                     # MIT 许可证（已预置）
├── AGENTS.md                   # AI 编码规范与 20 条业务铁律（已预置）
├── REFACTOR_PLAN.md            # 本重构总纲（已预置）
├── assets/                     # 唯一权威图标资产（已预置，严禁修改像素）
│   ├── app-icon.png
│   ├── app-icon.svg
│   ├── note-layer-512.png
│   └── icons/
│       ├── icon.ico            # exe / 任务栏 / 标题栏 / 快捷方式 / 安装包多尺寸图标
│       ├── 32x32.png           # 系统托盘编译期内嵌图标
│       ├── 128x128.png
│       └── 128x128@2x.png
├── installer/
│   ├── flash-music.nsi         # NSIS 安装与卸载脚本（含 xyz.byqy.flashmusic 注册表关联）
│   └── build-installer.ps1     # 一键 Release 构建 + NSIS 打包脚本
├── src/
│   ├── main.rs                 # 程序入口：单实例检查/转发、COM STA 初始化、启动 iced::daemon
│   ├── models.rs               # Track / Playlist / EqSettings / PersistedState 数据结构与默认值
│   ├── storage.rs              # %APPDATA%\xyz.byqy.flashmusic\state.json 原子保存、备份与损坏隔离
│   ├── i18n.rs                 # zh / en / ru 完整三语词典、系统语言检测与格式化函数
│   ├── state.rs                # 核心业务状态机（对标原 Pinia player store 的全部状态与纯方法）
│   ├── audio/
│   │   ├── mod.rs              # AudioEngine（播放/暂停/切歌/Seek/音量/playToken/进度同步）
│   │   └── eq.rs               # 10 段标准倍频程 RBJ Biquad 滤波器与真旁通 EqSource<S>
│   ├── services/
│   │   ├── mod.rs
│   │   ├── scanner.rs          # 音乐文件夹与歌词文件夹递归扫描（lofty 读取时长）
│   │   ├── file_ops.rs         # 磁盘文件重命名校验、资源管理器定位、路径存在性批量检查
│   │   ├── single_instance.rs  # Local\xyz.byqy.flashmusic.instance 互斥锁与命名管道文件参数转发
│   │   └── default_apps.rs     # Windows 默认应用 AssocQueryStringW 查询与 ms-settings 深链跳转
│   ├── utils/
│   │   ├── mod.rs
│   │   ├── accent.rs           # 6 预设色板、HSL 渐变派生、浅色压暗、任务栏图标对比度自适应
│   │   ├── equalizer.rs        # 5 内置预设、增益钳制、推子百分比换算、预设重名检测
│   │   ├── lyrics.rs           # LRC 解析（含 [offset:±ms]）、多编码解码、扫描填充进度计算
│   │   ├── marquee.rs          # 长歌名溢出跑马灯整数像素距离与时长计算
│   │   ├── playback.rs         # 四种播放模式索引推导、时长秒数取整与 mm:ss 格式化、扫描去重合并
│   │   ├── playlist.rs         # FAVORITES_VIEW_ID、歌单名规范化、引用增删改查与重命名迁移
│   │   └── search.rs           # 三路匹配（原串 + ASCII 词首字母连续缩写 + ib-pinyin 简繁匹配）
│   ├── win/
│   │   ├── mod.rs              # HWND 提取、无边框窗口缩放边框子类化（WM_NCHITTEST）、Win11 圆角、ChooseColorW 取色器
│   │   ├── tray.rs             # 系统托盘、280ms 单双击分流、工作区防遮挡菜单与 WM_NULL 协议
│   │   ├── taskbar.rs          # ITaskbarList3 任务栏缩略图三键与 4×4 超采样 GDI 图标生成
│   │   └── desktop_lyrics.rs   # Win32 WS_EX_LAYERED + Direct2D/DirectWrite 透明穿透桌面歌词窗口
│   └── ui/
│       ├── mod.rs              # App 顶层 daemon（管理 main 与 mini 双窗口路由、全局快捷键、定时订阅）
│       ├── theme.rs            # 深色/浅色精确色值表、动态强调色 Theme Palette 与 Iced 0.13 闭包样式集
│       ├── icons.rs            # 全项目唯一 SVG 矢量图标仓库（内存静态缓存 Handle）
│       ├── widgets/
│       │   ├── mod.rs
│       │   ├── inline_confirm.rs # 24×24 叉/勾内联确认按钮组
│       │   ├── playing_bars.rs   # 3 根动态跳动音柱 Canvas 组件
│       │   └── sidebar_handle.rs # 14×64 二次贝塞尔梯形边缘把手 Canvas 组件
│       └── views/
│           ├── mod.rs
│           ├── title_bar.rs      # 36px 标题栏 + 居中伸缩搜索框 + 防失焦清空/定位 + 窗口三键
│           ├── playlist_sidebar.rs # 歌单侧栏（全部歌曲/收藏/歌单列表/新建重命名/6秒删除撤销条）
│           ├── song_list.rs      # 虚拟滚动列表 + 紧凑模式行外浮条 + 跑马灯 + Pointer拖拽排序 + 歌单Toggle菜单
│           ├── lyrics_panel.rs   # 主界面歌词面板（双色硬边界裁剪扫描 + 360ms 缓动滚动 + 上下18%渐隐遮罩）
│           ├── player_controls.rs # 104px 三段式控制区（悬浮时间气泡进度条 + 48px 渐变圆钮 + 模式音量）
│           ├── settings_view.rs  # 设置页（常规/默认程序/音乐库/10段竖向推子音效/语言）
│           └── mini_player.rs    # 320×190 托盘迷你播放器视图
└── docs/
    ├── DESIGN.md               # 1:1 像素级 UI/UX 设计参数、色板、SVG 路径与交互全集
    ├── screenshots/            # 原版真实运行界面标准对照截图（5 张，已预置）
    └── tasks/                  # 12 步原子化编码任务书（每次执行一步并提交一个 Commit）
```

---

## 4. 十二步原子化实施路线图（按序执行，每步一提交）

为确保编码零失误，整个工程已拆解为 **12 个互锁且每步均可独立编译验证的任务文件**。请严格按以下顺序逐个读取并实现：

| 步骤 | 任务手册文件 | 交付核心内容 | 验收标准与建议 Commit 信息 |
| --- | --- | --- | --- |
| **Step 01** | [01-project-skeleton-and-models.md](file:///d:/ProgramData/Code/byqy/FlashMusic/docs/tasks/01-project-skeleton-and-models.md) | 初始化 `Cargo.toml`、`build.rs`、`models.rs`、`storage.rs`、`single_instance.rs` | `cargo test` 全部通过（状态序列化默认字段兼容、原子写盘、备份与损坏隔离）<br>`feat: 初始化项目骨架、数据模型与原子持久化存储` |
| **Step 02** | [02-pure-domain-utils-and-i18n.md](file:///d:/ProgramData/Code/byqy/FlashMusic/docs/tasks/02-pure-domain-utils-and-i18n.md) | 实现 `src/utils/*` 全部 7 个纯函数模块与 `src/i18n.rs` 完整中/英/俄三语词典 | 覆盖搜索三路匹配、LRC 偏移解析、播放模式、集合迁移、主题色 HSL、EQ 换算全部单测<br>`feat: 实现核心纯函数工具集与中英俄三语国际化词典` |
| **Step 03** | [03-audio-engine-and-equalizer.md](file:///d:/ProgramData/Code/byqy/FlashMusic/docs/tasks/03-audio-engine-and-equalizer.md) | 实现 `src/audio/eq.rs`（10 段 RBJ Biquad 真旁通滤波器）与 `src/audio/mod.rs`（`rodio` 播放引擎） | 验证 5 种音频解码支持、真旁通零改动直通、Biquad 系数稳定性与 `play_token` 防竞态<br>`feat: 实现多格式原生音频播放引擎与10段真旁通均衡器` |
| **Step 04** | [04-scanner-lyrics-and-file-ops.md](file:///d:/ProgramData/Code/byqy/FlashMusic/docs/tasks/04-scanner-lyrics-and-file-ops.md) | 实现文件夹/歌词异步扫描（`lofty` 时长）、磁盘文件安全改名与 `src/state.rs` 完整业务状态机 | 完整通过队列与浏览解耦、下一曲延迟不重排、改名幽灵去重与全引用迁移单测<br>`feat: 实现曲库扫描、磁盘安全重命名与核心播放状态机` |
| **Step 05** | [05-iced-daemon-theme-and-fonts.md](file:///d:/ProgramData/Code/byqy/FlashMusic/docs/tasks/05-iced-daemon-theme-and-fonts.md) | 搭建 `iced::daemon` 多窗口框架、加载 Windows 系统字体、实现 `theme.rs`、`icons.rs` 与 3 个公共小组件 | 启动显示空白主题化无边框主窗口，验证字体中文/俄文渲染清晰、图标与动态音柱正常<br>`feat: 搭建Iced守护进程窗口框架、主题配色与公共矢量组件` |
| **Step 06** | [06-titlebar-and-5state-layout.md](file:///d:/ProgramData/Code/byqy/FlashMusic/docs/tasks/06-titlebar-and-5state-layout.md) | 实现 Win32 无边框拖拽缩放（`WM_NCHITTEST`）、`title_bar.rs`（含伸缩搜索框）与 5 态面板平滑推挤轨道 | 窗口四边四角流畅缩放、双击标题栏最大化/还原图标切换、5 态轨道与梯形把手动画丝滑<br>`feat: 实现自定义无边框标题栏、居中伸缩搜索框与5态面板轨道` |
| **Step 07** | [07-playlist-sidebar-and-favorites.md](file:///d:/ProgramData/Code/byqy/FlashMusic/docs/tasks/07-playlist-sidebar-and-favorites.md) | 实现 `playlist_sidebar.rs`（全部歌曲、收藏虚拟视图、歌单 CRUD、内联确认、6 秒撤销条） | 单击切换浏览保留搜索词、双击起播显示动态音柱、删除歌单 6 秒内撤销完整还原<br>`feat: 实现歌单侧栏、收藏虚拟视图与删除6秒撤销交互` |
| **Step 08** | [08-virtual-songlist-and-interactions.md](file:///d:/ProgramData/Code/byqy/FlashMusic/docs/tasks/08-virtual-songlist-and-interactions.md) | 实现 `song_list.rs`（虚拟滚动、250px 紧凑浮条、跑马灯、六点手柄拖拽排序、下一曲动效、歌单 Toggle 菜单、行内改名） | 导入上千首歌曲滚动 0 卡顿，紧凑模式浮条右缘对齐，拖拽排序与改名体验 1:1 还原<br>`feat: 实现虚拟滚动歌曲列表、拖拽排序、跑马灯与行内操作体系` |
| **Step 09** | [09-player-controls-and-lyrics-panel.md](file:///d:/ProgramData/Code/byqy/FlashMusic/docs/tasks/09-player-controls-and-lyrics-panel.md) | 实现 `player_controls.rs`（进度气泡、48px 主圆钮、模式音量、曲目占满歌词切换）与 `lyrics_panel.rs` + 窗口内快捷键 | 双色硬边界连续扫描、360ms 缓动居中滚动、上下 18% 渐隐遮罩、空格与方向键快捷键完全一致<br>`feat: 实现底部三段式播放控制栏、应用内双色扫描歌词面板与快捷键` |
| **Step 10** | [10-settings-view-and-default-apps.md](file:///d:/ProgramData/Code/byqy/FlashMusic/docs/tasks/10-settings-view-and-default-apps.md) | 实现 `default_apps.rs`、`ChooseColorW` 取色器与 `settings_view.rs` 全部 5 个设置分组 | 主题/强调色/语言即时响应、旁通开关语义正确、10 段竖向推子可拖可键盘微调、默认应用检测正常<br>`feat: 实现五分组设置中心、10段均衡器面板与默认程序引导` |
| **Step 11** | [11-tray-miniplayer-and-taskbar.md](file:///d:/ProgramData/Code/byqy/FlashMusic/docs/tasks/11-tray-miniplayer-and-taskbar.md) | 实现 `tray.rs`、`mini_player.rs`（320×190 小窗）、`taskbar.rs`（`ITaskbarList3` 三键）与安全落盘退出闭环 | 托盘左键 280ms 弹小窗、双击开主窗、右键菜单不压任务栏且不锁鼠标、任务栏预览三键可用<br>`feat: 实现系统托盘、320x190迷你播放器与任务栏缩略图控制栏` |
| **Step 12** | [12-desktop-lyrics-and-nsis-installer.md](file:///d:/ProgramData/Code/byqy/FlashMusic/docs/tasks/12-desktop-lyrics-and-nsis-installer.md) | 实现 `desktop_lyrics.rs`（Win32 分层透明桌面歌词）与 `installer/` NSIS 打包脚本，完成全量验收 | 桌面歌词无锯齿双色连续扫描 + 整数像素上卷 + 穿透/高DPI拖动正常，产出约 3~5MB NSIS 安装包<br>`feat: 实现Win32透明穿透桌面歌词窗口与NSIS安装包脚本` |

---

## 5. 如何将本方案投喂给另一编码 AI？（直接复制以下提示词）

当你使用另一个 AI 编码工具打开 `D:\ProgramData\Code\byqy\FlashMusic` 工作区时，只需把下面这段话发给它即可开始自动化高质量编码：

```text
请严格按照本仓库的纯原生 Rust 重构方案完成 FlashMusic 客户端编码：
1. 先完整阅读根目录的 `AGENTS.md`、`REFACTOR_PLAN.md` 以及 `docs/DESIGN.md`，牢记包名 `xyz.byqy.flashmusic`、锁定的依赖版本与 20 条业务铁律。
2. 严格按照 `docs/tasks/01-project-skeleton-and-models.md` 到 `12-desktop-lyrics-and-nsis-installer.md` 的顺序推进，每次只专注阅读并完成当前 1 个步骤文档中的全部代码与单元测试。
3. 每完成一个步骤，必须运行 `cargo fmt --check`、`cargo clippy -- -D warnings` 和 `cargo test`；全部通过后立即按 Conventional Commits 提交一个独立的 Git Commit，然后再进入下一个步骤，不要跳步或合并提交。
现在请从 Step 01（`docs/tasks/01-project-skeleton-and-models.md`）开始执行。
```
