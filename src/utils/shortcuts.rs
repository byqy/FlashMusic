//! 快捷键核心模型、组合键解析/格式化、冲突检测与 Win32 键码映射

use std::collections::{HashMap, HashSet};

use iced::keyboard::{key::Named, Key, Modifiers};
use serde::{Deserialize, Serialize};

/// 快捷键动作枚举（顺序即设置页展示顺序）
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ShortcutAction {
    PlayPause,
    PrevTrack,
    NextTrack,
    VolumeUp,
    VolumeDown,
    ToggleMute,
    SeekForward,
    SeekBackward,
    ToggleFavorite,
    ToggleDesktopLyrics,
    CyclePlayMode,
    ShowHideWindow,
}

/// 全部可配置快捷键动作列表
pub const ALL_SHORTCUT_ACTIONS: &[ShortcutAction] = &[
    ShortcutAction::PlayPause,
    ShortcutAction::PrevTrack,
    ShortcutAction::NextTrack,
    ShortcutAction::VolumeUp,
    ShortcutAction::VolumeDown,
    ShortcutAction::ToggleMute,
    ShortcutAction::SeekForward,
    ShortcutAction::SeekBackward,
    ShortcutAction::ToggleFavorite,
    ShortcutAction::ToggleDesktopLyrics,
    ShortcutAction::CyclePlayMode,
    ShortcutAction::ShowHideWindow,
];

impl ShortcutAction {
    /// 是否支持应用内快捷键（显示/隐藏主窗仅作为全局快捷键生效）
    pub const fn supports_local(self) -> bool {
        !matches!(self, Self::ShowHideWindow)
    }

    /// 注册为 Win32 全局热键时是否允许长按连发（音量调节与快进快退允许连发，其余离散动作加 MOD_NOREPEAT）
    pub const fn allow_repeat(self) -> bool {
        matches!(
            self,
            Self::VolumeUp | Self::VolumeDown | Self::SeekForward | Self::SeekBackward
        )
    }

    /// 应用内默认快捷键
    pub const fn default_local(self) -> Option<&'static str> {
        match self {
            Self::PlayPause => Some("Space"),
            Self::PrevTrack => Some("Left"),
            Self::NextTrack => Some("Right"),
            Self::VolumeUp => Some("Up"),
            Self::VolumeDown => Some("Down"),
            Self::ToggleMute => Some("M"),
            Self::SeekForward => Some("Shift+Right"),
            Self::SeekBackward => Some("Shift+Left"),
            Self::ToggleFavorite => Some("L"),
            Self::ToggleDesktopLyrics => Some("D"),
            Self::CyclePlayMode => Some("R"),
            Self::ShowHideWindow => None,
        }
    }

    /// 系统全局默认快捷键（采用 Ctrl+Alt 组合，降低与常用软件/游戏冲突概率）
    pub const fn default_global(self) -> Option<&'static str> {
        match self {
            Self::PlayPause => Some("Ctrl+Alt+Space"),
            Self::PrevTrack => Some("Ctrl+Alt+Left"),
            Self::NextTrack => Some("Ctrl+Alt+Right"),
            Self::VolumeUp => Some("Ctrl+Alt+Up"),
            Self::VolumeDown => Some("Ctrl+Alt+Down"),
            Self::ToggleMute => None,
            Self::SeekForward => None,
            Self::SeekBackward => None,
            Self::ToggleFavorite => Some("Ctrl+Alt+L"),
            Self::ToggleDesktopLyrics => Some("Ctrl+Alt+D"),
            Self::CyclePlayMode => None,
            Self::ShowHideWindow => Some("Ctrl+Alt+M"),
        }
    }

    /// 稳定的 Win32 RegisterHotKey ID（1..=12）
    pub const fn win32_hotkey_id(self) -> i32 {
        match self {
            Self::PlayPause => 1,
            Self::PrevTrack => 2,
            Self::NextTrack => 3,
            Self::VolumeUp => 4,
            Self::VolumeDown => 5,
            Self::ToggleMute => 6,
            Self::SeekForward => 7,
            Self::SeekBackward => 8,
            Self::ToggleFavorite => 9,
            Self::ToggleDesktopLyrics => 10,
            Self::CyclePlayMode => 11,
            Self::ShowHideWindow => 12,
        }
    }

    /// 从 Win32 RegisterHotKey ID 反查动作
    pub const fn from_win32_hotkey_id(id: i32) -> Option<Self> {
        match id {
            1 => Some(Self::PlayPause),
            2 => Some(Self::PrevTrack),
            3 => Some(Self::NextTrack),
            4 => Some(Self::VolumeUp),
            5 => Some(Self::VolumeDown),
            6 => Some(Self::ToggleMute),
            7 => Some(Self::SeekForward),
            8 => Some(Self::SeekBackward),
            9 => Some(Self::ToggleFavorite),
            10 => Some(Self::ToggleDesktopLyrics),
            11 => Some(Self::CyclePlayMode),
            12 => Some(Self::ShowHideWindow),
            _ => None,
        }
    }
}

