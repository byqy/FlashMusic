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
  1. **纯声明式插件（零代码、零进程）**：省略 `command`，通过 `plugin.json` 中的 `appearance` 静态覆写界面配色与整窗背景。
  2. **跨语言可执行插件（任意语言）**：配置 `command`（推荐 Rust / Go 编译为独立单文件 `.exe` 免环境分发，或使用 Python / Node.js 等脚本）。宿主按需启动短生命周期子进程，通过 **`stdin` 单行 JSON → `stdout` NDJSON** 通信。
- **硬性安全与资源红线**：
  - `stdout` **只能输出合法 JSON 行**（严禁 `print` 调试日志到 `stdout`，日志请写 `stderr` 或插件目录内的日志文件）。
  - 单次调用累计 `stdout` 上限 **`4 MB`**，超限会被宿主立即强杀。
  - `lyrics.save` 歌词文本上限 **`2 MB`**，禁止包含空字节 `\0`。
  - 外观背景图仅允许位于插件自身目录内（严禁 `..` 路径穿越），单文件上限 **`10 MB`**，格式支持 `png / jpg / jpeg / webp / bmp`。
  - `library.import_file` 仅允许导入位于「插件目录」、「插件 `dir` 类型配置目录」或「宿主监控音乐文件夹」之内的 `mp3 / flac / wav / m4a / ogg` 文件；`player.preview_file` 复用同一套路径与格式校验，只试听文件、不导入曲库。
  - **Windows UTF-8 必做**：脚本语言（尤其是 Python）在 Windows 管道模式下默认可能使用系统代码页（GBK），入口处务必强制 `stdin`/`stdout` 使用 UTF-8。
  - **协议兼容性**：`api_version` 保持 `1`。列表项 `actions`、`library.import_file` 的 `reveal`、`player.preview_file` / `player.preview_stop` 与在线搜索（`online_search` 清单字段、`online_search` / `search_action` 事件、`search.results` 指令）均为向后兼容的可选新增能力，不新增权限/挂载点/钩子枚举，不使用时与旧版行为完全一致。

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
- `plugin.json` 中所有展示给用户的文本字段——`name`、`description`、`slots[].label`、`slots[].tooltip`、`settings[].label` 以及 `settings[].option_labels` 的值——均支持**纯字符串**或**语言映射对象** `{"zh": "...", "en": "...", "ru": "..."}`。
- 用户在设置页切换界面语言（中文 / English / Русский / 跟随系统）时，插件卡片、槽位标题/提示与配置表单文案会**即时切换**，无需重启。
- 缺失当前语言时的回退顺序：当前语言 → `en` → `zh` → `ru` → 首个非空值。
- `settings[].options` 始终保存稳定的内部配置键值（如 `"lossless"` / `"all"`），如需多语言展示选项名称，请通过可选的 `option_labels` 提供映射，避免切换语言导致已保存配置失效。

### 2.2 `command` 解析规则
- 宿主先检查 `<plugin-dir>/<command[0]>` 是否为存在的文件；若存在则直接执行该相对路径可执行文件（例如 `["my-plugin.exe"]`），否则交由系统 `PATH` 查找（例如 `["python", "main.py"]`）。
- 子进程工作目录固定为 `<plugin-dir>`，Windows 下自动附带 `CREATE_NO_WINDOW`（不会闪现黑框）。
- `timeout_ms` 合法范围 `1000..=300000`（默认 `30000`）；后台 `hooks` 调用的超时会被宿主额外收紧至 `<= 5000ms`。

### 2.2 `online_search` 在线搜索提供者声明
- 顶层可选布尔字段 `"online_search": true`（缺省 `false`）。只有**已启用**、存在 `command` 且声明该字段的插件才是在线搜索提供者。
- 多个提供者时宿主按扫描顺序（插件目录/ID 升序）取第一个；无需新增权限、挂载点或钩子枚举，旧宿主会忽略该字段。
- 宿主只把结果渲染为**主界面搜索框下方的通用浮层**（不弹插件窗口）；只有用户按回车或点击在线搜索入口时才派发 `online_search`，本地搜索输入过程绝不联网。

### 2.2 `permissions` 权限一览（未声明的指令会被宿主拒绝）

