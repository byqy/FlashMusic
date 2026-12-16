//! 全局唯一权威 SVG 图标静态缓存（基于 docs/DESIGN.md 第 4 节精确路径）

use std::sync::OnceLock;

use iced::widget::svg;
use iced::{Color, Theme};

/// 全局图标枚举（覆盖全应用全部矢量图标）
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum IconKind {
    Cross,
    Check,
    HeartOutline,
    HeartFilled,
    Search,
    Locate,
    SettingsGear,
    WinMinimize,
    WinMaximize,
    WinRestore,
    WinClose,
    MusicNote,
    Bookmark,
    RenamePencil,
    Trash,
    DragSixDots,
    PlayNext,
    OpenFolder,
    RemoveMinus,
    Prev,
    Play,
    Pause,
    Next,
    VolumeHigh,
    VolumeLow,
    VolumeMute,
    ChevronLeft,
    ChevronRight,
    ChevronDown,
    BackArrow,
    OpenMain,
    EmptyMusic,
    Plus,
    Plug,
    Download,
    Globe,
    Sparkles,
}

impl IconKind {
    const COUNT: usize = 37;

    /// 将插件槽位声明的可选 `icon` 名称安全映射到内置矢量图标白名单（未知/缺省回退 `Plug`）
    pub fn from_slot_name(name: Option<&str>) -> Self {
        match name.map(|s| s.trim().to_ascii_lowercase()).as_deref() {
            Some("download") => Self::Download,
            Some("search") => Self::Search,
            Some("music" | "note") => Self::MusicNote,
            Some("sparkles" | "star") => Self::Sparkles,
            Some("folder") => Self::OpenFolder,
            Some("heart") => Self::HeartOutline,
            Some("bookmark" | "playlist") => Self::Bookmark,
            Some("settings" | "gear") => Self::SettingsGear,
            Some("plus" | "add") => Self::Plus,
            Some("locate") => Self::Locate,
            _ => Self::Plug,
        }
    }

    const fn index(self) -> usize {
        self as usize
    }

