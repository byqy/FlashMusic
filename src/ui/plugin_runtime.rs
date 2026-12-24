//! 插件宿主运行时：外观覆写层、匿名槽位收集、前台流式弹窗、后台钩子与 HostEffect 调度

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use iced::mouse;
use iced::widget::canvas::{self, Canvas, Frame, Geometry, Gradient};
use iced::widget::{container, image as iced_image, stack, Space};
use iced::{
    Background, Color, ContentFit, Element, Length, Point, Rectangle, Renderer, Task, Theme,
};

use crate::i18n::{resolve_language, texts};
use crate::services::plugins::{
    self, parse_hex_rgba, read_font_family_name, resolve_plugin_config, resolve_safe_plugin_font,
    resolve_safe_plugin_image, validate_import_audio_path, validate_lyric_content,
    validate_pending_download_path, AppearanceBackground, AppearancePatch, GradientStop,
    HostEffect, MeshBlob, PluginHook, PluginHostContext, PluginModalSchema, PluginPack,
    PluginRequest, PluginTrackContext, SlotMount, UiNode, PLUGIN_API_VERSION,
};
use crate::services::scanner;
use crate::storage;
use crate::ui::theme::UiPalette;
use crate::ui::views::plugin_modal::MountedSlotItem;
use crate::ui::views::settings_view::ThemeGalleryFilter;
use crate::ui::{App, Message};
use crate::utils::lyrics::{lyric_base_name, to_lrc_path};

/// 通用插件模态弹窗运行时状态
#[derive(Debug, Clone)]
pub struct PluginModalRuntime {
    pub plugin_id: String,
    pub schema: PluginModalSchema,
    pub form: HashMap<String, String>,
    pub active_input_key: Option<String>,
    pub busy: bool,
    pub progress: Option<f32>,
    pub progress_msg: Option<String>,
    pub error: Option<String>,
}

/// 主界面在线搜索结果面板的阶段状态
#[derive(Debug, Clone, PartialEq)]
pub enum OnlineSearchPhase {
    /// 正在等待 `online_search` 响应
    Loading,
    /// 已收到结果（或动作完成后保留结果）
    Ready,
    /// 正在等待 `search_action` 响应
    ActionBusy,
    /// 请求失败/超时/插件未返回结果，可重试
    Error(String),
}

impl OnlineSearchPhase {
    /// 是否处于等待插件响应期间（期间禁用面板按钮并忽略新的回车重搜）
    pub fn is_busy(&self) -> bool {
        matches!(self, Self::Loading | Self::ActionBusy)
    }
}

/// 锚定主界面搜索框下方的在线搜索结果面板状态（仅内存态，不写入 state.json）
#[derive(Debug, Clone)]
pub struct OnlineSearchRuntime {
    pub plugin_id: String,
    /// 触发搜索时去首尾空白的 query
    pub query: String,
    /// 插件上次通过 search.results 返回的不透明 state，原样回传给 search_action
    pub state: serde_json::Value,
    pub items: Vec<crate::services::plugins::ListItemSchema>,
    pub status: Option<String>,
    pub status_level: Option<String>,
    pub empty_text: Option<String>,
    pub actions: Vec<crate::services::plugins::ModalButton>,
    pub phase: OnlineSearchPhase,
}

impl OnlineSearchRuntime {
    /// 触发搜索时立刻进入加载态并清空上一轮结果
    pub fn new(plugin_id: String, query: String) -> Self {
        Self {
            plugin_id,
            query,
            state: serde_json::Value::Null,
            items: Vec::new(),
            status: None,
            status_level: None,
            empty_text: None,
            actions: Vec::new(),
            phase: OnlineSearchPhase::Loading,
        }
    }

    pub fn is_busy(&self) -> bool {
        self.phase.is_busy()
    }

    /// 点击结果/底部动作前进入动作等待态；请求进行中或失败态拒绝重复提交
    pub fn begin_action(&mut self) -> bool {
        if self.is_busy() || matches!(self.phase, OnlineSearchPhase::Error(_)) {
            return false;
        }
        self.phase = OnlineSearchPhase::ActionBusy;
        true
    }

    /// 应用一次 `search.results`：更新结果、状态与不透明 state，并恢复就绪态
    pub fn apply_results(
        &mut self,
        items: Vec<crate::services::plugins::ListItemSchema>,
        state: serde_json::Value,
        status: Option<String>,
        status_level: Option<String>,
        empty_text: Option<String>,
        actions: Vec<crate::services::plugins::ModalButton>,
    ) {
        self.items = items;
        self.state = state;
        self.status = status;
        self.status_level = status_level;
        self.empty_text = empty_text;
        self.actions = actions;
        self.phase = OnlineSearchPhase::Ready;
    }

    /// 当前结果中按条目 ID 查找动作 ID（按 role 语义选择）
    pub fn action_id_for_item_role(&self, item_id: &str, role: &str) -> Option<String> {
        self.items
            .iter()
            .find(|item| item.id == item_id)
            .and_then(|item| item.action_id_for_role(role))
            .map(str::to_string)
    }

    /// 从一个条目查找其 role=download 的正式下载动作 ID（用于缓存成功后保存 pending 元信息）
    pub fn download_action_id_for_item(&self, item_id: &str) -> Option<String> {
        self.action_id_for_item_role(item_id, "download")
    }

    /// 移除指定搜索结果条目；返回是否真的移除了条目
    pub fn remove_item(&mut self, item_id: &str) -> bool {
        let before = self.items.len();
        self.items.retain(|item| item.id != item_id);
        self.items.len() != before
    }

    /// 动作请求结束后恢复就绪态（保留已有结果）
    pub fn end_action(&mut self) {
        if matches!(self.phase, OnlineSearchPhase::ActionBusy) {
            self.phase = OnlineSearchPhase::Ready;
        }
    }

    /// 请求失败（进程错误/超时/插件返回 ok=false）
    pub fn fail(&mut self, error: String) {
        self.phase = OnlineSearchPhase::Error(error);
    }

    /// 请求成功但未返回 `search.results`：搜索请求视为失败（插件无响应），
    /// 动作请求则恢复就绪并保留已有结果（插件可能只发了 toast/试听指令）。
    pub fn finish_without_results(&mut self, was_loading: bool, no_response_msg: &str) {
        self.phase = if was_loading {
            OnlineSearchPhase::Error(no_response_msg.to_string())
        } else {
            OnlineSearchPhase::Ready
        };
    }
}

/// 当前 `search_action` 请求的业务类别
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SearchActionKind {
    /// 双击联网行：下载到缓存并入库播放
    Cache,
    /// 点击联网行下载图标：直接下载到正式目录
    DirectDownload,
    /// 点击已缓存曲目的下载按钮：缓存文件转入正式目录并迁移曲目记录
    PendingDownload,
}

/// 正在等待响应的 `search_action` 上下文，用于把响应中的 `library.import_file`
/// 新字段与发起动作时的搜索词/不透明 state/动作 ID 关联起来
#[derive(Debug, Clone)]
pub struct SearchActionContext {
    pub plugin_id: String,
    pub action_id: String,
    pub item_id: Option<String>,
    pub query: String,
    pub state: serde_json::Value,
    pub kind: SearchActionKind,
    /// 缓存动作对应条目的 role=download 动作 ID（正式下载时回传）
    pub download_action_id: Option<String>,
    /// 正式下载时回传的缓存文件绝对路径
    pub cache_path: Option<String>,
    /// 正式下载对应的本地曲目 ID（用于忙态标记与输入校验）
    pub track_id: Option<String>,
}

/// 已缓存曲目正式下载前释放音频占用时记录的原播放态（迁移完成/失败后恢复）
#[derive(Debug, Clone)]
pub struct PendingReplaceResume {
    pub cache_path: String,
    pub position: f64,
    pub was_playing: bool,
}

/// `apply_host_effects` 的附加执行结果（供 `search_action` 完成处理与 UI 反馈使用）
#[derive(Debug, Default)]
pub struct HostEffectsOutcome {
    /// 成功导入后应从联网结果移除的条目 ID
    pub source_item_removed: Option<String>,
    /// 成功导入/迁移后的本地曲目 ID
    pub imported_track_id: Option<String>,
    /// 成功导入/迁移后的曲目标题
    pub imported_title: Option<String>,
    /// 是否本次处理了 `replaces_path` 迁移
    pub pending_replaced: bool,
    /// 是否本次新建了 pending 缓存曲目
    pub pending_created: bool,
    /// 本次处理中出现的宿主侧导入错误（最终以 error toast 覆盖插件成功提示）
    pub import_error: Option<String>,
    /// 本批 effects 是否已显示过插件 toast
    pub toast_shown: bool,
}

/// 搜索词相对面板记录的 query 是否已变化（输入/清空/IME 上屏后需关闭面板并取消请求）
pub fn online_search_query_changed(panel_query: &str, current_query: &str) -> bool {
    panel_query != current_query
}

/// 导入类指令是否应关闭在线结果面板：仅 `reveal && auto_play`（与显式定位语义一致）
pub fn import_closes_online_search(reveal: bool, auto_play: bool) -> bool {
    reveal && auto_play
}

/// 底部轻量 Toast 状态
#[derive(Debug, Clone)]
pub struct PluginToast {
    pub message: String,
    pub level: String,
    pub expires_at: Instant,
}

/// 插件外观覆写层（全局唯一静态主题 + 全局唯一动态临时覆写）
#[derive(Debug, Clone)]
pub struct AppearanceLayer {
    pub plugin_id: String,
    pub theme_id: String,
    pub plugin_dir: PathBuf,
    pub patch: AppearancePatch,
    pub is_dynamic: bool,
}

/// 在后台线程异步缩略解码主题效果图（长边 <= 360px，零常驻原图内存）
pub(super) fn load_theme_gallery_thumbs(
    pack: PluginPack,
    system_dark: bool,
    gen: u64,
) -> Task<Message> {
    Task::perform(
        async move {
            tokio::task::spawn_blocking(move || {
                let mut thumbs = HashMap::new();
                for theme in &pack.resolved_themes {
                    let Some(path) = theme.preview_image_for(system_dark) else {
                        continue;
                    };
                    let Ok(img) = image::open(path) else {
                        continue;
                    };
                    let resized = img.thumbnail(360, 360);
                    let rgba = resized.to_rgba8();
                    let (w, h) = rgba.dimensions();
                    thumbs.insert(
                        theme.id.clone(),
                        iced_image::Handle::from_rgba(w, h, rgba.into_raw()),
                    );
                }
                (gen, thumbs)
            })
            .await
            .unwrap_or((gen, HashMap::new()))
        },
        |(gen, thumbs)| Message::ThemeGalleryThumbsLoaded(gen, thumbs),
    )
}

/// 多色标排序与非法 offset 钳位（最多 6 个，少于 2 个返回空）
pub(super) fn clamp_gradient_stops(
    stops: &[GradientStop],
    fallback: impl Fn(&str) -> Color,
) -> Vec<(f32, Color)> {
    let mut out: Vec<(f32, Color)> = stops
        .iter()
        .take(6)
        .filter(|s| s.offset.is_finite())
        .map(|s| (s.offset.clamp(0.0, 1.0), fallback(&s.color)))
        .collect();
    out.sort_by(|a, b| a.0.total_cmp(&b.0));
    if out.len() < 2 {
        Vec::new()
    } else {
        out
    }
}