/// 快捷键作用域
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ShortcutScope {
    Local,
    Global,
}

/// 归一化组合键
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ShortcutCombo {
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
    pub win: bool,
    pub key: String,
}

impl ShortcutCombo {
    /// 解析字符串形式的组合键（大小写不敏感，返回规范化结构）
    pub fn parse(raw: &str) -> Option<Self> {
        let mut ctrl = false;
        let mut alt = false;
        let mut shift = false;
        let mut win = false;
        let mut key: Option<String> = None;

        for part in raw.split('+') {
            let token = part.trim();
            if token.is_empty() {
                continue;
            }
            match token.to_ascii_lowercase().as_str() {
                "ctrl" | "control" => ctrl = true,
                "alt" => alt = true,
                "shift" => shift = true,
                "win" | "super" | "meta" | "logo" => win = true,
                _ => {
                    if key.is_some() {
                        return None;
                    }
                    key = normalize_key_name(token);
                    key.as_ref()?;
                }
            }
        }

        Some(Self {
            ctrl,
            alt,
            shift,
            win,
            key: key?,
        })
    }

    /// 输出统一规范字符串（固定顺序 `Ctrl+Alt+Shift+Win+<Key>`）
    pub fn format(&self) -> String {
        let mut parts: Vec<&str> = Vec::with_capacity(5);
        if self.ctrl {
            parts.push("Ctrl");
        }
        if self.alt {
            parts.push("Alt");
        }
        if self.shift {
            parts.push("Shift");
        }
        if self.win {
            parts.push("Win");
        }
        parts.push(self.key.as_str());
        parts.join("+")
    }

    /// 从 Iced 键盘事件转换（忽略纯修饰键与 Escape）
    pub fn from_iced_key(key: &Key, modifiers: Modifiers) -> Option<Self> {
        let norm_key = match key {
            Key::Named(Named::Space) => "Space".to_string(),
            Key::Named(Named::ArrowLeft) => "Left".to_string(),
            Key::Named(Named::ArrowRight) => "Right".to_string(),
            Key::Named(Named::ArrowUp) => "Up".to_string(),
            Key::Named(Named::ArrowDown) => "Down".to_string(),
            Key::Named(Named::Home) => "Home".to_string(),
            Key::Named(Named::End) => "End".to_string(),
            Key::Named(Named::PageUp) => "PageUp".to_string(),
            Key::Named(Named::PageDown) => "PageDown".to_string(),
            Key::Named(Named::Insert) => "Insert".to_string(),
            Key::Named(Named::Delete) => "Delete".to_string(),
            Key::Named(Named::Backspace) => "Backspace".to_string(),
            Key::Named(Named::Enter) => "Enter".to_string(),
            Key::Named(Named::Tab) => "Tab".to_string(),
            Key::Named(Named::F1) => "F1".to_string(),
            Key::Named(Named::F2) => "F2".to_string(),
            Key::Named(Named::F3) => "F3".to_string(),
            Key::Named(Named::F4) => "F4".to_string(),
            Key::Named(Named::F5) => "F5".to_string(),
            Key::Named(Named::F6) => "F6".to_string(),
            Key::Named(Named::F7) => "F7".to_string(),
            Key::Named(Named::F8) => "F8".to_string(),
            Key::Named(Named::F9) => "F9".to_string(),
            Key::Named(Named::F10) => "F10".to_string(),
            Key::Named(Named::F11) => "F11".to_string(),
            Key::Named(Named::F12) => "F12".to_string(),
            // 忽略 Escape、修饰键与不支持的特殊键
            Key::Named(_) => return None,
            Key::Character(s) => {
                if s == " " {
                    "Space".to_string()
                } else {
                    let mut chars = s.chars();
                    let ch = chars.next()?;
                    if chars.next().is_some() {
                        return None;
                    }
                    normalize_char_key(ch)?
                }
            }
            Key::Unidentified => return None,
        };

        Some(Self {
            ctrl: modifiers.control(),
            alt: modifiers.alt(),
            shift: modifiers.shift(),
            win: modifiers.logo(),
            key: norm_key,
        })
    }

