//! Windows 平台系统集成基础模块（COM 初始化、系统字体、深浅色注册表检测、Win11 圆角、原生取色器、托盘与任务栏）

pub mod desktop_lyrics;
pub mod taskbar;
pub mod tray;

use std::path::PathBuf;

/// 加载 Windows 内置系统字体字节（零体积膨胀，完整覆盖中/英/俄与播放模式符号）
pub fn load_windows_system_fonts() -> Vec<Vec<u8>> {
    let windir = std::env::var("WINDIR").unwrap_or_else(|_| r"C:\Windows".to_string());
    let fonts_dir = PathBuf::from(windir).join("Fonts");
    let candidates = [
        "segoeui.ttf",
        "segoeuib.ttf",
        "msyh.ttc",
        "msyhbd.ttc",
        "seguisym.ttf",
    ];
    let mut loaded = Vec::new();
    for name in candidates {
        let path = fonts_dir.join(name);
        if let Ok(bytes) = std::fs::read(&path) {
            loaded.push(bytes);
        }
    }
    loaded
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
    use std::sync::atomic::{AtomicIsize, Ordering};
    use std::sync::{Mutex, OnceLock};
    use tokio::sync::mpsc::UnboundedSender;
    use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
    use windows::Win32::UI::Input::Ime::{
        ImmAssociateContextEx, ImmGetCompositionStringW, ImmGetContext, ImmReleaseContext,
        GCS_RESULTSTR, HIMC, IACE_DEFAULT,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        CallWindowProcW, GetWindowLongPtrW, SetWindowLongPtrW, GWLP_WNDPROC, WM_IME_COMPOSITION,
        WNDPROC,
    };

    static HOOKED_HWND: AtomicIsize = AtomicIsize::new(0);
    static ORIG_WNDPROC: AtomicIsize = AtomicIsize::new(0);
    static IME_TX: OnceLock<Mutex<Option<UnboundedSender<String>>>> = OnceLock::new();

    pub fn set_sender(tx: UnboundedSender<String>) {
        let cell = IME_TX.get_or_init(|| Mutex::new(None));
        if let Ok(mut g) = cell.lock() {
            *g = Some(tx);
        }
    }

    pub fn install(hwnd_raw: isize) {
        if hwnd_raw == 0 {
            return;
        }
        unsafe {
            let hwnd = HWND(hwnd_raw as *mut core::ffi::c_void);
            let _ = ImmAssociateContextEx(hwnd, HIMC::default(), IACE_DEFAULT);

            if HOOKED_HWND.load(Ordering::SeqCst) == hwnd_raw {
                return;
            }
            let prev = GetWindowLongPtrW(hwnd, GWLP_WNDPROC);
            if prev != 0 && prev != ime_wndproc as *const () as isize {
                ORIG_WNDPROC.store(prev, Ordering::SeqCst);
                HOOKED_HWND.store(hwnd_raw, Ordering::SeqCst);
                SetWindowLongPtrW(hwnd, GWLP_WNDPROC, ime_wndproc as *const () as isize);
            }
        }
    }

    unsafe extern "system" fn ime_wndproc(
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        if msg == WM_IME_COMPOSITION && (lparam.0 as u32 & GCS_RESULTSTR.0) != 0 {
            let himc = ImmGetContext(hwnd);
            if !himc.is_invalid() {
                let byte_len = ImmGetCompositionStringW(himc, GCS_RESULTSTR, None, 0);
                if byte_len > 0 {
                    let u16_len = (byte_len as usize) / 2;
                    let mut buf = vec![0u16; u16_len];
                    let copied = ImmGetCompositionStringW(
                        himc,
                        GCS_RESULTSTR,
                        Some(buf.as_mut_ptr() as *mut core::ffi::c_void),
                        byte_len as u32,
                    );
                    if copied > 0 {
                        let actual_u16 = (copied as usize / 2).min(buf.len());
                        let text = String::from_utf16_lossy(&buf[..actual_u16]);
                        if !text.is_empty() {
                            if let Some(cell) = IME_TX.get() {
                                if let Ok(g) = cell.lock() {
                                    if let Some(tx) = g.as_ref() {
                                        let _ = tx.send(text);
                                    }
                                }
                            }
                        }
                    }
                }
                let _ = ImmReleaseContext(hwnd, himc);
            }
        }
        let orig = ORIG_WNDPROC.load(Ordering::SeqCst);
        if orig != 0 {
            let proc_fn: WNDPROC = Some(std::mem::transmute::<
                isize,
                unsafe extern "system" fn(HWND, u32, WPARAM, LPARAM) -> LRESULT,
            >(orig));
            CallWindowProcW(proc_fn, hwnd, msg, wparam, lparam)
        } else {
            LRESULT(0)
        }
    }
}

