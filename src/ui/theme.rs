//! 全局色彩板（UiPalette）与 Iced 0.13.1 闭包样式辅助工具

use iced::widget::{container, scrollable};
use iced::{Background, Border, Color, Shadow, Theme};

use crate::models::{
    AppearanceColorOverrides, AppearanceProfile, BackgroundMode, ColorSlot, ADVANCED_ACCENT_SLOTS,
    ADVANCED_PANEL_SLOTS, ADVANCED_TEXT_SLOTS,
};
use crate::utils::accent::{derive_accent_palette, mix_rgb, parse_hex_rgba, shade_rgb, Rgb, Rgba};

/// 全局语义色板（Copy，零借用冲突）
#[derive(Debug, Clone, Copy)]
pub struct UiPalette {
    pub is_dark: bool,
    pub bg_primary: Color,
    pub bg_secondary: Color,
    pub bg_sidebar: Color,
    pub bg_lyrics: Color,
    pub bg_titlebar: Color,
    pub bg_controls: Color,
    pub bg_elevated: Color,
    pub bg_input: Color,
    pub hover: Color,
    pub text_primary: Color,
    pub text_secondary: Color,
    pub text_tertiary: Color,
    pub border: Color,
    pub border_strong: Color,
    pub track_bg: Color,
    pub scrollbar_thumb: Color,
    pub scrollbar_hover: Color,
    pub danger: Color,
    pub success: Color,
    pub accent: Color,
    pub accent_soft: Color,
    pub accent_soft_hover: Color,
    pub brand_from: Color,
    pub brand_to: Color,
    pub active_row_bg: Color,
    pub active_row_text: Color,
    pub playing_bar: Color,
    pub tooltip_bg: Color,
    pub tooltip_text: Color,
    pub tooltip_border: Color,
}

impl UiPalette {
    /// 根据主题设置（"system" / "dark" / "light"）、系统深浅色与自定义强调色计算最终色板
    pub fn resolve(theme_mode: &str, system_dark: bool, accent_color: &str) -> Self {
        Self::resolve_with_profile(theme_mode, system_dark, accent_color, None, None)
    }

