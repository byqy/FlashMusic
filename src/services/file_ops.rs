use crate::services::scanner::path_id;
use std::fs;
use std::path::{Path, PathBuf};

/// 磁盘文件重命名错误码（供 UI 映射为中/英/俄三语文案）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RenameError {
    EmptyName,
    InvalidChars,
    InvalidPath,
    FileNotFound,
    TargetExists,
    RenameFailed,
    TrackNotFound,
}

/// 重命名成功结果
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RenameResult {
    pub path: String,
    pub title: String,
    pub id: String,
}

/// 校验新文件名主体（不含扩展名）：
/// 拦截空名、控制字符、\/:*?"<>|、末尾点或空格、以及 Windows 保留设备名 CON/PRN/AUX/NUL/COM1..9/LPT1..9
pub fn validate_file_name(raw: &str) -> Result<&str, RenameError> {
    let trimmed_start = raw.trim_start();
    if trimmed_start.trim().is_empty() {
        return Err(RenameError::EmptyName);
    }
    // 先检测去掉前后空白前是否以点或空格结尾（注意：如果用户输入 "  夜曲  " 允许两端空白，
    // 但 "song." / "song. " 去掉两端空白后以点结尾必须拦截）
    let name = raw.trim();
    const INVALID: [char; 9] = ['\\', '/', ':', '*', '?', '"', '<', '>', '|'];
    if name == "." || name == ".." || name.chars().any(|c| INVALID.contains(&c) || c.is_control()) {
        return Err(RenameError::InvalidChars);
    }
    if name.ends_with('.') || name.ends_with(' ') {
        return Err(RenameError::InvalidChars);
    }
    let stem = name.split('.').next().unwrap_or(name);
    let upper = stem.to_ascii_uppercase();
    let reserved = matches!(upper.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || matches!(
            upper.as_bytes(),
            [b'C' | b'L', b'O' | b'P', b'M' | b'T', b'1'..=b'9']
        );
    if reserved {
        return Err(RenameError::InvalidChars);
    }
    Ok(name)
}

/// 重命名磁盘音频文件（仅修改文件名主体，保留原扩展名）
pub fn rename_track_file_on_disk(path: &str, new_name: &str) -> Result<RenameResult, RenameError> {
    let old = PathBuf::from(path);
    if !old.is_file() {
        return Err(RenameError::FileNotFound);
    }
    let stem = validate_file_name(new_name)?;
    let parent = old.parent().ok_or(RenameError::InvalidPath)?;
    let ext = old.extension().and_then(|s| s.to_str()).unwrap_or("");
    let file_name = if ext.is_empty() {
        stem.to_string()
    } else {
        format!("{stem}.{ext}")
    };
    let new_path = parent.join(file_name);

    // Windows 大小写改名（Track.mp3 -> track）canonicalize 指向同一文件，按 no-op 处理
    let same_file = new_path
        .canonicalize()
        .ok()
        .zip(old.canonicalize().ok())
        .map(|(a, b)| a == b)
        .unwrap_or(false);
    if new_path == old || same_file {
        let path_str = old.to_string_lossy().to_string();
        let title = old
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or(stem)
            .to_string();
        return Ok(RenameResult {
            id: path_id(&path_str),
            path: path_str,
            title,
        });
    }

    if new_path.exists() {
        return Err(RenameError::TargetExists);
    }
    fs::rename(&old, &new_path).map_err(|_| RenameError::RenameFailed)?;

    let path_str = new_path.to_string_lossy().to_string();
    let title = new_path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or(stem)
        .to_string();
    Ok(RenameResult {
        id: path_id(&path_str),
        path: path_str,
        title,
    })
}

/// 在 Windows 资源管理器中打开文件所在目录并选中该文件
pub fn reveal_in_folder(path: &str) -> Result<(), String> {
    if !Path::new(path).exists() {
        return Err("文件不存在".to_string());
    }
    #[cfg(target_os = "windows")]
    {
        std::process::Command::new("explorer")
            .args(["/select,", path])
            .spawn()
            .map_err(|e| e.to_string())?;
    }
    Ok(())
}

/// 歌词文件多编码解码：UTF-16 LE BOM -> UTF-16 BE BOM -> UTF-8 (去 BOM) -> GBK 回退
pub fn decode_lyric_bytes(bytes: &[u8]) -> String {
    if bytes.starts_with(&[0xFF, 0xFE]) {
        let units: Vec<u16> = bytes[2..]
            .as_chunks::<2>()
            .0
            .iter()
            .map(|&p| u16::from_le_bytes(p))
            .collect();
        return String::from_utf16_lossy(&units);
    }
    if bytes.starts_with(&[0xFE, 0xFF]) {
        let units: Vec<u16> = bytes[2..]
            .as_chunks::<2>()
            .0
            .iter()
            .map(|&p| u16::from_be_bytes(p))
            .collect();
        return String::from_utf16_lossy(&units);
    }
    match std::str::from_utf8(bytes) {
        Ok(s) => s.trim_start_matches('\u{feff}').to_string(),
        Err(_) => {
            let (cow, _, _) = encoding_rs::GBK.decode(bytes);
            cow.into_owned()
        }
    }
}

/// 读取并解码 .lrc 歌词文件
pub fn read_lyric_file_sync(path: &Path) -> Result<String, String> {
    let bytes = fs::read(path).map_err(|e| e.to_string())?;
    Ok(decode_lyric_bytes(&bytes))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn temp_dir(tag: &str) -> PathBuf {
        let ms = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_millis())
            .unwrap_or(0);
        let dir = std::env::temp_dir().join(format!(
            "flashmusic-fileops-{tag}-{}-{ms}",
            std::process::id()
        ));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn validate_file_name_blocks_reserved_and_invalid() {
        assert_eq!(validate_file_name("  夜曲  "), Ok("夜曲"));
        assert_eq!(validate_file_name("   "), Err(RenameError::EmptyName));
        for bad in [
            "a/b", "a\\b", "a:b", "CON", "con.txt", "COM1", "lpt9.mp3", "song.", "song. ",
        ] {
            assert_eq!(validate_file_name(bad), Err(RenameError::InvalidChars));
        }
        assert_eq!(validate_file_name("CONSOLE"), Ok("CONSOLE"));
        assert_eq!(validate_file_name("COM10"), Ok("COM10"));
    }

    #[test]
    fn rename_changes_path_id_and_handles_case_only_noop() {
        let dir = temp_dir("rename");
        let old = dir.join("Track.mp3");
        fs::write(&old, b"fake").unwrap();

        // Windows 大小写改名应按 no-op 返回原值，不误报 TARGET_EXISTS
        let noop = rename_track_file_on_disk(&old.to_string_lossy(), "track").unwrap();
        assert_eq!(noop.title, "Track");

        let renamed = rename_track_file_on_disk(&old.to_string_lossy(), "夜曲").unwrap();
        assert_eq!(renamed.title, "夜曲");
        assert!(Path::new(&renamed.path).is_file());
        assert!(!old.exists());

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn decode_lyric_handles_utf16_utf8_and_gbk() {
        let text = "[00:00.00]夜曲";
        let mut le = vec![0xFF, 0xFE];
        for u in text.encode_utf16() {
            le.extend_from_slice(&u.to_le_bytes());
        }
        assert_eq!(decode_lyric_bytes(&le), text);

        let (gbk_bytes, _, _) = encoding_rs::GBK.encode(text);
        assert_eq!(decode_lyric_bytes(&gbk_bytes), text);
    }
}
