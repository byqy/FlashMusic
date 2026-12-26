# AGENTS.md — FlashMusic 纯原生 Rust 重构版开发规范与防错红线

> **致 AI 编码助手（必读）**：本文件是 `FlashMusic` 项目的最高工程约束。你在编写任何代码之前，**必须**完整阅读本文件与 `REFACTOR_PLAN.md`，并严格按 `docs/tasks/01-*.md` 至 `12-*.md` 的顺序逐步实现。**严禁跳步、严禁自行更换第三方库大版本、严禁使用 WebView / Tauri / Electron / HTML。**

---

## 1. 项目定位与核心指标

- **项目名称**：FlashMusic（显示名固定为 `FlashMusic`，二进制文件名为 `flash-music.exe`）
- **应用包名 / 唯一标识符**：`xyz.byqy.flashmusic`（**严禁**再出现旧版 `com.flashmusic.app`）
- **目标系统**：Windows 10（1809+）及 Windows 11（x86_64，零外部运行时依赖）
- **重构目标**：
  1. **彻底移除 WebView2 / 前端运行时**：用纯 Rust 原生 GUI（`iced = "=0.13.1"` + `tiny-skia` CPU 渲染器）+ Win32 分层窗口（`DesktopLyrics`）+ 原生音频流（`rodio` + `symphonia` + 自研 10 段 `Biquad` 均衡器）实现；
  2. **极致内存与性能**：主界面常驻内存控制在 **18~30 MB** 以内，最小化到托盘后降至 **10~15 MB**，空闲 CPU 占用 **0%**，万首曲库虚拟滚动 **0 卡顿**；
  3. **1:1 像素级与交互级复刻**：功能、布局尺寸、配色、圆角、SVG 图标、5 态面板推挤过渡、双色硬边界连续扫描歌词、托盘小窗、桌面歌词、任务栏缩略图三键、快捷键、三语国际化（中/英/俄）与原项目 `FlashMusic1` **完全一致**。
  4. **本机视觉对照基线**：若需核对真实运行态细节，本机旧版可执行文件位于 `C:\Users\byqy\AppData\Local\FlashMusic\flash-music.exe`，标准界面截图位于 `docs/screenshots/`。

---

## 2. 技术栈与锁定版本（防幻觉硬约束）

**严禁升级或混用不同版本的 API！** `Cargo.toml` 必须严格锁定以下核心依赖版本：

