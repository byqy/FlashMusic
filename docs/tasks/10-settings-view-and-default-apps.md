# Step 10：五分组设置中心、10 段竖向推子均衡器面板与默认程序引导

> **目标**：实现 `src/services/default_apps.rs`（只读检测关联与系统设置深链跳转）、Win32 原生取色器 `ChooseColorW`，并完整实现 `src/ui/views/settings_view.rs` 全部五个分组（常规、默认程序、音乐库、音效、语言）。  
> **提交信息**：`feat: 实现五分组设置中心、10段均衡器面板与默认程序引导`

---

## 1. 实现 `src/services/default_apps.rs`（严格遵守 Windows UCPD 红线）

> **红线提醒**：Windows 10/11 严禁程序直接修改 `HKCU\...\FileExts\...\UserChoice`！本模块**只读查询**当前默认关联，并通过 `ms-settings:` 打开系统设置交由用户本人确认。

1. **查询 5 种格式状态 `get_default_app_status() -> Vec<DefaultAppStatus>`**：
   - 遍历 `["mp3", "flac", "wav", "m4a", "ogg"]`；
   - 用 `windows::Win32::UI::Shell::AssocQueryStringW`：
     - 查 `ASSOCSTR_EXECUTABLE` 得到可执行路径，与 `std::env::current_exe()` 都经 `canonicalize()` 规范化后比较是否相等（相等则 `is_default = true`，`handler_name = "FlashMusic"`）；
     - 若不等，再查 `ASSOCSTR_FRIENDLYAPPNAME`（拿不到则回退可执行文件名 `file_stem`）作为 `handler_name`（完全无关联时为空串 `""`）。
2. **打开系统默认应用设置 `open_default_apps_settings() -> Result<(), String>`**：
   - 枚举读取 `HKCU\Software\RegisteredApplications`，查找数据值（忽略大小写）包含 `"xyz.byqy.flashmusic"` 或 `"flashmusic"` 的注册项名；
   - 若找到注册名 `name`，构造深链 `format!("ms-settings:defaultapps?registeredAppUser={}", url_encode(&name))`；
   - 用 `ShellExecuteW(None, w!("open"), uri, ...)` 打开（返回值 `> 32` 视为成功）；若带参深链在旧版 Win10 失败，自动回退打开通用页 `"ms-settings:defaultapps"`。
3. **点击「设为默认音乐播放器」完整交互流程**：
   - 点击主按钮后**先弹出原生确认对话框**（`rfd::AsyncMessageDialog::new().set_title(t.set_as_default).set_description(t.default_apps_note).set_buttons(MessageButtons::OkCancelCustom(t.confirm.into(), t.cancel.into()))`）；
   - 用户点「确认」后才调用 `open_default_apps_settings()`；若打开失败弹出错误提示 `t.default_apps_open_failed`；
   - 当主窗口重新获得焦点（`window::Event::Focused`）且当前停留在「默认程序」分组时，自动刷新一次 5 种格式状态！

---

## 2. 实现 Win32 原生自定义取色器（`src/win/mod.rs`）

设置页「常规 → 主题色」在 6 个预设圆点右侧有一枚 `26×26` 锥形彩虹圆环按钮（外圈彩虹渐变、内芯直径 `16px` 填充 `palette.bg_secondary`）：
- 点击该圆环按钮时，在后台线程（`tokio::task::spawn_blocking`）调用 Win32 `ChooseColorW`（`windows::Win32::UI::Controls::Dialogs::{ChooseColorW, CHOOSECOLORW, CC_FULLOPEN, CC_RGBINIT}`）：
  - 初始颜色传入当前 `accent_color`（`"default"` 时传 `#8b5cf6`）；
  - 用户选定确定后返回 `#rrggbb` 字符串，立即更新 `state.set_accent_color(hex)`，界面所有强调色、渐变色与任务栏缩略图三键即时刷新并落盘！

---

## 3. 实现 `src/ui/views/settings_view.rs`（五分组完整界面）

### 3.1 入口默认值铁律
- 点击标题栏齿轮进入设置页时，默认落在 **`General`（常规）** 分组；
- 点击空歌曲列表的「添加歌曲」或空歌词面板的「添加歌词文件夹」进入时，显式落在 **`Library`（音乐库）** 分组！

### 3.2 五个分组详细规格（严格对照 `docs/DESIGN.md` 第 3.6 节与截图）

1. **常规（`General`）**：
   - 应用信息圆角卡片（`FlashMusic` / `v0.1.0`，`关于` / `t.about_desc`）；
   - **主题选择**（最大宽 `260px` 纵向三张单选卡片：`跟随系统` → `深色` → `浅色`，选中项边框 `accent`、底 `accent_soft`、右侧显示 `14px` `ActionIcon::Check`）；
   - **主题色行**：6 个 `26×26` 圆形预设点（选中点内显示白色 `14px` `ActionIcon::Check` 并绘制双层外光环）+ `26×26` 锥形彩虹自定义取色圆环 + `"恢复默认"` 文本按钮 + 下方 `t.accent_hint`；
   - **关闭窗口时**（顺序固定为：**第 1 项 `最小化到托盘`**，**第 2 项 `直接退出`**）；
   - **桌面歌词**：开关卡片 + 字号滑杆行（范围 `16..=48`，未开启桌面歌词时整行 `0.45` 透明度禁用；拖动滑杆实时预览更新桌面歌词窗口字号，松手时持久化写盘）+ 下方 `t.desktop_lyrics_hint`。

