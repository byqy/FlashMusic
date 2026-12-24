//! 五分组设置中心（常规、默认程序、音乐库、音效 10 段均衡器、语言）

use std::collections::HashSet;

use iced::event;
use iced::mouse;
use iced::touch;
use iced::widget::canvas::{
    self, Canvas, Frame, Geometry, Gradient, Path, Stroke, Text as CanvasText,
};
use iced::widget::text::Wrapping;
use iced::widget::{
    button, column, container, image as iced_image, row, slider, stack, text_input, tooltip, Space,
};
use iced::{
    Alignment, Background, Border, Color, ContentFit, Element, Font, Length, Padding, Point,
    Rectangle, Renderer, Shadow, Size, Theme,
};

use crate::i18n::{resolve_language, Texts};
use crate::models::{ActiveThemeRef, EqSettings, PluginsState};
use crate::services::default_apps::DefaultAppStatus;
use crate::services::fonts::SystemFontItem;
use crate::services::plugins::{
    parse_hex_rgba, resolve_plugin_config, Permission, PluginPack, ResolvedPluginTheme, ThemeKind,
};
use crate::services::updater::{ReleaseInfo, CURRENT_VERSION};
use crate::ui::icons::{icon_svg, IconKind};
use crate::ui::theme::{
    font_regular, font_semibold, hex_to_color, scale_alpha, ui_text as text, with_alpha, UiPalette,
};
use crate::ui::widgets::{
    app_tooltip, auto_hide_scroll, gradient_text, inline_confirm, nav_item_button, pointer_blocker,
    touch_scroll,
};
use crate::utils::accent::ACCENT_PRESETS;
use crate::utils::equalizer::{
    gain_to_percent, percent_to_gain, BAND_FREQUENCIES, BUILTIN_PRESETS, MAX_CUSTOM_PRESETS,
};
use crate::utils::shortcuts::{
    ShortcutAction, ShortcutScope, ShortcutSettings, ALL_SHORTCUT_ACTIONS,
};

fn format_band_label(freq: u32) -> String {
    if freq >= 1000 {
        format!("{}k", freq / 1000)
    } else {
        freq.to_string()
    }
}

fn format_gain(gain: f64) -> String {
    if gain > 0.05 {
        format!("+{gain:.1}")
    } else if gain < -0.05 {
        format!("{gain:.1}")
    } else {
        "0.0".to_string()
    }
}

/// 设置页七个分组
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SettingsTab {
    General,
    DefaultApps,
    Library,
    Sound,
    Shortcuts,
    Language,
    Plugins,
}

/// 主题选择页深浅筛选条件
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum ThemeGalleryFilter {
    #[default]
    All,
    Dark,
    Light,
    Adaptive,
}

pub fn eq_preset_input_id() -> text_input::Id {
    text_input::Id::new("settings-eq-preset-input")
}

pub fn font_search_input_id() -> text_input::Id {
    text_input::Id::new("settings-font-search-input")
}

/// 单个预制插件的在线安装与检查更新 UI 状态
#[derive(Debug, Clone, Default)]
pub enum PresetPluginUiStatus {
    #[default]
    Idle,
    Checking,
    UpToDate,
    UpdateAvailable(ReleaseInfo),
    Installing {
        downloaded: u64,
        total: Option<u64>,
    },
}

/// 设置页更新检查与下载 UI 状态
#[derive(Debug, Clone, Default)]
pub enum UpdateUiStatus {
    #[default]
    Idle,
    Checking,
    UpToDate,
    Available(ReleaseInfo),
    Downloading {
        info: ReleaseInfo,
        downloaded: u64,
        total: Option<u64>,
    },
    Launching,
    CheckFailed(String),
    DownloadFailed {
        info: ReleaseInfo,
        error: String,
    },
}

/// 设置页视图参数
pub struct SettingsViewProps<'a> {
    pub palette: UiPalette,
    pub texts: &'a Texts,
    pub active_tab: SettingsTab,
    pub theme: &'a str,
    pub system_fonts: &'a [SystemFontItem],
    pub font_family: Option<&'a str>,
    pub ui_font_scale: u32,
    pub font_picker_open: bool,
    pub font_search: &'a str,
    pub filtered_font_indices: &'a [usize],
    pub default_font_matches: bool,
    pub accent_color: String,
    pub color_picker_open: bool,
    pub color_picker_hsv: (f32, f32, f32),
    pub color_picker_hex: &'a str,
    pub color_picker_dragging_sv: bool,
    pub color_picker_dragging_hue: bool,
    pub close_to_tray: bool,
    pub desktop_lyrics_enabled: bool,
    pub desktop_lyrics_font_size: u32,
    pub default_apps: &'a [DefaultAppStatus],
    pub watched_folders: &'a [String],
    pub lyric_folders: &'a [String],
    pub total_tracks: usize,
    pub scanning: bool,
    pub clear_confirm_armed: bool,
    pub eq: &'a EqSettings,
    pub eq_focused_band: Option<usize>,
    pub eq_dragging_band: Option<usize>,
    pub eq_saving_preset: bool,
    pub eq_preset_name: &'a str,
    pub eq_preset_error: Option<&'a str>,
    pub shortcuts: &'a ShortcutSettings,
    pub recording_shortcut: Option<(ShortcutAction, ShortcutScope)>,
    pub failed_global_hotkeys: &'a HashSet<ShortcutAction>,
    pub language: &'a str,
    pub plugin_packs: &'a [PluginPack],
    pub plugins_state: &'a PluginsState,
    pub expanded_plugin_ids: &'a HashSet<String>,
    pub uninstall_confirm_plugin_id: Option<&'a str>,
    pub active_theme: Option<&'a ActiveThemeRef>,
    pub content_width: f32,
    pub theme_gallery_plugin_id: Option<&'a str>,
    pub theme_gallery_filter: ThemeGalleryFilter,
    pub theme_gallery_thumbs: &'a std::collections::HashMap<String, iced_image::Handle>,
    pub preset_plugin_statuses: &'a std::collections::HashMap<String, PresetPluginUiStatus>,
    pub auto_check_updates: bool,
    pub update_status: &'a UpdateUiStatus,
    pub scrollbar_visible: bool,
}

/// 设置页消息回调
pub struct SettingsViewCallbacks<M> {
    pub on_back: M,
    pub on_select_tab: fn(SettingsTab) -> M,
    pub on_set_theme: fn(&'static str) -> M,
    pub on_select_font: fn(Option<String>) -> M,
    pub on_ui_font_scale_change: fn(u32) -> M,
    pub on_ui_font_scale_release: M,
    pub on_ui_font_scale_reset: M,
    pub on_open_font_picker: M,
    pub on_close_font_picker: M,
    pub on_font_search_input: fn(String) -> M,
    pub on_set_accent: fn(String) -> M,
    pub on_pick_custom_accent: M,
    pub on_color_sv_change: fn(f32, f32, bool) -> M,
    pub on_color_hue_change: fn(f32, bool) -> M,
    pub on_color_hex_input: fn(String) -> M,
    pub on_color_picker_confirm: M,
    pub on_color_picker_cancel: M,
    pub on_set_close_to_tray: fn(bool) -> M,
    pub on_toggle_desktop_lyrics: M,
    pub on_desktop_lyrics_font_change: fn(u32) -> M,
    pub on_desktop_lyrics_font_release: M,
    pub on_set_as_default: M,
    pub on_refresh_default_apps: M,
    pub on_add_music_folder: M,
    pub on_remove_music_folder: fn(String) -> M,
    pub on_rescan_music: M,
    pub on_add_lyric_folder: M,
    pub on_remove_lyric_folder: fn(String) -> M,
    pub on_rescan_lyrics: M,
    pub on_clear_list_click: M,
    pub on_toggle_eq_bypass: M,
    pub on_apply_eq_preset: fn(String) -> M,
    pub on_delete_eq_preset: fn(String) -> M,
    pub on_start_save_eq_preset: M,
    pub on_eq_preset_input: fn(String) -> M,
    pub on_eq_preset_confirm: M,
    pub on_eq_preset_cancel: M,
    pub on_eq_band_change: fn(usize, f64, bool) -> M,
    pub on_eq_reset_flat: M,
    pub on_toggle_global_hotkeys: M,
    pub on_toggle_media_keys: M,
    pub on_start_record_shortcut: fn(ShortcutAction, ShortcutScope) -> M,
    pub on_clear_shortcut: fn(ShortcutAction, ShortcutScope) -> M,
    pub on_reset_shortcuts: M,
    pub on_set_language: fn(&'static str) -> M,
    pub on_toggle_plugin: fn(String) -> M,
    pub on_toggle_plugin_expanded: fn(String) -> M,
    pub on_plugin_config_change: fn(String, String, String) -> M,
    pub on_pick_plugin_dir: fn(String, String) -> M,
    pub on_import_plugin_zip: M,
    pub on_install_preset_plugin: fn(String) -> M,
    pub on_check_preset_plugin_update: fn(String) -> M,
    pub on_uninstall_plugin: fn(String) -> M,
    pub on_open_theme_gallery: fn(String) -> M,
    pub on_close_theme_gallery: M,
    pub on_theme_gallery_filter_changed: fn(ThemeGalleryFilter) -> M,
    pub on_select_plugin_theme: fn(String, String) -> M,
    pub on_pick_plugin_accent: fn(String, String) -> M,
    pub on_reset_plugin_accent: fn(String, String) -> M,
    pub on_reset_plugin_theme: M,
    pub on_open_plugins_dir: M,
    pub on_refresh_plugins: M,
    pub on_toggle_auto_check_updates: M,
    pub on_check_updates: M,
    pub on_start_update_download: M,
    pub on_open_release_notes: M,
    pub on_scroll: M,
}

/// 26×26 锥形彩虹自定义取色圆环 Canvas
struct RainbowRingCanvas {
    inner_bg: Color,
    is_custom_active: bool,
    accent: Color,
}

impl<M> canvas::Program<M> for RainbowRingCanvas {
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
        let cx = bounds.width * 0.5;
        let cy = bounds.height * 0.5;
        let r_outer = 12.0_f32;
        let segs = 24usize;
        for i in 0..segs {
            let a0 = (i as f32 / segs as f32) * std::f32::consts::TAU;
            let a1 = ((i + 1) as f32 / segs as f32) * std::f32::consts::TAU;
            let hue = (i as f32 / segs as f32) * 360.0;
            let col = hue_to_color(hue);
            let wedge = Path::new(|b| {
                b.move_to(Point::new(cx, cy));
                b.line_to(Point::new(cx + r_outer * a0.cos(), cy + r_outer * a0.sin()));
                b.line_to(Point::new(cx + r_outer * a1.cos(), cy + r_outer * a1.sin()));
                b.close();
            });
            frame.fill(&wedge, col);
        }
        let inner = Path::circle(Point::new(cx, cy), 8.0);
        frame.fill(
            &inner,
            if self.is_custom_active {
                self.accent
            } else {
                self.inner_bg
            },
        );
        vec![frame.into_geometry()]
    }
}

/// HSV (h: 0..360, s: 0..1, v: 0..1) 转 `#rrggbb` 十六进制颜色
pub fn hsv_to_hex(h: f32, s: f32, v: f32) -> String {
    let h = h.rem_euclid(360.0);
    let s = s.clamp(0.0, 1.0);
    let v = v.clamp(0.0, 1.0);
    let c = v * s;
    let x = c * (1.0 - ((h / 60.0) % 2.0 - 1.0).abs());
    let m = v - c;
    let (r1, g1, b1) = match (h / 60.0).floor() as i32 {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    let r = ((r1 + m) * 255.0).round().clamp(0.0, 255.0) as u8;
    let g = ((g1 + m) * 255.0).round().clamp(0.0, 255.0) as u8;
    let b = ((b1 + m) * 255.0).round().clamp(0.0, 255.0) as u8;
    format!("#{r:02x}{g:02x}{b:02x}")
}

/// `#rrggbb` 十六进制颜色转 HSV (h: 0..360, s: 0..1, v: 0..1)
pub fn hex_to_hsv(hex: &str) -> (f32, f32, f32) {
    let col = hex_to_color(hex);
    let r = col.r;
    let g = col.g;
    let b = col.b;
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let d = max - min;
    let h = if d <= 1e-6 {
        0.0
    } else if (max - r).abs() <= 1e-6 {
        60.0 * (((g - b) / d).rem_euclid(6.0))
    } else if (max - g).abs() <= 1e-6 {
        60.0 * ((b - r) / d + 2.0)
    } else {
        60.0 * ((r - g) / d + 4.0)
    };
    let s = if max <= 1e-6 { 0.0 } else { d / max };
    (h.clamp(0.0, 360.0), s.clamp(0.0, 1.0), max.clamp(0.0, 1.0))
}

/// 纯高饱和度色相转 Color（用于 2D SV 色板右上角纯色）
fn pure_hue_color(h: f32) -> Color {
    let h = h.rem_euclid(360.0);
    let x = 1.0 - ((h / 60.0) % 2.0 - 1.0).abs();
    let (r, g, b) = match (h / 60.0).floor() as i32 {
        0 => (1.0, x, 0.0),
        1 => (x, 1.0, 0.0),
        2 => (0.0, 1.0, x),
        3 => (0.0, x, 1.0),
        4 => (x, 0.0, 1.0),
        _ => (1.0, 0.0, x),
    };
    Color::from_rgb(r, g, b)
}

#[derive(Default)]
struct PickerDragState {
    mouse_down: bool,
    touch_finger: Option<touch::Finger>,
}

/// 现代 2D 饱和度/明度色板 Canvas（支持鼠标与触摸全区域 2D 实时拖动）
struct SvSquareCanvas<M> {
    hue: f32,
    sat: f32,
    val: f32,
    dragging: bool,
    on_change: fn(f32, f32, bool) -> M,
}

impl<M: Clone> canvas::Program<M> for SvSquareCanvas<M> {
    type State = PickerDragState;

    fn update(
        &self,
        state: &mut Self::State,
        event: canvas::Event,
        bounds: Rectangle,
        cursor: mouse::Cursor,
    ) -> (event::Status, Option<M>) {
        let sv_from_pos = |pos: Point| -> (f32, f32) {
            let s = ((pos.x - bounds.x) / bounds.width.max(1.0)).clamp(0.0, 1.0);
            let v = 1.0 - ((pos.y - bounds.y) / bounds.height.max(1.0)).clamp(0.0, 1.0);
            (s, v)
        };
        match event {
            canvas::Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) => {
                if let Some(pos) = cursor.position() {
                    if bounds.contains(pos) {
                        state.mouse_down = true;
                        let (s, v) = sv_from_pos(pos);
                        return (event::Status::Captured, Some((self.on_change)(s, v, true)));
                    }
                }
            }
            canvas::Event::Mouse(mouse::Event::CursorMoved { position })
                if state.mouse_down || self.dragging =>
            {
                let pos = cursor.position().unwrap_or(position);
                let (s, v) = sv_from_pos(pos);
                return (event::Status::Captured, Some((self.on_change)(s, v, true)));
            }
            canvas::Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left))
                if state.mouse_down || self.dragging =>
            {
                state.mouse_down = false;
                let (s, v) = cursor
                    .position()
                    .map(sv_from_pos)
                    .unwrap_or((self.sat, self.val));
                return (event::Status::Captured, Some((self.on_change)(s, v, false)));
            }
            canvas::Event::Touch(touch::Event::FingerPressed { id, position })
                if bounds.contains(position) =>
            {
                state.touch_finger = Some(id);
                let (s, v) = sv_from_pos(position);
                return (event::Status::Captured, Some((self.on_change)(s, v, true)));
            }
            canvas::Event::Touch(touch::Event::FingerMoved { id, position })
                if state.touch_finger == Some(id) || self.dragging =>
            {
                let (s, v) = sv_from_pos(position);
                return (event::Status::Captured, Some((self.on_change)(s, v, true)));
            }
            canvas::Event::Touch(
                touch::Event::FingerLifted { id, position }
                | touch::Event::FingerLost { id, position },
            ) if state.touch_finger == Some(id) || self.dragging => {
                state.touch_finger = None;
                let (s, v) = sv_from_pos(position);
                return (event::Status::Captured, Some((self.on_change)(s, v, false)));
            }
            _ => {}
        }
        (event::Status::Ignored, None)
    }

    fn mouse_interaction(
        &self,
        state: &Self::State,
        bounds: Rectangle,
        cursor: mouse::Cursor,
    ) -> mouse::Interaction {
        if state.mouse_down || self.dragging || cursor.is_over(bounds) {
            mouse::Interaction::Crosshair
        } else {
            mouse::Interaction::default()
        }
    }

    fn draw(
        &self,
        _state: &Self::State,
        renderer: &Renderer,
        _theme: &Theme,
        bounds: Rectangle,
        _cursor: mouse::Cursor,
    ) -> Vec<Geometry> {
        let mut frame = Frame::new(renderer, bounds.size());
        let w = bounds.width.max(1.0);
        let h = bounds.height.max(1.0);
        let rect = Path::rounded_rectangle(Point::ORIGIN, Size::new(w, h), 8.0.into());

        // 水平白 -> 纯高饱和色相渐变
        let pure = pure_hue_color(self.hue);
        let h_grad = canvas::gradient::Linear::new(Point::new(0.0, 0.0), Point::new(w, 0.0))
            .add_stop(0.0, Color::WHITE)
            .add_stop(1.0, pure);
        frame.fill(&rect, Gradient::Linear(h_grad));

        // 垂直透明 -> 纯黑明度遮罩
        let v_grad = canvas::gradient::Linear::new(Point::new(0.0, 0.0), Point::new(0.0, h))
            .add_stop(0.0, Color::from_rgba(0.0, 0.0, 0.0, 0.0))
            .add_stop(1.0, Color::BLACK);
        frame.fill(&rect, Gradient::Linear(v_grad));

        // 选中取色圆环指示器
        let px = (self.sat.clamp(0.0, 1.0) * w).clamp(6.0, (w - 6.0).max(6.0));
        let py = ((1.0 - self.val.clamp(0.0, 1.0)) * h).clamp(6.0, (h - 6.0).max(6.0));
        let outer = Path::circle(Point::new(px, py), 7.0);
        frame.stroke(
            &outer,
            Stroke::default()
                .with_color(Color::from_rgba(0.0, 0.0, 0.0, 0.35))
                .with_width(1.5),
        );
        let ring = Path::circle(Point::new(px, py), 6.0);
        frame.stroke(
            &ring,
            Stroke::default().with_color(Color::WHITE).with_width(2.0),
        );

        vec![frame.into_geometry()]
    }
}

