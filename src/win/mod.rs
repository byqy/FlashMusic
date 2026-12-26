//! Windows 平台系统集成基础模块（COM 初始化、系统字体、深浅色注册表检测、Win11 圆角、原生取色器、托盘与任务栏）

pub mod desktop_lyrics;
pub mod hotkeys;
pub mod taskbar;
pub mod toast;
pub mod tray;

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock};
use tokio::sync::Notify;

static BG_WAKE_NOTIFY: OnceLock<Arc<Notify>> = OnceLock::new();
static SYSTEM_THEME_CHANGED: AtomicBool = AtomicBool::new(false);

/// 获取后台事件唤醒通知器（用于替代无条件 160ms 空转轮询，实现空闲 0% CPU）
pub fn background_wake_notifier() -> Arc<Notify> {
    BG_WAKE_NOTIFY
        .get_or_init(|| Arc::new(Notify::new()))
        .clone()
}

/// 唤醒 UI 订阅处理托盘/任务栏/桌面歌词/IPC/系统主题等异步事件（若订阅尚未初始化则预存 permit，绝不丢唤醒）
pub fn notify_background_wake() {
    BG_WAKE_NOTIFY
        .get_or_init(|| Arc::new(Notify::new()))
        .notify_one();
}

/// 标记系统深浅色主题或系统设置已变更并唤醒 UI
pub fn mark_system_theme_changed() {
    SYSTEM_THEME_CHANGED.store(true, Ordering::Release);
    notify_background_wake();
}

/// 消费一次系统主题变更标记
pub fn take_system_theme_changed() -> bool {
    SYSTEM_THEME_CHANGED.swap(false, Ordering::AcqRel)
}

/// 判断指定窗口当前是否可见、未最小化且处于系统前台
pub fn is_window_foreground_and_visible(hwnd: isize) -> bool {
    #[cfg(target_os = "windows")]
    {
        use windows::Win32::Foundation::HWND;
        use windows::Win32::UI::WindowsAndMessaging::{
            GetForegroundWindow, IsIconic, IsWindowVisible,
        };
        if hwnd == 0 {
            return false;
        }
        let h = HWND(hwnd as *mut core::ffi::c_void);
        unsafe {
            IsWindowVisible(h).as_bool() && !IsIconic(h).as_bool() && GetForegroundWindow() == h
        }
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = hwnd;
        false
    }
}

/// 读取当前物理按下的修饰键状态 `(ctrl, alt, shift, win)`，避免窗口新建/聚焦瞬间丢失修饰键
pub fn live_modifier_bits() -> (bool, bool, bool, bool) {
    #[cfg(target_os = "windows")]
    {
        use windows::Win32::UI::Input::KeyboardAndMouse::{
            GetAsyncKeyState, VK_CONTROL, VK_LWIN, VK_MENU, VK_RWIN, VK_SHIFT,
        };
        unsafe {
            let ctrl = GetAsyncKeyState(VK_CONTROL.0 as i32) < 0;
            let alt = GetAsyncKeyState(VK_MENU.0 as i32) < 0;
            let shift = GetAsyncKeyState(VK_SHIFT.0 as i32) < 0;
            let win =
                GetAsyncKeyState(VK_LWIN.0 as i32) < 0 || GetAsyncKeyState(VK_RWIN.0 as i32) < 0;
            (ctrl, alt, shift, win)
        }
    }
    #[cfg(not(target_os = "windows"))]
    {
        (false, false, false, false)
    }
}

/// 在主线程初始化 COM STA（供 ITaskbarList3 与 rfd 使用，全生命周期保持初始化）
pub fn init_com_sta() {
    #[cfg(target_os = "windows")]
    unsafe {
        use windows::Win32::System::Com::{CoInitializeEx, COINIT_APARTMENTTHREADED};
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
    }
}

/// 读取注册表 DWORD 值
#[cfg(target_os = "windows")]
fn read_hkcu_dword(subkey: &str, value_name: &str) -> Option<u32> {
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    use windows::core::PCWSTR;
    use windows::Win32::System::Registry::{RegGetValueW, HKEY_CURRENT_USER, RRF_RT_REG_DWORD};

    let subkey_w: Vec<u16> = OsStr::new(subkey).encode_wide().chain(Some(0)).collect();
    let val_w: Vec<u16> = OsStr::new(value_name)
        .encode_wide()
        .chain(Some(0))
        .collect();
    let mut data: u32 = 0;
    let mut size: u32 = std::mem::size_of::<u32>() as u32;
    let status = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            PCWSTR(subkey_w.as_ptr()),
            PCWSTR(val_w.as_ptr()),
            RRF_RT_REG_DWORD,
            None,
            Some(&mut data as *mut u32 as *mut core::ffi::c_void),
            Some(&mut size),
        )
    };
    if status.is_ok() {
        Some(data)
    } else {
        None
    }
}

/// 检测 Windows 系统当前是否处于深色应用主题（AppsUseLightTheme == 0）
pub fn system_uses_dark_theme() -> bool {
    #[cfg(target_os = "windows")]
    {
        match read_hkcu_dword(
            r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize",
            "AppsUseLightTheme",
        ) {
            Some(v) => v == 0,
            None => true,
        }
    }
    #[cfg(not(target_os = "windows"))]
    {
        true
    }
}

/// 检测 Windows 任务栏当前是否处于深色模式（SystemUsesLightTheme == 0）
pub fn system_taskbar_is_dark() -> bool {
    #[cfg(target_os = "windows")]
    {
        match read_hkcu_dword(
            r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize",
            "SystemUsesLightTheme",
        ) {
            Some(v) => v == 0,
            None => true,
        }
    }
    #[cfg(not(target_os = "windows"))]
    {
        true
    }
}

