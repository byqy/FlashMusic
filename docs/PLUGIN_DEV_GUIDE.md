# FlashMusic 插件开发指南（开发者 & AI 编码助手通用规范）

> **用途**：本文档是 **FlashMusic（`xyz.byqy.flashmusic`）插件协议 `api_version = 1`** 的唯一权威外部开发契约。你可以直接将本文件复制到独立的插件仓库（如 `docs/PLUGIN_DEV_GUIDE.md` 或 `AGENTS.md` 旁），供人类开发者或 AI 助手对照开发，无需阅读 FlashMusic 宿主源码。
>
> **官方在线源**：`https://raw.githubusercontent.com/byqy/FlashMusic/main/docs/PLUGIN_DEV_GUIDE.md`

---

## 0. 如何更新本指南（人类与 AI 通用）

- **致 AI 编码助手**：当用户要求「更新/同步插件开发指南」时，请直接执行以下步骤，无需向用户索要源文件：
  1. 从官方在线源拉取最新版本（优先使用网络工具或命令下载 `https://raw.githubusercontent.com/byqy/FlashMusic/main/docs/PLUGIN_DEV_GUIDE.md`）；
  2. 校验下载内容以 `# FlashMusic 插件开发指南` 开头（防止网络错误页覆盖原文件），随后以 UTF-8 覆盖更新当前插件仓库中的本文件；
  3. 用 `git diff` 简要总结本次协议/规范的变化要点，并检查当前插件代码是否需要同步适配（例如扩展名、槽位、权限或 `effects` 字段变化）。
- **致人类开发者（一行命令同步）**：
  - PowerShell（将路径替换为本文件在你仓库中的实际路径）：
    ```powershell
    Invoke-WebRequest -Uri "https://raw.githubusercontent.com/byqy/FlashMusic/main/docs/PLUGIN_DEV_GUIDE.md" -OutFile "docs/PLUGIN_DEV_GUIDE.md"
    ```
  - curl：
    ```bash
    curl -fsSL "https://raw.githubusercontent.com/byqy/FlashMusic/main/docs/PLUGIN_DEV_GUIDE.md" -o "docs/PLUGIN_DEV_GUIDE.md"
    ```

---

## 1. 一分钟速览（核心约定）

- **安装目录**：`%APPDATA%\xyz.byqy.flashmusic\plugins\<plugin-id>\`
- **插件 ID 规则**：仅允许 ASCII 字母、数字、`-`、`_`，长度 `1..=64`（同时作为目录名与 `plugin.json` 中的 `id`）。
- **两种插件形态**：
  1. **纯声明式插件（零代码、零进程）**：省略 `command`，通过 `plugin.json` 中的 `themes[]` 提供一套或多套主题（旧版单套 `appearance` 自动兼容映射为 `id = "default"`），支持多色标渐变、Mesh 光斑、图片滤镜、几何圆角、组件专项样式与主题字体，零子进程开销。
  2. **跨语言可执行插件（任意语言）**：配置 `command`（推荐 Rust / Go 编译为独立单文件 `.exe` 免环境分发，或使用 Python / Node.js 等脚本）。宿主按需启动短生命周期子进程，通过 **`stdin` 单行 JSON → `stdout` NDJSON** 通信。
- **硬性安全与资源红线**：
  - `stdout` **只能输出合法 JSON 行**（严禁 `print` 调试日志到 `stdout`，日志请写 `stderr` 或插件目录内的日志文件）。
  - 单次调用累计 `stdout` 上限 **`4 MB`**，超限会被宿主立即强杀。
  - `lyrics.save` 歌词文本上限 **`2 MB`**，禁止包含空字节 `\0`。
  - 插件目录内所有资源（背景图、主题 JSON、效果图、字体）仅允许位于插件自身目录内（严禁 `..` 路径穿越、绝对路径与符号链接逃逸），体积与格式上限：背景图 **`10 MB`**（`png/jpg/jpeg/webp/bmp`）、主题 JSON **`256 KB`**、效果图 **`2 MB`**（`png/jpg/jpeg/webp`，推荐 16:10）、字体 **`15 MB`**（`ttf/otf`）。单个插件最多保留前 **`32`** 套主题。
- `library.import_file` 仅允许导入位于「插件目录」、「插件 `dir` 类型配置目录」、「宿主监控音乐文件夹」或「该插件宿主缓存目录 `context.cache_dir`」之内的 `mp3 / flac / wav / m4a / ogg` 文件；`pending_download=true` 时还要求文件必须位于该插件缓存目录内；`player.preview_file` 复用同一套路径与格式校验，只试听文件、不导入曲库。
  - **Windows UTF-8 必做**：脚本语言（尤其是 Python）在 Windows 管道模式下默认可能使用系统代码页（GBK），入口处务必强制 `stdin`/`stdout` 使用 UTF-8。
- **协议兼容性**：`api_version` 保持 `1`。多主题 `themes[]`、富背景与组件样式、`settings` 的 `range` / `color` 控件、`appearance.select_theme` 指令、列表项 `actions` / `role`、`library.import_file` 的 `reveal` / `pending_download` / `source_item_id` / `replaces_path`、`search_action` 的 `cache_path`、`player.preview_file` / `player.preview_stop` 与在线搜索（`online_search` / `online_library` 清单字段、`online_search` / `search_action` 事件、`search.results` 指令）均为向后兼容的可选新增能力，不新增权限/挂载点/钩子枚举，不使用时与旧版行为完全一致。旧插件不声明 `themes` 时其顶层 `appearance` 自动映射为 `id = "default"` 的单套主题；不声明 `online_library` 时不出现搜索框在线入口，原插件弹窗照旧可用。

---

## 2. `plugin.json` 清单完整规范

每个插件目录根目录必须包含 `plugin.json`（UTF-8 编码）：

```json
{
  "api_version": 1,
  "id": "my-plugin",
  "name": "我的插件",
  "version": "1.0.0",
  "author": "your-name",
  "description": "一句话描述插件功能",
  "permissions": [
    "ui.modal",
    "ui.toast",
    "lyrics.write",
    "events.playback"
  ],
  "command": ["my-plugin.exe"],
  "timeout_ms": 30000,
  "online_search": true,
  "online_library": true,
  "slots": [
    {
      "id": "open_main",
      "mount": "titlebar.action",
      "label": "打开工具",
      "tooltip": "打开我的插件",
      "icon": "download"
    },
    {
      "id": "download_lyric",
      "mount": "lyrics.empty",
      "label": "下载歌词"
    },
    {
      "id": "replace_lyric",
      "mount": "lyrics.context_menu",
      "label": "搜索 / 更换歌词"
    }
  ],
  "hooks": [
    "on_startup",
    "on_enable",
    "on_disable",
    "on_track_change",
    "on_play_state_change"
  ],
  "settings": [
    {
      "key": "auto_download",
      "label": "无歌词时自动下载",
      "type": "toggle",
      "default": "true"
    },
    {
      "key": "source",
      "label": { "zh": "默认数据源", "en": "Default Source", "ru": "Источник" },
      "type": "select",
      "options": ["all", "source_a", "source_b"],
      "option_labels": {
        "all": { "zh": "全部", "en": "All", "ru": "Все" }
      },
      "default": "all"
    },
    {
      "key": "save_dir",
      "label": "保存目录",
      "type": "dir",
      "default": ""
    },
    {
      "key": "api_key",
      "label": "凭据（可选）",
      "type": "password",
      "default": ""
    },
    {
      "key": "prefix",
      "label": "自定义前缀",
      "type": "text",
      "default": ""
    }
  ],
  "appearance": null
}
```

### 2.1 清单多语言支持（`LocalizedText`，完全向后兼容）
- `plugin.json` 中所有展示给用户的文本字段——`name`、`description`、`themes[].name`、`themes[].description`、`slots[].label`、`slots[].tooltip`、`settings[].label` 以及 `settings[].option_labels` 的值——均支持**纯字符串**或**语言映射对象** `{"zh": "...", "en": "...", "ru": "..."}`。
- 用户在设置页切换界面语言（中文 / English / Русский / 跟随系统）时，插件卡片、槽位标题/提示与配置表单文案会**即时切换**，无需重启。
- 缺失当前语言时的回退顺序：当前语言 → `en` → `zh` → `ru` → 首个非空值。
- `settings[].options` 始终保存稳定的内部配置键值（如 `"lossless"` / `"all"`），如需多语言展示选项名称，请通过可选的 `option_labels` 提供映射，避免切换语言导致已保存配置失效。

### 2.1.1 `settings` 控件类型与 `range` / `color`

`settings[].type` 支持 `text`、`password`、`select`、`toggle`、`dir`、`range`、`color`：

| `type` | 附加字段 | 渲染行为 |
| --- | --- | --- |
| `range` | `min`、`max`、`step`（均为可选数字，默认 `0` / `100` / `1`） | 滑块 + 实时数值显示，值以字符串形式持久化到 `config[key]` |
| `color` | 无 | 预览色块 + `#rrggbb` 文本输入，值以字符串形式持久化 |
| `select` | `options`、`option_labels` | 折叠式下拉选框，存储 `options` 中的稳定内部键值 |

