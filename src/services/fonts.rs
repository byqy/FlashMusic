//! 系统已安装字体枚举服务（基于 Windows DirectWrite，零额外依赖）

/// 系统字体条目：
/// - `family`：规范英文族名（如 `"Microsoft YaHei"`），供 `iced` 与 `DirectWrite` 精确匹配
/// - `display`：本地化显示名（如 `"微软雅黑"`），若无中文名则与 `family` 相同
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SystemFontItem {
    pub family: String,
    pub display: String,
}

impl SystemFontItem {
    /// 生成设置页展示标签（本地化名与英文名不同时展示「微软雅黑 (Microsoft YaHei)」）
    pub fn label(&self) -> String {
        if self.display.eq_ignore_ascii_case(&self.family) {
            self.display.clone()
        } else {
            format!("{} ({})", self.display, self.family)
        }
    }
}

/// 枚举当前系统已安装的字体族列表（中文/本地化字体优先，按字母序排列去重）
pub fn list_system_fonts() -> Vec<SystemFontItem> {
    #[cfg(target_os = "windows")]
    {
        list_system_fonts_win()
    }
    #[cfg(not(target_os = "windows"))]
    {
        Vec::new()
    }
}

#[cfg(target_os = "windows")]
fn list_system_fonts_win() -> Vec<SystemFontItem> {
    use std::collections::HashSet;
    use windows::core::w;
    use windows::Win32::Graphics::DirectWrite::{
        DWriteCreateFactory, IDWriteFactory, IDWriteFontCollection, IDWriteLocalizedStrings,
        DWRITE_FACTORY_TYPE_SHARED,
    };

    unsafe fn read_localized_string(names: &IDWriteLocalizedStrings, idx: u32) -> Option<String> {
        let len = names.GetStringLength(idx).ok()? as usize;
        if len == 0 {
            return None;
        }
        let mut buf = vec![0u16; len + 1];
        names.GetString(idx, &mut buf).ok()?;
        let s = String::from_utf16_lossy(&buf[..len]);
        let trimmed = s.trim();
        if trimmed.is_empty() {
            None
        } else {
            Some(trimmed.to_string())
        }
    }

    unsafe fn find_locale_name(
        names: &IDWriteLocalizedStrings,
        locale: windows::core::PCWSTR,
    ) -> Option<String> {
        let mut idx: u32 = 0;
        let mut exists = windows::core::BOOL(0);
        if names.FindLocaleName(locale, &mut idx, &mut exists).is_ok() && exists.as_bool() {
            read_localized_string(names, idx)
        } else {
            None
        }
    }

    let mut out = Vec::new();
    let mut seen = HashSet::new();

    unsafe {
        let Ok(factory): Result<IDWriteFactory, _> =
            DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)
        else {
            return out;
        };
        let mut collection: Option<IDWriteFontCollection> = None;
        if factory
            .GetSystemFontCollection(&mut collection, false)
            .is_err()
        {
            return out;
        }
        let Some(collection) = collection else {
            return out;
        };

        let count = collection.GetFontFamilyCount();
        for i in 0..count {
            let Ok(family_obj) = collection.GetFontFamily(i) else {
                continue;
            };
            let Ok(names) = family_obj.GetFamilyNames() else {
                continue;
            };
            let en =
                find_locale_name(&names, w!("en-us")).or_else(|| read_localized_string(&names, 0));
            let Some(family) = en else {
                continue;
            };
            // 跳过内部竖排（@ 开头）及常见纯符号字体
            if family.starts_with('@') {
                continue;
            }
            let lower = family.to_ascii_lowercase();
            if lower.contains("wingdings")
                || lower.contains("webdings")
                || lower.contains("marlett")
                || lower.contains("holomdl2")
                || lower.contains("segoe mdl2")
                || lower.contains("segoe fluent icons")
                || lower == "symbol"
            {
                continue;
            }
            if !seen.insert(lower) {
                continue;
            }

            let zh = find_locale_name(&names, w!("zh-cn"))
                .or_else(|| find_locale_name(&names, w!("zh-hans")))
                .or_else(|| find_locale_name(&names, w!("zh-tw")));
            let display = zh.unwrap_or_else(|| family.clone());
            out.push(SystemFontItem { family, display });
        }
    }

    // 有中文名或含非 ASCII 字符的字体排在前面，其余按字母序排列
    out.sort_by(|a, b| {
        let a_cjk = !a.display.is_ascii();
        let b_cjk = !b.display.is_ascii();
        b_cjk
            .cmp(&a_cjk)
            .then_with(|| a.display.to_lowercase().cmp(&b.display.to_lowercase()))
    });
    out
}

/// 检测指定系统字体族是否自带原生粗体字重（排除 DirectWrite 合成伪粗体，避免 iced 请求 Bold 回退至无中文的 Segoe UI Bold 出现方框）
pub fn font_has_native_bold(family: &str) -> bool {
    #[cfg(target_os = "windows")]
    {
        font_has_native_bold_win(family)
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = family;
        false
    }
}

#[cfg(target_os = "windows")]
fn font_has_native_bold_win(family: &str) -> bool {
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    use windows::core::PCWSTR;
    use windows::Win32::Graphics::DirectWrite::{
        DWriteCreateFactory, IDWriteFactory, IDWriteFontCollection, DWRITE_FACTORY_TYPE_SHARED,
        DWRITE_FONT_SIMULATIONS_NONE, DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL,
        DWRITE_FONT_WEIGHT_BOLD,
    };

    let trimmed = family.trim();
    if trimmed.is_empty() {
        return true;
    }
    let wide: Vec<u16> = OsStr::new(trimmed)
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    unsafe {
        let Ok(factory): Result<IDWriteFactory, _> =
            DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)
        else {
            return false;
        };
        let mut collection: Option<IDWriteFontCollection> = None;
        if factory
            .GetSystemFontCollection(&mut collection, false)
            .is_err()
        {
            return false;
        }
        let Some(collection) = collection else {
            return false;
        };
        let mut idx: u32 = 0;
        let mut exists = windows::core::BOOL(0);
        if collection
            .FindFamilyName(PCWSTR(wide.as_ptr()), &mut idx, &mut exists)
            .is_err()
            || !exists.as_bool()
        {
            return false;
        }
        let Ok(fam) = collection.GetFontFamily(idx) else {
            return false;
        };
        let Ok(font) = fam.GetFirstMatchingFont(
            DWRITE_FONT_WEIGHT_BOLD,
            DWRITE_FONT_STRETCH_NORMAL,
            DWRITE_FONT_STYLE_NORMAL,
        ) else {
            return false;
        };
        font.GetWeight().0 >= 600 && font.GetSimulations() == DWRITE_FONT_SIMULATIONS_NONE
    }
}

#[cfg(all(test, target_os = "windows"))]
mod tests {
    use super::*;

    #[test]
    fn list_system_fonts_finds_microsoft_yahei() {
        let fonts = list_system_fonts();
        assert!(!fonts.is_empty(), "Windows 应能枚举到系统已安装字体");
        assert!(
            fonts
                .iter()
                .any(|f| f.family.eq_ignore_ascii_case("Microsoft YaHei")),
            "应包含默认字体 Microsoft YaHei"
        );
        assert!(
            font_has_native_bold("Microsoft YaHei"),
            "Microsoft YaHei 应检测到原生粗体"
        );
    }
}