/// 现代水平彩虹色相条 Canvas（支持鼠标与触摸实时拖动）
struct HueSliderCanvas<M> {
    hue: f32,
    dragging: bool,
    on_change: fn(f32, bool) -> M,
}

impl<M: Clone> canvas::Program<M> for HueSliderCanvas<M> {
    type State = PickerDragState;

    fn update(
        &self,
        state: &mut Self::State,
        event: canvas::Event,
        bounds: Rectangle,
        cursor: mouse::Cursor,
    ) -> (event::Status, Option<M>) {
        let hue_from_x = |x: f32| -> f32 {
            let ratio = ((x - bounds.x) / bounds.width.max(1.0)).clamp(0.0, 1.0);
            ratio * 360.0
        };
        match event {
            canvas::Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) => {
                if let Some(pos) = cursor.position() {
                    if bounds.contains(pos) {
                        state.mouse_down = true;
                        return (
                            event::Status::Captured,
                            Some((self.on_change)(hue_from_x(pos.x), true)),
                        );
                    }
                }
            }
            canvas::Event::Mouse(mouse::Event::CursorMoved { position })
                if state.mouse_down || self.dragging =>
            {
                let pos = cursor.position().unwrap_or(position);
                return (
                    event::Status::Captured,
                    Some((self.on_change)(hue_from_x(pos.x), true)),
                );
            }
            canvas::Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left))
                if state.mouse_down || self.dragging =>
            {
                state.mouse_down = false;
                let h = cursor
                    .position()
                    .map(|p| hue_from_x(p.x))
                    .unwrap_or(self.hue);
                return (event::Status::Captured, Some((self.on_change)(h, false)));
            }
            canvas::Event::Touch(touch::Event::FingerPressed { id, position })
                if bounds.contains(position) =>
            {
                state.touch_finger = Some(id);
                return (
                    event::Status::Captured,
                    Some((self.on_change)(hue_from_x(position.x), true)),
                );
            }
            canvas::Event::Touch(touch::Event::FingerMoved { id, position })
                if state.touch_finger == Some(id) || self.dragging =>
            {
                return (
                    event::Status::Captured,
                    Some((self.on_change)(hue_from_x(position.x), true)),
                );
            }
            canvas::Event::Touch(
                touch::Event::FingerLifted { id, position }
                | touch::Event::FingerLost { id, position },
            ) if state.touch_finger == Some(id) || self.dragging => {
                state.touch_finger = None;
                return (
                    event::Status::Captured,
                    Some((self.on_change)(hue_from_x(position.x), false)),
                );
            }
            _ => {}
        }
        (event::Status::Ignored, None)
    }

    fn mouse_interaction(
        &self,
        state: &Self::State,
        bounds: Rectangle,
        cursor: mouse::Cursor,
    ) -> mouse::Interaction {
        if state.mouse_down || self.dragging || cursor.is_over(bounds) {
            mouse::Interaction::Pointer
        } else {
            mouse::Interaction::default()
        }
    }

    fn draw(
        &self,
        _state: &Self::State,
        renderer: &Renderer,
        _theme: &Theme,
        bounds: Rectangle,
        _cursor: mouse::Cursor,
    ) -> Vec<Geometry> {
        let mut frame = Frame::new(renderer, bounds.size());
        let w = bounds.width.max(1.0);
        let cy = bounds.height * 0.5;
        let bar_h = 12.0_f32;
        let bar = Path::rounded_rectangle(
            Point::new(0.0, cy - bar_h * 0.5),
            Size::new(w, bar_h),
            6.0.into(),
        );
        let grad = canvas::gradient::Linear::new(Point::new(0.0, 0.0), Point::new(w, 0.0))
            .add_stop(0.0 / 6.0, Color::from_rgb(1.0, 0.0, 0.0))
            .add_stop(1.0 / 6.0, Color::from_rgb(1.0, 1.0, 0.0))
            .add_stop(2.0 / 6.0, Color::from_rgb(0.0, 1.0, 0.0))
            .add_stop(3.0 / 6.0, Color::from_rgb(0.0, 1.0, 1.0))
            .add_stop(4.0 / 6.0, Color::from_rgb(0.0, 0.0, 1.0))
            .add_stop(5.0 / 6.0, Color::from_rgb(1.0, 0.0, 1.0))
            .add_stop(1.0, Color::from_rgb(1.0, 0.0, 0.0));
        frame.fill(&bar, Gradient::Linear(grad));

        let thumb_r = 7.5_f32;
        let tx =
            ((self.hue.rem_euclid(360.0) / 360.0) * w).clamp(thumb_r, (w - thumb_r).max(thumb_r));
        let outer = Path::circle(Point::new(tx, cy), thumb_r + 1.0);
        frame.fill(&outer, Color::from_rgba(0.0, 0.0, 0.0, 0.28));
        let thumb = Path::circle(Point::new(tx, cy), thumb_r);
        frame.fill(&thumb, pure_hue_color(self.hue));
        frame.stroke(
            &thumb,
            Stroke::default().with_color(Color::WHITE).with_width(2.0),
        );

        vec![frame.into_geometry()]
    }
}

fn hue_to_color(h: f32) -> Color {
    let c = 0.85_f32;
    let x = c * (1.0 - ((h / 60.0) % 2.0 - 1.0).abs());
    let m = 0.12_f32;
    let (r, g, b) = if h < 60.0 {
        (c, x, 0.0)
    } else if h < 120.0 {
        (x, c, 0.0)
    } else if h < 180.0 {
        (0.0, c, x)
    } else if h < 240.0 {
        (0.0, x, c)
    } else if h < 300.0 {
        (x, 0.0, c)
    } else {
        (c, 0.0, x)
    };
    Color::from_rgb(r + m, g + m, b + m)
}

/// 10 段竖向均衡器推子 Canvas（每列 6×112 轨道、50% 中心基准线、上下延伸填充柱、16×8→19×10 拇指）
struct EqFadersCanvas<M> {
    palette: UiPalette,
    enabled: bool,
    gains: [f64; 10],
    focused_band: Option<usize>,
    dragging_band: Option<usize>,
    on_band_change: fn(usize, f64, bool) -> M,
}

#[derive(Default)]
struct EqFadersState {
    hovered_band: Option<usize>,
}

impl<M: Clone> canvas::Program<M> for EqFadersCanvas<M> {
    type State = EqFadersState;

    fn update(
        &self,
        state: &mut Self::State,
        event: canvas::Event,
        bounds: Rectangle,
        cursor: mouse::Cursor,
    ) -> (event::Status, Option<M>) {
        if !self.enabled {
            state.hovered_band = None;
            return (event::Status::Ignored, None);
        }

        let col_w = (bounds.width / 10.0).max(1.0);
        let track_top = 24.0_f32;
        let track_h = 112.0_f32;

        let band_from_x =
            |x: f32| -> usize { (((x - bounds.x) / col_w).floor() as isize).clamp(0, 9) as usize };
        let gain_from_y = |y: f32| -> f64 {
            let rel_y = (y - bounds.y - track_top).clamp(0.0, track_h);
            let ratio = rel_y / track_h; // 顶部 0.0 (+12dB)，底部 1.0 (-12dB)
            let raw = percent_to_gain(ratio as f64);
            (raw * 2.0).round() / 2.0 // 0.5 dB 步进对齐
        };

        match event {
            canvas::Event::Mouse(mouse::Event::CursorMoved { position }) => {
                state.hovered_band = if bounds.contains(position) {
                    Some(band_from_x(position.x))
                } else {
                    None
                };
                if let Some(band) = self.dragging_band {
                    let g = gain_from_y(position.y);
                    return (
                        event::Status::Captured,
                        Some((self.on_band_change)(band, g, true)),
                    );
                }
            }
            canvas::Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) => {
                if let Some(pos) = cursor.position() {
                    if bounds.contains(pos) {
                        let band = band_from_x(pos.x);
                        let g = gain_from_y(pos.y);
                        return (
                            event::Status::Captured,
                            Some((self.on_band_change)(band, g, true)),
                        );
                    }
                }
            }
            canvas::Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) => {
                if let Some(band) = self.dragging_band {
                    let g = cursor
                        .position()
                        .map(|p| gain_from_y(p.y))
                        .unwrap_or(self.gains[band]);
                    return (
                        event::Status::Captured,
                        Some((self.on_band_change)(band, g, false)),
                    );
                }
            }
            canvas::Event::Touch(touch::Event::FingerPressed { position, .. }) => {
                if bounds.contains(position) {
                    let band = band_from_x(position.x);
                    let g = gain_from_y(position.y);
                    state.hovered_band = Some(band);
                    return (
                        event::Status::Captured,
                        Some((self.on_band_change)(band, g, true)),
                    );
                }
            }
            canvas::Event::Touch(touch::Event::FingerMoved { position, .. }) => {
                if let Some(band) = self.dragging_band {
                    let g = gain_from_y(position.y);
                    return (
                        event::Status::Captured,
                        Some((self.on_band_change)(band, g, true)),
                    );
                }
            }
            canvas::Event::Touch(
                touch::Event::FingerLifted { position, .. }
                | touch::Event::FingerLost { position, .. },
            ) => {
                if let Some(band) = self.dragging_band {
                    state.hovered_band = None;
                    let g = gain_from_y(position.y);
                    return (
                        event::Status::Captured,
                        Some((self.on_band_change)(band, g, false)),
                    );
                }
            }
            _ => {}
        }
        (event::Status::Ignored, None)
    }

    fn mouse_interaction(
        &self,
        state: &Self::State,
        _bounds: Rectangle,
        _cursor: mouse::Cursor,
    ) -> mouse::Interaction {
        if self.enabled && (state.hovered_band.is_some() || self.dragging_band.is_some()) {
            mouse::Interaction::Pointer
        } else {
            mouse::Interaction::default()
        }
    }

    fn draw(
        &self,
        state: &Self::State,
        renderer: &Renderer,
        _theme: &Theme,
        bounds: Rectangle,
        _cursor: mouse::Cursor,
    ) -> Vec<Geometry> {
        let mut frame = Frame::new(renderer, bounds.size());
        let p = self.palette;
        let alpha = if self.enabled { 1.0 } else { 0.45 };
        let col_w = bounds.width / 10.0;
        let track_w = 6.0_f32;
        let track_top = 24.0_f32;
        let track_h = 112.0_f32;
        let mid_y = track_top + track_h * 0.5;

        for (i, &freq) in BAND_FREQUENCIES.iter().enumerate() {
            let cx = col_w * (i as f32 + 0.5);
            let gain = self.gains[i];
            let pct = (gain_to_percent(gain) / 100.0).clamp(0.0, 1.0); // 顶部 0.0 (+12dB) .. 底部 1.0 (-12dB)
            let thumb_y = track_top + pct * track_h;
            let active = self.enabled
                && (state.hovered_band == Some(i)
                    || self.dragging_band == Some(i)
                    || self.focused_band == Some(i));

            // 顶部实时分贝文本
            frame.fill_text(CanvasText {
                content: format_gain(gain),
                position: Point::new(cx, 10.0),
                color: scale_alpha(if active { p.accent } else { p.text_secondary }, alpha),
                size: 10.0.into(),
                font: Font::with_name("Segoe UI"),
                horizontal_alignment: iced::alignment::Horizontal::Center,
                vertical_alignment: iced::alignment::Vertical::Center,
                ..Default::default()
            });

            // 6×112 竖向底轨（半径 2.5 避免 radius == track_w/2 退化）
            let rail = Path::rounded_rectangle(
                Point::new(cx - track_w * 0.5, track_top),
                Size::new(track_w, track_h),
                2.5.into(),
            );
            frame.fill(&rail, scale_alpha(p.track_bg, alpha));

            // 50% 中心基准横线
            let center_line = Path::line(Point::new(cx - 8.0, mid_y), Point::new(cx + 8.0, mid_y));
            frame.stroke(
                &center_line,
                Stroke::default()
                    .with_color(scale_alpha(p.border_strong, alpha))
                    .with_width(1.0),
            );

            // 从 50% 中心向上/向下延伸的 accent 填充柱
            let fill_top = thumb_y.min(mid_y);
            let fill_h = (thumb_y - mid_y).abs();
            if fill_h > 0.5 {
                let bar_r = 2.5_f32.min(fill_h * 0.45).into();
                let bar = Path::rounded_rectangle(
                    Point::new(cx - track_w * 0.5, fill_top),
                    Size::new(track_w, fill_h),
                    bar_r,
                );
                frame.fill(&bar, scale_alpha(p.accent, alpha));
            }

            // 拇指横块（常态 16×8，悬停/拖动 19×10）
            let (tw, th) = if active {
                (19.0_f32, 10.0_f32)
            } else {
                (16.0_f32, 8.0_f32)
            };
            let thumb = Path::rounded_rectangle(
                Point::new(cx - tw * 0.5, thumb_y - th * 0.5),
                Size::new(tw, th),
                3.0.into(),
            );
            frame.fill(&thumb, scale_alpha(p.accent, alpha));

            // 底部频点标签
            frame.fill_text(CanvasText {
                content: format_band_label(freq),
                position: Point::new(cx, track_top + track_h + 16.0),
                color: scale_alpha(p.text_tertiary, alpha),
                size: 10.0.into(),
                font: Font::with_name("Segoe UI"),
                horizontal_alignment: iced::alignment::Horizontal::Center,
                vertical_alignment: iced::alignment::Vertical::Center,
                ..Default::default()
            });
        }

        vec![frame.into_geometry()]
    }
}