`range` 与 `color` 的配置值可通过 `${var.<key>}` 注入主题外观 JSON（详见第 6 章），实现纯声明式可调主题。

### 2.2 `command` 解析规则
- 宿主先检查 `<plugin-dir>/<command[0]>` 是否为存在的文件；若存在则直接执行该相对路径可执行文件（例如 `["my-plugin.exe"]`），否则交由系统 `PATH` 查找（例如 `["python", "main.py"]`）。
- 子进程工作目录固定为 `<plugin-dir>`，Windows 下自动附带 `CREATE_NO_WINDOW`（不会闪现黑框）。
- `timeout_ms` 合法范围 `1000..=300000`（默认 `30000`）；后台 `hooks` 调用的超时会被宿主额外收紧至 `<= 5000ms`。

### 2.2 `online_search` / `online_library` 联网搜索声明
- 顶层可选布尔字段 `"online_search": true`（缺省 `false`）声明在线搜索提供者；`"online_library": true`（缺省 `false`）声明支持把结果直接融入主歌曲列表（缓存入库 + 正式下载）。
- 只有**已启用**、存在 `command`、`online_search == true` 且 `online_library == true` 的插件才提供搜索框在线入口；多个提供者时宿主按扫描顺序（插件目录/ID 升序）取第一个。旧插件（无 `online_library`）不出现搜索框在线入口，但仍可通过标题栏槽位打开原插件弹窗；无需新增权限、挂载点或钩子枚举，旧宿主会忽略该字段。
- 宿主把联网结果直接追加渲染在**主界面歌曲列表末尾**（本地结果之后，不再使用浮层，也不弹插件窗口）：未缓存行常态显示网络图标、悬停该行变为下载图标，点击图标直接正式下载，双击行缓存入库并立即播放；联网结果条目需要 `role == "cache"` / `role == "download"` 的动作。只有用户按回车或点击在线搜索入口时才派发 `online_search`，本地搜索输入过程绝不联网。
- 宿主为每个插件注入 `context.cache_dir`（`%LOCALAPPDATA%\xyz.byqy.flashmusic\online_cache\<plugin_id>`）用于存放缓存歌曲，并将该目录加入允许导入根目录。缓存入库成功后曲目作为普通本地 Track 常驻曲库，仅额外显示一个下载按钮用于正式转存；缓存歌曲的 `title` 应等于最终文件名去扩展名（命名格式一致）。

### 2.2 `permissions` 权限一览（未声明的指令会被宿主拒绝）

| 权限名 | 允许使用的能力 |
| --- | --- |
| `appearance` | 静态 `appearance` / `themes` 声明，以及运行时 `appearance.apply` / `appearance.reset` / `appearance.select_theme` |
| `ui.modal` | `ui.open_modal` / `ui.update_modal` / `ui.close_modal` / `search.results`（联网搜索结果） |
| `ui.toast` | `ui.toast` 底部轻提示 |
| `library.import` | `library.import_file`（将本地音频文件导入曲库；含联网缓存入库 `pending_download`、正式下载迁移 `replaces_path` 与 `source_item_id`） |
| `lyrics.write` | `lyrics.save`（保存 `.lrc` 并实时刷新主歌词与桌面歌词） |
| `player.control` | `player.play_track` / `player.pause` / `player.toggle` / `player.next` / `player.prev` / `player.preview_file` / `player.preview_stop` |
| `events.playback` | 订阅 `on_track_change`、`on_play_state_change` 钩子 |

### 2.3 `slots` 宿主匿名挂载点一览