/// 注册 IME 上屏文本接收通道（供 Iced 实时接收中文/日文/韩文输入法上屏结果）
pub fn register_ime_sender(tx: tokio::sync::mpsc::UnboundedSender<String>) {
    #[cfg(target_os = "windows")]
    ime_hook::set_sender(tx);
    #[cfg(not(target_os = "windows"))]
    let _ = tx;
}

/// 为主窗口恢复 Windows 默认输入法上下文并挂接 WM_IME_COMPOSITION 上屏捕获
pub fn enable_window_ime(hwnd_raw: isize) {
    #[cfg(target_os = "windows")]
    ime_hook::install(hwnd_raw);
    #[cfg(not(target_os = "windows"))]
    let _ = hwnd_raw;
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

/// 弹出 Windows 原生颜色选择对话框（ChooseColorW），成功返回 `#rrggbb`
pub fn pick_color_dialog(initial_hex: &str, owner_hwnd: Option<isize>) -> Option<String> {
    #[cfg(target_os = "windows")]
    unsafe {
        use windows::Win32::Foundation::{COLORREF, HWND};
        use windows::Win32::UI::Controls::Dialogs::{
            ChooseColorW, CC_ANYCOLOR, CC_FULLOPEN, CC_RGBINIT, CHOOSECOLORW,
        };

        let (r, g, b) = parse_hex_rgb(initial_hex).unwrap_or((139, 92, 246));
        let init_ref = COLORREF((r as u32) | ((g as u32) << 8) | ((b as u32) << 16));
        let mut custom_colors = [COLORREF(0x00FFFFFF); 16];
        let mut cc = CHOOSECOLORW {
            lStructSize: std::mem::size_of::<CHOOSECOLORW>() as u32,
            hwndOwner: owner_hwnd
                .map(|h| HWND(h as *mut core::ffi::c_void))
                .unwrap_or_default(),
            rgbResult: init_ref,
            lpCustColors: custom_colors.as_mut_ptr(),
            Flags: CC_FULLOPEN | CC_RGBINIT | CC_ANYCOLOR,
            ..Default::default()
        };
        if ChooseColorW(&mut cc).as_bool() {
            let v = cc.rgbResult.0;
            let nr = (v & 0xFF) as u8;
            let ng = ((v >> 8) & 0xFF) as u8;
            let nb = ((v >> 16) & 0xFF) as u8;
            return Some(format!("#{nr:02x}{ng:02x}{nb:02x}"));
        }
        None
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = (initial_hex, owner_hwnd);
        None
    }
}

fn parse_hex_rgb(hex: &str) -> Option<(u8, u8, u8)> {
    let s = hex.strip_prefix('#')?;
    if s.len() != 6 {
        return None;
    }
    let r = u8::from_str_radix(&s[0..2], 16).ok()?;
    let g = u8::from_str_radix(&s[2..4], 16).ok()?;
    let b = u8::from_str_radix(&s[4..6], 16).ok()?;
    Some((r, g, b))
}
