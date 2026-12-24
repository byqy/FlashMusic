# FlashMusic 插件多主题与高自由度外观系统实施指导方案

> **适用代码基线**：`v1.5.0`（纯原生 Rust + `iced = "=0.13.1"` + `tiny-skia` CPU 渲染器 + `Win32 Direct2D` 桌面歌词）  
> **文档定位**：本方案为完整、自包含的升级实施指南，可直接交给编码助手按 **Phase 1 → Phase 4** 逐步落地。

---

## 0. 执行前置约束与工程红线（必读）

开始编写任何代码前，执行者**必须**先完整阅读 [AGENTS.md](../AGENTS.md) 与 [PLUGIN_ARCHITECTURE.md](PLUGIN_ARCHITECTURE.md)，并严格遵守以下硬性约束：

### 0.1 已敲定的 3 项产品决策（不可擅自更改）

1. **全局单激活主题模型**：使用全局唯一的 `PluginsState.active_theme: Option<ActiveThemeRef>`（一次只激活某一个插件的某一套主题），替代当前“多静态外观插件叠栈”的合并逻辑。
2. **唯一入口在「设置 → 插件」展开卡片内（独立子页面）**：
   - 展开卡片内仅提供精简入口栏（显示主题数量、当前已选状态、`选择主题 (N)` 按钮与 `恢复默认` 按钮），**不再**在卡片内部平铺主题网格；
   - 点击 `选择主题 (N)` 后在设置页右侧主体区打开独立的**「主题选择页（Theme Gallery）」二级子页面**（保留顶部标题栏与底部播放控制栏可见，所见即所得实时预览）；
   - **严禁**修改「设置 → 常规」页添加任何插件主题选择器。
3. **支持主题效果图预览且严格零常驻内存**：
   - 插件可为每套主题提供效果图（支持单图 `image` 与深浅双图 `image_dark` / `image_light`）；
   - 扫描阶段仅校验并记录路径，**绝不**解码图片像素；仅在打开主题画廊时异步缩略解码，离开画廊/切换设置分组/关闭设置页/隐藏到托盘时**立即清空缓存释放内存**。

### 0.2 技术栈与架构红线

- **向后兼容**：`PersistedState.version` 保持 `1`，`PLUGIN_API_VERSION` 保持 `1`；所有新增持久化与清单字段必须标注 `#[serde(default)]`；仅声明旧字段 `appearance: { ... }` 的插件自动映射为该插件下 `id = "default"` 的单主题。
- **渲染器与依赖锁定**：`iced = "=0.13.1"` 仅启用 `tiny-skia`（**严禁**启用 `wgpu` 或引入 WebView）；样式一律使用 `0.13.1` 闭包 `.style(|theme, status| ...)`，**严禁**旧版 `StyleSheet` trait；图片预处理直接复用现有 `image = "0.24"`，无需新增重型依赖。
- **系统级图标铁律**：exe、任务栏、窗口标题栏、Alt-Tab、托盘固定使用编译期默认紫图标，主题绝不得修改窗口或托盘图标。
- **基础矢量与桌面歌词铁律**：叉/勾只用 `ActionIcon`、心形只用 `HeartIcon`、动态音柱只用 `PlayingBars`；桌面歌词保持**无描边、无阴影、整像素字号**，仅允许扩展已唱/未唱配色。
- **性能与内存红线**：主界面常驻内存控制在 **18~30 MB**，空闲 CPU 占用 **0%**；主题令牌结构必须为 `Copy`（渲染路径零堆分配）。
- **单步验证与提交纪律**：每完成一个 Phase 必须运行 `cargo fmt --check`、`cargo clippy -- -D warnings`、`cargo test`（确保本 crate 0 警告、全量测试通过），随后单独 `git commit`（中文正文 + 英文 Conventional Commits 前缀）。

---

## 1. 现状瓶颈与升级目标

结合现有 [src/services/plugins.rs](../src/services/plugins.rs)、[src/ui/theme.rs](../src/ui/theme.rs) 与 [src/ui/plugin_runtime.rs](../src/ui/plugin_runtime.rs)：

1. **单插件仅支持 1 套静态主题**（`PluginManifest.appearance` 为单对象），无法以单个主题包提供多套配色或深浅自适应变体。
2. **外观维度有限**：仅支持 11 个基础颜色、3 个透明度与单层 3 色标线性渐变；缺失 `border_strong` / `track_bg` / 滚动条 / 歌词配色 / 播放键渐变等语义槽位，也不支持圆角、阴影、边框、列表密度、歌词对齐/扫词模式、控制栏形态、悬浮卡片布局与主题字体。
3. **缺少直观可视化选主题体验**：无主题效果图协议与独立画廊页，用户无法在应用内直观预览并切换多套主题。
4. **纯声明式主题无法暴露可调参数**：缺少 `range` / `color` 设置控件与 `${var.*}` 变量插值能力，微调模糊度/通透度被迫编写子进程。

---

## 2. 数据模型与协议规范

### 2.1 持久化状态（`src/models.rs`）