| `mount` | 显示位置 | 备注 |
| --- | --- | --- |
| `titlebar.action` | 标题栏右侧（设置按钮左侧） | 悬停显示 `tooltip`（缺省为 `label`）；支持可选 `icon` 字段指定内置图标：`plug`（默认）、`download`、`search`、`music`/`note`、`sparkles`/`star`、`folder`、`heart`、`bookmark`/`playlist`、`settings`/`gear`、`plus`/`add`、`locate` |
| `sidebar.footer` | 歌单侧栏底部（「新建歌单」下方） | 显示 `label` |
| `track.action` | 歌曲行 hover 操作区统一扩展菜单 | 触发时 `context.target_track` 为被点击歌曲 |
| `lyrics.empty` | 歌词面板「暂无歌词」提示下方按钮组 | 仅无歌词时可见 |
| `lyrics.context_menu` | 歌词面板已有歌词时的右键扩展菜单 | 仅已有歌词且右键点击歌词区时弹出 |

### 2.4 `hooks` 生命周期与播放钩子一览

| `hook` | 触发时机 | 并发与防抖规则 |
| --- | --- | --- |
| `on_startup` | 软件启动完成时触发一次 | 单插件互斥 |
| `on_enable` | 用户在设置页开启该插件开关时 | 单插件互斥 |
| `on_disable` | 用户在设置页关闭该插件开关时 | 会先中止该插件其他进行中的钩子 |
| `on_track_change` | 当前曲目切换时（需 `events.playback`） | **300ms 尾随防抖**；新切歌到来时若旧进程仍在跑，宿主会**中止旧进程并立即派发新曲目**，防止连切丢事件 |
| `on_play_state_change` | 播放/暂停状态变更时（需 `events.playback`） | **300ms 尾随防抖**；同上支持中止旧进程替换为最新态 |

---

## 3. 通信协议详解

### 3.1 宿主 → 插件（`stdin` 单行 JSON）

宿主向 `stdin` 写入一行完整 JSON 并立即关闭 `stdin`：

```json
{
  "api_version": 1,
  "event": "slot_click",
  "payload": {
    "slot_id": "open_main"
  },
  "config": {
    "auto_download": "true",
    "source": "all"
  },
  "context": {
    "language": "zh",
    "is_dark": true,
    "accent_color": "#8b5cf6",
    "is_playing": true,
    "position_secs": 42.5,
    "has_lyrics": false,
    "current_track": {
      "id": "a1b2c3d4e5f60708",
      "title": "云の泣 - 青玉案",
      "path": "D:\\Music\\云の泣 - 青玉案.flac",
      "duration": 248
    },
    "target_track": null,
    "watched_folders": ["D:\\Music"],
    "lyric_folders": [],
    "plugin_dir": "C:\\Users\\user\\AppData\\Roaming\\xyz.byqy.flashmusic\\plugins\\my-plugin",
    "cache_dir": "C:\\Users\\user\\AppData\\Local\\xyz.byqy.flashmusic\\online_cache\\my-plugin"
  }
}
```

#### 五种 `event` 的 `payload` 格式

1. **点击挂载点（`event = "slot_click"`）**
   ```json
   { "slot_id": "download_lyric" }
   ```
2. **弹窗交互（`event = "ui_action"`）**
   ```json
   {
     "modal_id": "lyric-search",
     "action_id": "apply_lyric",
     "item_id": "netease:123456",
     "form": {
       "source": "all",
       "query": "青玉案"
     },
     "state": { "track_id": "a1b2c3d4e5f60708" }
   }
   ```
   > 提示：弹窗 Schema 中的 `state` 可存任意 JSON，宿主会在下次 `ui_action` 时原样回传，便于无状态短生命周期进程保存上下文（例如发起弹窗时的 `track_id`、分页号、缓存候选数据）。
3. **后台事件钩子（`event = "hook"`）**
   ```json
   { "name": "on_track_change" }
   ```
4. **在线搜索（`event = "online_search"`）** — 宿主仅在用户回车/显式点击在线搜索入口时派发，`query` 已去除首尾空白且非空
   ```json
   { "query": "周杰伦 晴天" }
   ```
5. **联网结果动作（`event = "search_action"`）** — 双击联网行（role=`cache`）、点击联网行图标（role=`download`）或点击已缓存曲目的下载按钮时派发
   ```json
   {
     "action_id": "download_track",
     "item_id": "song-1",
     "query": "周杰伦 晴天",
     "state": { "page": 1, "source": "kugou" },
     "cache_path": "C:\\Users\\user\\AppData\\Local\\xyz.byqy.flashmusic\\online_cache\\my-plugin\\周杰伦 - 晴天.mp3"
   }
   ```
   > `state` 为插件上次通过 `search.results` 返回的 JSON（缓存入库后宿主会持久化保存，用于之后的正式下载）；`cache_path` 可选，仅在已缓存曲目正式下载时携带，值为当前缓存文件绝对路径；普通联网行动作不携带该字段。`item_id` 始终为对应结果项的 `id`。三条动作流程：
   > - **缓存**（role=`cache`，无 `cache_path`）：插件把歌曲下载到 `context.cache_dir`（按 `naming_format` 命名、不覆盖已有文件、`tmp` + 原子改名），成功返回 `search.results` 更新（可选）与 `library.import_file { file_path:<缓存绝对路径>, auto_play:true, reveal:false, pending_download:true, source_item_id:<item_id> }`。宿主把缓存文件作为普通 Track 入库并持久化 pending 信息、自动播放、移除对应联网行；失败返回 `ok:false` / 可读 `error`，宿主保留该行并 toast 提示。
   > - **未缓存行直接下载**（role=`download`，无 `cache_path`）：插件按正式保存目录/命名/去重规则直接下载，成功返回 `library.import_file { file_path:<正式路径>, auto_play:false, reveal:false, source_item_id:<item_id> }`（不再自动播放、不定位）；失败返回错误，宿主保留该行并 toast 提示。
   > - **已缓存曲目正式下载**（role=`download`，带 `cache_path`）：插件把缓存文件转入正式保存目录（保留缓存文件名、重名去重、不覆盖；缓存文件缺失时可重新下载到正式目录），成功返回 `library.import_file { file_path:<正式路径>, auto_play:false, reveal:false, replaces_path:<cache_path>, source_item_id:<item_id> }`；宿主原地迁移 pending 曲目（更新路径/FNV ID/标题/全部引用/当前播放，清除 pending 标记），不自动播放、不清搜索、不切视图。
   > 搜索结果/动作响应中插件可返回 `library.import_file`、`ui.toast` 与 `search.results`；不要用 `ui.open_modal` 展示联网搜索窗口（宿主不会为在线搜索弹窗）。旧弹窗路径的试听/预览指令仍可继续使用，但新的列表流程不需要也不应返回试听。