| 权限名 | 允许使用的能力 |
| --- | --- |
| `appearance` | 静态 `appearance` 声明，以及运行时 `appearance.apply` / `appearance.reset` |
| `ui.modal` | `ui.open_modal` / `ui.update_modal` / `ui.close_modal` / `search.results`（在线搜索面板结果） |
| `ui.toast` | `ui.toast` 底部轻提示 |
| `library.import` | `library.import_file`（将本地音频文件导入曲库） |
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
    "plugin_dir": "C:\\Users\\user\\AppData\\Roaming\\xyz.byqy.flashmusic\\plugins\\my-plugin"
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
5. **在线搜索结果动作（`event = "search_action"`）** — 点击结果行按钮或面板底部动作时派发
   ```json
   {
     "action_id": "download_play",
     "item_id": "song-1",
     "query": "周杰伦 晴天",
     "state": { "page": 1, "source": "kugou" }
   }
   ```
   > `item_id`：结果行按钮为对应 `item.id`，面板底部 `actions` 按钮为 `null`；`state` 为插件上次通过 `search.results` 返回的 JSON，原样回传。搜索结果/动作响应中插件可返回 `player.preview_file`、`player.preview_stop`、`library.import_file`（含 `auto_play` / `reveal`）、`ui.toast` 与 `search.results`；不要用 `ui.open_modal` 展示搜索窗口（宿主不会为在线搜索弹窗）。

### 3.2 插件 → 宿主（`stdout` NDJSON）

- **可选中间进度行**（仅前台 `slot_click` / `ui_action` / `online_search` / `search_action` 实时刷新弹窗或在线面板进度与状态文案）：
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

// 7. 导入本地音频文件入库（需 library.import）
// auto_play 默认 false；reveal 默认 false。
// 仅当 reveal=true 且 auto_play=true 时，导入后切回「全部歌曲」、清空搜索、关闭设置页并滚动定位到刚导入的曲目；
// reveal=true 但 auto_play=false 视为仅导入（不切视图）；reveal=false 保持旧的仅导入/仅起播行为。
{ "type": "library.import_file", "file_path": "D:\\Music\\song.flac", "auto_play": true, "reveal": true }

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