```rust
/// 全局唯一激活的静态插件主题引用
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ActiveThemeRef {
    pub plugin_id: String,
    pub theme_id: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct PluginsState {
    #[serde(default)]
    pub enabled_ids: Vec<String>,
    #[serde(default)]
    pub configs: HashMap<String, HashMap<String, String>>,
    /// 当前激活的静态插件主题（None 表示使用原生默认主题）
    #[serde(default)]
    pub active_theme: Option<ActiveThemeRef>,
}
```

### 2.2 多主题清单与效果图协议（`src/services/plugins.rs`）

#### 新增常量上限
- `pub const MAX_PLUGIN_THEMES: usize = 32;`（单插件最多保留前 32 套主题，超限截断防滥用）
- `pub const MAX_THEME_FILE_BYTES: u64 = 256 * 1024;`（单个外部主题 JSON 上限 256 KB）
- `pub const MAX_PREVIEW_IMAGE_BYTES: u64 = 2 * 1024 * 1024;`（单张主题效果图上限 2 MB）
- `pub const MAX_FONT_FILE_BYTES: u64 = 15 * 1024 * 1024;`（单个主题捆绑字体上限 15 MB）

#### 清单结构扩展

```rust
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct PluginThemePreview {
    /// 最多 4 个代表色（#rrggbb / #rrggbbaa），用于色点预览与缺图骨架兜底
    #[serde(default)]
    pub swatches: Vec<String>,
    /// 单张主题效果图相对路径（推荐 16:10，支持 png/jpg/jpeg/webp，上限 2 MB）
    #[serde(default)]
    pub image: Option<String>,
    /// 可选：自适应主题的深色态效果图（缺省回退 image）
    #[serde(default)]
    pub image_dark: Option<String>,
    /// 可选：自适应主题的浅色态效果图（缺省回退 image）
    #[serde(default)]
    pub image_light: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct AppearanceVariants {
    #[serde(default)]
    pub dark: Option<Box<AppearancePatch>>,
    #[serde(default)]
    pub light: Option<Box<AppearancePatch>>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct PluginThemeEntry {
    /// 插件内唯一主题 ID（复用 is_valid_plugin_id：ASCII [a-zA-Z0-9-_]{1,64}）
    pub id: String,
    pub name: LocalizedText,
    #[serde(default)]
    pub description: Option<LocalizedText>,
    #[serde(default)]
    pub preview: PluginThemePreview,
    /// 方式 1：内联单套外观定义
    #[serde(default)]
    pub appearance: Option<Box<AppearancePatch>>,
    /// 方式 2：外部主题 JSON 相对路径（如 "themes/aurora-glass.json"，防路径穿越）
    #[serde(default)]
    pub file: Option<String>,
    /// 方式 3：随系统/宿主深浅色自适应的双态变体
    #[serde(default)]
    pub variants: Option<AppearanceVariants>,
}
```

#### `plugin.json` 多主题示例

```json
{
  "api_version": 1,
  "id": "prism-themes",
  "name": { "zh": "棱镜主题包", "en": "Prism Themes" },
  "version": "1.0.0",
  "permissions": ["appearance"],
  "settings": [
    {
      "key": "blur",
      "label": { "zh": "背景模糊", "en": "Background Blur" },
      "type": "range",
      "min": 0,
      "max": 32,
      "step": 2,
      "default": "14"
    },
    {
      "key": "glass",
      "label": { "zh": "面板通透度", "en": "Panel Opacity" },
      "type": "range",
      "min": 0.35,
      "max": 0.95,
      "step": 0.05,
      "default": "0.72"
    },
    {
      "key": "tint",
      "label": { "zh": "叠色色调", "en": "Tint Color" },
      "type": "color",
      "default": "#1e1b4b"
    }
  ],
  "themes": [
    {
      "id": "aurora-glass",
      "name": { "zh": "极光毛玻璃", "en": "Aurora Glass" },
      "description": { "zh": "悬浮圆角卡片与弥散光斑背景", "en": "Floating cards with aurora mesh" },
      "preview": {
        "swatches": ["#0b1120", "#172554", "#22d3ee", "#818cf8"],
        "image": "previews/aurora-glass.webp"
      },
      "file": "themes/aurora-glass.json"
    },
    {
      "id": "adaptive-paper",
      "name": { "zh": "素笺（自适应深浅）", "en": "Adaptive Paper" },
      "preview": {
        "swatches": ["#f8f5ef", "#1c1917", "#d97706", "#78716c"],
        "image_light": "previews/paper-light.webp",
        "image_dark": "previews/paper-dark.webp"
      },
      "variants": {
        "light": { "base": "light", "accent": "#d97706" },
        "dark": { "base": "dark", "accent": "#f59e0b" }
      }
    }
  ]
}
```

#### 扫描期预解析约定（`PluginPack`）
- `PluginManifest` 新增 `#[serde(default)] pub themes: Vec<PluginThemeEntry>`。
- 纯声明式插件合法性判定（同时更新 `scan_plugins_in` 与 `install_plugin_from_zip`）：
  ```rust
  let has_static_appearance = manifest.permissions.contains(&Permission::Appearance)
      && (manifest.appearance.is_some() || !manifest.themes.is_empty());
  ```
