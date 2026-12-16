//! 插件宿主运行时：外观覆写层、匿名槽位收集、前台流式弹窗、后台钩子与 HostEffect 调度

use std::collections::HashMap;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use iced::mouse;
use iced::widget::canvas::{self, Canvas, Frame, Geometry, Gradient};
use iced::widget::{container, image as iced_image, stack, Space};
use iced::{
    Background, Color, ContentFit, Element, Length, Point, Rectangle, Renderer, Task, Theme,
};

use crate::i18n::{resolve_language, texts};
use crate::services::plugins::{
    self, parse_hex_rgba, resolve_plugin_config, validate_import_audio_path,
    validate_lyric_content, AppearanceBackground, AppearancePatch, HostEffect, PluginHook,
    PluginHostContext, PluginModalSchema, PluginPack, PluginRequest, PluginTrackContext, SlotMount,
    UiNode, PLUGIN_API_VERSION,
};
use crate::services::scanner;
use crate::storage;
use crate::ui::theme::UiPalette;
use crate::ui::views::plugin_modal::MountedSlotItem;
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

/// 底部轻量 Toast 状态
#[derive(Debug, Clone)]
pub struct PluginToast {
    pub message: String,
    pub level: String,
    pub expires_at: Instant,
}

/// 插件外观覆写层（按最近生效优先压栈）
#[derive(Debug, Clone)]
pub struct AppearanceLayer {
    pub plugin_id: String,
    pub plugin_dir: PathBuf,
    pub patch: AppearancePatch,
    pub is_dynamic: bool,
}

/// 整窗线性渐变背景绘制器
struct GradientBgCanvas {
    from: Color,
    via: Option<Color>,
    to: Color,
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
        let rad = (self.angle_deg - 90.0).to_radians();
        let dx = rad.cos();
        let dy = rad.sin();
        let cx = bounds.width * 0.5;
        let cy = bounds.height * 0.5;
        let half = (bounds.width * dx.abs() + bounds.height * dy.abs()) * 0.5;
        let start = Point::new(cx - dx * half, cy - dy * half);
        let end = Point::new(cx + dx * half, cy + dy * half);
        let mut linear = canvas::gradient::Linear::new(start, end).add_stop(0.0, self.from);
        if let Some(mid) = self.via {
            linear = linear.add_stop(0.5, mid);
        }
        linear = linear.add_stop(1.0, self.to);
        frame.fill_rectangle(Point::ORIGIN, bounds.size(), Gradient::Linear(linear));
        vec![frame.into_geometry()]
    }
}

