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
    if raw.chars().any(|c| c.is_control()) {
        return Err(RenameError::InvalidChars);
    }
    let name = raw.trim();
    if name.is_empty() {
        return Err(RenameError::EmptyName);
    }
    const INVALID: [char; 9] = ['\\', '/', ':', '*', '?', '"', '<', '>', '|'];
    if name == "." || name == ".." || name.chars().any(|c| INVALID.contains(&c)) {
        return Err(RenameError::InvalidChars);
    }
    if name.ends_with('.') || name.ends_with(' ') {
        return Err(RenameError::InvalidChars);
    }
    let stem = name.split('.').next().unwrap_or(name).trim_end();
    let upper = stem.to_ascii_uppercase();
    let reserved = matches!(
        upper.as_str(),
        "CON"
            | "PRN"
            | "AUX"
            | "NUL"
            | "CONIN$"
            | "CONOUT$"
            | "COM0"
            | "COM1"
            | "COM2"
            | "COM3"
            | "COM4"
            | "COM5"
            | "COM6"
            | "COM7"
            | "COM8"
            | "COM9"
            | "LPT0"
            | "LPT1"
            | "LPT2"
            | "LPT3"
            | "LPT4"
            | "LPT5"
            | "LPT6"
            | "LPT7"
            | "LPT8"
            | "LPT9"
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

    #[cfg(target_os = "windows")]
    {
        use std::os::windows::ffi::OsStrExt;
        use windows::core::PCWSTR;
        use windows::Win32::Foundation::{ERROR_ALREADY_EXISTS, ERROR_FILE_EXISTS};
        use windows::Win32::Storage::FileSystem::{MoveFileExW, MOVE_FILE_FLAGS};

        let to_long_wide = |p: &Path| -> Vec<u16> {
            let s = p.to_string_lossy().replace('/', "\\");
            let full =
                if p.is_absolute() && s.encode_utf16().count() >= 248 && !s.starts_with(r"\\?\") {
                    if let Some(unc) = s.strip_prefix(r"\\") {
                        format!(r"\\?\UNC\{unc}")
                    } else {
                        format!(r"\\?\{s}")
                    }
                } else {
                    s
                };
            std::ffi::OsStr::new(&full)
                .encode_wide()
                .chain(std::iter::once(0))
                .collect()
        };
        let old_w = to_long_wide(&old);
        let new_w = to_long_wide(&new_path);
        let res = unsafe {
            MoveFileExW(
                PCWSTR(old_w.as_ptr()),
                PCWSTR(new_w.as_ptr()),
                MOVE_FILE_FLAGS(0),
            )
        };
        if let Err(err) = res {
            let code = err.code();
            if code == ERROR_ALREADY_EXISTS.into() || code == ERROR_FILE_EXISTS.into() {
                return Err(RenameError::TargetExists);
            }
            return Err(RenameError::RenameFailed);
        }
    }
    #[cfg(not(target_os = "windows"))]
    {
        if new_path.exists() {
            return Err(RenameError::TargetExists);
        }
        fs::rename(&old, &new_path).map_err(|_| RenameError::RenameFailed)?;
    }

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

/// 规范化 Shell API 路径：统一反斜杠并剥离短路径的 `\\?\` / `\\?\UNC\` 前缀（`ILCreateFromPathW` 不接受 verbatim 前缀）
fn normalize_shell_path(path: &str) -> String {
    let normalized = path.replace('/', "\\");
    if let Some(rest) = normalized
        .strip_prefix(r"\\?\UNC\")
        .or_else(|| normalized.strip_prefix(r"\\?\unc\"))
    {
        let unc = format!(r"\\{rest}");
        if unc.encode_utf16().count() < 260 {
            return unc;
        }
    } else if let Some(rest) = normalized.strip_prefix(r"\\?\") {
        if rest.encode_utf16().count() < 260 {
            return rest.to_string();
        }
    }
    normalized
}

/// 在 Windows 资源管理器中打开文件所在目录并选中该文件（使用 Shell API，避免命令解析与逗号注入）
pub fn reveal_in_folder(path: &str) -> Result<(), String> {
    if !Path::new(path).exists() {
        return Err("文件不存在".to_string());
    }
    #[cfg(target_os = "windows")]
    unsafe {
        use std::ffi::OsStr;
        use std::os::windows::ffi::OsStrExt;
        use windows::core::PCWSTR;
        use windows::Win32::System::Com::{
            CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED,
        };
        use windows::Win32::UI::Shell::{ILCreateFromPathW, ILFree, SHOpenFolderAndSelectItems};

        struct ComGuard(bool);
        impl Drop for ComGuard {
            fn drop(&mut self) {
                if self.0 {
                    unsafe { CoUninitialize() };
                }
            }
        }
        let hr = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let _com = ComGuard(hr.is_ok());

        let shell_path = normalize_shell_path(path);
        let wide: Vec<u16> = OsStr::new(&shell_path)
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();
        let pidl = ILCreateFromPathW(PCWSTR(wide.as_ptr()));
        if pidl.is_null() {
            return Err("无法解析文件路径".to_string());
        }
        let res = SHOpenFolderAndSelectItems(pidl, None, 0);
        ILFree(Some(pidl));
        res.map_err(|e| format!("打开所在目录失败: {e}"))?;
    }
    Ok(())
}

/// 使用 Windows 原生 `MultiByteToWideChar(CP_936)` 进行 GBK 解码，避免引入 `encoding_rs` 全量 CJK 码表
fn decode_gbk_bytes(bytes: &[u8]) -> String {
    if bytes.is_empty() || bytes.len() > i32::MAX as usize {
        return String::new();
    }
    #[cfg(target_os = "windows")]
    unsafe {
        use windows::Win32::Globalization::{MultiByteToWideChar, MULTI_BYTE_TO_WIDE_CHAR_FLAGS};
        const CP_GBK: u32 = 936;
        let len = MultiByteToWideChar(CP_GBK, MULTI_BYTE_TO_WIDE_CHAR_FLAGS(0), bytes, None);
        if len > 0 {
            let mut wide = vec![0u16; len as usize];
            let written = MultiByteToWideChar(
                CP_GBK,
                MULTI_BYTE_TO_WIDE_CHAR_FLAGS(0),
                bytes,
                Some(&mut wide),
            );
            if written > 0 {
                return String::from_utf16_lossy(&wide[..written as usize]);
            }
        }
    }
    String::from_utf8_lossy(bytes).into_owned()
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
        Err(_) => decode_gbk_bytes(bytes),
    }
}

/// 歌词文件最大读取体积（2 MB，防异常超大文件导致 OOM）
const MAX_LYRIC_FILE_BYTES: u64 = 2 * 1024 * 1024;

/// 读取并解码 .lrc 歌词文件
pub fn read_lyric_file_sync(path: &Path) -> Result<String, String> {
    use std::io::Read;
    let file = fs::File::open(path).map_err(|e| e.to_string())?;
    if let Ok(meta) = file.metadata() {
        if meta.len() > MAX_LYRIC_FILE_BYTES {
            return Err("歌词文件超过 2 MB 安全上限".to_string());
        }
    }
    let mut bytes = Vec::new();
    file.take(MAX_LYRIC_FILE_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| e.to_string())?;
    if bytes.len() as u64 > MAX_LYRIC_FILE_BYTES {
        return Err("歌词文件超过 2 MB 安全上限".to_string());
    }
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
            "a/b", "a\\b", "a:b", "CON", "con.txt", "CON .txt", "CONIN$", "CONOUT$", "COM0",
            "COM1", "LPT0", "lpt9.mp3", "song.", "song. ",
        ] {
            assert_eq!(validate_file_name(bad), Err(RenameError::InvalidChars));
        }
        assert_eq!(validate_file_name("CONSOLE"), Ok("CONSOLE"));
        assert_eq!(validate_file_name("COM10"), Ok("COM10"));
        assert_eq!(validate_file_name("CPM1"), Ok("CPM1"));
        assert_eq!(validate_file_name("LOT1"), Ok("LOT1"));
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

        #[cfg(target_os = "windows")]
        let gbk_bytes = unsafe {
            use windows::Win32::Globalization::WideCharToMultiByte;
            const CP_GBK: u32 = 936;
            let wide: Vec<u16> = text.encode_utf16().collect();
            let len = WideCharToMultiByte(CP_GBK, 0, &wide, None, None, None);
            assert!(len > 0);
            let mut out = vec![0u8; len as usize];
            let written = WideCharToMultiByte(CP_GBK, 0, &wide, Some(&mut out), None, None);
            assert!(written > 0);
            out.truncate(written as usize);
            out
        };
        #[cfg(target_os = "windows")]
        assert_eq!(decode_lyric_bytes(&gbk_bytes), text);
    }

    #[test]
    fn normalize_shell_path_strips_verbatim_and_normalizes_slashes() {
        assert_eq!(
            normalize_shell_path(r"\\?\C:\Users\byqy\a.mp3"),
            r"C:\Users\byqy\a.mp3"
        );
        assert_eq!(
            normalize_shell_path(r"\\?\UNC\server\share\a.mp3"),
            r"\\server\share\a.mp3"
        );
        assert_eq!(
            normalize_shell_path("D:/music/test song.mp3"),
            r"D:\music\test song.mp3"
        );
    }
}