/// 图片滤镜参数钳位（非法值回退默认，防 NaN/Infinity 污染渲染）
pub(super) fn clamp_image_fx(
    blur: f32,
    brightness: Option<f32>,
    saturation: Option<f32>,
) -> (f32, f32, f32) {
    let clamp = |val: Option<f32>, def: f32, lo: f32, hi: f32| {
        val.filter(|x| x.is_finite()).unwrap_or(def).clamp(lo, hi)
    };
    (
        clamp(Some(blur), 0.0, 0.0, 40.0),
        clamp(brightness, 1.0, 0.4, 1.6),
        clamp(saturation, 1.0, 0.0, 2.0),
    )
}

/// 生成稳定的图片背景纹理缓存键（量化滤镜参数，避免浮点抖动导致重复解码）
pub(super) fn bg_cache_key(
    path: &Path,
    blur: f32,
    brightness: f32,
    saturation: f32,
    tint: Option<&str>,
) -> String {
    format!(
        "{}|{}|{}|{}|{}",
        path.display(),
        (blur * 10.0).round() as u32,
        (brightness * 100.0).round() as u32,
        (saturation * 100.0).round() as u32,
        tint.unwrap_or("").trim()
    )
}

/// 按当前窗口尺寸推导离屏背景纹理分辨率：尽量接近 1:1，避免 tiny-skia 每帧大倍率放大整窗图像
fn bg_texture_size(window: iced::Size) -> (u32, u32) {
    let w = window.width.max(320.0);
    let h = window.height.max(180.0);
    let scale = (960.0 / w.max(h)).clamp(0.35, 1.0);
    ((w * scale).round() as u32, (h * scale).round() as u32)
}

/// 按指定分辨率合成 Mesh 多光斑 RGBA 纹理（高斯衰减）
fn render_mesh_texture_sized(
    base: Color,
    blobs: &[MeshBlob],
    w: u32,
    h: u32,
) -> iced_image::Handle {
    let (width, height) = (w.max(16), h.max(16));
    let mut pixels = vec![0u8; (width as usize) * (height as usize) * 4];
    let base_rgb = [base.r, base.g, base.b];
    let parsed: Vec<(f32, f32, f32, [f32; 3], f32)> = blobs
        .iter()
        .take(5)
        .filter_map(|b| {
            let (r, g, b_ch, a) = parse_hex_rgba(&b.color)?;
            let x = if b.x.is_finite() {
                b.x.clamp(0.0, 1.0)
            } else {
                0.5
            };
            let y = if b.y.is_finite() {
                b.y.clamp(0.0, 1.0)
            } else {
                0.5
            };
            let radius = if b.radius.is_finite() {
                b.radius.clamp(0.1, 1.5)
            } else {
                0.5
            };
            Some((
                x,
                y,
                radius,
                [r as f32 / 255.0, g as f32 / 255.0, b_ch as f32 / 255.0],
                a,
            ))
        })
        .collect();

    for py in 0..height {
        let ny = (py as f32 + 0.5) / height as f32;
        for px in 0..width {
            let nx = (px as f32 + 0.5) / width as f32;
            let mut rgb = base_rgb;
            for &(bx, by, radius, col, alpha) in &parsed {
                let dx = (nx - bx) / radius;
                let dy = (ny - by) / radius;
                let weight = (-2.2 * (dx * dx + dy * dy)).exp() * alpha;
                for c in 0..3 {
                    rgb[c] = rgb[c] * (1.0 - weight) + col[c] * weight;
                }
            }
            let idx = ((py as usize * width as usize) + px as usize) * 4;
            pixels[idx] = (rgb[0].clamp(0.0, 1.0) * 255.0).round() as u8;
            pixels[idx + 1] = (rgb[1].clamp(0.0, 1.0) * 255.0).round() as u8;
            pixels[idx + 2] = (rgb[2].clamp(0.0, 1.0) * 255.0).round() as u8;
            pixels[idx + 3] = 255;
        }
    }
    iced_image::Handle::from_rgba(width, height, pixels)
}

/// 后台解码并预处理背景图片（长边下采样 <= 1280px + 高斯模糊 + 亮度/饱和度 + 叠色）
pub(super) fn process_bg_image(
    path: &Path,
    blur: f32,
    brightness: f32,
    saturation: f32,
    tint: Option<&str>,
) -> Option<iced_image::Handle> {
    let img = image::open(path).ok()?;
    let mut rgba = img.to_rgba8();
    if rgba.width().max(rgba.height()) > 1280 {
        rgba = image::imageops::thumbnail(&rgba, 1280, 1280);
    }
    let tint_rgba = tint.and_then(parse_hex_rgba);
    for p in rgba.pixels_mut() {
        let mut r = p[0] as f32 / 255.0;
        let mut g = p[1] as f32 / 255.0;
        let mut b = p[2] as f32 / 255.0;
        let luma = 0.2126 * r + 0.7152 * g + 0.0722 * b;
        r = (luma + (r - luma) * saturation) * brightness;
        g = (luma + (g - luma) * saturation) * brightness;
        b = (luma + (b - luma) * saturation) * brightness;
        if let Some((tr, tg, tb, ta)) = tint_rgba {
            let tr = tr as f32 / 255.0;
            let tg = tg as f32 / 255.0;
            let tb = tb as f32 / 255.0;
            r = r * (1.0 - ta) + tr * ta;
            g = g * (1.0 - ta) + tg * ta;
            b = b * (1.0 - ta) + tb * ta;
        }
        p[0] = (r.clamp(0.0, 1.0) * 255.0).round() as u8;
        p[1] = (g.clamp(0.0, 1.0) * 255.0).round() as u8;
        p[2] = (b.clamp(0.0, 1.0) * 255.0).round() as u8;
    }
    if blur > 0.01 {
        rgba = image::imageops::blur(&rgba, blur * 0.4);
    }
    Some(iced_image::Handle::from_rgba(
        rgba.width(),
        rgba.height(),
        rgba.into_raw(),
    ))
}

/// Mesh 纹理缓存键（含全部光斑参数与纹理尺寸，确保不同主题/窗口不复用同一纹理）
fn mesh_cache_key(base_color: Option<&str>, blobs: &[MeshBlob], (w, h): (u32, u32)) -> String {
    let mut key = format!("mesh|{w}x{h}|{}", base_color.unwrap_or(""));
    for b in blobs.iter().take(5) {
        key.push_str(&format!(
            "|{:.3},{:.3},{:.3},{}",
            b.x, b.y, b.radius, b.color
        ));
    }
    key
}

/// 径向渐变纹理缓存键
fn radial_cache_key(stops: &[(f32, Color)], cx: f32, cy: f32, (w, h): (u32, u32)) -> String {
    let mut key = format!("radial|{w}x{h}|{cx:.3}|{cy:.3}");
    for (offset, color) in stops {
        key.push_str(&format!("|{offset:.3}:{color:?}"));
    }
    key
}

/// 按指定分辨率合成径向多色标渐变纹理（iced canvas 无 Radial 原语）
fn render_radial_texture_sized(
    stops: &[(f32, Color)],
    cx: f32,
    cy: f32,
    w: u32,
    h: u32,
) -> iced_image::Handle {
    let (width, height) = (w.max(16), h.max(16));
    let mut pixels = vec![0u8; (width as usize) * (height as usize) * 4];
    let sample = |t: f32| -> Color {
        if stops.is_empty() {
            return Color::TRANSPARENT;
        }
        if t <= stops[0].0 {
            return stops[0].1;
        }
        for pair in stops.windows(2) {
            let (o0, c0) = pair[0];
            let (o1, c1) = pair[1];
            if t <= o1 {
                let k = if (o1 - o0).abs() > f32::EPSILON {
                    ((t - o0) / (o1 - o0)).clamp(0.0, 1.0)
                } else {
                    0.0
                };
                return Color {
                    r: c0.r + (c1.r - c0.r) * k,
                    g: c0.g + (c1.g - c0.g) * k,
                    b: c0.b + (c1.b - c0.b) * k,
                    a: c0.a + (c1.a - c0.a) * k,
                };
            }
        }
        stops[stops.len() - 1].1
    };
    for py in 0..height {
        let ny = (py as f32 + 0.5) / height as f32;
        for px in 0..width {
            let nx = (px as f32 + 0.5) / width as f32;
            let dx = nx - cx;
            let dy = ny - cy;
            let d = (dx * dx + dy * dy).sqrt() / 2.0_f32.sqrt();
            let c = sample(d.clamp(0.0, 1.0));
            let idx = ((py as usize * width as usize) + px as usize) * 4;
            pixels[idx] = (c.r.clamp(0.0, 1.0) * 255.0).round() as u8;
            pixels[idx + 1] = (c.g.clamp(0.0, 1.0) * 255.0).round() as u8;
            pixels[idx + 2] = (c.b.clamp(0.0, 1.0) * 255.0).round() as u8;
            pixels[idx + 3] = (c.a.clamp(0.0, 1.0) * 255.0).round() as u8;
        }
    }
    iced_image::Handle::from_rgba(width, height, pixels)
}

/// 整窗多色标线性渐变背景绘制器
struct GradientBgCanvas {
    stops: Vec<(f32, Color)>,
    angle_deg: f32,
}

impl canvas::Program<Message> for GradientBgCanvas {
    type State = ();

    fn draw(
        &self,
        _state: &Self::State,
        renderer: &Renderer,
        _theme: &Theme,
        bounds: Rectangle,
        _cursor: mouse::Cursor,
    ) -> Vec<Geometry> {
        let mut frame = Frame::new(renderer, bounds.size());
        let rad = (if self.angle_deg.is_finite() {
            self.angle_deg
        } else {
            135.0
        } - 90.0)
            .to_radians();
        let dx = rad.cos();
        let dy = rad.sin();
        let cx = bounds.width * 0.5;
        let cy = bounds.height * 0.5;
        let half = (bounds.width * dx.abs() + bounds.height * dy.abs()) * 0.5;
        let start = Point::new(cx - dx * half, cy - dy * half);
        let end = Point::new(cx + dx * half, cy + dy * half);
        let mut linear = canvas::gradient::Linear::new(start, end);
        for &(offset, color) in &self.stops {
            linear = linear.add_stop(offset, color);
        }
        frame.fill_rectangle(Point::ORIGIN, bounds.size(), Gradient::Linear(linear));
        vec![frame.into_geometry()]
    }
}

impl App {
    /// 当前生效的外观覆写层（动态临时覆写优先于全局静态主题）
    pub(super) fn active_appearance(&self) -> Option<&AppearanceLayer> {
        self.dynamic_appearance_override
            .as_ref()
            .or(self.active_static_theme.as_ref())
    }

    /// 清空主题画廊状态与全部异步缩略图缓存（离开画廊任一路径均须调用）
    pub(super) fn clear_theme_gallery(&mut self) {
        self.theme_gallery_plugin_id = None;
        self.theme_gallery_thumbs.clear();
        self.theme_gallery_filter = ThemeGalleryFilter::All;
    }

    /// 按当前配置与栈顶外观覆写解析色板
    pub(super) fn resolve_current_palette(&self) -> UiPalette {
        UiPalette::resolve_with_appearance(
            &self.state.theme,
            self.system_dark,
            &self.state.accent_color,
            self.active_appearance().map(|l| &l.patch),
        )
    }