    /// 结合内置自定义外观方案解析最终色板（同一方案自动按当前深浅态取对应变体）
    pub fn resolve_with_profile(
        theme_mode: &str,
        system_dark: bool,
        accent_color: &str,
        profile: Option<&AppearanceProfile>,
        preview_dark_override: Option<bool>,
    ) -> Self {
        let is_dark = preview_dark_override.unwrap_or(match theme_mode {
            "dark" => true,
            "light" => false,
            _ => system_dark,
        });
        let variant = profile.map(|p| p.variant(is_dark));

        let effective_accent = variant
            .and_then(|v| v.colors.accent.as_deref())
            .filter(|hex| parse_hex_rgba(hex).is_some())
            .unwrap_or(accent_color);
        let vars = derive_accent_palette(effective_accent, is_dark);
        let accent = rgb_to_color(vars.accent);
        let accent_soft = rgba_to_color(vars.accent_soft);
        let accent_soft_hover = rgba_to_color(vars.accent_soft_hover);
        let brand_from = rgb_to_color(vars.brand_from);
        let brand_to = rgb_to_color(vars.brand_to);

        let mut palette = if is_dark {
            Self {
                is_dark: true,
                bg_primary: hex_to_color("#1e1e2e"),
                bg_secondary: hex_to_color("#232334"),
                bg_sidebar: hex_to_color("#1e1e2e"),
                bg_lyrics: hex_to_color("#1e1e2e"),
                bg_titlebar: hex_to_color("#1e1e2e"),
                bg_controls: hex_to_color("#1e1e2e"),
                bg_elevated: hex_to_color("#313244"),
                bg_input: hex_to_color("#2a2a3c"),
                hover: Color::from_rgba(1.0, 1.0, 1.0, 0.06),
                text_primary: hex_to_color("#e0e0e0"),
                text_secondary: hex_to_color("#a0a0b0"),
                text_tertiary: hex_to_color("#6c7086"),
                border: Color::from_rgba(1.0, 1.0, 1.0, 0.08),
                border_strong: Color::from_rgba(1.0, 1.0, 1.0, 0.18),
                track_bg: Color::from_rgba(1.0, 1.0, 1.0, 0.12),
                scrollbar_thumb: Color::from_rgba(1.0, 1.0, 1.0, 0.12),
                scrollbar_hover: Color::from_rgba(1.0, 1.0, 1.0, 0.20),
                danger: hex_to_color("#e81123"),
                success: hex_to_color("#10b981"),
                accent,
                accent_soft,
                accent_soft_hover,
                brand_from,
                brand_to,
                active_row_bg: accent_soft,
                active_row_text: accent,
                playing_bar: accent,
                tooltip_bg: hex_to_color("#313244"),
                tooltip_text: hex_to_color("#e0e0e0"),
                tooltip_border: Color::from_rgba(1.0, 1.0, 1.0, 0.18),
            }
        } else {
            Self {
                is_dark: false,
                bg_primary: hex_to_color("#f5f5fa"),
                bg_secondary: hex_to_color("#ffffff"),
                bg_sidebar: hex_to_color("#f5f5fa"),
                bg_lyrics: hex_to_color("#f5f5fa"),
                bg_titlebar: hex_to_color("#f5f5fa"),
                bg_controls: hex_to_color("#f5f5fa"),
                bg_elevated: hex_to_color("#ffffff"),
                bg_input: hex_to_color("#e8e7f0"),
                hover: Color::from_rgba(0.0, 0.0, 0.0, 0.05),
                text_primary: hex_to_color("#2a2a3c"),
                text_secondary: hex_to_color("#5c5c72"),
                text_tertiary: hex_to_color("#8a8a9e"),
                border: Color::from_rgba(0.0, 0.0, 0.0, 0.08),
                border_strong: Color::from_rgba(0.0, 0.0, 0.0, 0.18),
                track_bg: Color::from_rgba(0.0, 0.0, 0.0, 0.10),
                scrollbar_thumb: Color::from_rgba(0.0, 0.0, 0.0, 0.14),
                scrollbar_hover: Color::from_rgba(0.0, 0.0, 0.0, 0.24),
                danger: hex_to_color("#e81123"),
                success: hex_to_color("#10b981"),
                accent,
                accent_soft,
                accent_soft_hover,
                brand_from,
                brand_to,
                active_row_bg: accent_soft,
                active_row_text: accent,
                playing_bar: accent,
                tooltip_bg: hex_to_color("#ffffff"),
                tooltip_text: hex_to_color("#2a2a3c"),
                tooltip_border: Color::from_rgba(0.0, 0.0, 0.0, 0.18),
            }
        };

        if let Some(v) = variant {
            apply_profile_colors(&mut palette, &v.colors);
            if v.background.mode != BackgroundMode::Solid {
                let op = if v.background.panel_opacity.is_finite() {
                    v.background.panel_opacity.clamp(0.25, 1.0)
                } else {
                    0.78
                };
                palette.bg_primary = scale_alpha(palette.bg_primary, op);
                palette.bg_secondary = scale_alpha(palette.bg_secondary, op);
                palette.bg_sidebar = scale_alpha(palette.bg_sidebar, op);
                palette.bg_lyrics = scale_alpha(palette.bg_lyrics, op);
                palette.bg_controls = scale_alpha(palette.bg_controls, op);
                palette.bg_titlebar = scale_alpha(palette.bg_titlebar, op);
                // 浮层菜单/弹窗在花壁纸上保持较高不透明度确保清晰可读
                palette.bg_elevated = scale_alpha(palette.bg_elevated, op.max(0.88));
            }
        }

        // 对比度护栏：防止误配黑底黑字或白底白字导致界面完全不可读
        palette.text_primary =
            ensure_readable_contrast(palette.bg_primary, palette.text_primary, is_dark);
        palette.tooltip_text = palette.text_primary;
        palette
    }

