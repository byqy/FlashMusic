//! Windows 任务栏缩略图工具栏（ITaskbarList3 + 4×4 超采样动态主题色 HICON 三键）

use std::sync::OnceLock;
use tokio::sync::mpsc;

use crate::utils::accent::taskbar_accent_color;

/// 任务栏缩略图按钮点击事件
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TaskbarAction {
    Prev,
    TogglePlay,
    Next,
}

static TASKBAR_TX: OnceLock<mpsc::UnboundedSender<TaskbarAction>> = OnceLock::new();

/// 初始化全局任务栏事件发送端，返回接收端给 App 订阅
pub fn init_taskbar_channel() -> mpsc::UnboundedReceiver<TaskbarAction> {
    let (tx, rx) = mpsc::unbounded_channel();
    let _ = TASKBAR_TX.set(tx);
    rx
}

#[cfg(target_os = "windows")]
mod imp {
    use super::*;
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
    use windows::Win32::Graphics::Gdi::{
        CreateBitmap, CreateDIBSection, DeleteObject, BITMAPINFO, BITMAPINFOHEADER, BI_RGB,
        DIB_RGB_COLORS,
    };
    use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_INPROC_SERVER};
    use windows::Win32::UI::Shell::{
        DefSubclassProc, ITaskbarList3, RemoveWindowSubclass, SetWindowSubclass, TaskbarList,
        THBF_ENABLED, THBN_CLICKED, THB_FLAGS, THB_ICON, THB_TOOLTIP, THUMBBUTTON,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        CreateIconIndirect, DestroyIcon, GetWindowRect, IsZoomed, HICON, HTBOTTOM, HTBOTTOMLEFT,
        HTBOTTOMRIGHT, HTLEFT, HTRIGHT, HTTOP, HTTOPLEFT, HTTOPRIGHT, ICONINFO, WM_COMMAND,
        WM_NCDESTROY, WM_NCHITTEST,
    };

    const BTN_PREV: u32 = 1001;
    const BTN_PLAY_PAUSE: u32 = 1002;
    const BTN_NEXT: u32 = 1003;
    const SUBCLASS_ID: usize = 0x464D_5442; // "FMTB"

    #[derive(Clone, Copy)]
    enum Glyph {
        Prev,
        Play,
        Pause,
        Next,
    }

    fn point_in_triangle(px: f32, py: f32, a: (f32, f32), b: (f32, f32), c: (f32, f32)) -> bool {
        let sign = |p1: (f32, f32), p2: (f32, f32), p3: (f32, f32)| {
            (p1.0 - p3.0) * (p2.1 - p3.1) - (p2.0 - p3.0) * (p1.1 - p3.1)
        };
        let d1 = sign((px, py), a, b);
        let d2 = sign((px, py), b, c);
        let d3 = sign((px, py), c, a);
        let has_neg = (d1 < 0.0) || (d2 < 0.0) || (d3 < 0.0);
        let has_pos = (d1 > 0.0) || (d2 > 0.0) || (d3 > 0.0);
        !(has_neg && has_pos)
    }

    fn hit_glyph(glyph: Glyph, u: f32, v: f32) -> bool {
        match glyph {
            Glyph::Play => point_in_triangle(u, v, (8.0, 5.0), (19.0, 12.0), (8.0, 19.0)),
            Glyph::Pause => {
                ((7.0..=10.5).contains(&u) || (13.5..=17.0).contains(&u))
                    && (5.0..=19.0).contains(&v)
            }
            Glyph::Prev => {
                ((6.0..=8.2).contains(&u) && (5.0..=19.0).contains(&v))
                    || point_in_triangle(u, v, (18.0, 6.0), (9.5, 12.0), (18.0, 18.0))
            }
            Glyph::Next => {
                ((15.8..=18.0).contains(&u) && (5.0..=19.0).contains(&v))
                    || point_in_triangle(u, v, (6.0, 6.0), (14.5, 12.0), (6.0, 18.0))
            }
        }
    }

    /// 4×4 超采样抗锯齿生成 32×32 32 位透明 BGRA HICON
    fn create_glyph_hicon(glyph: Glyph, r: u8, g: u8, b: u8) -> Option<HICON> {
        const SIZE: i32 = 32;
        let bmi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: SIZE,
                biHeight: -SIZE, // top-down
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut bits: *mut core::ffi::c_void = std::ptr::null_mut();
        let hbm_color =
            unsafe { CreateDIBSection(None, &bmi, DIB_RGB_COLORS, &mut bits, None, 0) }.ok()?;
        if bits.is_null() {
            unsafe {
                let _ = DeleteObject(hbm_color.into());
            }
            return None;
        }
        let pixels =
            unsafe { std::slice::from_raw_parts_mut(bits as *mut u8, (SIZE * SIZE * 4) as usize) };
        for py in 0..SIZE {
            for px in 0..SIZE {
                let mut hits = 0u32;
                for sy in 0..4 {
                    for sx in 0..4 {
                        let u = ((px as f32) + (sx as f32 + 0.5) * 0.25) * (24.0 / SIZE as f32);
                        let v = ((py as f32) + (sy as f32 + 0.5) * 0.25) * (24.0 / SIZE as f32);
                        if hit_glyph(glyph, u, v) {
                            hits += 1;
                        }
                    }
                }
                let alpha = ((hits as f32 / 16.0) * 255.0).round() as u8;
                let idx = ((py * SIZE + px) * 4) as usize;
                // premultiplied BGRA
                let af = alpha as f32 / 255.0;
                pixels[idx] = (b as f32 * af).round() as u8;
                pixels[idx + 1] = (g as f32 * af).round() as u8;
                pixels[idx + 2] = (r as f32 * af).round() as u8;
                pixels[idx + 3] = alpha;
            }
        }
        let hbm_mask = unsafe { CreateBitmap(SIZE, SIZE, 1, 1, None) };
        let icon_info = ICONINFO {
            fIcon: true.into(),
            xHotspot: 0,
            yHotspot: 0,
            hbmMask: hbm_mask,
            hbmColor: hbm_color,
        };
        let hicon = unsafe { CreateIconIndirect(&icon_info) }.ok();
        unsafe {
            let _ = DeleteObject(hbm_color.into());
            let _ = DeleteObject(hbm_mask.into());
        }
        hicon
    }

    fn fill_tooltip(dst: &mut [u16; 260], text: &str) {
        dst.fill(0);
        for (slot, ch) in dst.iter_mut().zip(OsStr::new(text).encode_wide().take(259)) {
            *slot = ch;
        }
    }

    unsafe extern "system" fn subclass_proc(
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
        _uid: usize,
        _ref_data: usize,
    ) -> LRESULT {
        if msg == WM_NCHITTEST {
            if !IsZoomed(hwnd).as_bool() {
                let mut rect = RECT::default();
                if GetWindowRect(hwnd, &mut rect).is_ok() {
                    let x = (lparam.0 as i32 & 0xFFFF) as i16 as i32;
                    let y = ((lparam.0 as i32 >> 16) & 0xFFFF) as i16 as i32;
                    let edge = 6;
                    let corner = 10;
                    let left = x >= rect.left && x < rect.left + edge;
                    let right = x <= rect.right && x > rect.right - edge;
                    let top = y >= rect.top && y < rect.top + edge;
                    let bottom = y <= rect.bottom && y > rect.bottom - edge;
                    let c_left = x >= rect.left && x < rect.left + corner;
                    let c_right = x <= rect.right && x > rect.right - corner;
                    let c_top = y >= rect.top && y < rect.top + corner;
                    let c_bottom = y <= rect.bottom && y > rect.bottom - corner;

                    let hit = if c_top && c_left {
                        Some(HTTOPLEFT)
                    } else if c_top && c_right {
                        Some(HTTOPRIGHT)
                    } else if c_bottom && c_left {
                        Some(HTBOTTOMLEFT)
                    } else if c_bottom && c_right {
                        Some(HTBOTTOMRIGHT)
                    } else if left {
                        Some(HTLEFT)
                    } else if right {
                        Some(HTRIGHT)
                    } else if top {
                        Some(HTTOP)
                    } else if bottom {
                        Some(HTBOTTOM)
                    } else {
                        None
                    };
                    if let Some(code) = hit {
                        return LRESULT(code as isize);
                    }
                }
            }
        } else if msg == WM_COMMAND {
            let notify = ((wparam.0 >> 16) & 0xFFFF) as u32;
            let btn_id = (wparam.0 & 0xFFFF) as u32;
            if notify == THBN_CLICKED {
                if let Some(tx) = TASKBAR_TX.get() {
                    let act = match btn_id {
                        BTN_PREV => Some(TaskbarAction::Prev),
                        BTN_PLAY_PAUSE => Some(TaskbarAction::TogglePlay),
                        BTN_NEXT => Some(TaskbarAction::Next),
                        _ => None,
                    };
                    if let Some(a) = act {
                        let _ = tx.send(a);
                    }
                }
            }
        } else if msg == WM_NCDESTROY {
            let _ = RemoveWindowSubclass(hwnd, Some(subclass_proc), SUBCLASS_ID);
        }
        DefSubclassProc(hwnd, msg, wparam, lparam)
    }

    pub struct TaskbarToolbar {
        hwnd: HWND,
        list: ITaskbarList3,
        icons: [Option<HICON>; 4], // Prev, Play, Pause, Next
    }

    impl TaskbarToolbar {
        /// 在主线程 STA COM 环境下挂载任务栏缩略图三键（不重复调用 CoInitializeEx）
        #[allow(clippy::too_many_arguments)]
        pub fn attach(
            hwnd_raw: isize,
            is_playing: bool,
            accent_color: &str,
            taskbar_is_dark: bool,
            prev_tip: &str,
            play_tip: &str,
            pause_tip: &str,
            next_tip: &str,
        ) -> Option<Self> {
            let hwnd = HWND(hwnd_raw as *mut core::ffi::c_void);
            let list: ITaskbarList3 =
                unsafe { CoCreateInstance(&TaskbarList, None, CLSCTX_INPROC_SERVER) }.ok()?;
            unsafe {
                list.HrInit().ok()?;
            }
            let (r, g, b) = taskbar_accent_color(accent_color, taskbar_is_dark);
            let icons = [
                create_glyph_hicon(Glyph::Prev, r, g, b),
                create_glyph_hicon(Glyph::Play, r, g, b),
                create_glyph_hicon(Glyph::Pause, r, g, b),
                create_glyph_hicon(Glyph::Next, r, g, b),
            ];
            let tb = Self { hwnd, list, icons };
            let btns = tb.build_buttons(is_playing, prev_tip, play_tip, pause_tip, next_tip);
            unsafe {
                let _ = tb.list.ThumbBarAddButtons(hwnd, &btns);
                let _ = SetWindowSubclass(hwnd, Some(subclass_proc), SUBCLASS_ID, 0);
            }
            Some(tb)
        }

        fn build_buttons(
            &self,
            is_playing: bool,
            prev_tip: &str,
            play_tip: &str,
            pause_tip: &str,
            next_tip: &str,
        ) -> [THUMBBUTTON; 3] {
            let mask = THB_ICON | THB_TOOLTIP | THB_FLAGS;
            let mut b0 = THUMBBUTTON {
                dwMask: mask,
                iId: BTN_PREV,
                hIcon: self.icons[0].unwrap_or_default(),
                dwFlags: THBF_ENABLED,
                ..Default::default()
            };
            fill_tooltip(&mut b0.szTip, prev_tip);

            let mut b1 = THUMBBUTTON {
                dwMask: mask,
                iId: BTN_PLAY_PAUSE,
                hIcon: if is_playing {
                    self.icons[2].unwrap_or_default()
                } else {
                    self.icons[1].unwrap_or_default()
                },
                dwFlags: THBF_ENABLED,
                ..Default::default()
            };
            fill_tooltip(&mut b1.szTip, if is_playing { pause_tip } else { play_tip });

            let mut b2 = THUMBBUTTON {
                dwMask: mask,
                iId: BTN_NEXT,
                hIcon: self.icons[3].unwrap_or_default(),
                dwFlags: THBF_ENABLED,
                ..Default::default()
            };
            fill_tooltip(&mut b2.szTip, next_tip);

            [b0, b1, b2]
        }

        /// 更新播放状态、主题色与三语 tooltip
        #[allow(clippy::too_many_arguments)]
        pub fn update(
            &mut self,
            is_playing: bool,
            accent_color: &str,
            taskbar_is_dark: bool,
            rebuild_icons: bool,
            prev_tip: &str,
            play_tip: &str,
            pause_tip: &str,
            next_tip: &str,
        ) {
            if rebuild_icons {
                for ic in self.icons.iter_mut() {
                    if let Some(h) = ic.take() {
                        unsafe {
                            let _ = DestroyIcon(h);
                        }
                    }
                }
                let (r, g, b) = taskbar_accent_color(accent_color, taskbar_is_dark);
                self.icons = [
                    create_glyph_hicon(Glyph::Prev, r, g, b),
                    create_glyph_hicon(Glyph::Play, r, g, b),
                    create_glyph_hicon(Glyph::Pause, r, g, b),
                    create_glyph_hicon(Glyph::Next, r, g, b),
                ];
            }
            let btns = self.build_buttons(is_playing, prev_tip, play_tip, pause_tip, next_tip);
            unsafe {
                let _ = self.list.ThumbBarUpdateButtons(self.hwnd, &btns);
            }
        }
    }

    impl Drop for TaskbarToolbar {
        fn drop(&mut self) {
            for ic in self.icons.iter_mut() {
                if let Some(h) = ic.take() {
                    unsafe {
                        let _ = DestroyIcon(h);
                    }
                }
            }
        }
    }
}

#[cfg(target_os = "windows")]
pub use imp::TaskbarToolbar;