2. **默认程序（`DefaultApps`）**：
   - 顶部提示 `t.default_apps_hint`；
   - 5 种格式（`MP3` / `FLAC` / `WAV` / `M4A` / `OGG`）卡片行：已是默认显示 `accent` 色 `t.default_yes`；未关联显示 `t.default_none`；其他程序占用显示 `t.default_by(&status.handler_name)`；
   - 底部按钮行：实心 `accent` 主按钮 `t.set_as_default` + 描边次按钮 `t.refresh_status`。

3. **音乐库（`Library`）**：
   - **监控文件夹**：列表卡片（每行左路径单行省略，右 `"移除"` 文本按钮悬停变红 `#e81123`）+ `"+ 添加文件夹"`（调 `rfd::AsyncFileDialog::new().pick_folders()` 支持多选目录，扫描中按钮显示 `t.scanning` 并禁用，完成后用 `rfd` 消息框提示 `import_success(count)` 或 `no_new_songs`）+ `"重新扫描"`；
   - **歌词文件夹**：同构列表卡片 + `"+ 添加歌词文件夹"` + `"重新扫描"`；
   - 底部分隔线 + 左 `"已导入 N 首歌曲"` + 右 **`"清空列表"` 二次确认按钮**：首次点击按钮文字变为 `"?"` 并启动 `3000ms` 倒计时；3 秒内再次点击才真正执行 `state.clear_tracks()`，超时自动恢复为 `t.clear_list`！

4. **音效 / 10 段均衡器（`Sound`，最大内容宽 `560px`）**：
   - **顶部「旁通」开关（极其关键的反向绑定铁律！）**：
     - 左侧文案 `t.eq_bypass`，右侧 `34×20 px` 圆角胶囊开关；
     - **开关点亮状态（`on`，`accent` 底色且白色圆点右移 `14px`）必须绑定 `!state.eq.enabled`！** 即默认 `eq.enabled == false`（真旁通生效）时开关处于点亮 `on` 状态，下方 10 段推子整体 `0.45` 透明度置灰不可拖动；点击开关切换 `eq.enabled = !eq.enabled`！
   - **预设药丸行**：
     - 5 个内置预设（`平坦 / 流行 / 摇滚 / 爵士 / 人声`，实线细边框，`active_preset_id` 匹配时高亮 `accent`）；
     - 用户自定义预设（最多 20 个，**虚线边框**，右侧附带 `12px` `ActionIcon::Cross` 删除小按钮，删除正在使用的预设时转为 `None` 自定义态但保留当前 10 段增益值）；
     - `"+ 保存当前"` 虚线按钮：点击展开 `120×26` 输入框（最大 24 字符）+ `InlineConfirm`（拦截空名、超限、以及与内置三语名或已有自定义预设重名）。
   - **10 段竖向推子区（`Canvas` 绘制，上下 `0.5px` 分隔线）**：
     - 横向等分 10 列（`31, 62, 125, 250, 500, 1k, 2k, 4k, 8k, 16k`）：
     - 顶部实时分贝文本（如 `+3.0`、`-1.0`、`0.0`）；
     - 中间竖向滑轨（宽 `6px` × 高 `112px`，圆角 `3px`，底色 `track_bg`）：`50%` 处画 `1px` 中心基准线；从中心 `50%` 向上（正增益）或向下（负增益）填充 `accent` 色柱；在 `gain_to_percent(gain)` 处绘制圆角 `3px` 横向滑块拇指（常态 `16×8 px`，悬停或拖动 `19×10 px`）；
     - 交互：当 `state.eq.enabled == true` 时支持鼠标点击/上下拖动（实时更新 `EqShared` 立即听见频响变化，`active_preset_id` 置 `None`，松手写盘）；点击某列聚焦后支持键盘 `ArrowUp`/`ArrowDown` 微调 `±0.5 dB`、`Home`（`-12 dB`）/`End`（`+12 dB`）！
   - 底部行：左 `"-12 ~ +12 dB"`，右 `"重置为平坦"` 文本按钮（10 段归零、`active_preset_id = None`、保留旁通状态不变）。

5. **语言（`Language`）**：
   - `跟随系统` / `中文` / `English` / `Русский` 四张单选卡片，点击立即切换全界面、托盘菜单与任务栏按钮三语文案并持久化。

---

## 4. 本步验证标准

逐项操作设置页全部 5 个分组：切换主题与自定义取色、关闭旁通开关拖动 10 段 EQ 推子实时听感变化、保存/删除自定义预设、测试清空列表 3 秒二次确认、检测默认程序并确认弹框跳转系统设置。跑通 `cargo fmt --check`、`cargo clippy -- -D warnings`、`cargo test` 后立即提交 Commit。
