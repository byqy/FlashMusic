/// 主题内置强调色
pub const BUILTIN_ACCENT_DARK: &str = "#8b5cf6";
pub const BUILTIN_ACCENT_LIGHT: &str = "#7c4dea";
/// 默认紫色渐变两端
pub const DEFAULT_BRAND_FROM: &str = "#6366f1";
pub const DEFAULT_BRAND_TO: &str = "#8b5cf6";

/// 设置页 6 个预设主题色
pub const ACCENT_PRESETS: [(&str, &str); 6] = [
    ("violet", "#8b5cf6"),
    ("blue", "#3b82f6"),
    ("cyan", "#06b6d4"),
    ("green", "#10b981"),
    ("amber", "#f59e0b"),
    ("rose", "#ec4899"),
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rgb {
    pub r: u8,
    pub g: u8,
    pub b: u8,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rgba {
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub a: f32,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AccentPalette {
    pub accent: Rgb,
    pub accent_soft: Rgba,
    pub accent_soft_hover: Rgba,
    pub brand_from: Rgb,
    pub brand_to: Rgb,
}

/// 是否为合法的 #rrggbb
pub fn is_hex_color(value: &str) -> bool {
    let bytes = value.as_bytes();
    bytes.len() == 7 && bytes[0] == b'#' && bytes[1..].iter().all(|b| b.is_ascii_hexdigit())
}

pub fn parse_hex(value: &str) -> Option<Rgb> {
    if !is_hex_color(value) {
        return None;
    }
    let r = u8::from_str_radix(&value[1..3], 16).ok()?;
    let g = u8::from_str_radix(&value[3..5], 16).ok()?;
    let b = u8::from_str_radix(&value[5..7], 16).ok()?;
    Some(Rgb { r, g, b })
}

pub fn to_hex(c: Rgb) -> String {
    format!("#{:02x}{:02x}{:02x}", c.r, c.g, c.b)
}

/// 解析 `#rrggbb` 或 `#rrggbbaa` 为 `(r, g, b, alpha_0_1)`
pub fn parse_hex_rgba(value: &str) -> Option<(u8, u8, u8, f32)> {
    let s = value.trim().strip_prefix('#')?;
    match s.len() {
        6 => {
            let r = u8::from_str_radix(&s[0..2], 16).ok()?;
            let g = u8::from_str_radix(&s[2..4], 16).ok()?;
            let b = u8::from_str_radix(&s[4..6], 16).ok()?;
            Some((r, g, b, 1.0))
        }
        8 => {
            let r = u8::from_str_radix(&s[0..2], 16).ok()?;
            let g = u8::from_str_radix(&s[2..4], 16).ok()?;
            let b = u8::from_str_radix(&s[4..6], 16).ok()?;
            let a = u8::from_str_radix(&s[6..8], 16).ok()? as f32 / 255.0;
            Some((r, g, b, a))
        }
        _ => None,
    }
}

/// 校验并归一化 `#rrggbb` 或 `#rrggbbaa` 为小写十六进制字符串
pub fn normalize_hex_rgba(value: &str) -> Option<String> {
    let s = value.trim().strip_prefix('#')?;
    if (s.len() == 6 || s.len() == 8) && s.bytes().all(|b| b.is_ascii_hexdigit()) {
        Some(format!("#{}", s.to_ascii_lowercase()))
    } else {
        None
    }
}

/// 非法值收敛到 "default"
pub fn normalize_accent(value: &str) -> String {
    if is_hex_color(value) {
        value.to_ascii_lowercase()
    } else {
        "default".to_string()
    }
}

/// 混色：amount 为目标色 b 的占比
pub fn mix_rgb(a: Rgb, b: Rgb, amount: f64) -> Rgb {
    let t = amount.clamp(0.0, 1.0);
    let blend = |x: u8, y: u8| -> u8 {
        ((x as f64) + ((y as f64) - (x as f64)) * t)
            .round()
            .clamp(0.0, 255.0) as u8
    };
    Rgb {
        r: blend(a.r, b.r),
        g: blend(a.g, b.g),
        b: blend(a.b, b.b),
    }
}

/// amount > 0 提亮（混白），< 0 压暗（混黑）
pub fn shade_rgb(c: Rgb, amount: f64) -> Rgb {
    let target = if amount > 0.0 {
        Rgb {
            r: 255,
            g: 255,
            b: 255,
        }
    } else {
        Rgb { r: 0, g: 0, b: 0 }
    };
    mix_rgb(c, target, amount.abs())
}

fn rgb_to_hsl(c: Rgb) -> (f64, f64, f64) {
    let r = c.r as f64 / 255.0;
    let g = c.g as f64 / 255.0;
    let b = c.b as f64 / 255.0;
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let d = max - min;
    let mut h = 0.0;
    if d != 0.0 {
        if (max - r).abs() < f64::EPSILON {
            h = ((g - b) / d) % 6.0;
        } else if (max - g).abs() < f64::EPSILON {
            h = (b - r) / d + 2.0;
        } else {
            h = (r - g) / d + 4.0;
        }
        h *= 60.0;
        if h < 0.0 {
            h += 360.0;
        }
    }
    let l = (max + min) / 2.0;
    let s = if d == 0.0 {
        0.0
    } else {
        d / (1.0 - (2.0 * l - 1.0).abs())
    };
    (h, s, l)
}

fn hsl_to_rgb(h: f64, s: f64, l: f64) -> Rgb {
    let c = (1.0 - (2.0 * l - 1.0).abs()) * s;
    let x = c * (1.0 - (((h / 60.0) % 2.0) - 1.0).abs());
    let m = l - c / 2.0;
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
    let to_u8 = |v: f64| ((v + m) * 255.0).round().clamp(0.0, 255.0) as u8;
    Rgb {
        r: to_u8(r),
        g: to_u8(g),
        b: to_u8(b),
    }
}

/// 派生界面强调色与品牌渐变两端（同时支持 `#rrggbb` 与 `#rrggbbaa`）
pub fn derive_accent_palette(value: &str, is_dark: bool) -> AccentPalette {
    let parsed_custom = parse_hex_rgba(value).map(|(r, g, b, _)| Rgb { r, g, b });
    let is_custom = parsed_custom.is_some();
    let raw = parsed_custom.unwrap_or_else(|| {
        parse_hex(if is_dark {
            BUILTIN_ACCENT_DARK
        } else {
            BUILTIN_ACCENT_LIGHT
        })
        .unwrap()
    });

    let accent = if is_custom && !is_dark {
        shade_rgb(raw, -0.12)
    } else {
        raw
    };

    let (brand_from, brand_to) = if !is_custom {
        (
            parse_hex(DEFAULT_BRAND_FROM).unwrap(),
            parse_hex(DEFAULT_BRAND_TO).unwrap(),
        )
    } else {
        let (h, s, l) = rgb_to_hsl(raw);
        let from = hsl_to_rgb((h - 18.0 + 360.0) % 360.0, s, (l + 0.05).min(1.0));
        (from, raw)
    };

    AccentPalette {
        accent,
        accent_soft: Rgba {
            r: accent.r,
            g: accent.g,
            b: accent.b,
            a: 0.16,
        },
        accent_soft_hover: Rgba {
            r: accent.r,
            g: accent.g,
            b: accent.b,
            a: 0.26,
        },
        brand_from,
        brand_to,
    }
}

fn relative_luminance(c: Rgb) -> f64 {
    (0.299 * c.r as f64 + 0.587 * c.g as f64 + 0.114 * c.b as f64) / 255.0
}

/// 任务栏缩略图按钮图标色：按任务栏深浅自适应提亮或压暗，保证足够对比度
pub fn taskbar_accent_color(accent: &str, taskbar_dark: bool) -> (u8, u8, u8) {
    let mut rgb = parse_hex_rgba(accent)
        .map(|(r, g, b, _)| Rgb { r, g, b })
        .unwrap_or_else(|| {
            parse_hex(if taskbar_dark {
                BUILTIN_ACCENT_DARK
            } else {
                BUILTIN_ACCENT_LIGHT
            })
            .unwrap()
        });
    let mut lum = relative_luminance(rgb);
    if taskbar_dark {
        for _ in 0..24 {
            if lum >= 0.5 {
                break;
            }
            rgb = shade_rgb(rgb, 0.08);
            lum = relative_luminance(rgb);
        }
    } else {
        for _ in 0..24 {
            if lum <= 0.45 {
                break;
            }
            rgb = shade_rgb(rgb, -0.08);
            lum = relative_luminance(rgb);
        }
    }
    (rgb.r, rgb.g, rgb.b)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_accent_matches_builtin_tokens() {
        let dark = derive_accent_palette("default", true);
        assert_eq!(to_hex(dark.accent), "#8b5cf6");
        assert_eq!(to_hex(dark.brand_from), "#6366f1");
        assert_eq!(to_hex(dark.brand_to), "#8b5cf6");

        let light = derive_accent_palette("default", false);
        assert_eq!(to_hex(light.accent), "#7c4dea");
    }

    #[test]
    fn custom_accent_darkens_on_light_theme() {
        let dark = derive_accent_palette("#06b6d4", true);
        let light = derive_accent_palette("#06b6d4", false);
        assert!(relative_luminance(light.accent) < relative_luminance(dark.accent));
    }

    #[test]
    fn taskbar_color_adapts_to_taskbar_luminance() {
        let (r, g, b) = taskbar_accent_color("#111111", true);
        assert!(relative_luminance(Rgb { r, g, b }) >= 0.5);
        let (r2, g2, b2) = taskbar_accent_color("#eeeeee", false);
        assert!(
            relative_luminance(Rgb {
                r: r2,
                g: g2,
                b: b2
            }) <= 0.45
        );
    }

    #[test]
    fn parse_and_normalize_hex_rgba_variants() {
        assert_eq!(parse_hex_rgba("#8b5cf6"), Some((139, 92, 246, 1.0)));
        let rgba = parse_hex_rgba("#1e1e2e80").unwrap();
        assert_eq!((rgba.0, rgba.1, rgba.2), (30, 30, 46));
        assert!((rgba.3 - 128.0 / 255.0).abs() < 0.001);
        assert_eq!(parse_hex_rgba("#fff"), None);
        assert_eq!(parse_hex_rgba("8b5cf6"), None);
        assert_eq!(
            normalize_hex_rgba(" #AABBCCDD "),
            Some("#aabbccdd".to_string())
        );
        assert_eq!(normalize_hex_rgba("#12345"), None);
    }
}
