use crate::models::{Playlist, Track};
use crate::utils::playback::next_random_usize;
use std::collections::{HashMap, HashSet};
use std::time::{SystemTime, UNIX_EPOCH};

/// 收藏虚拟视图保留 ID（与歌单 pl_ 前缀彻底隔离）
pub const FAVORITES_VIEW_ID: &str = "__favorites__";
/// 歌单名最大字符数
pub const PLAYLIST_NAME_MAX: usize = 40;

/// 规范化歌单名：去首尾空白并按 Unicode 字符数截断到 40 字
pub fn normalize_playlist_name(raw: &str) -> String {
    raw.trim().chars().take(PLAYLIST_NAME_MAX).collect()
}

/// 判断歌单名是否已被占用（重命名时排除自身）
pub fn is_playlist_name_taken(
    playlists: &[Playlist],
    name: &str,
    exclude_id: Option<&str>,
) -> bool {
    playlists
        .iter()
        .any(|p| Some(p.id.as_str()) != exclude_id && p.name == name)
}

/// 生成唯一歌单 ID（pl_ 前缀）
pub fn create_playlist_id() -> String {
    let ms = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0);
    let rand_part = next_random_usize(0x100_0000);
    format!("pl_{ms:x}_{rand_part:06x}")
}

/// 追加歌曲 ID（去重），返回是否新增
pub fn add_track_id(ids: &mut Vec<String>, id: &str) -> bool {
    if ids.iter().any(|x| x == id) {
        return false;
    }
    ids.push(id.to_string());
    true
}

/// 从 ID 列表移除，返回是否发生移除
pub fn remove_track_id(ids: &mut Vec<String>, id: &str) -> bool {
    if let Some(pos) = ids.iter().position(|x| x == id) {
        ids.remove(pos);
        true
    } else {
        false
    }
}

/// 将 from_id 移动到 to_id 所在位置，返回是否移动
pub fn move_id(ids: &mut Vec<String>, from_id: &str, to_id: &str) -> bool {
    if from_id == to_id {
        return false;
    }
    let from = match ids.iter().position(|x| x == from_id) {
        Some(i) => i,
        None => return false,
    };
    let to = match ids.iter().position(|x| x == to_id) {
        Some(i) => i,
        None => return false,
    };
    let item = ids.remove(from);
    ids.insert(to, item);
    true
}

/// 过滤掉已不在曲库中的失效引用
pub fn prune_track_ids(ids: &[String], valid_ids: &HashSet<&str>) -> Vec<String> {
    ids.iter()
        .filter(|id| valid_ids.contains(id.as_str()))
        .cloned()
        .collect()
}

/// 就地将旧歌曲 ID 替换为新 ID（磁盘改名迁移引用），保持首次出现顺序并自动去重
pub fn replace_track_id(ids: &mut Vec<String>, from_id: &str, to_id: &str) -> usize {
    if from_id == to_id {
        return 0;
    }
    let mut replaced = 0;
    for slot in ids.iter_mut() {
        if slot == from_id {
            *slot = to_id.to_string();
            replaced += 1;
        }
    }
    if replaced > 0 {
        let mut seen = HashSet::with_capacity(ids.len());
        ids.retain(|id| seen.insert(id.clone()));
    }
    replaced
}

/// 按 ID 列表顺序解析歌曲（失效 ID 自动跳过）
pub fn resolve_track_ids(ids: &[String], tracks: &[Track]) -> Vec<Track> {
    let by_id: HashMap<&str, &Track> = tracks.iter().map(|t| (t.id.as_str(), t)).collect();
    ids.iter()
        .filter_map(|id| by_id.get(id.as_str()).map(|t| (*t).clone()))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn playlist_name_truncates_by_chars_safely() {
        let long_zh = "一".repeat(50);
        let norm = normalize_playlist_name(&format!("  {long_zh}  "));
        assert_eq!(norm.chars().count(), PLAYLIST_NAME_MAX);
    }

    #[test]
    fn track_id_collection_ops_preserve_order() {
        let mut ids = vec!["a".to_string(), "b".to_string(), "c".to_string()];
        assert!(!add_track_id(&mut ids, "b"));
        assert!(add_track_id(&mut ids, "d"));
        assert!(move_id(&mut ids, "d", "b"));
        assert_eq!(ids, vec!["a", "d", "b", "c"]);
        assert_eq!(replace_track_id(&mut ids, "b", "b_new"), 1);
        assert_eq!(ids, vec!["a", "d", "b_new", "c"]);
        assert!(remove_track_id(&mut ids, "d"));
        assert_eq!(ids, vec!["a", "b_new", "c"]);
    }
}
