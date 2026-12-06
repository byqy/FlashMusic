# FlashMusic

**简体中文** | [English](./README.en.md)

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

- 本地音频播放（支持 `mp3 / flac / wav / m4a / ogg`，歌曲以文件名显示而非元数据）
- 歌单与收藏管理（拖拽排序）
- 歌曲搜索（支持拼音与首字母匹配）
- 当前播放歌曲定位
- 应用内歌词与桌面歌词
- 10 段均衡器（内置预设与自定义）
- 系统托盘迷你小窗、任务栏缩略图控制
- 触摸屏手势适配
- 深浅色 / 自定义主题色、系统已安装字体选择、中英俄三语界面与默认播放器注册
- 低耦合插件系统（支持 `.zip` / `.fmplugin` 导入安装、外观覆写与跨语言子进程扩展）

## 插件系统

FlashMusic 内置一套**宿主零业务硬编码**的开放插件系统，未启用任何插件时软件保持 100% 纯净本地播放器形态：

- **两种插件形态**：
  - **纯声明式插件（零代码、零进程）**：仅通过 `plugin.json` 的 `appearance` 字段覆写配色与整窗背景图。
  - **跨语言可执行插件**：支持 Rust / Go / Python / Node.js 等任意语言，按需启动短生命周期子进程，通过 `stdin` JSON → `stdout` NDJSON 协议通信，显式声明权限、超时强杀，异常绝不影响主程序播放。
- **安装与管理**：在「设置 → 插件」中支持直接导入 `.zip` / `.fmplugin` 插件压缩包（自动安全校验、覆盖升级）、开关启停、可视化参数配置与一键卸载；插件统一存放于 `%APPDATA%\xyz.byqy.flashmusic\plugins\`。
- **开发与示例**：
  - 独立开发契约与 AI 编程规范：[插件开发指南](docs/PLUGIN_DEV_GUIDE.md)
  - 架构与协议设计：[插件系统架构设计](docs/PLUGIN_ARCHITECTURE.md)
  - 内置示例：[外观主题示例](docs/examples/plugin-aurora-theme) / [Python 交互插件示例](docs/examples/plugin-sample-python)

## 安装

从 Releases 下载最新的 NSIS 安装包 `FlashMusic_x.x.x_x64-setup.exe`（约 3.1 MB，支持 Windows 10 1809+ / Windows 11 x64，免外部运行时依赖），双击用户级免提权安装即可。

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
- `docs/PLUGIN_ARCHITECTURE.md` — 低耦合插件系统架构设计
- `docs/PLUGIN_DEV_GUIDE.md` — 面向开发者与 AI 的插件开发指南

## 许可

MIT，详见 `LICENSE`。