| 职责 | Crate 与版本 | 关键防错说明（必看） |
| --- | --- | --- |
| 主窗与迷你窗 GUI | `iced = { version = "=0.13.1", default-features = false, features = ["tiny-skia", "svg", "canvas", "tokio", "advanced"] }` | **禁用默认 `wgpu`**（避免 DX12/Vulkan 驱动吃掉 80~120MB 内存及透明黑屏驱动 Bug）；使用 `iced::daemon` 守护进程模式支持关闭主窗驻留托盘与多窗口。 |
| 样式 API 红线 | `iced 0.13.1` 闭包样式 | **严禁写 `iced 0.10/0.12` 已废弃的 `impl button::StyleSheet` / `theme::Button::Custom`！** `0.13.1` 一律使用 `.style(\|theme, status\| button::Style { ... })` 闭包！详见 `docs/tasks/05-iced-daemon-theme-and-fonts.md`。 |
| 音频播放与解码 | `rodio = { version = "=0.20.1", default-features = false, features = ["symphonia-all"] }` | 使用 `OutputStream::try_default()` + `Sink::try_new(&handle)` + `Sink::try_seek()` + `Sink::get_pos()`。**严禁混用 `rodio 0.22` 的 `DeviceSinkBuilder` / `Player` API！** |
| 扫描音频时长 | `lofty = "0.25"` | 仅用 `lofty::read_from_path` 读取 `properties().duration().as_secs()`，**禁止解析任何 ID3/Vorbis 文本标签**（所有歌曲标题一律取文件名去扩展名）。 |
| 拼音搜索匹配 | `ib-pinyin = "0.3"` | 使用 `PinyinMatcher::builder(query).pinyin_notations(PinyinNotation::Ascii \| PinyinNotation::AsciiFirstLetter).build()`，天然支持简繁汉字、多音字、全拼、前缀与首字母。 |
| 系统托盘与菜单 | `tray-icon = "0.25"` | 通过 `tray_icon::menu`（内含 `muda 0.20`）创建勾选菜单，关闭原生左右键自动弹菜单，手动用 Win32 `TrackPopupMenuEx(TPM_WORKAREA)` 弹出。 |
| 原生文件/消息框 | `rfd = "0.17"` | 选择音乐/歌词文件夹（多选目录）及系统原生确认/错误提示框。 |
| 歌词编码回退 | `encoding_rs = "0.8"` | `.lrc` 解码顺序：UTF-16 LE BOM → UTF-16 BE BOM → UTF-8（去 BOM）→ GBK 回退。 |
| Win32 系统集成 | `windows = "0.62"` | 用于单实例互斥锁、默认应用检测（`AssocQueryStringW`）、颜色选择器（`ChooseColorW`）、托盘菜单协议、任务栏缩略图工具栏（`ITaskbarList3`）、以及桌面歌词分层透明窗口（`Direct2D` + `DirectWrite` + `UpdateLayeredWindow`）。 |
| 图标编译嵌入 | `winres = "0.1"`（`[build-dependencies]`） | `build.rs` 将 `assets/icons/icon.ico` 编译进 `flash-music.exe`，并声明 `cargo:rerun-if-changed=assets/icons/icon.ico`。 |

---

## 3. 代码、命名与 Git 提交规范

1. **语言要求**：所有代码注释、文档、日志提示、Git Commit 正文说明均使用**中文**（Commit 标题前缀使用英文 Conventional Commits：`feat: ...` / `fix: ...` / `refactor: ...` / `test: ...` / `docs: ...` / `chore: ...`）。
2. **包名与路径规范（全部替换为 `xyz.byqy.flashmusic`）**：
   - 应用数据文件路径：`%APPDATA%\xyz.byqy.flashmusic\state.json`（通过 `%APPDATA%` / `FOLDERID_RoamingAppData` 获取，获取失败必须返回 `Err`，**绝对禁止回退到当前工作目录 `"."`**）。
   - **不迁移旧版数据**：全新读写 `%APPDATA%\xyz.byqy.flashmusic\state.json`，**禁止**读取或复制旧版 `%APPDATA%\com.flashmusic.app`。
   - 单实例内核对象名：互斥量 `Local\xyz.byqy.flashmusic.instance`，命名管道 `\\.\pipe\xyz.byqy.flashmusic.ipc`。
   - 注册表标识：ProgID `xyz.byqy.flashmusic.audio`；Capabilities 路径 `HKCU\Software\Classes\xyz.byqy.flashmusic.Capabilities`；RegisteredApplications 键名 `xyz.byqy.flashmusic`（但 `ApplicationName` 显示名保持 `"FlashMusic"`）。
   - NSIS 卸载注册表键：`HKCU\Software\Microsoft\Windows\CurrentVersion\Uninstall\xyz.byqy.flashmusic`；卸载勾选「删除应用数据」时递归删除 `%APPDATA%\xyz.byqy.flashmusic` 与 `%LOCALAPPDATA%\xyz.byqy.flashmusic`（升级覆盖安装时不删）。
3. **单步验证与立即提交纪律（硬性要求）**：
   - 若仓库尚未初始化 Git，在 Step 01 开始前先执行 `git init -b main`。
   - 每完成 `docs/tasks/` 中的**一个独立步骤**，必须运行：
     ```powershell
     cargo fmt --check
     cargo clippy -- -D warnings
     cargo test
     ```
   - 全部通过后**立即执行 `git add` 与 `git commit`**，保持 `git status` 常态干净，严禁把多个步骤堆积成一个巨型未提交改动。