    /// 读取指定色槽当前生效的颜色
    pub fn resolved_slot_color(&self, slot: ColorSlot) -> Color {
        match slot {
            ColorSlot::Accent => self.accent,
            ColorSlot::BgPrimary => self.bg_primary,
            ColorSlot::BgPanel => self.bg_secondary,
            ColorSlot::TextPrimary => self.text_primary,
            ColorSlot::TextSecondary => self.text_secondary,
            ColorSlot::BgTitlebar => self.bg_titlebar,
            ColorSlot::BgSidebar => self.bg_sidebar,
            ColorSlot::BgControls => self.bg_controls,
            ColorSlot::BgLyrics => self.bg_lyrics,
            ColorSlot::BgElevated => self.bg_elevated,
            ColorSlot::BgInput => self.bg_input,
            ColorSlot::TextTertiary => self.text_tertiary,
            ColorSlot::Border => self.border,
            ColorSlot::Hover => self.hover,
            ColorSlot::TrackBg => self.track_bg,
            ColorSlot::ActiveRowBg => self.active_row_bg,
            ColorSlot::ActiveRowText => self.active_row_text,
            ColorSlot::BrandFrom => self.brand_from,
            ColorSlot::BrandTo => self.brand_to,
            ColorSlot::Danger => self.danger,
            ColorSlot::Success => self.success,
        }
    }

    /// 构造对应的 Iced 0.13.1 Theme
    pub fn to_iced_theme(&self) -> Theme {
        Theme::custom(
            if self.is_dark {
                "FlashMusicDark".to_string()
            } else {
                "FlashMusicLight".to_string()
            },
            iced::theme::Palette {
                background: self.bg_primary,
                text: self.text_primary,
                primary: self.accent,
                success: self.success,
                danger: self.danger,
            },
        )
    }
}

fn color_to_rgb(c: Color) -> Rgb {
    Rgb {
        r: (c.r.clamp(0.0, 1.0) * 255.0).round() as u8,
        g: (c.g.clamp(0.0, 1.0) * 255.0).round() as u8,
        b: (c.b.clamp(0.0, 1.0) * 255.0).round() as u8,
    }
}

