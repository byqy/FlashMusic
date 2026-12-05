//! 全局色彩板（UiPalette）与 Iced 0.13.1 闭包样式辅助工具

use iced::widget::{container, scrollable};
use iced::{Background, Border, Color, Shadow, Theme};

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
        let is_dark = match theme_mode {
            "dark" => true,
            "light" => false,
            _ => system_dark,
        };
        let vars = derive_accent_palette(accent_color, is_dark);
        let accent = rgb_to_color(vars.accent);
        let accent_soft = rgba_to_color(vars.accent_soft);
        let accent_soft_hover = rgba_to_color(vars.accent_soft_hover);
        let brand_from = rgb_to_color(vars.brand_from);
        let brand_to = rgb_to_color(vars.brand_to);

        if is_dark {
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

/// 全局中英俄粗体字（msyhbd.ttc 为 Bold，避免请求 Semibold 回退至无中文的 Segoe UI）
pub fn font_semibold() -> iced::Font {
    iced::Font {
        weight: iced::font::Weight::Bold,
        ..iced::Font::with_name("Microsoft YaHei")
    }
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

/// 通用悬停气泡提示样式
pub fn tooltip_container_style(palette: UiPalette) -> impl Fn(&Theme) -> container::Style {
    move |_theme: &Theme| container::Style {
        background: Some(Background::Color(palette.bg_elevated)),
        text_color: Some(palette.text_primary),
        border: Border {
            color: palette.border,
            width: 1.0,
            radius: 5.0.into(),
        },
        shadow: Shadow {
            color: Color::from_rgba(0.0, 0.0, 0.0, 0.25),
            offset: iced::Vector::new(0.0, 2.0),
            blur_radius: 8.0,
        },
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
}