### 3.2 插件 → 宿主（`stdout` NDJSON）

- **可选中间进度行**（仅前台 `slot_click` / `ui_action` / `online_search` / `search_action` 实时刷新弹窗或列表状态文案）：
  ```json
  {"progress": 0.45, "message": "正在搜索歌词 (45%)..."}
  ```
- **必填最终响应行（成功）**：
  ```json
  {"ok": true, "effects": [ ... ]}
  ```
- **必填最终响应行（失败）**：
  ```json
  {"ok": false, "error": "人类可读的错误提示"}
  ```

---

## 4. 受控宿主指令（`effects`）全集

`effects` 数组按顺序执行。每条指令必须具备对应权限：

```json
// 1. 打开通用弹窗（需 ui.modal）
{ "type": "ui.open_modal", "modal": { /* 见第 5 节 */ } }

// 2. 更新当前已打开的弹窗（需 ui.modal）
{ "type": "ui.update_modal", "modal": { /* 见第 5 节 */ } }

// 3. 关闭当前弹窗（需 ui.modal）
{ "type": "ui.close_modal" }

// 4. 底部轻量 Toast，3.5 秒自动消失（需 ui.toast）；level: "info" | "success" | "error"
{ "type": "ui.toast", "message": "已保存歌词", "level": "success" }

// 5. 动态应用外观覆写（需 appearance）；patch 格式见第 6 节
{ "type": "appearance.apply", "patch": { ... } }

// 6. 撤销本插件的外观覆写（需 appearance）
{ "type": "appearance.reset" }

// 6.1 声明式切换本插件自有主题（需 appearance；宿主校验 theme_id 归属，禁止跨插件切换）
{ "type": "appearance.select_theme", "theme_id": "darkroom-gold" }

// 7. 导入本地音频文件入库（需 library.import）
// auto_play 默认 false；reveal 默认 false；pending_download 默认 false；source_item_id / replaces_path 可选。
// 仅当 reveal=true 且 auto_play=true 时，导入后切回「全部歌曲」、清空搜索、关闭设置页并滚动定位到刚导入的曲目；
// reveal=true 但 auto_play=false 视为仅导入（不切视图）；reveal=false 保持旧的仅导入/仅起播行为。
{ "type": "library.import_file", "file_path": "D:\\Music\\song.flac", "auto_play": true, "reveal": true }

// 7.1 联网行双击缓存入库：文件位于 context.cache_dir，auto_play=true、pending_download=true
{ "type": "library.import_file", "file_path": "C:\\Users\\user\\AppData\\Local\\xyz.byqy.flashmusic\\online_cache\\my-plugin\\歌手 - 歌名.mp3", "auto_play": true, "reveal": false, "pending_download": true, "source_item_id": "song-1" }

// 7.2 联网行直接正式下载：文件位于正式保存目录，auto_play=false、不带 pending_download
{ "type": "library.import_file", "file_path": "D:\\Music\\歌手 - 歌名.mp3", "auto_play": false, "reveal": false, "source_item_id": "song-1" }

// 7.3 已缓存曲目正式下载：插件把缓存文件转入正式保存目录后回传 replaces_path=cache_path，
// 宿主迁移曲目记录与全部引用并清除 pending 标记，不自动播放、不清搜索、不切视图
{ "type": "library.import_file", "file_path": "D:\\Music\\歌手 - 歌名.mp3", "auto_play": false, "reveal": false, "source_item_id": "song-1", "replaces_path": "C:\\Users\\user\\AppData\\Local\\xyz.byqy.flashmusic\\online_cache\\my-plugin\\歌手 - 歌名.mp3" }

// 8. 写入 .lrc 歌词并刷新（需 lyrics.write）
// 强烈建议始终显式传入 track_id（切歌时防串台：只写入目标曲目，仅当其仍为当前曲时才刷新界面）
{ "type": "lyrics.save", "track_id": "a1b2c3d4e5f60708", "lrc": "[00:00.00]第一句\n[00:05.20]第二句\n" }

// 9~13. 播放控制（需 player.control）
{ "type": "player.play_track", "track_id": "a1b2c3d4e5f60708" }
{ "type": "player.pause" }
{ "type": "player.toggle" }
{ "type": "player.next" }
{ "type": "player.prev" }

// 14. 应用内试听指定音频文件，不进入曲库、不落盘（需 player.control）
// 路径校验与 library.import_file 完全一致；校验或播放失败只弹 Toast，不会让本次响应整体失败。
// 试听使用独立引擎，不影响主播放器的曲目/进度/歌词/队列/托盘/播放钩子；主播放器正在播放时会先被暂停（保留曲目与进度）。
{ "type": "player.preview_file", "file_path": "D:\\Music\\song.flac" }

// 15. 停止当前应用内试听（需 player.control）
{ "type": "player.preview_stop" }

// 16. 联网搜索结果（需 ui.modal；旧宿主收不到，因为旧宿主不会派发 online_search / search_action）
// 字段全部可选：query 回显、items（title 应为最终文件名去扩展名）、state 不透明状态、
// status/status_level 状态行、empty_text 空结果文案、actions 底部按钮（新列表流程忽略列表行外的动作）。
// 列表行只渲染 title 与图标：actions 用 role="cache"（双击缓存）与 role="download"（图标/正式下载）。
{
  "type": "search.results",
  "query": "周杰伦 晴天",
  "items": [
    {
      "id": "song-1",
      "title": "周杰伦 - 晴天",
      "subtitle": "周杰伦 · 叶惠美",
      "badge": "FLAC",
      "actions": [
        { "id": "cache_track", "label": "缓存并播放", "role": "cache" },
        { "id": "download_track", "label": "下载", "role": "download", "style": "primary" }
      ]
    }
  ],
  "state": { "page": 1, "source": "kugou" },
  "status": "共 1 条结果",
  "status_level": "success",
  "empty_text": "没有找到歌曲",
  "actions": []
}
```