fn apply_profile_colors(palette: &mut UiPalette, colors: &AppearanceColorOverrides) {
    let parse = |hex: &Option<String>| -> Option<Color> {
        hex.as_deref()
            .and_then(parse_hex_rgba)
            .map(|(r, g, b, a)| Color::from_rgba8(r, g, b, a))
    };

    // 第一层：核心 6 色（含自动派生）
    if let Some(bg) = parse(&colors.bg_primary) {
        palette.bg_primary = bg;
        palette.bg_sidebar = bg;
        palette.bg_lyrics = bg;
        palette.bg_titlebar = bg;
        palette.bg_controls = bg;
        let rgb = color_to_rgb(bg);
        if is_color_dark(bg) {
            palette.bg_input = with_alpha(rgb_to_color(shade_rgb(rgb, 0.08)), bg.a);
        } else {
            palette.bg_input = with_alpha(rgb_to_color(shade_rgb(rgb, -0.06)), bg.a);
        }
    }
    if let Some(panel) = parse(&colors.bg_panel) {
        palette.bg_secondary = panel;
        let rgb = color_to_rgb(panel);
        if is_color_dark(panel) {
            palette.bg_elevated = with_alpha(rgb_to_color(shade_rgb(rgb, 0.10)), panel.a);
        } else {
            palette.bg_elevated = panel;
        }
        palette.tooltip_bg = palette.bg_elevated;
    }
    if let Some(controls) = parse(&colors.bg_controls) {
        palette.bg_controls = controls;
    }
    if let Some(tp) = parse(&colors.text_primary) {
        palette.text_primary = tp;
        palette.tooltip_text = tp;
    }
    if let Some(ts) = parse(&colors.text_secondary) {
        palette.text_secondary = ts;
        let derived = mix_rgb(color_to_rgb(ts), color_to_rgb(palette.bg_primary), 0.35);
        palette.text_tertiary = rgb_to_color(derived);
    }

    // 第二层：高级 15 色槽精确覆盖
    for &slot in ADVANCED_PANEL_SLOTS
        .iter()
        .chain(ADVANCED_TEXT_SLOTS.iter())
        .chain(ADVANCED_ACCENT_SLOTS.iter())
    {
        let Some(col) = colors
            .get(slot)
            .and_then(parse_hex_rgba)
            .map(|(r, g, b, a)| Color::from_rgba8(r, g, b, a))
        else {
            continue;
        };
        match slot {
            ColorSlot::BgTitlebar => palette.bg_titlebar = col,
            ColorSlot::BgSidebar => palette.bg_sidebar = col,
            ColorSlot::BgLyrics => palette.bg_lyrics = col,
            ColorSlot::BgElevated => {
                palette.bg_elevated = col;
                palette.tooltip_bg = col;
            }
            ColorSlot::BgInput => palette.bg_input = col,
            ColorSlot::TextTertiary => palette.text_tertiary = col,
            ColorSlot::Border => palette.border = col,
            ColorSlot::Hover => palette.hover = col,
            ColorSlot::TrackBg => palette.track_bg = col,
            ColorSlot::ActiveRowBg => palette.active_row_bg = col,
            ColorSlot::ActiveRowText => palette.active_row_text = col,
            ColorSlot::BrandFrom => palette.brand_from = col,
            ColorSlot::BrandTo => palette.brand_to = col,
            ColorSlot::Danger => palette.danger = col,
            ColorSlot::Success => palette.success = col,
            _ => {}
        }
    }
}

fn rgb_to_color(rgb: Rgb) -> Color {
    Color::from_rgb8(rgb.r, rgb.g, rgb.b)
}

fn rgba_to_color(rgba: Rgba) -> Color {
    Color::from_rgba8(rgba.r, rgba.g, rgba.b, rgba.a)
}

/// 将 `iced::Color` 格式化为 `#rrggbb`
pub fn color_to_hex(c: Color) -> String {
    let r = (c.r.clamp(0.0, 1.0) * 255.0).round() as u8;
    let g = (c.g.clamp(0.0, 1.0) * 255.0).round() as u8;
    let b = (c.b.clamp(0.0, 1.0) * 255.0).round() as u8;
    format!("#{r:02x}{g:02x}{b:02x}")
}