- `PluginPack` 新增 `pub resolved_themes: Vec<ResolvedPluginTheme>`（保留原始 `serde_json::Value` 以便运行期执行 `${var.*}` 变量插值后重新解析，避免渲染期读盘）：
  - 若 `manifest.themes` 非空：按顺序最多处理 `MAX_PLUGIN_THEMES` 条，校验 `id` 合法且去重；若指定 `file` 则用 `resolve_safe_plugin_subfile` 安全读取外部 JSON（同时兼容直接写 `AppearancePatch` 与包装 `variants` 两种格式）；校验效果图路径并仅保存 `Option<PathBuf>`，**绝不读取图片像素**。单条失败跳过并打日志，不影响其他主题。
  - 若 `manifest.themes` 为空且 `manifest.appearance.is_some()`：自动合成 1 条 `id = "default"`、`name = manifest.name.clone()` 的 `ResolvedPluginTheme`，100% 兼容旧插件。
- 提供 `ThemeKind` 判定辅助函数（用于画廊徽章与筛选）：
  - 若同时含 `variants.dark` 与 `variants.light` → `Adaptive`
  - 否则按 `base` 字段判定 `Dark` / `Light` / 未指定则 `Adaptive`。

### 2.3 高自由度 `AppearancePatch`（6 大可配置维度）

所有新增字段均标注 `#[serde(default)]`，未填项安全继承基准主题：

#### 维度 A：语义色板与强调色策略
- `AppearancePatch.accent_policy: Option<String>`：
  - `"respect_user"`（默认）：用户手动选择自定义主题色时优先；
  - `"prefer_theme"`：优先采纳主题声明的 `accent` / `brand_from` / `brand_to`。
- `AppearanceColors` 在现有 11 个色槽基础上补齐：
  - `border_strong`、`track_bg`、`scrollbar_thumb`、`scrollbar_hover`
  - `danger`、`success`、`accent_soft`、`accent_soft_hover`
  - `brand_from`、`brand_to`
  - `active_row_bg`、`active_row_text`、`playing_bar`
  - `tooltip_bg`、`tooltip_text`、`tooltip_border`
  - `glass_highlight`（毛玻璃高光描边色）

#### 维度 B：富背景引擎与材质
- `background: Option<AppearanceBackground>`（保留兼容旧单层写法）
- `background_layers: Vec<AppearanceBackground>`（最多叠加 3 层；非空时优先于 `background`）
- `AppearanceBackground` 扩展如下：

```rust
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct GradientStop {
    pub offset: f32, // 钳位 0.0..=1.0
    pub color: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct MeshBlob {
    pub x: f32,      // 0.0..=1.0
    pub y: f32,      // 0.0..=1.0
    pub radius: f32, // 0.1..=1.5
    pub color: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(tag = "type", rename_all = "lowercase")]
pub enum AppearanceBackground {
    Solid { color: String },
    Gradient {
        #[serde(default)]
        from: Option<String>,
        #[serde(default)]
        to: Option<String>,
        #[serde(default)]
        via: Option<String>,
        /// 多色标（2..=6 个），提供时优先于 from/via/to
        #[serde(default)]
        stops: Vec<GradientStop>,
        #[serde(default = "default_gradient_angle")]
        angle: f32,
        /// "linear"（默认）| "radial"
        #[serde(default)]
        kind: Option<String>,
        /// radial 中心点（默认 0.5, 0.5）
        #[serde(default)]
        cx: Option<f32>,
        #[serde(default)]
        cy: Option<f32>,
    },
    Mesh {
        /// 底色（可选，缺省取 bg_primary）
        #[serde(default)]
        base_color: Option<String>,
        /// 2..=5 个柔和径向光斑
        #[serde(default)]
        blobs: Vec<MeshBlob>,
    },
    Image {
        image: String,
        #[serde(default = "default_image_fit")]
        fit: String,
        #[serde(default = "default_bg_opacity")]
        opacity: f32,
        #[serde(default)]
        scrim: Option<String>,
        /// 预计算高斯模糊半径（0..=40，默认 0）
        #[serde(default)]
        blur: f32,
        /// 亮度倍率（0.4..=1.6，默认 1.0）
        #[serde(default)]
        brightness: Option<f32>,
        /// 饱和度倍率（0.0..=2.0，默认 1.0）
        #[serde(default)]
        saturation: Option<f32>,
        /// 叠色滤镜（如 "#1e1b4b33"）
        #[serde(default)]
        tint: Option<String>,
    },
}
```

- `AppearanceSurface` 新增：
  - `sidebar_opacity: Option<f32>`、`lyrics_opacity: Option<f32>`、`elevated_opacity: Option<f32>`
  - `modal_scrim: Option<String>`
  - `chrome_style: Option<String>`：`"classic"`（默认贴边）| `"floating"`（主面板/侧栏/底栏微留白圆角悬浮卡片）
  - `divider_style: Option<String>`：`"line"`（默认 1px 分隔线）| `"none"` | `"gap"`