#[cfg(target_os = "windows")]
mod ime_hook {
    use std::sync::atomic::{AtomicBool, AtomicI32, AtomicIsize, AtomicU32, AtomicU64, Ordering};
    use std::sync::{Mutex, OnceLock};
    use std::time::{SystemTime, UNIX_EPOCH};
    use tokio::sync::mpsc::UnboundedSender;
    use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
    use windows::Win32::UI::HiDpi::GetDpiForWindow;
    use windows::Win32::UI::Input::Ime::{
        ImmAssociateContextEx, ImmGetCompositionStringW, ImmGetContext, ImmReleaseContext,
        ImmSetCandidateWindow, ImmSetCompositionWindow, CANDIDATEFORM, CFS_CANDIDATEPOS, CFS_POINT,
        COMPOSITIONFORM, GCS_RESULTSTR, HIMC, IACE_DEFAULT,
    };
    use windows::Win32::UI::Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass};
    use windows::Win32::UI::WindowsAndMessaging::{
        GetWindowRect, HTCAPTION, WM_CHAR, WM_IME_CHAR, WM_IME_COMPOSITION, WM_IME_ENDCOMPOSITION,
        WM_IME_STARTCOMPOSITION, WM_NCDESTROY, WM_NCHITTEST, WM_NCLBUTTONDBLCLK, WM_NCLBUTTONDOWN,
        WM_SETTINGCHANGE,
    };

    const IME_SUBCLASS_ID: usize = 0x464D_494D;
    const MAX_IME_RESULT_BYTES: i32 = 64 * 1024;
    pub const WINDOW_MODE_AUX: usize = 0;
    pub const WINDOW_MODE_MAIN: usize = 1;
    pub const WINDOW_MODE_STUDIO: usize = 2;

    static HOOKED_HWND: AtomicIsize = AtomicIsize::new(0);
    static IME_ACTIVE: AtomicBool = AtomicBool::new(false);
    static IME_COMPOSING: AtomicBool = AtomicBool::new(false);
    static LAST_GCS_MS: AtomicU64 = AtomicU64::new(0);
    static LAST_IME_END_MS: AtomicU64 = AtomicU64::new(0);
    static IME_CARET_LOGICAL_X: AtomicI32 = AtomicI32::new(400);
    static IME_CARET_LOGICAL_Y: AtomicI32 = AtomicI32::new(40);
    static IME_TX: OnceLock<Mutex<Option<UnboundedSender<String>>>> = OnceLock::new();
    /// 主窗口标题栏原生命中测试状态（供 WM_NCHITTEST -> HTCAPTION 避开搜索框与弹窗）
    static TITLEBAR_SEARCH_VISIBLE: AtomicBool = AtomicBool::new(true);
    static TITLEBAR_SEARCH_HALF_W: AtomicU32 = AtomicU32::new(100);
    static TITLEBAR_MODAL_OPEN: AtomicBool = AtomicBool::new(false);
    static TITLEBAR_PRESSED: AtomicBool = AtomicBool::new(false);

    unsafe fn apply_ime_window_pos(hwnd: HWND) {
        let himc = ImmGetContext(hwnd);
        if himc.is_invalid() {
            return;
        }
        let dpi = GetDpiForWindow(hwnd);
        let scale = if dpi > 0 { dpi as f32 / 96.0 } else { 1.0 };
        let px = (IME_CARET_LOGICAL_X.load(Ordering::Relaxed) as f32 * scale).round() as i32;
        let py = (IME_CARET_LOGICAL_Y.load(Ordering::Relaxed) as f32 * scale).round() as i32;
        let cf = COMPOSITIONFORM {
            dwStyle: CFS_POINT,
            ptCurrentPos: POINT { x: px, y: py },
            rcArea: RECT::default(),
        };
        let _ = ImmSetCompositionWindow(himc, &cf);
        let cand = CANDIDATEFORM {
            dwIndex: 0,
            dwStyle: CFS_CANDIDATEPOS,
            ptCurrentPos: POINT { x: px, y: py },
            rcArea: RECT::default(),
        };
        let _ = ImmSetCandidateWindow(himc, &cand);
        let _ = ImmReleaseContext(hwnd, himc);
    }

    pub fn update_ime_caret(logical_x: f32, logical_y: f32) {
        let nx = logical_x.round().max(0.0) as i32;
        let ny = logical_y.round().max(0.0) as i32;
        let old_x = IME_CARET_LOGICAL_X.swap(nx, Ordering::Relaxed);
        let old_y = IME_CARET_LOGICAL_Y.swap(ny, Ordering::Relaxed);
        if old_x != nx || old_y != ny {
            let hwnd_raw = HOOKED_HWND.load(Ordering::SeqCst);
            if hwnd_raw != 0 {
                unsafe {
                    apply_ime_window_pos(HWND(hwnd_raw as *mut core::ffi::c_void));
                }
            }
        }
    }

    pub fn update_titlebar_hit_state(search_visible: bool, search_width: f32, modal_open: bool) {
        TITLEBAR_SEARCH_VISIBLE.store(search_visible, Ordering::Relaxed);
        TITLEBAR_SEARCH_HALF_W.store((search_width * 0.5).ceil() as u32, Ordering::Relaxed);
        TITLEBAR_MODAL_OPEN.store(modal_open, Ordering::Relaxed);
    }

    pub fn take_titlebar_pressed() -> bool {
        TITLEBAR_PRESSED.swap(false, Ordering::AcqRel)
    }

    fn now_ms() -> u64 {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_millis() as u64)
            .unwrap_or(0)
    }

    fn send_committed(text: String) {
        if text.is_empty() {
            return;
        }
        if let Some(cell) = IME_TX.get() {
            if let Ok(g) = cell.lock() {
                if let Some(tx) = g.as_ref() {
                    let _ = tx.send(text);
                }
            }
        }
    }

    pub fn set_sender(tx: UnboundedSender<String>) {
        let cell = IME_TX.get_or_init(|| Mutex::new(None));
        if let Ok(mut g) = cell.lock() {
            *g = Some(tx);
        }
    }

    pub fn install(hwnd_raw: isize, mode: usize) {
        if hwnd_raw == 0 {
            return;
        }
        unsafe {
            let hwnd = HWND(hwnd_raw as *mut core::ffi::c_void);
            if mode == WINDOW_MODE_MAIN {
                // 主窗默认解绑 IME 上下文，避免无输入框聚焦时单字母快捷键被中文输入法拦截；
                // 输入框聚焦时由 set_active(true) 动态恢复。
                let _ = ImmAssociateContextEx(hwnd, HIMC::default(), 0);
                HOOKED_HWND.store(hwnd_raw, Ordering::SeqCst);
                IME_ACTIVE.store(false, Ordering::SeqCst);
            } else {
                let _ = ImmAssociateContextEx(hwnd, HIMC::default(), IACE_DEFAULT);
            }
            let _ = SetWindowSubclass(hwnd, Some(ime_subclass_proc), IME_SUBCLASS_ID, mode);
        }
    }

    pub fn set_active(enabled: bool) {
        let prev = IME_ACTIVE.swap(enabled, Ordering::SeqCst);
        if prev == enabled {
            return;
        }
        let hwnd_raw = HOOKED_HWND.load(Ordering::SeqCst);
        if hwnd_raw == 0 {
            IME_ACTIVE.store(false, Ordering::SeqCst);
            return;
        }
        unsafe {
            let hwnd = HWND(hwnd_raw as *mut core::ffi::c_void);
            if enabled {
                let _ = ImmAssociateContextEx(hwnd, HIMC::default(), IACE_DEFAULT);
                apply_ime_window_pos(hwnd);
            } else {
                IME_COMPOSING.store(false, Ordering::SeqCst);
                let _ = ImmAssociateContextEx(hwnd, HIMC::default(), 0);
            }
        }
    }

    unsafe extern "system" fn ime_subclass_proc(
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
        _uid: usize,
        ref_data: usize,
    ) -> LRESULT {
        let mode = ref_data;
        let is_main = mode == WINDOW_MODE_MAIN;
        let is_studio = mode == WINDOW_MODE_STUDIO;
        let res = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            if is_main && msg == WM_NCHITTEST && !TITLEBAR_MODAL_OPEN.load(Ordering::Relaxed) {
                let mut rect = RECT::default();
                if GetWindowRect(hwnd, &mut rect).is_ok() {
                    let dpi = GetDpiForWindow(hwnd);
                    let scale = if dpi > 0 { dpi as f32 / 96.0 } else { 1.0 };
                    let sx = (lparam.0 & 0xFFFF) as i16 as i32;
                    let sy = ((lparam.0 >> 16) & 0xFFFF) as i16 as i32;
                    let lx = (sx - rect.left) as f32 / scale;
                    let ly = (sy - rect.top) as f32 / scale;
                    let win_w = (rect.right - rect.left) as f32 / scale;
                    // 标题栏空白区（避开顶部 4px 边缘缩放、右侧 168px 按钮区与居中搜索框）返回 HTCAPTION：
                    // 由 Windows DWM 原生接管鼠标/触摸拖动、双击最大化/还原与 Win11 贴靠
                    if (4.0..=40.0).contains(&ly) && lx >= 4.0 && lx < (win_w - 168.0).max(0.0) {
                        let search_vis = TITLEBAR_SEARCH_VISIBLE.load(Ordering::Relaxed);
                        let half_w = TITLEBAR_SEARCH_HALF_W.load(Ordering::Relaxed) as f32 + 8.0;
                        let in_search = search_vis && (lx - win_w * 0.5).abs() <= half_w;
                        if !in_search {
                            return Some(LRESULT(HTCAPTION as isize));
                        }
                    }
                }
            } else if is_studio && msg == WM_NCHITTEST {
                let mut rect = RECT::default();
                if GetWindowRect(hwnd, &mut rect).is_ok() {
                    let dpi = GetDpiForWindow(hwnd);
                    let scale = if dpi > 0 { dpi as f32 / 96.0 } else { 1.0 };
                    let sx = (lparam.0 & 0xFFFF) as i16 as i32;
                    let sy = ((lparam.0 >> 16) & 0xFFFF) as i16 as i32;
                    let lx = (sx - rect.left) as f32 / scale;
                    let ly = (sy - rect.top) as f32 / scale;
                    let win_w = (rect.right - rect.left) as f32 / scale;
                    let win_h = (rect.bottom - rect.top) as f32 / scale;
                    if let Some(hit) = super::studio_nchittest(lx, ly, win_w, win_h) {
                        return Some(LRESULT(hit as isize));
                    }
                }
            } else if is_studio && msg == WM_NCLBUTTONDBLCLK && wparam.0 == HTCAPTION as usize {
                // 浮窗双击标题栏不触发系统最大化
                return Some(LRESULT(0));
            } else if is_main && msg == WM_NCLBUTTONDOWN && wparam.0 == HTCAPTION as usize {
                TITLEBAR_PRESSED.store(true, Ordering::Release);
                super::notify_background_wake();
            } else if is_main && msg == WM_SETTINGCHANGE {
                super::mark_system_theme_changed();
            } else if msg == WM_IME_STARTCOMPOSITION {
                IME_COMPOSING.store(true, Ordering::SeqCst);
                apply_ime_window_pos(hwnd);
            } else if msg == WM_IME_COMPOSITION {
                apply_ime_window_pos(hwnd);
                if (lparam.0 as u32 & GCS_RESULTSTR.0) != 0 {
                    let himc = ImmGetContext(hwnd);
                    if !himc.is_invalid() {
                        let byte_len = ImmGetCompositionStringW(himc, GCS_RESULTSTR, None, 0);
                        if byte_len > 0 && byte_len <= MAX_IME_RESULT_BYTES {
                            // 向上取整分配 u16 容量，防止奇数 byte_len 造成 1 字节堆越界写
                            let u16_len = (byte_len as usize).div_ceil(2);
                            let mut buf = vec![0u16; u16_len];
                            let buf_bytes = (buf.len() * std::mem::size_of::<u16>()) as u32;
                            let copied = ImmGetCompositionStringW(
                                himc,
                                GCS_RESULTSTR,
                                Some(buf.as_mut_ptr() as *mut core::ffi::c_void),
                                buf_bytes,
                            );
                            if copied > 0 {
                                let actual_u16 = (copied as usize / 2).min(buf.len());
                                let text = String::from_utf16_lossy(&buf[..actual_u16]);
                                if !text.is_empty() {
                                    LAST_GCS_MS.store(now_ms(), Ordering::SeqCst);
                                    send_committed(text);
                                }
                            }
                        }
                        let _ = ImmReleaseContext(hwnd, himc);
                    }
                }
            } else if msg == WM_IME_ENDCOMPOSITION {
                IME_COMPOSING.store(false, Ordering::SeqCst);
                LAST_IME_END_MS.store(now_ms(), Ordering::SeqCst);
            } else if msg == WM_IME_CHAR || msg == WM_CHAR {
                // 微软拼音等 TSF 输入法按回车直接上屏英文串时，会在组合态中或紧随
                // WM_IME_ENDCOMPOSITION 注入无配对 WM_CHAR/WM_IME_CHAR；winit 会丢弃此类字符，此处补捕获
                let scan_code = ((lparam.0 as u32) >> 16) & 0xFF;
                let now = now_ms();
                let composing = IME_COMPOSING.load(Ordering::SeqCst);
                let near_ime_end =
                    now.saturating_sub(LAST_IME_END_MS.load(Ordering::SeqCst)) <= 100;
                let is_ime_injected =
                    msg == WM_IME_CHAR || composing || scan_code == 0 || near_ime_end;
                if is_ime_injected {
                    let just_gcs = now.saturating_sub(LAST_GCS_MS.load(Ordering::SeqCst)) <= 30;
                    if !just_gcs {
                        if let Some(ch) = char::from_u32(wparam.0 as u32) {
                            if !ch.is_control() {
                                send_committed(ch.to_string());
                                return Some(LRESULT(0));
                            }
                        }
                    }
                }
            } else if msg == WM_NCDESTROY {
                if is_main
                    && HOOKED_HWND
                        .compare_exchange(hwnd.0 as isize, 0, Ordering::SeqCst, Ordering::SeqCst)
                        .is_ok()
                {
                    IME_ACTIVE.store(false, Ordering::SeqCst);
                    IME_COMPOSING.store(false, Ordering::SeqCst);
                }
                let _ = RemoveWindowSubclass(hwnd, Some(ime_subclass_proc), IME_SUBCLASS_ID);
            }
            None
        }));
        if let Ok(Some(ret)) = res {
            return ret;
        }
        DefSubclassProc(hwnd, msg, wparam, lparam)
    }
}

