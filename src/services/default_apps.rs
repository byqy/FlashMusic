//! Windows 默认音频应用关联只读检测与系统设置深链引导（严格遵守 UCPD 红线，禁止写 UserChoice）

/// 单个音频格式的默认应用关联状态
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DefaultAppStatus {
    pub ext: &'static str,
    pub is_default: bool,
    pub handler_name: String,
}

const AUDIO_EXTS: [&str; 5] = ["mp3", "flac", "wav", "m4a", "ogg"];

/// 百分号 URL 编码（用于 ms-settings:defaultapps?registeredAppUser=... 深链参数）
pub fn url_encode_component(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

#[cfg(target_os = "windows")]
fn assoc_query_string(
    ext_dot: &str,
    str_kind: windows::Win32::UI::Shell::ASSOCSTR,
) -> Option<String> {
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    use windows::core::{PCWSTR, PWSTR};
    use windows::Win32::UI::Shell::{AssocQueryStringW, ASSOCF_NONE};

    let ext_w: Vec<u16> = OsStr::new(ext_dot).encode_wide().chain(Some(0)).collect();
    let mut len: u32 = 0;
    let hr = unsafe {
        AssocQueryStringW(
            ASSOCF_NONE,
            str_kind,
            PCWSTR(ext_w.as_ptr()),
            PCWSTR::null(),
            None,
            &mut len,
        )
    };
    if hr.is_err() || len == 0 {
        return None;
    }
    let mut buf = vec![0u16; len as usize];
    let hr2 = unsafe {
        AssocQueryStringW(
            ASSOCF_NONE,
            str_kind,
            PCWSTR(ext_w.as_ptr()),
            PCWSTR::null(),
            Some(PWSTR(buf.as_mut_ptr())),
            &mut len,
        )
    };
    if hr2.is_err() {
        return None;
    }
    let trimmed = buf.split(|&c| c == 0).next().unwrap_or(&[]);
    let s = String::from_utf16_lossy(trimmed).trim().to_string();
    if s.is_empty() {
        None
    } else {
        Some(s)
    }
}

/// 只读检测 5 种音频格式（MP3/FLAC/WAV/M4A/OGG）的当前默认播放器
pub fn get_default_app_status() -> Vec<DefaultAppStatus> {
    #[cfg(target_os = "windows")]
    {
        use std::path::Path;
        use windows::Win32::UI::Shell::{ASSOCSTR_EXECUTABLE, ASSOCSTR_FRIENDLYAPPNAME};

        let self_exe = std::env::current_exe()
            .ok()
            .and_then(|p| p.canonicalize().ok());

        AUDIO_EXTS
            .iter()
            .map(|&ext| {
                let dot_ext = format!(".{ext}");
                let exe_str = assoc_query_string(&dot_ext, ASSOCSTR_EXECUTABLE);
                let is_default = match (&self_exe, &exe_str) {
                    (Some(me), Some(other)) => Path::new(other)
                        .canonicalize()
                        .map(|p| &p == me)
                        .unwrap_or(false),
                    _ => false,
                };
                let handler_name = if is_default {
                    "FlashMusic".to_string()
                } else if let Some(friendly) =
                    assoc_query_string(&dot_ext, ASSOCSTR_FRIENDLYAPPNAME)
                {
                    friendly
                } else if let Some(exe) = exe_str {
                    Path::new(&exe)
                        .file_stem()
                        .and_then(|s| s.to_str())
                        .unwrap_or("")
                        .to_string()
                } else {
                    String::new()
                };
                DefaultAppStatus {
                    ext,
                    is_default,
                    handler_name,
                }
            })
            .collect()
    }
    #[cfg(not(target_os = "windows"))]
    {
        AUDIO_EXTS
            .iter()
            .map(|&ext| DefaultAppStatus {
                ext,
                is_default: false,
                handler_name: String::new(),
            })
            .collect()
    }
}

#[cfg(target_os = "windows")]
fn find_registered_app_name() -> Option<String> {
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    use windows::core::{PCWSTR, PWSTR};
    use windows::Win32::System::Registry::{
        RegCloseKey, RegEnumValueW, RegOpenKeyExW, HKEY, HKEY_CURRENT_USER, KEY_READ, REG_SZ,
    };

    let subkey: Vec<u16> = OsStr::new(r"Software\RegisteredApplications")
        .encode_wide()
        .chain(Some(0))
        .collect();
    let mut hkey = HKEY::default();
    let open_res = unsafe {
        RegOpenKeyExW(
            HKEY_CURRENT_USER,
            PCWSTR(subkey.as_ptr()),
            Some(0),
            KEY_READ,
            &mut hkey,
        )
    };
    if open_res.is_err() {
        return None;
    }

    let mut idx = 0u32;
    const MAX_REG_NAME_UNITS: usize = 4096;
    const MAX_REG_DATA_BYTES: usize = 16 * 1024;
    let mut name_buf = vec![0u16; 256];
    let mut data_buf = vec![0u8; 1024];
    let mut exact_found = None;
    let mut fallback_found = None;
    loop {
        let mut name_len = name_buf.len() as u32;
        let mut val_type = 0u32;
        let mut data_len = data_buf.len() as u32;
        let err = unsafe {
            RegEnumValueW(
                hkey,
                idx,
                Some(PWSTR(name_buf.as_mut_ptr())),
                &mut name_len,
                None,
                Some(&mut val_type),
                Some(data_buf.as_mut_ptr()),
                Some(&mut data_len),
            )
        };
        if err == windows::Win32::Foundation::ERROR_MORE_DATA {
            let need_data = (data_len as usize).min(MAX_REG_DATA_BYTES);
            let mut grew = false;
            if need_data > data_buf.len() {
                data_buf.resize(need_data, 0);
                grew = true;
            }
            if name_len as usize + 1 >= name_buf.len() && name_buf.len() < MAX_REG_NAME_UNITS {
                let next = (name_buf.len() * 2).min(MAX_REG_NAME_UNITS);
                name_buf.resize(next, 0);
                grew = true;
            }
            if grew {
                continue;
            }
            idx += 1;
            continue;
        }
        if err != windows::Win32::Foundation::ERROR_SUCCESS {
            break;
        }
        if val_type == REG_SZ.0 {
            let name = String::from_utf16_lossy(&name_buf[..name_len as usize]);
            let units: Vec<u16> = data_buf[..data_len as usize]
                .as_chunks::<2>()
                .0
                .iter()
                .map(|&p| u16::from_le_bytes(p))
                .collect();
            let val = String::from_utf16_lossy(units.split(|&c| c == 0).next().unwrap_or(&[]));
            let val_lower = val.to_ascii_lowercase();
            let name_lower = name.to_ascii_lowercase();
            if val_lower.contains("xyz.byqy.flashmusic")
                || name_lower.contains("xyz.byqy.flashmusic")
            {
                exact_found = Some(name);
                break;
            }
            if fallback_found.is_none()
                && !val_lower.contains("com.flashmusic.app")
                && !name_lower.contains("com.flashmusic.app")
                && (val_lower.contains("flashmusic") || name_lower.contains("flashmusic"))
            {
                fallback_found = Some(name);
            }
        }
        idx += 1;
    }
    let found = exact_found.or(fallback_found);
    unsafe {
        let _ = RegCloseKey(hkey);
    }
    found
}

#[cfg(target_os = "windows")]
fn shell_open_uri(uri: &str) -> bool {
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    use windows::core::PCWSTR;
    use windows::Win32::UI::Shell::ShellExecuteW;
    use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

    let op: Vec<u16> = OsStr::new("open").encode_wide().chain(Some(0)).collect();
    let target: Vec<u16> = OsStr::new(uri).encode_wide().chain(Some(0)).collect();
    let res = unsafe {
        ShellExecuteW(
            None,
            PCWSTR(op.as_ptr()),
            PCWSTR(target.as_ptr()),
            PCWSTR::null(),
            PCWSTR::null(),
            SW_SHOWNORMAL,
        )
    };
    (res.0 as isize) > 32
}

/// 打开 Windows「默认应用」系统设置页（优先深链到 FlashMusic，失败回退通用页）
pub fn open_default_apps_settings() -> Result<(), String> {
    #[cfg(target_os = "windows")]
    {
        if let Some(reg_name) = find_registered_app_name() {
            let deep = format!(
                "ms-settings:defaultapps?registeredAppUser={}",
                url_encode_component(&reg_name)
            );
            if shell_open_uri(&deep) {
                return Ok(());
            }
        }
        if shell_open_uri("ms-settings:defaultapps") {
            return Ok(());
        }
        Err("无法打开 Windows 默认应用设置".to_string())
    }
    #[cfg(not(target_os = "windows"))]
    {
        Err("仅支持 Windows".to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn url_encode_escapes_spaces_and_preserves_dot_identifier() {
        assert_eq!(
            url_encode_component("xyz.byqy.flashmusic"),
            "xyz.byqy.flashmusic"
        );
        assert_eq!(url_encode_component("Flash Music"), "Flash%20Music");
    }
}
