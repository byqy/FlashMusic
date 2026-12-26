//! 内置外观背景处理引擎（系统壁纸/本地图片解码、下采样、高斯模糊与深浅护眼遮罩）

use std::path::{Path, PathBuf};

use iced::widget::image as iced_image;
use iced::{ContentFit, Element, Length, Task};

use crate::models::{
    create_profile_id, AppearanceBase, AppearanceProfile, BackgroundMode, ColorSlot,
    MAX_APPEARANCE_PROFILES,
};
use crate::ui::theme::color_to_hex;
use crate::ui::views::appearance_studio::AppearanceNamingMode;
use crate::ui::{App, Message};
use crate::win;

/// 已解码并缓存的整窗背景纹理
#[derive(Debug, Clone)]
pub struct LoadedBackground {
    pub key: String,
    pub handle: iced_image::Handle,
    pub source_path: PathBuf,
}

/// 构建稳定的背景缓存键（量化模糊度与遮罩，纳入文件签名避免换图后复用旧图）
pub fn build_bg_cache_key(
    path: &Path,
    blur: f32,
    scrim: f32,
    is_dark: bool,
    sig: Option<(u64, u128)>,
) -> String {
    let (size, mtime) = sig.unwrap_or((0, 0));
    format!(
        "{}|{}|{}|{}|{}|{}",
        path.display(),
        (blur.clamp(0.0, 40.0) * 10.0).round() as u32,
        (scrim.clamp(0.0, 0.85) * 100.0).round() as u32,
        if is_dark { 1 } else { 0 },
        size,
        mtime
    )
}

/// 后台解码并预处理背景图片（兼容 Windows 无扩展名 `TranscodedWallpaper`）
///
/// - 模糊度 >= 8 时先下采样至长边 <= 640（高斯模糊后视觉一致，速度提升约 4 倍，内存 ~0.9MB）
/// - 模糊度 < 8 时下采样至长边 <= 1280（保持原图细节清晰）
/// - 护眼遮罩：深色模式向纯黑混合，浅色模式向纯白混合
pub fn process_appearance_background(
    path: &Path,
    blur: f32,
    scrim: f32,
    is_dark: bool,
) -> Option<iced_image::Handle> {
    let reader = image::io::Reader::open(path)
        .ok()?
        .with_guessed_format()
        .ok()?;
    let img = reader.decode().ok()?;
    let mut rgba = img.to_rgba8();

    let safe_blur = if blur.is_finite() {
        blur.clamp(0.0, 40.0)
    } else {
        0.0
    };
    let safe_scrim = if scrim.is_finite() {
        scrim.clamp(0.0, 0.85)
    } else {
        0.0
    };

    let max_edge = if safe_blur >= 8.0 { 640 } else { 1280 };
    if rgba.width().max(rgba.height()) > max_edge {
        rgba = image::imageops::thumbnail(&rgba, max_edge, max_edge);
    }

    if safe_blur > 0.01 {
        let sigma = if safe_blur >= 8.0 {
            safe_blur * 0.30
        } else {
            safe_blur * 0.45
        };
        rgba = image::imageops::blur(&rgba, sigma);
    }

    if safe_scrim > 0.001 {
        let target = if is_dark { 0.0_f32 } else { 255.0_f32 };
        let keep = 1.0 - safe_scrim;
        for p in rgba.pixels_mut() {
            p[0] = (p[0] as f32 * keep + target * safe_scrim)
                .round()
                .clamp(0.0, 255.0) as u8;
            p[1] = (p[1] as f32 * keep + target * safe_scrim)
                .round()
                .clamp(0.0, 255.0) as u8;
            p[2] = (p[2] as f32 * keep + target * safe_scrim)
                .round()
                .clamp(0.0, 255.0) as u8;
            p[3] = 255;
        }
    }

    Some(iced_image::Handle::from_rgba(
        rgba.width(),
        rgba.height(),
        rgba.into_raw(),
    ))
}