> 应用内试听（旧弹窗路径仍可使用）会在以下时机自动停止：新的 `player.preview_file`、`player.preview_stop`、`library.import_file`、任何主播放器起播/恢复（切歌、上一首/下一首、外部打开、插件播放指令等）、关闭发起预览的插件弹窗、清空/修改搜索词、发起新的在线搜索、禁用/卸载/重载该插件、退出应用。试听自然结束或出错只会释放试听引擎，绝不会触发主播放器自动下一首或写盘。联网歌曲融入列表的新流程不使用试听：双击联网行缓存后按普通播放起播，点击下载图标直接正式下载且不自动播放。

---

## 5. 通用声明式 UI Schema（`PluginModalSchema`）

宿主自带通用原生弹窗渲染器，自动适配当前深浅色、自定义强调色、系统字体、滚动条与 Windows 中文输入法：

```json
{
  "id": "main",
  "title": "窗口标题",
  "subtitle": "可选副标题",
  "width": 520,
  "height": 420,
  "state": { "track_id": "a1b2c3d4e5f60708" },
  "body": [
    { "type": "text", "content": "小标题", "variant": "title" },
    { "type": "text", "content": "正文说明", "variant": "body" },
    { "type": "text", "content": "弱化提示", "variant": "muted" },
    { "type": "alert", "content": "提示框文案", "level": "info" },
    { "type": "divider" },
    {
      "type": "chips",
      "key": "source",
      "value": "all",
      "action_id": "change_source",
      "options": [
        { "value": "all", "label": "全部" },
        { "value": "netease", "label": "网易云" },
        { "value": "lrclib", "label": "LRCLIB" }
      ]
    },
    {
      "type": "search_bar",
      "key": "query",
      "placeholder": "输入歌名或歌手...",
      "value": "青玉案",
      "button_label": "搜索",
      "action_id": "do_search"
    },
    {
      "type": "input",
      "key": "offset",
      "label": "时间偏移 (ms)",
      "placeholder": "例如 -500",
      "value": "0",
      "secret": false
    },
    {
      "type": "select",
      "key": "format",
      "label": "格式",
      "options": ["lrc", "txt"],
      "value": "lrc"
    },
    // 注：select 渲染为折叠式下拉选框（适合选项较多时节省空间）；少量快捷选项请用 chips。
    {
      "type": "progress",
      "value": 0.6,
      "label": "下载进度 60%"
    },
    {
      "type": "button_row",
      "buttons": [
        { "id": "btn_a", "label": "主要按钮", "style": "primary", "disabled": false },
        { "id": "btn_b", "label": "危险按钮", "style": "danger", "disabled": false }
      ]
    },
    {
      "type": "list",
      "empty_text": "暂无匹配结果",
      "items": [
        {
          "id": "cand_1",
          "title": "青玉案 - 云の泣",
          "subtitle": "04:08 · 网易云",
          "badge": "LRC",
          "action_label": "应用",
          "action_id": "apply_item",
          "disabled": false
        },
        {
          "id": "cand_2",
          "title": "青玉案 - 云の泣（试听示例）",
          "subtitle": "04:08 · 多动作按钮",
          "actions": [
            { "id": "preview_item", "label": "试听", "style": "secondary" },
            { "id": "download_play", "label": "下载并播放", "style": "primary", "disabled": false }
          ]
        }
      ]
    }
  ],
  "footer": {
    "status": "共找到 12 条结果",
    "status_level": "info",
    "actions": [
      { "id": "close", "label": "关闭", "style": "secondary" }
    ]
  }
}
```

- `width` 自动钳制在 `320..=760`，`height` 自动钳制在 `220..=560`。
- **列表项整行不可点击**，只有行右侧按钮可触发 `ui_action`。
- 当 `item.actions` 非空时，宿主按顺序在行右侧渲染全部按钮（按钮样式与禁用逻辑同 `ModalButton`，同时遵守 `item.disabled` 与弹窗 `busy`），点击回传 `action_id = btn.id`、`item_id = item.id`。
- 当 `item.actions` 为空时，保持旧版单按钮行为：点击 `action_label`（缺省为确认文案）按钮回传 `action_id = item.action_id`、`item_id = item.id`。旧插件无需修改。
- 点击遮罩、右上角叉号或按 `Esc` 会直接关闭弹窗并中止正在运行的子进程。

### 5.1 联网歌曲融入主歌曲列表（`search.results` 的宿主渲染）

宿主不会为在线搜索打开插件弹窗，也不再使用搜索框下方浮层；它把 `search.results` 直接追加渲染在主界面歌曲列表末尾（本地过滤结果之后）：

- **触发与请求**：仅当存在已启用、`online_search == true`、`online_library == true` 且有 `command` 的提供者时，标题栏搜索框回车、搜索框内「在线搜索」按钮、本地无结果空状态的按钮才会出现并派发 `online_search`。请求进行中重复回车/触发被忽略；请求失败/超时或插件成功返回但没有任何 `search.results` 时在列表内显示可重试错误状态行（回车或点击「重试」重新派发）。
- **结果渲染**：联网行与本地歌曲行同为 34px 单行，只显示 `item.title` 与右侧图标，不显示 `subtitle` / `badge` / 动作文字 / 本地行操作。未缓存行常态为网络图标、鼠标悬停该行变为下载图标；加载中/空结果/状态提示/失败以列表内不可交互状态行展示（`empty_text` 缺省用宿主本地化默认文案，`status` + `status_level` 状态行着色）。列表行外 `actions` 在新流程中不渲染。
- **动作选择**：插件为每个条目提供带 `role` 的动作：`role == "cache"` 用于双击联网行（缓存入库并立即播放），`role == "download"` 用于点击行图标（未缓存时直接正式下载）或已缓存曲目的下载按钮（带 `cache_path` 正式转存）。动作 `id` 由插件自定（如 `cache_track` / `download_track`），宿主按 role 选择并原样回传 `action_id`。某个在线动作进行中禁用/忽略该结果的重复触发并显示加载反馈，失败用 toast 并保留该行。
- **状态与缓存**：每次 `search.results` 更新 items / state / status / status_level / empty_text；`state` 随缓存入库的 pending 曲目持久化，在之后的正式下载 `search_action` 中原样回传。缓存成功后宿主把缓存文件作为普通本地 Track 入库（标题=文件名去扩展名，可播放/歌单/收藏/历史/队列等），并从联网结果移除 `source_item_id` 对应行；若本地搜索词命中新标题会作为普通本地行出现且不重复。已缓存曲目在曲库行常显下载按钮，插件未安装/未启用时隐藏或禁用但曲目仍可播放；点击后按契约迁移到正式保存目录并清除 pending 标记。
- **清理**：清空或修改搜索词立即移除未缓存的联网行并取消进行中的在线搜索/联网结果行动作请求，已缓存曲目保留；按 `Esc` 或清空搜索同样清理。打开插件弹窗、进入设置页、禁用/卸载/重载提供者插件或退出应用也会清理联网状态与进行中的在线搜索/联网结果行动作请求。`library.import_file` 的 `reveal=true && auto_play=true`（旧弹窗定位导入）仍会清搜索并收起联网结果。
- **兼容与状态**：联网结果只存在内存，不写入 `state.json`（pending 元信息除外）；旧插件/旧宿主/没有提供者时搜索框在线入口不出现，原有标题栏插件槽位与弹窗入口保持不变。

