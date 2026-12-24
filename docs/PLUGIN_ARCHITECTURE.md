# FlashMusic 低耦合插件系统架构设计（PLUGIN_ARCHITECTURE.md）

> **设计目标**：为纯原生 Rust（`iced 0.13.1` + `tiny-skia`）音乐播放器 FlashMusic 建立一套**宿主零业务硬编码**的开放插件系统。
> **核心铁律**：软件主体只提供通用扩展点（Slots / Hooks）、通用 UI 渲染原语（Generic UI）与受控底层能力（Host Effects），**完全不知道也不假设插件会实现什么功能**。未安装或未启用插件时，软件主体保持 100% 纯净本地播放器形态。
> **工程约束**：严格遵守 [AGENTS.md](../AGENTS.md) 的全部红线（零 WebView、低常驻内存、文件名作标题、原子持久化、`xyz.byqy.flashmusic` 路径规范）。

---

## 一、设计原则

1. **一切扩展皆插件（无特权内建功能）**
   - 不设独立的 `themes/` 目录，不在设置页「常规」内置「主题皮肤」入口，不在宿主中硬编码任何具体在线音源、歌词服务或专用业务弹窗。在线搜索也走通用提供者契约（清单 `online_search: true` + `online_library: true` + `online_search` / `search_action` 事件 + `search.results` 通用结果指令），宿主把通用结果直接追加渲染在主界面歌曲列表末尾（本地结果之后），不再使用搜索框下方浮层。
   - 主题皮肤、在线音源、歌词匹配、听歌统计、定时停播、自定义工具等，全部以平等的**插件**形态存在于 `%APPDATA%\xyz.byqy.flashmusic\plugins\`。
2. **零插件零痕迹**
   - 当没有已启用的插件时，主界面（标题栏、侧栏、歌曲列表、歌词面板、控制栏）与原版 `main` 像素级一致。
   - 宿主仅在设置页提供一个统一的「插件」管理入口，用于扫描、启停、配置插件与打开插件目录。
3. **声明与进程分离，按需最小开销**
   - 纯声明式插件（例如仅修改外观的皮肤插件）不需要 `command` 可执行程序，**零子进程开销**。
   - 逻辑/交互类插件采用跨语言短生命周期子进程（`stdin/stdout` JSON / NDJSON 协议），按需启动、超时强杀、Windows 下强制 `CREATE_NO_WINDOW`，崩溃或报错绝不影响主程序播放。
4. **显式权限与最小信任**
   - 所有可能影响宿主状态或本地文件的指令（`effects`）必须在 `plugin.json` 的 `permissions` 中显式声明，宿主逐条校验权限与路径边界，拒绝越权调用。

---

## 二、统一插件包规范

### 2.1 目录结构

- 唯一扫描根目录：`%APPDATA%\xyz.byqy.flashmusic\plugins\`
- 每个插件占据一个独立子目录，目录名作为默认插件 ID（仅允许 ASCII `a-zA-Z0-9-_`，长度 `1..=64`）：

```text
%APPDATA%\xyz.byqy.flashmusic\plugins\
├── aurora-night\                # 示例 A：纯声明式多主题外观插件（无需代码/进程）
│   ├── plugin.json              # themes[] 声明、可调变量 settings
│   ├── bg.jpg                   # 背景图（可选）
│   ├── themes\                  # 外部主题 JSON（file 引用，可选）
│   ├── previews\                # 主题效果图（可选，推荐 16:10）
│   └── fonts\                   # 主题字体 .ttf / .otf（可选）
└── sample-tool\                 # 示例 B：跨语言交互插件（Python / Node / Go / Rust 皆可）
    ├── plugin.json
    └── main.py