/// 渲染整窗底层背景图像层（Cover 铺满，不随拖动实时裁剪以保持 0 卡顿）
pub fn render_background_layer(handle: &iced_image::Handle) -> Element<'_, Message> {
    iced_image::Image::new(handle.clone())
        .width(Length::Fill)
        .height(Length::Fill)
        .content_fit(ContentFit::Cover)
        .into()
}

/// 计算给定方案草稿与已保存方案（或内置默认基线）是否存在未保存改动（对比深浅双变体）
pub fn is_draft_dirty(
    draft: Option<&AppearanceProfile>,
    saved: Option<&AppearanceProfile>,
) -> bool {
    let Some(draft) = draft else {
        return false;
    };
    let baseline = saved
        .cloned()
        .unwrap_or_else(|| AppearanceProfile::new_default(String::new(), String::new()));
    draft.dark != baseline.dark || draft.light != baseline.light
}

/// 解析调色浮窗 HEX 输入（支持全角 `＃`、无 `#` 前缀、`#rrggbb` / `#rrggbbaa`，回车提交时额外支持 `#rgb` 简写展开）
pub fn parse_studio_hex_input(raw: &str, allow_shorthand: bool) -> Option<String> {
    let trimmed = raw.replace('＃', "#").trim().to_string();
    let body = trimmed.strip_prefix('#').unwrap_or(&trimmed);
    if allow_shorthand && body.len() == 3 && body.bytes().all(|b| b.is_ascii_hexdigit()) {
        let mut expanded = String::with_capacity(7);
        expanded.push('#');
        for ch in body.chars() {
            let low = ch.to_ascii_lowercase();
            expanded.push(low);
            expanded.push(low);
        }
        return Some(expanded);
    }
    let candidate = if trimmed.starts_with('#') {
        trimmed
    } else {
        format!("#{trimmed}")
    };
    crate::utils::accent::normalize_hex_rgba(&candidate)
}

const PICKER_WIN_W: f32 = 276.0;
const PICKER_WIN_H: f32 = 276.0;

impl App {
    /// 获取当前编辑的目标基底（浮窗打开时优先取预览轨）
    pub(super) fn studio_base(&self) -> AppearanceBase {
        self.appearance_preview_base
            .unwrap_or_else(|| AppearanceBase::from_is_dark(self.effective_is_dark()))
    }

    /// 构建当前方案的默认基线草稿（不修改 `self.state.appearance`，固定使用内置默认紫）
    pub(super) fn make_default_studio_draft(&self) -> AppearanceProfile {
        AppearanceProfile::new_default(
            create_profile_id(),
            self.texts.appearance_default_profile.to_string(),
        )
    }

    /// 确保存在内存编辑草稿（若尚无则从当前深/浅轨已保存方案或默认基线克隆），绝不写入 `state.appearance` 或落盘
    pub(super) fn ensure_studio_draft_mut(&mut self) -> &mut AppearanceProfile {
        if self.appearance_draft.is_none() {
            let is_dark = self.studio_base().is_dark();
            let seed = self
                .state
                .appearance
                .active_profile(is_dark)
                .cloned()
                .unwrap_or_else(|| self.make_default_studio_draft());
            self.appearance_draft = Some(seed);
        }
        self.appearance_draft.as_mut().expect("草稿已初始化")
    }

    /// 判断当前调色浮窗草稿相对当前深/浅轨已保存方案是否存在未保存改动
    pub(super) fn is_appearance_draft_dirty(&self) -> bool {
        let is_dark = self.studio_base().is_dark();
        is_draft_dirty(
            self.appearance_draft.as_ref(),
            self.state.appearance.active_profile(is_dark),
        )
    }

    /// 打开「另存为」内联命名栏并聚焦输入框
    pub(super) fn start_studio_save_as(&mut self) -> Task<Message> {
        let is_dark = self.studio_base().is_dark();
        let seed = self
            .state
            .appearance
            .active_profile(is_dark)
            .map(|p| {
                let candidate = format!("{} {}", p.name, self.texts.appearance_copy_suffix);
                if self.state.appearance.is_name_taken(&candidate, None) {
                    self.state.appearance.unique_profile_name(&p.name)
                } else {
                    candidate
                }
            })
            .unwrap_or_else(|| {
                self.state
                    .appearance
                    .unique_profile_name(self.texts.appearance_custom_prefix)
            });
        self.appearance_naming_mode = Some(AppearanceNamingMode::SavingAs);
        self.appearance_name_input = seed;
        self.appearance_name_error = None;
        iced::widget::text_input::focus(
            crate::ui::views::appearance_studio::studio_profile_name_input_id(),
        )
    }