/// sRGB 近似相对亮度（WCAG 线性化，仅使用 RGB 通道）
fn relative_luminance(c: Color) -> f32 {
    let lin = |v: f32| {
        let v = v.clamp(0.0, 1.0);
        if v <= 0.04045 {
            v / 12.92
        } else {
            ((v + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * lin(c.r) + 0.7152 * lin(c.g) + 0.0722 * lin(c.b)
}

/// 根据实际颜色相对亮度判断底色是否偏深（用于跨深浅模式复用自定义方案时的派生与遮罩）
pub fn is_color_dark(c: Color) -> bool {
    relative_luminance(c) < 0.35
}

/// 计算前景色与背景色的 WCAG 对比度比值（1.0..=21.0）
pub fn contrast_ratio(bg: Color, fg: Color) -> f32 {
    let l_bg = relative_luminance(bg);
    let l_fg = relative_luminance(fg);
    (l_bg.max(l_fg) + 0.05) / (l_bg.min(l_fg) + 0.05)
}

/// 对比度护栏：当主文字与背景对比度 < 2.2 时按实际背景亮度选择对比度更高的默认文字色
pub fn ensure_readable_contrast(bg: Color, fg: Color, _is_dark: bool) -> Color {
    if contrast_ratio(bg, fg) < 2.2 {
        let light_fg = hex_to_color("#e0e0e0");
        let dark_fg = hex_to_color("#2a2a3c");
        if contrast_ratio(bg, light_fg) >= contrast_ratio(bg, dark_fg) {
            light_fg
        } else {
            dark_fg
        }
    } else {
        fg
    }
}

/// 将 `#rrggbb` 转换为 `iced::Color`
pub fn hex_to_color(hex: &str) -> Color {
    if let Some((r, g, b, a)) = parse_hex_rgba(hex) {
        return Color::from_rgba8(r, g, b, a);
    }
    Color::from_rgb8(139, 92, 246)
}

/// 调整颜色不透明度（覆写 alpha）
pub fn with_alpha(color: Color, alpha: f32) -> Color {
    Color {
        a: alpha.clamp(0.0, 1.0),
        ..color
    }
}

/// 按比例缩放颜色原有不透明度（保留 accent_soft / hover 的半透明属性）
pub fn scale_alpha(color: Color, factor: f32) -> Color {
    Color {
        a: (color.a * factor).clamp(0.0, 1.0),
        ..color
    }
}

/// 默认主界面与桌面歌词字体族名
pub const DEFAULT_FONT_FAMILY: &str = "Microsoft YaHei";

static ACTIVE_FONT_SCALE_PCT: std::sync::atomic::AtomicU32 =
    std::sync::atomic::AtomicU32::new(crate::models::DEFAULT_UI_FONT_SCALE);

/// 更新全局软件界面字体缩放百分比（80..=130，100 为原始 1:1 字号）
pub fn set_active_font_scale(percent: u32) {
    let clamped = crate::models::normalize_ui_font_scale(percent);
    ACTIVE_FONT_SCALE_PCT.store(clamped, std::sync::atomic::Ordering::Relaxed);
}

/// 获取当前全局软件界面字体缩放系数（0.80..=1.30）
#[inline]
pub fn active_font_scale() -> f32 {
    ACTIVE_FONT_SCALE_PCT.load(std::sync::atomic::Ordering::Relaxed) as f32 / 100.0
}

/// 按当前软件字体缩放系数计算字号（四舍五入至整像素，保证 tiny-skia 渲染清晰）
#[inline]
pub fn fs(base: f32) -> f32 {
    (base * active_font_scale()).round().max(9.0)
}

fn active_font_lock() -> &'static std::sync::RwLock<(&'static str, bool)> {
    static ACTIVE: std::sync::OnceLock<std::sync::RwLock<(&'static str, bool)>> =
        std::sync::OnceLock::new();
    ACTIVE.get_or_init(|| std::sync::RwLock::new((DEFAULT_FONT_FAMILY, true)))
}

fn intern_font_name(name: &str) -> &'static str {
    static INTERN: std::sync::OnceLock<
        std::sync::Mutex<std::collections::HashMap<String, &'static str>>,
    > = std::sync::OnceLock::new();
    let map = INTERN.get_or_init(|| std::sync::Mutex::new(std::collections::HashMap::new()));
    let mut guard = map.lock().unwrap();
    if let Some(&existing) = guard.get(name) {
        return existing;
    }
    let leaked: &'static str = Box::leak(name.to_string().into_boxed_str());
    guard.insert(name.to_string(), leaked);
    leaked
}

/// 更新全局活动字体族名（`None` 或空串恢复默认微软雅黑，并自动探测是否具备原生粗体字重）
pub fn set_active_font(family: Option<&str>) {
    let target = family
        .map(str::trim)
        .filter(|s| !s.is_empty() && !s.eq_ignore_ascii_case(DEFAULT_FONT_FAMILY))
        .map(intern_font_name)
        .unwrap_or(DEFAULT_FONT_FAMILY);
    let has_bold = if target == DEFAULT_FONT_FAMILY {
        true
    } else {
        crate::services::fonts::font_has_native_bold(target)
    };
    if let Ok(mut w) = active_font_lock().write() {
        *w = (target, has_bold);
    }
}

/// 获取当前活动字体族名
pub fn active_font_name() -> &'static str {
    active_font_lock()
        .read()
        .map(|g| g.0)
        .unwrap_or(DEFAULT_FONT_FAMILY)
}

/// 当前活动字体是否具备原生粗体字重
pub fn active_font_has_bold() -> bool {
    active_font_lock().read().map(|g| g.1).unwrap_or(true)
}

/// 全局常规字体（跟随用户选择的系统字体）
pub fn font_regular() -> iced::Font {
    iced::Font::with_name(active_font_name())
}

/// 全局中英俄粗体字（仅当所选字体自带原生 Bold 字重时使用 Bold，否则安全回退 Normal，防止单字重中文字体回退到无中文的 Segoe UI Bold 出现方框）
pub fn font_semibold() -> iced::Font {
    if active_font_has_bold() {
        iced::Font {
            weight: iced::font::Weight::Bold,
            ..font_regular()
        }
    } else {
        font_regular()
    }
}

/// 带全局实时字体的文本构造器（保证切换系统字体后设置页、标题栏、控制栏等所有文本即刻刷新）
pub fn ui_text<'a>(content: impl iced::widget::text::IntoFragment<'a>) -> iced::widget::Text<'a> {
    iced::widget::text(content).font(font_regular())
}