/// 渲染设置页主视图
pub fn view<'a, M: Clone + 'a>(
    props: SettingsViewProps<'a>,
    cb: SettingsViewCallbacks<M>,
) -> Element<'a, M> {
    let p = props.palette;
    let t = props.texts;

    // 顶部 44px 返回栏
    let back_btn = button(
        container(icon_svg(IconKind::BackArrow, 16.0, p.text_secondary))
            .width(28.0)
            .height(28.0)
            .align_x(Alignment::Center)
            .align_y(Alignment::Center),
    )
    .padding(0)
    .style(move |_theme: &Theme, status: button::Status| {
        let h = matches!(status, button::Status::Hovered | button::Status::Pressed);
        button::Style {
            background: if h {
                Some(Background::Color(p.hover))
            } else {
                None
            },
            text_color: if h { p.text_primary } else { p.text_secondary },
            border: Border {
                radius: 6.0.into(),
                ..Default::default()
            },
            shadow: Shadow::default(),
        }
    })
    .on_press(cb.on_back.clone());

    let header = column![
        container(
            row![
                back_btn,
                text(t.settings_title)
                    .size(crate::ui::theme::fs(13.0))
                    .font(font_semibold())
                    .color(p.text_primary),
            ]
            .spacing(8)
            .align_y(Alignment::Center),
        )
        .width(Length::Fill)
        .height(43.0)
        .padding([0, 14])
        .align_y(Alignment::Center),
        container(Space::with_height(1.0))
            .width(Length::Fill)
            .height(1.0)
            .style(move |_theme: &Theme| container::Style {
                background: Some(Background::Color(p.border)),
                ..Default::default()
            }),
    ];

    // 左侧 130px 导航栏
    let nav_items = [
        (SettingsTab::General, t.general),
        (SettingsTab::DefaultApps, t.default_apps),
        (SettingsTab::Library, t.library),
        (SettingsTab::Sound, t.sound),
        (SettingsTab::Shortcuts, t.shortcuts),
        (SettingsTab::Language, t.language),
        (SettingsTab::Plugins, t.plugins),
    ];
    let mut nav_col = column![].spacing(2).width(Length::Fill);
    for (tab, label) in nav_items {
        let active = props.active_tab == tab;
        let tab_label: Element<'a, M> = if active {
            gradient_text(label, 12.0, p.brand_from, p.brand_to, font_regular())
        } else {
            text(label)
                .size(crate::ui::theme::fs(12.0))
                .color(p.text_secondary)
                .into()
        };
        let btn = nav_item_button(
            p,
            tab_label,
            32.0,
            12.0,
            6.0,
            active,
            (cb.on_select_tab)(tab),
        );
        nav_col = nav_col.push(btn);
    }

    let left_nav = container(nav_col)
        .width(130.0)
        .height(Length::Fill)
        .padding(10)
        .style(move |_theme: &Theme| container::Style {
            background: Some(Background::Color(p.bg_secondary)),
            ..Default::default()
        });

    let nav_divider = container(Space::with_width(1.0))
        .width(1.0)
        .height(Length::Fill)
        .style(move |_theme: &Theme| container::Style {
            background: Some(Background::Color(p.border)),
            ..Default::default()
        });

    // 右侧内容区
    let tab_content: Element<'a, M> = match props.active_tab {
        SettingsTab::General => view_general(&props, &cb),
        SettingsTab::DefaultApps => view_default_apps(&props, &cb),
        SettingsTab::Library => view_library(&props, &cb),
        SettingsTab::Sound => view_sound(&props, &cb),
        SettingsTab::Shortcuts => view_shortcuts(&props, &cb),
        SettingsTab::Language => view_language(&props, &cb),
        SettingsTab::Plugins => {
            if let Some(gallery_pid) = props.theme_gallery_plugin_id {
                view_theme_gallery(&props, &cb, gallery_pid)
            } else {
                view_plugins(&props, &cb)
            }
        }
    };

    let on_scroll_msg = cb.on_scroll;
    let right_scroll = touch_scroll(
        auto_hide_scroll(
            p,
            container(tab_content).width(Length::Fill).padding([20, 24]),
            props.scrollbar_visible,
            8.0,
        )
        .id(iced::widget::scrollable::Id::new("settings-right-scroll"))
        .on_scroll(move |_| on_scroll_msg.clone()),
        props.eq_dragging_band.is_none()
            && !props.color_picker_dragging_sv
            && !props.color_picker_dragging_hue
            && !props.font_picker_open,
    );

    let body = row![left_nav, nav_divider, right_scroll]
        .width(Length::Fill)
        .height(Length::Fill);

    let base_page: Element<'a, M> = pointer_blocker(
        column![header, body]
            .width(Length::Fill)
            .height(Length::Fill),
        props.color_picker_open || props.font_picker_open,
    );

    if props.color_picker_open {
        let (h, s, v) = props.color_picker_hsv;
        let preview_hex = hsv_to_hex(h, s, v);
        let preview_col = hex_to_color(&preview_hex);

        let sv_canvas = Canvas::new(SvSquareCanvas {
            hue: h,
            sat: s,
            val: v,
            dragging: props.color_picker_dragging_sv,
            on_change: cb.on_color_sv_change,
        })
        .width(264.0)
        .height(160.0);

        let hue_canvas = Canvas::new(HueSliderCanvas {
            hue: h,
            dragging: props.color_picker_dragging_hue,
            on_change: cb.on_color_hue_change,
        })
        .width(264.0)
        .height(22.0);

        let preview_dot = container(Space::with_width(0.0))
            .width(26.0)
            .height(26.0)
            .style(move |_theme: &Theme| container::Style {
                background: Some(Background::Color(preview_col)),
                border: Border {
                    color: p.border,
                    width: 1.0,
                    radius: 7.0.into(),
                },
                ..Default::default()
            });

        let hex_input = text_input("#8b5cf6", props.color_picker_hex)
            .on_input(cb.on_color_hex_input)
            .on_submit(cb.on_color_picker_confirm.clone())
            .font(crate::ui::theme::font_regular())
            .size(crate::ui::theme::fs(12.0))
            .padding([6, 8])
            .width(104.0)
            .style(move |_theme: &Theme, status: text_input::Status| {
                let focused = matches!(status, text_input::Status::Focused);
                text_input::Style {
                    background: Background::Color(p.bg_primary),
                    border: Border {
                        color: if focused { p.accent } else { p.border },
                        width: 1.0,
                        radius: 6.0.into(),
                    },
                    icon: p.text_tertiary,
                    placeholder: p.text_tertiary,
                    value: p.text_primary,
                    selection: p.accent_soft,
                }
            });

        let done_btn = button(
            container(icon_svg(IconKind::Check, 15.0, p.accent))
                .width(28.0)
                .height(28.0)
                .align_x(Alignment::Center)
                .align_y(Alignment::Center),
        )
        .padding(0)
        .style(move |_theme: &Theme, status: button::Status| {
            let hovered = matches!(status, button::Status::Hovered | button::Status::Pressed);
            button::Style {
                background: Some(Background::Color(if hovered {
                    p.accent_soft
                } else {
                    p.bg_primary
                })),
                text_color: p.accent,
                border: Border {
                    color: p.border,
                    width: 1.0,
                    radius: 6.0.into(),
                },
                shadow: Shadow::default(),
            }
        })
        .on_press(cb.on_color_picker_confirm);

        let picker_header = row![
            text(t.custom_color)
                .size(crate::ui::theme::fs(12.0))
                .font(font_semibold())
                .color(p.text_primary)
                .width(Length::Fill),
            button(
                container(icon_svg(IconKind::Cross, 14.0, p.text_secondary))
                    .width(24.0)
                    .height(24.0)
                    .align_x(Alignment::Center)
                    .align_y(Alignment::Center),
            )
            .padding(0)
            .style(move |_theme: &Theme, status: button::Status| {
                let hovered = matches!(status, button::Status::Hovered | button::Status::Pressed);
                button::Style {
                    background: if hovered {
                        Some(Background::Color(p.hover))
                    } else {
                        None
                    },
                    text_color: p.text_secondary,
                    border: Border {
                        radius: 5.0.into(),
                        ..Default::default()
                    },
                    shadow: Shadow::default(),
                }
            })
            .on_press(cb.on_color_picker_cancel.clone()),
        ]
        .align_y(Alignment::Center)
        .width(264.0);

        let picker_footer = row![
            preview_dot,
            hex_input,
            Space::with_width(Length::Fill),
            done_btn,
        ]
        .spacing(8)
        .align_y(Alignment::Center)
        .width(264.0);

        let picker_card = container(
            column![picker_header, sv_canvas, hue_canvas, picker_footer]
                .spacing(12)
                .align_x(Alignment::Start),
        )
        .padding(14)
        .style(move |_theme: &Theme| container::Style {
            background: Some(Background::Color(p.bg_elevated)),
            border: Border {
                color: p.border,
                width: 1.0,
                radius: 12.0.into(),
            },
            ..Default::default()
        });

        let backdrop = button(Space::new(Length::Fill, Length::Fill))
            .width(Length::Fill)
            .height(Length::Fill)
            .padding(0)
            .style(|_theme: &Theme, _status: button::Status| button::Style {
                background: Some(Background::Color(Color::from_rgba(0.0, 0.0, 0.0, 0.28))),
                ..Default::default()
            })
            .on_press(cb.on_color_picker_cancel);

        let centered_modal = container(picker_card)
            .width(Length::Fill)
            .height(Length::Fill)
            .align_x(Alignment::Center)
            .align_y(Alignment::Center);

        stack![base_page, backdrop, centered_modal]
            .width(Length::Fill)
            .height(Length::Fill)
            .into()
    } else if props.font_picker_open {
        let close_btn = button(
            container(icon_svg(IconKind::Cross, 14.0, p.text_secondary))
                .width(24.0)
                .height(24.0)
                .align_x(Alignment::Center)
                .align_y(Alignment::Center),
        )
        .padding(0)
        .style(move |_theme: &Theme, status: button::Status| {
            let h = matches!(status, button::Status::Hovered | button::Status::Pressed);
            button::Style {
                background: if h {
                    Some(Background::Color(p.hover))
                } else {
                    None
                },
                text_color: if h { p.text_primary } else { p.text_secondary },
                border: Border {
                    radius: 5.0.into(),
                    ..Default::default()
                },
                shadow: Shadow::default(),
            }
        })
        .on_press(cb.on_close_font_picker.clone());

        let modal_header = row![
            text(t.font_modal_title)
                .size(crate::ui::theme::fs(13.0))
                .font(font_semibold())
                .color(p.text_primary)
                .width(Length::Fill),
            close_btn,
        ]
        .align_y(Alignment::Center);

        let search_input = text_input(t.font_search_placeholder, props.font_search)
            .id(font_search_input_id())
            .on_input(cb.on_font_search_input)
            .font(crate::ui::theme::font_regular())
            .size(crate::ui::theme::fs(12.0))
            .padding([7, 10])
            .width(Length::Fill)
            .style(move |_theme: &Theme, status: text_input::Status| {
                let focused = matches!(status, text_input::Status::Focused);
                text_input::Style {
                    background: Background::Color(p.bg_primary),
                    border: Border {
                        color: if focused { p.accent } else { p.border },
                        width: 1.0,
                        radius: 6.0.into(),
                    },
                    icon: p.text_tertiary,
                    placeholder: p.text_tertiary,
                    value: p.text_primary,
                    selection: p.accent_soft,
                }
            });

        let mut font_list = column![].spacing(3).width(Length::Fill);
        if props.default_font_matches {
            let is_default = props.font_family.is_none();
            font_list = font_list.push(font_option_row(
                p,
                t.font_default.to_string(),
                is_default,
                (cb.on_select_font)(None),
            ));
        }
        for &idx in props.filtered_font_indices {
            let Some(item) = props.system_fonts.get(idx) else {
                continue;
            };
            let label = item.label();
            let selected = props
                .font_family
                .is_some_and(|cur| cur.eq_ignore_ascii_case(&item.family));
            font_list = font_list.push(font_option_row(
                p,
                label,
                selected,
                (cb.on_select_font)(Some(item.family.clone())),
            ));
        }

        let font_scroll = container(touch_scroll(
            auto_hide_scroll(
                p,
                container(font_list).padding(4).width(Length::Fill),
                true,
                4.0,
            )
            .id(iced::widget::scrollable::Id::new("settings-font-scroll"))
            .height(Length::Fixed(280.0)),
            true,
        ))
        .width(Length::Fill)
        .style(move |_theme: &Theme| container::Style {
            background: Some(Background::Color(p.bg_primary)),
            border: Border {
                color: p.border,
                width: 1.0,
                radius: 7.0.into(),
            },
            ..Default::default()
        });

        let font_card = container(
            column![
                modal_header,
                search_input,
                font_scroll,
                text(t.font_hint)
                    .size(crate::ui::theme::fs(11.0))
                    .color(p.text_tertiary),
            ]
            .spacing(10),
        )
        .width(Length::Fixed(400.0))
        .padding(14)
        .style(move |_theme: &Theme| container::Style {
            background: Some(Background::Color(p.bg_elevated)),
            border: Border {
                color: p.border,
                width: 1.0,
                radius: 12.0.into(),
            },
            ..Default::default()
        });

        let backdrop = button(Space::new(Length::Fill, Length::Fill))
            .width(Length::Fill)
            .height(Length::Fill)
            .padding(0)
            .style(|_theme: &Theme, _status: button::Status| button::Style {
                background: Some(Background::Color(Color::from_rgba(0.0, 0.0, 0.0, 0.28))),
                ..Default::default()
            })
            .on_press(cb.on_close_font_picker);

        let centered_modal = container(font_card)
            .width(Length::Fill)
            .height(Length::Fill)
            .align_x(Alignment::Center)
            .align_y(Alignment::Center);

        stack![base_page, backdrop, centered_modal]
            .width(Length::Fill)
            .height(Length::Fill)
            .into()
    } else {
        // 始终保持顶层为 stack!，避免打开/关闭弹窗时切换根组件类型导致设置页滚动位置重置到顶部
        stack![base_page]
            .width(Length::Fill)
            .height(Length::Fill)
            .into()
    }
}