    /// 异步同步当前激活外观方案在当前深/浅态下的背景图（纯色/托盘态立即释放内存，壁纸使用文件签名去重）
    pub(super) fn sync_appearance_background(&mut self) -> Task<Message> {
        // 主窗最小化到托盘时立即释放背景纹理，保住 10~15 MB 托盘常驻内存
        if self.main_window.is_none() {
            self.bg_load_gen = self.bg_load_gen.wrapping_add(1);
            self.active_bg_handle = None;
            return Task::none();
        }
        let is_dark = self.effective_is_dark();
        let Some(variant) = self.active_appearance_profile().map(|p| p.variant(is_dark)) else {
            self.bg_load_gen = self.bg_load_gen.wrapping_add(1);
            self.active_bg_handle = None;
            return Task::none();
        };
        let blur = variant.background.blur;
        let scrim = variant.background.scrim;
        let mode = variant.background.mode;
        let img_path_opt = variant.background.image_path.clone();

        let target_path: Option<PathBuf> = match mode {
            BackgroundMode::Solid => None,
            BackgroundMode::Image => img_path_opt.map(PathBuf::from).filter(|p| p.is_file()),
            BackgroundMode::Wallpaper => win::get_desktop_wallpaper_path(),
        };

        let Some(path) = target_path else {
            self.bg_load_gen = self.bg_load_gen.wrapping_add(1);
            self.active_bg_handle = None;
            if mode == BackgroundMode::Wallpaper {
                self.cached_wallpaper_sig = None;
            }
            return Task::none();
        };

        let sig_full = win::wallpaper_file_signature(&path);
        let sig_pair = sig_full.as_ref().map(|(_, len, mt)| (*len, *mt));
        if mode == BackgroundMode::Wallpaper {
            self.cached_wallpaper_sig = sig_full;
        }
        let key = build_bg_cache_key(&path, blur, scrim, is_dark, sig_pair);
        if self
            .active_bg_handle
            .as_ref()
            .is_some_and(|cur| cur.key == key)
        {
            return Task::none();
        }

        self.bg_load_gen = self.bg_load_gen.wrapping_add(1);
        let gen = self.bg_load_gen;
        let task_path = path.clone();
        let msg_path = path.clone();
        let key_for_msg = key;
        Task::perform(
            async move {
                tokio::task::spawn_blocking(move || {
                    process_appearance_background(&task_path, blur, scrim, is_dark)
                })
                .await
                .ok()
                .flatten()
            },
            move |handle| {
                Message::AppearanceBgReady(gen, key_for_msg.clone(), msg_path.clone(), handle)
            },
        )
    }

    /// 同步取色板当前色值为指定色槽的实际颜色
    pub(super) fn sync_studio_picker_to_slot(&mut self, slot: ColorSlot) {
        let col = self.palette.resolved_slot_color(slot);
        let hex = self
            .active_appearance_variant()
            .and_then(|v| v.colors.get(slot))
            .map(|s| s.to_string())
            .unwrap_or_else(|| color_to_hex(col));
        let rgb_hex = if hex.len() >= 7 { &hex[..7] } else { "#8b5cf6" };
        self.appearance_picker_hsv = crate::ui::widgets::color_picker::hex_to_hsv(rgb_hex);
        self.appearance_picker_hex = hex;
    }

    /// 将浮窗取色器颜色写入内存草稿（仅实时预览，不自动保存至 `state.json`）
    pub(super) fn apply_studio_slot_color(&mut self, hex: String, sync_chrome: bool) {
        let Some(slot) = self.appearance_selected_slot else {
            return;
        };
        let is_dark = self.studio_base().is_dark();
        self.ensure_studio_draft_mut()
            .variant_mut(is_dark)
            .colors
            .set(slot, Some(hex));
        self.palette = self.resolve_current_palette();
        self.cached_iced_theme = self.palette.to_iced_theme();
        self.push_desktop_lyrics_snapshot();
        if sync_chrome {
            self.sync_tray_and_taskbar(true);
        }
    }