    const fn svg_source(self) -> &'static str {
        match self {
            IconKind::Cross => {
                r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="#000000" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="M6 6l12 12M18 6L6 18"/></svg>"##
            }
            IconKind::Check => {
                r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="#000000" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="M5 13l4 4L19 7"/></svg>"##
            }
            IconKind::HeartOutline => {
                r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="#000000" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round"><path d="M20.84 4.61a5.5 5.5 0 0 0-7.78 0L12 5.67l-1.06-1.06a5.5 5.5 0 0 0-7.78 7.78l1.06 1.06L12 21.23l7.78-7.78 1.06-1.06a5.5 5.5 0 0 0 0-7.78z"/></svg>"##
            }
            IconKind::HeartFilled => {
                r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="#000000" stroke="#000000" stroke-width="1.2" stroke-linecap="round" stroke-linejoin="round"><path d="M20.84 4.61a5.5 5.5 0 0 0-7.78 0L12 5.67l-1.06-1.06a5.5 5.5 0 0 0-7.78 7.78l1.06 1.06L12 21.23l7.78-7.78 1.06-1.06a5.5 5.5 0 0 0 0-7.78z"/></svg>"##
            }
            IconKind::Search => {
                r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="#000000" stroke-width="2.0" stroke-linecap="round" stroke-linejoin="round"><circle cx="11" cy="11" r="7"/><path d="M20 20l-4-4"/></svg>"##
            }
            IconKind::Locate => {
                r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="#000000" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><circle cx="12" cy="12" r="7"/><circle cx="12" cy="12" r="2" fill="#000000" stroke="none"/><path d="M12 2v3M12 19v3M2 12h3M19 12h3"/></svg>"##
            }
            IconKind::SettingsGear => {
                r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="#000000" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><circle cx="12" cy="12" r="3"/><path d="M19.4 15a1.65 1.65 0 00.33 1.82l.06.06a2 2 0 11-2.83 2.83l-.06-.06a1.65 1.65 0 00-1.82-.33 1.65 1.65 0 00-1 1.51V21a2 2 0 11-4 0v-.09A1.65 1.65 0 009 19.4a1.65 1.65 0 00-1.82.33l-.06.06a2 2 0 11-2.83-2.83l.06-.06a1.65 1.65 0 00.33-1.82 1.65 1.65 0 00-1.51-1H3a2 2 0 110-4h.09A1.65 1.65 0 004.6 9a1.65 1.65 0 00-.33-1.82l-.06-.06a2 2 0 112.83-2.83l.06.06a1.65 1.65 0 001.82.33H9a1.65 1.65 0 001-1.51V3a2 2 0 114 0v.09a1.65 1.65 0 001 1.51 1.65 1.65 0 001.82-.33l.06-.06a2 2 0 112.83 2.83l-.06.06a1.65 1.65 0 00-.33 1.82V9a1.65 1.65 0 001.51 1H21a2 2 0 110 4h-.09a1.65 1.65 0 00-1.51 1z"/></svg>"##
            }
            IconKind::WinMinimize => {
                r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 12 12" fill="none" stroke="#000000" stroke-width="1.0"><path d="M2 6h8"/></svg>"##
            }
            IconKind::WinMaximize => {
                r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 12 12" fill="none" stroke="#000000" stroke-width="1.0"><rect x="2.5" y="2.5" width="7" height="7"/></svg>"##
            }
            IconKind::WinRestore => {
                r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 12 12" fill="none" stroke="#000000" stroke-width="1.0"><path d="M4.5 2.5h5v5"/><rect x="2.5" y="4.5" width="5" height="5"/></svg>"##
            }
            IconKind::WinClose => {
                r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 12 12" fill="none" stroke="#000000" stroke-width="1.0"><path d="M3 3l6 6M9 3l-6 6"/></svg>"##
            }
            IconKind::MusicNote => {
                r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="#000000" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round"><path d="M9 18V5l12-2v13"/><circle cx="6" cy="18" r="3"/><circle cx="18" cy="16" r="3"/></svg>"##
            }
            IconKind::Bookmark => {
                r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="#000000" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round"><path d="M6 3h12a1 1 0 0 1 1 1v17l-7-4.5L5 21V4a1 1 0 0 1 1-1z"/></svg>"##
            }
            IconKind::RenamePencil => {
                r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="#000000" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round"><path d="M4 20h4l10-10-4-4L4 16v4z"/><path d="M14 6l4 4"/></svg>"##
            }
            IconKind::Trash => {
                r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="#000000" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round"><path d="M4 7h16M9 7V5a1 1 0 0 1 1-1h4a1 1 0 0 1 1 1v2"/><path d="M6 7l1 12a2 2 0 0 0 2 2h6a2 2 0 0 0 2-2l1-12"/><path d="M10 11v6M14 11v6"/></svg>"##
            }
            IconKind::DragSixDots => {
                r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="#000000"><circle cx="9" cy="6" r="1.5"/><circle cx="15" cy="6" r="1.5"/><circle cx="9" cy="12" r="1.5"/><circle cx="15" cy="12" r="1.5"/><circle cx="9" cy="18" r="1.5"/><circle cx="15" cy="18" r="1.5"/></svg>"##
            }
            IconKind::PlayNext => {
                r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="#000000" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round"><path d="M3 6h12M3 12h9M3 18h9"/><path d="M18 10v8M14 14h8"/></svg>"##
            }
            IconKind::OpenFolder => {
                r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="#000000" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round"><path d="M3 7a2 2 0 0 1 2-2h4l2 2h8a2 2 0 0 1 2 2v1"/><path d="M3 9h18l-2 9H5L3 9z"/></svg>"##
            }
            IconKind::RemoveMinus => {
                r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16" fill="none" stroke="#000000" stroke-width="1.5" stroke-linecap="round"><path d="M4 8h8"/></svg>"##
            }
            IconKind::Prev => {
                r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="#000000"><path d="M6 5h2v14H6zm3.5 7l8.5 6V6z"/></svg>"##
            }
            IconKind::Play => {
                r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="#000000"><path d="M8 5v14l11-7z"/></svg>"##
            }
            IconKind::Pause => {
                r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="#000000"><path d="M7 5h4v14H7zm6 0h4v14h-4z"/></svg>"##
            }
            IconKind::Next => {
                r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="#000000"><path d="M16 5h2v14h-2zM6 18l8.5-6L6 6z"/></svg>"##
            }
            IconKind::VolumeHigh => {
                r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="#000000"><path d="M3 9v6h4l5 5V4L7 9H3zm13.5 3c0-1.77-1.02-3.29-2.5-4.03v8.05c1.48-.73 2.5-2.25 2.5-4.02zM14 3.23v2.06c2.89.86 5 3.54 5 6.71s-2.11 5.85-5 6.71v2.06c4.01-.91 7-4.49 7-8.77s-2.99-7.86-7-8.77z"/></svg>"##
            }
            IconKind::VolumeLow => {
                r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="#000000"><path d="M3 9v6h4l5 5V4L7 9H3zm13.5 3c0-1.77-1.02-3.29-2.5-4.03v8.05c1.48-.73 2.5-2.25 2.5-4.02z"/></svg>"##
            }
            IconKind::VolumeMute => {
                r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="#000000"><path d="M3 9v6h4l5 5V4L7 9H3zm13.59 3l2.7-2.7-1.41-1.41L15 10.59 12.3 7.89 10.89 9.3l2.7 2.7-2.7 2.7 1.41 1.41L15 13.41l2.7 2.7 1.41-1.41z"/></svg>"##
            }
            IconKind::ChevronLeft => {
                r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="#000000" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="M15 6l-6 6 6 6"/></svg>"##
            }
            IconKind::ChevronRight => {
                r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="#000000" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="M9 6l6 6-6 6"/></svg>"##
            }
            IconKind::ChevronDown => {
                r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="#000000" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="M6 9l6 6 6-6"/></svg>"##
            }
            IconKind::BackArrow => {
                r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="#000000" stroke-width="2.0" stroke-linecap="round" stroke-linejoin="round"><path d="M15 18l-6-6 6-6"/></svg>"##
            }
            IconKind::OpenMain => {
                r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="#000000" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round"><rect x="3" y="5" width="18" height="14" rx="2"/><path d="M9 5v14"/></svg>"##
            }
            IconKind::EmptyMusic => {
                r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 48 48" fill="none" stroke="#000000" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><rect x="12" y="16" width="24" height="24" rx="3"/><circle cx="20" cy="32" r="3"/><circle cx="30" cy="32" r="3"/><path d="M16 16V9l16-3v10"/></svg>"##
            }
            IconKind::Plus => {
                r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="#000000" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="M12 5v14M5 12h14"/></svg>"##
            }
            IconKind::Plug => {
                r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="#000000" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="M12 22v-5"/><path d="M9 8V2"/><path d="M15 8V2"/><path d="M18 8v5a4 4 0 0 1-4 4h-4a4 4 0 0 1-4-4V8Z"/></svg>"##
            }
            IconKind::Download => {
                r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="#000000" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="M12 3v12"/><path d="M7 10l5 5 5-5"/><path d="M4 20h16"/></svg>"##
            }
            IconKind::Globe => {
                r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="#000000" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round"><circle cx="12" cy="12" r="9"/><path d="M3 12h18"/><path d="M12 3c2.8 2.6 4.2 5.6 4.2 9s-1.4 6.4-4.2 9c-2.8-2.6-4.2-5.6-4.2-9S9.2 5.6 12 3z"/></svg>"##
            }
            IconKind::Sparkles => {
                r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="#000000" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="M12 3l1.9 5.1L19 10l-5.1 1.9L12 17l-1.9-5.1L5 10l5.1-1.9L12 3z"/><path d="M19 16l.8 2.2L22 19l-2.2.8L19 22l-.8-2.2L16 19l2.2-.8L19 16z"/></svg>"##
            }
        }
    }
}