fn view_general<'a, M: Clone + 'a>(
    props: &SettingsViewProps<'a>,
    cb: &SettingsViewCallbacks<M>,
) -> Element<'a, M> {
    let p = props.palette;
    let t = props.texts;

    // 1. 应用信息与检查更新卡片
    let is_busy = matches!(
        props.update_status,
        UpdateUiStatus::Checking | UpdateUiStatus::Downloading { .. } | UpdateUiStatus::Launching
    );
    let check_label = if matches!(props.update_status, UpdateUiStatus::Checking) {
        t.checking_updates
    } else {
        t.check_updates
    };
    let mut check_btn = button(text(check_label).size(crate::ui::theme::fs(11.0)).color(
        if is_busy {
            p.text_tertiary
        } else {
            p.text_primary
        },
    ))
    .padding([4, 10])
    .style(move |_theme: &Theme, status| {
        let hovered = matches!(status, button::Status::Hovered) && !is_busy;
        button::Style {
            background: Some(Background::Color(if hovered {
                p.hover
            } else {
                p.bg_primary
            })),
            border: Border {
                color: if hovered { p.accent } else { p.border },
                width: 1.0,
                radius: 6.0.into(),
            },
            ..Default::default()
        }
    });
    if !is_busy {
        check_btn = check_btn.on_press(cb.on_check_updates.clone());
    }

    let mut about_col = column![
        row![
            text("FlashMusic")
                .size(crate::ui::theme::fs(14.0))
                .font(font_semibold())
                .color(p.text_primary),
            text(format!("v{CURRENT_VERSION}"))
                .size(crate::ui::theme::fs(11.0))
                .color(p.text_tertiary),
            Space::with_width(Length::Fill),
            check_btn,
        ]
        .spacing(8)
        .align_y(Alignment::Center),
        text(t.about_desc)
            .size(crate::ui::theme::fs(12.0))
            .color(p.text_secondary),
    ]
    .spacing(6);

    // 更新状态反馈区
    match props.update_status {
        UpdateUiStatus::Idle | UpdateUiStatus::Checking => {}
        UpdateUiStatus::UpToDate => {
            about_col = about_col.push(
                text(t.update_up_to_date)
                    .size(crate::ui::theme::fs(11.0))
                    .color(p.accent),
            );
        }
        UpdateUiStatus::Available(info) => {
            let mut action_row = row![
                text(t.update_available(&info.version))
                    .size(crate::ui::theme::fs(11.0))
                    .font(font_semibold())
                    .color(p.accent),
                Space::with_width(Length::Fill),
            ]
            .spacing(8)
            .align_y(Alignment::Center);

            if info.download_url.is_some() {
                let update_btn = button(
                    text(t.update_now)
                        .size(crate::ui::theme::fs(11.0))
                        .font(font_semibold())
                        .color(Color::WHITE),
                )
                .padding([4, 10])
                .on_press(cb.on_start_update_download.clone())
                .style(move |_theme: &Theme, status| button::Style {
                    background: Some(Background::Color(
                        if matches!(status, button::Status::Hovered) {
                            with_alpha(p.accent, 0.88)
                        } else {
                            p.accent
                        },
                    )),
                    border: Border {
                        radius: 6.0.into(),
                        ..Default::default()
                    },
                    ..Default::default()
                });
                action_row = action_row.push(update_btn);
            }

            let notes_btn = button(
                text(t.update_release_notes)
                    .size(crate::ui::theme::fs(11.0))
                    .color(p.text_secondary),
            )
            .padding([4, 8])
            .on_press(cb.on_open_release_notes.clone())
            .style(move |_theme: &Theme, status| button::Style {
                background: Some(Background::Color(
                    if matches!(status, button::Status::Hovered) {
                        p.hover
                    } else {
                        Color::TRANSPARENT
                    },
                )),
                border: Border {
                    color: p.border,
                    width: 1.0,
                    radius: 6.0.into(),
                },
                ..Default::default()
            });
            action_row = action_row.push(notes_btn);
            about_col = about_col.push(action_row);
        }
        UpdateUiStatus::Downloading {
            downloaded, total, ..
        } => {
            let (label, fill_portion) = if let Some(tot) = total.filter(|&v| v > 0) {
                let pct = ((*downloaded as f64 / tot as f64) * 100.0)
                    .round()
                    .clamp(0.0, 100.0) as u32;
                (t.update_downloading(pct), (pct as u16).max(1))
            } else {
                (t.update_downloading_unknown.to_string(), 30u16)
            };
            let rest_portion = 100u16.saturating_sub(fill_portion);
            let mut bar_row = row![container(Space::new(Length::Fill, Length::Fixed(4.0)))
                .width(Length::FillPortion(fill_portion))
                .style(move |_theme: &Theme| container::Style {
                    background: Some(Background::Color(p.accent)),
                    border: Border {
                        radius: 2.0.into(),
                        ..Default::default()
                    },
                    ..Default::default()
                })];
            if rest_portion > 0 {
                bar_row = bar_row.push(Space::with_width(Length::FillPortion(rest_portion)));
            }
            let bar = container(bar_row)
                .width(Length::Fill)
                .height(Length::Fixed(4.0))
                .style(move |_theme: &Theme| container::Style {
                    background: Some(Background::Color(p.track_bg)),
                    border: Border {
                        radius: 2.0.into(),
                        ..Default::default()
                    },
                    ..Default::default()
                });
            about_col = about_col
                .push(
                    text(label)
                        .size(crate::ui::theme::fs(11.0))
                        .color(p.text_secondary),
                )
                .push(bar);
        }
        UpdateUiStatus::Launching => {
            about_col = about_col.push(
                text(t.update_launching)
                    .size(crate::ui::theme::fs(11.0))
                    .color(p.accent),
            );
        }
        UpdateUiStatus::CheckFailed(err) => {
            about_col = about_col.push(
                text(t.update_failed(err))
                    .size(crate::ui::theme::fs(11.0))
                    .color(p.danger),
            );
        }
        UpdateUiStatus::DownloadFailed { error, .. } => {
            let retry_row = row![
                text(t.update_download_failed(error))
                    .size(crate::ui::theme::fs(11.0))
                    .color(p.danger)
                    .width(Length::Fill),
                button(
                    text(t.update_release_notes)
                        .size(crate::ui::theme::fs(11.0))
                        .color(p.text_secondary)
                )
                .padding([4, 8])
                .on_press(cb.on_open_release_notes.clone())
                .style(move |_theme: &Theme, status| button::Style {
                    background: Some(Background::Color(
                        if matches!(status, button::Status::Hovered) {
                            p.hover
                        } else {
                            Color::TRANSPARENT
                        },
                    )),
                    border: Border {
                        color: p.border,
                        width: 1.0,
                        radius: 6.0.into(),
                    },
                    ..Default::default()
                }),
            ]
            .spacing(8)
            .align_y(Alignment::Center);
            about_col = about_col.push(retry_row);
        }
    }

    // 启动时自动检查更新开关
    about_col = about_col.push(
        container(
            row![
                text(t.auto_check_updates)
                    .size(crate::ui::theme::fs(11.0))
                    .color(p.text_secondary)
                    .width(Length::Fill),
                capsule_switch(
                    p,
                    props.auto_check_updates,
                    cb.on_toggle_auto_check_updates.clone(),
                ),
            ]
            .align_y(Alignment::Center),
        )
        .padding(Padding {
            top: 6.0,
            right: 0.0,
            bottom: 0.0,
            left: 0.0,
        })
        .width(Length::Fill),
    );

    let about_card = container(about_col)
        .width(Length::Fill)
        .max_width(480.0)
        .padding([12, 14])
        .style(move |_theme: &Theme| container::Style {
            background: Some(Background::Color(p.bg_secondary)),
            border: Border {
                color: p.border,
                width: 1.0,
                radius: 8.0.into(),
            },
            ..Default::default()
        });

    // 2. 主题三选一
    let theme_cards = column![
        radio_card(
            p,
            t.follow_system,
            props.theme == "system",
            (cb.on_set_theme)("system")
        ),
        radio_card(p, t.dark, props.theme == "dark", (cb.on_set_theme)("dark")),
        radio_card(
            p,
            t.light,
            props.theme == "light",
            (cb.on_set_theme)("light")
        ),
    ]
    .spacing(6)
    .max_width(260.0);

    // 3. 主题色（6 枚预设圆点 + 彩虹自定义圆环 + 恢复默认）
    let mut color_row = row![].spacing(10).align_y(Alignment::Center);
    let preset_names = [
        t.accent_violet,
        t.accent_blue,
        t.accent_cyan,
        t.accent_green,
        t.accent_amber,
        t.accent_rose,
    ];
    let selected_preset_idx = ACCENT_PRESETS
        .iter()
        .position(|(_, hex)| props.accent_color.eq_ignore_ascii_case(hex))
        .or_else(|| (props.accent_color == "default").then_some(0));
    let is_custom = selected_preset_idx.is_none() && props.accent_color != "default";
    for (idx, (_, hex)) in ACCENT_PRESETS.iter().enumerate() {
        let selected = selected_preset_idx == Some(idx);
        let dot_color = hex_to_color(hex);
        let dot_inner: Element<'a, M> = if selected {
            icon_svg(IconKind::Check, 13.0, Color::WHITE).into()
        } else {
            Space::with_width(0.0).into()
        };
        let inner_dot = container(dot_inner)
            .width(if selected { 20.0 } else { 24.0 })
            .height(if selected { 20.0 } else { 24.0 })
            .align_x(Alignment::Center)
            .align_y(Alignment::Center)
            .style(move |_theme: &Theme| container::Style {
                background: Some(Background::Color(dot_color)),
                border: Border {
                    radius: (if selected { 10.0 } else { 12.0 }).into(),
                    ..Default::default()
                },
                ..Default::default()
            });
        let dot_btn = button(
            container(inner_dot)
                .width(26.0)
                .height(26.0)
                .align_x(Alignment::Center)
                .align_y(Alignment::Center),
        )
        .padding(0)
        .style(
            move |_theme: &Theme, _status: button::Status| button::Style {
                background: None,
                text_color: Color::WHITE,
                border: Border {
                    color: if selected {
                        with_alpha(dot_color, 0.55)
                    } else {
                        Color::TRANSPARENT
                    },
                    width: if selected { 1.5 } else { 0.0 },
                    radius: 13.0.into(),
                },
                shadow: Shadow::default(),
            },
        )
        .on_press((cb.on_set_accent)((*hex).to_string()));

        color_row = color_row.push(app_tooltip(
            p,
            dot_btn,
            preset_names[idx],
            tooltip::Position::Top,
        ));
    }

    let custom_ring = app_tooltip(
        p,
        button(
            Canvas::new(RainbowRingCanvas {
                inner_bg: p.bg_secondary,
                is_custom_active: is_custom,
                accent: p.accent,
            })
            .width(26.0)
            .height(26.0),
        )
        .padding(0)
        .style(|_theme: &Theme, _status: button::Status| button::Style {
            background: None,
            ..Default::default()
        })
        .on_press(cb.on_pick_custom_accent.clone()),
        t.custom_color,
        tooltip::Position::Top,
    );
    color_row = color_row.push(custom_ring);

    let reset_btn = button(
        text(t.reset_color)
            .size(crate::ui::theme::fs(11.0))
            .color(p.text_secondary),
    )
    .padding([4, 8])
    .style(move |_theme: &Theme, status: button::Status| {
        let h = matches!(status, button::Status::Hovered | button::Status::Pressed);
        button::Style {
            background: if h {
                Some(Background::Color(p.hover))
            } else {
                None
            },
            text_color: if h { p.accent } else { p.text_secondary },
            border: Border {
                radius: 5.0.into(),
                ..Default::default()
            },
            shadow: Shadow::default(),
        }
    })
    .on_press((cb.on_set_accent)("default".to_string()));
    color_row = color_row.push(reset_btn);

    // 3.5 当前字体紧凑卡片（点击弹出系统字体选择弹窗）
    let current_font_label = props
        .font_family
        .map(|cur| {
            props
                .system_fonts
                .iter()
                .find(|f| f.family.eq_ignore_ascii_case(cur))
                .map(|f| f.label())
                .unwrap_or_else(|| cur.to_string())
        })
        .unwrap_or_else(|| t.font_default.to_string());

    let font_card = button(
        row![
            text(current_font_label)
                .size(crate::ui::theme::fs(12.0))
                .font(font_regular())
                .color(p.text_primary)
                .wrapping(Wrapping::None)
                .width(Length::Fill),
            text(t.font_choose)
                .size(crate::ui::theme::fs(11.0))
                .color(p.accent),
        ]
        .spacing(10)
        .align_y(Alignment::Center),
    )
    .width(Length::Fixed(320.0))
    .padding([10, 12])
    .style(move |_theme: &Theme, status: button::Status| {
        let h = matches!(status, button::Status::Hovered | button::Status::Pressed);
        button::Style {
            background: Some(Background::Color(if h { p.hover } else { p.bg_secondary })),
            text_color: p.text_primary,
            border: Border {
                color: if h { p.accent } else { p.border },
                width: 1.0,
                radius: 7.0.into(),
            },
            shadow: Shadow::default(),
        }
    })
    .on_press(cb.on_open_font_picker.clone());

    // 4. 关闭窗口行为（最小化到托盘在前，直接退出在后）
    let close_cards = column![
        radio_card(
            p,
            t.close_tray,
            props.close_to_tray,
            (cb.on_set_close_to_tray)(true),
        ),
        radio_card(
            p,
            t.close_exit,
            !props.close_to_tray,
            (cb.on_set_close_to_tray)(false),
        ),
    ]
    .spacing(6)
    .max_width(260.0);

    // 5. 桌面歌词开关与字号滑杆
    let dl_switch_row = container(
        row![
            text(t.desktop_lyrics)
                .size(crate::ui::theme::fs(12.0))
                .color(p.text_primary)
                .width(Length::Fill),
            capsule_switch(
                p,
                props.desktop_lyrics_enabled,
                cb.on_toggle_desktop_lyrics.clone(),
            ),
        ]
        .align_y(Alignment::Center),
    )
    .max_width(320.0)
    .padding([10, 12])
    .style(move |_theme: &Theme| container::Style {
        background: Some(Background::Color(p.bg_secondary)),
        border: Border {
            color: p.border,
            width: 1.0,
            radius: 8.0.into(),
        },
        ..Default::default()
    });

    let font_alpha = if props.desktop_lyrics_enabled {
        1.0
    } else {
        0.45
    };
    let mut font_slider = slider(
        16..=48,
        props.desktop_lyrics_font_size,
        cb.on_desktop_lyrics_font_change,
    )
    .width(160.0);
    if props.desktop_lyrics_enabled {
        font_slider = font_slider.on_release(cb.on_desktop_lyrics_font_release.clone());
    }
    let font_row = row![
        text(t.desktop_lyrics_font_size)
            .size(crate::ui::theme::fs(12.0))
            .color(with_alpha(p.text_secondary, font_alpha)),
        font_slider,
        text(format!("{}px", props.desktop_lyrics_font_size))
            .size(crate::ui::theme::fs(11.0))
            .color(with_alpha(p.text_tertiary, font_alpha)),
    ]
    .spacing(12)
    .align_y(Alignment::Center);

    let ui_font_slider = slider(
        crate::models::MIN_UI_FONT_SCALE..=crate::models::MAX_UI_FONT_SCALE,
        props.ui_font_scale,
        cb.on_ui_font_scale_change,
    )
    .step(5u32)
    .width(160.0)
    .on_release(cb.on_ui_font_scale_release.clone());
    let mut ui_font_row = row![
        text(t.ui_font_size)
            .size(crate::ui::theme::fs(12.0))
            .color(p.text_secondary),
        ui_font_slider,
        text(format!("{}%", props.ui_font_scale))
            .size(crate::ui::theme::fs(11.0))
            .color(p.text_tertiary),
    ]
    .spacing(12)
    .align_y(Alignment::Center);
    if props.ui_font_scale != crate::models::DEFAULT_UI_FONT_SCALE {
        let reset_btn = button(
            text(t.ui_font_size_reset)
                .size(crate::ui::theme::fs(11.0))
                .color(p.accent),
        )
        .padding([3, 8])
        .style(move |_t, status| button::Style {
            background: Some(Background::Color(
                if matches!(status, button::Status::Hovered | button::Status::Pressed) {
                    p.accent_soft
                } else {
                    Color::TRANSPARENT
                },
            )),
            text_color: p.accent,
            border: Border {
                radius: 5.0.into(),
                ..Default::default()
            },
            ..Default::default()
        })
        .on_press(cb.on_ui_font_scale_reset.clone());
        ui_font_row = ui_font_row.push(reset_btn);
    }

    column![
        about_card,
        section_title(p, t.theme),
        theme_cards,
        section_title(p, t.accent_color),
        color_row,
        text(t.accent_hint)
            .size(crate::ui::theme::fs(11.0))
            .color(p.text_tertiary),
        section_title(p, t.font_family),
        font_card,
        ui_font_row,
        section_title(p, t.close_behavior),
        close_cards,
        section_title(p, t.desktop_lyrics),
        dl_switch_row,
        font_row,
        text(t.desktop_lyrics_hint)
            .size(crate::ui::theme::fs(11.0))
            .color(p.text_tertiary),
    ]
    .spacing(10)
    .into()
}

fn view_default_apps<'a, M: Clone + 'a>(
    props: &SettingsViewProps<'a>,
    cb: &SettingsViewCallbacks<M>,
) -> Element<'a, M> {
    let p = props.palette;
    let t = props.texts;

    let mut list = column![].spacing(6).max_width(440.0);
    for st in props.default_apps {
        let status_el: Element<'a, M> = if st.is_default {
            text(t.default_yes)
                .size(crate::ui::theme::fs(12.0))
                .color(p.accent)
                .into()
        } else if st.handler_name.is_empty() {
            text(t.default_none)
                .size(crate::ui::theme::fs(12.0))
                .color(p.text_tertiary)
                .into()
        } else {
            text(t.default_by(&st.handler_name))
                .size(crate::ui::theme::fs(12.0))
                .color(p.text_secondary)
                .into()
        };

        let card = container(
            row![
                text(st.ext.to_ascii_uppercase())
                    .size(crate::ui::theme::fs(12.0))
                    .font(font_semibold())
                    .color(p.text_primary)
                    .width(Length::Fill),
                status_el,
            ]
            .align_y(Alignment::Center),
        )
        .width(Length::Fill)
        .padding([9, 12])
        .style(move |_theme: &Theme| container::Style {
            background: Some(Background::Color(p.bg_secondary)),
            border: Border {
                color: p.border,
                width: 1.0,
                radius: 6.0.into(),
            },
            ..Default::default()
        });
        list = list.push(card);
    }

    let primary_btn = button(
        text(t.set_as_default)
            .size(crate::ui::theme::fs(12.0))
            .color(Color::WHITE),
    )
    .padding([7, 14])
    .style(move |_theme: &Theme, status: button::Status| {
        let h = matches!(status, button::Status::Hovered | button::Status::Pressed);
        button::Style {
            background: Some(Background::Color(if h { p.brand_from } else { p.accent })),
            text_color: Color::WHITE,
            border: Border {
                radius: 6.0.into(),
                ..Default::default()
            },
            shadow: Shadow::default(),
        }
    })
    .on_press(cb.on_set_as_default.clone());

    let refresh_btn = outlined_btn(p, t.refresh_status, cb.on_refresh_default_apps.clone());

    column![
        text(t.default_apps_hint)
            .size(crate::ui::theme::fs(12.0))
            .color(p.text_secondary),
        section_title(p, t.default_apps_formats),
        list,
        Space::with_height(4.0),
        row![primary_btn, refresh_btn]
            .spacing(10)
            .align_y(Alignment::Center),
    ]
    .spacing(10)
    .into()
}

fn view_library<'a, M: Clone + 'a>(
    props: &SettingsViewProps<'a>,
    cb: &SettingsViewCallbacks<M>,
) -> Element<'a, M> {
    let p = props.palette;
    let t = props.texts;
    let scanning = props.scanning;
    let clear_armed = props.clear_confirm_armed;

    // 1. 监控文件夹
    let mut music_folders_col = column![].spacing(6).max_width(520.0);
    for folder in props.watched_folders {
        music_folders_col = music_folders_col.push(folder_row(
            p,
            t.remove,
            folder.as_str(),
            (cb.on_remove_music_folder)(folder.clone()),
        ));
    }
    let mut add_music_btn = button(
        text(if scanning { t.scanning } else { t.add_folder })
            .size(crate::ui::theme::fs(12.0))
            .color(Color::WHITE),
    )
    .padding([6, 12])
    .style(move |_theme: &Theme, status: button::Status| {
        let h = !scanning && matches!(status, button::Status::Hovered | button::Status::Pressed);
        button::Style {
            background: Some(Background::Color(if scanning {
                with_alpha(p.accent, 0.5)
            } else if h {
                p.brand_from
            } else {
                p.accent
            })),
            text_color: Color::WHITE,
            border: Border {
                radius: 6.0.into(),
                ..Default::default()
            },
            shadow: Shadow::default(),
        }
    });
    if !scanning {
        add_music_btn = add_music_btn.on_press(cb.on_add_music_folder.clone());
    }

    let rescan_music_btn = outlined_btn(p, t.rescan, cb.on_rescan_music.clone());

    // 2. 歌词文件夹
    let mut lyric_folders_col = column![].spacing(6).max_width(520.0);
    if props.lyric_folders.is_empty() {
        lyric_folders_col = lyric_folders_col.push(
            text(t.no_lyrics_folders_hint)
                .size(crate::ui::theme::fs(11.0))
                .color(p.text_tertiary),
        );
    } else {
        for folder in props.lyric_folders {
            lyric_folders_col = lyric_folders_col.push(folder_row(
                p,
                t.remove,
                folder.as_str(),
                (cb.on_remove_lyric_folder)(folder.clone()),
            ));
        }
    }
    let add_lyric_btn = outlined_btn(p, t.add_lyrics_folder, cb.on_add_lyric_folder.clone());
    let rescan_lyric_btn = outlined_btn(p, t.rescan, cb.on_rescan_lyrics.clone());

    // 3. 底部统计与 3 秒二次确认「清空列表」按钮
    let clear_label = if clear_armed { "?" } else { t.clear_list };
    let clear_btn = button(
        text(clear_label)
            .size(crate::ui::theme::fs(12.0))
            .color(if clear_armed { Color::WHITE } else { p.danger }),
    )
    .padding([6, 12])
    .style(move |_theme: &Theme, status: button::Status| {
        let h = matches!(status, button::Status::Hovered | button::Status::Pressed);
        button::Style {
            background: Some(Background::Color(if clear_armed {
                p.danger
            } else if h {
                with_alpha(p.danger, 0.14)
            } else {
                Color::TRANSPARENT
            })),
            text_color: if clear_armed { Color::WHITE } else { p.danger },
            border: Border {
                color: with_alpha(p.danger, 0.55),
                width: 1.0,
                radius: 6.0.into(),
            },
            shadow: Shadow::default(),
        }
    })
    .on_press(cb.on_clear_list_click.clone());

    let footer = container(
        row![
            text(t.imported_songs(props.total_tracks))
                .size(crate::ui::theme::fs(12.0))
                .color(p.text_secondary)
                .width(Length::Fill),
            clear_btn,
        ]
        .align_y(Alignment::Center),
    )
    .max_width(520.0)
    .padding(Padding {
        top: 12.0,
        right: 0.0,
        bottom: 0.0,
        left: 0.0,
    });

    column![
        section_title(p, t.watched_folders),
        music_folders_col,
        row![add_music_btn, rescan_music_btn].spacing(8),
        Space::with_height(8.0),
        section_title(p, t.lyrics_folders),
        lyric_folders_col,
        row![add_lyric_btn, rescan_lyric_btn].spacing(8),
        Space::with_height(8.0),
        container(Space::with_height(1.0))
            .width(Length::Fill)
            .max_width(520.0)
            .height(1.0)
            .style(move |_theme: &Theme| container::Style {
                background: Some(Background::Color(p.border)),
                ..Default::default()
            }),
        footer,
    ]
    .spacing(10)
    .into()
}