---

## 4. 业务逻辑与 UI/UX 绝对不可违背的 20 条铁律（原版踩坑沉淀）

以下每一条均来自原项目真实回归测试，编码时必须逐条遵守：

1. **只用文件名做标题**：`Track.title` 恒等于文件名去掉最后一个扩展名；不存也不展示歌手/专辑/封面。`Track.id` 为路径字符串的 **64 位 FNV-1a 十六进制（16 字符小写）哈希**。通过 `library.import_file` 缓存入库的联网曲目同样是普通 `Track`（缓存文件由宿主管理于 `%LOCALAPPDATA%\xyz.byqy.flashmusic\online_cache\<plugin_id>`，标题=缓存文件名去扩展名）；pending 下载映射持久化在 `PersistedState.pending_downloads`（`serde(default)`，version 仍为 1），曲库清理/删除/重命名/迁移路径时同步维护。
2. **固定编译期默认紫系统图标**：`assets/icons/icon.ico` 与 `assets/icons/32x32.png`（音符已 `dx=26` 居中）是唯一权威图标资源。所有系统级图标（exe、任务栏、窗口标题栏、Alt-Tab、托盘、安装包、快捷方式）固定使用默认紫资源，**严禁在运行时合成图标或调用窗口 `set_icon` 跟随主题色**；自定义主题色只改变软件界面与任务栏缩略图三键图标色。
3. **叉 / 勾 / 心形 / 动态音柱全局唯一定义**：
   - 叉与勾全项目只用 `ActionIcon`（24×24 视口，`stroke-width: 1.8`，叉 `M6 6l12 12M18 6L6 18`，勾 `M5 13l4 4L19 7`），严禁写字面量字符 `"✓"` / `"✕"`（标题栏右上角 12×12 系统窗口关闭按钮是唯一例外）。
   - 内联输入确认组件 `InlineConfirm`（24×24 按钮、5px 圆角、15px 图标，勾常驻 `--accent`）在 5 处内联输入（侧栏新建歌单、侧栏重命名歌单、菜单内新建歌单、歌曲行文件改名、EQ 保存预设）统一复用。
   - 心形图标只用 `HeartIcon`（描边 / 实心两态）。
   - 动态音柱只用 `PlayingBars`（3 根 2px 宽竖条，默认高 12px，控制栏 14px，0.9s 错峰缩放动画）。
4. **播放队列与浏览视图彻底解耦**：
   - `tracks_for_view(view_id)` 是唯一序列解析入口（`None` = 全部歌曲，`Some("__favorites__")` = 收藏，`Some(pl_id)` = 歌单；若歌单已删回退全部歌曲）。
   - `view_tracks = tracks_for_view(active_playlist_id)` **只管列表显示与搜索过滤**；
   - `queue_tracks = tracks_for_view(playing_from_playlist_id)` **只管上一首 / 下一首 / 播完自动切歌 / 随机历史**。
   - 单击侧栏项只改 `active_playlist_id`（保留当前 `search_query` 继续过滤！），**绝不改变 `playing_from_playlist_id`**；双击侧栏项（`play_view`）、双击歌曲行、无当前曲点播放键、外部打开文件，这四类**显式起播**才重设 `playing_from_playlist_id` 并清空未生效的 `next_up`。
   - 主界面联网搜索结果行（未缓存）只是列表中的临时行，**不进入本地播放队列**（方案 2）；只有双击缓存入库后的曲目才作为普通 `Track` 参与上一首/下一首/随机等。缓存后的自动播放若当前浏览视图不含新曲，则以「全部歌曲」为播放来源并清空 `next_up`，不得改变当前浏览视图或清空搜索。