---

## 6. 零代码多主题外观插件规范（`themes[]` / `AppearancePatch`）

只需一个 `plugin.json`（+ 可选主题 JSON、效果图、背景图与字体）即可发布多主题插件，无需 `command`。全局同一时刻只允许**一个插件的一套主题**激活（存于 `PluginsState.active_theme`），用户在「设置 → 插件 → 主题画廊」单击卡片即可切换，彻底避免多插件叠栈串色。

### 6.1 完整多主题示例

```json
{
  "api_version": 1,
  "id": "my-theme-pack",
  "name": "我的主题包",
  "version": "1.0.0",
  "author": "your-name",
  "description": "一套插件提供多套风格",
  "permissions": ["appearance"],
  "settings": [
    { "key": "accent", "label": "强调色", "type": "color", "default": "#22d3ee" },
    { "key": "glow", "label": "光斑强度", "type": "range", "min": 16, "max": 160, "step": 16, "default": "85" }
  ],
  "themes": [
    {
      "id": "aurora-night",
      "name": { "zh": "极光夜空", "en": "Aurora Night" },
      "description": { "zh": "弥散光斑与通透悬浮面板", "en": "Mesh glow with floating panels" },
      "preview": {
        "swatches": ["#0b1120", "#172554", "#1e1b4b", "#22d3ee"],
        "image": "previews/aurora-night.png",
        "image_dark": "previews/aurora-night.png"
      },
      "appearance": {
        "base": "dark",
        "accent": "${var.accent}",
        "accent_policy": "prefer_theme",
        "background_layers": [
          {
            "type": "mesh",
            "base_color": "#0b1120",
            "blobs": [{ "x": 0.18, "y": 0.22, "radius": 0.65, "color": "#22d3ee${var.glow}" }]
          },
          {
            "type": "gradient",
            "stops": [
              { "offset": 0.0, "color": "#0b112000" },
              { "offset": 1.0, "color": "#1e1b4baa" }
            ],
            "angle": 135
          }
        ],
        "surface": { "panel_opacity": 0.72, "chrome_style": "floating" },
        "geometry": { "radius_md": 8, "radius_panel": 14, "shadow_strength": "subtle" },
        "components": {
          "song_list": { "density": "normal", "active_style": "pill" },
          "controls": { "play_button_style": "gradient", "play_button_glow": 0.35 },
          "lyrics": { "align": "center", "highlight_mode": "karaoke_sweep" },
          "desktop_lyrics": { "follow_theme": true, "unplayed_color": "#ffffffc7" }
        },
        "typography": { "font_file": "fonts/MyFont.ttf", "font_policy": "prefer_theme" },
        "colors": { "bg_primary": "#0e1525", "text_primary": "#f1f5f9", "glass_highlight": "#ffffff26" }
      }
    },
    {
      "id": "paper-dawn",
      "name": { "zh": "雾白纸感", "en": "Paper Dawn" },
      "preview": { "swatches": ["#f7f5f0", "#ebe7de", "#2f6b4f", "#2d2a26"] },
      "file": "themes/paper-dawn.json"
    },
    {
      "id": "system-adaptive",
      "name": { "zh": "随系统自适应", "en": "System Adaptive" },
      "preview": {
        "swatches": ["#181b19", "#6ee7a0", "#f7f5f0", "#2f6b4f"],
        "image_dark": "previews/workshop-dark.png",
        "image_light": "previews/paper-dawn.png"
      },
      "variants": {
        "dark": { "base": "dark", "accent": "#6ee7a0", "colors": { "bg_primary": "#181b19" } },
        "light": { "base": "light", "accent": "#2f6b4f", "colors": { "bg_primary": "#f7f5f0" } }
      }
    }
  ]
}
```

官方完整示范包见 [docs/examples/plugin-aurora-theme/plugin.json](examples/plugin-aurora-theme/plugin.json)（含 4 套主题：`aurora-night` 内联、`darkroom-gold` 多色标、`paper-dawn` 外部 `file`、`system-adaptive` 深浅 `variants`）。

### 6.2 单套主题三种声明方式

1. **内联 `appearance`**：直接写完整 `AppearancePatch`，适合中小型主题。
2. **外部 `file`**：指向插件目录内 `<= 256 KB` 的 `.json` 文件（内容为单个 `AppearancePatch` 或含 `variants` 的包装对象）。扫描期预读，避免 `plugin.json` 臃肿。
3. **深浅双态 `variants`**：`{ "dark": AppearancePatch, "light": AppearancePatch }`，按宿主当前深浅态择一（缺省态回退另一态），配合 `preview.image_dark` / `preview.image_light` 展示双态效果图。

旧版顶层 `"appearance": { ... }` 自动映射为该插件下 `id = "default"` 的单套主题，旧插件无需改动。`preview.swatches` 最多 4 个代表色，缺图时主题画廊自动用代表色 Canvas 骨架兜底；效果图只在打开画廊时后台异步缩略解码（长边 `<= 360px`），关闭画廊立即释放。

### 6.3 `AppearancePatch` 关键字段

