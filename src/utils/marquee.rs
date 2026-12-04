/// 桌面歌词字号范围
pub const DESKTOP_LYRICS_FONT_MIN: u32 = 16;
pub const DESKTOP_LYRICS_FONT_MAX: u32 = 48;

const DEFAULT_MARQUEE_SPEED: f32 = 28.0;
const MIN_MARQUEE_DURATION: f32 = 2.4;

/// 长歌名 hover 跑马灯度量（整数像素距离 + 单程秒数）
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MarqueeMetrics {
    pub distance: f32,
    pub duration: f32,
}

/// 仅真实溢出 (> 2px) 才返回跑马灯参数；距离取整数像素防锯齿
pub fn marquee_metrics(scroll_width: f32, client_width: f32) -> Option<MarqueeMetrics> {
    let raw = scroll_width - client_width;
    if !raw.is_finite() {
        return None;
    }
    let distance = raw.round();
    if distance <= 2.0 {
        return None;
    }
    let duration = ((distance / DEFAULT_MARQUEE_SPEED) * 100.0).round() / 100.0;
    Some(MarqueeMetrics {
        distance,
        duration: duration.max(MIN_MARQUEE_DURATION),
    })
}

pub fn normalize_desktop_lyrics_font_size(value: u32) -> u32 {
    value.clamp(DESKTOP_LYRICS_FONT_MIN, DESKTOP_LYRICS_FONT_MAX)
}

/// 透明分层窗口所有派生字号四舍五入取整数像素，杜绝半像素锯齿
pub fn scaled_lyric_font_size(base: u32, ratio: f32) -> u32 {
    (base as f32 * ratio).round() as u32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn marquee_ignores_small_overflow_and_rounds_distance() {
        assert_eq!(marquee_metrics(100.0, 100.0), None);
        assert_eq!(marquee_metrics(102.0, 100.0), None);
        let m = marquee_metrics(180.4, 100.0).unwrap();
        assert_eq!(m.distance, 80.0);
        assert!(m.duration >= 2.4);
    }

    #[test]
    fn desktop_lyrics_font_scaling_is_integer() {
        assert_eq!(normalize_desktop_lyrics_font_size(10), 16);
        assert_eq!(normalize_desktop_lyrics_font_size(80), 48);
        assert_eq!(scaled_lyric_font_size(24, 0.62), 15);
        assert_eq!(scaled_lyric_font_size(24, 0.75), 18);
    }
}