    /// 是否包含任意修饰键
    pub const fn has_modifier(&self) -> bool {
        self.ctrl || self.alt || self.shift || self.win
    }

    /// 融合系统实时物理修饰键状态，防止新建/聚焦窗口瞬间丢失修饰键而把组合键误判为单键
    pub const fn with_live_modifiers(
        mut self,
        ctrl: bool,
        alt: bool,
        shift: bool,
        win: bool,
    ) -> Self {
        self.ctrl |= ctrl;
        self.alt |= alt;
        self.shift |= shift;
        self.win |= win;
        self
    }

    /// 是否为 F1..=F12 功能键
    pub fn is_function_key(&self) -> bool {
        key_to_function_index(&self.key).is_some()
    }

    /// 校验是否可作为系统全局快捷键（至少包含一个修饰键，或为功能键 F1–F12）
    pub fn is_valid_global(&self) -> bool {
        self.has_modifier() || self.is_function_key()
    }

    /// 是否为无修饰键的 Up/Down（用于应用内歌曲/歌词面板悬停时让位给列表滚动）
    pub fn is_bare_vertical_arrow(&self) -> bool {
        !self.has_modifier() && matches!(self.key.as_str(), "Up" | "Down")
    }

    /// 转换为 Win32 RegisterHotKey 所需的 `(fs_modifiers, vk_code)`
    pub fn to_win32_hotkey(&self, allow_repeat: bool) -> Option<(u32, u32)> {
        const MOD_ALT_BIT: u32 = 0x0001;
        const MOD_CONTROL_BIT: u32 = 0x0002;
        const MOD_SHIFT_BIT: u32 = 0x0004;
        const MOD_WIN_BIT: u32 = 0x0008;
        const MOD_NOREPEAT_BIT: u32 = 0x4000;

        let mut mods = 0u32;
        if self.alt {
            mods |= MOD_ALT_BIT;
        }
        if self.ctrl {
            mods |= MOD_CONTROL_BIT;
        }
        if self.shift {
            mods |= MOD_SHIFT_BIT;
        }
        if self.win {
            mods |= MOD_WIN_BIT;
        }
        if !allow_repeat {
            mods |= MOD_NOREPEAT_BIT;
        }

        let vk = key_name_to_vk(&self.key)?;
        Some((mods, vk))
    }
}

fn key_to_function_index(key: &str) -> Option<u32> {
    let rest = key.strip_prefix('F')?;
    let n: u32 = rest.parse().ok()?;
    (1..=12).contains(&n).then_some(n)
}

fn normalize_char_key(ch: char) -> Option<String> {
    if ch.is_ascii_alphabetic() {
        return Some(ch.to_ascii_uppercase().to_string());
    }
    if ch.is_ascii_digit() {
        return Some(ch.to_string());
    }
    // 兼容 Windows 按下 Shift 后产生的符号字符，统一映射回主键名
    let mapped = match ch {
        '-' | '_' => "-",
        '=' | '+' => "=",
        '[' | '{' => "[",
        ']' | '}' => "]",
        ';' | ':' => ";",
        '\'' | '"' => "'",
        ',' | '<' => ",",
        '.' | '>' => ".",
        '/' | '?' => "/",
        '\\' | '|' => "\\",
        '`' | '~' => "`",
        '!' => "1",
        '@' => "2",
        '#' => "3",
        '$' => "4",
        '%' => "5",
        '^' => "6",
        '&' => "7",
        '*' => "8",
        '(' => "9",
        ')' => "0",
        _ => return None,
    };
    Some(mapped.to_string())
}