static ICON_CACHE: [OnceLock<svg::Handle>; IconKind::COUNT] =
    [const { OnceLock::new() }; IconKind::COUNT];

/// 获取静态缓存的 SVG Handle
pub fn icon_handle(kind: IconKind) -> svg::Handle {
    ICON_CACHE[kind.index()]
        .get_or_init(|| svg::Handle::from_memory(kind.svg_source().as_bytes().to_vec()))
        .clone()
}

/// 构造指定尺寸与动态着色的 SVG 组件
pub fn icon_svg<'a>(kind: IconKind, size: f32, color: Color) -> svg::Svg<'a> {
    svg(icon_handle(kind))
        .width(size)
        .height(size)
        .style(move |_theme: &Theme, _status: svg::Status| svg::Style { color: Some(color) })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_icons_initialize_and_cache_cleanly() {
        let all = [
            IconKind::Cross,
            IconKind::Check,
            IconKind::HeartOutline,
            IconKind::HeartFilled,
            IconKind::Search,
            IconKind::Locate,
            IconKind::SettingsGear,
            IconKind::WinMinimize,
            IconKind::WinMaximize,
            IconKind::WinRestore,
            IconKind::WinClose,
            IconKind::MusicNote,
            IconKind::Bookmark,
            IconKind::RenamePencil,
            IconKind::Trash,
            IconKind::DragSixDots,
            IconKind::PlayNext,
            IconKind::OpenFolder,
            IconKind::RemoveMinus,
            IconKind::Prev,
            IconKind::Play,
            IconKind::Pause,
            IconKind::Next,
            IconKind::VolumeHigh,
            IconKind::VolumeLow,
            IconKind::VolumeMute,
            IconKind::ChevronLeft,
            IconKind::ChevronRight,
            IconKind::ChevronDown,
            IconKind::BackArrow,
            IconKind::OpenMain,
            IconKind::EmptyMusic,
            IconKind::Plus,
            IconKind::Plug,
            IconKind::Download,
            IconKind::Globe,
            IconKind::Sparkles,
        ];
        assert_eq!(all.len(), IconKind::COUNT);
        for kind in all {
            let _ = icon_handle(kind);
        }
    }
}