/// 同步当前活动输入框光标位置到 Win32 IME（让候选框精准贴在光标下方）
pub fn set_ime_caret_pos(logical_x: f32, logical_y: f32) {
    #[cfg(target_os = "windows")]
    ime_hook::update_ime_caret(logical_x, logical_y);
    #[cfg(not(target_os = "windows"))]
    let _ = (logical_x, logical_y);
}

/// 同步标题栏搜索框与弹窗状态到原生 WM_NCHITTEST 钩子
pub fn sync_titlebar_hit_state(search_visible: bool, search_width: f32, modal_open: bool) {
    #[cfg(target_os = "windows")]
    ime_hook::update_titlebar_hit_state(search_visible, search_width, modal_open);
    #[cfg(not(target_os = "windows"))]
    let _ = (search_visible, search_width, modal_open);
}

/// 读取并清除一次原生标题栏按下标记（用于收起空搜索框）
pub fn take_titlebar_pressed() -> bool {
    #[cfg(target_os = "windows")]
    {
        ime_hook::take_titlebar_pressed()
    }
    #[cfg(not(target_os = "windows"))]
    {
        false
    }
}

/// 注册 IME 上屏文本接收通道（供 Iced 实时接收中文/日文/韩文输入法上屏结果）
pub fn register_ime_sender(tx: tokio::sync::mpsc::UnboundedSender<String>) {
    #[cfg(target_os = "windows")]
    ime_hook::set_sender(tx);
    #[cfg(not(target_os = "windows"))]
    let _ = tx;
}

/// 自定义外观浮窗的原生 WM_NCHITTEST 命中判定（逻辑像素）：
/// 标题栏空白区返回 HTCAPTION 供 DWM 原生接管鼠标/触摸拖动；外缘 5px（四角 10px）返回缩放命中码；关闭按钮内区保持客户区
pub fn studio_nchittest(lx: f32, ly: f32, win_w: f32, win_h: f32) -> Option<u32> {
    const HTCAPTION: u32 = 2;
    const HTLEFT: u32 = 10;
    const HTRIGHT: u32 = 11;
    const HTTOP: u32 = 12;
    const HTTOPLEFT: u32 = 13;
    const HTTOPRIGHT: u32 = 14;
    const HTBOTTOM: u32 = 15;
    const HTBOTTOMLEFT: u32 = 16;
    const HTBOTTOMRIGHT: u32 = 17;

    let edge = 5.0;
    let corner = 10.0;
    let header_h = 38.0;
    let close_w = 44.0;

    let on_left = lx >= 0.0 && lx < edge;
    let on_right = lx <= win_w && lx > win_w - edge;
    let on_top = ly >= 0.0 && ly < edge;
    let on_bottom = ly <= win_h && ly > win_h - edge;

    if lx >= 0.0 && lx < corner && ly >= 0.0 && ly < corner && (on_left || on_top) {
        return Some(HTTOPLEFT);
    }
    if lx <= win_w && lx > win_w - corner && ly >= 0.0 && ly < corner && (on_right || on_top) {
        return Some(HTTOPRIGHT);
    }
    if lx >= 0.0 && lx < corner && ly <= win_h && ly > win_h - corner && (on_left || on_bottom) {
        return Some(HTBOTTOMLEFT);
    }
    if lx <= win_w
        && lx > win_w - corner
        && ly <= win_h
        && ly > win_h - corner
        && (on_right || on_bottom)
    {
        return Some(HTBOTTOMRIGHT);
    }
    if on_left {
        return Some(HTLEFT);
    }
    if on_right {
        return Some(HTRIGHT);
    }
    if on_top {
        return Some(HTTOP);
    }
    if on_bottom {
        return Some(HTBOTTOM);
    }
    if (edge..=header_h).contains(&ly) && lx >= edge && lx < (win_w - close_w).max(0.0) {
        return Some(HTCAPTION);
    }
    None
}