#### 维度 C：几何与立体质感（`AppearanceGeometry`）
- `radius_sm`（钳位 `0..=10`，默认 `5`）
- `radius_md`（钳位 `0..=14`，默认 `6`）
- `radius_lg`（钳位 `0..=20`，默认 `10`）
- `radius_pill`（钳位 `0..=999`，默认 `999`）
- `radius_panel`（钳位 `0..=16`，默认 `10`）
- `border_width`（钳位 `0.0..=2.0`，默认 `1.0`）
- `shadow_strength: Option<String>`：`"none" | "subtle" | "medium" | "strong"`
- `shadow_color: Option<String>`

#### 维度 D：核心组件专项样式（`AppearanceComponents`）
- `song_list`：
  - `density`: `"compact"`（`30px`）/ `"normal"`（`34px`，默认）/ `"comfortable"`（`40px`）
  - `active_style`: `"tint" | "pill" | "left_bar" | "border"`
  - `zebra_stripe: Option<String>`
- `controls`：
  - `play_button_style`: `"gradient" | "solid" | "outline" | "glass"`
  - `play_button_radius: Option<f32>`（默认圆形）
  - `play_button_glow: Option<f32>`（钳位 `0.0..=1.0`）
  - `progress_height: Option<f32>`（钳位 `2.0..=6.0`）
  - `progress_thumb`: `"dot" | "bar" | "hover_only"`
- `lyrics`：
  - `align`: `"center" | "left"`
  - `highlight_mode`: `"karaoke_sweep" | "solid_highlight"`
  - `active_color: Option<String>`、`inactive_color: Option<String>`
  - `played_from: Option<String>`、`played_to: Option<String>`
  - `active_scale: Option<f32>`（钳位 `1.15..=1.6`）
  - `inactive_opacity: Option<f32>`（钳位 `0.2..=0.7`）
  - `fade_mask_ratio: Option<f32>`（钳位 `0.0..=0.25`）
  - `line_height: Option<f32>`（钳位 `40.0..=64.0`，默认 `50.0`）
- `sidebar`：
  - `active_style`: `"tint" | "left_bar" | "pill"`
  - `item_radius: Option<f32>`、`item_height: Option<f32>`（钳位 `30.0..=38.0`）
- `titlebar`：
  - `search_style`: `"pill" | "rounded" | "underline"`
  - `separator: Option<bool>`
- `desktop_lyrics`：
  - `follow_theme: Option<bool>`
  - `played_from: Option<String>`、`played_to: Option<String>`、`unplayed_color: Option<String>`

#### 维度 E：排版与主题字体（`AppearanceTypography`）
- `font_family: Option<String>`（系统字体族名）
- `font_file: Option<String>`（插件目录内 `.ttf` / `.otf` 相对路径，上限 `15 MB`，路径防逃逸）
- `font_policy: Option<String>`：`"respect_user"`（默认）| `"prefer_theme"`
- `font_scale_offset: Option<i32>`（钳位 `-5..=5`）

#### 维度 F：声明式可调变量（`PluginSettingField` + `${var.*}` 插值）
- `PluginSettingField` 新增可选边界字段（仅 `field_type == "range"` 使用）：
  - `#[serde(default)] pub min: Option<f32>`
  - `#[serde(default)] pub max: Option<f32>`
  - `#[serde(default)] pub step: Option<f32>`
- `field_type` 新增 `"range"`（滑块 + 数值胶囊）与 `"color"`（预览色块 + hex 输入）。
- 实现纯函数 `interpolate_appearance_json(raw: &Value, vars: &HashMap<String, String>) -> Value`：
  - 递归遍历主题 JSON 字符串；
  - 若整串精确匹配 `${var.<key>}`：若配置值为合法有限数字，优先输出 `Value::Number`（用于 `blur` / `opacity` / `angle` 等数值字段），否则输出 `Value::String`；
  - 若字符串局部包含 `${var.<key>}`：执行子串替换（例如 `"${var.tint}44"`）；
  - 未命中的变量保持安全缺省或交由反序列化默认逻辑处理，**严禁 panic**。

### 2.4 新增宿主指令（`HostEffect`）

- 新增 `#[serde(rename = "appearance.select_theme")] AppearanceSelectTheme { theme_id: String }`：
  - 必需权限：`Permission::Appearance`；
  - 宿主严格校验 `theme_id` 必须属于**发送方插件自身**的 `resolved_themes`，禁止跨插件切换。

---

## 3. 渲染令牌架构与对比度护栏（`src/ui/theme.rs`）

为避免改动全项目数百处 `p.bg_primary` / `p.accent` 调用点，**保留 `UiPalette` 既有字段名，并将解析后的几何与组件参数封装为紧凑 `Copy` 结构体 `UiStyleTokens` 挂在 `UiPalette.tokens` 上**：