```

- 扫描规则：单个插件的 `plugin.json` 缺失或解析失败时静默跳过并记录日志，不影响其他插件与主程序启动。
- 插件目录内任意资源文件（主题 JSON、效果图、字体、背景图）均通过 `resolve_safe_plugin_subfile` 统一安全校验：禁止 `..` 路径穿越、绝对路径与符号链接逃逸，限定扩展名白名单与单文件体积上限；扫描期仅预读主题 JSON 与记录图片路径，**绝不解码效果图像素**。

### 2.2 `plugin.json` 清单规范

```json
{
  "api_version": 1,
  "id": "example-plugin",
  "name": "示例插件",
  "version": "1.0.0",
  "author": "community",
  "description": "一句话说明插件用途",
  "permissions": [
    "ui.modal",
    "library.import",
    "lyrics.write"
  ],
  "command": ["python", "main.py"],
  "timeout_ms": 30000,
  "slots": [
    {
      "id": "open_panel",
      "mount": "titlebar.action",
      "label": "扩展工具",
      "tooltip": "打开扩展工具",
      "icon": "sparkles"
    },
    {
      "id": "match_current",
      "mount": "lyrics.empty",
      "label": "查找歌词"
    }
  ],
  "hooks": [
    "on_track_change"
  ],
  "settings": [
    {
      "key": "save_dir",
      "label": "保存目录",
      "type": "dir",
      "default": ""
    },
    {
      "key": "mode",
      "label": "工作模式",
      "type": "select",
      "options": ["fast", "accurate"],
      "default": "fast"
    },
    {
      "key": "token",
      "label": "访问令牌（可选）",
      "type": "password",
      "default": ""
    },
    {
      "key": "auto_run",
      "label": "自动执行",
      "type": "toggle",
      "default": "false"
    },
    {
      "key": "glow",
      "label": "光斑强度",
      "type": "range",
      "min": 16,
      "max": 160,
      "step": 16,
      "default": "85"
    },
    {
      "key": "accent",
      "label": "主题强调色",
      "type": "color",
      "default": "#22d3ee"
    }
  ],
  "themes": [],
  "online_search": true,
  "online_library": true,
  "appearance": null
}
```

#### 关键字段说明

| 字段 | 必填 | 说明 |
| --- | --- | --- |
| `api_version` | 否（默认 `1`） | 协议主版本号，不兼容版本跳过加载 |
| `id` | 否（默认目录名） | 插件唯一标识，需符合 `is_valid_plugin_id` |
| `name` | 是 | 显示名称（非空） |
| `version` / `author` / `description` | 否 | 元信息，在设置页「插件」列表展示 |
| `permissions` | 否（默认 `[]`） | 显式权限列表（见 2.3） |
| `command` | 否 | 可执行入口数组（如 `["python", "main.py"]` 或 `["./tool.exe"]`）。省略时表示**纯声明式插件** |
| `timeout_ms` | 否（默认 `30000`） | 单次调用超时上限（范围钳制 `1_000..=300_000`） |
| `slots` | 否（默认 `[]`） | 声明挂载到宿主匿名槽位的入口按钮 |
| `hooks` | 否（默认 `[]`） | 声明订阅的宿主事件钩子（需同时具备 `command`） |
| `settings` | 否（默认 `[]`） | 通用配置项声明，支持 `text` / `password` / `select` / `toggle` / `dir` / `range` / `color`；`range` 支持 `min` / `max` / `step`（滑块 + 实时数值） |
| `themes` | 否（默认 `[]`） | 多主题清单（每个插件最多保留前 `32` 套；需具备 `appearance` 权限）；每套主题可内联 `appearance`、通过 `file` 引用外部主题 JSON、或通过 `variants.dark` / `variants.light` 深浅自适应，详见第六章 |
| `appearance` | 否 | 旧版单主题静态外观覆写声明（需具备 `appearance` 权限），自动兼容映射为 `id = "default"` 的单套主题；启用插件即生效、禁用即撤销，**零子进程启动** |
| `online_search` | 否（默认 `false`） | 声明该插件为在线搜索提供者（布尔）。仅当插件已启用、存在 `command` 且 `online_search == true` 时生效；多个提供者按扫描顺序（插件 ID 升序）取第一个；不新增权限/挂载点/钩子枚举，旧宿主忽略该字段 |
| `online_library` | 否（默认 `false`） | 声明该插件支持把联网结果直接融入主歌曲列表（缓存入库 + 正式下载）。只有已启用、`online_search == true`、`online_library == true` 且存在 `command` 的插件才提供搜索框在线搜索入口；旧插件（缺省 `false`）不出现该入口，原有标题栏下载图标打开的插件弹窗照旧可用 |

### 2.3 显式权限模型（`permissions`）

| 权限名 | 允许调用的能力 |
| --- | --- |
| `appearance` | 静态 `appearance` / `themes` 声明，以及运行时 `appearance.apply` / `appearance.reset` / `appearance.select_theme` 指令 |
| `ui.modal` | `ui.open_modal` / `ui.update_modal` / `ui.close_modal` / `search.results`（联网搜索结果复用权限） |
| `ui.toast` | `ui.toast` 轻提示 |
| `library.import` | `library.import_file`（将本地音频文件安全导入曲库，含联网缓存入库 `pending_download`、正式下载迁移 `replaces_path` 与 `source_item_id` 移除联网行） |
| `lyrics.write` | `lyrics.save`（为指定曲目写入 `.lrc` 并刷新歌词） |
| `player.control` | `player.play_track` / `player.pause` / `player.toggle` / `player.next` / `player.prev` / `player.preview_file` / `player.preview_stop` |
| `events.playback` | 订阅 `on_track_change` / `on_play_state_change` 钩子 |

> 设置页「插件」卡片直接将每个插件的 `permissions` 渲染为语义化徽章，用户在启用前可直观看到该插件申请的能力边界。
> 隐私与日志约束：宿主**严禁**在任何错误提示或日志中输出插件 `config`（尤其 `password` 类型字段）。

---

## 三、宿主扩展点（Slots & Hooks）

### 3.1 UI 匿名挂载点（Slots）

宿主只在固定位置保留扩展槽位，**按插件启用顺序渲染**；无插件注册该槽位时不渲染任何元素，不占用布局像素：

| `mount` 值 | 宿主位置 | 触发时自动附带的 `context` | 图标支持 |
| --- | --- | --- | --- |
| `titlebar.action` | 标题栏右侧（设置齿轮按钮左侧） | 全局播放上下文 | 宿主内置通用图标名（如 `plug`/`sparkles`/`search`/`palette`/`clock`/`sliders`），缺省 `plug` |
| `sidebar.footer` | 歌单侧栏底部操作区 | 全局播放上下文 + 当前视图 ID | 同上 |
| `track.action` | 歌曲行 hover 操作区统一扩展图标按钮（仅当至少 1 个插件注册时显示；点击弹出紧凑菜单列出所有注册项，避免挤爆行宽） | 全局上下文 + **被点击的 `target_track`** | 文本菜单项 |
| `lyrics.empty` | 歌词面板「暂无歌词」提示下方按钮组 | 全局上下文 + 当前播放曲目 | 文本按钮 |
| `lyrics.context_menu` | 歌词面板已有歌词时的右键扩展菜单（无插件注册时不弹菜单） | 全局上下文 + 当前播放曲目 | 文本菜单项 |

> 注：如果同一个 `slot` 被多个插件注册，宿主按插件启用顺序并列展示（`track.action` 收纳在统一的扩展菜单中），点击某按钮只触发对应插件的 `slot_click` 事件。

### 3.2 生命周期与播放钩子（Hooks）

当插件声明了 `command` 与对应 `hooks` 时，宿主在下列时机异步触发（不阻塞 UI 线程）：

- `on_startup`：软件启动完成且曲库/状态加载完毕后，对已启用且声明该钩子的插件触发一次（用于恢复动态 `appearance` 或初始化状态）
- `on_enable`：用户在设置页启用该插件时触发一次
- `on_disable`：用户在设置页禁用该插件时触发一次
- `on_track_change`：当前播放曲目切换时触发（需 `events.playback` 权限）
- `on_play_state_change`：播放/暂停状态变更时触发（需 `events.playback` 权限）

#### 防进程风暴与并发限制
- **300ms 尾随防抖**：`on_track_change` 与 `on_play_state_change` 经过 300ms 防抖后再派发，避免用户连续快切歌曲时瞬间拉起大量子进程。
- **可取消替换与并发限制**：对于 `on_track_change` / `on_play_state_change`，当新的防抖事件到期而同一插件旧钩子仍在运行时，宿主**立即中止旧子进程（`abort`）并派发最新事件**，确保快速连切歌曲后绝不丢失最终目标曲目；其他钩子保持单插件互斥；所有后台钩子超时上限 `5_000ms`、全局并发上限 `<= 4`。

### 3.3 全局单激活主题与外观覆写冲突策略

主题采用**全局单激活**（`PluginsState.active_theme: Option<ActiveThemeRef>`），同一时刻只允许一个插件的一套主题生效，彻底消除多静态外观插件叠栈造成的配色串扰：

- **静态主题激活**：用户在「设置 → 插件 → 主题画廊」中单击某套主题卡片，即写入 `active_theme = { pluginId, themeId }` 并立即生效；旧版仅有 `appearance` 的插件自动映射为 `id = "default"`。
- **旧配置兼容迁移**：若旧 `state.json` 中 `active_theme` 为空且存在已启用的旧式静态外观插件，启动时自动迁移到最后一个启用的外观插件的第一套主题。
- **动态临时覆写**：运行时 `appearance.apply` 作为单动态覆写层（拥有最高优先级，仅作用于发送方插件）；`appearance.reset` 清除该临时覆写并回到已激活的静态主题。
- **干净撤销**：当激活主题所属插件被禁用、卸载或重载时清空 `active_theme`；无动态覆写、无激活主题时 100% 还原宿主内置主题并立即释放背景图与主题字体句柄。
- **主题画廊零常驻内存**：打开画廊时递增 `theme_gallery_gen`，后台 `spawn_blocking` 异步生成长边 `<= 360px` 的缩略图；返回插件列表、切设置分组、关闭设置、卸载/重载插件、关闭主窗口到托盘时全部清空 `theme_gallery_thumbs`。
- **与内置深浅色 / 强调色协同**：`AppearancePatch.base` 省略时跟随宿主当前深浅色；`accent_policy = "respect_user"`（默认）时用户手动选色优先，`"prefer_theme"` 时主题强调色优先；文字与主背景对比度低于 `2.2` 时由对比度护栏自动回退可读默认文字色。

---

## 四、跨语言通信协议（stdin/stdout JSON & NDJSON）

### 4.1 进程调用约束

- 启动器解析 `command[0]`：若为相对路径且在插件目录内存在同名文件，则解析为插件目录内绝对路径；否则交由系统 `PATH` 查找（如 `python`、`node`）。
- 工作目录固定为该插件目录 `plugin.dir`。
- Windows 下统一附带 `CREATE_NO_WINDOW (0x0800_0000)`，严禁弹出黑色控制台窗口。
- 宿主写入单行 JSON 请求至 `stdin` 并立即关闭 `stdin`；从 `stdout` 按行流式读取 NDJSON（**单次调用累计 stdout 读取上限 `4 MB`**，超限立即终止子进程并返回错误，防止死循环或恶意输出撑爆内存）：
  - 中间行（可选）：`{ "progress": 0.45, "message": "处理中 45%" }`；
  - 最终行（必填）：`{ "ok": true, "effects": [...] }` 或 `{ "ok": false, "error": "错误原因" }`。
- **实时进度流与任务取消机制**：前台交互调用（`slot_click` / `ui_action` / `online_search` / `search_action`）通过 `tokio::sync::mpsc` 通道向 UI 实时推送 `Progress` 与 `Finished` 事件（无需引入额外异步流 crate），并持有可取消句柄（`AbortHandle` + `kill_on_drop(true)`）。
- **防重入与防乱序（`request_id` 令牌）**：每次前台交互递增 `request_id: u64`；弹窗进入 `busy` 态时禁用重复提交并允许点击「取消」或关闭弹窗以立即终止子进程；任何 `request_id` 不匹配的过期事件一律丢弃。
- 超过 `timeout_ms` 由宿主立即终止子进程（`kill_on_drop(true)`）并返回超时错误提示。

### 4.2 宿主 → 插件：统一请求信封

```json
{
  "api_version": 1,
  "event": "slot_click",
  "payload": {
    "slot_id": "open_panel"
  },
  "config": {
    "save_dir": "D:\\Music",
    "mode": "fast"
  },
  "context": {
    "language": "zh",
    "is_dark": true,
    "accent_color": "#8b5cf6",
    "is_playing": true,
    "position_secs": 42.5,
    "has_lyrics": true,
    "current_track": {
      "id": "a1b2c3d4e5f60708",
      "title": "云の泣 - 青玉案",
      "path": "D:\\Music\\云の泣 - 青玉案.flac",
      "duration": 248
    },
    "target_track": null,
    "watched_folders": ["D:\\Music"],
    "lyric_folders": [],
    "plugin_dir": "C:\\Users\\byqy\\AppData\\Roaming\\xyz.byqy.flashmusic\\plugins\\sample-tool",
    "cache_dir": "C:\\Users\\byqy\\AppData\\Local\\xyz.byqy.flashmusic\\online_cache\\sample-tool"
  }
}
```

#### 标准 `event` 类型

| `event` | `payload` 结构 |
| --- | --- |
| `slot_click` | `{ "slot_id": "<slot.id>" }` |
| `ui_action` | `{ "modal_id": "<id>", "action_id": "<btn/submit id>", "item_id": "<可选列表项 id>", "form": { "<field_key>": "<value>" }, "state": <插件透传的任意 JSON 状态> }` |
| `hook` | `{ "name": "on_startup" \| "on_enable" \| "on_disable" \| "on_track_change" \| "on_play_state_change" }` |
| `online_search` | `{ "query": "<去首尾空白后的非空搜索词>" }`（宿主仅在用户按回车或显式点击在线搜索入口时派发） |
| `search_action` | `{ "action_id": "<id>", "item_id": "<id>" \| null, "query": "<当前搜索词>", "state": <插件上次通过 search.results 返回的 state 原样>, "cache_path"?: "<缓存文件绝对路径>" }`（`cache_path` 仅在已缓存曲目正式下载时携带） |

> 注意 `state` 字段：宿主不保存插件的业务数据结构，但允许插件在 `modal` 或 `search.results` 中附带一个不透明的 `state: serde_json::Value`，宿主在下次 `ui_action` / `search_action` 时原样回传给插件。这样短生命周期子进程也能轻松实现翻页、选中源切换、多步向导、搜索分页等有状态交互！

### 4.3 插件 → 宿主：统一响应与受控指令（`effects`）

```json
{
  "ok": true,
  "effects": [
    {
      "type": "ui.open_modal",
      "modal": { ... }
    },
    {
      "type": "ui.toast",
      "message": "操作成功",
      "level": "info"
    }
  ]
}
```

#### 完整 `effects` 指令集

| `type` | 所需权限 | 参数说明 | 宿主安全校验与行为 |
| --- | --- | --- | --- |
| `ui.open_modal` | `ui.modal` | `modal: PluginModalSchema` | 打开或替换通用原生模态弹窗 |
| `ui.update_modal` | `ui.modal` | `modal: PluginModalSchema` | 仅当当前弹窗属于该插件时更新内容 |
| `ui.close_modal` | `ui.modal` | 无 | 关闭当前由该插件打开的弹窗 |
| `ui.toast` | `ui.toast` | `message: String`, `level?: "info" \| "success" \| "error"` | 在主窗口底部展示轻量自动消失提示条（3.5s） |
| `appearance.apply` | `appearance` | `patch: AppearancePatch` | 校验图片路径在插件目录内且 `<= 10 MB`，设置为单动态临时覆写并立即重绘；不改写 `active_theme` |
| `appearance.reset` | `appearance` | 无 | 仅清除发送方插件的动态临时覆写，回到单激活静态主题并释放多余图片句柄 |
| `appearance.select_theme` | `appearance` | `theme_id: String` | 声明式切换发送方插件**自有**主题（宿主校验 `theme_id` 归属，禁止跨插件切换），写入全局 `active_theme` 并刷新画廊选中态、背景纹理与桌面歌词 |
| `library.import_file` | `library.import` | `file_path: String`, `auto_play?: bool`（默认 `false`）, `reveal?: bool`（默认 `false`）, `pending_download?: bool`（默认 `false`）, `source_item_id?: String \| null`, `replaces_path?: String \| null` | `canonicalize` 校验文件存在、扩展名为 `mp3/flac/wav/m4a/ogg`，且位于该插件 `dir`、插件 `dir` 类型配置项、宿主 `watched_folders` 或该插件宿主缓存目录（`context.cache_dir`）之一内；`pending_download=true` 时还要求文件位于该插件缓存目录内。读取 `lofty` 时长、生成 FNV-1a ID、文件名去扩展名作标题，按现有去重合并规则（不破坏原序、补填时长）入库并原子落盘；若同一 `source_item_id` 的 pending 曲目或同路径曲目已存在则复用而不重复添加。`pending_download=true` 时记录 pending 元信息（插件 ID、`item_id`、`query`、最近一次 `search.results` 的 `state`、role=download 动作 ID、缓存路径）并持久化；`source_item_id` 在成功导入后从当前联网结果移除对应行。`replaces_path` 非空时按原缓存路径把 pending 曲目迁移到新 `file_path`（更新路径/FNV ID/标题及歌单、收藏、历史、当前曲、待播放队列等全部引用，保持列表顺序与当前播放，清除 pending 标记；不自动播放、不清搜索、不切视图）。处理时若当前有应用内试听会先停止试听。仅当 `reveal=true && auto_play=true` 时，导入完成后额外切到「全部歌曲」、清空搜索词与搜索焦点/相关动画状态、关闭设置页、重建列表缓存、按原逻辑起播并滚动定位到刚导入曲目（来源保持全部歌曲）；`reveal=true && auto_play=false` 视为仅导入（不切视图），`reveal=false` 时完全保持旧行为（`auto_play` 仅起播，不换视图、不清搜索、不滚动）。缓存入库的 `auto_play=true` 为普通起播（不是试听）；若当前浏览视图不含新曲，播放队列来源回退为「全部歌曲」以保持队列与当前曲一致 |
| `lyrics.save` | `lyrics.write` | `track_id?: String`（默认当前曲）, `lrc: String` | 校验 `lrc.len() <= 2 MB` 且曲目存在，UTF-8 写入音频同目录同名 `.lrc`（若不可写回退首个 `lyric_folders`），若为当前播放曲则立即刷新主歌词与桌面歌词 |
| `player.play_track` | `player.control` | `track_id: String` | 若曲目存在于曲库，显式起播该曲 |
| `player.pause` | `player.control` | 无 | 暂停播放 |
| `player.toggle` | `player.control` | 无 | 切换播放/暂停 |
| `player.next` | `player.control` | 无 | 下一首 |
| `player.prev` | `player.control` | 无 | 上一首 |
| `player.preview_file` | `player.control` | `file_path: String` | 应用内试听指定音频文件：路径安全校验复用 `library.import_file` 的授权根目录（插件 `dir`、插件 `dir` 类型配置项、宿主 `watched_folders`）与音频格式限制（`mp3/flac/wav/m4a/ogg`，拒绝越界路径）；校验或播放失败仅以 Toast 报错，不影响整条插件响应。试听使用独立于主播放器的引擎，不写入曲库与 `state.json`，不改变主播放器的曲目/播放态/进度/歌词/队列/托盘/任务栏与播放钩子；音量跟随当前宿主音量，EQ 跟随宿主 EQ。开始前先停止已有试听；若主播放器正在播放，按现有暂停逻辑暂停主播放（保留主曲目与进度）。新的 `player.preview_file`、`player.preview_stop`、`library.import_file`、任何主播放起播/恢复、关闭发起预览的插件弹窗、禁用/卸载/重载该插件或退出应用均会停止试听；试听自然结束或出错仅释放试听引擎，绝不触发主播放器自动下一首或写盘 |
| `player.preview_stop` | `player.control` | 无 | 停止当前应用内试听并释放试听引擎 |
| `search.results` | `ui.modal` | 全部可选：`query?: String`（回显）、`items?: ListItemSchema[]`（与通用列表项同结构）、`state?: JSON`、`status?: String`、`status_level?: "info" \| "success" \| "error"`、`empty_text?: String`、`actions?: ModalButton[]` | 仅用于联网搜索（旧宿主不会派发 `online_search`/`search_action`，因此收不到该指令）。更新当前联网搜索结果区的 items/state/status/status_level/empty_text；`items[].actions` 中 `role == "cache"` 用于双击行（缓存入库并播放）、`role == "download"` 用于点击行图标/已缓存曲目下载按钮（直接正式下载或缓存转存），其它动作与字段在列表行中忽略；条目只渲染 `title` 与图标。`state` 在下次 `search_action` 原样回传，并随 pending 曲目持久化用于后续正式下载。无会话或插件不匹配时静默忽略 |

> **协议兼容性**：`api_version` 保持 `1`。上述 `actions` / `role`、`reveal`、`library.import_file` 的 `pending_download` / `source_item_id` / `replaces_path`、`player.preview_file` / `player.preview_stop` 与在线搜索（`online_search` / `online_library` 清单字段、`online_search` / `search_action` 事件、`search.results` 指令、`search_action` 的 `cache_path`）均为向后兼容的可选新增能力，**不新增权限、挂载点或钩子枚举**。旧宿主不会派发在线搜索事件，旧插件不声明 `online_library` 时宿主搜索框在线入口不出现而原插件弹窗照旧；未声明 `ui.modal` 权限的插件发出的 `search.results` 会被权限拦截。

### 4.4 联网歌曲融入主歌曲列表（宿主行为约定）

- **仅显式触发才联网**：本地即时过滤完全不变，用户输入时绝不联网。只有存在可用提供者（已启用 + `online_search == true` + `online_library == true` + 有 `command`）时才出现搜索框在线入口；触发方式为标题栏搜索框回车、搜索框内「在线搜索」小按钮，或本地无结果空状态里的提示按钮。旧插件（无 `online_library`）不出现这些入口，其标题栏槽位/下载图标打开的插件弹窗不受影响。
- **结果直接进列表**：在线结果追加渲染在主界面歌曲列表末尾（本地过滤结果之后），不再显示搜索框下方浮层；联网行与本地行同为 34px 单行，只显示 `item.title` 与右侧图标（常态为网络图标，鼠标悬停该行变为下载图标）。加载中/失败/空结果在列表内显示不可交互状态行或可重试状态行，不静默。
- **交互**：点击未缓存行右侧图标（role=`download`）派发 `search_action` 直接正式下载；双击该行（非图标，role=`cache`）派发 `search_action` 缓存入库。联网行不参与本地播放队列、拖拽、收藏、歌单、改名、删除等；未缓存行绝不进入播放队列。某个在线动作进行中禁用重复触发并显示加载状态，失败以 toast 提示并保留该行。
- **缓存与正式下载**：缓存动作成功后插件通过 `library.import_file` 传入 `pending_download=true` 与 `source_item_id`，宿主把缓存文件作为普通 Track 入库并持久化 pending 元信息（插件 ID、item_id、query、state、download 动作 ID、缓存路径），按 `auto_play` 起播并从联网结果移除该行；缓存后的歌常驻本地曲库（可播放、歌单、收藏、历史、队列等），仅多一个常显的下载按钮。点击该按钮派发带 `cache_path` 的 `search_action`（role=`download` 动作），插件把缓存文件转入正式保存目录后以 `replaces_path` 回传，宿主原地迁移曲目记录（路径/FNV ID/标题/全部引用/当前播放），清除 pending 标记，不自动播放、不清搜索、不切视图。插件未安装/未启用时下载按钮隐藏或禁用，曲目仍可播放。
- **清理语义**：搜索词一旦变化（输入/清空/IME 上屏）立即移除未缓存的联网行，并取消进行中的在线搜索/联网结果行动作请求；已缓存入库的曲目保留。按 `Esc` 或清空搜索同样清除未缓存行。打开任何插件弹窗、进入设置页、禁用/卸载/重载提供者或退出应用时清理联网状态并取消进行中的在线搜索/联网结果行动作请求，已缓存曲目与 pending 映射保留。
- **旧入口保留**：原有标题栏插件槽位/下载图标 → 插件弹窗入口与旧弹窗内的搜索/试听/下载路径不受影响。

---

## 五、通用声明式 UI 渲染器（Generic UI Schema）

宿主只编写**一个**通用原生弹窗渲染器 `src/ui/views/plugin_modal.rs`（以及对应通用表单状态），彻底消灭业务专属弹窗。

### 5.1 弹窗顶层结构（`PluginModalSchema`）

```json
{
  "id": "main",
  "title": "窗口标题",
  "subtitle": "可选副标题",
  "width": 500,
  "height": 420,
  "state": { "selected_tab": "a" },
  "body": [ ... ],
  "footer": {
    "status": "可选底部状态文案",
    "status_level": "info",
    "actions": [
      { "id": "close", "label": "关闭", "style": "secondary" }
    ]
  }
}
```

### 5.2 通用组件原语（`UiNode`）

所有组件自动继承当前 `UiPalette`、用户字体、圆角与触摸滚动适配：

| `type` | 关键字段 | 交互行为 |
| --- | --- | --- |
| `text` | `content`, `variant?: "title" \| "body" \| "muted"` | 纯文本展示 |
| `alert` | `content`, `level?: "info" \| "success" \| "error"` | 带语义色背景的提示框 |
| `divider` | 无 | 1px 分隔线 |
| `chips` | `key`, `options: [{ value, label }]`, `value` | 横向标签选择器，切换时写入 `form[key]`，若设置 `action_id` 则立刻触发 `ui_action` |
| `search_bar` | `key`, `placeholder`, `value`, `button_label`, `action_id` | 输入框 + 提交按钮，回车或点击按钮触发 `ui_action(action_id)` |
| `input` | `key`, `label`, `placeholder`, `value`, `secret?: bool` | 通用单行文本/密码输入 |
| `select` | `key`, `label`, `options: [String]`, `value` | 通用选项切换 |
| `button_row` | `buttons: [{ id, label, style?: "primary" \| "secondary" \| "danger", disabled?: bool }]` | 横向按钮组，点击触发 `ui_action(id)` |
| `progress` | `value?: 0.0..1.0`, `label?: String` | 进度条（`value` 缺省时显示文本态加载提示） |
| `list` | `empty_text`, `items: [{ id, title, subtitle?, badge?, action_label?, action_id?, disabled?, actions?: [{ id, label, style?, disabled?, role? }] }]` | 通用滚动列表；**整行不可点击**。若某个 `item.actions` 非空，则在行右侧按声明顺序渲染这些按钮（复用按钮样式与禁用逻辑，同时遵守 `item.disabled` 与弹窗 `busy`），点击回传 `ui_action(action_id=btn.id, item_id=item.id)`；若 `actions` 为空则完全保持旧的 `action_label` / `action_id` 单按钮路径（默认标签为确认文案），点击回传 `ui_action(action_id=item.action_id, item_id=item.id)`。`role` 为可选语义字段，弹窗列表渲染忽略它，联网结果列表用 `cache` / `download` 选择双击缓存与图标下载动作 |

> **极简且完备**：仅用这 10 个纯通用 UI 积木，就能无障碍表达在线搜索下载、歌词候选匹配、多主题切换器、定时停止设置、听歌统计排行榜等几乎所有桌面工具界面，而宿主代码里**连一个“歌曲搜索”或“主题卡片”的字段都不存在**。
> **键盘与输入法兼容**：当通用插件弹窗打开时，宿主暂停响应全局单键播放快捷键（如 `Space` / 方向键），防止输入框打字误触；支持 `Esc` 关闭弹窗并取消进行中的任务；弹窗内输入框与现有 Win32 IME 中文上屏逻辑完全兼容。

---

## 六、多主题与外观覆写协议（`AppearancePatch`）

宿主在渲染层仅保留一个通用样式覆盖通道（`active_theme` 对应单一 `AppearancePatch` + 单动态临时覆写），不附带任何具体皮肤业务硬编码；用户通过「设置 → 插件 → 主题画廊」选主题。

### 6.1 清单 `themes[]` 多主题声明

每个插件最多保留前 `32` 套主题，单套 `PluginThemeEntry` 支持三种声明方式（可混用）：

| 字段 | 说明 |
| --- | --- |
| `id` / `name` / `description` | 插件内唯一主题 ID（复用 `is_valid_plugin_id`）、支持 `LocalizedText` 的名称与简介 |
| `preview` | 效果图声明：`swatches`（最多 4 个代表色）、`image`、`image_dark`、`image_light`（`png/jpg/jpeg/webp`，`<= 2 MB`，推荐 16:10）；缺图时画廊自动用代表色 Canvas 骨架兜底 |
| `appearance` | **内联**完整 `AppearancePatch` |
| `file` | **外部主题 JSON** 相对路径（插件目录内，`<= 256 KB`），内容为单个 `AppearancePatch` 或含 `variants` 的包装对象；扫描期预读，避免 `plugin.json` 臃肿 |
| `variants` | **深浅双态自适应** `{ "dark": AppearancePatch, "light": AppearancePatch }`，按宿主当前深浅态择一（缺省态回退另一态） |

旧版顶层 `appearance` 自动映射为该插件下 `id = "default"` 的单套主题，旧插件无需修改即可出现在主题画廊。

### 6.2 `AppearancePatch` 完整 Schema

```json
{
  "base": "dark",
  "accent": "${var.accent}",
  "accent_policy": "prefer_theme",
  "background_layers": [
    {
      "type": "mesh",
      "base_color": "#0b1120",
      "blobs": [
        { "x": 0.18, "y": 0.22, "radius": 0.65, "color": "#22d3ee${var.glow}" }
      ]
    },
    {
      "type": "gradient",
      "stops": [
        { "offset": 0.0, "color": "#0b112000" },
        { "offset": 1.0, "color": "#1e1b4baa" }
      ],
      "angle": 135,
      "kind": "linear",
      "cx": 0.5,
      "cy": 0.5
    },
    {
      "type": "image",
      "image": "bg.jpg",
      "fit": "cover",
      "opacity": 0.92,
      "scrim": "#0d0f18a8",
      "blur": 12,
      "brightness": 0.95,
      "saturation": 1.1,
      "tint": "#1e1b4b33"
    }
  ],
  "surface": {
    "panel_opacity": 0.72,
    "controls_opacity": 0.84,
    "titlebar_opacity": 0.80,
    "sidebar_opacity": 0.86,
    "lyrics_opacity": 0.78,
    "elevated_opacity": 0.95,
    "modal_scrim": "#00000073",
    "chrome_style": "floating",
    "divider_style": "line"
  },
  "geometry": {
    "radius_sm": 4,
    "radius_md": 6,
    "radius_lg": 10,
    "radius_pill": 999,
    "radius_panel": 12,
    "border_width": 1,
    "shadow_strength": "subtle",
    "shadow_color": "#00000040"
  },
  "components": {
    "song_list": { "density": "normal", "active_style": "pill", "zebra_stripe": null },
    "controls": { "play_button_style": "gradient", "play_button_radius": 24, "play_button_glow": 0.35, "progress_height": 4, "progress_thumb": "circle" },
    "lyrics": { "align": "center", "highlight_mode": "karaoke_sweep", "active_scale": 1.25, "inactive_opacity": 0.32, "fade_mask_ratio": 0.18, "line_height": 50 },
    "sidebar": { "active_style": "tint", "item_radius": 6, "item_height": 30 },
    "titlebar": { "search_style": "rounded", "separator": true },
    "desktop_lyrics": { "follow_theme": true, "played_from": "#a78bfa", "played_to": "#6366f1", "unplayed_color": "#ffffffc7" }
  },
  "typography": {
    "font_family": "MyFont",
    "font_file": "fonts/MyFont.ttf",
    "font_policy": "prefer_theme",
    "font_scale_offset": 0
  },
  "colors": {
    "bg_primary": "#0e1525",
    "bg_secondary": "#131c31",
    "bg_sidebar": "#101728",
    "bg_lyrics": "#0e1525",
    "bg_titlebar": "#0c1220",
    "bg_controls": "#10182b",
    "bg_elevated": "#1c2742",
    "bg_input": "#162038",
    "text_primary": "#f1f5f9",
    "text_secondary": "#94a3b8",
    "text_tertiary": "#64748b",
    "border": "#ffffff1a",
    "hover": "#ffffff14",
    "accent_soft": "#22d3ee1f",
    "brand_from": "#8b5cf6",
    "brand_to": "#6366f1",
    "glass_highlight": "#ffffff26"
  }
}
```

#### 字段要点

- **背景层 `background` / `background_layers`**：旧版单 `background` 兼容保留；`background_layers` 最多叠加 `3` 层（非空时优先于旧字段）。支持 `solid`、`gradient`（`stops` 2~6 个多色标优先于 `from`/`via`/`to`，`kind` 支持 `linear` / `radial`，`cx`/`cy` 为归一化中心）、`mesh`（`base_color` + 2~5 个柔和径向光斑，离屏生成 `320×180` RGBA 缓存）、`image`（`blur` 0..=40、`brightness` 0.4..=1.6、`saturation` 0..=2.0、`tint` 叠色；图片在后台线程预处理，通过 `bg_load_gen` 代际号与缓存键防并发乱序）。
- **`surface`**：六区域不透明度（面板/控制栏/标题栏/侧栏/歌词/浮层）均钳位 `0.15..=1.0`；`chrome_style = "floating"` 仅在面板内部添加留白与圆角卡片，不改变五态面板宽度恒等式；`divider_style` 支持 `line` / `none` / `gap`。
- **`geometry`**：圆角、边框宽、阴影强度与阴影色；所有数值经 `is_finite()` 与范围钳位，非法值回退默认，绝不污染渲染。
- **`components`**：歌曲行密度（`compact` / `normal` / `comfortable`）与选中态（`tint` / `pill` / `left_bar` / `border`）、播放按钮四态与光晕、进度条高度与拇指形态、歌词对齐/扫词/整句高亮/缩放/渐隐/行高、侧栏项高度与圆角、标题栏搜索与分隔线、桌面歌词颜色跟随（`follow_theme` 时同步扫词色，且**严禁添加描边或阴影、保持整像素字号**）。
- **`typography`**：`font_family` 指定系统字体族名，`font_file` 指向插件目录内 `.ttf` / `.otf`（`<= 15 MB`，防路径逃逸），宿主解析 SFNT 族名后异步 `iced::font::load`；`font_policy = "prefer_theme"` 时主题字体优先于用户字体，默认 `"respect_user"` 尊重用户选字。
- **`colors`**：支持 `#rrggbb` / `#rrggbbaa`，覆盖语义色槽（含六区域背景、悬浮卡片高光、Tooltip、滚动条、危险/成功色等）；`accent_policy = "prefer_theme"` 时主题强调色优先于用户自定义色。