fn view_sound<'a, M: Clone + 'a>(
    props: &SettingsViewProps<'a>,
    cb: &SettingsViewCallbacks<M>,
) -> Element<'a, M> {
    let p = props.palette;
    let t = props.texts;

    // 顶部「旁通」开关：严格反向绑定 !eq.enabled（默认 eq.enabled == false 时旁通开关点亮！）
    let bypassed = !props.eq.enabled;
    let bypass_row = row![
        text(t.eq_bypass)
            .size(crate::ui::theme::fs(13.0))
            .font(font_semibold())
            .color(p.text_primary),
        Space::with_width(Length::Fill),
        capsule_switch(p, bypassed, cb.on_toggle_eq_bypass.clone()),
    ]
    .align_y(Alignment::Center)
    .width(Length::Fill);

    // 预设药丸行（5 内置 + 自定义 + 保存当前）
    let builtin_names = [t.eq_flat, t.eq_pop, t.eq_rock, t.eq_jazz, t.eq_vocal];
    let mut presets_row1 = row![].spacing(6).align_y(Alignment::Center);
    for (idx, preset) in BUILTIN_PRESETS.iter().enumerate() {
        let active = props.eq.active_preset_id.as_deref() == Some(preset.id);
        let btn = button(
            text(builtin_names[idx])
                .size(crate::ui::theme::fs(11.0))
                .color(if active { p.accent } else { p.text_secondary }),
        )
        .padding([4, 10])
        .style(move |_theme: &Theme, status: button::Status| {
            let h = matches!(status, button::Status::Hovered | button::Status::Pressed);
            button::Style {
                background: if active {
                    Some(Background::Color(p.accent_soft))
                } else if h {
                    Some(Background::Color(p.hover))
                } else {
                    None
                },
                text_color: if active { p.accent } else { p.text_secondary },
                border: Border {
                    color: if active { p.accent } else { p.border_strong },
                    width: 1.0,
                    radius: 12.0.into(),
                },
                shadow: Shadow::default(),
            }
        })
        .on_press((cb.on_apply_eq_preset)(preset.id.to_string()));
        presets_row1 = presets_row1.push(btn);
    }

    // 自定义预设 + 保存当前按钮
    let mut custom_row = row![].spacing(6).align_y(Alignment::Center);
    for cp in &props.eq.custom_presets {
        let active = props.eq.active_preset_id.as_deref() == Some(cp.id.as_str());
        let apply_btn = button(
            text(cp.name.as_str())
                .size(crate::ui::theme::fs(11.0))
                .color(if active { p.accent } else { p.text_secondary }),
        )
        .padding([4, 6])
        .style(|_theme: &Theme, _status: button::Status| button::Style {
            background: None,
            ..Default::default()
        })
        .on_press((cb.on_apply_eq_preset)(cp.id.clone()));

        let del_btn = app_tooltip(
            p,
            button(icon_svg(IconKind::Cross, 11.0, p.text_tertiary))
                .padding([2, 3])
                .style(|_theme: &Theme, _status: button::Status| button::Style {
                    background: None,
                    ..Default::default()
                })
                .on_press((cb.on_delete_eq_preset)(cp.id.clone())),
            t.eq_delete_preset,
            tooltip::Position::Top,
        );

        let pill = container(row![apply_btn, del_btn].align_y(Alignment::Center))
            .padding([0, 4])
            .style(move |_theme: &Theme| container::Style {
                background: if active {
                    Some(Background::Color(p.accent_soft))
                } else {
                    None
                },
                border: Border {
                    color: if active { p.accent } else { p.border_strong },
                    width: 1.0,
                    radius: 12.0.into(),
                },
                ..Default::default()
            });
        custom_row = custom_row.push(pill);
    }

    if props.eq_saving_preset {
        let inp = text_input(t.eq_preset_name, props.eq_preset_name)
            .id(eq_preset_input_id())
            .on_input(cb.on_eq_preset_input)
            .on_submit(cb.on_eq_preset_confirm.clone())
            .font(crate::ui::theme::font_regular())
            .size(crate::ui::theme::fs(11.0))
            .padding([3, 6])
            .width(120.0)
            .style(
                move |_theme: &Theme, _status: text_input::Status| text_input::Style {
                    background: Background::Color(p.bg_input),
                    border: Border {
                        color: p.accent,
                        width: 1.0,
                        radius: 5.0.into(),
                    },
                    icon: p.text_tertiary,
                    placeholder: p.text_tertiary,
                    value: p.text_primary,
                    selection: p.accent_soft_hover,
                },
            );
        custom_row = custom_row.push(
            row![
                inp,
                inline_confirm(
                    p,
                    t.cancel,
                    t.save,
                    cb.on_eq_preset_cancel.clone(),
                    cb.on_eq_preset_confirm.clone(),
                ),
            ]
            .spacing(4)
            .align_y(Alignment::Center),
        );
    } else if props.eq.custom_presets.len() < MAX_CUSTOM_PRESETS {
        let save_btn = button(
            row![
                icon_svg(IconKind::Plus, 11.0, p.text_secondary),
                text(t.eq_save_current)
                    .size(crate::ui::theme::fs(11.0))
                    .color(p.text_secondary),
            ]
            .spacing(4)
            .align_y(Alignment::Center),
        )
        .padding([4, 9])
        .style(move |_theme: &Theme, status: button::Status| {
            let h = matches!(status, button::Status::Hovered | button::Status::Pressed);
            button::Style {
                background: if h {
                    Some(Background::Color(p.hover))
                } else {
                    None
                },
                text_color: if h { p.accent } else { p.text_secondary },
                border: Border {
                    color: p.border_strong,
                    width: 1.0,
                    radius: 12.0.into(),
                },
                shadow: Shadow::default(),
            }
        })
        .on_press(cb.on_start_save_eq_preset.clone());
        custom_row = custom_row.push(save_btn);
    }

    // 10 段竖向推子 Canvas
    let mut gains_arr = [0.0; 10];
    for (i, slot) in gains_arr.iter_mut().enumerate() {
        *slot = props.eq.gains.get(i).copied().unwrap_or(0.0);
    }
    let faders = Canvas::new(EqFadersCanvas {
        palette: p,
        enabled: props.eq.enabled,
        gains: gains_arr,
        focused_band: props.eq_focused_band,
        dragging_band: props.eq_dragging_band,
        on_band_change: cb.on_eq_band_change,
    })
    .width(Length::Fill)
    .height(166.0);

    let reset_btn = button(
        text(t.eq_reset_flat)
            .size(crate::ui::theme::fs(11.0))
            .color(p.text_secondary),
    )
    .padding([4, 8])
    .style(move |_theme: &Theme, status: button::Status| {
        let h = matches!(status, button::Status::Hovered | button::Status::Pressed);
        button::Style {
            background: if h {
                Some(Background::Color(p.hover))
            } else {
                None
            },
            text_color: if h { p.accent } else { p.text_secondary },
            border: Border {
                radius: 5.0.into(),
                ..Default::default()
            },
            shadow: Shadow::default(),
        }
    })
    .on_press(cb.on_eq_reset_flat.clone());

    let mut col = column![
        bypass_row,
        text(t.eq_bypass_hint)
            .size(crate::ui::theme::fs(11.0))
            .color(p.text_tertiary),
        section_title(p, t.eq_presets),
        presets_row1,
        custom_row,
    ]
    .spacing(8)
    .max_width(560.0);

    if let Some(err) = props.eq_preset_error {
        col = col.push(text(err).size(crate::ui::theme::fs(10.0)).color(p.danger));
    }

    col = col
        .push(
            container(Space::with_height(1.0))
                .width(Length::Fill)
                .height(1.0)
                .style(move |_theme: &Theme| container::Style {
                    background: Some(Background::Color(p.border)),
                    ..Default::default()
                }),
        )
        .push(faders)
        .push(
            container(Space::with_height(1.0))
                .width(Length::Fill)
                .height(1.0)
                .style(move |_theme: &Theme| container::Style {
                    background: Some(Background::Color(p.border)),
                    ..Default::default()
                }),
        )
        .push(
            row![
                text("-12 ~ +12 dB")
                    .size(crate::ui::theme::fs(11.0))
                    .color(p.text_tertiary)
                    .width(Length::Fill),
                reset_btn,
            ]
            .align_y(Alignment::Center),
        );

    col.into()
}

fn view_language<'a, M: Clone + 'a>(
    props: &SettingsViewProps<'a>,
    cb: &SettingsViewCallbacks<M>,
) -> Element<'a, M> {
    let p = props.palette;
    let t = props.texts;

    column![
        text(t.language_hint)
            .size(crate::ui::theme::fs(12.0))
            .color(p.text_secondary),
        column![
            radio_card(
                p,
                t.follow_system,
                props.language == "system",
                (cb.on_set_language)("system"),
            ),
            radio_card(
                p,
                "中文",
                props.language == "zh",
                (cb.on_set_language)("zh")
            ),
            radio_card(
                p,
                "English",
                props.language == "en",
                (cb.on_set_language)("en"),
            ),
            radio_card(
                p,
                "Русский",
                props.language == "ru",
                (cb.on_set_language)("ru"),
            ),
        ]
        .spacing(6)
        .max_width(260.0),
    ]
    .spacing(12)
    .into()
}

fn section_title<'a, M: 'a>(p: UiPalette, label: &'a str) -> Element<'a, M> {
    container(
        text(label)
            .size(crate::ui::theme::fs(11.0))
            .color(p.text_tertiary),
    )
    .padding(Padding {
        top: 6.0,
        right: 0.0,
        bottom: 0.0,
        left: 0.0,
    })
    .into()
}

fn font_option_row<'a, M: Clone + 'a>(
    p: UiPalette,
    label: String,
    selected: bool,
    on_press: M,
) -> Element<'a, M> {
    let mut r = row![text(label)
        .size(crate::ui::theme::fs(12.0))
        .font(font_regular())
        .color(if selected { p.accent } else { p.text_primary })
        .wrapping(Wrapping::None)
        .width(Length::Fill),]
    .align_y(Alignment::Center);
    if selected {
        r = r.push(icon_svg(IconKind::Check, 13.0, p.accent));
    }
    button(r)
        .width(Length::Fill)
        .padding([6, 10])
        .style(move |_theme: &Theme, status: button::Status| {
            let h = matches!(status, button::Status::Hovered | button::Status::Pressed);
            button::Style {
                background: if selected {
                    Some(Background::Color(p.accent_soft))
                } else if h {
                    Some(Background::Color(p.hover))
                } else {
                    None
                },
                text_color: if selected { p.accent } else { p.text_primary },
                border: Border {
                    radius: 5.0.into(),
                    ..Default::default()
                },
                shadow: Shadow::default(),
            }
        })
        .on_press(on_press)
        .into()
}

fn radio_card<'a, M: Clone + 'a>(
    p: UiPalette,
    label: &'a str,
    selected: bool,
    on_press: M,
) -> Element<'a, M> {
    let card_label: Element<'a, M> = if selected {
        container(gradient_text(
            label,
            12.0,
            p.brand_from,
            p.brand_to,
            font_regular(),
        ))
        .width(Length::Fill)
        .align_y(Alignment::Center)
        .into()
    } else {
        text(label)
            .size(crate::ui::theme::fs(12.0))
            .color(p.text_primary)
            .width(Length::Fill)
            .into()
    };
    let mut r = row![card_label].align_y(Alignment::Center);
    if selected {
        r = r.push(icon_svg(IconKind::Check, 14.0, p.accent));
    }
    button(r)
        .width(Length::Fill)
        .padding([9, 12])
        .style(move |_theme: &Theme, status: button::Status| {
            let h = matches!(status, button::Status::Hovered | button::Status::Pressed);
            button::Style {
                background: Some(Background::Color(if selected {
                    p.accent_soft
                } else if h {
                    p.hover
                } else {
                    p.bg_secondary
                })),
                text_color: if selected { p.accent } else { p.text_primary },
                border: Border {
                    color: if selected { p.accent } else { p.border },
                    width: 1.0,
                    radius: 7.0.into(),
                },
                shadow: Shadow::default(),
            }
        })
        .on_press(on_press)
        .into()
}

/// 34×20 圆角胶囊开关
fn capsule_switch<'a, M: Clone + 'a>(p: UiPalette, on: bool, on_toggle: M) -> Element<'a, M> {
    let knob = container(Space::new(14.0, 14.0)).style(|_theme: &Theme| container::Style {
        background: Some(Background::Color(Color::WHITE)),
        border: Border {
            radius: 7.0.into(),
            ..Default::default()
        },
        ..Default::default()
    });
    let track = container(knob)
        .width(34.0)
        .height(20.0)
        .padding(3)
        .align_x(if on { Alignment::End } else { Alignment::Start })
        .align_y(Alignment::Center)
        .style(move |_theme: &Theme| container::Style {
            background: Some(Background::Color(if on { p.accent } else { p.track_bg })),
            border: Border {
                radius: 10.0.into(),
                ..Default::default()
            },
            ..Default::default()
        });
    button(track)
        .padding(0)
        .style(|_theme: &Theme, _status: button::Status| button::Style {
            background: None,
            ..Default::default()
        })
        .on_press(on_toggle)
        .into()
}

fn outlined_btn<'a, M: Clone + 'a>(p: UiPalette, label: &'a str, on_press: M) -> Element<'a, M> {
    button(
        text(label)
            .size(crate::ui::theme::fs(12.0))
            .color(p.text_secondary),
    )
    .padding([6, 12])
    .style(move |_theme: &Theme, status: button::Status| {
        let h = matches!(status, button::Status::Hovered | button::Status::Pressed);
        button::Style {
            background: if h {
                Some(Background::Color(p.hover))
            } else {
                None
            },
            text_color: if h { p.text_primary } else { p.text_secondary },
            border: Border {
                color: p.border_strong,
                width: 1.0,
                radius: 6.0.into(),
            },
            shadow: Shadow::default(),
        }
    })
    .on_press(on_press)
    .into()
}

fn folder_row<'a, M: Clone + 'a>(
    p: UiPalette,
    remove_label: &'a str,
    folder: &str,
    on_remove: M,
) -> Element<'a, M> {
    let del_btn = button(text(remove_label).size(crate::ui::theme::fs(11.0)))
        .padding([3, 7])
        .style(move |_theme: &Theme, status: button::Status| {
            let h = matches!(status, button::Status::Hovered | button::Status::Pressed);
            button::Style {
                background: if h {
                    Some(Background::Color(with_alpha(p.danger, 0.14)))
                } else {
                    None
                },
                text_color: if h { p.danger } else { p.text_tertiary },
                border: Border {
                    radius: 4.0.into(),
                    ..Default::default()
                },
                shadow: Shadow::default(),
            }
        })
        .on_press(on_remove);

    container(
        row![
            text(folder.to_string())
                .size(crate::ui::theme::fs(12.0))
                .color(p.text_primary)
                .wrapping(Wrapping::None)
                .width(Length::Fill),
            del_btn,
        ]
        .spacing(8)
        .align_y(Alignment::Center),
    )
    .width(Length::Fill)
    .padding([7, 10])
    .style(move |_theme: &Theme| container::Style {
        background: Some(Background::Color(p.bg_secondary)),
        border: Border {
            color: p.border,
            width: 1.0,
            radius: 6.0.into(),
        },
        ..Default::default()
    })
    .into()
}

fn permission_label(t: &Texts, perm: Permission) -> &'static str {
    match perm {
        Permission::Appearance => t.perm_appearance,
        Permission::UiModal => t.perm_ui_modal,
        Permission::UiToast => t.perm_ui_toast,
        Permission::LibraryImport => t.perm_library_import,
        Permission::LyricsWrite => t.perm_lyrics_write,
        Permission::PlayerControl => t.perm_player_control,
        Permission::EventsPlayback => t.perm_events_playback,
    }
}

/// 主题卡片缺图兜底：按主题核心色绘制微型播放器骨架预览（零解码、零分配纹理）
struct ThemeSkeletonCanvas {
    bg: Color,
    sidebar: Color,
    controls: Color,
    accent: Color,
}

impl<M> canvas::Program<M> for ThemeSkeletonCanvas {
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
        frame.fill_rectangle(Point::ORIGIN, bounds.size(), self.bg);
        let side_w = bounds.width * 0.28;
        let ctrl_h = bounds.height * 0.22;
        let body_h = bounds.height - ctrl_h;
        frame.fill_rectangle(Point::ORIGIN, Size::new(side_w, body_h), self.sidebar);
        frame.fill_rectangle(
            Point::new(0.0, body_h),
            Size::new(bounds.width, ctrl_h),
            self.controls,
        );
        // 侧栏条目占位
        for i in 0..4 {
            frame.fill_rectangle(
                Point::new(8.0, 12.0 + i as f32 * (body_h * 0.16)),
                Size::new(side_w - 16.0, body_h * 0.09),
                with_alpha(self.accent, if i == 0 { 0.32 } else { 0.12 }),
            );
        }
        // 歌曲行占位
        for i in 0..4 {
            frame.fill_rectangle(
                Point::new(side_w + 12.0, 12.0 + i as f32 * (body_h * 0.19)),
                Size::new(
                    (bounds.width - side_w - 24.0) * (0.85 - (i % 2) as f32 * 0.18),
                    body_h * 0.08,
                ),
                with_alpha(self.accent, if i == 0 { 0.8 } else { 0.22 }),
            );
        }
        frame.fill(
            &Path::circle(
                Point::new(bounds.width * 0.5, body_h + ctrl_h * 0.5),
                ctrl_h * 0.24,
            ),
            self.accent,
        );
        vec![frame.into_geometry()]
    }
}

/// 递归收集主题 JSON 中的 `${var.*}` 变量引用
fn collect_theme_var_refs<'a>(value: &'a serde_json::Value, out: &mut Vec<&'a str>) {
    match value {
        serde_json::Value::String(s) => {
            let mut cursor = 0usize;
            while let Some(rel) = s[cursor..].find("${var.") {
                let start = cursor + rel;
                let Some(end_rel) = s[start..].find('}') else {
                    break;
                };
                let end = start + end_rel + 1;
                out.push(s[start + 6..end - 1].trim());
                cursor = end;
            }
        }
        serde_json::Value::Array(arr) => {
            for item in arr {
                collect_theme_var_refs(item, out);
            }
        }
        serde_json::Value::Object(map) => {
            for val in map.values() {
                collect_theme_var_refs(val, out);
            }
        }
        _ => {}
    }
}

/// 找出某套主题实际引用的插件 color 设置键（优先 accent 字段），用于在主题卡片上直接调强调色
fn theme_accent_setting<'a>(
    pack: &'a PluginPack,
    th: &'a ResolvedPluginTheme,
) -> Option<&'a str> {
    let color_keys: Vec<&'a str> = pack
        .manifest
        .settings
        .iter()
        .filter(|f| f.field_type == "color")
        .map(|f| f.key.as_str())
        .collect();
    if let Some(acc) = th.raw.get("accent").and_then(|v| v.as_str()) {
        for key in &color_keys {
            if acc.trim() == format!("${{var.{key}}}") {
                return Some(key);
            }
        }
    }
    let mut refs = Vec::new();
    collect_theme_var_refs(&th.raw, &mut refs);
    refs.into_iter().find(|k| color_keys.contains(k))
}