- `UiPalette` 补充色槽：`success`、`active_row_bg`、`active_row_text`、`playing_bar`、`tooltip_bg`、`tooltip_text`、`tooltip_border`、`glass_highlight`、`modal_scrim`、`bg_sidebar`、`bg_lyrics`；
- `UiPalette.tokens: UiStyleTokens`（`Copy`）：包含已做 `is_finite()` 与范围钳位的圆角、边框宽、阴影参数、`chrome_style`、`divider_style`、`song_row_height`、`song_active_style`、`zebra_stripe`、控制栏播放键/进度条样式、歌词对齐/扫词/倍率/透明度/渐隐/行高、侧栏与标题栏样式。
- **对比度护栏纯函数**：`ensure_readable_contrast(bg: Color, fg: Color, is_dark: bool) -> Color`
  - 在 `UiPalette::resolve_with_appearance` 尾部计算 `text_primary` 与 `bg_primary` 的 sRGB 近似相对亮度比 `(l1 + 0.05) / (l2 + 0.05)`；
  - 若对比度 `< 2.2`（如误配黑底黑字或白底白字），自动回退到基准深浅色的默认 `text_primary`。

---

## 4. 交互与 UI 规范

### 4.1 「设置 → 插件」展开卡片精简入口

当插件拥有主题（`!pack.resolved_themes.is_empty()`）且卡片处于展开态时，在权限徽章下方、动态配置表单上方渲染**单行紧凑操作栏**：
- 左侧文本：例如 `内置 6 套主题 · 当前：极光毛玻璃`（或 `内置 6 套主题`）；
- 右侧按钮：主按钮 **`选择主题 (N)`**（触发 `Message::SettingsOpenThemeGallery(plugin_id)`）；
- 若当前全局激活主题属于该插件，旁边附带 **`恢复默认`** 按钮（触发 `Message::SettingsResetPluginTheme`）。
- 折叠态卡片标题旁：若当前激活主题属于该插件，可显示当前主题名小徽章。
- **注意**：「设置 → 常规」页保持原样，**不添加**任何主题选择器。

### 4.2 独立「主题选择页（Theme Gallery）」二级子页面

当 `active_tab == SettingsTab::Plugins && theme_gallery_plugin_id.is_some()` 时，设置页右侧主体区切换渲染 `view_theme_gallery(...)`（保留顶部标题栏与底部播放控制栏可见）：

- **顶部导航栏**：
  - 左侧：`← 返回插件列表` 按钮 + `<插件名> · 主题选择 (N)` 标题；
  - 右侧：筛选胶囊 `[全部 / 深色 / 浅色 / 自适应]`（仅当主题总数 `>= 4` 时显示）+ `恢复默认` 按钮（当该插件有主题处于激活态时显示）。
- **响应式 16:10 主题卡片画廊**：
  - 宽度 `< 640` 显示 2 列，宽度 `>= 640` 显示 3 列；
  - **上部（16:10 圆角预览区）**：
    - 优先渲染已异步加载的**主题效果图**（`ContentFit::Cover`）；
    - 若主题未提供效果图、图片校验失败或缩略图尚在解码中，使用 `Canvas` 根据主题的 `background` + `bg_secondary` + `bg_controls` + `accent` 绘制**微型播放器骨架预览图**兜底（保证卡片视觉整齐，不留空白块）；
    - 左上角叠放深/浅/自适应小徽章；当前激活主题在右上角显示强调色圆底白勾徽章 + 外框 `2px` 强调色高亮边框。
  - **下部（元信息区）**：
    - 多语言主题名 + 单行截断简介 + 最多 4 个代表色圆点（`swatches`）；
    - 单击整张卡片即触发 `SettingsSelectPluginTheme(plugin_id, theme_id)` 立即热生效（若该插件未启用，自动启用该插件并激活主题）。

### 4.3 主题效果图零常驻内存生命周期

1. **启动 / 扫描阶段**：`scan_plugins_in` 只校验并存储路径 `Option<PathBuf>`，**不解码像素**。
2. **打开画廊时**（`SettingsOpenThemeGallery(plugin_id)`）：
   - 递增 `theme_gallery_gen: u64`（防并发切页乱序覆写）；
   - 通过 `tokio::task::spawn_blocking` 批量读取该插件（最多 32 套）对应当前深浅态的效果图（优先 `image_dark` / `image_light`，回退 `image`），用 `image` crate 按 16:10 缩放至长边 `<= 360px`（单张 RGBA 仅 `~320 KB`），打包成 `HashMap<String, iced_image::Handle>` 通过 `Message::ThemeGalleryThumbsLoaded(gen, map)` 回传。
3. **释放时机（全部必须覆盖）**：
   - 点击返回插件列表（`SettingsCloseThemeGallery`）；
   - 切换左侧设置分组（如切到「常规」「音效」等）；
   - 关闭设置页（`ToggleSettings`）；
   - 卸载或重载该插件；
   - 关闭主窗口最小化到托盘（`CloseRequested` / `ShowHideWindow`）。
   - 上述任一路径均立即执行 `self.theme_gallery_plugin_id = None; self.theme_gallery_thumbs.clear();`。

---

## 5. 分阶段实施清单（Phase 1 → Phase 4）

### Phase 1：多主题协议、单激活模型与主题画廊页