fn normalize_key_name(token: &str) -> Option<String> {
    let lower = token.to_ascii_lowercase();
    let named = match lower.as_str() {
        "space" => "Space",
        "left" | "arrowleft" => "Left",
        "right" | "arrowright" => "Right",
        "up" | "arrowup" => "Up",
        "down" | "arrowdown" => "Down",
        "home" => "Home",
        "end" => "End",
        "pageup" | "pgup" => "PageUp",
        "pagedown" | "pgdn" => "PageDown",
        "insert" | "ins" => "Insert",
        "delete" | "del" => "Delete",
        "backspace" | "bksp" => "Backspace",
        "enter" | "return" => "Enter",
        "tab" => "Tab",
        "f1" => "F1",
        "f2" => "F2",
        "f3" => "F3",
        "f4" => "F4",
        "f5" => "F5",
        "f6" => "F6",
        "f7" => "F7",
        "f8" => "F8",
        "f9" => "F9",
        "f10" => "F10",
        "f11" => "F11",
        "f12" => "F12",
        _ => {
            let mut chars = token.chars();
            let ch = chars.next()?;
            if chars.next().is_some() {
                return None;
            }
            return normalize_char_key(ch);
        }
    };
    Some(named.to_string())
}

fn key_name_to_vk(key: &str) -> Option<u32> {
    if let Some(n) = key_to_function_index(key) {
        return Some(0x70 + (n - 1)); // VK_F1..=VK_F12
    }
    let vk = match key {
        "Space" => 0x20,
        "PageUp" => 0x21,
        "PageDown" => 0x22,
        "End" => 0x23,
        "Home" => 0x24,
        "Left" => 0x25,
        "Up" => 0x26,
        "Right" => 0x27,
        "Down" => 0x28,
        "Insert" => 0x2D,
        "Delete" => 0x2E,
        "Backspace" => 0x08,
        "Tab" => 0x09,
        "Enter" => 0x0D,
        ";" => 0xBA,  // VK_OEM_1
        "=" => 0xBB,  // VK_OEM_PLUS
        "," => 0xBC,  // VK_OEM_COMMA
        "-" => 0xBD,  // VK_OEM_MINUS
        "." => 0xBE,  // VK_OEM_PERIOD
        "/" => 0xBF,  // VK_OEM_2
        "`" => 0xC0,  // VK_OEM_3
        "[" => 0xDB,  // VK_OEM_4
        "\\" => 0xDC, // VK_OEM_5
        "]" => 0xDD,  // VK_OEM_6
        "'" => 0xDE,  // VK_OEM_7
        _ => {
            let mut chars = key.chars();
            let ch = chars.next()?;
            if chars.next().is_some() {
                return None;
            }
            if ch.is_ascii_uppercase() || ch.is_ascii_digit() {
                ch as u32
            } else {
                return None;
            }
        }
    };
    Some(vk)
}

/// 单个动作的应用内与全局双键位绑定
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ShortcutBinding {
    #[serde(default)]
    pub local: Option<String>,
    #[serde(default)]
    pub global: Option<String>,
}

fn default_true() -> bool {
    true
}

/// 持久化快捷键配置
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ShortcutSettings {
    /// 是否启用系统全局快捷键
    #[serde(default = "default_true")]
    pub global_enabled: bool,
    /// 是否响应键盘多媒体键 / Windows SMTC 媒体浮层
    #[serde(default = "default_true")]
    pub media_keys_enabled: bool,
    /// 各动作键位映射
    #[serde(default)]
    pub bindings: HashMap<ShortcutAction, ShortcutBinding>,
}

impl Default for ShortcutSettings {
    fn default() -> Self {
        let mut bindings = HashMap::with_capacity(ALL_SHORTCUT_ACTIONS.len());
        for &action in ALL_SHORTCUT_ACTIONS {
            bindings.insert(
                action,
                ShortcutBinding {
                    local: action.default_local().map(str::to_string),
                    global: action.default_global().map(str::to_string),
                },
            );
        }
        Self {
            global_enabled: true,
            media_keys_enabled: true,
            bindings,
        }
    }
}