/// 独立主题选择页（16:10 响应式卡片画廊、深浅筛选、实时热生效）
fn view_theme_gallery<'a, M: Clone + 'a>(
    props: &SettingsViewProps<'a>,
    cb: &SettingsViewCallbacks<M>,
    plugin_id: &str,
) -> Element<'a, M> {
    let p = props.palette;
    let t = props.texts;
    let lang = resolve_language(props.language).code();
    let Some(pack) = props.plugin_packs.iter().find(|pk| pk.id == plugin_id) else {
        return text(t.plugins_empty)
            .size(crate::ui::theme::fs(12.0))
            .color(p.text_tertiary)
            .into();
    };
    let themes: Vec<&ResolvedPluginTheme> = pack
        .resolved_themes
        .iter()
        .filter(|th| match props.theme_gallery_filter {
            ThemeGalleryFilter::All => true,
            ThemeGalleryFilter::Dark => th.kind == ThemeKind::Dark,
            ThemeGalleryFilter::Light => th.kind == ThemeKind::Light,
            ThemeGalleryFilter::Adaptive => th.kind == ThemeKind::Adaptive,
        })
        .collect();
    let active_id = props
        .active_theme
        .filter(|a| a.plugin_id == plugin_id)
        .map(|a| a.theme_id.as_str());
    let cols = if props.content_width < 640.0 { 2 } else { 3 };
    let gap = 12.0_f32;
    let card_w = ((props.content_width - gap * (cols - 1) as f32) / cols as f32).max(160.0);
    let preview_h = card_w * 10.0 / 16.0;

    let back_btn = button(
        text(format!("← {}", t.theme_back))
            .size(crate::ui::theme::fs(12.0))
            .color(p.text_secondary),
    )
    .padding([5, 10])
    .style(move |_theme: &Theme, status: button::Status| {
        let h = matches!(status, button::Status::Hovered | button::Status::Pressed);
        button::Style {
            background: if h {
                Some(Background::Color(p.hover))
            } else {
                None
            },
            text_color: if h { p.text_primary } else { p.text_secondary },
            border: Border {
                radius: 6.0.into(),
                ..Default::default()
            },
            shadow: Shadow::default(),
        }
    })
    .on_press(cb.on_close_theme_gallery.clone());

    let mut top = row![
        back_btn,
        text(format!(
            "{} · {} ({})",
            pack.manifest.name.resolve(lang),
            t.theme_gallery_title,
            pack.resolved_themes.len()
        ))
        .size(crate::ui::theme::fs(13.0))
        .font(font_semibold())
        .color(p.text_primary)
        .width(Length::Fill),
    ]
    .spacing(10)
    .align_y(Alignment::Center)
    .width(Length::Fill);

    if pack.resolved_themes.len() >= 4 {
        let filter_items = [
            (ThemeGalleryFilter::All, t.theme_filter_all),
            (ThemeGalleryFilter::Dark, t.theme_filter_dark),
            (ThemeGalleryFilter::Light, t.theme_filter_light),
            (ThemeGalleryFilter::Adaptive, t.theme_filter_adaptive),
        ];
        let mut filter_row = row![].spacing(4).align_y(Alignment::Center);
        for (f, label) in filter_items {
            let selected = props.theme_gallery_filter == f;
            filter_row = filter_row.push(
                button(
                    text(label)
                        .size(crate::ui::theme::fs(10.0))
                        .color(if selected {
                            Color::WHITE
                        } else {
                            p.text_secondary
                        }),
                )
                .padding([3, 8])
                .style(move |_theme: &Theme, status: button::Status| {
                    let h = matches!(status, button::Status::Hovered | button::Status::Pressed);
                    button::Style {
                        background: Some(Background::Color(if selected {
                            p.accent
                        } else if h {
                            p.hover
                        } else {
                            p.bg_primary
                        })),
                        text_color: if selected {
                            Color::WHITE
                        } else {
                            p.text_secondary
                        },
                        border: Border {
                            color: p.border,
                            width: 1.0,
                            radius: 999.0.into(),
                        },
                        shadow: Shadow::default(),
                    }
                })
                .on_press((cb.on_theme_gallery_filter_changed)(f)),
            );
        }
        top = top.push(filter_row);
    }

    if active_id.is_some() {
        top = top.push(outlined_btn(
            p,
            t.theme_reset_btn,
            cb.on_reset_plugin_theme.clone(),
        ));
    }

    let mut col = column![top].spacing(14).width(Length::Fill);
    if themes.is_empty() {
        col = col.push(
            container(
                text(t.theme_empty)
                    .size(crate::ui::theme::fs(12.0))
                    .color(p.text_tertiary),
            )
            .width(Length::Fill)
            .padding([28, 16])
            .align_x(Alignment::Center)
            .style(move |_theme: &Theme| container::Style {
                background: Some(Background::Color(p.bg_secondary)),
                border: Border {
                    color: p.border,
                    width: 1.0,
                    radius: 8.0.into(),
                },
                ..Default::default()
            }),
        );
        return col.into();
    }

    for chunk in themes.chunks(cols) {
        let mut grid_row = row![].spacing(gap).width(Length::Fill);
        for th in chunk {
            let selected = active_id == Some(th.id.as_str());
            let patch = th.resolve_patch(p.is_dark);
            let hex_color = |hex: &str, fallback: Color| {
                parse_hex_rgba(hex)
                    .map(|(r, g, b, a)| Color::from_rgba8(r, g, b, a))
                    .unwrap_or(fallback)
            };
            let accent = patch
                .as_ref()
                .and_then(|pa| pa.accent.as_deref().or(pa.colors.accent_soft.as_deref()))
                .map(|h| hex_color(h, p.accent))
                .unwrap_or(p.accent);
            let bg = patch
                .as_ref()
                .and_then(|pa| pa.colors.bg_primary.as_deref())
                .map(|h| hex_color(h, p.bg_primary))
                .unwrap_or(p.bg_primary);
            let sidebar = patch
                .as_ref()
                .and_then(|pa| pa.colors.bg_secondary.as_deref())
                .map(|h| hex_color(h, bg))
                .unwrap_or(bg);
            let controls = patch
                .as_ref()
                .and_then(|pa| pa.colors.bg_controls.as_deref())
                .map(|h| hex_color(h, bg))
                .unwrap_or(bg);

            let preview: Element<'a, M> =
                if let Some(handle) = props.theme_gallery_thumbs.get(&th.id) {
                    iced_image::Image::new(handle.clone())
                        .width(Length::Fill)
                        .height(Length::Fill)
                        .content_fit(ContentFit::Cover)
                        .into()
                } else {
                    Canvas::new(ThemeSkeletonCanvas {
                        bg,
                        sidebar,
                        controls,
                        accent,
                    })
                    .width(Length::Fill)
                    .height(Length::Fill)
                    .into()
                };

            let kind_label = match th.kind {
                ThemeKind::Dark => t.theme_filter_dark,
                ThemeKind::Light => t.theme_filter_light,
                ThemeKind::Adaptive => t.theme_filter_adaptive,
            };
            let badge_left = container(
                text(kind_label)
                    .size(crate::ui::theme::fs(9.0))
                    .color(Color::WHITE),
            )
            .padding([2, 6])
            .style(move |_theme: &Theme| container::Style {
                background: Some(Background::Color(Color::from_rgba(0.0, 0.0, 0.0, 0.55))),
                border: Border {
                    radius: 4.0.into(),
                    ..Default::default()
                },
                ..Default::default()
            });
            let badge_right = if selected {
                Some(
                    container(icon_svg(IconKind::Check, 12.0, Color::WHITE))
                        .width(20.0)
                        .height(20.0)
                        .align_x(Alignment::Center)
                        .align_y(Alignment::Center)
                        .style(move |_theme: &Theme| container::Style {
                            background: Some(Background::Color(accent)),
                            border: Border {
                                radius: 10.0.into(),
                                ..Default::default()
                            },
                            ..Default::default()
                        }),
                )
            } else {
                None
            };
            let mut badges = row![badge_left, Space::with_width(Length::Fill)];
            if let Some(br) = badge_right {
                badges = badges.push(br);
            }
            let preview_overlay = stack![
                preview,
                container(badges)
                    .width(Length::Fill)
                    .height(Length::Fill)
                    .padding(8)
            ]
            .width(Length::Fill)
            .height(preview_h);

            let mut meta = column![text(th.name.resolve(lang).to_string())
                .size(crate::ui::theme::fs(12.0))
                .font(font_semibold())
                .color(if selected { accent } else { p.text_primary }),]
            .spacing(4)
            .width(Length::Fill);
            if let Some(ref desc) = th.description {
                let d = desc.resolve(lang);
                if !d.trim().is_empty() {
                    meta = meta.push(
                        text(d.to_string())
                            .size(crate::ui::theme::fs(10.0))
                            .color(p.text_tertiary),
                    );
                }
            }
            if !th.preview.swatches.is_empty() {
                let mut dots = row![].spacing(5).align_y(Alignment::Center);
                for hex in th.preview.swatches.iter().take(4) {
                    let c = hex_color(hex, p.border_strong);
                    dots = dots.push(container(Space::new(10.0, 10.0)).style(
                        move |_theme: &Theme| container::Style {
                            background: Some(Background::Color(c)),
                            border: Border {
                                color: p.border_strong,
                                width: 0.5,
                                radius: 5.0.into(),
                            },
                            ..Default::default()
                        },
                    ));
                }
                meta = meta.push(dots);
            }

            let card_select: Element<'a, M> = button(
                column![
                    container(preview_overlay)
                        .width(Length::Fill)
                        .height(preview_h),
                    container(meta).width(Length::Fill).padding([8, 10]),
                ]
                .spacing(0)
                .width(Length::Fill),
            )
            .padding(0)
            .style(move |_theme: &Theme, status: button::Status| {
                let h = matches!(status, button::Status::Hovered | button::Status::Pressed);
                button::Style {
                    background: Some(Background::Color(if h {
                        p.bg_elevated
                    } else {
                        p.bg_secondary
                    })),
                    text_color: p.text_primary,
                    border: Border::default(),
                    shadow: Shadow::default(),
                }
            })
            .on_press((cb.on_select_plugin_theme)(
                plugin_id.to_string(),
                th.id.clone(),
            ))
            .into();

            let mut card_col = column![card_select].width(Length::Fill);
            if let Some(accent_key) = theme_accent_setting(pack, th) {
                let user_val = props
                    .plugins_state
                    .configs
                    .get(plugin_id)
                    .and_then(|m| m.get(accent_key))
                    .filter(|s| crate::services::plugins::parse_hex_rgba(s).is_some())
                    .cloned();
                let default_val = pack
                    .manifest
                    .settings
                    .iter()
                    .find(|f| f.key == accent_key)
                    .map(|f| f.default.clone())
                    .unwrap_or_else(|| "#8b5cf6".to_string());
                let current_hex = user_val.clone().unwrap_or(default_val);
                let dot_color = hex_to_color(&current_hex);
                let is_custom = user_val.is_some();
                let pick_pid = plugin_id.to_string();
                let pick_key = accent_key.to_string();
                let reset_pid = plugin_id.to_string();
                let reset_key = accent_key.to_string();
                let accent_row = row![
                    text(t.accent_color)
                        .size(crate::ui::theme::fs(10.0))
                        .color(p.text_secondary),
                    button(
                        container(Space::new(14.0, 14.0))
                            .width(14.0)
                            .height(14.0)
                            .style(move |_theme: &Theme| container::Style {
                                background: Some(Background::Color(dot_color)),
                                border: Border {
                                    color: p.border_strong,
                                    width: 1.0,
                                    radius: 7.0.into(),
                                },
                                ..Default::default()
                            })
                    )
                    .padding(0)
                    .style(move |_theme: &Theme, _status: button::Status| button::Style {
                        background: None,
                        text_color: p.text_primary,
                        border: Border::default(),
                        shadow: Shadow::default(),
                    })
                    .on_press((cb.on_pick_plugin_accent)(pick_pid, pick_key)),
                    Space::with_width(Length::Fill),
                    button(
                        text(t.reset_color)
                            .size(crate::ui::theme::fs(10.0))
                            .color(if is_custom { p.accent } else { p.text_tertiary }),
                    )
                    .padding([2, 6])
                    .style(move |_theme: &Theme, status: button::Status| {
                        let hovered =
                            matches!(status, button::Status::Hovered | button::Status::Pressed);
                        button::Style {
                            background: if hovered {
                                Some(Background::Color(p.hover))
                            } else {
                                None
                            },
                            text_color: if hovered { p.accent } else { p.text_tertiary },
                            border: Border {
                                radius: 4.0.into(),
                                ..Default::default()
                            },
                            shadow: Shadow::default(),
                        }
                    })
                    .on_press((cb.on_reset_plugin_accent)(reset_pid, reset_key)),
                ]
                .spacing(6)
                .align_y(Alignment::Center)
                .width(Length::Fill);
                card_col = card_col.push(
                    container(accent_row)
                        .width(Length::Fill)
                        .padding([6, 10])
                        .style(move |_theme: &Theme| container::Style {
                            background: Some(Background::Color(p.bg_primary)),
                            ..Default::default()
                        }),
                );
            }
            let card = container(card_col)
                .width(card_w)
                .style(move |_theme: &Theme| container::Style {
                    background: Some(Background::Color(p.bg_secondary)),
                    border: Border {
                        color: if selected { accent } else { p.border },
                        width: if selected { 2.0 } else { 1.0 },
                        radius: 8.0.into(),
                    },
                    ..Default::default()
                });
            grid_row = grid_row.push(card);
        }
        col = col.push(grid_row);
    }
    col.into()
}