    /// 处理调色浮窗 HEX 文本输入或回车确认（支持粘贴空白与全角 `＃`，回车时展开 3 位简写并规范化显示）
    pub(super) fn apply_studio_hex_text(&mut self, raw: &str, commit_shorthand: bool) {
        let cleaned: String = raw.replace('＃', "#").trim().chars().take(9).collect();
        self.appearance_picker_hex = cleaned.clone();
        if let Some(norm) = parse_studio_hex_input(&cleaned, commit_shorthand) {
            self.appearance_picker_hsv = crate::ui::widgets::color_picker::hex_to_hsv(&norm[..7]);
            if commit_shorthand {
                self.appearance_picker_hex = norm.clone();
            }
            self.apply_studio_slot_color(norm, true);
        }
    }

    /// 取消浮窗内方案命名状态
    pub(super) fn clear_studio_naming(&mut self) {
        self.appearance_naming_mode = None;
        self.appearance_name_input.clear();
        self.appearance_name_error = None;
    }

    /// 计算外置调色板浮窗目标物理坐标（优先外观窗右侧，放不下自动切左侧并夹紧工作区）
    pub(super) fn compute_studio_picker_target(
        &mut self,
        use_cursor_y: bool,
    ) -> Option<(i32, i32, f32)> {
        let studio_hwnd = self.appearance_hwnd?;
        let (sl, st, sr, sb, scale) = win::get_window_rect_and_scale(studio_hwnd)?;
        let (work, _) = win::tray::monitor_work_area_at((sl + sr) / 2, (st + sb) / 2);
        let anchor_y = if use_cursor_y {
            let cy = win::get_cursor_screen_pos().map(|(_, y)| y);
            self.appearance_picker_rel_y = cy.map(|y| y - st);
            cy
        } else {
            self.appearance_picker_rel_y.map(|rel| st + rel)
        };
        let picker_w = (PICKER_WIN_W * scale).round() as i32;
        let picker_h = (PICKER_WIN_H * scale).round() as i32;
        let gap = (8.0 * scale).round() as i32;
        let (px, py) = win::compute_picker_window_pos(
            (sl, st, sr, sb),
            picker_w,
            picker_h,
            gap,
            work,
            anchor_y,
        );
        Some((px, py, scale))
    }

    /// 打开或重定位外置调色板浮窗
    pub(super) fn open_or_move_appearance_picker(&mut self, use_cursor_y: bool) -> Task<Message> {
        let target = self.compute_studio_picker_target(use_cursor_y);
        if let Some(id) = self.appearance_picker_window {
            if let (Some(hwnd), Some((px, py, _))) = (self.appearance_picker_hwnd, target) {
                win::move_window_pos(hwnd, px, py);
                return Task::none();
            }
            if let Some((px, py, scale)) = target {
                return iced::window::move_to(
                    id,
                    iced::Point::new(px as f32 / scale, py as f32 / scale),
                );
            }
            return Task::none();
        }
        let position = target
            .map(|(px, py, scale)| {
                iced::window::Position::Specific(iced::Point::new(
                    px as f32 / scale,
                    py as f32 / scale,
                ))
            })
            .unwrap_or(iced::window::Position::Centered);
        let (id, open_task) = iced::window::open(iced::window::Settings {
            size: iced::Size::new(PICKER_WIN_W, PICKER_WIN_H),
            position,
            resizable: false,
            decorations: false,
            exit_on_close_request: false,
            ..Default::default()
        });
        self.appearance_picker_window = Some(id);
        self.appearance_picker_hwnd = None;
        open_task.map(Message::AppearancePickerWindowOpened)
    }