impl ShortcutSettings {
    /// 补全缺省动作（尊重已存在项中用户显式清空的 None），并规范化组合键字符串
    pub fn normalize(&mut self) {
        for &action in ALL_SHORTCUT_ACTIONS {
            let entry = self
                .bindings
                .entry(action)
                .or_insert_with(|| ShortcutBinding {
                    local: action.default_local().map(str::to_string),
                    global: action.default_global().map(str::to_string),
                });

            if !action.supports_local() {
                entry.local = None;
            } else {
                entry.local = entry
                    .local
                    .as_deref()
                    .and_then(ShortcutCombo::parse)
                    .map(|c| c.format());
            }

            entry.global = entry
                .global
                .as_deref()
                .and_then(ShortcutCombo::parse)
                .filter(ShortcutCombo::is_valid_global)
                .map(|c| c.format());
        }
    }

    /// 读取指定动作与作用域的规范化组合键
    pub fn get(&self, action: ShortcutAction, scope: ShortcutScope) -> Option<&str> {
        let b = self.bindings.get(&action)?;
        match scope {
            ShortcutScope::Local => b.local.as_deref(),
            ShortcutScope::Global => b.global.as_deref(),
        }
    }

    /// 更新指定动作与作用域的绑定（传入 None 表示解绑）
    pub fn set(&mut self, action: ShortcutAction, scope: ShortcutScope, combo: Option<String>) {
        if scope == ShortcutScope::Local && !action.supports_local() {
            return;
        }
        let norm = combo
            .as_deref()
            .and_then(ShortcutCombo::parse)
            .filter(|c| scope == ShortcutScope::Local || c.is_valid_global())
            .map(|c| c.format());
        let entry = self.bindings.entry(action).or_default();
        match scope {
            ShortcutScope::Local => entry.local = norm,
            ShortcutScope::Global => entry.global = norm,
        }
    }

    /// 按归一化组合键匹配应用内动作
    pub fn find_local_action(&self, combo: &ShortcutCombo) -> Option<ShortcutAction> {
        let target = combo.format();
        ALL_SHORTCUT_ACTIONS.iter().copied().find(|&action| {
            action.supports_local()
                && self.get(action, ShortcutScope::Local) == Some(target.as_str())
        })
    }