    /// 当前实际生效的强调色十六进制值；主题声明 `accent_policy: prefer_theme` 时优先取主题色，
    /// 供设置页主题色选中态、取色器初值与任务栏缩略图按钮共用，避免残留宿主的旧主题色。
    pub(super) fn effective_accent_hex(&self) -> String {
        if let Some(patch) = self.active_appearance().map(|l| &l.patch) {
            if patch.accent_policy.as_deref() == Some("prefer_theme") {
                if let Some(hex) = patch.accent.as_deref() {
                    if crate::services::plugins::parse_hex_rgba(hex).is_some() {
                        return hex.to_string();
                    }
                }
            }
        }
        self.state.accent_color.clone()
    }

    /// 刷新 4 个匿名挂载点的缓存列表（仅在启动、启停、刷新插件时调用，渲染零分配）
    pub(super) fn refresh_mounted_slots(&mut self) {
        self.cached_titlebar_slots = self.mounted_slots(SlotMount::TitlebarAction);
        self.cached_sidebar_slots = self.mounted_slots(SlotMount::SidebarFooter);
        self.cached_track_slots = self.mounted_slots(SlotMount::TrackAction);
        self.cached_lyrics_empty_slots = self.mounted_slots(SlotMount::LyricsEmpty);
        self.cached_lyrics_ctx_slots = self.mounted_slots(SlotMount::LyricsContextMenu);
    }

    /// 按全局唯一 `active_theme` 同步静态外观层，并清理失效的动态临时覆写
    ///
    /// 需要后台预处理的富背景任务暂存于 `pending_bg_task`，由 `App::update` 合并返回，
    /// 避免异步滤镜解码任务因调用点丢弃返回值而永不执行。
    pub(super) fn sync_appearance_layers(&mut self) {
        self.refresh_mounted_slots();
        let enabled = &self.state.plugins.enabled_ids;
        if let Some(dyn_layer) = &self.dynamic_appearance_override {
            let valid = enabled.iter().any(|id| id == &dyn_layer.plugin_id)
                && self
                    .plugin_packs
                    .iter()
                    .any(|p| p.id == dyn_layer.plugin_id);
            if !valid {
                self.dynamic_appearance_override = None;
            }
        }

        let active_ref = self.state.plugins.active_theme.clone();
        let resolved = active_ref.and_then(|aref| {
            if !enabled.iter().any(|id| id == &aref.plugin_id) {
                return None;
            }
            let pack = self.plugin_packs.iter().find(|p| p.id == aref.plugin_id)?;
            let vars = resolve_plugin_config(pack, self.state.plugins.configs.get(&aref.plugin_id));
            let patch =
                pack.resolve_theme_patch_with_vars(&aref.theme_id, self.system_dark, &vars)?;
            Some(AppearanceLayer {
                plugin_id: pack.id.clone(),
                theme_id: aref.theme_id,
                plugin_dir: pack.dir.clone(),
                patch,
                is_dynamic: false,
            })
        });
        // 引用已失效（插件禁用/卸载/主题被移除）时自动清空，便于调用方落盘
        if resolved.is_none() && self.state.plugins.active_theme.is_some() {
            self.state.plugins.active_theme = None;
        }
        self.active_static_theme = resolved;
        let bg_task = self.sync_active_bg_image();
        let font_task = self.sync_theme_font();
        self.apply_effective_font_scale();
        self.pending_bg_task = Some(Task::batch([bg_task, font_task]));
    }

    /// 按用户缩放 + 主题 `font_scale_offset` 应用最终界面字号倍率
    pub(super) fn apply_effective_font_scale(&self) {
        let offset = self
            .active_appearance()
            .map(|l| {
                l.patch
                    .typography
                    .font_scale_offset
                    .unwrap_or(0)
                    .clamp(-5, 5)
            })
            .unwrap_or(0);
        let percent = (self.state.ui_font_scale as i32 + offset * 5).max(80) as u32;
        crate::ui::theme::set_active_font_scale(percent);
    }

    /// 同步主题字体：仅当未选用户字体或 `font_policy == "prefer_theme"` 时采纳；
    /// 捆绑字体后台读取并通过 `iced::font::load` 注册，缓存路径避免重复加载。
    pub(super) fn sync_theme_font(&mut self) -> Task<Message> {
        self.theme_font_gen = self.theme_font_gen.wrapping_add(1);
        let gen = self.theme_font_gen;
        let Some(layer) = self.active_appearance().cloned() else {
            crate::ui::theme::set_active_font(self.state.font_family.as_deref());
            return Task::none();
        };
        let ty = &layer.patch.typography;
        let prefer_theme = ty.font_policy.as_deref() == Some("prefer_theme");
        if self.state.font_family.is_some() && !prefer_theme {
            crate::ui::theme::set_active_font(self.state.font_family.as_deref());
            return Task::none();
        }
        if let Some(ref rel) = ty.font_file {
            if let Some(path) = resolve_safe_plugin_font(&layer.plugin_dir, rel) {
                if self.loaded_theme_fonts.contains(&path) {
                    // 已注册过的字体，直接按文件名族名恢复（若解析不到族名则退化为系统字体族）
                    if let Ok(bytes) = std::fs::read(&path) {
                        if let Some(family) = read_font_family_name(&bytes) {
                            crate::ui::theme::set_active_font(Some(&family));
                            return Task::none();
                        }
                    }
                } else {
                    let path_for_task = path.clone();
                    let path_for_msg = path.clone();
                    return Task::perform(
                        async move {
                            tokio::task::spawn_blocking(move || {
                                std::fs::read(&path_for_task).ok().and_then(|bytes| {
                                    read_font_family_name(&bytes).map(|family| (bytes, family))
                                })
                            })
                            .await
                            .ok()
                            .flatten()
                        },
                        move |res| {
                            if let Some((bytes, family)) = res {
                                let _ = iced::font::load(bytes);
                                Message::ThemeFontLoaded(gen, path_for_msg.clone(), family)
                            } else {
                                Message::Noop
                            }
                        },
                    );
                }
            }
        }
        crate::ui::theme::set_active_font(
            ty.font_family
                .as_deref()
                .or(self.state.font_family.as_deref()),
        );
        Task::none()
    }

    /// 同步当前外观的背景纹理（Mesh / 径向渐变离屏合成，图片滤镜后台预处理）
    pub(super) fn sync_active_bg_image(&mut self) -> Task<Message> {
        self.bg_load_gen = self.bg_load_gen.wrapping_add(1);
        let gen = self.bg_load_gen;
        self.active_bg_image = None;
        self.active_bg_textures.clear();
        let Some(layer) = self.active_appearance().cloned() else {
            return Task::none();
        };
        let fallback = self.palette.bg_primary;
        let to_color = |hex: &str| {
            parse_hex_rgba(hex)
                .map(|(r, g, b, a)| Color::from_rgba8(r, g, b, a))
                .unwrap_or(fallback)
        };
        let tex_size = bg_texture_size(self.window_size);
        let mut tasks = Vec::new();
        for bg in layer.patch.effective_background_layers().iter().take(3) {
            match bg {
                AppearanceBackground::Solid { .. } => {}
                AppearanceBackground::Gradient {
                    stops,
                    from,
                    to,
                    via,
                    cx,
                    cy,
                    kind,
                    ..
                } if kind
                    .as_deref()
                    .is_some_and(|k| k.eq_ignore_ascii_case("radial")) =>
                {
                    let mut resolved = clamp_gradient_stops(stops, to_color);
                    if resolved.is_empty() {
                        let a = from.as_deref().or(via.as_deref()).map(to_color);
                        let b = to.as_deref().map(to_color);
                        if let (Some(a), Some(b)) = (a, b) {
                            resolved = vec![(0.0, a), (1.0, b)];
                        }
                    }
                    if !resolved.is_empty() {
                        let x = cx.filter(|v| v.is_finite()).unwrap_or(0.5).clamp(0.0, 1.0);
                        let y = cy.filter(|v| v.is_finite()).unwrap_or(0.5).clamp(0.0, 1.0);
                        self.active_bg_textures.insert(
                            radial_cache_key(&resolved, x, y, tex_size),
                            render_radial_texture_sized(&resolved, x, y, tex_size.0, tex_size.1),
                        );
                    }
                }
                AppearanceBackground::Gradient { .. } => {}
                AppearanceBackground::Mesh { base_color, blobs } => {
                    let base = base_color.as_deref().map(to_color).unwrap_or(fallback);
                    self.active_bg_textures.insert(
                        mesh_cache_key(base_color.as_deref(), blobs, tex_size),
                        render_mesh_texture_sized(base, blobs, tex_size.0, tex_size.1),
                    );
                }
                AppearanceBackground::Image {
                    image,
                    blur,
                    brightness,
                    saturation,
                    tint,
                    ..
                } => {
                    let Some(path) = resolve_safe_plugin_image(&layer.plugin_dir, image) else {
                        continue;
                    };
                    let (blur, brightness, saturation) =
                        clamp_image_fx(*blur, *brightness, *saturation);
                    let needs_fx = blur > 0.01
                        || (brightness - 1.0).abs() > 0.001
                        || (saturation - 1.0).abs() > 0.001
                        || tint.is_some();
                    if needs_fx {
                        let key =
                            bg_cache_key(&path, blur, brightness, saturation, tint.as_deref());
                        if !self.active_bg_textures.contains_key(&key) {
                            let key_for_task = key.clone();
                            let tint_owned = tint.clone();
                            tasks.push(Task::perform(
                                async move {
                                    tokio::task::spawn_blocking(move || {
                                        process_bg_image(
                                            &path,
                                            blur,
                                            brightness,
                                            saturation,
                                            tint_owned.as_deref(),
                                        )
                                    })
                                    .await
                                    .ok()
                                    .flatten()
                                },
                                move |handle| {
                                    Message::AppearanceBgReady(gen, key_for_task.clone(), handle)
                                },
                            ));
                        }
                    } else {
                        self.active_bg_image =
                            Some((path.clone(), iced_image::Handle::from_path(path)));
                    }
                }
            }
        }
        Task::batch(tasks)
    }

