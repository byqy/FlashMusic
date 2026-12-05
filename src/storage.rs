use crate::models::{PersistedState, APP_IDENTIFIER};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// 备份节流间隔：高频保存每 5 分钟最多备份一次 .bak
const BACKUP_INTERVAL: Duration = Duration::from_secs(300);
/// 最近一次备份时间（进程内共享）
static LAST_BACKUP: Mutex<Option<Instant>> = Mutex::new(None);

fn now_millis() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

/// 生成同目录兄弟路径（如 state.json.tmp / state.json.bak）
fn sibling_path(path: &Path, suffix: &str) -> PathBuf {
    let mut name = path.file_name().unwrap_or_default().to_os_string();
    name.push(suffix);
    path.with_file_name(name)
}

/// 获取状态文件路径：%APPDATA%\xyz.byqy.flashmusic\state.json。
/// 获取失败直接返回 Err，绝对禁止回退到当前工作目录 "."。
pub fn state_file_path() -> Result<PathBuf, String> {
    let appdata = std::env::var_os("APPDATA")
        .filter(|v| !v.is_empty())
        .ok_or_else(|| "无法定位 APPDATA 应用数据目录".to_string())?;
    Ok(PathBuf::from(appdata)
        .join(APP_IDENTIFIER)
        .join("state.json"))
}

/// 从指定路径读取持久化状态。
/// 解析失败或版本不匹配时，将损坏文件重命名为 state.json.corrupt-<毫秒> 保留现场，再返回默认值。
pub fn load_state_from(path: &Path) -> PersistedState {
    let content = match fs::read_to_string(path) {
        Ok(content) => content,
        Err(_) => return PersistedState::default(),
    };
    let clean = content.trim_start_matches('\u{feff}');
    match serde_json::from_str::<PersistedState>(clean) {
        Ok(state) if state.version == 1 => state,
        Ok(state) => {
            eprintln!(
                "状态文件版本不匹配 (version={})，保留原文件并返回默认状态: {path:?}",
                state.version
            );
            preserve_corrupt_file(path);
            PersistedState::default()
        }
        Err(e) => {
            eprintln!("状态文件解析失败，保留损坏文件并返回默认状态: {path:?} | {e}");
            preserve_corrupt_file(path);
            PersistedState::default()
        }
    }
}

fn preserve_corrupt_file(path: &Path) {
    let corrupt = sibling_path(path, &format!(".corrupt-{}", now_millis()));
    if let Err(err) = fs::rename(path, &corrupt) {
        eprintln!("保留损坏状态文件失败: {corrupt:?} | {err}");
    }
}

/// 读取默认路径下的应用状态
pub fn load_state() -> PersistedState {
    match state_file_path() {
        Ok(path) => load_state_from(&path),
        Err(e) => {
            eprintln!("获取状态文件路径失败，使用默认状态: {e}");
            PersistedState::default()
        }
    }
}

/// 原子写入状态文件：先写同目录 .tmp -> flush + sync_all -> rename 覆盖目标。
/// 覆盖前按 5 分钟节流备份一份 .bak。
pub fn save_state_to(path: &Path, state: &PersistedState) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let content = serde_json::to_string_pretty(state).map_err(|e| e.to_string())?;

    if path.exists() {
        let mut guard = LAST_BACKUP.lock().unwrap_or_else(|e| e.into_inner());
        let now = Instant::now();
        let due = guard
            .map(|last| now.duration_since(last) >= BACKUP_INTERVAL)
            .unwrap_or(true);
        if due {
            let backup = sibling_path(path, ".bak");
            match fs::copy(path, &backup) {
                Ok(_) => *guard = Some(now),
                Err(e) => eprintln!("备份状态文件失败: {backup:?} | {e}"),
            }
        }
    }

    let tmp = sibling_path(path, ".tmp");
    let mut file = fs::File::create(&tmp).map_err(|e| e.to_string())?;
    file.write_all(content.as_bytes())
        .map_err(|e| e.to_string())?;
    file.flush().map_err(|e| e.to_string())?;
    let _ = file.sync_all();
    drop(file);
    fs::rename(&tmp, path).map_err(|e| e.to_string())
}

/// 保存到默认路径（同步）
pub fn save_state(state: &PersistedState) -> Result<(), String> {
    let path = state_file_path()?;
    save_state_to(&path, state)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::Track;

    fn temp_test_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "flashmusic-storage-{tag}-{}-{}",
            std::process::id(),
            now_millis()
        ));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn reset_backup_throttle() {
        let mut guard = LAST_BACKUP.lock().unwrap_or_else(|e| e.into_inner());
        *guard = None;
    }

    #[test]
    fn state_atomic_write_roundtrip_creates_bak_and_removes_tmp() {
        let dir = temp_test_dir("roundtrip");
        let path = dir.join("state.json");
        reset_backup_throttle();

        let mut state = PersistedState::default();
        state.volume = 0.42;
        state.tracks.push(Track {
            id: "0123456789abcdef".into(),
            path: "D:\\Music\\夜曲.mp3".into(),
            title: "夜曲".into(),
            duration: 226,
            added_at: 1000,
        });
        save_state_to(&path, &state).unwrap();

        let loaded = load_state_from(&path);
        assert_eq!(loaded.volume, 0.42);
        assert_eq!(loaded.tracks.len(), 1);
        assert_eq!(loaded.tracks[0].title, "夜曲");
        assert!(!sibling_path(&path, ".tmp").exists());

        // 第二次覆盖写入应生成 .bak 备份
        let mut state2 = PersistedState::default();
        state2.volume = 0.88;
        save_state_to(&path, &state2).unwrap();
        assert_eq!(load_state_from(&path).volume, 0.88);
        assert!(sibling_path(&path, ".bak").exists());
        assert!(!sibling_path(&path, ".tmp").exists());

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn corrupt_state_json_is_renamed_and_not_overwritten() {
        let dir = temp_test_dir("corrupt");
        let path = dir.join("state.json");
        let broken = b"{ broken json";
        fs::write(&path, broken).unwrap();

        let loaded = load_state_from(&path);
        assert_eq!(loaded.volume, PersistedState::default().volume);
        assert!(!path.exists(), "损坏文件应从原位置移走");

        let preserved: Vec<_> = fs::read_dir(&dir)
            .unwrap()
            .flatten()
            .filter(|e| {
                e.file_name()
                    .to_string_lossy()
                    .starts_with("state.json.corrupt-")
            })
            .collect();
        assert_eq!(preserved.len(), 1);
        assert_eq!(fs::read(preserved[0].path()).unwrap(), broken);

        let _ = fs::remove_dir_all(&dir);
    }
}
