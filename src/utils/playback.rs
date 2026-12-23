use crate::models::Track;
use std::cell::Cell;
use std::collections::HashMap;
use std::time::{SystemTime, UNIX_EPOCH};

/// 三种播放模式（列表循环、单曲循环、随机播放）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlayMode {
    LoopAll,
    LoopOne,
    Shuffle,
}

impl PlayMode {
    pub fn from_str_code(s: &str) -> Self {
        match s {
            "loop-one" => Self::LoopOne,
            "shuffle" => Self::Shuffle,
            _ => Self::LoopAll,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::LoopAll => "loop-all",
            Self::LoopOne => "loop-one",
            Self::Shuffle => "shuffle",
        }
    }

    pub fn next_mode(self) -> Self {
        match self {
            Self::LoopAll => Self::LoopOne,
            Self::LoopOne => Self::Shuffle,
            Self::Shuffle => Self::LoopAll,
        }
    }

    pub fn icon(self) -> &'static str {
        match self {
            Self::LoopAll => "⟳",
            Self::LoopOne => "⟳¹",
            Self::Shuffle => "⇄",
        }
    }
}

thread_local! {
    static RNG_STATE: Cell<u64> = Cell::new(
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos() as u64 ^ 0x9e37_79b9_7f4a_7c15)
            .unwrap_or(0x1234_5678_9abc_def0)
    );
}

/// 轻量无外部依赖的线程局部伪随机数（xorshift64）
pub fn next_random_usize(bound: usize) -> usize {
    if bound <= 1 {
        return 0;
    }
    RNG_STATE.with(|cell| {
        let mut x = cell.get();
        if x == 0 {
            x = 0x9e37_79b9_7f4a_7c15;
        }
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        cell.set(x);
        (x as usize) % bound
    })
}

/// 计算下一首索引；None 表示顺序播完停止或无合法目标
pub fn get_next_index(mode: PlayMode, current: isize, total: usize) -> Option<usize> {
    if total == 0 {
        return None;
    }
    match mode {
        PlayMode::LoopOne => {
            if current < 0 || (current as usize) >= total {
                None
            } else {
                Some(current as usize)
            }
        }
        PlayMode::Shuffle => {
            if total == 1 {
                return Some(0);
            }
            let mut next = next_random_usize(total);
            if next as isize == current {
                next = (next + 1 + next_random_usize(total - 1)) % total;
            }
            Some(next)
        }
        PlayMode::LoopAll => {
            let next = current + 1;
            if next >= 0 && (next as usize) < total {
                Some(next as usize)
            } else {
                Some(0)
            }
        }
    }
}

/// 计算上一首索引（首曲回绕到末曲）
pub fn get_prev_index(current: isize, total: usize) -> Option<usize> {
    if total == 0 {
        return None;
    }
    if current > 0 && (current as usize) <= total {
        Some((current - 1) as usize)
    } else {
        Some(total - 1)
    }
}

/// 时长归一化为非负整数秒
pub fn normalize_duration(seconds: f64) -> u64 {
    if seconds.is_finite() && seconds > 0.0 {
        seconds.round() as u64
    } else {
        0
    }
}

/// 秒数格式化为 m:ss
pub fn format_time(seconds: f64) -> String {
    if !seconds.is_finite() || seconds < 0.0 {
        return "0:00".to_string();
    }
    let total = seconds.floor() as u64;
    let mins = total / 60;
    let secs = total % 60;
    format!("{mins}:{secs:02}")
}

/// 时长格式化（0 秒显示 "--" 时由调用方判定，此处格式化正时长）
pub fn format_duration(seconds: u64) -> String {
    if seconds == 0 {
        "--".to_string()
    } else {
        format_time(seconds as f64)
    }
}

/// 合并扫描结果到已有曲库：
/// 1) 先原地按 path 去重已有曲库（保留首次出现的条目与相对顺序）；
/// 2) 已有路径仅当旧 duration == 0 && 新 duration > 0 时回填时长；
/// 3) 全新路径追加到末尾。
pub fn merge_scanned_tracks(existing: &mut Vec<Track>, scanned: Vec<Track>) {
    let mut index_by_path: HashMap<String, usize> = HashMap::new();
    let mut deduped: Vec<Track> = Vec::with_capacity(existing.len());

    for item in existing.drain(..) {
        let key = item.path.to_lowercase();
        if let Some(&idx) = index_by_path.get(&key) {
            if item.in_library {
                deduped[idx].in_library = true;
            }
        } else {
            let idx = deduped.len();
            index_by_path.insert(key, idx);
            deduped.push(item);
        }
    }

    for item in scanned {
        let key = item.path.to_lowercase();
        if let Some(&idx) = index_by_path.get(&key) {
            if deduped[idx].duration == 0 && item.duration > 0 {
                deduped[idx].duration = item.duration;
            }
            // 若原为歌单独立/外部临时曲目，后续扫描入库时原地晋升为「全部歌曲」，保持原 ID 与所有引用不变
            if item.in_library {
                deduped[idx].in_library = true;
            }
        } else {
            let idx = deduped.len();
            index_by_path.insert(key, idx);
            deduped.push(item);
        }
    }

    *existing = deduped;
}