/// 为主窗口挂接 WM_IME_COMPOSITION / WM_NCHITTEST / WM_SETTINGCHANGE 子类化（默认解绑 IME）
pub fn enable_window_ime(hwnd_raw: isize) {
    #[cfg(target_os = "windows")]
    ime_hook::install(hwnd_raw, ime_hook::WINDOW_MODE_MAIN);
    #[cfg(not(target_os = "windows"))]
    let _ = hwnd_raw;
}

/// 按需动态启用/禁用主窗口 IME 上下文（无输入框聚焦或录制快捷键时解绑，让单字母快捷键穿透）
pub fn set_window_ime_active(enabled: bool) {
    #[cfg(target_os = "windows")]
    ime_hook::set_active(enabled);
    #[cfg(not(target_os = "windows"))]
    let _ = enabled;
}

/// 为迷你小窗挂接 IME 上屏捕获（不启用主窗口标题栏 HTCAPTION 命中测试）
pub fn enable_mini_window_ime(hwnd_raw: isize) {
    #[cfg(target_os = "windows")]
    ime_hook::install(hwnd_raw, ime_hook::WINDOW_MODE_AUX);
    #[cfg(not(target_os = "windows"))]
    let _ = hwnd_raw;
}

/// 为自定义外观浮窗挂接 IME 上屏捕获与原生 HTCAPTION / 边缘缩放命中测试（适配触摸屏拖动）
pub fn enable_studio_window_ime(hwnd_raw: isize) {
    #[cfg(target_os = "windows")]
    ime_hook::install(hwnd_raw, ime_hook::WINDOW_MODE_STUDIO);
    #[cfg(not(target_os = "windows"))]
    let _ = hwnd_raw;
}

/// 将指定窗口可靠唤起并切换至前台（绕开托盘异步事件导致的前台锁，恢复最小化并置顶 Z 序）
pub fn force_window_foreground(hwnd_raw: isize) {
    #[cfg(target_os = "windows")]
    unsafe {
        use windows::Win32::Foundation::HWND;
        use windows::Win32::System::Threading::{AttachThreadInput, GetCurrentThreadId};
        use windows::Win32::UI::WindowsAndMessaging::{
            BringWindowToTop, GetForegroundWindow, GetWindowThreadProcessId, IsIconic,
            SetForegroundWindow, SetWindowPos, ShowWindow, HWND_NOTOPMOST, HWND_TOPMOST,
            SWP_NOMOVE, SWP_NOSIZE, SWP_SHOWWINDOW, SW_RESTORE, SW_SHOW,
        };

        if hwnd_raw == 0 {
            return;
        }
        let hwnd = HWND(hwnd_raw as *mut core::ffi::c_void);
        if IsIconic(hwnd).as_bool() {
            let _ = ShowWindow(hwnd, SW_RESTORE);
        } else {
            let _ = ShowWindow(hwnd, SW_SHOW);
        }

        let fg = GetForegroundWindow();
        let cur_tid = GetCurrentThreadId();
        let fg_tid = if !fg.is_invalid() {
            GetWindowThreadProcessId(fg, None)
        } else {
            0
        };
        let attached =
            fg_tid != 0 && fg_tid != cur_tid && AttachThreadInput(cur_tid, fg_tid, true).as_bool();

        let _ = BringWindowToTop(hwnd);
        let ok = SetForegroundWindow(hwnd).as_bool();

        if attached {
            let _ = AttachThreadInput(cur_tid, fg_tid, false);
        }

        if !ok {
            // 兜底 Z 序置顶再取消置顶，确保窗口一定浮到当前所有普通窗口之上
            let _ = SetWindowPos(
                hwnd,
                Some(HWND_TOPMOST),
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_SHOWWINDOW,
            );
            let _ = SetWindowPos(
                hwnd,
                Some(HWND_NOTOPMOST),
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_SHOWWINDOW,
            );
            let _ = SetForegroundWindow(hwnd);
        }
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = hwnd_raw;
    }
}

/// 获取当前物理屏幕指针/触摸绝对坐标（与窗口移动完全解耦，避免拖动反馈漂移）
pub fn get_cursor_screen_pos() -> Option<(i32, i32)> {
    #[cfg(target_os = "windows")]
    unsafe {
        use windows::Win32::Foundation::POINT;
        use windows::Win32::UI::WindowsAndMessaging::GetCursorPos;
        let mut pt = POINT::default();
        if GetCursorPos(&mut pt).is_ok() {
            return Some((pt.x, pt.y));
        }
        None
    }
    #[cfg(not(target_os = "windows"))]
    {
        None
    }
}

/// Win32 同步采样的主窗口尺寸与显示状态快照
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NativeWindowSnapshot {
    pub is_minimized: bool,
    pub is_maximized: bool,
    /// 仅当窗口处于非最小化且非最大化态时，返回 GetClientRect / (GetDpiForWindow / 96.0) 的逻辑像素尺寸
    pub normal_logical_size: Option<(u32, u32)>,
}

/// 根据客户区物理像素宽高与 DPI 计算逻辑像素尺寸（供测试与 Win32 采样复用）
pub(crate) fn compute_logical_size(phys_w: i32, phys_h: i32, dpi: u32) -> Option<(u32, u32)> {
    if phys_w <= 0 || phys_h <= 0 {
        return None;
    }
    let scale = if dpi > 0 { dpi as f64 / 96.0 } else { 1.0 };
    Some((
        (phys_w as f64 / scale).round() as u32,
        (phys_h as f64 / scale).round() as u32,
    ))
}

/// 同步查询主窗口最小化/最大化状态与普通态客户区逻辑像素尺寸
pub fn query_window_snapshot(hwnd_raw: isize) -> Option<NativeWindowSnapshot> {
    #[cfg(target_os = "windows")]
    unsafe {
        use windows::Win32::Foundation::{HWND, RECT};
        use windows::Win32::UI::HiDpi::GetDpiForWindow;
        use windows::Win32::UI::WindowsAndMessaging::{
            GetClientRect, IsIconic, IsWindow, IsZoomed,
        };

        if hwnd_raw == 0 {
            return None;
        }
        let hwnd = HWND(hwnd_raw as *mut core::ffi::c_void);
        if !IsWindow(Some(hwnd)).as_bool() {
            return None;
        }
        let is_minimized = IsIconic(hwnd).as_bool();
        let is_maximized = IsZoomed(hwnd).as_bool();
        let normal_logical_size = if !is_minimized && !is_maximized {
            let mut rect = RECT::default();
            if GetClientRect(hwnd, &mut rect).is_ok() {
                let dpi = GetDpiForWindow(hwnd);
                compute_logical_size(rect.right - rect.left, rect.bottom - rect.top, dpi)
            } else {
                None
            }
        } else {
            None
        };
        Some(NativeWindowSnapshot {
            is_minimized,
            is_maximized,
            normal_logical_size,
        })
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = hwnd_raw;
        None
    }
}

/// 获取窗口当前物理屏幕左上角坐标及 DPI 缩放比例（供触摸拖动标题栏使用）
pub fn get_window_pos_and_scale(hwnd_raw: isize) -> Option<(i32, i32, f32)> {
    #[cfg(target_os = "windows")]
    unsafe {
        use windows::Win32::Foundation::{HWND, RECT};
        use windows::Win32::UI::HiDpi::GetDpiForWindow;
        use windows::Win32::UI::WindowsAndMessaging::GetWindowRect;
        let hwnd = HWND(hwnd_raw as *mut core::ffi::c_void);
        let mut rect = RECT::default();
        if GetWindowRect(hwnd, &mut rect).is_ok() {
            let dpi = GetDpiForWindow(hwnd);
            let scale = if dpi > 0 { dpi as f32 / 96.0 } else { 1.0 };
            return Some((rect.left, rect.top, scale));
        }
        None
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = hwnd_raw;
        None
    }
}