### 6.3 声明式可调变量 `${var.*}`

在 `settings` 中声明 `range` / `color` 等控件后，可在 `appearance` 任意字符串字段中插入 `${var.<key>}`；宿主在**反序列化为 `AppearancePatch` 之前**先递归插值，随后统一做数值钳位：

- 整串为 `${var.key}` 且配置值可解析为有限数字时，自动转成 JSON 数字（适合 `radius_md`、`opacity`、`blur` 等数值字段）；
- 作为子串嵌入时按字符串替换（如 `"#22d3ee${var.glow}"` 拼出 `#22d3ee55`）；
- 未配置变量替换为空串，若导致颜色/数值非法则安全回退默认值。
- 修改 `range` / `color` 配置时，若当前激活主题属于该插件，立即重算插值并实时刷新界面与桌面歌词，随后异步节流落盘。

### 6.4 资源与内存约束

- 主题 JSON `<= 256 KB`、效果图 `<= 2 MB`、字体 `<= 15 MB`、背景图 `<= 10 MB`，全部限制在插件目录内且仅允许白名单扩展名。
- 仅在存在有效 `AppearancePatch` 且包含富背景时按需生成离屏纹理/解码图句柄；无外观插件或禁用插件时句柄为 `None`，面板透明度保持 `1.0`，零额外内存与渲染开销。
- 最小化到托盘关闭主窗口时释放窗口渲染缓冲与画廊缩略图，维持 `10~15 MB` 后台驻留指标。

