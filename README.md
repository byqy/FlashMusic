# FlashMusic

小巧精美的 Windows 原生本地音乐播放器。基于纯 Rust（`iced` + `tiny-skia` + `rodio` + `Win32 Direct2D`）构建，零 WebView 依赖，极致轻量与低内存占用。

- **包名标识**：`xyz.byqy.flashmusic`
- **支持系统**：Windows 10（1809+）及 Windows 11（x64，免外部运行时依赖）
- **数据存储**：`%APPDATA%\xyz.byqy.flashmusic\state.json`（临时文件原子替换 + 自动备份）

## 界面参考

- 主界面与歌单：`docs/screenshots/main.png`
- 歌词界面：`docs/screenshots/lyrics.png`
- 占满歌词模式：`docs/screenshots/lyrics-full.png`
- 设置与主题：`docs/screenshots/settings.png`
- 10 段均衡器：`docs/screenshots/equalizer.png`

## 重构与开发指南（面向 AI 编码助手与开发者）

- [AGENTS.md](./AGENTS.md) — 项目工程约束、锁定依赖版本与 20 条业务铁律
- [REFACTOR_PLAN.md](./REFACTOR_PLAN.md) — 整体重构架构、目录规划、12 步实施路线图与 AI 启动提示词
- [docs/DESIGN.md](./docs/DESIGN.md) — 1:1 像素级 UI/UX 设计参数、主题色表与全量 SVG 路径字典
- `docs/tasks/01-*.md ~ 12-*.md` — 按单步验证与独立 Git Commit 拆分的详细编码任务手册

## 许可

MIT，详见 `LICENSE`。