    /// 关闭外置调色板浮窗并重置选中槽位与拖拽状态
    pub(super) fn close_appearance_picker_window(&mut self) -> Task<Message> {
        self.appearance_selected_slot = None;
        self.appearance_picker_dragging_sv = false;
        self.appearance_picker_dragging_hue = false;
        self.appearance_picker_hwnd = None;
        self.appearance_picker_rel_y = None;
        self.appearance_picker_window
            .take()
            .map(iced::window::close)
            .unwrap_or_else(Task::none)
    }

    /// 关闭独立调色浮窗并清理未保存草稿；若关闭前临时预览的深浅态与主设置不一致，弹 Toast 提示恢复结果
    pub(super) fn close_appearance_studio_window(&mut self, id: iced::window::Id) -> Task<Message> {
        let picker_close = self.close_appearance_picker_window();
        let preview_dark = self.appearance_preview_base.take().map(|b| b.is_dark());
        self.appearance_window = None;
        self.appearance_hwnd = None;
        self.appearance_draft = None;
        self.appearance_bg_debounce = None;
        self.clear_studio_naming();

        let main_dark = match self.state.theme.as_str() {
            "dark" => true,
            "light" => false,
            _ => self.system_dark,
        };
        self.refresh_visuals();
        if let Some(pd) = preview_dark {
            if pd != main_dark {
                let restored_label = match self.state.theme.as_str() {
                    "dark" => self.texts.dark,
                    "light" => self.texts.light,
                    _ => self.texts.follow_system,
                };
                let preview_label = if pd {
                    self.texts.dark
                } else {
                    self.texts.light
                };
                self.show_toast(
                    self.texts
                        .appearance_restored_theme_toast
                        .replace("{restored}", restored_label)
                        .replace("{preview}", preview_label),
                    "info",
                );
            }
        }
        let bg_task = self.sync_appearance_background();
        Task::batch([picker_close, iced::window::close(id), bg_task])
    }