---

## 七、持久化与状态边界

`PersistedState`（[src/models.rs](../src/models.rs)）新增插件通用状态、全局单激活主题引用与联网缓存 pending 映射（均带 `#[serde(default)]` 向后兼容，`version` 仍为 `1`、`PLUGIN_API_VERSION` 仍为 `1`）：

```rust
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ActiveThemeRef {
    #[serde(default)]
    pub plugin_id: String,
    #[serde(default)]
    pub theme_id: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct PluginsState {
    /// 已启用的插件 ID 列表（顺序即槽位顺序）
    #[serde(default)]
    pub enabled_ids: Vec<String>,
    /// 各插件的通用配置键值：plugin_id -> (key -> value)
    #[serde(default)]
    pub configs: HashMap<String, HashMap<String, String>>,
    /// 全局唯一激活的插件主题（同一时刻只允许一套生效）
    #[serde(default)]
    pub active_theme: Option<ActiveThemeRef>,
}

/// 联网缓存但尚未正式下载的曲目元信息（键为曲目 ID）
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct PendingDownload {
    pub plugin_id: String,
    pub item_id: String,
    pub query: String,
    pub state: serde_json::Value,
    pub download_action_id: String,
    pub cache_path: String,
}
```

- 宿主为每个插件管理独立持久缓存目录 `%LOCALAPPDATA%\xyz.byqy.flashmusic\online_cache\<plugin_id>`（注入 `context.cache_dir`，并加入该插件允许导入根目录）；该目录不随插件卸载删除。缓存入库的曲目是普通 `Track`（标题=文件名去扩展名），可参与播放、歌单、收藏、历史与队列；pending 标记仅在存在有效曲目且缓存文件存在时保留，曲库清理、移除、重命名、路径迁移与正式下载迁移时同步维护映射。
- 严格禁止在 `PersistedState` 中写入任何 `active_theme_pack`（具体皮肤包名）、`download_dir` 等具体业务字段；通用声明式引用 `active_theme = { pluginId, themeId }` 是唯一允许的主题状态。
- 所有保存继续走现有的 `storage::save_state` 临时文件原子替换与备份机制。