5. **「添加到下一曲」是延迟覆盖且绝不重排列表**：
   - 点击歌曲行「添加到下一曲」只登记 `next_up_id = Some(id)` 与 `next_up_view_id = active_playlist_id`，同时播放 300ms 按钮回弹 + 光环扩散 + 对勾上浮动画；**点击瞬间不改队列、不改来源、不改任何列表顺序、不落盘**。
   - 当 `next()` 触发时，`next_up_id` 优先于一切播放模式（含单曲循环与随机）：直接按 `id` 播放，把 `playing_from_playlist_id` 切到登记视图（`active_playlist_id` 浏览界面不动！），清空登记；**全程不移动 `tracks` / `track_ids` / `favorite_track_ids` 里的元素顺序**，播完后按该曲在队列中的原位置继续下一首。执行 `prev()` 或任何显式起播都清空未生效的 `next_up`。
6. **播放指示与自动定位门禁**：
   - 判定函数 `is_playback_source_view(playing_from, view_id, has_current_track)`。
   - 侧栏：来源视图前置图标替换为 `PlayingBars`。
   - 歌曲列表：**仅当 `is_playback_source_view` 为真且 `track.id == current_id` 时**才高亮行并显示 `PlayingBars`；预览其他歌单/收藏时即使包含当前曲也**不显示**高亮或音柱。默认不跟随切歌滚动；仅当用户点击标题栏「定位当前播放歌曲」后开启「自动跟随（Follow Lock）」并在按钮上以主题色高亮提示，随后在**播放来源视图且搜索为空**时切歌自动居中滚动。用户在来源视图主动滚动列表立即解除跟随；搜索或浏览其他视图期间仅暂停跟随（绝不强行切回或清空搜索），切回来源视图且清空搜索后自动恢复并重新居中当前曲。
   - 点击标题栏显式「定位当前播放歌曲」按钮，无条件切回 `playing_from_playlist_id`（来源歌单已删或为 `None` 则回「全部歌曲」，**严禁反查哪个歌单包含该曲**），清空搜索词、将当前曲居中滚动并开启自动跟随。
   - **唯一例外（插件显式导入定位）**：仅当插件通过 `library.import_file` 显式传入 `reveal=true && auto_play=true` 时，宿主才允许在导入完成后切到「全部歌曲」、清空搜索词与搜索焦点/相关动画状态、关闭设置页并滚动定位到刚导入的曲目；`reveal=true` 但 `auto_play=false` 视为仅导入，`reveal=false` 或普通切歌/自动下一首/外部打开仍保持旧行为，**不得**自动换视图、清搜索或滚动。
7. **收藏虚拟视图规则**：
   - `favorite_track_ids: Vec<String>` 独立存储在 `PersistedState` 顶层，不混入 `playlists`。
   - 视图保留 ID 常量 `FAVORITES_VIEW_ID = "__favorites__"`。
   - 歌曲行 hover 操作区第 2 位的心形按钮是**全项目唯一取消收藏入口**；在收藏视图下，歌曲行最右侧的「移除」按钮**必须隐藏**！
8. **歌单归属菜单是 Toggle**：
   - 歌曲行点击书签弹出 168px 歌单菜单：未加入的歌单点击加入并显示对勾；**已加入的歌单再次点击直接移出**（`toggle_playlist_track`），悬停提示按状态动态显示「添加到歌单」或「从歌单移除」。菜单内新建歌单成功后直接加入该曲。
9. **删除歌单 6 秒可撤销**：
   - 侧栏删除歌单无二次弹窗，单击即删并在侧栏底部弹出 6 秒撤销条；点击「撤销」必须按原索引位置、原 `track_ids` 顺序恢复，若删除前它是 `active_playlist_id` 或 `playing_from_playlist_id` 也必须一并恢复！