/// 获取窗口当前物理屏幕外框矩形 `(left, top, right, bottom)` 及 DPI 缩放比例
pub fn get_window_rect_and_scale(hwnd_raw: isize) -> Option<(i32, i32, i32, i32, f32)> {
    #[cfg(target_os = "windows")]
    unsafe {
        use windows::Win32::Foundation::{HWND, RECT};
        use windows::Win32::UI::HiDpi::GetDpiForWindow;
        use windows::Win32::UI::WindowsAndMessaging::{GetWindowRect, IsWindow};
        if hwnd_raw == 0 {
            return None;
        }
        let hwnd = HWND(hwnd_raw as *mut core::ffi::c_void);
        if !IsWindow(Some(hwnd)).as_bool() {
            return None;
        }
        let mut rect = RECT::default();
        if GetWindowRect(hwnd, &mut rect).is_ok() {
            let dpi = GetDpiForWindow(hwnd);
            let scale = if dpi > 0 { dpi as f32 / 96.0 } else { 1.0 };
            return Some((rect.left, rect.top, rect.right, rect.bottom, scale));
        }
        None
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = hwnd_raw;
        None
    }
}

/// 将指定窗口的 owner 设为另一个窗口（保证辅助调色板始终浮于外观窗上方且不挡主窗）
pub fn set_window_owner(hwnd_raw: isize, owner_hwnd_raw: isize) {
    #[cfg(target_os = "windows")]
    unsafe {
        use windows::Win32::Foundation::HWND;
        use windows::Win32::UI::WindowsAndMessaging::{
            IsWindow, SetWindowLongPtrW, GWLP_HWNDPARENT,
        };
        if hwnd_raw == 0 || owner_hwnd_raw == 0 {
            return;
        }
        let hwnd = HWND(hwnd_raw as *mut core::ffi::c_void);
        let owner = HWND(owner_hwnd_raw as *mut core::ffi::c_void);
        if !IsWindow(Some(hwnd)).as_bool() || !IsWindow(Some(owner)).as_bool() {
            return;
        }
        SetWindowLongPtrW(hwnd, GWLP_HWNDPARENT, owner_hwnd_raw);
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = (hwnd_raw, owner_hwnd_raw);
    }
}

/// 计算外置调色板窗口的物理屏幕左上角坐标（优先放在外观窗右侧，右侧放不下则自动切到左侧，并夹紧在工作区内）
pub fn compute_picker_window_pos(
    studio_rect: (i32, i32, i32, i32),
    picker_w: i32,
    picker_h: i32,
    gap: i32,
    work: tray::WorkArea,
    anchor_y: Option<i32>,
) -> (i32, i32) {
    let (sl, st, sr, sb) = studio_rect;
    let right_x = sr + gap;
    let left_x = sl - gap - picker_w;

    let min_x = work.left;
    let max_x = (work.right - picker_w).max(min_x);
    let x = if right_x + picker_w <= work.right {
        right_x
    } else if left_x >= work.left {
        left_x
    } else if work.right - sr >= sl - work.left {
        right_x.clamp(min_x, max_x)
    } else {
        left_x.clamp(min_x, max_x)
    };

    let min_y = work.top;
    let max_y = (work.bottom - picker_h).max(min_y);
    let preferred_y = anchor_y
        .map(|cy| cy - picker_h / 2)
        .unwrap_or_else(|| st + ((sb - st) - picker_h) / 2);
    let y = preferred_y.clamp(min_y, max_y);
    (x, y)
}

/// 将窗口移动到指定物理屏幕坐标（保持尺寸与 Z 序不变）
pub fn move_window_pos(hwnd_raw: isize, x: i32, y: i32) {
    #[cfg(target_os = "windows")]
    unsafe {
        use windows::Win32::Foundation::HWND;
        use windows::Win32::UI::WindowsAndMessaging::{
            SetWindowPos, SWP_NOACTIVATE, SWP_NOSIZE, SWP_NOZORDER,
        };
        let hwnd = HWND(hwnd_raw as *mut core::ffi::c_void);
        let _ = SetWindowPos(
            hwnd,
            None,
            x,
            y,
            0,
            0,
            SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
        );
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = (hwnd_raw, x, y);
    }
}

/// 主窗与自定义外观窗并排排布的物理屏幕坐标与尺寸
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SideBySideLayout {
    pub main_x: i32,
    pub main_y: i32,
    pub main_w: i32,
    pub main_h: i32,
    pub studio_x: i32,
    pub studio_y: i32,
    pub studio_w: i32,
    pub studio_h: i32,
}

/// 在工作区内计算「主窗在左、自定义外观窗在右、顶部对齐」的并排布局
#[allow(clippy::too_many_arguments)]
pub fn compute_side_by_side_layout(
    main_pref_w: i32,
    main_pref_h: i32,
    main_min_w: i32,
    main_min_h: i32,
    studio_pref_w: i32,
    studio_pref_h: i32,
    studio_min_w: i32,
    studio_min_h: i32,
    gap: i32,
    work: tray::WorkArea,
) -> SideBySideLayout {
    let work_w = (work.right - work.left).max(1);
    let work_h = (work.bottom - work.top).max(1);
    let gap = gap.max(0);

    let main_min_w = main_min_w.max(1).min(work_w);
    let main_min_h = main_min_h.max(1).min(work_h);
    let studio_min_w = studio_min_w.max(1).min(work_w);
    let studio_min_h = studio_min_h.max(1).min(work_h);

    let main_h = main_pref_h.max(main_min_h).min(work_h);
    let studio_h = studio_pref_h.max(studio_min_h).min(work_h);
    let pair_h = main_h.max(studio_h);
    let top_y = work.top + ((work_h - pair_h) / 2).max(0);

    let (main_x, main_w, studio_x, studio_w) = if main_pref_w
        .saturating_add(gap)
        .saturating_add(studio_pref_w)
        <= work_w
    {
        let mw = main_pref_w.max(main_min_w);
        let sw = studio_pref_w.max(studio_min_w);
        let total_w = mw.saturating_add(gap).saturating_add(sw);
        let mx = work.left + ((work_w - total_w) / 2).max(0);
        (mx, mw, mx + mw + gap, sw)
    } else if main_min_w.saturating_add(gap).saturating_add(studio_pref_w) <= work_w {
        let sw = studio_pref_w.max(studio_min_w);
        let mw = (work_w - gap - sw).max(main_min_w);
        let total_w = mw + gap + sw;
        let mx = work.left + ((work_w - total_w) / 2).max(0);
        (mx, mw, mx + mw + gap, sw)
    } else if main_min_w.saturating_add(gap).saturating_add(studio_min_w) <= work_w {
        let mw = main_min_w;
        let sw = (work_w - gap - mw).max(studio_min_w);
        let total_w = mw + gap + sw;
        let mx = work.left + ((work_w - total_w) / 2).max(0);
        (mx, mw, mx + mw + gap, sw)
    } else {
        let mw = main_min_w;
        let sw = studio_min_w;
        let sx = (work.right - sw).max(work.left);
        (work.left, mw, sx, sw)
    };

    SideBySideLayout {
        main_x,
        main_y: top_y,
        main_w,
        main_h,
        studio_x,
        studio_y: top_y,
        studio_w,
        studio_h,
    }
}

/// 主窗口进入调色模式前的原生位置、尺寸与最大化状态备份
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WindowPlacementBackup {
    pub screen_rect: (i32, i32, i32, i32),
    pub normal_rect: Option<(i32, i32, i32, i32)>,
    pub is_maximized: bool,
}

/// 备份窗口当前的原生位置与最大化状态
pub fn backup_window_placement(hwnd_raw: isize) -> Option<WindowPlacementBackup> {
    #[cfg(target_os = "windows")]
    unsafe {
        use windows::Win32::Foundation::{HWND, RECT};
        use windows::Win32::UI::WindowsAndMessaging::{
            GetWindowPlacement, GetWindowRect, IsWindow, IsZoomed, WINDOWPLACEMENT,
        };
        if hwnd_raw == 0 {
            return None;
        }
        let hwnd = HWND(hwnd_raw as *mut core::ffi::c_void);
        if !IsWindow(Some(hwnd)).as_bool() {
            return None;
        }
        let mut rect = RECT::default();
        if GetWindowRect(hwnd, &mut rect).is_err() {
            return None;
        }
        let is_maximized = IsZoomed(hwnd).as_bool();
        let mut wp = WINDOWPLACEMENT {
            length: std::mem::size_of::<WINDOWPLACEMENT>() as u32,
            ..Default::default()
        };
        let normal_rect = if GetWindowPlacement(hwnd, &mut wp).is_ok() {
            let r = wp.rcNormalPosition;
            Some((r.left, r.top, r.right, r.bottom))
        } else {
            None
        };
        Some(WindowPlacementBackup {
            screen_rect: (rect.left, rect.top, rect.right, rect.bottom),
            normal_rect,
            is_maximized,
        })
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = hwnd_raw;
        None
    }
}