/// 第 6 分组：插件管理（完全业务无关，统一管理所有外部插件包）
fn view_plugins<'a, M: Clone + 'a>(
    props: &SettingsViewProps<'a>,
    cb: &SettingsViewCallbacks<M>,
) -> Element<'a, M> {
    let p = props.palette;
    let t = props.texts;
    let lang = resolve_language(props.language).code();

    let mut col = column![row![
        column![
            text(t.plugins)
                .size(crate::ui::theme::fs(13.0))
                .font(font_semibold())
                .color(p.text_primary),
            text(t.plugins_hint)
                .size(crate::ui::theme::fs(11.0))
                .color(p.text_tertiary),
        ]
        .spacing(3)
        .width(Length::Fill),
        button(
            text(t.plugins_import)
                .size(crate::ui::theme::fs(12.0))
                .color(Color::WHITE)
        )
        .padding([6, 12])
        .style(move |_theme: &Theme, status: button::Status| {
            let h = matches!(status, button::Status::Hovered | button::Status::Pressed);
            button::Style {
                background: Some(Background::Color(if h { p.brand_from } else { p.accent })),
                text_color: Color::WHITE,
                border: Border {
                    radius: 6.0.into(),
                    ..Default::default()
                },
                shadow: Shadow::default(),
            }
        })
        .on_press(cb.on_import_plugin_zip.clone()),
        outlined_btn(p, t.plugins_open_dir, cb.on_open_plugins_dir.clone()),
        outlined_btn(p, t.plugins_refresh, cb.on_refresh_plugins.clone()),
    ]
    .spacing(8)
    .align_y(Alignment::Center),]
    .spacing(12)
    .width(Length::Fill);

    let uninstalled_presets: Vec<&crate::services::plugins::PresetPlugin> =
        crate::services::plugins::PRESET_PLUGINS
            .iter()
            .filter(|preset| !props.plugin_packs.iter().any(|p| p.id == preset.id))
            .collect();

    if props.plugin_packs.is_empty() && uninstalled_presets.is_empty() {
        let empty_card = container(
            text(t.plugins_empty)
                .size(crate::ui::theme::fs(12.0))
                .color(p.text_tertiary),
        )
        .width(Length::Fill)
        .padding([20, 16])
        .style(move |_theme: &Theme| container::Style {
            background: Some(Background::Color(p.bg_secondary)),
            border: Border {
                color: p.border,
                width: 1.0,
                radius: 8.0.into(),
            },
            ..Default::default()
        });
        col = col.push(empty_card);
        return col.into();
    }

    for pack in props.plugin_packs {
        let enabled = props
            .plugins_state
            .enabled_ids
            .iter()
            .any(|id| id == &pack.id);
        let expanded = props.expanded_plugin_ids.contains(&pack.id);
        let uninstall_armed = props.uninstall_confirm_plugin_id == Some(pack.id.as_str());
        let pid = pack.id.clone();

        let chevron_kind = if expanded {
            IconKind::ChevronDown
        } else {
            IconKind::ChevronRight
        };
        let mut title_row = row![
            icon_svg(chevron_kind, 13.0, p.text_tertiary),
            text(pack.manifest.name.resolve(lang).to_string())
                .size(crate::ui::theme::fs(13.0))
                .font(font_semibold())
                .color(p.text_primary),
            text(format!("v{}", pack.manifest.version))
                .size(crate::ui::theme::fs(11.0))
                .color(p.text_tertiary),
        ]
        .spacing(6)
        .align_y(Alignment::Center);

        if let Some(ref author) = pack.manifest.author {
            if !author.trim().is_empty() {
                title_row = title_row.push(
                    text(format!("· {}", author.trim()))
                        .size(crate::ui::theme::fs(11.0))
                        .color(p.text_tertiary),
                );
            }
        }
        if !pack.has_command() {
            title_row = title_row.push(
                container(
                    text(t.plugins_static_badge)
                        .size(crate::ui::theme::fs(10.0))
                        .color(p.accent),
                )
                .padding([1, 6])
                .style(move |_theme: &Theme| container::Style {
                    background: Some(Background::Color(p.accent_soft)),
                    border: Border {
                        radius: 4.0.into(),
                        ..Default::default()
                    },
                    ..Default::default()
                }),
            );
        }
        if let Some(active) = props.active_theme.filter(|a| a.plugin_id == pack.id) {
            let theme_label = pack
                .find_theme(&active.theme_id)
                .map(|th| th.name.resolve(lang).to_string())
                .unwrap_or_else(|| active.theme_id.clone());
            title_row = title_row.push(
                container(
                    text(theme_label)
                        .size(crate::ui::theme::fs(10.0))
                        .color(p.accent),
                )
                .padding([1, 6])
                .style(move |_theme: &Theme| container::Style {
                    background: Some(Background::Color(p.accent_soft)),
                    border: Border {
                        radius: 4.0.into(),
                        ..Default::default()
                    },
                    ..Default::default()
                }),
            );
        }

        let title_toggle_btn = button(title_row)
            .width(Length::Fill)
            .padding([2, 4])
            .style(move |_theme: &Theme, status: button::Status| {
                let h = matches!(status, button::Status::Hovered | button::Status::Pressed);
                button::Style {
                    background: if h {
                        Some(Background::Color(p.hover))
                    } else {
                        None
                    },
                    text_color: p.text_primary,
                    border: Border {
                        radius: 5.0.into(),
                        ..Default::default()
                    },
                    shadow: Shadow::default(),
                }
            })
            .on_press((cb.on_toggle_plugin_expanded)(pid.clone()));

        let mut header = row![title_toggle_btn].spacing(8).align_y(Alignment::Center);

        if crate::services::plugins::find_preset_plugin(&pack.id).is_some() {
            let p_status = props
                .preset_plugin_statuses
                .get(&pack.id)
                .cloned()
                .unwrap_or_default();
            let update_ctrl: Element<'a, M> = match p_status {
                PresetPluginUiStatus::Checking => text(t.plugins_checking_update)
                    .size(crate::ui::theme::fs(11.0))
                    .color(p.text_tertiary)
                    .into(),
                PresetPluginUiStatus::Installing { downloaded, total } => {
                    let lbl = if let Some(tot) = total.filter(|&n| n > 0) {
                        let pct = ((downloaded as f64 / tot as f64) * 100.0).round() as u32;
                        format!("{} {}%", t.plugins_updating, pct.min(100))
                    } else {
                        t.plugins_updating.to_string()
                    };
                    text(lbl)
                        .size(crate::ui::theme::fs(11.0))
                        .color(p.accent)
                        .into()
                }
                PresetPluginUiStatus::UpdateAvailable(rel) => {
                    let lbl = t.plugins_update_btn_tpl.replace("{version}", &rel.version);
                    button(
                        text(lbl)
                            .size(crate::ui::theme::fs(11.0))
                            .color(Color::WHITE),
                    )
                    .padding([3, 9])
                    .style(move |_theme: &Theme, status: button::Status| {
                        let h = matches!(status, button::Status::Hovered | button::Status::Pressed);
                        button::Style {
                            background: Some(Background::Color(if h {
                                p.brand_from
                            } else {
                                p.accent
                            })),
                            text_color: Color::WHITE,
                            border: Border {
                                radius: 5.0.into(),
                                ..Default::default()
                            },
                            shadow: Shadow::default(),
                        }
                    })
                    .on_press((cb.on_install_preset_plugin)(pid.clone()))
                    .into()
                }
                PresetPluginUiStatus::UpToDate => button(
                    text(t.plugins_up_to_date)
                        .size(crate::ui::theme::fs(11.0))
                        .color(p.text_tertiary),
                )
                .padding([3, 7])
                .style(move |_theme: &Theme, status: button::Status| {
                    let h = matches!(status, button::Status::Hovered | button::Status::Pressed);
                    button::Style {
                        background: if h {
                            Some(Background::Color(p.hover))
                        } else {
                            None
                        },
                        text_color: if h { p.text_primary } else { p.text_tertiary },
                        border: Border {
                            radius: 4.0.into(),
                            ..Default::default()
                        },
                        shadow: Shadow::default(),
                    }
                })
                .on_press((cb.on_check_preset_plugin_update)(pid.clone()))
                .into(),
                PresetPluginUiStatus::Idle => button(
                    text(t.plugins_check_update)
                        .size(crate::ui::theme::fs(11.0))
                        .color(p.accent),
                )
                .padding([3, 8])
                .style(move |_theme: &Theme, status: button::Status| {
                    let h = matches!(status, button::Status::Hovered | button::Status::Pressed);
                    button::Style {
                        background: if h {
                            Some(Background::Color(p.accent_soft))
                        } else {
                            None
                        },
                        text_color: p.accent,
                        border: Border {
                            radius: 4.0.into(),
                            ..Default::default()
                        },
                        shadow: Shadow::default(),
                    }
                })
                .on_press((cb.on_check_preset_plugin_update)(pid.clone()))
                .into(),
            };
            header = header.push(update_ctrl);
        }

        header = header
            .push(
                text(if enabled {
                    t.plugins_enabled
                } else {
                    t.plugins_disabled
                })
                .size(crate::ui::theme::fs(11.0))
                .color(if enabled { p.accent } else { p.text_tertiary }),
            )
            .push(capsule_switch(
                p,
                enabled,
                (cb.on_toggle_plugin)(pid.clone()),
            ))
            .push(
                button(
                    text(if uninstall_armed {
                        t.plugins_uninstall_confirm
                    } else {
                        t.plugins_uninstall
                    })
                    .size(crate::ui::theme::fs(11.0))
                    .color(if uninstall_armed {
                        Color::WHITE
                    } else {
                        p.text_tertiary
                    }),
                )
                .padding([3, 8])
                .style(move |_theme: &Theme, status: button::Status| {
                    let h = matches!(status, button::Status::Hovered | button::Status::Pressed);
                    button::Style {
                        background: if uninstall_armed {
                            Some(Background::Color(if h {
                                with_alpha(p.danger, 0.85)
                            } else {
                                p.danger
                            }))
                        } else if h {
                            Some(Background::Color(with_alpha(p.danger, 0.14)))
                        } else {
                            None
                        },
                        text_color: if uninstall_armed {
                            Color::WHITE
                        } else if h {
                            p.danger
                        } else {
                            p.text_tertiary
                        },
                        border: Border {
                            radius: 4.0.into(),
                            ..Default::default()
                        },
                        shadow: Shadow::default(),
                    }
                })
                .on_press((cb.on_uninstall_plugin)(pid.clone())),
            );

        let mut card_col = column![header].spacing(8).width(Length::Fill);

        if expanded {
            if let Some(ref desc) = pack.manifest.description {
                let desc_text = desc.resolve(lang).trim();
                if !desc_text.is_empty() {
                    card_col = card_col.push(
                        text(desc_text.to_string())
                            .size(crate::ui::theme::fs(11.0))
                            .color(p.text_secondary),
                    );
                }
            }

            // 显式权限徽章行
            if !pack.manifest.permissions.is_empty() {
                let mut perm_row = row![].spacing(5).align_y(Alignment::Center);
                for &perm in &pack.manifest.permissions {
                    perm_row = perm_row.push(
                        container(
                            text(permission_label(t, perm))
                                .size(crate::ui::theme::fs(10.0))
                                .color(p.text_secondary),
                        )
                        .padding([2, 7])
                        .style(move |_theme: &Theme| container::Style {
                            background: Some(Background::Color(p.bg_primary)),
                            border: Border {
                                color: p.border,
                                width: 1.0,
                                radius: 4.0.into(),
                            },
                            ..Default::default()
                        }),
                    );
                }
                card_col = card_col.push(perm_row);
            }

            // 多主题插件精简入口栏（点击后进入独立主题选择页，不在卡片内平铺网格）
            if pack.has_themes() {
                let theme_count = pack.resolved_themes.len();
                let active_label = props.active_theme.and_then(|a| {
                    if a.plugin_id == pack.id {
                        Some(
                            pack.find_theme(&a.theme_id)
                                .map(|th| th.name.resolve(lang).to_string())
                                .unwrap_or_else(|| a.theme_id.clone()),
                        )
                    } else {
                        None
                    }
                });
                let summary = if let Some(ref name) = active_label {
                    t.theme_count_active_tpl
                        .replace("{count}", &theme_count.to_string())
                        .replace("{name}", name)
                } else {
                    t.theme_count_tpl
                        .replace("{count}", &theme_count.to_string())
                };
                let choose_label = t
                    .theme_choose_btn
                    .replace("{count}", &theme_count.to_string());
                let mut entry_row = row![
                    text(summary)
                        .size(crate::ui::theme::fs(11.0))
                        .color(p.text_secondary)
                        .width(Length::Fill),
                    button(
                        text(choose_label)
                            .size(crate::ui::theme::fs(11.0))
                            .color(Color::WHITE)
                    )
                    .padding([4, 10])
                    .style(move |_theme: &Theme, status: button::Status| {
                        let h = matches!(status, button::Status::Hovered | button::Status::Pressed);
                        button::Style {
                            background: Some(Background::Color(if h {
                                p.brand_from
                            } else {
                                p.accent
                            })),
                            text_color: Color::WHITE,
                            border: Border {
                                radius: 5.0.into(),
                                ..Default::default()
                            },
                            shadow: Shadow::default(),
                        }
                    })
                    .on_press((cb.on_open_theme_gallery)(pack.id.clone())),
                ]
                .spacing(8)
                .align_y(Alignment::Center);
                if active_label.is_some() {
                    entry_row = entry_row.push(outlined_btn(
                        p,
                        t.theme_reset_btn,
                        cb.on_reset_plugin_theme.clone(),
                    ));
                }
                card_col = card_col.push(entry_row);
            }

            // 动态配置表单（仅当插件声明了 settings 时渲染）
            if !pack.manifest.settings.is_empty() {
                let resolved =
                    resolve_plugin_config(pack, props.plugins_state.configs.get(&pack.id));
                let mut form_col = column![].spacing(8).width(Length::Fill);
                for field in &pack.manifest.settings {
                    let current_val = resolved.get(&field.key).cloned().unwrap_or_default();
                    let pid_f = pack.id.clone();
                    let key_f = field.key.clone();
                    let on_cfg = cb.on_plugin_config_change;

                    let field_label = field.label.resolve(lang).to_string();
                    let field_widget: Element<'a, M> = match field.field_type.as_str() {
                        "toggle" => {
                            let is_on = current_val == "true" || current_val == "1";
                            let next_val = if is_on { "false" } else { "true" }.to_string();
                            row![
                                text(field_label)
                                    .size(crate::ui::theme::fs(12.0))
                                    .color(p.text_secondary)
                                    .width(Length::Fill),
                                capsule_switch(p, is_on, on_cfg(pid_f, key_f, next_val)),
                            ]
                            .spacing(8)
                            .align_y(Alignment::Center)
                            .into()
                        }
                        "select" => {
                            let mut opt_row = row![].spacing(6).align_y(Alignment::Center);
                            for opt in &field.options {
                                let sel = opt == &current_val;
                                let opt_clone = opt.clone();
                                let opt_display = field
                                    .option_labels
                                    .get(opt)
                                    .map(|l| l.resolve(lang))
                                    .filter(|s| !s.trim().is_empty())
                                    .unwrap_or(opt.as_str())
                                    .to_string();
                                let pid_opt = pid_f.clone();
                                let key_opt = key_f.clone();
                                opt_row = opt_row.push(
                                    button(
                                        text(opt_display)
                                            .size(crate::ui::theme::fs(11.0))
                                            .color(if sel { p.accent } else { p.text_secondary }),
                                    )
                                    .padding([4, 10])
                                    .style(move |_theme: &Theme, status: button::Status| {
                                        let h = matches!(
                                            status,
                                            button::Status::Hovered | button::Status::Pressed
                                        );
                                        button::Style {
                                            background: Some(Background::Color(if sel {
                                                p.accent_soft
                                            } else if h {
                                                p.hover
                                            } else {
                                                p.bg_primary
                                            })),
                                            text_color: if sel {
                                                p.accent
                                            } else {
                                                p.text_secondary
                                            },
                                            border: Border {
                                                color: if sel { p.accent } else { p.border },
                                                width: 1.0,
                                                radius: 5.0.into(),
                                            },
                                            shadow: Shadow::default(),
                                        }
                                    })
                                    .on_press(on_cfg(pid_opt, key_opt, opt_clone)),
                                );
                            }
                            row![
                                text(field_label)
                                    .size(crate::ui::theme::fs(12.0))
                                    .color(p.text_secondary)
                                    .width(Length::Fill),
                                opt_row,
                            ]
                            .spacing(8)
                            .align_y(Alignment::Center)
                            .into()
                        }
                        "dir" => {
                            let pid_dir = pid_f.clone();
                            let key_dir = key_f.clone();
                            let on_pick = cb.on_pick_plugin_dir;
                            let input = text_input("", &current_val)
                                .on_input(move |v| on_cfg(pid_f.clone(), key_f.clone(), v))
                                .font(crate::ui::theme::font_regular())
                                .size(crate::ui::theme::fs(11.0))
                                .padding([5, 8])
                                .width(Length::Fill)
                                .style(move |_theme: &Theme, status: text_input::Status| {
                                    let focused = matches!(status, text_input::Status::Focused);
                                    text_input::Style {
                                        background: Background::Color(p.bg_primary),
                                        border: Border {
                                            color: if focused { p.accent } else { p.border },
                                            width: 1.0,
                                            radius: 5.0.into(),
                                        },
                                        icon: p.text_tertiary,
                                        placeholder: p.text_tertiary,
                                        value: p.text_primary,
                                        selection: p.accent_soft,
                                    }
                                });
                            column![
                                text(field_label)
                                    .size(crate::ui::theme::fs(11.0))
                                    .color(p.text_secondary),
                                row![
                                    input,
                                    outlined_btn(
                                        p,
                                        t.plugins_choose_dir,
                                        on_pick(pid_dir, key_dir)
                                    ),
                                ]
                                .spacing(6)
                                .align_y(Alignment::Center),
                            ]
                            .spacing(4)
                            .width(Length::Fill)
                            .into()
                        }
                        "range" => {
                            let raw_min = field.min.filter(|v| v.is_finite()).unwrap_or(0.0);
                            let raw_max = field.max.filter(|v| v.is_finite()).unwrap_or(100.0);
                            let min = raw_min;
                            let max = if raw_max > min { raw_max } else { min + 100.0 };
                            let step = field.step.filter(|v| v.is_finite() && *v > 0.0);
                            let cur = current_val
                                .parse::<f32>()
                                .ok()
                                .filter(|v| v.is_finite())
                                .unwrap_or(min)
                                .clamp(min, max);
                            let mut s = slider(min..=max, cur, move |v: f32| {
                                let snapped = step
                                    .map(|st| (v / st).round() * st)
                                    .unwrap_or(v)
                                    .clamp(min, max);
                                let text_val = format!("{snapped:.3}")
                                    .trim_end_matches('0')
                                    .trim_end_matches('.')
                                    .to_string();
                                on_cfg(
                                    pid_f.clone(),
                                    key_f.clone(),
                                    if text_val.is_empty() {
                                        "0".to_string()
                                    } else {
                                        text_val
                                    },
                                )
                            })
                            .width(160.0);
                            if let Some(st) = step {
                                s = s.step(st);
                            }
                            column![
                                text(field_label)
                                    .size(crate::ui::theme::fs(11.0))
                                    .color(p.text_secondary),
                                row![
                                    s,
                                    text(format!("{cur:.2}"))
                                        .size(crate::ui::theme::fs(11.0))
                                        .color(p.accent),
                                ]
                                .spacing(8)
                                .align_y(Alignment::Center),
                            ]
                            .spacing(4)
                            .width(Length::Fill)
                            .into()
                        }
                        "color" => {
                            let swatch = parse_hex_rgba(&current_val)
                                .map(|(r, g, b, a)| Color::from_rgba8(r, g, b, a))
                                .unwrap_or(p.accent);
                            let preview = container(Space::new(18.0, 18.0))
                                .width(18.0)
                                .height(18.0)
                                .style(move |_theme: &Theme| container::Style {
                                    background: Some(Background::Color(swatch)),
                                    border: Border {
                                        color: p.border_strong,
                                        width: 1.0,
                                        radius: 4.0.into(),
                                    },
                                    ..Default::default()
                                });
                            let input = text_input("#rrggbb", &current_val)
                                .on_input(move |v| on_cfg(pid_f.clone(), key_f.clone(), v))
                                .font(crate::ui::theme::font_regular())
                                .size(crate::ui::theme::fs(11.0))
                                .padding([5, 8])
                                .width(Length::Fill)
                                .style(move |_theme: &Theme, status: text_input::Status| {
                                    let focused = matches!(status, text_input::Status::Focused);
                                    text_input::Style {
                                        background: Background::Color(p.bg_primary),
                                        border: Border {
                                            color: if focused { p.accent } else { p.border },
                                            width: 1.0,
                                            radius: 5.0.into(),
                                        },
                                        icon: p.text_tertiary,
                                        placeholder: p.text_tertiary,
                                        value: p.text_primary,
                                        selection: p.accent_soft,
                                    }
                                });
                            let color_pick_pid = pack.id.clone();
                            let color_pick_key = field.key.clone();
                            let swatch_btn = button(preview)
                                .padding(0)
                                .style(move |_theme: &Theme, _status: button::Status| button::Style {
                                    background: None,
                                    text_color: p.text_primary,
                                    border: Border::default(),
                                    shadow: Shadow::default(),
                                })
                                .on_press((cb.on_pick_plugin_accent)(
                                    color_pick_pid,
                                    color_pick_key,
                                ));
                            let mut color_row = row![swatch_btn, input]
                                .spacing(8)
                                .align_y(Alignment::Center);
                            if props
                                .plugins_state
                                .configs
                                .get(&pack.id)
                                .is_some_and(|m| m.contains_key(&field.key))
                            {
                                let reset_pid = pack.id.clone();
                                let reset_key = field.key.clone();
                                color_row = color_row.push(
                                    button(
                                        text(t.reset_color)
                                            .size(crate::ui::theme::fs(10.0))
                                            .color(p.text_secondary),
                                    )
                                    .padding([4, 7])
                                    .style(move |_theme: &Theme, status: button::Status| {
                                        let hovered = matches!(
                                            status,
                                            button::Status::Hovered | button::Status::Pressed
                                        );
                                        button::Style {
                                            background: if hovered {
                                                Some(Background::Color(p.hover))
                                            } else {
                                                None
                                            },
                                            text_color: if hovered {
                                                p.accent
                                            } else {
                                                p.text_secondary
                                            },
                                            border: Border {
                                                radius: 5.0.into(),
                                                ..Default::default()
                                            },
                                            shadow: Shadow::default(),
                                        }
                                    })
                                    .on_press((cb.on_reset_plugin_accent)(reset_pid, reset_key)),
                                );
                            }
                            column![
                                text(field_label)
                                    .size(crate::ui::theme::fs(11.0))
                                    .color(p.text_secondary),
                                color_row,
                            ]
                            .spacing(4)
                            .width(Length::Fill)
                            .into()
                        }
                        _ => {
                            let is_secret = field.field_type == "password";
                            let input = text_input("", &current_val)
                                .secure(is_secret)
                                .on_input(move |v| on_cfg(pid_f.clone(), key_f.clone(), v))
                                .font(crate::ui::theme::font_regular())
                                .size(crate::ui::theme::fs(11.0))
                                .padding([5, 8])
                                .width(Length::Fill)
                                .style(move |_theme: &Theme, status: text_input::Status| {
                                    let focused = matches!(status, text_input::Status::Focused);
                                    text_input::Style {
                                        background: Background::Color(p.bg_primary),
                                        border: Border {
                                            color: if focused { p.accent } else { p.border },
                                            width: 1.0,
                                            radius: 5.0.into(),
                                        },
                                        icon: p.text_tertiary,
                                        placeholder: p.text_tertiary,
                                        value: p.text_primary,
                                        selection: p.accent_soft,
                                    }
                                });
                            column![
                                text(field_label)
                                    .size(crate::ui::theme::fs(11.0))
                                    .color(p.text_secondary),
                                input,
                            ]
                            .spacing(4)
                            .width(Length::Fill)
                            .into()
                        }
                    };
                    form_col = form_col.push(field_widget);
                }

                let divider = container(Space::with_height(1.0))
                    .width(Length::Fill)
                    .height(1.0)
                    .style(move |_theme: &Theme| container::Style {
                        background: Some(Background::Color(p.border)),
                        ..Default::default()
                    });
                card_col = card_col.push(divider).push(form_col);
            }
        }

        let card = container(card_col)
            .width(Length::Fill)
            .padding(if expanded { [12, 14] } else { [9, 14] })
            .style(move |_theme: &Theme| container::Style {
                background: Some(Background::Color(p.bg_secondary)),
                border: Border {
                    color: if enabled { p.accent } else { p.border },
                    width: 1.0,
                    radius: 8.0.into(),
                },
                ..Default::default()
            });
        col = col.push(card);
    }

    // 预制推荐插件区（仅展示尚未安装的推荐插件，一键在线下载安装）
    if !uninstalled_presets.is_empty() {
        col = col.push(section_title(p, t.plugins_featured));
        for preset in uninstalled_presets {
            let pid = preset.id.to_string();
            let p_status = props
                .preset_plugin_statuses
                .get(preset.id)
                .cloned()
                .unwrap_or_default();
            let action_el: Element<'a, M> = match p_status {
                PresetPluginUiStatus::Checking => text(t.plugins_checking_update)
                    .size(crate::ui::theme::fs(11.0))
                    .color(p.text_tertiary)
                    .into(),
                PresetPluginUiStatus::Installing { downloaded, total } => {
                    let lbl = if let Some(tot) = total.filter(|&n| n > 0) {
                        let pct = ((downloaded as f64 / tot as f64) * 100.0).round() as u32;
                        format!("{} {}%", t.plugins_installing, pct.min(100))
                    } else {
                        t.plugins_installing.to_string()
                    };
                    text(lbl)
                        .size(crate::ui::theme::fs(11.0))
                        .color(p.accent)
                        .into()
                }
                _ => button(
                    text(t.plugins_install_btn)
                        .size(crate::ui::theme::fs(12.0))
                        .color(Color::WHITE),
                )
                .padding([5, 12])
                .style(move |_theme: &Theme, status: button::Status| {
                    let h = matches!(status, button::Status::Hovered | button::Status::Pressed);
                    button::Style {
                        background: Some(Background::Color(if h {
                            p.brand_from
                        } else {
                            p.accent
                        })),
                        text_color: Color::WHITE,
                        border: Border {
                            radius: 6.0.into(),
                            ..Default::default()
                        },
                        shadow: Shadow::default(),
                    }
                })
                .on_press((cb.on_install_preset_plugin)(pid))
                .into(),
            };

            let preset_card = container(
                row![
                    column![
                        row![
                            text(preset.name(lang))
                                .size(crate::ui::theme::fs(13.0))
                                .font(font_semibold())
                                .color(p.text_primary),
                            text(format!("· {}", preset.author))
                                .size(crate::ui::theme::fs(11.0))
                                .color(p.text_tertiary),
                        ]
                        .spacing(6)
                        .align_y(Alignment::Center),
                        text(preset.description(lang))
                            .size(crate::ui::theme::fs(11.0))
                            .color(p.text_secondary),
                    ]
                    .spacing(4)
                    .width(Length::Fill),
                    action_el,
                ]
                .spacing(12)
                .align_y(Alignment::Center),
            )
            .width(Length::Fill)
            .padding([11, 14])
            .style(move |_theme: &Theme| container::Style {
                background: Some(Background::Color(p.bg_secondary)),
                border: Border {
                    color: p.border,
                    width: 1.0,
                    radius: 8.0.into(),
                },
                ..Default::default()
            });
            col = col.push(preset_card);
        }
    }

    col.into()
}