    /// 渲染当前外观覆写的底层整窗背景（最多 3 层叠加；无外观覆写时返回 None，零额外层级）
    pub(super) fn render_appearance_background(&self) -> Option<Element<'_, Message>> {
        let layer = self.active_appearance()?;
        let fallback = self.palette.bg_primary;
        let to_color = |hex: &str| {
            parse_hex_rgba(hex)
                .map(|(r, g, b, a)| Color::from_rgba8(r, g, b, a))
                .unwrap_or(fallback)
        };
        let tex_size = bg_texture_size(self.window_size);
        let mut elements: Vec<Element<'_, Message>> = Vec::new();
        for bg in layer.patch.effective_background_layers().iter().take(3) {
            let el: Option<Element<'_, Message>> = match bg {
                AppearanceBackground::Solid { color } => {
                    let c = to_color(color);
                    Some(
                        container(Space::new(Length::Fill, Length::Fill))
                            .width(Length::Fill)
                            .height(Length::Fill)
                            .style(move |_theme: &Theme| container::Style {
                                background: Some(Background::Color(c)),
                                ..Default::default()
                            })
                            .into(),
                    )
                }
                AppearanceBackground::Gradient {
                    stops,
                    from,
                    to,
                    via,
                    angle,
                    kind,
                    cx,
                    cy,
                } => {
                    let mut resolved = clamp_gradient_stops(stops, to_color);
                    if resolved.is_empty() {
                        let a = from.as_deref().or(via.as_deref()).map(to_color);
                        let b = to.as_deref().map(to_color);
                        if let (Some(a), Some(b)) = (a, b) {
                            resolved = vec![(0.0, a), (1.0, b)];
                        }
                    }
                    if resolved.is_empty() {
                        None
                    } else if kind
                        .as_deref()
                        .is_some_and(|k| k.eq_ignore_ascii_case("radial"))
                    {
                        let x = cx.filter(|v| v.is_finite()).unwrap_or(0.5).clamp(0.0, 1.0);
                        let y = cy.filter(|v| v.is_finite()).unwrap_or(0.5).clamp(0.0, 1.0);
                        self.active_bg_textures
                            .get(&radial_cache_key(&resolved, x, y, tex_size))
                            .map(|h| {
                                iced_image::Image::new(h.clone())
                                    .width(Length::Fill)
                                    .height(Length::Fill)
                                    .content_fit(ContentFit::Fill)
                                    .into()
                            })
                    } else {
                        Some(
                            Canvas::new(GradientBgCanvas {
                                stops: resolved,
                                angle_deg: *angle,
                            })
                            .width(Length::Fill)
                            .height(Length::Fill)
                            .into(),
                        )
                    }
                }
                AppearanceBackground::Mesh { base_color, blobs } => self
                    .active_bg_textures
                    .get(&mesh_cache_key(base_color.as_deref(), blobs, tex_size))
                    .map(|h| {
                        iced_image::Image::new(h.clone())
                            .width(Length::Fill)
                            .height(Length::Fill)
                            .content_fit(ContentFit::Fill)
                            .into()
                    }),
                AppearanceBackground::Image {
                    image,
                    fit,
                    opacity,
                    scrim,
                    blur,
                    brightness,
                    saturation,
                    tint,
                } => {
                    let handle = {
                        let (blur, brightness, saturation) =
                            clamp_image_fx(*blur, *brightness, *saturation);
                        let needs_fx = blur > 0.01
                            || (brightness - 1.0).abs() > 0.001
                            || (saturation - 1.0).abs() > 0.001
                            || tint.is_some();
                        if needs_fx {
                            let path = resolve_safe_plugin_image(&layer.plugin_dir, image)?;
                            let key =
                                bg_cache_key(&path, blur, brightness, saturation, tint.as_deref());
                            self.active_bg_textures
                                .get(&key)
                                .or_else(|| self.active_bg_image.as_ref().map(|(_, h)| h))?
                        } else {
                            &self.active_bg_image.as_ref()?.1
                        }
                    };
                    let content_fit = match fit.as_str() {
                        "contain" => ContentFit::Contain,
                        "fill" => ContentFit::Fill,
                        _ => ContentFit::Cover,
                    };
                    let img = iced_image::Image::new(handle.clone())
                        .width(Length::Fill)
                        .height(Length::Fill)
                        .content_fit(content_fit)
                        .opacity(if opacity.is_finite() {
                            opacity.clamp(0.05, 1.0)
                        } else {
                            1.0
                        });
                    if let Some(scrim_hex) = scrim.as_deref() {
                        let scrim_col = to_color(scrim_hex);
                        let overlay = container(Space::new(Length::Fill, Length::Fill))
                            .width(Length::Fill)
                            .height(Length::Fill)
                            .style(move |_theme: &Theme| container::Style {
                                background: Some(Background::Color(scrim_col)),
                                ..Default::default()
                            });
                        Some(stack![img, overlay].into())
                    } else {
                        Some(img.into())
                    }
                }
            };
            if let Some(el) = el {
                elements.push(el);
            }
        }
        match elements.len() {
            0 => None,
            1 => elements.pop(),
            _ => {
                let mut iter = elements.into_iter();
                let first = iter.next()?;
                let second = iter.next()?;
                let mut s = stack![first, second];
                for el in iter {
                    s = s.push(el);
                }
                Some(s.width(Length::Fill).height(Length::Fill).into())
            }
        }
    }

    /// 刷新缓存色板、三语文案、插件槽位文案、托盘菜单与任务栏缩略图按钮
    pub fn refresh_visuals(&mut self) {
        self.apply_effective_font_scale();
        self.palette = self.resolve_current_palette();
        self.cached_iced_theme = self.palette.to_iced_theme();
        self.texts = texts(resolve_language(&self.state.language));
        self.rebuild_filtered_fonts_cache();
        self.refresh_mounted_slots();
        self.sync_tray_and_taskbar(true);
    }

    /// 按 `enabled_ids` 顺序返回指定匿名挂载点的全部已启用插件入口
    pub(super) fn mounted_slots(&self, mount: SlotMount) -> Vec<MountedSlotItem> {
        let lang = resolve_language(&self.state.language).code();
        let mut out = Vec::new();
        for eid in &self.state.plugins.enabled_ids {
            if let Some(pack) = self.plugin_packs.iter().find(|p| &p.id == eid) {
                if !pack.has_command() {
                    continue;
                }
                for slot in &pack.manifest.slots {
                    if slot.mount == mount {
                        out.push(MountedSlotItem {
                            plugin_id: pack.id.clone(),
                            slot_id: slot.id.clone(),
                            label: slot.label.resolve(lang).to_string(),
                            tooltip: slot
                                .tooltip
                                .as_ref()
                                .map(|tt| tt.resolve(lang).to_string())
                                .filter(|s| !s.trim().is_empty()),
                            icon: slot.icon.clone(),
                        });
                    }
                }
            }
        }
        out
    }

    /// 构造注入给插件的通用只读宿主上下文快照
    pub(super) fn build_plugin_context(
        &self,
        plugin: &PluginPack,
        target_track_id: Option<&str>,
    ) -> PluginHostContext {
        let to_ctx = |tr: &crate::models::Track| PluginTrackContext {
            id: tr.id.clone(),
            title: tr.title.clone(),
            path: tr.path.clone(),
            duration: tr.duration,
        };
        let current_track = self.state.current_track().map(to_ctx);
        let target_track = target_track_id
            .and_then(|tid| self.state.tracks.iter().find(|t| t.id == tid))
            .map(to_ctx);

        let lang_code = match resolve_language(&self.state.language) {
            crate::i18n::ResolvedLang::Zh => "zh",
            crate::i18n::ResolvedLang::En => "en",
            crate::i18n::ResolvedLang::Ru => "ru",
        };
        PluginHostContext {
            language: lang_code.to_string(),
            is_dark: self.palette.is_dark,
            accent_color: self.state.accent_color.clone(),
            is_playing: self.state.is_playing,
            position_secs: self.state.position,
            has_lyrics: !self.state.current_lyrics.is_empty(),
            current_track,
            target_track,
            watched_folders: self.state.watched_folders.clone(),
            lyric_folders: self.state.lyric_folders.clone(),
            plugin_dir: plugin.dir.to_string_lossy().to_string(),
            cache_dir: plugins::ensure_plugin_cache_dir(&plugin.id)
                .or_else(|_| plugins::plugin_cache_dir(&plugin.id))
                .map(|p| p.to_string_lossy().to_string())
                .unwrap_or_default(),
        }
    }

    /// 取消当前进行中的前台插件子进程并使其会话令牌失效
    pub(super) fn cancel_active_plugin_request(&mut self) {
        let had_active = self.active_plugin_request_id.take().is_some();
        if let Some(handle) = self.active_plugin_abort.take() {
            handle.abort();
        }
        if let Some(ref mut modal) = self.plugin_modal {
            modal.busy = false;
            modal.progress = None;
            modal.progress_msg = None;
        }
        self.search_action_in_flight = None;
        self.pending_download_busy = None;
        if had_active {
            self.restore_pending_replace_resume();
        }
    }

    /// 恢复因正式下载前释放文件占用而暂停的原缓存曲目播放
    pub(super) fn restore_pending_replace_resume(&mut self) {
        let Some(resume) = self.pending_replace_resume.take() else {
            return;
        };
        // 仅在当前曲目仍是该缓存曲且音频引擎未被用户其他操作重新占用时恢复
        let current_is_cache = self
            .state
            .current_track()
            .is_some_and(|t| t.path.eq_ignore_ascii_case(&resume.cache_path));
        if !current_is_cache || self.audio.has_active_track() {
            return;
        }
        self.state.position = resume.position.max(0.0);
        self.state.is_playing = false;
        self.state.needs_resume = true;
        if !resume.was_playing {
            return;
        }
        match self
            .audio
            .load_and_play(&resume.cache_path, self.state.position, self.state.volume)
        {
            Ok(_) => {
                self.state.is_playing = true;
                self.state.needs_resume = false;
            }
            Err(err) => {
                self.show_toast(format!("恢复播放失败: {err}"), "error");
            }
        }
    }

    /// 显示底部自动消失 Toast（3.5 秒）
    pub(super) fn show_toast(&mut self, message: String, level: &str) {
        self.plugin_toast = Some(PluginToast {
            message,
            level: level.to_string(),
            expires_at: Instant::now() + Duration::from_millis(3500),
        });
    }

    /// 从通用弹窗 Schema 初始化表单键值并记录首个可输入字段 key
    pub(super) fn init_modal_form(
        schema: &PluginModalSchema,
    ) -> (HashMap<String, String>, Option<String>) {
        let mut form = HashMap::new();
        let mut first_input: Option<String> = None;
        for node in &schema.body {
            match node {
                UiNode::SearchBar { key, value, .. } | UiNode::Input { key, value, .. } => {
                    form.insert(key.clone(), value.clone());
                    if first_input.is_none() {
                        first_input = Some(key.clone());
                    }
                }
                UiNode::Chips { key, value, .. } | UiNode::Select { key, value, .. } => {
                    form.insert(key.clone(), value.clone());
                }
                _ => {}
            }
        }
        (form, first_input)
    }

    /// 发起一次前台交互插件调用（`slot_click` / `ui_action`），支持实时进度流与取消
    pub(super) fn dispatch_plugin_interactive(
        &mut self,
        plugin_id: &str,
        event: &str,
        payload: serde_json::Value,
        target_track_id: Option<&str>,
    ) {
        // 除在线搜索面板自身的请求外，任何新的前台插件交互都视为离开在线面板
        if !matches!(event, "online_search" | "search_action") {
            self.close_online_search();
        }
        let Some(pack) = self
            .plugin_packs
            .iter()
            .find(|p| p.id == plugin_id)
            .cloned()
        else {
            return;
        };
        if !pack.has_command() {
            return;
        }
        self.cancel_active_plugin_request();
        self.plugin_request_seq = self.plugin_request_seq.wrapping_add(1).max(1);
        let req_id = self.plugin_request_seq;
        self.active_plugin_request_id = Some(req_id);

        if let Some(ref mut modal) = self.plugin_modal {
            if modal.plugin_id == plugin_id {
                modal.busy = true;
                modal.progress = None;
                modal.progress_msg = None;
                modal.error = None;
            }
        }

        let config = resolve_plugin_config(&pack, self.state.plugins.configs.get(&pack.id));
        let context = self.build_plugin_context(&pack, target_track_id);
        let request = PluginRequest {
            api_version: PLUGIN_API_VERSION,
            event: event.to_string(),
            payload,
            config,
            context,
        };
        let tx = self.plugin_stream_tx.clone();
        let join_handle = tokio::spawn(plugins::invoke_plugin_streaming(req_id, pack, request, tx));
        self.active_plugin_abort = Some(join_handle.abort_handle());
    }

    /// 当前在线搜索提供者（已启用 + online_search==true + 可执行命令，按扫描顺序取第一个）
    pub(super) fn online_search_provider(&self) -> Option<&PluginPack> {
        plugins::select_online_search_provider(&self.plugin_packs, &self.state.plugins.enabled_ids)
    }

    /// 当前已启用且可执行的指定插件包
    pub(super) fn runnable_plugin_pack(&self, plugin_id: &str) -> Option<&PluginPack> {
        if !self
            .state
            .plugins
            .enabled_ids
            .iter()
            .any(|id| id == plugin_id)
        {
            return None;
        }
        self.plugin_packs
            .iter()
            .find(|p| p.id == plugin_id && p.has_command())
    }

    /// 关闭在线搜索面板：停止该提供者的应用内试听，并取消进行中的搜索/动作请求。
    /// 面板仅在内存中，不涉及 state.json。
    pub(super) fn close_online_search(&mut self) {
        let was_busy = self.online_search.as_ref().is_some_and(|p| p.is_busy());
        if let Some(panel) = self.online_search.take() {
            self.stop_preview_for_plugin(&panel.plugin_id);
        }
        self.hovered_online_item = None;
        self.last_online_click = None;
        if was_busy {
            self.cancel_active_plugin_request();
        }
    }

    /// 触发一次在线搜索：立刻进入加载态并派发 `online_search`（无 provider/空词/弹窗打开/请求进行中时忽略）
    pub(super) fn trigger_online_search(&mut self) {
        if self.plugin_modal.is_some() {
            return;
        }
        if self.search_action_in_flight.is_some() {
            return;
        }
        if self.online_search.as_ref().is_some_and(|p| p.is_busy()) {
            return;
        }
        let Some(plugin_id) = self.online_search_provider().map(|p| p.id.clone()) else {
            return;
        };
        let query = self.state.search_query.trim().to_string();
        if query.is_empty() {
            return;
        }
        // 新搜索开始前停止当前应用内试听
        self.stop_preview_audio();
        self.hovered_online_item = None;
        self.last_online_click = None;
        self.search_action_in_flight = None;
        self.online_search = Some(OnlineSearchRuntime::new(plugin_id.clone(), query.clone()));
        self.dispatch_plugin_interactive(
            &plugin_id,
            "online_search",
            serde_json::json!({ "query": query }),
            None,
        );
    }

    /// 派发联网结果行的 role 动作（`cache`：双击缓存入库；`download`：点击图标直接正式下载）
    pub(super) fn dispatch_online_row_action(&mut self, item_id: &str, role: &str) -> bool {
        if self.search_action_in_flight.is_some()
            || self.pending_download_busy.is_some()
            || self.plugin_modal.is_some()
        {
            return false;
        }
        let kind = match role.to_ascii_lowercase().as_str() {
            "cache" => SearchActionKind::Cache,
            "download" => SearchActionKind::DirectDownload,
            _ => return false,
        };
        let Some(panel) = self.online_search.as_ref() else {
            return false;
        };
        if panel.is_busy() {
            return false;
        }
        let plugin_id = panel.plugin_id.clone();
        if self.runnable_plugin_pack(&plugin_id).is_none() {
            return false;
        }
        let Some(action_id) = panel.action_id_for_item_role(item_id, &role.to_ascii_lowercase())
        else {
            self.show_toast("插件未提供该操作".to_string(), "error");
            return false;
        };
        let query = panel.query.clone();
        let state = panel.state.clone();
        let download_action_id = if kind == SearchActionKind::Cache {
            panel.download_action_id_for_item(item_id)
        } else {
            Some(action_id.clone())
        };
        let Some(panel) = self.online_search.as_mut() else {
            return false;
        };
        if !panel.begin_action() {
            return false;
        }
        let ctx = SearchActionContext {
            plugin_id: plugin_id.clone(),
            action_id: action_id.clone(),
            item_id: Some(item_id.to_string()),
            query: query.clone(),
            state: state.clone(),
            kind,
            download_action_id,
            cache_path: None,
            track_id: None,
        };
        let payload = serde_json::json!({
            "action_id": action_id,
            "item_id": item_id,
            "query": query,
            "state": state,
        });
        self.dispatch_plugin_interactive(&plugin_id, "search_action", payload, None);
        if self.active_plugin_request_id.is_none() {
            if let Some(panel) = self.online_search.as_mut() {
                panel.end_action();
            }
            return false;
        }
        self.search_action_in_flight = Some(ctx);
        true
    }

    /// 派发已缓存曲目（pending）的正式下载：回传 role=download 动作与 cache_path
    pub(super) fn dispatch_pending_download_action(&mut self, track_id: &str) -> bool {
        if self.plugin_modal.is_some()
            || self.active_plugin_request_id.is_some()
            || self.search_action_in_flight.is_some()
        {
            return false;
        }
        let Some(meta) = self.state.pending_downloads.get(track_id).cloned() else {
            return false;
        };
        let Some(track) = self.state.tracks.iter().find(|t| t.id == track_id).cloned() else {
            return false;
        };
        if meta.download_action_id.trim().is_empty() || meta.item_id.trim().is_empty() {
            return false;
        }
        if self.runnable_plugin_pack(&meta.plugin_id).is_none() {
            return false;
        }
        let cache_path = track.path.clone();
        // 若正在占用缓存文件（播放中或已加载暂停），先释放文件占用并在失败时恢复原播放
        let current_is_cache = self
            .state
            .current_track()
            .is_some_and(|t| t.path.eq_ignore_ascii_case(&cache_path));
        if current_is_cache && self.audio.has_active_track() {
            let position = self
                .audio
                .current_position()
                .unwrap_or(self.state.position)
                .max(0.0);
            let was_playing = self.state.is_playing;
            self.audio.stop();
            self.state.is_playing = false;
            self.state.position = position;
            self.state.needs_resume = true;
            self.pending_replace_resume = Some(PendingReplaceResume {
                cache_path: cache_path.clone(),
                position,
                was_playing,
            });
        }
        let payload = serde_json::json!({
            "action_id": meta.download_action_id,
            "item_id": meta.item_id,
            "query": meta.query,
            "state": meta.state,
            "cache_path": cache_path,
        });
        self.dispatch_plugin_interactive(&meta.plugin_id, "search_action", payload, None);
        if self.active_plugin_request_id.is_none() {
            self.restore_pending_replace_resume();
            return false;
        }
        self.pending_download_busy = Some(track_id.to_string());
        self.search_action_in_flight = Some(SearchActionContext {
            plugin_id: meta.plugin_id.clone(),
            action_id: meta.download_action_id.clone(),
            item_id: Some(meta.item_id.clone()),
            query: meta.query.clone(),
            state: meta.state.clone(),
            kind: SearchActionKind::PendingDownload,
            download_action_id: None,
            cache_path: Some(cache_path),
            track_id: Some(track_id.to_string()),
        });
        true
    }

    /// 派发一次后台事件钩子（播放事件钩子支持取消旧进程以防切歌丢事件，全局并发上限 <= 4）
    pub(super) fn dispatch_plugin_hook(&mut self, plugin_id: &str, hook: PluginHook) {
        let Some(pack) = self
            .plugin_packs
            .iter()
            .find(|p| p.id == plugin_id)
            .cloned()
        else {
            return;
        };
        if !pack.has_hook(hook) {
            return;
        }
        let key = (plugin_id.to_string(), hook);
        let replaceable = matches!(
            hook,
            PluginHook::OnTrackChange | PluginHook::OnPlayStateChange
        );
        if let Some((_, old_abort)) = self.running_hooks.get(&key) {
            if replaceable {
                old_abort.abort();
                self.running_hooks.remove(&key);
            } else {
                return;
            }
        }
        if self.running_hooks.len() >= 4 {
            return;
        }
        self.hook_request_seq = self.hook_request_seq.wrapping_add(1).max(1);
        let seq = self.hook_request_seq;
        let config = resolve_plugin_config(&pack, self.state.plugins.configs.get(&pack.id));
        let context = self.build_plugin_context(&pack, None);
        let request = PluginRequest {
            api_version: PLUGIN_API_VERSION,
            event: "hook".to_string(),
            payload: serde_json::json!({ "name": hook.as_str() }),
            config,
            context,
        };
        let tx = self.plugin_stream_tx.clone();
        let join = tokio::spawn(plugins::invoke_plugin_hook_streaming(
            seq, pack, hook, request, tx,
        ));
        self.running_hooks.insert(key, (seq, join.abort_handle()));
    }

    /// 执行插件返回的受控宿主指令列表（逐条校验权限与安全边界），返回 UI Task 与附加执行结果
    pub(super) fn apply_host_effects(
        &mut self,
        plugin_id: &str,
        effects: Vec<HostEffect>,
        action: Option<&SearchActionContext>,
    ) -> (Task<Message>, HostEffectsOutcome) {
        let Some(pack) = self
            .plugin_packs
            .iter()
            .find(|p| p.id == plugin_id)
            .cloned()
        else {
            return (Task::none(), HostEffectsOutcome::default());
        };

        let mut tasks: Vec<Task<Message>> = Vec::new();
        let mut outcome = HostEffectsOutcome::default();
        for eff in effects {
            if let Err(err) = pack.check_effect_permission(&eff) {
                self.show_toast(err.clone(), "error");
                outcome.import_error = Some(err);
                continue;
            }
            match eff {
                HostEffect::UiOpenModal { modal } => {
                    let schema = *modal;
                    // 打开任何插件弹窗时关闭在线结果面板并停止其试听，避免与弹窗争抢前台请求
                    self.close_online_search();
                    // 被替换的旧弹窗若属于其他插件且发起了试听，关闭旧弹窗语义上应停止其试听
                    if let Some(old_pid) = self.plugin_modal.as_ref().map(|m| m.plugin_id.clone()) {
                        if old_pid != plugin_id {
                            self.stop_preview_for_plugin(&old_pid);
                        }
                    }
                    let (form, active_input_key) = Self::init_modal_form(&schema);
                    self.plugin_modal = Some(PluginModalRuntime {
                        plugin_id: plugin_id.to_string(),
                        schema,
                        form,
                        active_input_key,
                        busy: false,
                        progress: None,
                        progress_msg: None,
                        error: None,
                    });
                }
                HostEffect::UiUpdateModal { modal } => {
                    let schema = *modal;
                    if let Some(ref mut cur) = self.plugin_modal {
                        if cur.plugin_id == plugin_id {
                            let (mut next_form, next_first) = Self::init_modal_form(&schema);
                            // 保留用户已填写且新 Schema 中仍存在的表单值（除非新值非空覆写）
                            for (k, old_v) in &cur.form {
                                if let Some(slot) = next_form.get_mut(k) {
                                    if slot.is_empty() && !old_v.is_empty() {
                                        *slot = old_v.clone();
                                    }
                                }
                            }
                            cur.schema = schema;
                            cur.form = next_form;
                            if cur.active_input_key.is_none() {
                                cur.active_input_key = next_first;
                            }
                            cur.busy = false;
                            cur.progress = None;
                            cur.progress_msg = None;
                            cur.error = None;
                        }
                    }
                }
                HostEffect::UiCloseModal => {
                    if self
                        .plugin_modal
                        .as_ref()
                        .is_some_and(|m| m.plugin_id == plugin_id)
                    {
                        self.stop_preview_for_plugin(plugin_id);
                        self.cancel_active_plugin_request();
                        self.plugin_modal = None;
                    }
                }
                HostEffect::UiToast { message, level } => {
                    self.show_toast(message, level.as_deref().unwrap_or("info"));
                    outcome.toast_shown = true;
                }
                HostEffect::AppearanceApply { patch } => {
                    self.dynamic_appearance_override = Some(AppearanceLayer {
                        plugin_id: plugin_id.to_string(),
                        theme_id: String::new(),
                        plugin_dir: pack.dir.clone(),
                        patch: *patch,
                        is_dynamic: true,
                    });
                    let bg_task = self.sync_active_bg_image();
                    tasks.push(bg_task);
                    self.refresh_visuals();
                    self.push_desktop_lyrics_snapshot();
                }
                HostEffect::AppearanceReset => {
                    if self
                        .dynamic_appearance_override
                        .as_ref()
                        .is_some_and(|l| l.plugin_id == plugin_id)
                    {
                        self.dynamic_appearance_override = None;
                    }
                    let bg_task = self.sync_active_bg_image();
                    tasks.push(bg_task);
                    self.refresh_visuals();
                    self.push_desktop_lyrics_snapshot();
                }
                HostEffect::AppearanceSelectTheme { theme_id } => {
                    // 严格校验 theme_id 属于发送方插件自有主题，禁止跨插件切换
                    if pack.find_theme(&theme_id).is_none() {
                        self.show_toast(
                            format!("主题不存在或不属于插件「{}」：{theme_id}", pack.id),
                            "error",
                        );
                        continue;
                    }
                    self.dynamic_appearance_override = None;
                    self.state.plugins.active_theme = Some(crate::models::ActiveThemeRef {
                        plugin_id: plugin_id.to_string(),
                        theme_id,
                    });
                    self.sync_appearance_layers();
                    if let Some(bg_task) = self.pending_bg_task.take() {
                        tasks.push(bg_task);
                    }
                    self.refresh_visuals();
                    self.push_desktop_lyrics_snapshot();
                    storage::save_state_async(self.state.to_persisted());
                }
                HostEffect::LibraryImportFile {
                    file_path,
                    auto_play,
                    reveal,
                    pending_download,
                    source_item_id,
                    replaces_path,
                } => {
                    self.apply_library_import_effect(
                        plugin_id,
                        &pack,
                        file_path,
                        auto_play,
                        reveal,
                        pending_download,
                        source_item_id,
                        replaces_path,
                        action,
                        &mut tasks,
                        &mut outcome,
                    );
                }
                HostEffect::LyricsSave { track_id, lrc } => {
                    if let Err(e) = validate_lyric_content(&lrc) {
                        self.show_toast(e, "error");
                        continue;
                    }
                    let target_path = match track_id.as_deref() {
                        Some(tid) => self
                            .state
                            .tracks
                            .iter()
                            .find(|t| t.id == tid)
                            .map(|t| t.path.clone()),
                        None => self.state.current_track().map(|t| t.path.clone()),
                    };
                    let Some(audio_path) = target_path else {
                        self.show_toast("未找到目标曲目，无法写入歌词".to_string(), "error");
                        continue;
                    };
                    let lrc_path = to_lrc_path(&audio_path);
                    let mut saved_alt_path: Option<String> = None;
                    let write_res = std::fs::write(&lrc_path, lrc.as_bytes()).or_else(|_| {
                        if let Some(first_dir) = self.state.lyric_folders.first() {
                            let fname = format!("{}.lrc", lyric_base_name(&audio_path));
                            let alt = PathBuf::from(first_dir).join(fname);
                            let res = std::fs::write(&alt, lrc.as_bytes());
                            if res.is_ok() {
                                saved_alt_path = Some(alt.to_string_lossy().to_string());
                            }
                            res
                        } else {
                            Err(std::io::Error::new(
                                std::io::ErrorKind::PermissionDenied,
                                "无法写入歌词文件",
                            ))
                        }
                    });
                    match write_res {
                        Ok(()) => {
                            if let Some(alt_str) = saved_alt_path {
                                self.state
                                    .lyric_index
                                    .insert(lyric_base_name(&audio_path), alt_str);
                            }
                            self.state.lyric_index_dirty = true;
                            if self
                                .state
                                .current_track()
                                .is_some_and(|cur| cur.path == audio_path)
                            {
                                self.load_lyrics_for_path(&audio_path);
                                self.push_desktop_lyrics_snapshot();
                            }
                        }
                        Err(e) => self.show_toast(format!("保存歌词失败: {e}"), "error"),
                    }
                }
                HostEffect::PlayerPlayTrack { track_id } => {
                    if let Some(idx) = self.state.tracks.iter().position(|t| t.id == track_id) {
                        self.play_track_at(idx, false, false);
                    }
                }
                HostEffect::PlayerPause => {
                    if self.state.is_playing {
                        self.toggle_play_pause();
                    }
                }
                HostEffect::PlayerToggle => {
                    self.toggle_play_pause();
                }
                HostEffect::PlayerNext => {
                    if let Some(idx) = self.state.resolve_next_track() {
                        self.play_track_at(idx, true, true);
                    }
                }
                HostEffect::PlayerPrev => {
                    if let Some(idx) = self.state.resolve_prev_track() {
                        self.play_track_at(idx, false, true);
                    }
                }
                HostEffect::PlayerPreviewFile { file_path } => {
                    // 新的试听请求到达即停止当前试听（无论新路径是否通过校验）
                    self.stop_preview_audio();
                    let user_cfg = self.state.plugins.configs.get(&pack.id);
                    let empty_cfg = HashMap::new();
                    let roots = pack.allowed_import_roots(
                        user_cfg.unwrap_or(&empty_cfg),
                        &self.state.watched_folders,
                    );
                    match validate_import_audio_path(&file_path, &roots) {
                        Ok(safe_path) => {
                            let safe_str = safe_path.to_string_lossy().to_string();
                            // 按现有暂停逻辑暂停主播放（保留主曲目与进度）
                            self.pause_main_playback();
                            let volume = self.state.volume;
                            match self.preview_audio.load_and_play(&safe_str, 0.0, volume) {
                                Ok(_) => {
                                    self.preview_plugin_id = Some(plugin_id.to_string());
                                }
                                Err(err) => {
                                    self.preview_audio.stop();
                                    self.preview_plugin_id = None;
                                    self.show_toast(format!("试听失败: {err}"), "error");
                                }
                            }
                        }
                        Err(err) => self.show_toast(err, "error"),
                    }
                }
                HostEffect::PlayerPreviewStop => {
                    self.stop_preview_audio();
                }
                HostEffect::SearchResults {
                    query,
                    items,
                    state,
                    status,
                    status_level,
                    empty_text,
                    actions,
                } => {
                    // 查询回显仅作兼容字段，宿主以当前面板记录的 query 为准
                    let _ = query;
                    // 仅更新属于当前面板提供者的结果；旧请求/无面板时静默忽略
                    if let Some(ref mut panel) = self.online_search {
                        if panel.plugin_id == plugin_id {
                            panel.apply_results(
                                items,
                                state,
                                status,
                                status_level,
                                empty_text,
                                actions,
                            );
                        }
                    }
                }
            }
        }
        // 新建 pending 曲目时，以其所属插件最近一次 search.results 的 state/query 为准落盘
        if outcome.pending_created {
            if let Some(tid) = outcome.imported_track_id.clone() {
                if let Some(panel) = self
                    .online_search
                    .as_ref()
                    .filter(|p| p.plugin_id == plugin_id)
                {
                    let panel_state = panel.state.clone();
                    let panel_query = panel.query.clone();
                    if let Some(pending) = self.state.pending_downloads.get_mut(&tid) {
                        pending.state = panel_state;
                        pending.query = panel_query;
                        storage::save_state_async(self.state.to_persisted());
                    }
                }
            }
        }
        // 成功导入/迁移后从联网结果移除来源条目（兼容插件同批 search.results 再次带回该条目）
        if let Some(source_id) = outcome.source_item_removed.clone() {
            self.remove_online_search_source_item(plugin_id, &source_id);
        }
        if outcome.imported_track_id.is_some() {
            self.rebuild_list_cache();
        }
        // 宿主侧导入错误（如路径/权限校验失败）最终再提示一次，避免被同批插件成功 toast 覆盖
        if action.is_some() {
            if let Some(err) = outcome.import_error.clone() {
                self.show_toast(err, "error");
            }
        }
        let task = if tasks.is_empty() {
            Task::none()
        } else {
            Task::batch(tasks)
        };
        (task, outcome)
    }

    /// 处理 `library.import_file` 的三种新流程与旧插件兼容流程
    #[allow(clippy::too_many_arguments)]
    fn apply_library_import_effect(
        &mut self,
        plugin_id: &str,
        pack: &PluginPack,
        file_path: String,
        auto_play: bool,
        reveal: bool,
        pending_download: bool,
        source_item_id: Option<String>,
        replaces_path: Option<String>,
        action: Option<&SearchActionContext>,
        tasks: &mut Vec<Task<Message>>,
        outcome: &mut HostEffectsOutcome,
    ) {
        // 任何导入操作都先停止当前应用内试听
        self.stop_preview_audio();
        let user_cfg = self.state.plugins.configs.get(&pack.id);
        let empty_cfg = HashMap::new();
        // 提前确保缓存目录存在，使 canonicalize 能将其纳入授权根目录；
        // 仅使用用户显式保存的配置目录，不采信插件 manifest 默认值
        let _ = plugins::ensure_plugin_cache_dir(&pack.id);
        let roots =
            pack.allowed_import_roots(user_cfg.unwrap_or(&empty_cfg), &self.state.watched_folders);

        // 流程 3：已缓存曲目正式下载（插件已把缓存文件移入正式目录，宿主迁移曲目记录）
        if let Some(cache_path) = replaces_path {
            match validate_import_audio_path(&file_path, &roots) {
                Ok(safe_path) => {
                    let new_path = safe_path.to_string_lossy().to_string();
                    match self
                        .state
                        .apply_pending_replace(plugin_id, &cache_path, &new_path)
                    {
                        Some(info) => {
                            outcome.pending_replaced = true;
                            outcome.imported_track_id = Some(info.new_id.clone());
                            outcome.imported_title = Some(info.title.clone());
                            if let Some(src) =
                                source_item_id.or_else(|| action.and_then(|a| a.item_id.clone()))
                            {
                                outcome.source_item_removed = Some(src);
                            }
                            self.resume_after_pending_replace(&info, &cache_path);
                            self.state.lyric_index_dirty = true;
                            storage::save_state_async(self.state.to_persisted());
                        }
                        None => {
                            // 找不到对应 pending 曲目：安全回退为普通导入（不丢歌），不自动播放
                            let fallback_id = self.import_track_if_missing(&safe_path);
                            if let Some(id) = fallback_id {
                                let title = self
                                    .state
                                    .tracks
                                    .iter()
                                    .find(|t| t.id == id)
                                    .map(|t| t.title.clone());
                                outcome.imported_track_id = Some(id);
                                outcome.imported_title = title;
                                if let Some(src) = source_item_id
                                    .or_else(|| action.and_then(|a| a.item_id.clone()))
                                {
                                    outcome.source_item_removed = Some(src);
                                }
                                self.state.lyric_index_dirty = true;
                                storage::save_state_async(self.state.to_persisted());
                            }
                        }
                    }
                }
                Err(e) => {
                    self.show_toast(e.clone(), "error");
                    outcome.import_error = Some(e);
                }
            }
            return;
        }

        // 流程 1/2 与旧插件导入
        match validate_import_audio_path(&file_path, &roots) {
            Ok(safe_path) => {
                if pending_download {
                    if let Err(e) = validate_pending_download_path(&safe_path, plugin_id) {
                        self.show_toast(e.clone(), "error");
                        outcome.import_error = Some(e);
                        return;
                    }
                }
                let safe_str = safe_path.to_string_lossy().to_string();
                let source_item = source_item_id
                    .clone()
                    .or_else(|| action.and_then(|a| a.item_id.clone()));
                // 避免重复添加：同一 source item 的 pending 曲目或已存在同路径曲目直接复用
                let existing_by_item = if pending_download {
                    self.find_pending_track_by_item(plugin_id, source_item.as_deref())
                } else {
                    None
                };
                let existing_by_path = self
                    .state
                    .tracks
                    .iter_mut()
                    .find(|t| t.path.eq_ignore_ascii_case(&safe_str))
                    .map(|t| {
                        // 若此前为歌单独立/外部临时曲目，插件导入入库时原地晋升为「全部歌曲」
                        t.in_library = true;
                        t.id.clone()
                    });
                let target_id = match existing_by_item.or(existing_by_path) {
                    Some(id) => id,
                    None => {
                        let track = scanner::track_from_path(&safe_path);
                        let id = track.id.clone();
                        crate::utils::playback::merge_scanned_tracks(
                            &mut self.state.tracks,
                            vec![track],
                        );
                        id
                    }
                };
                if pending_download {
                    let item_id = source_item.clone().unwrap_or_default();
                    let plugin_meta = action.filter(|a| a.plugin_id == plugin_id);
                    let download_action_id = plugin_meta
                        .and_then(|a| a.download_action_id.clone())
                        .or_else(|| {
                            self.online_search
                                .as_ref()
                                .filter(|p| p.plugin_id == plugin_id)
                                .and_then(|p| p.download_action_id_for_item(&item_id))
                        })
                        .unwrap_or_default();
                    let new_meta = crate::models::PendingDownload {
                        plugin_id: plugin_id.to_string(),
                        item_id: item_id.clone(),
                        query: plugin_meta.map(|a| a.query.clone()).unwrap_or_default(),
                        state: plugin_meta
                            .map(|a| a.state.clone())
                            .unwrap_or(serde_json::Value::Null),
                        download_action_id: download_action_id.clone(),
                        cache_path: safe_str.clone(),
                    };
                    match self.state.pending_downloads.entry(target_id.clone()) {
                        std::collections::hash_map::Entry::Occupied(mut occupied) => {
                            let cur = occupied.get_mut();
                            if cur.plugin_id.is_empty() {
                                cur.plugin_id = plugin_id.to_string();
                            }
                            if cur.download_action_id.is_empty() {
                                cur.download_action_id = download_action_id;
                            }
                            cur.cache_path = safe_str.clone();
                        }
                        std::collections::hash_map::Entry::Vacant(vacant) => {
                            vacant.insert(new_meta);
                        }
                    }
                    outcome.pending_created = true;
                } else {
                    // 正式导入的曲目不应再保留 pending 标记
                    self.state.pending_downloads.remove(&target_id);
                }
                self.state.lyric_index_dirty = true;
                let idx_opt = self
                    .state
                    .tracks
                    .iter()
                    .position(|t| t.id == target_id || t.path.eq_ignore_ascii_case(&safe_str));
                outcome.imported_track_id = idx_opt
                    .map(|i| self.state.tracks[i].id.clone())
                    .or(Some(target_id));
                outcome.imported_title = idx_opt.map(|i| self.state.tracks[i].title.clone());
                if let Some(src) = source_item {
                    if pending_download || source_item_id.is_some() || action.is_some() {
                        outcome.source_item_removed = Some(src);
                    }
                }
                storage::save_state_async(self.state.to_persisted());
                // 新列表流程的直接下载/正式转存一律不自动播放、不 reveal；缓存流程仅允许普通起播
                let new_flow_download = action.is_some_and(|a| {
                    matches!(
                        a.kind,
                        SearchActionKind::DirectDownload | SearchActionKind::PendingDownload
                    )
                });
                if auto_play && !new_flow_download {
                    if let Some(idx) = idx_opt {
                        if !pending_download && super::reveal_import_active(reveal, auto_play) {
                            let matched_id = self.state.tracks[idx].id.clone();
                            // 显式定位会清空搜索并切回全部歌曲，先关闭在线结果面板
                            if import_closes_online_search(reveal, auto_play) {
                                self.close_online_search();
                            }
                            tasks.push(self.reveal_imported_track(&matched_id, idx));
                        } else if pending_download {
                            // 缓存入库后的自动播放：确保当前浏览视图不含新曲时播放队列仍包含当前曲
                            self.play_imported_track_auto(idx);
                        } else {
                            self.play_track_at(idx, false, false);
                        }
                    }
                }
            }
            Err(e) => {
                self.show_toast(e.clone(), "error");
                outcome.import_error = Some(e);
            }
        }
    }

    /// 若曲目不存在则按普通导入加入曲库，返回曲目 ID（用于 replaces_path 找不到 pending 的安全回退）
    fn import_track_if_missing(&mut self, safe_path: &std::path::Path) -> Option<String> {
        let safe_str = safe_path.to_string_lossy().to_string();
        if let Some(track) = self
            .state
            .tracks
            .iter_mut()
            .find(|t| t.path.eq_ignore_ascii_case(&safe_str))
        {
            track.in_library = true;
            let id = track.id.clone();
            self.state.pending_downloads.remove(&id);
            return Some(id);
        }
        let track = scanner::track_from_path(safe_path);
        let id = track.id.clone();
        crate::utils::playback::merge_scanned_tracks(&mut self.state.tracks, vec![track]);
        self.state.pending_downloads.remove(&id);
        Some(id)
    }

    /// 按 source item 查找同一插件已存在的 pending 曲目（避免重复缓存同一结果）
    fn find_pending_track_by_item(&self, plugin_id: &str, item_id: Option<&str>) -> Option<String> {
        let item_id = item_id.filter(|s| !s.trim().is_empty())?;
        self.state
            .pending_downloads
            .iter()
            .find(|(tid, pd)| {
                pd.plugin_id == plugin_id
                    && pd.item_id == item_id
                    && self.state.tracks.iter().any(|t| &t.id == *tid)
            })
            .map(|(tid, _)| tid.clone())
    }

    /// 从当前联网结果移除来源条目；若移除后结果为空则直接结束本轮在线状态（保留曲库与搜索词）
    fn remove_online_search_source_item(&mut self, plugin_id: &str, item_id: &str) {
        let mut removed = false;
        let mut empty = false;
        let mut matched_panel = false;
        if let Some(panel) = self.online_search.as_mut() {
            if panel.plugin_id == plugin_id {
                matched_panel = true;
                removed = panel.remove_item(item_id);
                empty = panel.items.is_empty();
            }
        }
        if matched_panel && empty {
            self.online_search = None;
        }
        if removed || (matched_panel && empty) {
            if self.hovered_online_item.as_deref() == Some(item_id) {
                self.hovered_online_item = None;
            }
            if self
                .last_online_click
                .as_ref()
                .is_some_and(|(id, _)| id == item_id)
            {
                self.last_online_click = None;
            }
        }
    }

    /// 缓存曲目自动播放：当前浏览视图包含该曲则沿用既有起播逻辑；否则以「全部歌曲」为播放来源。
    /// 两种情况都会清空未生效的 next_up（显式起播语义），且不改变当前浏览视图与搜索词。
    pub(super) fn play_imported_track_auto(&mut self, index: usize) {
        let Some(track_id) = self.state.tracks.get(index).map(|t| t.id.clone()) else {
            return;
        };
        let view_has = self
            .state
            .tracks_for_view(self.state.active_playlist_id.as_deref())
            .iter()
            .any(|t| t.id == track_id);
        if view_has {
            self.play_track_at(index, false, false);
        } else {
            self.state.playing_from_playlist_id = None;
            self.state.next_up_queue.clear();
            self.play_track_at(index, false, true);
        }
    }

    /// 正式下载迁移完成后的播放恢复（沿用现有文件重命名逻辑：按原进度以新路径续播）
    fn resume_after_pending_replace(
        &mut self,
        info: &crate::state::PendingReplaceOutcome,
        cache_path: &str,
    ) {
        let resume = self.pending_replace_resume.take().filter(|r| {
            r.cache_path.eq_ignore_ascii_case(&info.old_path)
                || r.cache_path.eq_ignore_ascii_case(cache_path)
        });
        if let Some(resume) = resume {
            if !info.is_current {
                return;
            }
            // 请求期间用户可能已重新起播/暂停当前曲目：以用户当前音频状态为准
            if self.audio.has_active_track() {
                let pos = self
                    .audio
                    .current_position()
                    .unwrap_or(resume.position)
                    .max(0.0);
                let user_playing = self.state.is_playing;
                self.audio.stop();
                self.state.position = pos;
                self.state.is_playing = false;
                self.state.needs_resume = true;
                if user_playing {
                    match self
                        .audio
                        .load_and_play(&info.new_path, pos, self.state.volume)
                    {
                        Ok(_) => {
                            self.state.is_playing = true;
                            self.state.needs_resume = false;
                        }
                        Err(err) => self.show_toast(format!("恢复播放失败: {err}"), "error"),
                    }
                }
                return;
            }
            self.state.position = resume.position.max(0.0);
            self.state.is_playing = false;
            self.state.needs_resume = true;
            if !resume.was_playing {
                return;
            }
            match self
                .audio
                .load_and_play(&info.new_path, self.state.position, self.state.volume)
            {
                Ok(_) => {
                    self.state.is_playing = true;
                    self.state.needs_resume = false;
                }
                Err(err) => self.show_toast(format!("恢复播放失败: {err}"), "error"),
            }
            return;
        }
        // 未预先释放占用（例如未经过宿主派发）：与现有重命名逻辑一致，仅播放中需要无缝重载
        if info.is_current && self.state.is_playing {
            let resume_pos = self.audio.current_position().unwrap_or(self.state.position);
            match self
                .audio
                .load_and_play(&info.new_path, resume_pos.max(0.0), self.state.volume)
            {
                Ok(_) => {
                    self.state.is_playing = true;
                    self.state.needs_resume = false;
                }
                Err(err) => {
                    self.state.is_playing = false;
                    self.show_toast(format!("恢复播放失败: {err}"), "error");
                }
            }
        }
    }

    /// `search_action` 请求完成后的统一收尾：恢复 busy 状态、失败 toast 与正式下载的播放恢复
    pub(super) fn finish_search_action(
        &mut self,
        ctx: SearchActionContext,
        outcome: Option<&HostEffectsOutcome>,
        error: Option<String>,
    ) {
        if ctx.kind == SearchActionKind::PendingDownload {
            if self.pending_download_busy.as_deref() == ctx.track_id.as_deref() {
                self.pending_download_busy = None;
            }
            let replaced = outcome.is_some_and(|o| o.pending_replaced);
            if replaced {
                self.pending_replace_resume = None;
            } else {
                // 正式下载失败：恢复原先因释放文件占用而暂停的缓存曲目播放
                self.restore_pending_replace_resume();
            }
            if let Some(err) = error {
                self.show_toast(err, "error");
            } else if let Some(o) = outcome {
                if !replaced && o.import_error.is_none() && !o.toast_shown {
                    self.show_toast(self.texts.online_action_incomplete.to_string(), "error");
                }
            } else {
                self.show_toast(self.texts.online_action_incomplete.to_string(), "error");
            }
            return;
        }
        // 联网行 cache / 直接下载动作：结束 ActionBusy（结果行保留，失败用 toast 提示）
        if let Some(panel) = self.online_search.as_mut() {
            if panel.plugin_id == ctx.plugin_id {
                panel.end_action();
            }
        }
        if let Some(err) = error {
            self.show_toast(err, "error");
        } else if let Some(o) = outcome {
            if o.imported_track_id.is_none() && o.import_error.is_none() && !o.toast_shown {
                self.show_toast(self.texts.online_action_incomplete.to_string(), "error");
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn online_search_runtime_starts_loading_and_busy_blocks_actions() {
        let mut panel = OnlineSearchRuntime::new("provider".to_string(), "晴天".to_string());
        assert_eq!(panel.phase, OnlineSearchPhase::Loading);
        assert!(panel.is_busy());
        // 搜索请求进行中拒绝动作提交
        assert!(!panel.begin_action());
        // 搜索请求进行中忽略重复触发（由 App::trigger_online_search 的 is_busy 门禁保证）
        assert!(panel.is_busy());
    }

    #[test]
    fn online_search_results_update_items_state_actions_and_clear_busy() {
        let mut panel = OnlineSearchRuntime::new("provider".to_string(), "晴天".to_string());
        let items = vec![
            serde_json::from_str::<crate::services::plugins::ListItemSchema>(
                r#"{"id":"song-1","title":"晴天","actions":[{"id":"preview","label":"试听"}]}"#,
            )
            .unwrap(),
        ];
        let actions = vec![
            serde_json::from_str::<crate::services::plugins::ModalButton>(
                r#"{"id":"stop_preview","label":"停止试听"}"#,
            )
            .unwrap(),
        ];
        panel.apply_results(
            items,
            serde_json::json!({ "page": 2 }),
            Some("共 1 条".to_string()),
            Some("success".to_string()),
            Some("空的".to_string()),
            actions,
        );
        assert_eq!(panel.phase, OnlineSearchPhase::Ready);
        assert!(!panel.is_busy());
        assert_eq!(panel.items.len(), 1);
        assert_eq!(panel.items[0].actions[0].id, "preview");
        assert_eq!(panel.state["page"], 2);
        assert_eq!(panel.status.as_deref(), Some("共 1 条"));
        assert_eq!(panel.status_level.as_deref(), Some("success"));
        assert_eq!(panel.empty_text.as_deref(), Some("空的"));
        assert_eq!(panel.actions[0].id, "stop_preview");

        // 就绪态点击动作进入 ActionBusy 并禁用重复提交
        assert!(panel.begin_action());
        assert_eq!(panel.phase, OnlineSearchPhase::ActionBusy);
        assert!(!panel.begin_action());
        // 动作请求成功但没有 search.results：恢复就绪并保留原结果
        panel.finish_without_results(false, "no-response");
        assert_eq!(panel.phase, OnlineSearchPhase::Ready);
        assert_eq!(panel.items.len(), 1);
        assert_eq!(panel.state["page"], 2);
    }

    #[test]
    fn online_search_empty_and_failure_states_are_retryable() {
        // 空结果同样是 Ready（面板用 empty_text 或默认文案渲染）
        let mut panel = OnlineSearchRuntime::new("provider".to_string(), "不存在".to_string());
        panel.apply_results(
            Vec::new(),
            serde_json::Value::Null,
            None,
            None,
            None,
            Vec::new(),
        );
        assert_eq!(panel.phase, OnlineSearchPhase::Ready);
        assert!(panel.items.is_empty());

        // 进程错误/超时 → Error，并拒绝重复动作
        panel.fail("插件响应超时（>30s）".to_string());
        assert_eq!(
            panel.phase,
            OnlineSearchPhase::Error("插件响应超时（>30s）".to_string())
        );
        assert!(!panel.begin_action());

        // 搜索请求成功但没有任何 search.results → 明确失败提示（插件无响应）
        let mut loading = OnlineSearchRuntime::new("provider".to_string(), "晴天".to_string());
        loading.finish_without_results(true, "插件没有返回搜索结果");
        assert_eq!(
            loading.phase,
            OnlineSearchPhase::Error("插件没有返回搜索结果".to_string())
        );
        assert!(!loading.is_busy());
    }

    #[test]
    fn online_search_closes_on_query_change_and_reveal_import() {
        // 输入/清空导致 query 与面板记录不一致时要求关闭
        assert!(online_search_query_changed("晴天", "晴"));
        assert!(online_search_query_changed("晴天", ""));
        assert!(online_search_query_changed("晴天", " 晴天 "));
        assert!(online_search_query_changed("晴天", "晴天 "));
        assert!(!online_search_query_changed("晴天", "晴天"));

        // 只有 reveal=true 且 auto_play=true 的导入才清搜索并关闭面板
        assert!(import_closes_online_search(true, true));
        assert!(!import_closes_online_search(true, false));
        assert!(!import_closes_online_search(false, true));
        assert!(!import_closes_online_search(false, false));
    }

    #[test]
    fn online_search_runtime_selects_actions_by_role_and_removes_items() {
        let mut panel = OnlineSearchRuntime::new("provider".to_string(), "晴天".to_string());
        let items = vec![
            serde_json::from_str::<crate::services::plugins::ListItemSchema>(
                r#"{"id":"song-1","title":"歌手 - 晴天","actions":[
                    {"id":"cache_track","label":"缓存","role":"cache"},
                    {"id":"download_track","label":"下载","role":"download"}
                ]}"#,
            )
            .unwrap(),
            serde_json::from_str::<crate::services::plugins::ListItemSchema>(
                r#"{"id":"song-2","title":"歌手 - 雨天","actions":[
                    {"id":"cache_2","label":"缓存","role":"cache"}
                ]}"#,
            )
            .unwrap(),
        ];
        panel.apply_results(
            items,
            serde_json::json!({ "page": 1 }),
            Some("共 2 条".to_string()),
            Some("success".to_string()),
            None,
            vec![],
        );
        assert_eq!(
            panel.action_id_for_item_role("song-1", "cache").as_deref(),
            Some("cache_track")
        );
        assert_eq!(
            panel.download_action_id_for_item("song-1").as_deref(),
            Some("download_track")
        );
        assert_eq!(panel.action_id_for_item_role("song-2", "download"), None);
        assert_eq!(panel.action_id_for_item_role("missing", "cache"), None);

        // 动作进行中拒绝重复触发；结束动作恢复就绪且保留结果
        assert!(panel.begin_action());
        assert!(panel.is_busy());
        panel.end_action();
        assert_eq!(panel.phase, OnlineSearchPhase::Ready);
        assert_eq!(panel.items.len(), 2);
        // 缓存成功后只移除对应来源条目，其余联网行保留
        assert!(panel.remove_item("song-1"));
        assert_eq!(
            panel
                .items
                .iter()
                .map(|i| i.id.as_str())
                .collect::<Vec<_>>(),
            vec!["song-2"]
        );
        assert!(!panel.remove_item("song-1"));
    }

    #[test]
    fn clamp_gradient_stops_sorts_and_clamps_offsets() {
        let stops = vec![
            GradientStop {
                offset: 1.8,
                color: "#ff0000".into(),
            },
            GradientStop {
                offset: f32::NAN,
                color: "#00ff00".into(),
            },
            GradientStop {
                offset: -0.5,
                color: "#0000ff".into(),
            },
            GradientStop {
                offset: 0.4,
                color: "#ffffff".into(),
            },
        ];
        let resolved = clamp_gradient_stops(&stops, |hex| {
            parse_hex_rgba(hex)
                .map(|(r, g, b, a)| Color::from_rgba8(r, g, b, a))
                .unwrap_or(Color::TRANSPARENT)
        });
        assert_eq!(resolved.len(), 3);
        assert!((resolved[0].0 - 0.0).abs() < 1e-6);
        assert!((resolved[1].0 - 0.4).abs() < 1e-6);
        assert!((resolved[2].0 - 1.0).abs() < 1e-6);
        assert_eq!(resolved[0].1, Color::from_rgba8(0, 0, 255, 1.0));
        assert_eq!(resolved[2].1, Color::from_rgba8(255, 0, 0, 1.0));
        // 少于 2 个有效色标或超过 6 个时按协议返回空 / 截断
        let single = vec![GradientStop {
            offset: 0.5,
            color: "#ffffff".into(),
        }];
        assert!(clamp_gradient_stops(&single, |_| Color::WHITE).is_empty());
        let many: Vec<GradientStop> = (0..9)
            .map(|i| GradientStop {
                offset: i as f32 / 8.0,
                color: "#ffffff".into(),
            })
            .collect();
        assert_eq!(clamp_gradient_stops(&many, |_| Color::WHITE).len(), 6);
    }

    #[test]
    fn bg_texture_size_scales_with_window_and_caps_long_edge() {
        assert_eq!(bg_texture_size(iced::Size::new(800.0, 600.0)), (800, 600));
        assert_eq!(bg_texture_size(iced::Size::new(1280.0, 800.0)), (960, 600));
        assert_eq!(bg_texture_size(iced::Size::new(1920.0, 1080.0)), (960, 540));
        assert_eq!(bg_texture_size(iced::Size::new(100.0, 100.0)), (320, 180));
    }

    #[test]
    fn render_mesh_texture_outputs_320x180_opaque_pixels_and_handles_invalid_blobs() {
        let blobs = vec![
            MeshBlob {
                x: -2.0,
                y: 3.0,
                radius: f32::NAN,
                color: "#ff8800".into(),
            },
            MeshBlob {
                x: 0.25,
                y: 0.5,
                radius: 0.6,
                color: "#22d3ee80".into(),
            },
        ];
        let handle = render_mesh_texture_sized(Color::from_rgba8(16, 16, 24, 1.0), &blobs, 320, 180);
        let iced_image::Handle::Rgba {
            width,
            height,
            pixels,
            ..
        } = handle
        else {
            panic!("Mesh 纹理必须为离屏 RGBA");
        };
        assert_eq!((width, height), (320, 180));
        assert_eq!(pixels.len(), 320 * 180 * 4);
        assert!(pixels.chunks_exact(4).all(|px| px[3] == 255));
        // 光斑区域的像素与纯底色不同，说明确实合成了非零衰减
        assert!(pixels
            .chunks_exact(4)
            .any(|px| { px[0] != 16 || px[1] != 16 || px[2] != 24 }));
        // 极端非法输入亦不得 panic 或越界
        let empty = render_mesh_texture_sized(Color::BLACK, &[], 320, 180);
        assert!(matches!(empty, iced_image::Handle::Rgba { .. }));
    }

    #[test]
    fn clamp_image_fx_handles_nan_infinity_and_out_of_range() {
        assert_eq!(
            clamp_image_fx(f32::NAN, Some(f32::INFINITY), Some(f32::NEG_INFINITY)),
            (0.0, 1.0, 1.0)
        );
        let (blur, brightness, saturation) = clamp_image_fx(999.0, Some(-5.0), Some(99.0));
        assert!((blur - 40.0).abs() < 1e-6);
        assert!((brightness - 0.4).abs() < 1e-6);
        assert!((saturation - 2.0).abs() < 1e-6);
        // 缓存键对量化后相等的浮点参数保持稳定
        let p = Path::new("C:/theme/aurora/bg.png");
        assert_eq!(
            bg_cache_key(p, 12.001, 0.8001, 1.1999, Some("#1e1b4b33")),
            bg_cache_key(p, 12.004, 0.7996, 1.2004, Some("#1e1b4b33"))
        );
        assert_ne!(
            bg_cache_key(p, 12.0, 0.8, 1.2, None),
            bg_cache_key(p, 12.0, 0.8, 1.2, Some("#1e1b4b33"))
        );
    }
}