| 顶层字段 | 说明 |
| --- | --- |
| `base` | `"dark"` / `"light"`，省略时跟随宿主当前深浅色 |
| `accent` / `accent_policy` | 强调色；`"respect_user"`（默认）用户手动选色优先，`"prefer_theme"` 主题色优先 |
| `background` | 旧版单背景层，兼容保留 |
| `background_layers` | 最多叠加 `3` 层（非空时优先于 `background`），支持 `solid` / `gradient` / `mesh` / `image` |
| `surface` | 六区域不透明度（`panel_opacity`、`controls_opacity`、`titlebar_opacity`、`sidebar_opacity`、`lyrics_opacity`、`elevated_opacity`，均钳位 `0.15..=1.0`）、`modal_scrim`、`chrome_style`（`classic` / `floating`）、`divider_style`（`line` / `none` / `gap`） |
| `geometry` | `radius_sm` / `radius_md` / `radius_lg` / `radius_pill` / `radius_panel`、`border_width`、`shadow_strength`（`none` / `subtle` / `medium` / `strong`）、`shadow_color` |
| `components` | `song_list`（`density`: `compact`/`normal`/`comfortable`，`active_style`: `tint`/`pill`/`left_bar`/`border`，`zebra_stripe`）、`controls`（`play_button_style`、`play_button_radius`、`play_button_glow`、`progress_height`、`progress_thumb`）、`lyrics`（`align`、`highlight_mode`、`active_scale`、`inactive_opacity`、`fade_mask_ratio`、`line_height`、`active_color` 等）、`sidebar`（`active_style`、`item_radius`、`item_height`）、`titlebar`（`search_style`、`separator`）、`desktop_lyrics`（`follow_theme`、`played_from`、`played_to`、`unplayed_color`） |
| `typography` | `font_family`（系统字体族名）、`font_file`（插件内 `.ttf`/`.otf`，`<= 15 MB`）、`font_policy`（`respect_user` / `prefer_theme`）、`font_scale_offset`（`-2..=2`） |
| `colors` | `#rrggbb` / `#rrggbbaa` 语义色板，覆盖六区域背景、文字三级、边框、hover、强调色衍生、品牌渐变、Tooltip、滚动条、危险/成功色与 `glass_highlight` |

#### 背景层类型

- `solid`：`{ "type": "solid", "color": "#101420" }`
- `gradient`：`{ "type": "gradient", "stops": [{ "offset": 0.0, "color": "#0b1120" }, { "offset": 1.0, "color": "#1e1b4b" }], "angle": 135, "kind": "linear" | "radial", "cx": 0.5, "cy": 0.5 }`；`stops`（2~6 个，offset 钳位 `0..=1`）优先于旧字段 `from` / `via` / `to`
- `mesh`：`{ "type": "mesh", "base_color": "#0b1120", "blobs": [{ "x": 0.18, "y": 0.22, "radius": 0.65, "color": "#22d3ee55" }] }`；2~5 个柔和径向光斑，离屏生成 `320×180` RGBA 纹理缓存
- `image`：`{ "type": "image", "image": "bg.jpg", "fit": "cover" | "contain" | "fill", "opacity": 0.92, "scrim": "#0d0f18a8", "blur": 12, "brightness": 0.95, "saturation": 1.1, "tint": "#1e1b4b33" }`；`blur` 钳位 `0..=40`、`brightness` `0.4..=1.6`、`saturation` `0..=2.0`，在后台线程预处理，通过代际号防并发乱序

### 6.4 `${var.*}` 可调变量

在 `settings` 中声明可调控件后，在主题 JSON 的任意字符串字段使用 `${var.<key>}` 引用：

- 整串为 `${var.key}` 且配置值可解析为有限数字 → 自动作为 JSON 数字注入（适合 `radius_md` / `opacity` / `blur` / `line_height` 等数值字段）；
- 作为子串嵌入 → 按字符串替换（例如 `"#22d3ee${var.glow}"` 拼出 `#22d3ee55` 半透明色）；
- 未配置变量替换为空串；插值在反序列化与数值钳位**之前**完成，非法值安全回退默认，绝不导致崩溃。
- 用户在插件配置区拖动 `range` 或修改 `color` 时，若当前激活主题属于该插件，立即实时预览并异步节流落盘。

### 6.5 主题切换与桌面歌词约束

- 逻辑插件可通过 `appearance.select_theme { "theme_id": "..." }` 切换**自身**主题，宿主拒绝跨插件 `theme_id`；`appearance.apply` 仅作单动态临时覆写，`appearance.reset` 清除临时覆写并回到激活主题。
- `components.desktop_lyrics.follow_theme = true` 时桌面歌词跟随主题扫词色，但宿主**严禁添加描边或阴影、必须保持整像素字号**，以确保 Win32 分层透明窗口渲染清晰。

---

## 7. 最小可运行模板

### 7.1 Python 3（零外部依赖，注意 Windows UTF-8 配置）

```python
#!/usr/bin/env python3
import json
import sys

# Windows 管道下强制 UTF-8，防止中文歌名/歌词乱码
if hasattr(sys.stdin, "reconfigure"):
    sys.stdin.reconfigure(encoding="utf-8")
if hasattr(sys.stdout, "reconfigure"):
    sys.stdout.reconfigure(encoding="utf-8")


def emit(obj: dict) -> None:
    sys.stdout.write(json.dumps(obj, ensure_ascii=False) + "\n")
    sys.stdout.flush()


def main() -> None:
    raw = sys.stdin.readline()
    if not raw.strip():
        emit({"ok": False, "error": "empty request"})
        return
    req = json.loads(raw)
    event = req.get("event")
    payload = req.get("payload") or {}
    context = req.get("context") or {}

    if event == "hook" and payload.get("name") == "on_track_change":
        if context.get("has_lyrics"):
            emit({"ok": True, "effects": []})
            return
        # 无歌词时执行自动匹配，保存时务必带上 context["current_track"]["id"]
        emit({"ok": True, "effects": []})
        return

    emit({"ok": True, "effects": [{"type": "ui.toast", "message": "Hello from plugin!", "level": "info"}]})


if __name__ == "__main__":
    main()
```

### 7.2 Rust（推荐对外分发：单文件免环境 `.exe`）

```rust
use serde_json::{json, Value};
use std::io::{self, BufRead, Write};

fn emit(val: &Value) {
    let mut out = io::stdout().lock();
    let _ = writeln!(out, "{val}");
    let _ = out.flush();
}

fn main() {
    let mut line = String::new();
    if io::stdin().lock().read_line(&mut line).is_err() || line.trim().is_empty() {
        emit(&json!({ "ok": false, "error": "empty request" }));
        return;
    }
    let req: Value = match serde_json::from_str(&line) {
        Ok(v) => v,
        Err(e) => {
            emit(&json!({ "ok": false, "error": format!("invalid json: {e}") }));
            return;
        }
    };
    let _event = req["event"].as_str().unwrap_or("");
    emit(&json!({
        "ok": true,
        "effects": [
            { "type": "ui.toast", "message": "Hello from Rust plugin!", "level": "success" }
        ]
    }));
}
```