    /// 检测指定作用域内存在重复绑定的动作集合
    pub fn find_duplicates(&self, scope: ShortcutScope) -> HashSet<ShortcutAction> {
        let mut by_combo: HashMap<&str, Vec<ShortcutAction>> = HashMap::new();
        for &action in ALL_SHORTCUT_ACTIONS {
            if scope == ShortcutScope::Local && !action.supports_local() {
                continue;
            }
            if let Some(combo) = self.get(action, scope) {
                by_combo.entry(combo).or_default().push(action);
            }
        }
        let mut dups = HashSet::new();
        for actions in by_combo.into_values() {
            if actions.len() > 1 {
                dups.extend(actions);
            }
        }
        dups
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_and_format_roundtrip_normalizes_order_and_case() {
        let c = ShortcutCombo::parse("alt+ctrl+shift+right").unwrap();
        assert_eq!(c.format(), "Ctrl+Alt+Shift+Right");
        assert!(c.is_valid_global());

        let f8 = ShortcutCombo::parse("f8").unwrap();
        assert_eq!(f8.format(), "F8");
        assert!(f8.is_valid_global());

        let bare = ShortcutCombo::parse("space").unwrap();
        assert_eq!(bare.format(), "Space");
        assert!(!bare.is_valid_global());
        assert!(ShortcutCombo::parse("Ctrl+Alt").is_none());
        assert!(ShortcutCombo::parse("Ctrl+A+B").is_none());
    }

    #[test]
    fn shift_punctuation_maps_back_to_base_key() {
        let combo = ShortcutCombo::from_iced_key(
            &Key::Character("?".into()),
            Modifiers::CTRL | Modifiers::SHIFT,
        )
        .unwrap();
        assert_eq!(combo.format(), "Ctrl+Shift+/");

        let num = ShortcutCombo::from_iced_key(
            &Key::Character("!".into()),
            Modifiers::ALT | Modifiers::SHIFT,
        )
        .unwrap();
        assert_eq!(num.format(), "Alt+Shift+1");

        let letter = ShortcutCombo::from_iced_key(
            &Key::Character("m".into()),
            Modifiers::CTRL | Modifiers::ALT,
        )
        .unwrap();
        assert_eq!(letter.format(), "Ctrl+Alt+M");

        assert!(
            ShortcutCombo::from_iced_key(&Key::Named(Named::Escape), Modifiers::empty()).is_none()
        );
        assert!(
            ShortcutCombo::from_iced_key(&Key::Named(Named::Control), Modifiers::CTRL).is_none()
        );
    }

    #[test]
    fn win32_hotkey_mapping_respects_repeat_and_vk_codes() {
        let play = ShortcutCombo::parse("Ctrl+Alt+Space").unwrap();
        let (mods, vk) = play.to_win32_hotkey(false).unwrap();
        assert_eq!(mods, 0x0002 | 0x0001 | 0x4000);
        assert_eq!(vk, 0x20);

        let vol = ShortcutCombo::parse("Ctrl+Alt+Up").unwrap();
        let (mods, vk) = vol.to_win32_hotkey(true).unwrap();
        assert_eq!(mods, 0x0002 | 0x0001);
        assert_eq!(vk, 0x26);

        let f12 = ShortcutCombo::parse("F12").unwrap();
        assert_eq!(f12.to_win32_hotkey(false).unwrap().1, 0x7B);

        let show = ShortcutCombo::parse("Ctrl+Alt+M").unwrap();
        assert_eq!(show.to_win32_hotkey(false).unwrap().1, b'M' as u32);
    }

    #[test]
    fn defaults_cover_all_actions_and_have_no_duplicates() {
        let s = ShortcutSettings::default();
        assert!(s.global_enabled);
        assert!(s.media_keys_enabled);
        assert_eq!(s.bindings.len(), ALL_SHORTCUT_ACTIONS.len());
        assert!(s.find_duplicates(ShortcutScope::Local).is_empty());
        assert!(s.find_duplicates(ShortcutScope::Global).is_empty());
        assert!(s
            .get(ShortcutAction::ShowHideWindow, ShortcutScope::Local)
            .is_none());
        assert_eq!(
            s.get(ShortcutAction::PlayPause, ShortcutScope::Global),
            Some("Ctrl+Alt+Space")
        );
    }

    #[test]
    fn normalize_fills_missing_actions_and_preserves_explicit_unbind() {
        let mut s = ShortcutSettings {
            global_enabled: true,
            media_keys_enabled: false,
            bindings: HashMap::new(),
        };
        // 显式清空 PlayPause 的全局键
        s.bindings.insert(
            ShortcutAction::PlayPause,
            ShortcutBinding {
                local: Some("space".to_string()),
                global: None,
            },
        );
        // 给 NextTrack 填入不合法的无修饰全局键，应被归一化清空
        s.bindings.insert(
            ShortcutAction::NextTrack,
            ShortcutBinding {
                local: Some("right".to_string()),
                global: Some("X".to_string()),
            },
        );
        s.normalize();
        assert_eq!(
            s.get(ShortcutAction::PlayPause, ShortcutScope::Local),
            Some("Space")
        );
        assert_eq!(
            s.get(ShortcutAction::PlayPause, ShortcutScope::Global),
            None
        );
        assert_eq!(
            s.get(ShortcutAction::NextTrack, ShortcutScope::Global),
            None
        );
        assert_eq!(
            s.get(ShortcutAction::PrevTrack, ShortcutScope::Global),
            Some("Ctrl+Alt+Left")
        );
        assert_eq!(
            s.get(ShortcutAction::ShowHideWindow, ShortcutScope::Global),
            Some("Ctrl+Alt+M")
        );
    }

    #[test]
    fn duplicate_detection_finds_colliding_bindings() {
        let mut s = ShortcutSettings::default();
        s.set(
            ShortcutAction::ToggleMute,
            ShortcutScope::Local,
            Some("L".to_string()),
        );
        let dups = s.find_duplicates(ShortcutScope::Local);
        assert!(dups.contains(&ShortcutAction::ToggleMute));
        assert!(dups.contains(&ShortcutAction::ToggleFavorite));
        assert_eq!(dups.len(), 2);
    }

    #[test]
    fn with_live_modifiers_prevents_bare_key_misdetection() {
        let bare =
            ShortcutCombo::from_iced_key(&Key::Character("m".into()), Modifiers::empty()).unwrap();
        assert_eq!(bare.format(), "M");

        let merged = bare.with_live_modifiers(true, true, false, false);
        assert_eq!(merged.format(), "Ctrl+Alt+M");

        let settings = ShortcutSettings::default();
        assert_eq!(settings.find_local_action(&merged), None);
    }
}
