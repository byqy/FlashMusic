# FlashMusic

小巧精美的 Windows 原生本地音乐播放器。基于纯 Rust（`iced` + `tiny-skia` + `rodio` + `Win32 Direct2D`）构建，零 WebView 与外部运行时依赖，极致轻量与低内存占用，专注简单的核心功能。

## 界面预览

**主界面与歌单**

![主界面与歌单](docs/screenshots/main.png)

**歌词界面**

![歌词界面](docs/screenshots/lyrics.png)

**占满歌词模式**

![占满歌词模式](docs/screenshots/lyrics-full.png)

**设置与主题**

![设置与主题](docs/screenshots/settings.png)

**均衡器**

![均衡器](docs/screenshots/equalizer.png)

## 功能

- 本地音频播放与文件夹扫描（支持 `mp3 / flac / wav / m4a / ogg`，以文件名显示）
- 列表循环 / 单曲循环 / 随机播放、记忆播放进度与下一曲插队
- 歌单与收藏管理（拖拽排序、文件重命名同步）
- 歌曲搜索（支持拼音与首字母匹配）与当前曲定位
- 应用内歌词与透明桌面歌词（LRC 双色扫描，可调位置与字号）
- 10 段均衡器（内置与自定义预设，真旁通）
- 系统托盘迷你小窗、任务栏缩略图控制与触摸屏手势适配
- 深浅色 / 自定义主题色、中英俄三语界面与默认播放器注册

## 安装

从 Releases 下载最新的 NSIS 安装包 `FlashMusic_x.x.x_x64-setup.exe`（约 2.5 MB，支持 Windows 10 1809+ / Windows 11 x64，免外部运行时依赖），双击用户级免提权安装即可。

升级请直接覆盖安装，不会丢失数据；卸载时勾选「同时删除应用数据」会清除歌单、播放进度等全部数据。

## 开发环境

- Rust 1.80+（Windows MSVC 工具链）
- NSIS 3.x（仅打包安装包时需要）

## 常用命令

```powershell
cargo run                           # 启动开发版
cargo test                          # 运行单元测试
cargo clippy -- -D warnings         # 静态检查
cargo build --release               # 编译 Release 二进制
.\installer\build-installer.ps1     # 一键测试、编译并构建 NSIS 安装包
```

## 数据存储

应用状态保存在 `%APPDATA%\xyz.byqy.flashmusic\state.json`，包含播放列表、歌单、收藏、监控文件夹、播放进度、音量、播放模式、均衡器与语言设置。写入采用临时文件 + 原子替换，并保留备份；卸载时若勾选「同时删除应用数据」会一并清除，升级请直接覆盖安装。

## 设计文档

- `AGENTS.md` — 项目工程约束与开发规范
- `REFACTOR_PLAN.md` — 纯原生架构设计与实施路线图
- `docs/DESIGN.md` — 功能与 UI/UX 设计文档

## 许可

MIT，详见 `LICENSE`。