/// 判断给定视图是否为当前播放来源视图（侧栏与歌曲列表唯一判定入口）
pub fn is_playback_source_view(
    source_view_id: Option<&str>,
    view_id: Option<&str>,
    has_current_track: bool,
) -> bool {
    has_current_track && source_view_id == view_id
}

/// 空列表是否展示「添加歌曲」入口：仅曲库为空且搜索词为空时返回 true
pub fn should_offer_add_songs(track_count: usize, search_query: &str) -> bool {
    track_count == 0 && search_query.trim().is_empty()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mk(path: &str, dur: u64) -> Track {
        Track {
            id: path.to_string(),
            path: path.to_string(),
            title: path.to_string(),
            duration: dur,
            added_at: 0,
            in_library: true,
        }
    }

    #[test]
    fn merge_promotes_standalone_track_in_place_case_insensitively() {
        let mut standalone = mk("D:\\Audio\\Song.mp3", 0);
        standalone.in_library = false;
        let mut existing = vec![standalone];

        let scanned = vec![mk("d:\\audio\\song.mp3", 180)];
        merge_scanned_tracks(&mut existing, scanned);

        assert_eq!(existing.len(), 1);
        assert!(existing[0].in_library);
        assert_eq!(existing[0].duration, 180);
        assert_eq!(existing[0].id, "D:\\Audio\\Song.mp3");
    }

    #[test]
    fn mode_cycles_in_order() {
        assert_eq!(PlayMode::from_str_code("sequential"), PlayMode::LoopAll);
        assert_eq!(PlayMode::LoopAll.next_mode(), PlayMode::LoopOne);
        assert_eq!(PlayMode::LoopOne.next_mode(), PlayMode::Shuffle);
        assert_eq!(PlayMode::Shuffle.next_mode(), PlayMode::LoopAll);
    }

    #[test]
    fn next_and_prev_index_rules() {
        assert_eq!(get_next_index(PlayMode::LoopAll, 0, 3), Some(1));
        assert_eq!(get_next_index(PlayMode::LoopAll, 2, 3), Some(0));
        assert_eq!(get_next_index(PlayMode::LoopOne, 1, 3), Some(1));
        assert_eq!(get_next_index(PlayMode::LoopOne, -1, 3), None);
        assert_eq!(get_prev_index(0, 3), Some(2));
        assert_eq!(get_prev_index(2, 3), Some(1));
    }

    #[test]
    fn shuffle_never_repeats_current_when_multiple_tracks() {
        for _ in 0..30 {
            let next = get_next_index(PlayMode::Shuffle, 1, 4).unwrap();
            assert_ne!(next, 1);
            assert!(next < 4);
        }
        assert_eq!(get_next_index(PlayMode::Shuffle, 0, 1), Some(0));
    }

    #[test]
    fn merge_dedups_existing_and_backfills_zero_duration() {
        let mut existing = vec![mk("a.mp3", 0), mk("a.mp3", 99), mk("b.mp3", 120)];
        let scanned = vec![mk("a.mp3", 210), mk("b.mp3", 999), mk("c.mp3", 180)];
        merge_scanned_tracks(&mut existing, scanned);
        assert_eq!(existing.len(), 3);
        assert_eq!(existing[0].duration, 210);
        assert_eq!(existing[1].duration, 120);
        assert_eq!(existing[2].path, "c.mp3");
    }

    #[test]
    fn format_time_and_empty_state() {
        assert_eq!(format_time(0.0), "0:00");
        assert_eq!(format_time(125.9), "2:05");
        assert_eq!(format_time(-5.0), "0:00");
        assert_eq!(format_duration(0), "--");
        assert_eq!(format_duration(225), "3:45");
        assert!(should_offer_add_songs(0, ""));
        assert!(!should_offer_add_songs(0, "jay"));
        assert!(!should_offer_add_songs(1, ""));
    }
}