10. **磁盘文件重命名（`rename_track_file`）与幽灵去重**：
    - 只改文件名主体、保留原扩展名；拦截空名、控制字符、`\/:*?"<>|`、末尾点或空格、以及 Windows 保留设备名 `CON/PRN/AUX/NUL/COM1..9/LPT1..9`（含带扩展名形式如 `con.txt`）。
    - Windows 大小写改名（如 `Track.mp3` → `track`，`canonicalize` 指向同一文件）按无变化（no-op）直接返回原信息，避免误报 `TARGET_EXISTS`。
    - 改名成功后保持该曲在 `tracks` 中原顺序，先清除库中与新 `path` / 新 `id` 冲突的失效「幽灵条目」并重定位 `current_index`，再用 `replace_track_id` 同步替换**所有歌单 `track_ids`、`favorite_track_ids`、`play_history`、`next_up_id`** 中的旧 `id`，更新 `current_path`；若正在播放该曲，无缝以新路径重载音频并跳回原播放秒数继续播放；若当前搜索词用 `matches_title` 不再命中新标题，则清空搜索词。
11. **文件夹扫描与失效清理**：
    - 递归最大深度 10 层，支持 `mp3 / flac / wav / m4a / ogg`（大小写不敏感）。
    - `import_folders`（含重新扫描）先统计真正新增路径数，合并时去重现有列表并为旧 `duration == 0` 曲目回填时长，随后调用 `prune_missing_files(auto_play_next = true)` 全局按磁盘存在性移除已删文件及其在歌单/收藏/历史/下一曲中的引用；启动时的 `backfill_durations()` **禁止**调用清理（否则只扫缺失曲目会误删全库！）。
12. **三路搜索唯一入口 `matches_title(title, query)`**：
    - ① 原串大小写不敏感子串（覆盖英/数/俄/日/韩/标点/汉字）；
    - ② 英文单词首字母连续子串 `ascii_initials(title)`（正则 `[A-Za-z][A-Za-z0-9]*`，跳过纯数字，不拆连写词；仅当 `query` 满足 `^[a-z0-9]{2,}$` 时启用）；
    - ③ 拼音匹配 `ib-pinyin`（简繁通吃、全拼/部分全拼/汉字首字母）。英文缩写运行时现算，**不缓存、不入库**。
13. **搜索框防失焦与伸缩细节**：
    - 标题栏 `1fr auto 1fr` 居中搜索框：常态宽度为展开宽度的 1/2（最小 120px），聚焦或有词时展开为 `clamp(200px, 38vw, 340px)`（0.18s 缓动）。
    - 点击搜索框内「清空」或「定位」按钮不得导致搜索框在点击瞬间收窄错位；点击「定位」后释放输入框键盘焦点（以免吞掉空格/方向键快捷键），但保持搜索框点击前的展开宽度，直到用户点击搜索框外部区域且词为空时再收起。
14. **5 态主界面布局与控制栏点击占满歌词**：
    - 主体区为三面板横向轨道 `歌单(0或250px) | 歌曲列表(0 / 250px / 剩余) | 歌词(0 / 剩余 / 100%)`，宽度过渡 `0.28s`。
    - 点击底部控制栏左侧曲目信息区：若当前**正处于**状态 3（`main_is_lyrics == true && side_content == None && !show_settings`），则恢复快照（含是否来自设置页）；否则拍下当前布局快照并进入状态 3。若用户通过边缘梯形把手切换了布局，立即清空旧快照。
15. **均衡器「旁通」开关反向显示语义**：
    - 持久化字段 `eq.enabled`：`true` = 启用均衡器，`false` = 真旁通（默认 `false`）。
    - 界面开关标签写的是**「旁通」**！因此开关 UI 的选中态（`on`）必须绑定 **`!eq.enabled`**：默认 `eq.enabled == false` 时，旁通开关显示为 **开启（高亮）**、下方 10 根推子置灰禁用、音频直通零相位失真；关闭旁通开关（`eq.enabled = true`）时推子才可拖动！手动拖动任一推子立即将 `active_preset_id` 置 `None`（自定义态）。
