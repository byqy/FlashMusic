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

impl App {
    /// 获取当前编辑的目标基底（浮窗打开时优先取预览轨）
    pub(super) fn studio_base(&self) -> AppearanceBase {
        self.appearance_preview_base
            .unwrap_or_else(|| AppearanceBase::from_is_dark(self.effective_is_dark()))
    }

    /// 确保存在可编辑的自定义方案：若当前处于内置默认上，自动新建一套深浅通用方案并激活
    pub(super) fn ensure_editable_profile_for_studio(&mut self) -> Result<String, &'static str> {
        if let Some(id) = self.state.appearance.active_profile_id() {
            let id = id.to_string();
            if self.state.appearance.find_profile(&id).is_some() {
                return Ok(id);
            }
        }
        if self.state.appearance.profiles.len() >= MAX_APPEARANCE_PROFILES {
            return Err(self.texts.appearance_profile_limit);
        }
        let name = self
            .state
            .appearance
            .unique_profile_name(self.texts.appearance_custom_prefix);
        let mut prof = AppearanceProfile::new_default(create_profile_id(), name);
        if self.state.accent_color != "default" {
            prof.dark.colors.accent = Some(self.state.accent_color.clone());
            prof.light.colors.accent = Some(self.state.accent_color.clone());
        }
        let id = prof.id.clone();
        self.state.appearance.profiles.push(prof);
        self.state
            .appearance
            .set_active_profile_id(Some(id.clone()));
        Ok(id)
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
        let Some(variant) = self
            .state
            .appearance
            .active_profile()
            .map(|p| p.variant(is_dark))
        else {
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

    /// 将浮窗取色器颜色写入当前方案当前模式的选中色槽（必要时自动新建通用方案）
    pub(super) fn apply_studio_slot_color(&mut self, hex: String, persist: bool) {
        let Some(slot) = self.appearance_selected_slot else {
            return;
        };
        let is_dark = self.studio_base().is_dark();
        let id = match self.ensure_editable_profile_for_studio() {
            Ok(id) => id,
            Err(err) => {
                self.show_toast(err.to_string(), "error");
                return;
            }
        };
        if let Some(prof) = self.state.appearance.find_profile_mut(&id) {
            prof.variant_mut(is_dark).colors.set(slot, Some(hex));
        }
        self.palette = self.resolve_current_palette();
        self.cached_iced_theme = self.palette.to_iced_theme();
        self.push_desktop_lyrics_snapshot();
        if persist {
            self.sync_tray_and_taskbar(true);
            crate::storage::save_state_async(self.state.to_persisted());
        }
    }

    /// 取消浮窗内方案命名状态
    pub(super) fn clear_studio_naming(&mut self) {
        self.appearance_naming_mode = None;
        self.appearance_name_input.clear();
        self.appearance_name_error = None;
    }

    /// 处理浮窗确认新建/另存为/重命名方案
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
        match mode {
            AppearanceNamingMode::Creating => {
                if self.state.appearance.profiles.len() >= MAX_APPEARANCE_PROFILES {
                    self.appearance_name_error = Some(self.texts.appearance_profile_limit);
                    return Task::none();
                }
                let mut prof = AppearanceProfile::new_default(create_profile_id(), name);
                if self.state.accent_color != "default" {
                    prof.dark.colors.accent = Some(self.state.accent_color.clone());
                    prof.light.colors.accent = Some(self.state.accent_color.clone());
                }
                let id = prof.id.clone();
                self.state.appearance.profiles.push(prof);
                self.state.appearance.set_active_profile_id(Some(id));
            }
            AppearanceNamingMode::SavingAs => {
                if self.state.appearance.profiles.len() >= MAX_APPEARANCE_PROFILES {
                    self.appearance_name_error = Some(self.texts.appearance_profile_limit);
                    return Task::none();
                }
                let mut prof = self
                    .state
                    .appearance
                    .active_profile()
                    .cloned()
                    .unwrap_or_else(|| {
                        let mut p =
                            AppearanceProfile::new_default(create_profile_id(), name.clone());
                        if self.state.accent_color != "default" {
                            p.dark.colors.accent = Some(self.state.accent_color.clone());
                            p.light.colors.accent = Some(self.state.accent_color.clone());
                        }
                        p
                    });
                prof.id = create_profile_id();
                prof.name = name;
                let id = prof.id.clone();
                self.state.appearance.profiles.push(prof);
                self.state.appearance.set_active_profile_id(Some(id));
            }
            AppearanceNamingMode::Renaming(id) => {
                if let Some(prof) = self.state.appearance.find_profile_mut(&id) {
                    prof.name = name;
                }
            }
        }
        self.clear_studio_naming();
        self.refresh_visuals();
        crate::storage::save_state_async(self.state.to_persisted());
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
}
