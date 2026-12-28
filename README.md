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

- 本地音频播放（支持 `mp3 / flac / wav / m4a / ogg` 及 Windows Media Foundation 回退解码，歌曲以文件名显示而非元数据；外部双击播放不自动加入「全部歌曲」）
- 歌单与收藏管理（歌单与歌曲均支持拖拽排序；歌单支持从磁盘独立多选音频，与「全部歌曲」隔离）
- 多首「下一曲」待播放队列（先入后出 LIFO 顺序，底部控制栏提供队列管理面板）
- 歌曲搜索（支持拼音与首字母匹配，并可融合启用插件的在线搜索结果）
- 当前播放歌曲定位（支持点击开启智能跟随切歌自动居中）
- 应用内歌词与桌面歌词
- 10 段均衡器（内置预设与自定义）
- 应用内与系统全局快捷键、Windows 媒体键 / SMTC 集成及设置页自定义
- 系统托盘（悬浮显示迷你小窗、左键单击唤起主界面）与任务栏缩略图控制
- 触摸屏手势与窗口边缘/四角缩放适配
- 内置自定义外观工作室（8 套预置配色、独立浮窗实时预览、深浅双轨独立配色 + 共享背景、纯色 / 本地图片压缩导入 / 同步桌面壁纸毛玻璃模糊、JSON 导入导出）、系统已安装字体选择、界面字体大小缩放、中英俄三语界面、默认播放器注册与应用内自动检查更新
- 低耦合插件系统（支持官方预制插件目录一键安装更新、`.fmplugin` 导入与跨语言子进程扩展）

## 插件系统

FlashMusic 内置一套**宿主零业务硬编码**的开放插件系统，未启用任何插件时软件保持 100% 纯净本地播放器形态：

- **跨语言可执行插件**：支持 Rust / Go / Python / Node.js 等任意语言（`plugin.json` 须配置非空 `command`），按需启动短生命周期子进程，通过 `stdin` JSON → `stdout` NDJSON 协议通信，显式声明权限、超时强杀，异常绝不影响主程序播放；启用支持在线搜索的插件后，主搜索框可无缝融合联网搜索、应用内试听与缓存入库。
- **安装与管理**：支持在「设置 → 插件」从官方预制目录一键下载安装与检查更新（内置 `fmp-lrc`），也可直接**双击 `.fmplugin` 插件包**安装/覆盖升级，或手动导入 `.fmplugin`、开关启停、可视化参数配置与一键卸载；插件统一存放于 `%APPDATA%\xyz.byqy.flashmusic\plugins\`。
- **开发与示例**：
  - 独立开发契约与 AI 编程规范：[插件开发指南](docs/PLUGIN_DEV_GUIDE.md)
  - 架构与协议设计：[插件系统架构设计](docs/PLUGIN_ARCHITECTURE.md)
  - 内置示例：[Python 交互插件示例](docs/examples/plugin-sample-python)

## 安装

从 Releases 下载最新的 NSIS 安装包 `FlashMusic_x.x.x_x64-setup.exe`（约 2.4 MB，支持 Windows 10 1809+ / Windows 11 x64，免外部运行时依赖），双击用户级免提权安装即可。

软件内置自动检查更新与应用内一键下载升级；手动升级请直接覆盖安装，不会丢失数据。卸载时勾选「同时删除应用数据」会清除 `%APPDATA%\xyz.byqy.flashmusic\` 与 `%LOCALAPPDATA%\xyz.byqy.flashmusic\` 下的全部数据与缓存。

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

应用状态保存在 `%APPDATA%\xyz.byqy.flashmusic\state.json`，包含曲库列表、歌单、收藏、监控文件夹、播放进度、音量、播放模式、均衡器、语言、快捷键、自定义外观方案、界面字体缩放、窗口尺寸与最大化状态及插件配置；保存方案时压缩导入的背景图片同样存放在 `%APPDATA%\xyz.byqy.flashmusic\` 下；联网试听/缓存文件保存在 `%LOCALAPPDATA%\xyz.byqy.flashmusic\`。写入采用临时文件 + 原子替换，并保留备份；卸载时若勾选「同时删除应用数据」会一并清除，升级请直接覆盖安装。

## 设计文档

- `CHANGELOG.md` — 版本更新日志
- `AGENTS.md` — 项目工程约束与开发规范
- `REFACTOR_PLAN.md` — 纯原生架构设计与实施路线图
- `docs/DESIGN.md` — 功能与 UI/UX 设计文档
- `docs/PLUGIN_ARCHITECTURE.md` — 低耦合插件系统架构设计
- `docs/PLUGIN_DEV_GUIDE.md` — 面向开发者与 AI 的插件开发指南

## 许可

MIT，详见 `LICENSE`。