/// 设置窗口物理屏幕位置与尺寸（不改变 Z 序与激活焦点）
pub fn set_window_rect(hwnd_raw: isize, x: i32, y: i32, w: i32, h: i32) {
    #[cfg(target_os = "windows")]
    unsafe {
        use windows::Win32::Foundation::HWND;
        use windows::Win32::UI::WindowsAndMessaging::{
            IsWindow, SetWindowPos, SWP_NOACTIVATE, SWP_NOZORDER,
        };
        if hwnd_raw == 0 {
            return;
        }
        let hwnd = HWND(hwnd_raw as *mut core::ffi::c_void);
        if !IsWindow(Some(hwnd)).as_bool() {
            return;
        }
        let _ = SetWindowPos(
            hwnd,
            None,
            x,
            y,
            w.max(1),
            h.max(1),
            SWP_NOZORDER | SWP_NOACTIVATE,
        );
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = (hwnd_raw, x, y, w, h);
    }
}

/// 若窗口当前处于最大化状态先还原，再将其移动并缩放至指定物理矩形
pub fn set_window_normal_rect(hwnd_raw: isize, x: i32, y: i32, w: i32, h: i32) {
    #[cfg(target_os = "windows")]
    unsafe {
        use windows::Win32::Foundation::HWND;
        use windows::Win32::UI::WindowsAndMessaging::{
            IsWindow, IsZoomed, SetWindowPos, ShowWindow, SWP_NOACTIVATE, SWP_NOZORDER, SW_RESTORE,
        };
        if hwnd_raw == 0 {
            return;
        }
        let hwnd = HWND(hwnd_raw as *mut core::ffi::c_void);
        if !IsWindow(Some(hwnd)).as_bool() {
            return;
        }
        if IsZoomed(hwnd).as_bool() {
            let _ = ShowWindow(hwnd, SW_RESTORE);
        }
        let _ = SetWindowPos(
            hwnd,
            None,
            x,
            y,
            w.max(1),
            h.max(1),
            SWP_NOZORDER | SWP_NOACTIVATE,
        );
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = (hwnd_raw, x, y, w, h);
    }
}

/// 恢复窗口备份的原生位置与最大化状态（若已最小化则保持最小化不强行弹出）
pub fn restore_window_placement(hwnd_raw: isize, backup: WindowPlacementBackup) {
    #[cfg(target_os = "windows")]
    unsafe {
        use windows::Win32::Foundation::{HWND, RECT};
        use windows::Win32::UI::WindowsAndMessaging::{
            GetWindowPlacement, IsIconic, IsWindow, IsZoomed, SetWindowPlacement, SetWindowPos,
            ShowWindow, SWP_NOACTIVATE, SWP_NOZORDER, SW_RESTORE, SW_SHOWMAXIMIZED,
            WINDOWPLACEMENT,
        };
        if hwnd_raw == 0 {
            return;
        }
        let hwnd = HWND(hwnd_raw as *mut core::ffi::c_void);
        if !IsWindow(Some(hwnd)).as_bool() || IsIconic(hwnd).as_bool() {
            return;
        }
        if backup.is_maximized {
            let mut wp = WINDOWPLACEMENT {
                length: std::mem::size_of::<WINDOWPLACEMENT>() as u32,
                ..Default::default()
            };
            if GetWindowPlacement(hwnd, &mut wp).is_ok() {
                if let Some((nl, nt, nr, nb)) = backup.normal_rect {
                    wp.rcNormalPosition = RECT {
                        left: nl,
                        top: nt,
                        right: nr,
                        bottom: nb,
                    };
                }
                wp.showCmd = SW_SHOWMAXIMIZED.0 as u32;
                let _ = SetWindowPlacement(hwnd, &wp);
            } else {
                let _ = ShowWindow(hwnd, SW_SHOWMAXIMIZED);
            }
        } else {
            if IsZoomed(hwnd).as_bool() {
                let _ = ShowWindow(hwnd, SW_RESTORE);
            }
            let (l, t, r, b) = backup.screen_rect;
            let _ = SetWindowPos(
                hwnd,
                None,
                l,
                t,
                (r - l).max(1),
                (b - t).max(1),
                SWP_NOZORDER | SWP_NOACTIVATE,
            );
        }
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = (hwnd_raw, backup);
    }
}

/// 为无边框窗口启用 Windows 11 系统圆角（Win10 上自动静默忽略）
pub fn apply_win11_rounded_corners(hwnd_raw: isize) {
    #[cfg(target_os = "windows")]
    unsafe {
        use windows::Win32::Foundation::HWND;
        use windows::Win32::Graphics::Dwm::{
            DwmSetWindowAttribute, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND,
        };
        let hwnd = HWND(hwnd_raw as *mut core::ffi::c_void);
        let pref = DWMWCP_ROUND;
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_WINDOW_CORNER_PREFERENCE,
            &pref as *const _ as *const core::ffi::c_void,
            std::mem::size_of_val(&pref) as u32,
        );
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = hwnd_raw;
    }
}

/// winres 编译嵌入的应用主图标资源 ID（对应 `1 ICON "assets/icons/icon.ico"`）
#[cfg(target_os = "windows")]
const APP_ICON_RESOURCE_ID: u16 = 1;

/// 按像素尺寸缓存从 exe 内置资源加载的固定默认紫应用图标，避免托盘反复开关主窗泄漏 GDI 句柄
#[cfg(target_os = "windows")]
fn load_cached_app_icon(cx: i32, cy: i32) -> Option<isize> {
    use std::collections::HashMap;
    use std::sync::{Mutex, OnceLock};
    use windows::core::PCWSTR;
    use windows::Win32::Foundation::HINSTANCE;
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows::Win32::UI::WindowsAndMessaging::{
        DestroyIcon, LoadImageW, HICON, IMAGE_ICON, LR_DEFAULTCOLOR,
    };

    static APP_ICON_CACHE: OnceLock<Mutex<HashMap<(i32, i32), isize>>> = OnceLock::new();
    let cache = APP_ICON_CACHE.get_or_init(|| Mutex::new(HashMap::new()));

    if let Ok(guard) = cache.lock() {
        if let Some(&cached) = guard.get(&(cx, cy)) {
            return Some(cached);
        }
    }

    let handle = unsafe {
        let hmodule = GetModuleHandleW(None).ok()?;
        let hinst = HINSTANCE(hmodule.0);
        LoadImageW(
            Some(hinst),
            PCWSTR(APP_ICON_RESOURCE_ID as usize as *const u16),
            IMAGE_ICON,
            cx,
            cy,
            LR_DEFAULTCOLOR,
        )
        .ok()?
    };
    if handle.0.is_null() {
        return None;
    }

    let icon_raw = handle.0 as isize;
    if let Ok(mut guard) = cache.lock() {
        if let Some(&existing) = guard.get(&(cx, cy)) {
            unsafe {
                let _ = DestroyIcon(HICON(handle.0));
            }
            return Some(existing);
        }
        guard.insert((cx, cy), icon_raw);
        return Some(icon_raw);
    }

    unsafe {
        let _ = DestroyIcon(HICON(handle.0));
    }
    None
}