**涉及文件**：
1. [src/models.rs](../src/models.rs)：新增 `ActiveThemeRef`，在 `PluginsState` 新增 `active_theme: Option<ActiveThemeRef>`。
2. [src/services/plugins.rs](../src/services/plugins.rs)：
   - 新增常量 `MAX_PLUGIN_THEMES` / `MAX_THEME_FILE_BYTES` / `MAX_PREVIEW_IMAGE_BYTES` / `MAX_FONT_FILE_BYTES`；
   - 新增 `PluginThemePreview`、`AppearanceVariants`、`PluginThemeEntry`、`ResolvedPluginTheme`、`ThemeKind`；
   - 实现安全通用校验函数 `resolve_safe_plugin_subfile(plugin_dir, rel, allowed_exts, max_bytes)`（防 `..`、绝对路径、符号链接逃逸、超限文件），供主题 JSON / 效果图 / 字体 / 背景图复用；
   - `PluginManifest` 新增 `themes`，更新 `scan_plugins_in` 与 `install_plugin_from_zip` 的 `has_static_appearance` 判定；
   - `PluginPack` 新增 `resolved_themes` 及辅助方法 `find_theme`、`resolve_theme_patch`；
   - 补齐 `AppearanceColors` 缺失色槽与 `AppearancePatch.accent_policy`。
3. [src/ui/theme.rs](../src/ui/theme.rs)：
   - `UiPalette` 补齐缺失语义色槽，接入 `accent_policy` 与 `ensure_readable_contrast`；
   - 同步更新 `to_iced_theme` 与滚动条样式。
4. [src/ui/plugin_runtime.rs](../src/ui/plugin_runtime.rs) & [src/ui/mod.rs](../src/ui/mod.rs)：
   - 将多静态层栈 `appearance_layers: Vec<AppearanceLayer>` 重构为：
     - `pub active_static_theme: Option<AppearanceLayer>`（唯一，严格由 `state.plugins.active_theme` 驱动）
     - `pub dynamic_appearance_override: Option<AppearanceLayer>`（唯一，运行时 `appearance.apply` 临时覆写，优先级高于静态主题）
   - `App` 新增画廊状态字段：
     - `pub theme_gallery_plugin_id: Option<String>`
     - `pub theme_gallery_filter: ThemeGalleryFilter`（`All | Dark | Light | Adaptive`）
     - `pub theme_gallery_thumbs: HashMap<String, iced_image::Handle>`
     - `pub theme_gallery_gen: u64`
   - `Message` 新增变体：
     - `SettingsOpenThemeGallery(String)`
     - `SettingsCloseThemeGallery`
     - `SettingsThemeGalleryFilterChanged(ThemeGalleryFilter)`
     - `ThemeGalleryThumbsLoaded(u64, HashMap<String, iced_image::Handle>)`
     - `SettingsSelectPluginTheme(String, String)`
     - `SettingsResetPluginTheme`
   - **联动规则**：
     - 启动时若 `active_theme` 有效则加载；若旧配置 `active_theme == None` 但 `enabled_ids` 中存在旧式单静态外观插件，自动迁移选中最后一个旧外观插件；
     - 启用含主题插件时，若当前 `active_theme.is_none()` 则默认激活其第 1 套主题，否则不强抢已有主题；
     - 禁用或卸载插件时，若 `active_theme` 属于该插件则置 `None` 并立即刷新视觉、释放背景图缓存；
     - `SettingsSelectPluginTheme(plugin_id, theme_id)` 若插件未启用则自动启用，清除 `dynamic_appearance_override`，更新 `active_theme`，刷新视觉并异步落盘。
5. [src/ui/views/settings_view.rs](../src/ui/views/settings_view.rs) & [src/i18n.rs](../src/i18n.rs)：
   - `view_plugins` 展开卡片内添加精简「外观主题」入口栏（`选择主题 (N)` + `恢复默认`）；
   - 新增 `view_theme_gallery(...)`（响应式 2~3 列、16:10 效果图或 `Canvas` 兜底骨架、深浅筛选胶囊、选中徽章）；
   - 在 `src/i18n.rs` 为中/英/俄三语补齐相关文案；**绝不修改 `view_general`**。

**Phase 1 必写单元测试**：
- `PluginManifest` 解析 `themes[]`（内联、`file` 引用、`variants.dark/light`）与旧单 `appearance` 映射为 `id = "default"`；
- `resolve_safe_plugin_subfile` 拦截 `../` 越界、非白名单扩展名及超大文件；超 32 套主题截断；
- `ensure_readable_contrast` 在黑底黑字/白底白字时兜底，正常配色保持不变；
- `PluginsState.active_theme` 旧 JSON 缺省反序列化为 `None`；禁用/卸载插件清理 `active_theme`。

---

### Phase 2：富背景引擎与玻璃/悬浮卡片材质

**涉及文件**：
1. [src/services/plugins.rs](../src/services/plugins.rs)：
   - 扩展 `AppearanceBackground`（`stops`、`kind: "radial"`、`cx/cy`、`Mesh`、`Image { blur, brightness, saturation, tint }`）及 `background_layers`（上限 3 层）；
   - 扩展 `AppearanceSurface`（`sidebar_opacity`、`lyrics_opacity`、`elevated_opacity`、`modal_scrim`、`chrome_style`、`divider_style`）。
