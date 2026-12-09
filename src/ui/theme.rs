//! 全局色彩板（UiPalette）与 Iced 0.13.1 闭包样式辅助工具

use iced::widget::{container, scrollable};
use iced::{Background, Border, Color, Shadow, Theme};

use crate::services::plugins::{parse_hex_rgba, AppearancePatch};
use crate::utils::accent::{derive_accent_palette, Rgb, Rgba};

/// 全局语义色板（Copy，零借用冲突）
#[derive(Debug, Clone, Copy)]
pub struct UiPalette {
    pub is_dark: bool,
    pub bg_primary: Color,
    pub bg_secondary: Color,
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
    pub accent: Color,
    pub accent_soft: Color,
    pub accent_soft_hover: Color,
    pub brand_from: Color,
    pub brand_to: Color,
}

impl UiPalette {
    /// 根据主题设置（"system" / "dark" / "light"）、系统深浅色与自定义强调色计算最终色板
    pub fn resolve(theme_mode: &str, system_dark: bool, accent_color: &str) -> Self {
        Self::resolve_with_appearance(theme_mode, system_dark, accent_color, None)
    }

    /// 带可选通用外观覆写（来自已启用插件的 `AppearancePatch`）的色板解析
    pub fn resolve_with_appearance(
        theme_mode: &str,
        system_dark: bool,
        accent_color: &str,
        patch: Option<&AppearancePatch>,
    ) -> Self {
        let base_dark = match theme_mode {
            "dark" => true,
            "light" => false,
            _ => system_dark,
        };
        let is_dark = match patch.and_then(|p| p.base.as_deref()) {
            Some("dark") => true,
            Some("light") => false,
            _ => base_dark,
        };
        // 用户手动选定的强调色始终优先；仅当用户保持默认色时采纳外观覆写中的默认 accent
        let effective_accent = if accent_color == "default" {
            patch
                .and_then(|p| p.accent.as_deref())
                .unwrap_or(accent_color)
        } else {
            accent_color
        };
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
                bg_titlebar: hex_to_color("#181825"),
                bg_controls: hex_to_color("#252536"),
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
                accent,
                accent_soft,
                accent_soft_hover,
                brand_from,
                brand_to,
            }
        } else {
            Self {
                is_dark: false,
                bg_primary: hex_to_color("#f5f5fa"),
                bg_secondary: hex_to_color("#ffffff"),
                bg_titlebar: hex_to_color("#eeedf3"),
                bg_controls: hex_to_color("#f0eff6"),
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
                accent,
                accent_soft,
                accent_soft_hover,
                brand_from,
                brand_to,
            }
        };

        if let Some(p) = patch {
            let apply_opt = |dst: &mut Color, src: &Option<String>| {
                if let Some(hex) = src.as_deref() {
                    if let Some((r, g, b, a)) = parse_hex_rgba(hex) {
                        *dst = Color::from_rgba8(r, g, b, a);
                    }
                }
            };
            apply_opt(&mut palette.bg_primary, &p.colors.bg_primary);
            apply_opt(&mut palette.bg_secondary, &p.colors.bg_secondary);
            apply_opt(&mut palette.bg_titlebar, &p.colors.bg_titlebar);
            apply_opt(&mut palette.bg_controls, &p.colors.bg_controls);
            apply_opt(&mut palette.bg_elevated, &p.colors.bg_elevated);
            apply_opt(&mut palette.bg_input, &p.colors.bg_input);
            apply_opt(&mut palette.text_primary, &p.colors.text_primary);
            apply_opt(&mut palette.text_secondary, &p.colors.text_secondary);
            apply_opt(&mut palette.text_tertiary, &p.colors.text_tertiary);
            apply_opt(&mut palette.border, &p.colors.border);
            apply_opt(&mut palette.hover, &p.colors.hover);

            // 存在图片或渐变背景时，按 surface 叠层透明度柔化面板底色以透出底层背景
            let (panel_op, ctrl_op, title_op) = p.effective_opacities();
            if panel_op < 0.999 {
                palette.bg_primary = scale_alpha(palette.bg_primary, panel_op);
                palette.bg_secondary = scale_alpha(palette.bg_secondary, panel_op);
            }
            if ctrl_op < 0.999 {
                palette.bg_controls = scale_alpha(palette.bg_controls, ctrl_op);
            }
            if title_op < 0.999 {
                palette.bg_titlebar = scale_alpha(palette.bg_titlebar, title_op);
            }
        }

        palette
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
                success: hex_to_color("#10b981"),
                danger: self.danger,
            },
        )
    }
}

fn rgb_to_color(rgb: Rgb) -> Color {
    Color::from_rgb8(rgb.r, rgb.g, rgb.b)
}

fn rgba_to_color(rgba: Rgba) -> Color {
    Color::from_rgba8(rgba.r, rgba.g, rgba.b, rgba.a)
}

/// 将 `#rrggbb` 转换为 `iced::Color`
pub fn hex_to_color(hex: &str) -> Color {
    let s = hex.trim().strip_prefix('#').unwrap_or(hex.trim());
    if s.len() == 6 {
        if let (Ok(r), Ok(g), Ok(b)) = (
            u8::from_str_radix(&s[0..2], 16),
            u8::from_str_radix(&s[2..4], 16),
            u8::from_str_radix(&s[4..6], 16),
        ) {
            return Color::from_rgb8(r, g, b);
        }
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
        background: Some(Background::Color(palette.bg_elevated)),
        text_color: Some(palette.text_primary),
        border: Border {
            color: palette.border_strong,
            width: 1.0,
            radius: 5.0.into(),
        },
        shadow: Shadow::default(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dark_and_light_palettes_match_design_tokens() {
        let dark = UiPalette::resolve("dark", false, "default");
        assert!(dark.is_dark);
        assert_eq!(dark.bg_primary, hex_to_color("#1e1e2e"));
        assert_eq!(dark.accent, hex_to_color("#8b5cf6"));

        let light = UiPalette::resolve("light", true, "default");
        assert!(!light.is_dark);
        assert_eq!(light.bg_primary, hex_to_color("#f5f5fa"));
        assert_eq!(light.accent, hex_to_color("#7c4dea"));
    }

    #[test]
    fn appearance_patch_overrides_palette_and_respects_user_accent() {
        use crate::services::plugins::{AppearanceBackground, AppearanceColors, AppearanceSurface};

        let patch = AppearancePatch {
            base: Some("dark".to_string()),
            accent: Some("#22d3ee".to_string()),
            background: Some(AppearanceBackground::Gradient {
                from: "#0f172a".to_string(),
                to: "#1e1b4b".to_string(),
                via: None,
                angle: 135.0,
            }),
            surface: AppearanceSurface {
                panel_opacity: Some(0.65),
                controls_opacity: None,
                titlebar_opacity: None,
            },
            colors: AppearanceColors {
                bg_primary: Some("#101420".to_string()),
                ..Default::default()
            },
        };

        // 用户使用默认强调色时，采纳外观覆写中的 accent，且面板底色乘以 panel_opacity
        let p_default = UiPalette::resolve_with_appearance("light", false, "default", Some(&patch));
        assert!(p_default.is_dark);
        assert_eq!(p_default.accent, hex_to_color("#22d3ee"));
        assert!((p_default.bg_primary.a - 0.65).abs() < 0.01);

        // 用户手动选定了强调色时，用户颜色优先
        let p_custom = UiPalette::resolve_with_appearance("light", false, "#f43f5e", Some(&patch));
        assert_eq!(p_custom.accent, hex_to_color("#f43f5e"));
    }
}
