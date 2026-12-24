//! 全局色彩板（UiPalette）与 Iced 0.13.1 闭包样式辅助工具

use iced::widget::{container, scrollable};
use iced::{Background, Border, Color, Shadow, Theme};

use crate::services::plugins::{parse_hex_rgba, AppearanceBackground, AppearancePatch};
use crate::utils::accent::{derive_accent_palette, Rgb, Rgba};

/// 阴影强度档位
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum ShadowStrength {
    #[default]
    None,
    Subtle,
    Medium,
    Strong,
}

/// 主窗框架形态（贴边或悬浮卡片）
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum ChromeStyle {
    #[default]
    Classic,
    Floating,
}

/// 分隔线形态
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum DividerStyle {
    #[default]
    Line,
    None,
    Gap,
}

/// 歌曲行选中态风格
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum SongActiveStyle {
    #[default]
    Tint,
    Pill,
    LeftBar,
    Border,
}

/// 播放键风格
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum PlayButtonStyle {
    #[default]
    Gradient,
    Solid,
    Outline,
    Glass,
}

/// 进度条拇指形态
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum ProgressThumb {
    #[default]
    Dot,
    Bar,
    HoverOnly,
}

/// 歌词对齐方式
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum LyricAlign {
    #[default]
    Center,
    Left,
}

/// 歌词高亮模式（双色硬边界连续扫描 / 整句高亮）
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum LyricHighlightMode {
    #[default]
    KaraokeSweep,
    SolidHighlight,
}

/// 侧栏选中态风格
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum SidebarActiveStyle {
    #[default]
    Tint,
    LeftBar,
    Pill,
}

/// 标题栏搜索框形态
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum TitlebarSearchStyle {
    #[default]
    Rounded,
    Pill,
    Underline,
}

/// 主题几何与组件样式令牌（Copy，渲染路径零堆分配；默认值严格对齐原生基线）
#[derive(Debug, Clone, Copy)]
pub struct UiStyleTokens {
    pub radius_sm: f32,
    pub radius_md: f32,
    pub radius_lg: f32,
    pub radius_pill: f32,
    pub radius_panel: f32,
    pub border_width: f32,
    pub shadow_strength: ShadowStrength,
    pub shadow_color: Option<Color>,
    pub chrome_style: ChromeStyle,
    pub divider_style: DividerStyle,
    pub song_row_height: f32,
    pub song_active_style: SongActiveStyle,
    pub zebra_stripe: Option<Color>,
    pub play_button_style: PlayButtonStyle,
    pub play_button_radius: Option<f32>,
    pub play_button_glow: f32,
    pub progress_height: f32,
    pub progress_thumb: ProgressThumb,
    pub lyric_align: LyricAlign,
    pub lyric_highlight_mode: LyricHighlightMode,
    pub lyric_active_scale: f32,
    pub lyric_inactive_opacity: f32,
    pub lyric_fade_mask_ratio: f32,
    pub lyric_line_height: f32,
    pub sidebar_active_style: SidebarActiveStyle,
    pub sidebar_item_radius: f32,
    pub sidebar_item_height: f32,
    pub titlebar_search_style: TitlebarSearchStyle,
    pub titlebar_separator: bool,
    pub font_scale_offset: i32,
}