/// 获取指定窗口当前 DPI 下的标准大小图标像素尺寸
#[cfg(target_os = "windows")]
unsafe fn icon_dimensions(hwnd: windows::Win32::Foundation::HWND, small: bool) -> (i32, i32) {
    use windows::Win32::UI::HiDpi::{GetDpiForWindow, GetSystemMetricsForDpi};
    use windows::Win32::UI::WindowsAndMessaging::{
        GetSystemMetrics, SM_CXICON, SM_CXSMICON, SM_CYICON, SM_CYSMICON,
    };

    let (cx_metric, cy_metric) = if small {
        (SM_CXSMICON, SM_CYSMICON)
    } else {
        (SM_CXICON, SM_CYICON)
    };
    let dpi = GetDpiForWindow(hwnd);
    let (cx, cy) = if dpi > 0 {
        (
            GetSystemMetricsForDpi(cx_metric, dpi),
            GetSystemMetricsForDpi(cy_metric, dpi),
        )
    } else {
        (GetSystemMetrics(cx_metric), GetSystemMetrics(cy_metric))
    };
    if small {
        (cx.max(16), cy.max(16))
    } else {
        (cx.max(32), cy.max(32))
    }
}

/// 为主窗口绑定 exe 内置固定默认紫应用图标（修复任务栏悬停预览框与 Alt-Tab 显示系统默认图标的问题）
pub fn apply_window_icon(hwnd_raw: isize) {
    #[cfg(target_os = "windows")]
    {
        if hwnd_raw == 0 {
            return;
        }
        unsafe {
            use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
            use windows::Win32::UI::WindowsAndMessaging::{
                SendMessageW, SetClassLongPtrW, GCLP_HICON, GCLP_HICONSM, ICON_BIG, ICON_SMALL,
                WM_SETICON,
            };

            let hwnd = HWND(hwnd_raw as *mut core::ffi::c_void);
            let (sm_cx, sm_cy) = icon_dimensions(hwnd, true);
            if let Some(hicon_sm) = load_cached_app_icon(sm_cx, sm_cy) {
                let _ = SendMessageW(
                    hwnd,
                    WM_SETICON,
                    Some(WPARAM(ICON_SMALL as usize)),
                    Some(LPARAM(hicon_sm)),
                );
                let _ = SetClassLongPtrW(hwnd, GCLP_HICONSM, hicon_sm);
            }

            let (big_cx, big_cy) = icon_dimensions(hwnd, false);
            if let Some(hicon_big) = load_cached_app_icon(big_cx, big_cy) {
                let _ = SendMessageW(
                    hwnd,
                    WM_SETICON,
                    Some(WPARAM(ICON_BIG as usize)),
                    Some(LPARAM(hicon_big)),
                );
                let _ = SetClassLongPtrW(hwnd, GCLP_HICON, hicon_big);
            }
        }
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = hwnd_raw;
    }
}

/// 窗口边缘缩放方向
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ResizeDirection {
    North,
    South,
    East,
    West,
    NorthWest,
    NorthEast,
    SouthWest,
    SouthEast,
}

/// 通过 Win32 WM_SYSCOMMAND(SC_SIZE) 触发原生无边框窗口交互式边缘缩放
pub fn begin_window_resize(hwnd_raw: isize, dir: ResizeDirection) {
    #[cfg(target_os = "windows")]
    unsafe {
        use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
        use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, SC_SIZE, WM_SYSCOMMAND};
        let edge_code: usize = match dir {
            ResizeDirection::West => 1,
            ResizeDirection::East => 2,
            ResizeDirection::North => 3,
            ResizeDirection::NorthWest => 4,
            ResizeDirection::NorthEast => 5,
            ResizeDirection::South => 6,
            ResizeDirection::SouthWest => 7,
            ResizeDirection::SouthEast => 8,
        };
        if hwnd_raw == 0 {
            return;
        }
        let hwnd = HWND(hwnd_raw as *mut core::ffi::c_void);
        let _ = PostMessageW(
            Some(hwnd),
            WM_SYSCOMMAND,
            WPARAM((SC_SIZE as usize) + edge_code),
            LPARAM(0),
        );
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = (hwnd_raw, dir);
    }
}

/// 读取当前 Windows 桌面壁纸文件路径（优先 `SPI_GETDESKWALLPAPER`，兜底 `TranscodedWallpaper`）
pub fn get_desktop_wallpaper_path() -> Option<std::path::PathBuf> {
    #[cfg(target_os = "windows")]
    {
        use std::ffi::OsString;
        use std::os::windows::ffi::OsStringExt;
        use std::path::PathBuf;
        use windows::Win32::UI::WindowsAndMessaging::{
            SystemParametersInfoW, SPI_GETDESKWALLPAPER, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS,
        };

        let mut buf = [0u16; 520];
        let ok = unsafe {
            SystemParametersInfoW(
                SPI_GETDESKWALLPAPER,
                buf.len() as u32,
                Some(buf.as_mut_ptr() as *mut core::ffi::c_void),
                SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
            )
            .is_ok()
        };
        if ok {
            let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
            let s = OsString::from_wide(&buf[..len]);
            let pb = PathBuf::from(s);
            if !pb.as_os_str().is_empty() && pb.is_file() {
                return Some(pb);
            }
        }
        // 幻灯片/Windows 聚焦等模式可能返回空串或已清理路径，回退检查系统转码壁纸
        if let Some(appdata) = std::env::var_os("APPDATA") {
            let transcoded = PathBuf::from(appdata)
                .join("Microsoft")
                .join("Windows")
                .join("Themes")
                .join("TranscodedWallpaper");
            if transcoded.is_file() {
                return Some(transcoded);
            }
        }
        None
    }
    #[cfg(not(target_os = "windows"))]
    {
        None
    }
}

/// 读取壁纸文件签名（字节大小 + 修改时间毫秒），用于判断是否需要重新解码模糊
pub fn wallpaper_file_signature(path: &std::path::Path) -> Option<(std::path::PathBuf, u64, u128)> {
    let meta = std::fs::metadata(path).ok()?;
    let mtime = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_millis())
        .unwrap_or(0);
    Some((path.to_path_buf(), meta.len(), mtime))
}

#[cfg(all(test, target_os = "windows"))]
mod tests {
    use super::*;

    #[test]
    fn test_apply_window_icon_zero_hwnd_is_noop() {
        apply_window_icon(0);
    }

    #[test]
    fn test_apply_window_icon_binds_small_big_and_class_icons() {
        use std::ffi::OsStr;
        use std::os::windows::ffi::OsStrExt;
        use windows::core::PCWSTR;
        use windows::Win32::Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, WPARAM};
        use windows::Win32::System::LibraryLoader::GetModuleHandleW;
        use windows::Win32::UI::WindowsAndMessaging::{
            CreateWindowExW, DefWindowProcW, DestroyWindow, GetClassLongPtrW, RegisterClassExW,
            SendMessageW, UnregisterClassW, GCLP_HICON, GCLP_HICONSM, HICON, ICON_BIG, ICON_SMALL,
            ICON_SMALL2, WM_GETICON, WNDCLASSEXW, WS_EX_TOOLWINDOW, WS_POPUP,
        };

        unsafe extern "system" fn test_wndproc(
            hwnd: HWND,
            msg: u32,
            wparam: WPARAM,
            lparam: LPARAM,
        ) -> LRESULT {
            unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
        }

        let first = load_cached_app_icon(16, 16).expect("测试进程应能加载内置主图标资源");
        let second = load_cached_app_icon(16, 16).expect("二次加载应命中图标缓存");
        assert_eq!(first, second, "同尺寸图标应复用进程内缓存句柄");

        let class_name: Vec<u16> = OsStr::new("FlashMusicIconBindingTestClass")
            .encode_wide()
            .chain(Some(0))
            .collect();
        let hmodule = unsafe { GetModuleHandleW(None).expect("获取当前模块句柄失败") };
        let hinst = HINSTANCE(hmodule.0);