fn shortcut_action_label(t: &Texts, action: ShortcutAction) -> &'static str {
    match action {
        ShortcutAction::PlayPause => t.shortcut_play_pause,
        ShortcutAction::PrevTrack => t.shortcut_prev_track,
        ShortcutAction::NextTrack => t.shortcut_next_track,
        ShortcutAction::VolumeUp => t.shortcut_volume_up,
        ShortcutAction::VolumeDown => t.shortcut_volume_down,
        ShortcutAction::ToggleMute => t.shortcut_toggle_mute,
        ShortcutAction::SeekForward => t.shortcut_seek_forward,
        ShortcutAction::SeekBackward => t.shortcut_seek_backward,
        ShortcutAction::ToggleFavorite => t.shortcut_toggle_favorite,
        ShortcutAction::ToggleDesktopLyrics => t.shortcut_toggle_desktop_lyrics,
        ShortcutAction::CyclePlayMode => t.shortcut_cycle_play_mode,
        ShortcutAction::ShowHideWindow => t.shortcut_show_hide_window,
    }
}

#[allow(clippy::too_many_arguments)]
fn shortcut_capsule<'a, M: Clone + 'a>(
    p: UiPalette,
    t: &'a Texts,
    value: Option<&'a str>,
    recording: bool,
    has_error: bool,
    dimmed: bool,
    col_width: f32,
    on_record: M,
    on_clear: M,
) -> Element<'a, M> {
    let label_str = if recording {
        t.shortcuts_press_keys
    } else {
        value.unwrap_or(t.shortcuts_unbound)
    };
    let text_color = if recording {
        p.accent
    } else if has_error {
        p.danger
    } else if value.is_some() {
        if dimmed {
            p.text_tertiary
        } else {
            p.text_primary
        }
    } else {
        p.text_tertiary
    };
    let bg_color = if recording {
        p.accent_soft
    } else if value.is_some() {
        p.bg_input
    } else {
        Color::TRANSPARENT
    };
    let border_color = if recording {
        p.accent
    } else if has_error {
        p.danger
    } else {
        p.border_strong
    };

    let pill = button(
        container(
            text(label_str)
                .size(crate::ui::theme::fs(11.0))
                .color(text_color)
                .wrapping(Wrapping::None),
        )
        .width(Length::Fill)
        .align_x(Alignment::Center)
        .align_y(Alignment::Center),
    )
    .width(Length::Fill)
    .height(26.0)
    .padding([0, 8])
    .style(move |_theme: &Theme, status: button::Status| {
        let hovered = matches!(status, button::Status::Hovered | button::Status::Pressed);
        button::Style {
            background: Some(Background::Color(if hovered && !recording {
                p.hover
            } else {
                bg_color
            })),
            text_color,
            border: Border {
                color: if hovered && !recording && !has_error {
                    p.accent
                } else {
                    border_color
                },
                width: 1.0,
                radius: 6.0.into(),
            },
            shadow: Shadow::default(),
        }
    })
    .on_press(on_record);

    let clear_el: Element<'a, M> = if value.is_some() && !recording {
        app_tooltip(
            p,
            button(
                container(icon_svg(IconKind::Cross, 12.0, p.text_tertiary))
                    .width(22.0)
                    .height(22.0)
                    .align_x(Alignment::Center)
                    .align_y(Alignment::Center),
            )
            .padding(0)
            .style(move |_theme: &Theme, status: button::Status| {
                let hovered = matches!(status, button::Status::Hovered | button::Status::Pressed);
                button::Style {
                    background: if hovered {
                        Some(Background::Color(p.hover))
                    } else {
                        None
                    },
                    text_color: if hovered {
                        p.text_primary
                    } else {
                        p.text_tertiary
                    },
                    border: Border {
                        radius: 4.0.into(),
                        ..Default::default()
                    },
                    shadow: Shadow::default(),
                }
            })
            .on_press(on_clear),
            t.shortcuts_clear,
            tooltip::Position::Top,
        )
    } else {
        Space::with_width(22.0).into()
    };

    row![pill, clear_el]
        .width(col_width)
        .spacing(4)
        .align_y(Alignment::Center)
        .into()
}

fn view_shortcuts<'a, M: Clone + 'a>(
    props: &SettingsViewProps<'a>,
    cb: &SettingsViewCallbacks<M>,
) -> Element<'a, M> {
    let p = props.palette;
    let t = props.texts;
    let local_dups = props.shortcuts.find_duplicates(ShortcutScope::Local);
    let global_dups = props.shortcuts.find_duplicates(ShortcutScope::Global);

    // 顶部总开关卡片
    let switch_card = container(
        column![
            row![
                column![
                    text(t.shortcuts_global_enable)
                        .size(crate::ui::theme::fs(13.0))
                        .font(font_semibold())
                        .color(p.text_primary),
                    text(t.shortcuts_global_hint)
                        .size(crate::ui::theme::fs(11.0))
                        .color(p.text_tertiary),
                ]
                .spacing(2)
                .width(Length::Fill),
                capsule_switch(
                    p,
                    props.shortcuts.global_enabled,
                    cb.on_toggle_global_hotkeys.clone(),
                ),
            ]
            .spacing(12)
            .align_y(Alignment::Center),
            container(Space::with_height(1.0))
                .width(Length::Fill)
                .height(1.0)
                .style(move |_theme: &Theme| container::Style {
                    background: Some(Background::Color(p.border)),
                    ..Default::default()
                }),
            row![
                column![
                    text(t.shortcuts_media_keys_enable)
                        .size(crate::ui::theme::fs(13.0))
                        .font(font_semibold())
                        .color(p.text_primary),
                    text(t.shortcuts_media_keys_hint)
                        .size(crate::ui::theme::fs(11.0))
                        .color(p.text_tertiary),
                ]
                .spacing(2)
                .width(Length::Fill),
                capsule_switch(
                    p,
                    props.shortcuts.media_keys_enabled,
                    cb.on_toggle_media_keys.clone(),
                ),
            ]
            .spacing(12)
            .align_y(Alignment::Center),
        ]
        .spacing(12),
    )
    .width(Length::Fill)
    .padding([14, 16])
    .style(move |_theme: &Theme| container::Style {
        background: Some(Background::Color(p.bg_secondary)),
        border: Border {
            color: p.border,
            width: 1.0,
            radius: 8.0.into(),
        },
        ..Default::default()
    });

    // 快捷键绑定表格卡片
    let local_col_w = 152.0_f32;
    let global_col_w = 180.0_f32;

    let header_row = row![
        text(t.shortcuts_col_action)
            .size(crate::ui::theme::fs(11.0))
            .color(p.text_tertiary)
            .width(Length::Fill),
        container(
            text(t.shortcuts_col_local)
                .size(crate::ui::theme::fs(11.0))
                .color(p.text_tertiary),
        )
        .width(local_col_w)
        .padding(Padding {
            top: 0.0,
            right: 26.0,
            bottom: 0.0,
            left: 0.0,
        })
        .align_x(Alignment::Center),
        container(
            text(t.shortcuts_col_global)
                .size(crate::ui::theme::fs(11.0))
                .color(p.text_tertiary),
        )
        .width(global_col_w)
        .padding(Padding {
            top: 0.0,
            right: 26.0,
            bottom: 0.0,
            left: 0.0,
        })
        .align_x(Alignment::Center),
    ]
    .spacing(10)
    .align_y(Alignment::Center)
    .padding([0, 2]);

    let mut rows_col = column![header_row].spacing(8).width(Length::Fill);

    for &action in ALL_SHORTCUT_ACTIONS {
        let local_dup = local_dups.contains(&action);
        let global_dup = global_dups.contains(&action);
        let global_occupied =
            props.shortcuts.global_enabled && props.failed_global_hotkeys.contains(&action);

        let mut action_col = column![text(shortcut_action_label(t, action))
            .size(crate::ui::theme::fs(12.0))
            .color(p.text_primary)]
        .spacing(2)
        .width(Length::Fill);

        if global_occupied {
            action_col = action_col.push(
                text(t.shortcuts_occupied)
                    .size(crate::ui::theme::fs(10.0))
                    .color(p.danger),
            );
        } else if global_dup {
            action_col = action_col.push(
                text(t.shortcuts_conflict_global)
                    .size(crate::ui::theme::fs(10.0))
                    .color(p.danger),
            );
        } else if local_dup {
            action_col = action_col.push(
                text(t.shortcuts_conflict_local)
                    .size(crate::ui::theme::fs(10.0))
                    .color(p.danger),
            );
        }

        let local_cell: Element<'a, M> = if action.supports_local() {
            shortcut_capsule(
                p,
                t,
                props.shortcuts.get(action, ShortcutScope::Local),
                props.recording_shortcut == Some((action, ShortcutScope::Local)),
                local_dup,
                false,
                local_col_w,
                (cb.on_start_record_shortcut)(action, ShortcutScope::Local),
                (cb.on_clear_shortcut)(action, ShortcutScope::Local),
            )
        } else {
            container(
                text("—")
                    .size(crate::ui::theme::fs(12.0))
                    .color(p.text_tertiary),
            )
            .width(local_col_w)
            .height(26.0)
            .padding(Padding {
                top: 0.0,
                right: 26.0,
                bottom: 0.0,
                left: 0.0,
            })
            .align_x(Alignment::Center)
            .align_y(Alignment::Center)
            .into()
        };

        let global_cell = shortcut_capsule(
            p,
            t,
            props.shortcuts.get(action, ShortcutScope::Global),
            props.recording_shortcut == Some((action, ShortcutScope::Global)),
            global_dup || global_occupied,
            !props.shortcuts.global_enabled,
            global_col_w,
            (cb.on_start_record_shortcut)(action, ShortcutScope::Global),
            (cb.on_clear_shortcut)(action, ShortcutScope::Global),
        );

        let divider = container(Space::with_height(1.0))
            .width(Length::Fill)
            .height(1.0)
            .style(move |_theme: &Theme| container::Style {
                background: Some(Background::Color(p.border)),
                ..Default::default()
            });

        rows_col = rows_col.push(divider).push(
            row![action_col, local_cell, global_cell]
                .spacing(10)
                .align_y(Alignment::Center)
                .padding([2, 2]),
        );
    }

    let table_card = container(rows_col)
        .width(Length::Fill)
        .padding([12, 16])
        .style(move |_theme: &Theme| container::Style {
            background: Some(Background::Color(p.bg_secondary)),
            border: Border {
                color: p.border,
                width: 1.0,
                radius: 8.0.into(),
            },
            ..Default::default()
        });

    let footer_row = row![
        text(t.shortcuts_fixed_note)
            .size(crate::ui::theme::fs(11.0))
            .color(p.text_tertiary)
            .width(Length::Fill),
        outlined_btn(p, t.shortcuts_reset, cb.on_reset_shortcuts.clone()),
    ]
    .spacing(12)
    .align_y(Alignment::Center);

    column![switch_card, table_card, footer_row]
        .spacing(14)
        .width(Length::Fill)
        .into()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::plugins::{resolve_themes_for_pack, PluginManifest};
    use std::path::PathBuf;

    #[test]
    fn theme_accent_setting_resolves_color_var_for_all_theme_kinds() {
        let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("docs/examples/plugin-aurora-theme");
        let raw = std::fs::read_to_string(dir.join("plugin.json")).unwrap();
        let manifest: PluginManifest = serde_json::from_str(&raw).unwrap();
        let resolved_themes = resolve_themes_for_pack(&manifest, &dir);
        let pack = PluginPack {
            id: manifest.id.clone(),
            dir: dir.clone(),
            manifest,
            resolved_themes,
        };
        assert_eq!(pack.resolved_themes.len(), 4);
        let by_id = |id: &str| pack.resolved_themes.iter().find(|t| t.id == id).unwrap();
        // 引用 ${var.accent} 的主题应关联到 color 设置键
        assert_eq!(
            theme_accent_setting(&pack, by_id("aurora-night")),
            Some("accent")
        );
        // 硬编码色值、未引用变量的主题不应误显示强调色控件
        assert_eq!(theme_accent_setting(&pack, by_id("darkroom-gold")), None);
    }
}