/// 构造「平时透明、滚动后显示 2000ms」的滚动条样式闭包
pub fn auto_hide_scrollable_style(
    palette: UiPalette,
    visible: bool,
) -> impl Fn(&Theme, scrollable::Status) -> scrollable::Style {
    move |_theme: &Theme, status: scrollable::Status| {
        let hovered = matches!(
            status,
            scrollable::Status::Hovered {
                is_vertical_scrollbar_hovered: true,
                ..
            } | scrollable::Status::Dragged {
                is_vertical_scrollbar_dragged: true,
                ..
            }
        );
        let scroller_color = if !visible && !hovered {
            Color::TRANSPARENT
        } else if hovered {
            palette.scrollbar_hover
        } else {
            palette.scrollbar_thumb
        };
        let rail = scrollable::Rail {
            background: None,
            border: Border::default(),
            scroller: scrollable::Scroller {
                color: scroller_color,
                border: Border {
                    radius: 4.0.into(),
                    ..Default::default()
                },
            },
        };
        scrollable::Style {
            container: container::Style::default(),
            vertical_rail: rail,
            horizontal_rail: scrollable::Rail {
                background: None,
                border: Border::default(),
                scroller: scrollable::Scroller {
                    color: Color::TRANSPARENT,
                    border: Border::default(),
                },
            },
            gap: None,
        }
    }
}