    /// 处理浮窗确认另存为/重命名方案
    pub(super) fn confirm_studio_naming(&mut self) -> Task<Message> {
        let Some(mode) = self.appearance_naming_mode.clone() else {
            return Task::none();
        };
        let name: String = self.appearance_name_input.trim().chars().take(48).collect();
        if name.is_empty() {
            self.appearance_name_error = Some(self.texts.appearance_profile_name_placeholder);
            return Task::none();
        }
        let exclude = match &mode {
            AppearanceNamingMode::Renaming(id) => Some(id.as_str()),
            _ => None,
        };
        if self.state.appearance.is_name_taken(&name, exclude) {
            self.appearance_name_error = Some(self.texts.appearance_name_exists);
            return Task::none();
        }
        let mut saved_toast = false;
        match mode {
            AppearanceNamingMode::SavingAs => {
                if self.state.appearance.profiles.len() >= MAX_APPEARANCE_PROFILES {
                    self.appearance_name_error = Some(self.texts.appearance_profile_limit);
                    return Task::none();
                }
                let mut prof = self
                    .active_appearance_profile()
                    .cloned()
                    .unwrap_or_else(|| self.make_default_studio_draft());
                prof.id = create_profile_id();
                prof.name = name;
                let id = prof.id.clone();
                let is_dark = self.studio_base().is_dark();
                self.appearance_draft = Some(prof.clone());
                self.state.appearance.profiles.push(prof);
                self.state
                    .appearance
                    .set_active_profile_id(is_dark, Some(id));
                saved_toast = true;
            }
            AppearanceNamingMode::Renaming(id) => {
                if crate::models::is_builtin_preset_id(&id) {
                    self.clear_studio_naming();
                    return Task::none();
                }
                if let Some(prof) = self.state.appearance.find_profile_mut(&id) {
                    prof.name = name.clone();
                }
                if let Some(ref mut draft) = self.appearance_draft {
                    if draft.id == id {
                        draft.name = name;
                    }
                }
            }
        }
        self.clear_studio_naming();
        self.refresh_visuals();
        crate::storage::save_state_async(self.state.to_persisted());
        if saved_toast {
            self.show_toast(self.texts.appearance_save_ok.to_string(), "success");
        }
        self.sync_appearance_background()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_file(name: &str) -> PathBuf {
        let ms = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        std::env::temp_dir().join(format!("fm-bg-test-{ms}-{name}"))
    }

    #[test]
    fn cache_key_changes_with_signature_and_parameters() {
        let p = Path::new("C:/wall.jpg");
        let k1 = build_bg_cache_key(p, 16.0, 0.35, true, Some((100, 1000)));
        let k2 = build_bg_cache_key(p, 16.0, 0.35, true, Some((200, 1000)));
        let k3 = build_bg_cache_key(p, 16.0, 0.35, false, Some((100, 1000)));
        assert_ne!(k1, k2);
        assert_ne!(k1, k3);
    }

    #[test]
    fn decodes_extensionless_image_and_applies_dark_light_scrim() {
        // 写入无扩展名 PNG 文件（模拟 Windows TranscodedWallpaper）
        let path = temp_file("TranscodedWallpaper");
        let img = image::RgbaImage::from_pixel(16, 16, image::Rgba([128, 128, 128, 255]));
        img.save_with_format(&path, image::ImageFormat::Png)
            .unwrap();

        let dark_handle = process_appearance_background(&path, 0.0, 0.5, true).unwrap();
        let light_handle = process_appearance_background(&path, 0.0, 0.5, false).unwrap();

        let iced_image::Handle::Rgba { pixels: dp, .. } = dark_handle else {
            panic!("预期 RGBA 数据");
        };
        let iced_image::Handle::Rgba { pixels: lp, .. } = light_handle else {
            panic!("预期 RGBA 数据");
        };
        assert_eq!(dp[0], 64);
        assert_eq!(lp[0], 192);

        // 带模糊也应正常返回
        assert!(process_appearance_background(&path, 18.0, 0.2, true).is_some());

        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn draft_dirty_detects_dark_and_light_changes_and_resets_cleanly() {
        let saved = AppearanceProfile::new_default("p1".to_string(), "方案一".to_string());
        let mut draft = saved.clone();
        assert!(!is_draft_dirty(Some(&draft), Some(&saved)));
        assert!(!is_draft_dirty(None, Some(&saved)));

        // 仅修改浅色变体也应识别为有未保存改动
        draft.light.colors.accent = Some("#ff5500".to_string());
        assert!(is_draft_dirty(Some(&draft), Some(&saved)));

        // 模拟「重置当前方案」：从已保存方案重新克隆
        draft = saved.clone();
        assert!(!is_draft_dirty(Some(&draft), Some(&saved)));

        // 基于默认基线（saved = None）修改后同样为脏，改回默认后恢复干净
        let mut default_draft =
            AppearanceProfile::new_default("tmp".to_string(), "默认".to_string());
        assert!(!is_draft_dirty(Some(&default_draft), None));
        default_draft.dark.background.mode = BackgroundMode::Wallpaper;
        assert!(is_draft_dirty(Some(&default_draft), None));
        default_draft.dark.background.mode = BackgroundMode::Solid;
        assert!(!is_draft_dirty(Some(&default_draft), None));
    }

    #[test]
    fn parse_studio_hex_input_handles_rgb_rrggbb_rrggbbaa_and_fullwidth() {
        assert_eq!(
            parse_studio_hex_input("#FF5500", false).as_deref(),
            Some("#ff5500")
        );
        assert_eq!(
            parse_studio_hex_input("  10b981  ", false).as_deref(),
            Some("#10b981")
        );
        assert_eq!(
            parse_studio_hex_input("＃1A2B3C", false).as_deref(),
            Some("#1a2b3c")
        );
        assert_eq!(
            parse_studio_hex_input("#11223380", false).as_deref(),
            Some("#11223380")
        );
        // 输入过程中不展开 3 位简写，避免刚敲到 3 个字符就跳变
        assert_eq!(parse_studio_hex_input("#f0a", false), None);
        assert_eq!(
            parse_studio_hex_input("#f0a", true).as_deref(),
            Some("#ff00aa")
        );
        assert_eq!(
            parse_studio_hex_input("09C", true).as_deref(),
            Some("#0099cc")
        );
        assert_eq!(parse_studio_hex_input("#zzzzzz", true), None);
        assert_eq!(parse_studio_hex_input("", true), None);
    }
}