impl Default for UiStyleTokens {
    fn default() -> Self {
        Self {
            radius_sm: 5.0,
            radius_md: 6.0,
            radius_lg: 10.0,
            radius_pill: 999.0,
            radius_panel: 10.0,
            border_width: 1.0,
            shadow_strength: ShadowStrength::None,
            shadow_color: None,
            chrome_style: ChromeStyle::Classic,
            divider_style: DividerStyle::Line,
            song_row_height: 34.0,
            song_active_style: SongActiveStyle::Tint,
            zebra_stripe: None,
            play_button_style: PlayButtonStyle::Gradient,
            play_button_radius: None,
            play_button_glow: 0.0,
            progress_height: 3.0,
            progress_thumb: ProgressThumb::Dot,
            lyric_align: LyricAlign::Center,
            lyric_highlight_mode: LyricHighlightMode::KaraokeSweep,
            lyric_active_scale: 1.4,
            lyric_inactive_opacity: 0.42,
            lyric_fade_mask_ratio: 0.15,
            lyric_line_height: 50.0,
            sidebar_active_style: SidebarActiveStyle::Tint,
            sidebar_item_radius: 6.0,
            sidebar_item_height: 30.0,
            titlebar_search_style: TitlebarSearchStyle::Rounded,
            titlebar_separator: true,
            font_scale_offset: 0,
        }
    }
}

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
    pub glass_highlight: Color,
    pub modal_scrim: Color,
    /// 歌词组件可选颜色覆写（None 时严格保留原生基线视觉）
    pub lyric_active_color: Option<Color>,
    pub lyric_inactive_color: Option<Color>,
    pub lyric_played_from: Option<Color>,
    pub lyric_played_to: Option<Color>,
    /// 桌面歌词未唱部分 RGB 覆写（None 时沿用深浅默认色）
    pub desktop_unplayed_rgb: Option<(u8, u8, u8)>,
    pub tokens: UiStyleTokens,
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
        // 默认尊重用户手动选色；主题声明 accent_policy="prefer_theme" 时主题优先
        let prefer_theme = patch.and_then(|p| p.accent_policy.as_deref()) == Some("prefer_theme");
        let effective_accent = if !prefer_theme && accent_color != "default" {
            accent_color
        } else {
            patch
                .and_then(|p| p.accent.as_deref())
                .unwrap_or(accent_color)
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
                bg_sidebar: hex_to_color("#232334"),
                bg_lyrics: hex_to_color("#1e1e2e"),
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
                glass_highlight: Color::from_rgba(1.0, 1.0, 1.0, 0.12),
                modal_scrim: Color::from_rgba(0.0, 0.0, 0.0, 0.45),
                lyric_active_color: None,
                lyric_inactive_color: None,
                lyric_played_from: None,
                lyric_played_to: None,
                desktop_unplayed_rgb: None,
                tokens: UiStyleTokens::default(),
            }
        } else {
            Self {
                is_dark: false,
                bg_primary: hex_to_color("#f5f5fa"),
                bg_secondary: hex_to_color("#ffffff"),
                bg_sidebar: hex_to_color("#ffffff"),
                bg_lyrics: hex_to_color("#f5f5fa"),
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
                glass_highlight: Color::from_rgba(1.0, 1.0, 1.0, 0.35),
                modal_scrim: Color::from_rgba(0.0, 0.0, 0.0, 0.35),
                lyric_active_color: None,
                lyric_inactive_color: None,
                lyric_played_from: None,
                lyric_played_to: None,
                desktop_unplayed_rgb: None,
                tokens: UiStyleTokens::default(),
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
            apply_opt(&mut palette.bg_sidebar, &p.colors.bg_sidebar);
            apply_opt(&mut palette.bg_lyrics, &p.colors.bg_lyrics);
            apply_opt(&mut palette.bg_titlebar, &p.colors.bg_titlebar);
            apply_opt(&mut palette.bg_controls, &p.colors.bg_controls);
            apply_opt(&mut palette.bg_elevated, &p.colors.bg_elevated);
            apply_opt(&mut palette.bg_input, &p.colors.bg_input);
            apply_opt(&mut palette.text_primary, &p.colors.text_primary);
            apply_opt(&mut palette.text_secondary, &p.colors.text_secondary);
            apply_opt(&mut palette.text_tertiary, &p.colors.text_tertiary);
            apply_opt(&mut palette.border, &p.colors.border);
            apply_opt(&mut palette.hover, &p.colors.hover);
            apply_opt(&mut palette.border_strong, &p.colors.border_strong);
            apply_opt(&mut palette.track_bg, &p.colors.track_bg);
            apply_opt(&mut palette.scrollbar_thumb, &p.colors.scrollbar_thumb);
            apply_opt(&mut palette.scrollbar_hover, &p.colors.scrollbar_hover);
            apply_opt(&mut palette.danger, &p.colors.danger);
            apply_opt(&mut palette.success, &p.colors.success);
            apply_opt(&mut palette.accent_soft, &p.colors.accent_soft);
            apply_opt(&mut palette.accent_soft_hover, &p.colors.accent_soft_hover);
            apply_opt(&mut palette.brand_from, &p.colors.brand_from);
            apply_opt(&mut palette.brand_to, &p.colors.brand_to);
            apply_opt(&mut palette.active_row_bg, &p.colors.active_row_bg);
            apply_opt(&mut palette.active_row_text, &p.colors.active_row_text);
            apply_opt(&mut palette.playing_bar, &p.colors.playing_bar);
            apply_opt(&mut palette.tooltip_bg, &p.colors.tooltip_bg);
            apply_opt(&mut palette.tooltip_text, &p.colors.tooltip_text);
            apply_opt(&mut palette.tooltip_border, &p.colors.tooltip_border);
            apply_opt(&mut palette.glass_highlight, &p.colors.glass_highlight);

            // 未显式覆写侧栏/歌词底色时，继承主面板与歌曲列表底色
            if p.colors.bg_sidebar.is_none() {
                palette.bg_sidebar = palette.bg_secondary;
            }
            if p.colors.bg_lyrics.is_none() {
                palette.bg_lyrics = palette.bg_primary;
            }

            // 按 surface 六区域透明度与底层富背景预混合为不透明色：
            // tiny-skia 对不透明色块走 memset 快路径，避免大面板每帧逐像素 SourceOver 混合。
            let (panel_op, sidebar_op, lyrics_op, ctrl_op, title_op, elevated_op) =
                p.effective_all_opacities();
            let fallback_bg = palette.bg_primary;
            let rich_bg = p.effective_background_layers().first();
            let blend_surface = |c: Color, op: f32, (x, y): (f32, f32)| -> Color {
                if op >= 0.999 {
                    return c;
                }
                match rich_bg {
                    // 图片壁纸保留半透明面板以透出底层图像；纯色/渐变/Mesh 按区域预合成为不透明色
                    Some(AppearanceBackground::Image { .. }) | None => scale_alpha(c, op),
                    Some(bg) => {
                        let under = sample_rich_background(bg, x, y, fallback_bg);
                        blend_opaque(under, c, op)
                    }
                }
            };
            palette.bg_primary = blend_surface(palette.bg_primary, panel_op, (0.50, 0.50));
            palette.bg_secondary = blend_surface(palette.bg_secondary, panel_op, (0.50, 0.50));
            palette.bg_sidebar = blend_surface(palette.bg_sidebar, sidebar_op, (0.08, 0.50));
            palette.bg_lyrics = blend_surface(palette.bg_lyrics, lyrics_op, (0.68, 0.42));
            palette.bg_controls = blend_surface(palette.bg_controls, ctrl_op, (0.50, 0.92));
            palette.bg_titlebar = blend_surface(palette.bg_titlebar, title_op, (0.50, 0.04));
            palette.bg_elevated = blend_surface(palette.bg_elevated, elevated_op, (0.50, 0.50));
            apply_opt(&mut palette.modal_scrim, &p.surface.modal_scrim);
            let color_of = |hex: &Option<String>| -> Option<Color> {
                hex.as_deref()
                    .and_then(parse_hex_rgba)
                    .map(|(r, g, b, a)| Color::from_rgba8(r, g, b, a))
            };
            palette.lyric_active_color = color_of(&p.components.lyrics.active_color);
            palette.lyric_inactive_color = color_of(&p.components.lyrics.inactive_color);
            palette.lyric_played_from = color_of(&p.components.lyrics.played_from);
            palette.lyric_played_to = color_of(&p.components.lyrics.played_to);
            palette.desktop_unplayed_rgb = p
                .components
                .desktop_lyrics
                .unplayed_color
                .as_deref()
                .and_then(parse_hex_rgba)
                .map(|(r, g, b, _)| (r, g, b));
            palette.tokens = parse_style_tokens(p);
        }

        // 对比度护栏：防止主题误配黑底黑字或白底白字导致完全不可读
        palette.text_primary =
            ensure_readable_contrast(palette.bg_primary, palette.text_primary, is_dark);
        palette
    }

    /// 判断五个铺满窗口的主面板底色是否均已不透明（此时底层 bg_layer 被 100% 遮挡，可直接跳过绘制）
    pub fn is_background_fully_occluded(&self) -> bool {
        self.bg_primary.a >= 0.999
            && self.bg_titlebar.a >= 0.999
            && self.bg_controls.a >= 0.999
            && self.bg_sidebar.a >= 0.999
            && self.bg_lyrics.a >= 0.999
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

/// 安全浮点钳位（过滤 NaN/Infinity，越界值回退默认）
fn clamp_opt(val: Option<f32>, def: f32, lo: f32, hi: f32) -> f32 {
    val.filter(|x| x.is_finite()).unwrap_or(def).clamp(lo, hi)
}

/// 将主题几何与组件声明解析为紧凑 Copy 渲染令牌（全部数值做 is_finite 与上下界钳位）
fn parse_style_tokens(p: &AppearancePatch) -> UiStyleTokens {
    let mut t = UiStyleTokens::default();
    let g = &p.geometry;
    t.radius_sm = clamp_opt(g.radius_sm, t.radius_sm, 0.0, 10.0);
    t.radius_md = clamp_opt(g.radius_md, t.radius_md, 0.0, 14.0);
    t.radius_lg = clamp_opt(g.radius_lg, t.radius_lg, 0.0, 20.0);
    t.radius_pill = clamp_opt(g.radius_pill, t.radius_pill, 0.0, 999.0);
    t.radius_panel = clamp_opt(g.radius_panel, t.radius_panel, 0.0, 16.0);
    t.border_width = clamp_opt(g.border_width, t.border_width, 0.0, 2.0);
    t.shadow_strength = match g.shadow_strength.as_deref() {
        Some("subtle") => ShadowStrength::Subtle,
        Some("medium") => ShadowStrength::Medium,
        Some("strong") => ShadowStrength::Strong,
        _ => ShadowStrength::None,
    };
    t.shadow_color = g
        .shadow_color
        .as_deref()
        .and_then(parse_hex_rgba)
        .map(|(r, g, b, a)| Color::from_rgba8(r, g, b, a));

    t.chrome_style = match p.surface.chrome_style.as_deref() {
        Some(s) if s.eq_ignore_ascii_case("floating") => ChromeStyle::Floating,
        _ => ChromeStyle::Classic,
    };
    t.divider_style = match p.surface.divider_style.as_deref() {
        Some(s) if s.eq_ignore_ascii_case("none") => DividerStyle::None,
        Some(s) if s.eq_ignore_ascii_case("gap") => DividerStyle::Gap,
        _ => DividerStyle::Line,
    };

    let c = &p.components;
    t.song_row_height = match c.song_list.density.as_deref() {
        Some("compact") => 30.0,
        Some("comfortable") => 40.0,
        _ => 34.0,
    };
    t.song_active_style = match c.song_list.active_style.as_deref() {
        Some("pill") => SongActiveStyle::Pill,
        Some("left_bar") => SongActiveStyle::LeftBar,
        Some("border") => SongActiveStyle::Border,
        _ => SongActiveStyle::Tint,
    };
    t.zebra_stripe = c
        .song_list
        .zebra_stripe
        .as_deref()
        .and_then(parse_hex_rgba)
        .map(|(r, g, b, a)| Color::from_rgba8(r, g, b, a));

    t.play_button_style = match c.controls.play_button_style.as_deref() {
        Some("solid") => PlayButtonStyle::Solid,
        Some("outline") => PlayButtonStyle::Outline,
        Some("glass") => PlayButtonStyle::Glass,
        _ => PlayButtonStyle::Gradient,
    };
    t.play_button_radius = c
        .controls
        .play_button_radius
        .filter(|v| v.is_finite())
        .map(|v| v.clamp(0.0, 32.0));
    t.play_button_glow = clamp_opt(c.controls.play_button_glow, 0.0, 0.0, 1.0);
    t.progress_height = clamp_opt(c.controls.progress_height, 3.0, 2.0, 6.0);
    t.progress_thumb = match c.controls.progress_thumb.as_deref() {
        Some("bar") => ProgressThumb::Bar,
        Some("hover_only") => ProgressThumb::HoverOnly,
        _ => ProgressThumb::Dot,
    };

    t.lyric_align = match c.lyrics.align.as_deref() {
        Some("left") => LyricAlign::Left,
        _ => LyricAlign::Center,
    };
    t.lyric_highlight_mode = match c.lyrics.highlight_mode.as_deref() {
        Some("solid_highlight") => LyricHighlightMode::SolidHighlight,
        _ => LyricHighlightMode::KaraokeSweep,
    };
    t.lyric_active_scale = clamp_opt(c.lyrics.active_scale, 1.4, 1.15, 1.6);
    t.lyric_inactive_opacity = clamp_opt(c.lyrics.inactive_opacity, 0.42, 0.2, 0.7);
    t.lyric_fade_mask_ratio = clamp_opt(c.lyrics.fade_mask_ratio, 0.18, 0.0, 0.25);
    t.lyric_line_height = clamp_opt(c.lyrics.line_height, 50.0, 40.0, 64.0);

    t.sidebar_active_style = match c.sidebar.active_style.as_deref() {
        Some("left_bar") => SidebarActiveStyle::LeftBar,
        Some("pill") => SidebarActiveStyle::Pill,
        _ => SidebarActiveStyle::Tint,
    };
    t.sidebar_item_radius = clamp_opt(c.sidebar.item_radius, 6.0, 0.0, 14.0);
    t.sidebar_item_height = clamp_opt(c.sidebar.item_height, 30.0, 30.0, 38.0);

    t.titlebar_search_style = match c.titlebar.search_style.as_deref() {
        Some("pill") => TitlebarSearchStyle::Pill,
        Some("underline") => TitlebarSearchStyle::Underline,
        _ => TitlebarSearchStyle::Rounded,
    };
    t.titlebar_separator = c.titlebar.separator.unwrap_or(true);
    t.font_scale_offset = p.typography.font_scale_offset.unwrap_or(0).clamp(-5, 5);
    t
}

fn rgb_to_color(rgb: Rgb) -> Color {
    Color::from_rgb8(rgb.r, rgb.g, rgb.b)
}

fn rgba_to_color(rgba: Rgba) -> Color {
    Color::from_rgba8(rgba.r, rgba.g, rgba.b, rgba.a)
}

/// sRGB 近似相对亮度（WCAG 线性化）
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

/// 对比度护栏：当主文字与背景对比度 < 2.2 时回退到基准深浅色默认主文字色
pub fn ensure_readable_contrast(bg: Color, fg: Color, is_dark: bool) -> Color {
    let l_bg = relative_luminance(bg);
    let l_fg = relative_luminance(fg);
    let ratio = (l_bg.max(l_fg) + 0.05) / (l_bg.min(l_fg) + 0.05);
    if ratio < 2.2 {
        if is_dark {
            hex_to_color("#e0e0e0")
        } else {
            hex_to_color("#2a2a3c")
        }
    } else {
        fg
    }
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

/// 将半透明面板色与底层背景色预混合，输出不透明合成色（底层不透明时 alpha 恒为 1.0）
fn blend_opaque(under: Color, top: Color, opacity: f32) -> Color {
    let a = (top.a * opacity.clamp(0.0, 1.0)).clamp(0.0, 1.0);
    let out_a = a + under.a * (1.0 - a);
    if out_a <= 0.0 {
        return Color::TRANSPARENT;
    }
    Color {
        r: (top.r * a + under.r * under.a * (1.0 - a)) / out_a,
        g: (top.g * a + under.g * under.a * (1.0 - a)) / out_a,
        b: (top.b * a + under.b * under.a * (1.0 - a)) / out_a,
        a: out_a,
    }
}

/// 在有序色标中按 t 线性插值
fn sample_stops(stops: &[(f32, Color)], t: f32) -> Color {
    if stops.is_empty() {
        return Color::BLACK;
    }
    if t <= stops[0].0 {
        return stops[0].1;
    }
    for w in stops.windows(2) {
        if t <= w[1].0 {
            let span = (w[1].0 - w[0].0).max(1e-5);
            let k = (t - w[0].0) / span;
            let (a, b) = (w[0].1, w[1].1);
            return Color {
                r: a.r + (b.r - a.r) * k,
                g: a.g + (b.g - a.g) * k,
                b: a.b + (b.b - a.b) * k,
                a: a.a + (b.a - a.a) * k,
            };
        }
    }
    stops[stops.len() - 1].1
}

/// 按归一化坐标 (x, y) 采样底层富背景色，用于把半透明面板烘焙为不透明分层色
fn sample_rich_background(bg: &AppearanceBackground, x: f32, y: f32, fallback: Color) -> Color {
    let parse = |hex: &str| -> Option<Color> {
        parse_hex_rgba(hex).map(|(r, g, b, a)| Color::from_rgba8(r, g, b, a))
    };
    match bg {
        AppearanceBackground::Solid { color } => parse(color).unwrap_or(fallback),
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
            let mut resolved: Vec<(f32, Color)> = stops
                .iter()
                .filter_map(|s| parse(&s.color).map(|c| (s.offset.clamp(0.0, 1.0), c)))
                .collect();
            if resolved.is_empty() {
                let first = from.as_deref().or(via.as_deref()).and_then(parse);
                let last = to.as_deref().and_then(parse);
                if let (Some(a), Some(b)) = (first, last) {
                    resolved = vec![(0.0, a), (1.0, b)];
                }
            }
            if resolved.is_empty() {
                return fallback;
            }
            resolved.sort_by(|a, b| a.0.total_cmp(&b.0));
            let t = if kind
                .as_deref()
                .is_some_and(|k| k.eq_ignore_ascii_case("radial"))
            {
                let cx = cx.filter(|v| v.is_finite()).unwrap_or(0.5).clamp(0.0, 1.0);
                let cy = cy.filter(|v| v.is_finite()).unwrap_or(0.5).clamp(0.0, 1.0);
                let dx = x - cx;
                let dy = y - cy;
                (dx * dx + dy * dy).sqrt() / 2.0_f32.sqrt()
            } else {
                let rad = (if angle.is_finite() { *angle } else { 135.0 } - 90.0).to_radians();
                let (dx, dy) = (rad.cos(), rad.sin());
                let half = (dx.abs() + dy.abs()) * 0.5;
                ((x - 0.5) * dx + (y - 0.5) * dy + half).clamp(0.0, 1.0)
            };
            sample_stops(&resolved, t.clamp(0.0, 1.0))
        }
        AppearanceBackground::Mesh { base_color, blobs } => {
            let mut col = base_color.as_deref().and_then(parse).unwrap_or(fallback);
            for b in blobs.iter().take(5) {
                let Some((br, bg, bb, ba)) = parse_hex_rgba(&b.color) else {
                    continue;
                };
                let bx = if b.x.is_finite() {
                    b.x.clamp(0.0, 1.0)
                } else {
                    0.5
                };
                let by = if b.y.is_finite() {
                    b.y.clamp(0.0, 1.0)
                } else {
                    0.5
                };
                let radius = if b.radius.is_finite() {
                    b.radius.clamp(0.1, 1.5)
                } else {
                    0.5
                };
                let dx = (x - bx) / radius;
                let dy = (y - by) / radius;
                let w = (-2.2 * (dx * dx + dy * dy)).exp() * ba;
                col = Color {
                    r: col.r * (1.0 - w) + (br as f32 / 255.0) * w,
                    g: col.g * (1.0 - w) + (bg as f32 / 255.0) * w,
                    b: col.b * (1.0 - w) + (bb as f32 / 255.0) * w,
                    a: 1.0,
                };
            }
            col
        }
        AppearanceBackground::Image { .. } => fallback,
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
    use crate::services::plugins::{AppearanceBackground, AppearanceColors, AppearanceSurface};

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
        let patch = AppearancePatch {
            base: Some("dark".to_string()),
            accent: Some("#22d3ee".to_string()),
            background: Some(AppearanceBackground::Gradient {
                from: Some("#0f172a".to_string()),
                to: Some("#1e1b4b".to_string()),
                via: None,
                stops: Vec::new(),
                angle: 135.0,
                kind: None,
                cx: None,
                cy: None,
            }),
            surface: AppearanceSurface {
                panel_opacity: Some(0.65),
                ..Default::default()
            },
            colors: AppearanceColors {
                bg_primary: Some("#101420".to_string()),
                ..Default::default()
            },
            ..Default::default()
        };

        // 用户使用默认强调色时，采纳外观覆写中的 accent；半透明面板已与底层渐变预混合为不透明色
        let p_default = UiPalette::resolve_with_appearance("light", false, "default", Some(&patch));
        assert!(p_default.is_dark);
        assert_eq!(p_default.accent, hex_to_color("#22d3ee"));
        assert_eq!(p_default.bg_primary.a, 1.0);
        assert!(p_default.bg_primary.r > hex_to_color("#101420").r);

        // 用户手动选定了强调色时，用户颜色优先
        let p_custom = UiPalette::resolve_with_appearance("light", false, "#f43f5e", Some(&patch));
        assert_eq!(p_custom.accent, hex_to_color("#f43f5e"));
    }

    #[test]
    fn translucent_surface_is_preblended_opaque_against_mesh_background() {
        let patch: AppearancePatch = serde_json::from_str(
            r##"{
                "background_layers": [{
                    "type": "mesh",
                    "base_color": "#100c20",
                    "blobs": [
                        { "x": 0.08, "y": 0.5, "radius": 0.5, "color": "#a78bfa80" },
                        { "x": 0.5, "y": 0.92, "radius": 0.5, "color": "#67e8f980" }
                    ]
                }],
                "surface": {
                    "panel_opacity": 0.5,
                    "sidebar_opacity": 0.5,
                    "controls_opacity": 0.5
                },
                "colors": {
                    "bg_primary": "#2c2548",
                    "bg_sidebar": "#26203e",
                    "bg_controls": "#2a2346"
                }
            }"##,
        )
        .unwrap();
        let p = UiPalette::resolve_with_appearance("dark", false, "#8b5cf6", Some(&patch));
        assert_eq!(p.bg_primary.a, 1.0);
        assert_eq!(p.bg_sidebar.a, 1.0);
        assert_eq!(p.bg_controls.a, 1.0);
        // 左侧栏采样到紫色光斑，播放控制条采样到蓝色光斑，二者色调应不同
        assert!(p.bg_sidebar.r > p.bg_controls.r);
        assert!(p.bg_controls.g > p.bg_sidebar.g);
        assert!(p.is_background_fully_occluded());
    }

    #[test]
    fn image_wallpaper_keeps_panels_translucent_and_not_occluded() {
        let patch: AppearancePatch = serde_json::from_str(
            r##"{
                "background": {
                    "type": "image",
                    "image": "bg.png"
                },
                "surface": {
                    "panel_opacity": 0.72,
                    "controls_opacity": 0.85,
                    "titlebar_opacity": 0.80
                }
            }"##,
        )
        .unwrap();
        let p = UiPalette::resolve_with_appearance("dark", false, "#8b5cf6", Some(&patch));
        assert!(p.bg_primary.a < 0.999);
        assert!(p.bg_controls.a < 0.999);
        assert!(!p.is_background_fully_occluded());
    }

    #[test]
    fn ensure_readable_contrast_falls_back_on_unreadable_pairs() {
        let black = hex_to_color("#000000");
        let white = hex_to_color("#ffffff");
        assert_eq!(
            ensure_readable_contrast(black, black, true),
            hex_to_color("#e0e0e0")
        );
        assert_eq!(
            ensure_readable_contrast(white, white, false),
            hex_to_color("#2a2a3c")
        );
        assert_eq!(ensure_readable_contrast(black, white, true), white);
        assert_eq!(ensure_readable_contrast(white, black, false), black);

        // 通过外观补丁误配黑底黑字时，最终色板自动回退默认主文字色
        let patch = AppearancePatch {
            colors: AppearanceColors {
                bg_primary: Some("#000000".to_string()),
                text_primary: Some("#000000".to_string()),
                ..Default::default()
            },
            ..Default::default()
        };
        let p = UiPalette::resolve_with_appearance("dark", false, "default", Some(&patch));
        assert_eq!(p.text_primary, hex_to_color("#e0e0e0"));
    }

    #[test]
    fn accent_policy_prefer_theme_overrides_user_accent() {
        let patch = AppearancePatch {
            accent: Some("#e8c268".to_string()),
            accent_policy: Some("prefer_theme".to_string()),
            ..Default::default()
        };
        let p = UiPalette::resolve_with_appearance("dark", false, "#f43f5e", Some(&patch));
        assert_eq!(p.accent, hex_to_color("#e8c268"));
    }

    #[test]
    fn style_tokens_clamp_all_numeric_bounds_and_reject_non_finite() {
        let patch: AppearancePatch = serde_json::from_str(
            r##"{
                "base": "dark",
                "geometry": {
                    "radius_sm": -5.0,
                    "radius_md": 999.0,
                    "radius_lg": 21.0,
                    "radius_pill": 1000.0,
                    "radius_panel": 17.0,
                    "border_width": 9.0,
                    "shadow_strength": "strong"
                },
                "components": {
                    "song_list": { "density": "compact", "active_style": "pill" },
                    "controls": {
                        "play_button_style": "glass",
                        "play_button_radius": 99.0,
                        "play_button_glow": 9.0,
                        "progress_height": 99.0,
                        "progress_thumb": "bar"
                    },
                    "lyrics": {
                        "align": "left",
                        "highlight_mode": "solid_highlight",
                        "active_scale": 99.0,
                        "inactive_opacity": -1.0,
                        "fade_mask_ratio": 9.0,
                        "line_height": 999.0
                    },
                    "sidebar": { "active_style": "pill", "item_radius": 99.0, "item_height": 99.0 },
                    "titlebar": { "search_style": "pill", "separator": false }
                },
                "typography": { "font_scale_offset": 99 }
            }"##,
        )
        .unwrap();
        let p = UiPalette::resolve_with_appearance("dark", false, "default", Some(&patch));
        let t = p.tokens;
        assert_eq!(t.radius_sm, 0.0);
        assert_eq!(t.radius_md, 14.0);
        assert_eq!(t.radius_lg, 20.0);
        assert_eq!(t.radius_pill, 999.0);
        assert_eq!(t.radius_panel, 16.0);
        assert_eq!(t.border_width, 2.0);
        assert_eq!(t.shadow_strength, ShadowStrength::Strong);
        assert_eq!(t.song_row_height, 30.0);
        assert_eq!(t.song_active_style, SongActiveStyle::Pill);
        assert_eq!(t.play_button_style, PlayButtonStyle::Glass);
        assert_eq!(t.play_button_radius, Some(32.0));
        assert_eq!(t.play_button_glow, 1.0);
        assert_eq!(t.progress_height, 6.0);
        assert_eq!(t.progress_thumb, ProgressThumb::Bar);
        assert_eq!(t.lyric_align, LyricAlign::Left);
        assert_eq!(t.lyric_highlight_mode, LyricHighlightMode::SolidHighlight);
        assert_eq!(t.lyric_active_scale, 1.6);
        assert_eq!(t.lyric_inactive_opacity, 0.2);
        assert_eq!(t.lyric_fade_mask_ratio, 0.25);
        assert_eq!(t.lyric_line_height, 64.0);
        assert_eq!(t.sidebar_active_style, SidebarActiveStyle::Pill);
        assert_eq!(t.sidebar_item_radius, 14.0);
        assert_eq!(t.sidebar_item_height, 38.0);
        assert_eq!(t.titlebar_search_style, TitlebarSearchStyle::Pill);
        assert!(!t.titlebar_separator);
        assert_eq!(t.font_scale_offset, 5);

        // NaN / Infinity 必须回退默认或钳位，不得污染渲染
        assert_eq!(clamp_opt(Some(f32::NAN), 6.0, 0.0, 14.0), 6.0);
        assert_eq!(clamp_opt(Some(f32::INFINITY), 6.0, 0.0, 14.0), 6.0);
        let nan_patch: AppearancePatch = serde_json::from_str(
            r##"{
                "base": "dark",
                "geometry": { "radius_md": null },
                "components": {
                    "controls": { "progress_height": 0.0, "play_button_glow": -99.0 },
                    "lyrics": { "line_height": 0.0, "active_scale": 0.0 }
                }
            }"##,
        )
        .unwrap();
        let d =
            UiPalette::resolve_with_appearance("dark", false, "default", Some(&nan_patch)).tokens;
        assert_eq!(d.radius_md, 6.0);
        assert_eq!(d.progress_height, 2.0);
        assert_eq!(d.play_button_glow, 0.0);
        assert_eq!(d.lyric_line_height, 40.0);
        assert_eq!(d.lyric_active_scale, 1.15);
    }
}