/// 通用悬停气泡提示样式（禁用 tiny-skia 模糊阴影以避免叠加黑块伪影）
pub fn tooltip_container_style(palette: UiPalette) -> impl Fn(&Theme) -> container::Style {
    move |_theme: &Theme| container::Style {
        background: Some(Background::Color(palette.tooltip_bg)),
        text_color: Some(palette.tooltip_text),
        border: Border {
            color: palette.tooltip_border,
            width: 1.0,
            radius: 5.0.into(),
        },
        shadow: Shadow::default(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::AppearanceBackgroundConfig;

    #[test]
    fn dark_and_light_palettes_match_design_tokens() {
        let dark = UiPalette::resolve("dark", false, "default");
        assert!(dark.is_dark);
        assert_eq!(dark.bg_primary, hex_to_color("#1e1e2e"));
        assert_eq!(dark.bg_sidebar, dark.bg_primary);
        assert_eq!(dark.bg_titlebar, dark.bg_primary);
        assert_eq!(dark.bg_controls, dark.bg_primary);
        assert_eq!(dark.accent, hex_to_color("#8b5cf6"));

        let light = UiPalette::resolve("light", true, "default");
        assert!(!light.is_dark);
        assert_eq!(light.bg_primary, hex_to_color("#f5f5fa"));
        assert_eq!(light.bg_sidebar, light.bg_primary);
        assert_eq!(light.bg_titlebar, light.bg_primary);
        assert_eq!(light.bg_controls, light.bg_primary);
        assert_eq!(light.accent, hex_to_color("#7c4dea"));
    }

    #[test]
    fn core_five_colors_derive_secondary_slots_and_advanced_overrides_win() {
        let mut prof = AppearanceProfile::new_default("p1".to_string(), "深海".to_string());
        prof.dark.colors.accent = Some("#22d3ee".to_string());
        prof.dark.colors.bg_primary = Some("#101828".to_string());
        prof.dark.colors.bg_panel = Some("#182236".to_string());
        prof.dark.colors.text_primary = Some("#f8fafc".to_string());
        prof.dark.colors.text_secondary = Some("#94a3b8".to_string());
        // 高级精确覆写应盖过派生值
        prof.dark.colors.bg_titlebar = Some("#05070d".to_string());
        // 浅色变体独立配置，互不干扰
        prof.light.colors.accent = Some("#0284c7".to_string());
        prof.light.colors.bg_primary = Some("#f0f9ff".to_string());

        let p_dark = UiPalette::resolve_with_profile("dark", false, "#f43f5e", Some(&prof), None);
        assert!(p_dark.is_dark);
        assert_eq!(p_dark.accent, hex_to_color("#22d3ee"));
        assert_eq!(p_dark.bg_primary, hex_to_color("#101828"));
        assert_eq!(p_dark.bg_lyrics, hex_to_color("#101828"));
        assert_eq!(p_dark.bg_secondary, hex_to_color("#182236"));
        assert_eq!(p_dark.bg_sidebar, p_dark.bg_primary);
        // 未显式指定 bg_controls 时应默认与 bg_primary 同色
        assert_eq!(p_dark.bg_controls, p_dark.bg_primary);
        assert_eq!(p_dark.bg_titlebar, hex_to_color("#05070d"));
        assert_eq!(p_dark.text_primary, hex_to_color("#f8fafc"));
        assert_eq!(p_dark.text_secondary, hex_to_color("#94a3b8"));

        // 高级精确覆写 bg_sidebar 应独立生效
        prof.dark.colors.bg_sidebar = Some("#0f172a".to_string());
        let p_dark_sidebar =
            UiPalette::resolve_with_profile("dark", false, "#f43f5e", Some(&prof), None);
        assert_eq!(p_dark_sidebar.bg_sidebar, hex_to_color("#0f172a"));
        prof.dark.colors.bg_sidebar = None;

        // 显式指定 bg_controls 应生效，且不计入高级覆写数（仅 bg_titlebar 算高级）
        prof.dark.colors.bg_controls = Some("#1e293b".to_string());
        let p_dark_controls =
            UiPalette::resolve_with_profile("dark", false, "#f43f5e", Some(&prof), None);
        assert_eq!(p_dark_controls.bg_controls, hex_to_color("#1e293b"));
        assert_eq!(prof.dark.colors.advanced_override_count(), 1);

        let p_light = UiPalette::resolve_with_profile("light", true, "#f43f5e", Some(&prof), None);
        assert!(!p_light.is_dark);
        assert_eq!(p_light.bg_primary, hex_to_color("#f0f9ff"));
        assert_eq!(p_light.bg_sidebar, p_light.bg_primary);
        assert_eq!(p_light.bg_titlebar, p_light.bg_primary);
        // 浅色模式下自定义强调色会按既定规则微微压暗以保证对比度
        assert_ne!(p_light.accent, hex_to_color("#22d3ee"));
    }

    #[test]
    fn wallpaper_and_image_backgrounds_apply_panel_opacity() {
        let mut prof = AppearanceProfile::new_default("p2".to_string(), "毛玻璃".to_string());
        prof.dark.background = AppearanceBackgroundConfig {
            mode: BackgroundMode::Wallpaper,
            image_path: None,
            blur: 18.0,
            scrim: 0.4,
            panel_opacity: 0.65,
        };
        let p = UiPalette::resolve_with_profile("dark", false, "default", Some(&prof), None);
        assert!((p.bg_primary.a - 0.65).abs() < 0.01);
        assert!((p.bg_sidebar.a - 0.65).abs() < 0.01);
        assert!((p.bg_controls.a - 0.65).abs() < 0.01);
        assert!((p.bg_titlebar.a - 0.65).abs() < 0.01);
        // 浮层弹窗最低保留 0.88 以确保可读性
        assert!((p.bg_elevated.a - 0.88).abs() < 0.01);

        // 浅色变体仍为纯色，不受深色变体背景影响
        let light = UiPalette::resolve_with_profile("light", false, "default", Some(&prof), None);
        assert_eq!(light.bg_primary.a, 1.0);

        // 深色改为纯色背景后恢复完全不透明
        prof.dark.background.mode = BackgroundMode::Solid;
        let solid = UiPalette::resolve_with_profile("dark", false, "default", Some(&prof), None);
        assert_eq!(solid.bg_primary.a, 1.0);
    }

    #[test]
    fn ensure_readable_contrast_and_ratio_work() {
        let black = hex_to_color("#000000");
        let white = hex_to_color("#ffffff");
        assert!((contrast_ratio(black, white) - 21.0).abs() < 0.1);
        assert_eq!(
            ensure_readable_contrast(black, black, true),
            hex_to_color("#e0e0e0")
        );
        assert_eq!(
            ensure_readable_contrast(white, white, false),
            hex_to_color("#2a2a3c")
        );
        assert_eq!(ensure_readable_contrast(black, white, true), white);
    }

    #[test]
    fn light_custom_profile_in_dark_mode_uses_actual_surface_luminance() {
        let mut prof = AppearanceProfile::new_default("prof_l".to_string(), "浅暖".to_string());
        prof.dark.colors.bg_primary = Some("#f6f1e7".to_string());
        prof.dark.colors.text_primary = Some("#f5f5f5".to_string());
        let p = UiPalette::resolve_with_profile("dark", true, "default", Some(&prof), None);
        // 尽管外层是深色模式，浅底色仍应回退到深色文字与压暗派生输入框底色
        assert_eq!(p.text_primary, hex_to_color("#2a2a3c"));
        assert!(relative_luminance(p.bg_input) < relative_luminance(p.bg_primary));
    }

    #[test]
    fn all_builtin_appearance_presets_meet_readable_contrast() {
        for preset in crate::models::builtin_appearance_presets() {
            for mode in ["dark", "light"] {
                let p =
                    UiPalette::resolve_with_profile(mode, false, "default", Some(&preset), None);
                assert_eq!(
                    p.bg_controls, p.bg_primary,
                    "预置 {} ({mode}) 控制栏底色应与主背景色相同",
                    preset.name
                );
                assert_eq!(
                    p.bg_sidebar, p.bg_primary,
                    "预置 {} ({mode}) 侧边栏底色应与主背景色相同",
                    preset.name
                );
                assert_eq!(
                    p.bg_titlebar, p.bg_primary,
                    "预置 {} ({mode}) 标题栏底色应与主背景色相同",
                    preset.name
                );
                let text_ratio = contrast_ratio(p.bg_primary, p.text_primary);
                assert!(
                    text_ratio >= 7.0,
                    "预置 {} ({mode}) 文字对比度过低: {text_ratio:.2}",
                    preset.name
                );
                let btn_ratio = contrast_ratio(p.accent, Color::WHITE);
                assert!(
                    btn_ratio >= 3.0,
                    "预置 {} ({mode}) 强调色白字对比度过低: {btn_ratio:.2}",
                    preset.name
                );
            }
        }
    }
}