        let wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(test_wndproc),
            hInstance: hinst,
            hIcon: HICON::default(),
            hIconSm: HICON::default(),
            lpszClassName: PCWSTR(class_name.as_ptr()),
            ..Default::default()
        };
        let atom = unsafe { RegisterClassExW(&wc) };
        assert_ne!(atom, 0, "注册临时测试窗口类失败");

        let hwnd = unsafe {
            CreateWindowExW(
                WS_EX_TOOLWINDOW,
                PCWSTR(class_name.as_ptr()),
                PCWSTR(class_name.as_ptr()),
                WS_POPUP,
                0,
                0,
                16,
                16,
                None,
                None,
                Some(hinst),
                None,
            )
            .expect("创建临时测试窗口失败")
        };

        apply_window_icon(hwnd.0 as isize);

        unsafe {
            let icon_small = SendMessageW(
                hwnd,
                WM_GETICON,
                Some(WPARAM(ICON_SMALL as usize)),
                Some(LPARAM(0)),
            );
            let icon_small2 = SendMessageW(
                hwnd,
                WM_GETICON,
                Some(WPARAM(ICON_SMALL2 as usize)),
                Some(LPARAM(0)),
            );
            let icon_big = SendMessageW(
                hwnd,
                WM_GETICON,
                Some(WPARAM(ICON_BIG as usize)),
                Some(LPARAM(0)),
            );
            let class_hicon_sm = GetClassLongPtrW(hwnd, GCLP_HICONSM);
            let class_hicon = GetClassLongPtrW(hwnd, GCLP_HICON);

            assert_ne!(icon_small.0, 0, "WM_GETICON(ICON_SMALL) 不应为空");
            assert_ne!(icon_small2.0, 0, "WM_GETICON(ICON_SMALL2) 不应为空");
            assert_ne!(icon_big.0, 0, "WM_GETICON(ICON_BIG) 不应为空");
            assert_ne!(class_hicon_sm, 0, "GCLP_HICONSM 不应为空");
            assert_ne!(class_hicon, 0, "GCLP_HICON 不应为空");

            let _ = DestroyWindow(hwnd);
            let _ = UnregisterClassW(PCWSTR(class_name.as_ptr()), Some(hinst));
        }
    }

    #[test]
    fn test_query_window_snapshot_zero_hwnd_and_logical_size_scaling() {
        assert!(query_window_snapshot(0).is_none());
        assert_eq!(compute_logical_size(0, 600, 96), None);
        assert_eq!(compute_logical_size(900, 0, 96), None);
        assert_eq!(compute_logical_size(-10, 600, 96), None);
        assert_eq!(compute_logical_size(900, 600, 96), Some((900, 600)));
        assert_eq!(compute_logical_size(1125, 750, 120), Some((900, 600)));
        assert_eq!(compute_logical_size(1350, 900, 144), Some((900, 600)));
        assert_eq!(compute_logical_size(1800, 1200, 192), Some((900, 600)));
        assert_eq!(compute_logical_size(900, 600, 0), Some((900, 600)));
    }

    #[test]
    fn test_compute_picker_window_pos_auto_flips_and_clamps() {
        let work = tray::WorkArea {
            left: 0,
            top: 0,
            right: 1920,
            bottom: 1040,
        };
        // 正常居中：右侧空间充足，优先放在外观窗右侧
        let pos_right = compute_picker_window_pos((600, 200, 1000, 840), 276, 276, 8, work, None);
        assert_eq!(pos_right, (1008, 382));

        // 贴近屏幕右缘：右侧放不下，自动切换到左侧
        let pos_left = compute_picker_window_pos((1500, 200, 1900, 840), 276, 276, 8, work, None);
        assert_eq!(pos_left, (1216, 382));

        // 极窄工作区：左右都放不下时夹紧到工作区内且选择空间更大一侧
        let narrow = tray::WorkArea {
            left: 0,
            top: 0,
            right: 600,
            bottom: 500,
        };
        let pos_narrow = compute_picker_window_pos((100, 100, 480, 460), 276, 276, 8, narrow, None);
        assert_eq!(pos_narrow.0, 324);
        assert!(pos_narrow.0 >= narrow.left && pos_narrow.0 + 276 <= narrow.right);

        // 副屏负坐标：支持左扩展屏坐标
        let left_mon = tray::WorkArea {
            left: -1920,
            top: 0,
            right: 0,
            bottom: 1040,
        };
        let pos_mon = compute_picker_window_pos((-420, 200, -20, 840), 276, 276, 8, left_mon, None);
        assert_eq!(pos_mon, (-704, 382));

        // 垂直边界夹紧（锚点过顶 / 过底）
        let pos_top = compute_picker_window_pos((600, 100, 1000, 740), 276, 276, 8, work, Some(10));
        assert_eq!(pos_top.1, 0);
        let pos_bot =
            compute_picker_window_pos((600, 100, 1000, 740), 276, 276, 8, work, Some(1030));
        assert_eq!(pos_bot.1, 764);
    }

    #[test]
    fn test_compute_side_by_side_layout_adapts_across_screen_widths() {
        // 1. 宽屏 1920x1040：保留首选尺寸，水平整体居中、顶部对齐
        let wide = tray::WorkArea {
            left: 0,
            top: 0,
            right: 1920,
            bottom: 1040,
        };
        let l1 = compute_side_by_side_layout(900, 600, 600, 400, 400, 640, 360, 480, 12, wide);
        assert_eq!(l1.main_w, 900);
        assert_eq!(l1.main_h, 600);
        assert_eq!(l1.studio_w, 400);
        assert_eq!(l1.studio_h, 640);
        assert_eq!(l1.main_y, l1.studio_y);
        assert_eq!(l1.main_y, 200);
        assert_eq!(l1.main_x, 304);
        assert_eq!(l1.studio_x, 304 + 900 + 12);

        // 2. 中屏 1200x800：主窗缩窄以保住调色窗首选宽度
        let mid = tray::WorkArea {
            left: 0,
            top: 0,
            right: 1200,
            bottom: 800,
        };
        let l2 = compute_side_by_side_layout(960, 620, 600, 400, 400, 640, 360, 480, 12, mid);
        assert_eq!(l2.studio_w, 400);
        assert_eq!(l2.main_w, 1200 - 12 - 400);
        assert_eq!(l2.main_x, 0);
        assert_eq!(l2.studio_x, l2.main_w + 12);
        assert_eq!(l2.main_y, l2.studio_y);

        // 3. 窄屏 980x700：主窗达最小宽度，再收窄调色窗
        let narrow = tray::WorkArea {
            left: 0,
            top: 0,
            right: 980,
            bottom: 700,
        };
        let l3 = compute_side_by_side_layout(900, 600, 600, 400, 400, 640, 360, 480, 12, narrow);
        assert_eq!(l3.main_w, 600);
        assert_eq!(l3.studio_w, 368);
        assert_eq!(l3.main_x, 0);
        assert_eq!(l3.studio_x, 612);

        // 4. 极小屏 800x600：主窗贴左、调色窗贴右且不越界
        let tiny = tray::WorkArea {
            left: 0,
            top: 0,
            right: 800,
            bottom: 600,
        };
        let l4 = compute_side_by_side_layout(900, 600, 600, 400, 400, 640, 360, 480, 12, tiny);
        assert_eq!(l4.main_x, 0);
        assert_eq!(l4.main_w, 600);
        assert_eq!(l4.studio_x, 440);
        assert_eq!(l4.studio_w, 360);
        assert_eq!(l4.studio_h, 600);
    }

    #[test]
    fn test_studio_nchittest_caption_close_button_and_edges() {
        let (w, h) = (400.0, 640.0);
        // 标题栏空白区返回 HTCAPTION (2)
        assert_eq!(studio_nchittest(80.0, 20.0, w, h), Some(2));
        // 右上关闭按钮内区保持客户区
        assert_eq!(studio_nchittest(375.0, 20.0, w, h), None);
        // 主体区域保持客户区
        assert_eq!(studio_nchittest(200.0, 200.0, w, h), None);
        // 四边与四角返回对应缩放命中码
        assert_eq!(studio_nchittest(2.0, 200.0, w, h), Some(10));
        assert_eq!(studio_nchittest(398.0, 200.0, w, h), Some(11));
        assert_eq!(studio_nchittest(200.0, 2.0, w, h), Some(12));
        assert_eq!(studio_nchittest(2.0, 2.0, w, h), Some(13));
        assert_eq!(studio_nchittest(398.0, 2.0, w, h), Some(14));
        assert_eq!(studio_nchittest(200.0, 638.0, w, h), Some(15));
        assert_eq!(studio_nchittest(2.0, 638.0, w, h), Some(16));
        assert_eq!(studio_nchittest(398.0, 638.0, w, h), Some(17));
    }
}