16. **LRC 歌词解析与双色连续扫描**：
    - `[offset:±ms]` **直接加到时间戳**（`time + offset_ms / 1000.0`，正值延后、负值提前），严禁反转符号！
    - 歌词查找优先级：① 音频同目录同名 `.lrc`；② `lyric_folders` + `watched_folders` 索引按小写无扩展名文件名匹配（`lyric_folders` 优先）。
    - 主歌词面板固定行高 `50px`，切行字号（`15px → 21px`）、邻行透明度（相邻 `0.55`、远行 `0.32`）与容器居中滚动共用 `360ms` `cubic-bezier(0.22, 0.61, 0.36, 1)`，新切行立即中断上一段滚动动画。当前行与桌面歌词均采用**硬边界双色连续裁剪扫描**（左半已唱 `--brand-to`，右半未唱灰，末行无下一句时按 `5.0s` 窗口推进）。
17. **桌面歌词透明无锯齿与防弹回**：
    - 独立 Win32 分层窗口（`WS_EX_LAYERED | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE`），无描边、无阴影、所有派生字号四舍五入取整数像素（`next = round(size * 0.62)`，`idle = round(size * 0.75)`，上卷距离 `round(size * 1.3) + 4`）。
    - **切换「调整歌词位置」解锁态时只切换穿透属性与虚线框，绝对禁止用旧坐标重新调用定位函数**（否则退出调整态会把刚拖好的窗口弹回旧位置！）。`Alt+F4` 关闭歌词窗只隐藏并同步将 `desktop_lyrics_enabled` 设为 `false`，绝不影响主程序运行。
18. **托盘交互与 Shell 菜单协议**：
    - 左键单击延迟 `280ms` 弹迷你小窗（双击后 `600ms` 内抑制尾随单击），小窗失焦 `320ms` 自动收起；左键双击隐藏小窗并唤起主窗。
    - 右键菜单按显示器**工作区（Work Area，已排除任务栏）**夹紧坐标并传 `TPM_WORKAREA`，弹出前对托盘隐藏 owner HWND 调 `SetForegroundWindow`，`TrackPopupMenuEx` 返回后**必须立刻 `PostMessageW(menu_hwnd, WM_NULL, 0, 0)`**，否则会导致全系统鼠标左键失灵！
19. **原子持久化与安全退出**：
    - `save_state` 先写 `state.json.tmp` → `flush` + `sync_all` → `fs::rename` 原子替换 `state.json`；覆盖前每 5 分钟节流备份一份 `state.json.bak`。
    - `load_state` 解析失败时将坏文件改名为 `state.json.corrupt-<毫秒时间戳>` 保留现场，再返回默认状态，严禁直接覆盖损坏文件。
    - 窗口关闭或托盘点击退出时，必须先执行同步/异步强制落盘 `flush_persist()`（仅当音频已加载当前曲且非待恢复态时才用实时播放秒数覆盖 `position`，防止刚启动未点播就关窗把进度冲成 0！）；落盘失败则弹窗提示 `saveFailed` 并阻止退出（托盘退出设 10 秒兜底强退线程，确认落盘后置位 `QUIT_CONFIRMED`）。
20. **默认音乐程序严禁篡改注册表 `UserChoice`**：
    - Windows 受 `UCPD.sys` 保护，代码里**绝对禁止写 `UserChoice`**！只通过 NSIS 安装钩子注册 `ProgID`、`Capabilities` 与 `RegisteredApplications`，运行时用 `AssocQueryStringW` 只读检测 5 种格式状态；点击「设为默认音乐播放器」先弹确认说明框，确认后再用 `ShellExecuteW` 打开 `ms-settings:defaultapps?registeredAppUser=xyz.byqy.flashmusic`（失败回退 `ms-settings:defaultapps`）。