impl App {
    /// 当前栈顶外观覆写层
    pub(super) fn active_appearance(&self) -> Option<&AppearanceLayer> {
        self.appearance_layers.last()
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

    /// 刷新 4 个匿名挂载点的缓存列表（仅在启动、启停、刷新插件时调用，渲染零分配）
    pub(super) fn refresh_mounted_slots(&mut self) {
        self.cached_titlebar_slots = self.mounted_slots(SlotMount::TitlebarAction);
        self.cached_sidebar_slots = self.mounted_slots(SlotMount::SidebarFooter);
        self.cached_track_slots = self.mounted_slots(SlotMount::TrackAction);
        self.cached_lyrics_empty_slots = self.mounted_slots(SlotMount::LyricsEmpty);
        self.cached_lyrics_ctx_slots = self.mounted_slots(SlotMount::LyricsContextMenu);
    }

    /// 按 `enabled_ids` 顺序同步静态外观覆写层，并清理已禁用插件的动态外观层
    pub(super) fn sync_appearance_layers(&mut self) {
        self.refresh_mounted_slots();
        let enabled = &self.state.plugins.enabled_ids;
        // 先保留仍处于启用状态的动态覆写层
        let dynamic_layers: Vec<AppearanceLayer> = self
            .appearance_layers
            .iter()
            .filter(|l| {
                l.is_dynamic
                    && enabled.iter().any(|id| id == &l.plugin_id)
                    && self.plugin_packs.iter().any(|p| p.id == l.plugin_id)
            })
            .cloned()
            .collect();

        let mut layers = Vec::new();
        for eid in enabled {
            if let Some(pack) = self.plugin_packs.iter().find(|p| &p.id == eid) {
                if let Some(patch) = pack.static_appearance() {
                    layers.push(AppearanceLayer {
                        plugin_id: pack.id.clone(),
                        plugin_dir: pack.dir.clone(),
                        patch: patch.clone(),
                        is_dynamic: false,
                    });
                }
            }
        }
        for dyn_layer in dynamic_layers {
            layers.retain(|l| l.plugin_id != dyn_layer.plugin_id);
            layers.push(dyn_layer);
        }
        self.appearance_layers = layers;
        self.sync_active_bg_image();
    }

    /// 同步当前栈顶外观覆写的背景图句柄（无图片背景时立即释放旧句柄）
    pub(super) fn sync_active_bg_image(&mut self) {
        let wanted = self
            .active_appearance()
            .and_then(|layer| layer.patch.resolved_bg_image(&layer.plugin_dir));
        match wanted {
            Some(path) => {
                let same = self
                    .active_bg_image
                    .as_ref()
                    .map(|(p, _)| p == &path)
                    .unwrap_or(false);
                if !same {
                    self.active_bg_image =
                        Some((path.clone(), iced_image::Handle::from_path(path)));
                }
            }
            None => {
                self.active_bg_image = None;
            }
        }
    }

    /// 渲染当前外观覆写的底层整窗背景（无外观覆写时返回 None，零额外层级）
    pub(super) fn render_appearance_background(&self) -> Option<Element<'_, Message>> {
        let layer = self.active_appearance()?;
        let bg = layer.patch.background.as_ref()?;
        let to_color = |hex: &str| {
            parse_hex_rgba(hex)
                .map(|(r, g, b, a)| Color::from_rgba8(r, g, b, a))
                .unwrap_or(self.palette.bg_primary)
        };
        match bg {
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
                from,
                to,
                via,
                angle,
            } => {
                let canvas_widget = Canvas::new(GradientBgCanvas {
                    from: to_color(from),
                    via: via.as_deref().map(to_color),
                    to: to_color(to),
                    angle_deg: *angle,
                })
                .width(Length::Fill)
                .height(Length::Fill);
                Some(canvas_widget.into())
            }
            AppearanceBackground::Image {
                fit,
                opacity,
                scrim,
                ..
            } => {
                let (_, handle) = self.active_bg_image.as_ref()?;
                let content_fit = match fit.as_str() {
                    "contain" => ContentFit::Contain,
                    "fill" => ContentFit::Fill,
                    _ => ContentFit::Cover,
                };
                let img = iced_image::Image::new(handle.clone())
                    .width(Length::Fill)
                    .height(Length::Fill)
                    .content_fit(content_fit)
                    .opacity(opacity.clamp(0.05, 1.0));
                if let Some(scrim_hex) = scrim.as_deref() {
                    let scrim_col = to_color(scrim_hex);
                    let overlay = container(Space::new(Length::Fill, Length::Fill))
                        .width(Length::Fill)
                        .height(Length::Fill)
                        .style(move |_theme: &Theme| container::Style {
                            background: Some(Background::Color(scrim_col)),
                            ..Default::default()
                        });
                    Some(
                        stack![img, overlay]
                            .width(Length::Fill)
                            .height(Length::Fill)
                            .into(),
                    )
                } else {
                    Some(img.into())
                }
            }
        }
    }

    /// 刷新缓存色板、三语文案、插件槽位文案、托盘菜单与任务栏缩略图按钮
    pub fn refresh_visuals(&mut self) {
        self.palette = self.resolve_current_palette();
        self.texts = texts(resolve_language(&self.state.language));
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
        }
    }

    /// 取消当前进行中的前台插件子进程并使其会话令牌失效
    pub(super) fn cancel_active_plugin_request(&mut self) {
        if let Some(handle) = self.active_plugin_abort.take() {
            handle.abort();
        }
        self.active_plugin_request_id = None;
        if let Some(ref mut modal) = self.plugin_modal {
            modal.busy = false;
            modal.progress = None;
            modal.progress_msg = None;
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

    /// 执行插件返回的受控宿主指令列表（逐条校验权限与安全边界），返回需要合入调用方批处理的 UI Task
    pub(super) fn apply_host_effects(
        &mut self,
        plugin_id: &str,
        effects: Vec<HostEffect>,
    ) -> Task<Message> {
        let Some(pack) = self
            .plugin_packs
            .iter()
            .find(|p| p.id == plugin_id)
            .cloned()
        else {
            return Task::none();
        };

        let mut tasks: Vec<Task<Message>> = Vec::new();
        for eff in effects {
            if let Err(err) = pack.check_effect_permission(&eff) {
                self.show_toast(err, "error");
                continue;
            }
            match eff {
                HostEffect::UiOpenModal { modal } => {
                    let schema = *modal;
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
                }
                HostEffect::AppearanceApply { patch } => {
                    self.appearance_layers.retain(|l| l.plugin_id != plugin_id);
                    self.appearance_layers.push(AppearanceLayer {
                        plugin_id: plugin_id.to_string(),
                        plugin_dir: pack.dir.clone(),
                        patch: *patch,
                        is_dynamic: true,
                    });
                    self.sync_active_bg_image();
                    self.refresh_visuals();
                    self.push_desktop_lyrics_snapshot();
                }
                HostEffect::AppearanceReset => {
                    self.appearance_layers.retain(|l| l.plugin_id != plugin_id);
                    self.sync_active_bg_image();
                    self.refresh_visuals();
                    self.push_desktop_lyrics_snapshot();
                }
                HostEffect::LibraryImportFile {
                    file_path,
                    auto_play,
                    reveal,
                } => {
                    // 任何导入操作都先停止当前应用内试听
                    self.stop_preview_audio();
                    let config =
                        resolve_plugin_config(&pack, self.state.plugins.configs.get(&pack.id));
                    let roots = pack.allowed_import_roots(&config, &self.state.watched_folders);
                    match validate_import_audio_path(&file_path, &roots) {
                        Ok(safe_path) => {
                            let safe_str = safe_path.to_string_lossy().to_string();
                            let track = scanner::track_from_path(&safe_path);
                            let track_id = track.id.clone();
                            crate::utils::playback::merge_scanned_tracks(
                                &mut self.state.tracks,
                                vec![track],
                            );
                            self.state.lyric_index_dirty = true;
                            self.cached_filtered_tracks = self.state.filtered_tracks();
                            let _ = storage::save_state(&self.state.to_persisted());
                            if auto_play {
                                if let Some(idx) = self
                                    .state
                                    .tracks
                                    .iter()
                                    .position(|t| t.id == track_id || t.path == safe_str)
                                {
                                    if super::reveal_import_active(reveal, auto_play) {
                                        let matched_id = self.state.tracks[idx].id.clone();
                                        tasks.push(self.reveal_imported_track(&matched_id, idx));
                                    } else {
                                        self.play_track_at(idx, false, false);
                                    }
                                }
                            }
                        }
                        Err(e) => self.show_toast(e, "error"),
                    }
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
                    let write_res = std::fs::write(&lrc_path, lrc.as_bytes()).or_else(|_| {
                        if let Some(first_dir) = self.state.lyric_folders.first() {
                            let fname = format!("{}.lrc", lyric_base_name(&audio_path));
                            let alt = PathBuf::from(first_dir).join(fname);
                            std::fs::write(alt, lrc.as_bytes())
                        } else {
                            Err(std::io::Error::new(
                                std::io::ErrorKind::PermissionDenied,
                                "无法写入歌词文件",
                            ))
                        }
                    });
                    match write_res {
                        Ok(()) => {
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
                    let config =
                        resolve_plugin_config(&pack, self.state.plugins.configs.get(&pack.id));
                    let roots = pack.allowed_import_roots(&config, &self.state.watched_folders);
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
            }
        }
        if tasks.is_empty() {
            Task::none()
        } else {
            Task::batch(tasks)
        }
    }
}