2. [src/ui/plugin_runtime.rs](../src/ui/plugin_runtime.rs) & [src/ui/mod.rs](../src/ui/mod.rs)：
   - `render_appearance_background` 支持按序渲染最多 3 个叠加层：
     - 多色标线性渐变（`canvas::gradient::Linear`）；
     - 径向渐变与 `Mesh` 多光斑背景：在 `sync_active_bg_image` 阶段于离屏小画布（如 `320×180`，内存仅 `~230 KB`）按高斯衰减公式合成 RGBA 纹理并缓存为 `iced_image::Handle::from_rgba`，渲染时 `ContentFit::Fill` 拉伸，**每帧零额外 CPU 开销**；
     - `Image` 预处理：仅当 `blur > 0` 或 `brightness / saturation != 1.0` 时在 `tokio::task::spawn_blocking` 后台解码 → 长边下采样至 `<= 1280px` → 应用高斯模糊与亮度/饱和度 → 回传 `Message::AppearanceBgReady(bg_load_gen, cache_key, handle)`（带代际号防竞态）；否则直接 `Handle::from_path`；
     - 无图片/无纹理背景时立即清空缓存释放内存。
3. [src/ui/view_main.rs](../src/ui/view_main.rs) & [src/ui/theme.rs](../src/ui/theme.rs)：
   - 接入 `bg_sidebar` / `bg_lyrics` / `bg_controls` / `bg_titlebar` / `bg_elevated` 分区域透明度；
   - 实现 `chrome_style == ChromeStyle::Floating`：仅在面板容器内部加轻量留白（如 `6px`）、圆角（`radius_panel`）与 `1px` `glass_highlight` 描边，外层三面板横向轨道总宽度仍严格等于 `window_size.width`。

**Phase 2 必写单元测试**：
- 多色标排序/非法 offset 钳位、`background_layers` 截断上限 3 层；
- `Mesh` 离屏 RGBA 生成器输出尺寸、非空像素与边界安全；
- `blur` / `brightness` / `saturation` 的 `NaN` / `Infinity` / 越界值钳位与缓存键稳定性。

---

### Phase 3：几何形状、核心组件专项定制与主题字体

**涉及文件**：
1. [src/services/plugins.rs](../src/services/plugins.rs) & [src/ui/theme.rs](../src/ui/theme.rs)：
   - 新增 `AppearanceGeometry`、`AppearanceComponents`、`AppearanceTypography` 及对应的 `Copy` 运行时结构 `UiStyleTokens`。
2. [src/ui/views/song_list.rs](../src/ui/views/song_list.rs) + [src/ui/view_main.rs](../src/ui/view_main.rs) + [src/ui/mod.rs](../src/ui/mod.rs)：
   - **将 `ROW_HEIGHT`（原常量 `34.0`）改为动态参数 `row_height: f32`（`p.tokens.song_row_height`：`30.0 / 34.0 / 40.0`）**，并用 `git grep -n "ROW_HEIGHT" src/` 清查同步全部引用：
     1. `compute_virtual_slice(total, scroll_y, viewport_h, row_height)`
     2. 定位当前曲居中滚动偏移
     3. 拖拽排序 `drop_target_slot` 与边缘自动滚动
     4. 紧凑模式悬浮操作条 `row_top` 与歌单归属菜单 `row_screen_y`
   - 接入 `active_style`（`tint`/`pill`/`left_bar`/`border`）、`zebra_stripe`、`radius_md`、`active_row_bg`、`active_row_text`、`playing_bar`。
3. [src/ui/views/player_controls.rs](../src/ui/views/player_controls.rs)：
   - 接入 `play_button_style`（`gradient`/`solid`/`outline`/`glass`）、`play_button_radius`、`play_button_glow`、`progress_height`、`progress_thumb`、`radius_md`、`radius_lg`。
4. [src/ui/views/lyrics_panel.rs](../src/ui/views/lyrics_panel.rs) & [src/ui/mod.rs](../src/ui/mod.rs)：
   - **将 `LYRIC_LINE_HEIGHT` 改为动态读取 `p.tokens.lyric_line_height`**，并用 `git grep -n "LYRIC_LINE_HEIGHT" src/` 同步 `lyric_scroll_target` 与 `LyricsCanvas::hit_line`；
   - 接入 `align`（`center`/`left`）、`highlight_mode`（`karaoke_sweep`/`solid_highlight`）、自定义扫词渐变色、`active_scale`、`inactive_opacity`、`fade_mask_ratio`。
5. [src/ui/views/playlist_sidebar.rs](../src/ui/views/playlist_sidebar.rs) & [src/ui/views/title_bar.rs](../src/ui/views/title_bar.rs)：
   - 接入侧栏选中态风格、`item_radius`、`item_height`、标题栏搜索框形态（`pill`/`rounded`/`underline`）与分隔线开关。
6. [src/win/desktop_lyrics.rs](../src/win/desktop_lyrics.rs) & [src/ui/mod.rs](../src/ui/mod.rs)：
   - `DesktopLyricsSnapshot` 新增 `unplayed_rgb: Option<(u8, u8, u8)>`；当 `desktop_lyrics.follow_theme` 为真时同步主题的 `played_from/to` 与 `unplayed_color`（严禁加描边或阴影，保持整像素字号）。