---

## 八、模块拆分与分阶段实施计划

为严格遵守 [AGENTS.md](../AGENTS.md) 的单步验证与提交规范，分 4 个独立阶段实施（每阶段均需通过 `cargo fmt --check`、`cargo clippy -- -D warnings`、`cargo test` 并独立 commit）：

| 阶段 | 目标与范围 | 涉及核心文件 | 验收标准 |
| --- | --- | --- | --- |
| **Phase 1：插件核心协议、扫描器与安全执行器** | 定义 `PluginManifest`、`Permission`、`SlotMount`、`AppearancePatch`、`PluginModalSchema`、`HostEffect`；实现插件扫描、权限校验、路径校验、隐藏窗口子进程 NDJSON 执行器与全套单元测试 | `src/models.rs`、`src/services/plugins.rs`、`src/services/mod.rs` | 单元测试覆盖清单解析、路径防穿越、权限拦截、NDJSON 解析、配置合并 |
| **Phase 2：设置页「插件」管理与外观覆写通道** | 在设置页新增第 6 分组「插件」（发现、启停、权限展示、动态配置表单、打开插件目录、刷新）；在 `UiPalette` 与主窗底层接入纯通用的 `AppearancePatch` 渲染通道（支持 `solid`/`gradient`/`image`，仅需启用 `iced` 的 `image` feature） | `Cargo.toml`、`src/i18n.rs`、`src/ui/theme.rs`、`src/ui/views/settings_view.rs`、`src/ui/mod.rs` | 零插件时 UI 与内存 0 回归；放入纯静态主题插件并启用后实时换肤，关闭后彻底还原 |
| **Phase 3：匿名挂载点、事件钩子与通用 UI 渲染器** | 实现 `titlebar.action`、`sidebar.footer`、`track.action`、`lyrics.empty` 匿名槽位；实现通用原生 `plugin_modal.rs` 渲染器、底部 Toast 提示与全部 `HostEffect` 调度器；接入 `on_enable`/`on_disable`/`on_track_change`/`on_play_state_change` | `src/ui/views/plugin_modal.rs`、`src/ui/views/title_bar.rs`、`src/ui/views/playlist_sidebar.rs`、`src/ui/views/song_list.rs`、`src/ui/views/lyrics_panel.rs`、`src/ui/mod.rs` | 宿主不含任何具体业务弹窗，任意插件可通过通用 UI 原语与 Effects 完成完整交互 |
| **Phase 4：解耦验证示例插件与开发文档** | 提供 2 个不同类型示例插件验证低耦合：<br>1. `docs/examples/plugin-aurora-theme/`（纯声明式静态皮肤插件，0 行代码）<br>2. `docs/examples/plugin-sample-python/`（演示多挂载点 + 通用弹窗搜索/列表 + `library.import_file` / `lyrics.save` / `ui.toast`） | `docs/examples/...`、`README.md` | 实测两个完全不同类型的插件在同一套通用协议下无缝运行，禁用后软件完全干净 |

> 上述 4 阶段为基础插件体系的历史实施记录。后续多主题升级按 [THEME_PLUGIN_UPGRADE_PLAN.md](THEME_PLUGIN_UPGRADE_PLAN.md) 分 4 个独立阶段落地：Phase 1 多主题协议与主题画廊页 → Phase 2 富背景引擎与玻璃悬浮卡片材质 → Phase 3 几何形状、核心组件专项定制与主题字体 → Phase 4 声明式可调变量、动态选主题指令与示例文档。各阶段均保持 `api_version = 1` 与 `PersistedState.version = 1` 完全向后兼容，未启用任何外观插件时与 `v1.5.0` 基线 100% 一致。