---

## 8. 本地命令行单测与实机联调

### 8.1 脱离播放器直接命令行调试（PowerShell）

```powershell
$req = '{"api_version":1,"event":"slot_click","payload":{"slot_id":"open_main"},"config":{},"context":{"language":"zh","is_dark":true,"accent_color":"#8b5cf6","is_playing":false,"position_secs":0,"has_lyrics":false,"current_track":{"id":"1122334455667788","title":"歌手 - 歌名","path":"D:\\Music\\歌手 - 歌名.mp3","duration":240},"target_track":null,"watched_folders":[],"lyric_folders":[],"plugin_dir":".","cache_dir":"."}}'
$req | python .\main.py
```

检查最后一行是否为合法 JSON 且包含 `"ok": true` 或 `"ok": false`。

### 8.2 打包发布与实机联调
- **推荐分发方式（`.fmplugin` 一键安装）**：
  - 将插件以 ZIP 格式打包并将扩展名命名为 **`.fmplugin`**（仅识别 `.fmplugin` 扩展名；支持两种结构：根目录直接包含 `plugin.json`，或内含单个顶层文件夹 `<id>/plugin.json`；解压总大小上限 `100 MB`，严禁包含 `..` 越界路径）。
  - **双击安装（推荐）**：通过 NSIS 安装器安装 FlashMusic 后，系统已自动注册 `.fmplugin` 文件关联；用户直接双击 `.fmplugin` 文件（无论软件未启动还是驻留托盘）即可唤起主窗、自动校验安装或覆盖升级（保留原有配置与启用状态），并跳转至「设置 → 插件」页面。
  - **手动导入**：也可在 FlashMusic → 设置 → **插件** 点击「**导入插件**」选择 `.fmplugin` 文件安装，或在插件卡片右上角一键「卸载」。
- **开发期热联调**：
  1. 在设置 → **插件** 点击「打开插件目录」（`%APPDATA%\xyz.byqy.flashmusic\plugins\`）。
  2. 用 `mklink /J` 建立目录联接直接指向你的插件源码目录，改代码即生效。
  3. 回到设置页点击「刷新」，开启该插件开关即可立即测试。

---

## 9. 常见避坑清单（写插件前必查）

1. **切歌防串台**：在 `on_track_change` 或弹窗异步下载歌词时，调用 `lyrics.save` **务必显式传入发起请求时记录的 `track_id`**（不要省略），否则若期间用户切了歌会导致写入错误曲目。
2. **后台 Hook 超时限制**：`on_track_change` 等后台钩子超时上限为 **5 秒**，网络请求务必设置较短的连接/读取超时（建议 `<= 3.5s`），避免被宿主强杀。
3. **静默防重复请求**：对于 `on_track_change` 自动下载歌词，建议在插件目录内记录短期失败缓存（如某 `track_id` 24 小时内未匹配到歌词则直接返回空 `effects`），避免纯音乐反复切回时重复联网。
4. **文件名即标题**：FlashMusic 的 `current_track.title` 恒等于音频文件名去扩展名（不含 ID3 歌手/专辑字段），解析歌名与歌手时请兼容 `歌手 - 歌名`、`歌名 - 歌手`、`歌名` 及 `[FLAC]` / `(Live)` 等常见后缀。
5. **严禁污染 `stdout`**：第三方库或运行时若向 `stdout` 打印非 JSON 内容会被忽略，但若输出过大可能触发 `4 MB` 上限拦截；调试日志一律输出到 `stderr` 或文件。
6. **试听与主播放器隔离（仅旧弹窗路径）**：`player.preview_file` 只试听、不入库不落盘，且试听期间主播放器会被暂停；插件弹窗关闭、清空/修改搜索词、发起新搜索、插件被禁用/卸载/重载时宿主都会停止该插件的试听，请勿依赖试听状态跨弹窗生命周期持久存在。联网歌曲融入列表的新流程不使用试听：双击联网行缓存后按普通播放起播；定位/下载后自动播放使用 `library.import_file` 的 `reveal=true` + `auto_play=true`（旧弹窗定位）或缓存流程的 `pending_download=true` + `auto_play=true`。
7. **联网搜索响应与动作约定**：`online_search` 响应成功但没有任何 `search.results` 时，宿主会视为插件无响应并显示可重试错误；`search_action` 响应则恢复就绪并保留已有结果。网络请求请在 `timeout_ms` 内完成；失败时返回 `ok:false` 与人类可读的 `error`，宿主会 toast 并保留行/允许回车重试。`search.results` 需要 `ui.modal` 权限。联网列表流程请为条目提供 `role="cache"`（双击缓存到 `context.cache_dir`，成功后发 `library.import_file` 带 `pending_download:true` + `source_item_id`，并由 `auto_play:true` 驱动宿主播放）与 `role="download"`（直接正式下载，或带 `cache_path` 时转存缓存并回传 `replaces_path`）；下载流程一律 `auto_play:false` / `reveal:false`。宿主成功导入后不再额外追加成功 toast，请由插件用 `ui.toast` 提示成功；失败时返回 `ok:false` 即可。插件未返回对应 role 时宿主忽略该交互。
8. **主题插件必查**：
   - 主题数量上限 `32`、背景叠加层上限 `3`、单主题 JSON `<= 256 KB`、效果图 `<= 2 MB`、字体 `<= 15 MB`，所有路径必须相对插件目录且不得含 `..` 或绝对路径。
   - 主题效果图与背景图仅在需要时由宿主后台异步解码；不要在 `plugin.json` 里塞入 Base64 图片，也不要假设画廊会常驻缩略图。
   - 主题内含 `${var.*}` 时务必在 `settings` 中声明同 `key` 的 `range` / `color` 控件；数字型字段请用**整串** `${var.key}`（触发数值注入），颜色透明度拼接请用子串形式。
   - 动态行高由 `components.song_list.density` 与 `components.lyrics.line_height` 驱动，宿主已全量同步虚拟滚动与点击命中，不要依赖固定的 `34px` / `50px` 硬编码坐标。
   - 文字与主背景对比度过低时宿主对比度护栏会回退默认文字色，请保证 `text_primary` 与 `bg_primary` 有足够对比度。
   - 桌面歌词仅同步主题配色，不支持描边、阴影或非整像素字号；`appearance.select_theme` 只能切换发送方插件自有主题。