7. **主题字体 `typography`**：
   - 仅当 `state.font_family.is_none()` 或 `font_policy == "prefer_theme"` 时采纳主题字体；
   - 捆绑字体 `font_file`（`.ttf`/`.otf`，≤15 MB）通过 `iced::font::load(bytes)` 异步加载（缓存已加载路径防重复），禁用主题后恢复用户/默认字体。

**Phase 3 必写单元测试**：
- `compute_virtual_slice` 在 `row_height = 30.0 / 34.0 / 40.0` 下切片索引与 spacer 高度精确；
- `UiStyleTokens` 全部数值上下界钳位测试；
- 字体文件路径安全校验（拦截非 `.ttf/.otf` 与路径穿越）。

---

### Phase 4：声明式可调变量、动态选主题指令与示例文档

**涉及文件**：
1. [src/services/plugins.rs](../src/services/plugins.rs)：
   - `PluginSettingField` 新增 `min` / `max` / `step`；
   - 实现 `interpolate_appearance_json`；
   - 新增 `HostEffect::AppearanceSelectTheme { theme_id }`（校验 `Permission::Appearance` 且仅限发送方插件自有主题）。
2. [src/ui/views/settings_view.rs](../src/ui/views/settings_view.rs)、[src/ui/mod.rs](../src/ui/mod.rs) & [src/ui/plugin_runtime.rs](../src/ui/plugin_runtime.rs)：
   - 在 `view_plugins` 的动态表单中新增 `"range"`（滑块 + 实时数值显示）与 `"color"`（预览色块 + `#rrggbb` 输入）；
   - `Message::SettingsPluginConfigChanged` 中：若当前激活主题属于该 `plugin_id`，立即重算 `${var.*}` 插值并调用 `sync_appearance_layers()` + `refresh_visuals()` + `push_desktop_lyrics_snapshot()` 实时预览（异步节流落盘）；
   - 在 `plugin_runtime.rs` 处理 `HostEffect::AppearanceSelectTheme`。
3. **升级示例与文档**：
   - 升级 [docs/examples/plugin-aurora-theme/plugin.json](examples/plugin-aurora-theme/plugin.json) 为包含 3~4 套风格迥异主题的多主题示范包（含 `variants`、`file` 引用、效果图占位说明与 `range`/`color` 可调变量）；
   - 同步更新 [docs/PLUGIN_ARCHITECTURE.md](PLUGIN_ARCHITECTURE.md) 与 [docs/PLUGIN_DEV_GUIDE.md](PLUGIN_DEV_GUIDE.md) 的完整 Schema、字段表与 AI 插件开发指引。

---

## 6. 关键防错与避坑清单

1. **动态行高全量清查**：将 `ROW_HEIGHT` 与 `LYRIC_LINE_HEIGHT` 动态化后，必须用 `git grep -n "ROW_HEIGHT\|LYRIC_LINE_HEIGHT" src/` 逐处核对，禁止残留硬编码常量导致点击命中错位、悬浮条漂移或拖拽槽位偏移。
2. **严禁在 `view()` 中读盘或做图像处理**：外部主题 JSON 在扫描期预读；画廊缩略图与背景模糊/Mesh 纹理全部在后台线程异步生成，渲染函数仅 clone 轻量 `Handle`。
3. **防异步竞态**：主题画廊缩略图加载（`theme_gallery_gen`）与模糊背景图生成（`bg_load_gen`）必须各自携带递增代际号，过期任务结果直接丢弃。
4. **守住 5 态宽度恒等式**：`chrome_style == Floating` 仅在面板内部添加留白与圆角容器，不要破坏 `five_state_panel_targets_always_sum_to_window_width` 单元测试与边缘梯形把手命中区。
5. **变量插值先于反序列化与钳位**：`${var.*}` 替换必须在反序列化为 `AppearancePatch` 之前完成，随后统一经过 `is_finite()` 与范围钳位。
6. **画廊缩略图零残留**：所有可能离开画廊的路径（返回、切设置 tab、关设置、卸载/重载插件、藏托盘）都要清空 `theme_gallery_thumbs`。
7. **Windows 编译测试环境说明**：若执行环境沙箱缺少 `link.exe`，`cargo clippy`、`cargo test` 与 `git commit` 需在沙箱外运行；仓库存在既有第三方 patch 警告（`patches/symphonia-bundle-mp3/src/common.rs:96`），本 crate 必须保证 **0 warnings**。

---

## 7. 每阶段验收标准

每个 Phase 完成后逐项确认：
- [ ] `cargo fmt --check` 通过；
- [ ] `cargo clippy -- -D warnings` 本 crate **0 警告**；
- [ ] `cargo test` 全量通过且包含本 Phase 新增单元测试；
- [ ] 未启用任何外观插件时，主界面、设置页「常规」、桌面歌词、托盘与内存占用与 `v1.5.0` 基线 100% 一致；
- [ ] 关闭主题画廊、禁用或卸载当前主题插件时，外观瞬间恢复原生默认且无效果图/背景图缓存残留。
