use crate::models::{EqPreset, EqSettings};
use crate::utils::playback::next_random_usize;
use std::time::{SystemTime, UNIX_EPOCH};

/// 10 段标准倍频程中心频率（Hz）
pub const BAND_FREQUENCIES: [u32; 10] = [31, 62, 125, 250, 500, 1000, 2000, 4000, 8000, 16000];
pub const GAIN_MIN: f64 = -12.0;
pub const GAIN_MAX: f64 = 12.0;
pub const MAX_CUSTOM_PRESETS: usize = 20;

/// 5 个内置预设（随版本更新，不写入 state.json）
pub struct BuiltinPreset {
    pub id: &'static str,
    pub gains: [f64; 10],
}

pub const BUILTIN_PRESETS: [BuiltinPreset; 5] = [
    BuiltinPreset {
        id: "flat",
        gains: [0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0],
    },
    BuiltinPreset {
        id: "pop",
        gains: [3.0, 4.0, 3.0, 1.0, -1.0, 1.0, 2.0, 3.0, 3.0, 2.0],
    },
    BuiltinPreset {
        id: "rock",
        gains: [4.0, 3.0, 1.0, -1.0, -2.0, 1.0, 2.0, 3.0, 4.0, 3.0],
    },
    BuiltinPreset {
        id: "jazz",
        gains: [2.0, 2.0, 1.0, 1.0, 0.0, 1.0, 2.0, 2.0, 3.0, 2.0],
    },
    BuiltinPreset {
        id: "vocal",
        gains: [-2.0, -2.0, -1.0, 1.0, 3.0, 4.0, 3.0, 2.0, 1.0, 0.0],
    },
];

/// 钳制增益到 [-12.0, +12.0] 并保留 1 位小数
pub fn clamp_gain(value: f64) -> f64 {
    if !value.is_finite() {
        return 0.0;
    }
    let clamped = value.clamp(GAIN_MIN, GAIN_MAX);
    (clamped * 10.0).round() / 10.0
}

/// 归一化为长度 10 的增益数组
pub fn normalize_eq_gains(gains: &[f64]) -> Vec<f64> {
    (0..10)
        .map(|i| clamp_gain(gains.get(i).copied().unwrap_or(0.0)))
        .collect()
}

/// 归一化完整 EQ 设置（兼容缺字段与越界数据）
pub fn normalize_eq_settings(raw: &EqSettings) -> EqSettings {
    let mut seen_ids = std::collections::HashSet::new();
    let custom_presets: Vec<EqPreset> = raw
        .custom_presets
        .iter()
        .take(MAX_CUSTOM_PRESETS)
        .filter_map(|p| {
            let id = if p.id.is_empty() {
                create_preset_id()
            } else {
                p.id.clone()
            };
            if !seen_ids.insert(id.clone()) {
                return None;
            }
            Some(EqPreset {
                id,
                name: {
                    let t = p.name.trim();
                    if t.is_empty() {
                        "custom".to_string()
                    } else {
                        t.to_string()
                    }
                },
                gains: normalize_eq_gains(&p.gains),
                builtin: false,
            })
        })
        .collect();
    let active_preset_id = raw
        .active_preset_id
        .as_deref()
        .filter(|s| !s.is_empty())
        .filter(|id| find_preset_gains(id, &custom_presets).is_some())
        .map(str::to_string);
    EqSettings {
        enabled: raw.enabled,
        gains: normalize_eq_gains(&raw.gains),
        active_preset_id,
        custom_presets,
    }
}

pub fn create_preset_id() -> String {
    let ms = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0);
    let r = next_random_usize(0x100_0000);
    format!("preset_{ms:x}_{r:06x}")
}

/// 预设名去重（包含内置三语名与全部自定义预设，忽略大小写与前后空白）
pub fn is_preset_name_taken(name: &str, custom_presets: &[EqPreset]) -> bool {
    let norm = name.trim().to_lowercase();
    if norm.is_empty() {
        return false;
    }
    const BUILTIN_NAMES: [&str; 15] = [
        "flat",
        "平坦",
        "плоский",
        "pop",
        "流行",
        "поп",
        "rock",
        "摇滚",
        "рок",
        "jazz",
        "爵士",
        "джаз",
        "vocal",
        "人声",
        "вокал",
    ];
    BUILTIN_NAMES.iter().any(|&b| b == norm)
        || custom_presets
            .iter()
            .any(|p| p.name.trim().to_lowercase() == norm)
}

/// 增益 -> 推子百分比（+12dB = 0%，0dB = 50%，-12dB = 100%）
pub fn gain_to_percent(gain: f64) -> f32 {
    (((GAIN_MAX - clamp_gain(gain)) / (GAIN_MAX - GAIN_MIN)) * 100.0) as f32
}

/// 推子 0.0~1.0 比例 -> 增益（顶部 0.0 = +12dB，底部 1.0 = -12dB）
pub fn percent_to_gain(ratio: f64) -> f64 {
    let p = if ratio.is_finite() {
        ratio.clamp(0.0, 1.0)
    } else {
        0.5
    };
    clamp_gain(GAIN_MAX - p * (GAIN_MAX - GAIN_MIN))
}

/// 频段显示标签（31 / 62 / ... / 1k / ... / 16k）
pub fn band_label(index: usize) -> String {
    let freq = BAND_FREQUENCIES.get(index).copied().unwrap_or(0);
    if freq >= 1000 {
        format!("{}k", freq / 1000)
    } else {
        freq.to_string()
    }
}

/// 查找预设增益（先内置后自定义）
pub fn find_preset_gains(id: &str, custom_presets: &[EqPreset]) -> Option<Vec<f64>> {
    if let Some(b) = BUILTIN_PRESETS.iter().find(|p| p.id == id) {
        return Some(b.gains.to_vec());
    }
    custom_presets
        .iter()
        .find(|p| p.id == id)
        .map(|p| normalize_eq_gains(&p.gains))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clamp_and_slider_conversion_roundtrip() {
        assert_eq!(clamp_gain(15.5), 12.0);
        assert_eq!(clamp_gain(-20.0), -12.0);
        assert_eq!(clamp_gain(f64::NAN), 0.0);
        assert_eq!(gain_to_percent(12.0), 0.0);
        assert_eq!(gain_to_percent(0.0), 50.0);
        assert_eq!(gain_to_percent(-12.0), 100.0);
        assert_eq!(percent_to_gain(0.0), 12.0);
        assert_eq!(percent_to_gain(0.5), 0.0);
        assert_eq!(percent_to_gain(1.0), -12.0);
    }

    #[test]
    fn preset_name_checks_trilingual_builtins() {
        assert!(is_preset_name_taken("流行", &[]));
        assert!(is_preset_name_taken("Rock", &[]));
        assert!(is_preset_name_taken("Вокал", &[]));
        assert!(!is_preset_name_taken("深夜人声", &[]));
    }
}