// 16. 在线搜索结果（需 ui.modal；旧宿主收不到，因为旧宿主不会派发 online_search / search_action）
// 字段全部可选：query 回显、items 与通用列表项同结构、state 不透明状态、
// status/status_level 状态行、empty_text 空结果文案、actions 底部按钮。
{
  "type": "search.results",
  "query": "周杰伦 晴天",
  "items": [
    {
      "id": "song-1",
      "title": "晴天",
      "subtitle": "周杰伦 · 叶惠美",
      "badge": "FLAC",
      "actions": [
        { "id": "preview", "label": "试听", "style": "secondary" },
        { "id": "download_play", "label": "下载并播放", "style": "primary" }
      ]
    }
  ],
  "state": { "page": 1, "source": "kugou" },
  "status": "共 1 条结果",
  "status_level": "success",
  "empty_text": "没有找到歌曲",
  "actions": [{ "id": "stop_preview", "label": "停止试听" }]
}
```

> 试听会在以下时机自动停止：新的 `player.preview_file`、`player.preview_stop`、`library.import_file`、任何主播放器起播/恢复（切歌、上一首/下一首、外部打开、插件播放指令等）、关闭发起预览的插件弹窗、关闭在线搜索结果面板、搜索词变化、发起新的在线搜索、禁用/卸载/重载该插件、退出应用。试听自然结束或出错只会释放试听引擎，绝不会触发主播放器自动下一首或写盘。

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

### 5.1 主界面在线搜索面板（`search.results` 的宿主渲染）

宿主不会为在线搜索打开插件弹窗，而是把 `search.results` 渲染为锚定在标题栏搜索框下方的浮层（与本地歌曲列表分离）：

- **触发与请求**：标题栏搜索框回车、搜索框内「在线搜索」按钮、本地无结果空状态的按钮都会立刻显示加载态并派发 `online_search`。请求进行中面板按钮禁用，重复回车会被忽略（避免打断下载/试听）；请求失败/超时或插件成功返回但没有任何 `search.results` 时显示错误提示，可按回车或点击「重试」重新派发。
- **结果渲染**：`items` 复用弹窗 `list` 渲染（整行不可点击；`item.actions` 非空时按顺序渲染按钮并回传 `item_id=item.id`；为空时回退 `action_label`/`action_id` 单按钮）。没有结果时显示 `empty_text`，缺省用宿主本地化默认文案。`status` + `status_level`（`info`/`success`/`error`）显示在状态行并着色；`actions` 渲染为面板底部按钮（`item_id=null`，常用于「停止试听」）。
- **状态回传**：每次 `search.results` 都会更新面板的 items / state / actions / status / status_level / empty_text。点击动作时派发 `search_action`，其中 `query` 为当前搜索词、`state` 为最近一次 `search.results` 返回的原始 JSON、`item_id` 为对应结果项 ID 或 `null`；动作请求期间面板保持 busy，响应里的 `search.results` 会刷新面板。
- **关闭**：点面板外、按 `Esc`（依次为插件弹窗 → 在线面板 → 搜索失焦/清空）、点关闭按钮；搜索词变化、打开插件弹窗、禁用/卸载/重载提供者插件或退出应用也会关闭面板并停止其试听。`library.import_file` 的 `reveal=true && auto_play=true` 成功定位导入时关闭面板并清搜索；`auto_play=false` 的导入由后续 `search.results` 更新并保留面板。
- **兼容与状态**：面板状态只存在内存，不写入 `state.json`；旧插件/旧宿主/没有提供者时所有在线入口均不出现，原有标题栏插件槽位与弹窗入口保持不变。

---

## 6. 零代码静态外观插件规范（`AppearancePatch`）

只需一个 `plugin.json`（+ 可选背景图）即可发布皮肤插件，无需 `command`：

```json
{
  "api_version": 1,
  "id": "aurora-night",
  "name": "极光夜空",
  "version": "1.0.0",
  "author": "your-name",
  "description": "极光渐变与通透面板",
  "permissions": ["appearance"],
  "appearance": {
    "base": "dark",
    "accent": "#22d3ee",
    "background": {
      "type": "gradient",
      "from": "#0b1120",
      "via": "#172554",
      "to": "#1e1b4b",
      "angle": 135
    },
    "surface": {
      "panel_opacity": 0.72,
      "controls_opacity": 0.84,
      "titlebar_opacity": 0.80
    },
    "colors": {
      "bg_primary": "#0e1525",
      "bg_secondary": "#131c31",
      "bg_titlebar": "#0c1220",
      "bg_controls": "#10182b",
      "bg_elevated": "#1c2742",
      "bg_input": "#162038",
      "text_primary": "#f1f5f9",
      "text_secondary": "#94a3b8",
      "text_tertiary": "#64748b",
      "border": "#ffffff1a",
      "hover": "#ffffff14"
    }
  }
}
```

- `background.type` 三选一：
  - `"solid"`：`{ "type": "solid", "color": "#101420" }`
  - `"gradient"`：`{ "type": "gradient", "from": "#...", "via": "#...", "to": "#...", "angle": 135 }`
  - `"image"`：`{ "type": "image", "image": "bg.jpg", "fit": "cover" | "contain" | "fill", "opacity": 0.92, "scrim": "#0d0f18a8" }`
- `base`（`"dark"` / `"light"`）省略时跟随宿主当前深浅色；`accent` 仅在用户未手动改过自定义主题色时作为默认色生效。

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
$req = '{"api_version":1,"event":"slot_click","payload":{"slot_id":"open_main"},"config":{},"context":{"language":"zh","is_dark":true,"accent_color":"#8b5cf6","is_playing":false,"position_secs":0,"has_lyrics":false,"current_track":{"id":"1122334455667788","title":"歌手 - 歌名","path":"D:\\Music\\歌手 - 歌名.mp3","duration":240},"target_track":null,"watched_folders":[],"lyric_folders":[],"plugin_dir":"."}}'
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
6. **试听与主播放器隔离**：`player.preview_file` 只试听、不入库不落盘，且试听期间主播放器会被暂停；插件弹窗关闭、在线面板关闭、搜索词变化、发起新搜索、插件被禁用/卸载/重载时宿主都会停止该插件的试听，请勿依赖试听状态跨弹窗/面板生命周期持久存在。试听定位/下载后自动播放请使用 `library.import_file` 的 `reveal=true` + `auto_play=true`。
7. **在线搜索响应务必返回 `search.results`**：`online_search` 响应成功但没有任何 `search.results` 时，宿主会视为插件无响应并显示可重试错误（`search_action` 响应则只恢复就绪并保留已有结果）。网络请求请在 `timeout_ms` 内完成；失败时返回 `ok:false` 与人类可读的 `error`，宿主会显示失败态并允许回车/按钮重试。`search.results` 需要 `ui.modal` 权限。
