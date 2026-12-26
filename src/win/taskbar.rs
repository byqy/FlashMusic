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
    use std::cell::RefCell;
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    use std::sync::Mutex;
    use windows::core::w;
    use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
    use windows::Win32::Graphics::Gdi::{
        CreateBitmap, CreateDIBSection, DeleteObject, BITMAPINFO, BITMAPINFOHEADER, BI_RGB,
        DIB_RGB_COLORS,
    };
    use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_INPROC_SERVER};
    use windows::Win32::UI::HiDpi::GetDpiForWindow;
    use windows::Win32::UI::Input::Touch::{
        CloseTouchInputHandle, GetTouchInputInfo, HTOUCHINPUT, TOUCHEVENTF_DOWN, TOUCHEVENTF_MOVE,
        TOUCHEVENTF_UP, TOUCHINPUT,
    };
    use windows::Win32::UI::Shell::{
        DefSubclassProc, ITaskbarList3, RemoveWindowSubclass, SetWindowSubclass, TaskbarList,
        THBF_ENABLED, THBN_CLICKED, THB_FLAGS, THB_ICON, THB_TOOLTIP, THUMBBUTTON,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        CreateIconIndirect, DestroyIcon, GetWindowRect, IsZoomed, RegisterWindowMessageW,
        SetWindowPos, HICON, HTBOTTOM, HTBOTTOMLEFT, HTBOTTOMRIGHT, HTLEFT, HTRIGHT, HTTOP,
        HTTOPLEFT, HTTOPRIGHT, ICONINFO, SWP_NOACTIVATE, SWP_NOZORDER, WM_COMMAND, WM_NCDESTROY,
        WM_NCHITTEST, WM_TOUCH,
    };

    struct ReattachState {
        list: ITaskbarList3,
        buttons: [THUMBBUTTON; 3],
    }

    thread_local! {
        static TASKBAR_CREATED_MSG: RefCell<u32> = const { RefCell::new(0) };
        static REATTACH_STATE: RefCell<Option<ReattachState>> = const { RefCell::new(None) };
    }

    const BTN_PREV: u32 = 1001;
    const BTN_PLAY_PAUSE: u32 = 1002;
    const BTN_NEXT: u32 = 1003;
    const SUBCLASS_ID: usize = 0x464D_5442; // "FMTB"
    const MIN_WIN_LOGICAL_W: f32 = 600.0;
    const MIN_WIN_LOGICAL_H: f32 = 400.0;

    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub(super) enum ResizeEdge {
        Left,
        Right,
        Top,
        Bottom,
        TopLeft,
        TopRight,
        BottomLeft,
        BottomRight,
    }

    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub(super) enum DragDecision {
        Pending,
        Activate,
        Cancel,
    }

    #[derive(Debug, Clone, Copy)]
    struct TouchResizeSession {
        touch_id: u32,
        edge: ResizeEdge,
        start_x: i32,
        start_y: i32,
        start_rect: RECT,
        active: bool,
    }

    static TOUCH_RESIZE: Mutex<Option<TouchResizeSession>> = Mutex::new(None);

    /// 计算窗口 DPI 缩放系数
    unsafe fn window_scale(hwnd: HWND) -> f32 {
        let dpi = GetDpiForWindow(hwnd);
        if dpi > 0 {
            dpi as f32 / 96.0
        } else {
            1.0
        }
    }

    /// 触摸边缘/角缩放命中判定（比鼠标 6px 命中带更宽，且避开右上角标题栏按钮区）
    pub(super) fn detect_touch_resize_edge(
        x: i32,
        y: i32,
        rect: RECT,
        scale: f32,
    ) -> Option<ResizeEdge> {
        let edge = (18.0 * scale).round().max(16.0) as i32;
        let corner = (28.0 * scale).round().max(24.0) as i32;
        let titlebar_h = (40.0 * scale).round() as i32;
        let titlebar_btns_w = (168.0 * scale).round() as i32;

        // 避开右上角窗口控制按钮区（避免点击关闭/最大化时误触发，最外圈仍由 WM_NCHITTEST 接管）
        if y < rect.top + titlebar_h && x > rect.right - titlebar_btns_w {
            return None;
        }

        let left = x >= rect.left && x < rect.left + edge;
        let right = x <= rect.right && x > rect.right - edge;
        let top = y >= rect.top && y < rect.top + edge;
        let bottom = y <= rect.bottom && y > rect.bottom - edge;

        let c_left = x >= rect.left && x < rect.left + corner;
        let c_right = x <= rect.right && x > rect.right - corner;
        let c_top = y >= rect.top && y < rect.top + corner;
        let c_bottom = y <= rect.bottom && y > rect.bottom - corner;

        if c_top && c_left {
            Some(ResizeEdge::TopLeft)
        } else if c_top && c_right {
            Some(ResizeEdge::TopRight)
        } else if c_bottom && c_left {
            Some(ResizeEdge::BottomLeft)
        } else if c_bottom && c_right {
            Some(ResizeEdge::BottomRight)
        } else if left {
            Some(ResizeEdge::Left)
        } else if right {
            Some(ResizeEdge::Right)
        } else if top {
            Some(ResizeEdge::Top)
        } else if bottom {
            Some(ResizeEdge::Bottom)
        } else {
            None
        }
    }

    /// 根据移动方向区分“边缘缩放拖拽”与“列表垂直滚动/误触”
    pub(super) fn classify_touch_drag(
        edge: ResizeEdge,
        dx: i32,
        dy: i32,
        threshold: i32,
    ) -> DragDecision {
        let ax = dx.abs();
        let ay = dy.abs();
        match edge {
            ResizeEdge::Left | ResizeEdge::Right => {
                if ax >= threshold && (ax as f32) >= (ay as f32) * 1.15 {
                    DragDecision::Activate
                } else if ay >= threshold && ay > ax {
                    DragDecision::Cancel
                } else {
                    DragDecision::Pending
                }
            }
            ResizeEdge::Top | ResizeEdge::Bottom => {
                if ay >= threshold && (ay as f32) >= (ax as f32) * 1.15 {
                    DragDecision::Activate
                } else if ax >= threshold && ax > ay {
                    DragDecision::Cancel
                } else {
                    DragDecision::Pending
                }
            }
            ResizeEdge::TopLeft
            | ResizeEdge::TopRight
            | ResizeEdge::BottomLeft
            | ResizeEdge::BottomRight => {
                if ax >= threshold || ay >= threshold {
                    DragDecision::Activate
                } else {
                    DragDecision::Pending
                }
            }
        }
    }

    /// 根据起始矩形与拖拽偏移计算新窗口矩形，并按最小尺寸钳位（锁定对侧边缘防漂移）
    pub(super) fn compute_resized_rect(
        start: RECT,
        edge: ResizeEdge,
        dx: i32,
        dy: i32,
        min_w: i32,
        min_h: i32,
    ) -> RECT {
        let mut r = start;
        match edge {
            ResizeEdge::Left | ResizeEdge::TopLeft | ResizeEdge::BottomLeft => {
                r.left = (start.left + dx).min(start.right - min_w);
            }
            ResizeEdge::Right | ResizeEdge::TopRight | ResizeEdge::BottomRight => {
                r.right = (start.right + dx).max(start.left + min_w);
            }
            ResizeEdge::Top | ResizeEdge::Bottom => {}
        }
        match edge {
            ResizeEdge::Top | ResizeEdge::TopLeft | ResizeEdge::TopRight => {
                r.top = (start.top + dy).min(start.bottom - min_h);
            }
            ResizeEdge::Bottom | ResizeEdge::BottomLeft | ResizeEdge::BottomRight => {
                r.bottom = (start.bottom + dy).max(start.top + min_h);
            }
            ResizeEdge::Left | ResizeEdge::Right => {}
        }
        r
    }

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
        // 32x32 1bpp 位图每行 4 字节（32-bit 对齐），共 128 字节全零掩码
        let mask_bits = [0u8; (SIZE as usize) * 4];
        let hbm_mask = unsafe { CreateBitmap(SIZE, SIZE, 1, 1, Some(mask_bits.as_ptr().cast())) };
        if hbm_mask.is_invalid() {
            unsafe {
                let _ = DeleteObject(hbm_color.into());
            }
            return None;
        }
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
                    let scale = window_scale(hwnd);
                    let x = (lparam.0 as i32 & 0xFFFF) as i16 as i32;
                    let y = ((lparam.0 as i32 >> 16) & 0xFFFF) as i16 as i32;
                    let edge = (6.0 * scale).round().max(6.0) as i32;
                    let corner = (12.0 * scale).round().max(12.0) as i32;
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
        } else if msg == WM_TOUCH {
            let pcount = wparam.0 & 0xFFFF;
            let htouch = HTOUCHINPUT(lparam.0 as *mut core::ffi::c_void);
            if pcount != 1 {
                if let Ok(mut guard) = TOUCH_RESIZE.lock() {
                    *guard = None;
                }
            } else {
                let mut input = TOUCHINPUT::default();
                if GetTouchInputInfo(
                    htouch,
                    std::slice::from_mut(&mut input),
                    std::mem::size_of::<TOUCHINPUT>() as i32,
                )
                .is_ok()
                {
                    let sx = input.x / 100;
                    let sy = input.y / 100;
                    let flags = input.dwFlags;
                    let scale = window_scale(hwnd);

                    if (flags & TOUCHEVENTF_DOWN).0 != 0 {
                        if let Ok(mut guard) = TOUCH_RESIZE.lock() {
                            *guard = None;
                            if !IsZoomed(hwnd).as_bool() {
                                let mut rect = RECT::default();
                                if GetWindowRect(hwnd, &mut rect).is_ok() {
                                    if let Some(edge) =
                                        detect_touch_resize_edge(sx, sy, rect, scale)
                                    {
                                        *guard = Some(TouchResizeSession {
                                            touch_id: input.dwID,
                                            edge,
                                            start_x: sx,
                                            start_y: sy,
                                            start_rect: rect,
                                            active: false,
                                        });
                                    }
                                }
                            }
                        }
                    } else if (flags & TOUCHEVENTF_MOVE).0 != 0 {
                        let mut consume_rect: Option<RECT> = None;
                        if let Ok(mut guard) = TOUCH_RESIZE.lock() {
                            if let Some(session) = guard.as_mut() {
                                if session.touch_id == input.dwID {
                                    let dx = sx - session.start_x;
                                    let dy = sy - session.start_y;
                                    let thresh = (8.0 * scale).round().max(6.0) as i32;
                                    if !session.active {
                                        match classify_touch_drag(session.edge, dx, dy, thresh) {
                                            DragDecision::Activate => {
                                                session.active = true;
                                            }
                                            DragDecision::Cancel => {
                                                *guard = None;
                                            }
                                            DragDecision::Pending => {}
                                        }
                                    }
                                    if let Some(active_session) =
                                        guard.as_ref().filter(|s| s.active)
                                    {
                                        let min_w = (MIN_WIN_LOGICAL_W * scale).round() as i32;
                                        let min_h = (MIN_WIN_LOGICAL_H * scale).round() as i32;
                                        consume_rect = Some(compute_resized_rect(
                                            active_session.start_rect,
                                            active_session.edge,
                                            dx,
                                            dy,
                                            min_w,
                                            min_h,
                                        ));
                                    }
                                }
                            }
                        }
                        if let Some(next) = consume_rect {
                            let _ = SetWindowPos(
                                hwnd,
                                None,
                                next.left,
                                next.top,
                                next.right - next.left,
                                next.bottom - next.top,
                                SWP_NOZORDER | SWP_NOACTIVATE,
                            );
                            let _ = CloseTouchInputHandle(htouch);
                            return LRESULT(0);
                        }
                    } else if (flags & TOUCHEVENTF_UP).0 != 0 {
                        let mut consume_up = false;
                        if let Ok(mut guard) = TOUCH_RESIZE.lock() {
                            if guard
                                .as_ref()
                                .is_some_and(|session| session.touch_id == input.dwID)
                            {
                                consume_up = guard.take().is_some_and(|s| s.active);
                            }
                        }
                        if consume_up {
                            let _ = CloseTouchInputHandle(htouch);
                            return LRESULT(0);
                        }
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
                        crate::win::notify_background_wake();
                    }
                }
            }
        } else if msg == WM_NCDESTROY {
            if let Ok(mut guard) = TOUCH_RESIZE.lock() {
                *guard = None;
            }
            REATTACH_STATE.with(|cell| {
                *cell.borrow_mut() = None;
            });
            let _ = RemoveWindowSubclass(hwnd, Some(subclass_proc), SUBCLASS_ID);
        } else {
            let tb_created = TASKBAR_CREATED_MSG.with(|cell| *cell.borrow());
            if tb_created != 0 && msg == tb_created {
                REATTACH_STATE.with(|cell| {
                    if let Some(st) = cell.borrow().as_ref() {
                        let _ = st.list.HrInit();
                        let _ = st.list.ThumbBarAddButtons(hwnd, &st.buttons);
                    }
                });
            }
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
            let tb_msg = unsafe { RegisterWindowMessageW(w!("TaskbarButtonCreated")) };
            TASKBAR_CREATED_MSG.with(|cell| {
                *cell.borrow_mut() = tb_msg;
            });
            REATTACH_STATE.with(|cell| {
                *cell.borrow_mut() = Some(ReattachState {
                    list: tb.list.clone(),
                    buttons: btns,
                });
            });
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
            let old_icons = if rebuild_icons {
                let (r, g, b) = taskbar_accent_color(accent_color, taskbar_is_dark);
                let new_icons = [
                    create_glyph_hicon(Glyph::Prev, r, g, b),
                    create_glyph_hicon(Glyph::Play, r, g, b),
                    create_glyph_hicon(Glyph::Pause, r, g, b),
                    create_glyph_hicon(Glyph::Next, r, g, b),
                ];
                Some(std::mem::replace(&mut self.icons, new_icons))
            } else {
                None
            };
            let btns = self.build_buttons(is_playing, prev_tip, play_tip, pause_tip, next_tip);
            REATTACH_STATE.with(|cell| {
                if let Some(st) = cell.borrow_mut().as_mut() {
                    st.buttons = btns;
                }
            });
            unsafe {
                let _ = self.list.ThumbBarUpdateButtons(self.hwnd, &btns);
            }
            // 先完成按钮图标替换后再销毁旧 HICON，消除 UAF 窗口
            if let Some(prev) = old_icons {
                for h in prev.into_iter().flatten() {
                    unsafe {
                        let _ = DestroyIcon(h);
                    }
                }
            }
        }
    }

    impl Drop for TaskbarToolbar {
        fn drop(&mut self) {
            REATTACH_STATE.with(|cell| {
                *cell.borrow_mut() = None;
            });
            unsafe {
                let _ = RemoveWindowSubclass(self.hwnd, Some(subclass_proc), SUBCLASS_ID);
            }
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

#[cfg(all(test, target_os = "windows"))]
mod tests {
    use super::imp::{
        classify_touch_drag, compute_resized_rect, detect_touch_resize_edge, DragDecision,
        ResizeEdge,
    };
    use windows::Win32::Foundation::RECT;

    #[test]
    fn touch_edge_detection_respects_scale_and_titlebar_buttons() {
        let rect = RECT {
            left: 100,
            top: 100,
            right: 1100,
            bottom: 800,
        };
        // 1.5x DPI: edge=27, corner=42, titlebar_h=60, btns_w=252
        assert_eq!(
            detect_touch_resize_edge(115, 400, rect, 1.5),
            Some(ResizeEdge::Left)
        );
        assert_eq!(
            detect_touch_resize_edge(1085, 400, rect, 1.5),
            Some(ResizeEdge::Right)
        );
        assert_eq!(
            detect_touch_resize_edge(500, 785, rect, 1.5),
            Some(ResizeEdge::Bottom)
        );
        assert_eq!(
            detect_touch_resize_edge(1070, 770, rect, 1.5),
            Some(ResizeEdge::BottomRight)
        );
        // 右上角标题栏按钮区内不触发扩展触摸缩放（避免误触关闭按钮）
        assert_eq!(detect_touch_resize_edge(1080, 120, rect, 1.5), None);
        // 窗口中央不触发
        assert_eq!(detect_touch_resize_edge(600, 450, rect, 1.5), None);
    }

    #[test]
    fn touch_drag_direction_separates_resize_from_scroll() {
        assert_eq!(
            classify_touch_drag(ResizeEdge::Right, 12, 3, 10),
            DragDecision::Activate
        );
        assert_eq!(
            classify_touch_drag(ResizeEdge::Right, 3, 15, 10),
            DragDecision::Cancel
        );
        assert_eq!(
            classify_touch_drag(ResizeEdge::Bottom, 2, -14, 10),
            DragDecision::Activate
        );
        assert_eq!(
            classify_touch_drag(ResizeEdge::BottomRight, 10, 10, 10),
            DragDecision::Activate
        );
        assert_eq!(
            classify_touch_drag(ResizeEdge::Left, 4, 2, 10),
            DragDecision::Pending
        );
    }

    #[test]
    fn resized_rect_clamps_min_size_without_shifting_opposite_edge() {
        let start = RECT {
            left: 100,
            top: 100,
            right: 900,
            bottom: 700,
        };
        // 从左边向右猛拉超过最小宽度 600，右边缘必须保持 900 不动
        let r = compute_resized_rect(start, ResizeEdge::Left, 500, 0, 600, 400);
        assert_eq!(r.left, 300);
        assert_eq!(r.right, 900);

        // 从右下角正常放大
        let r2 = compute_resized_rect(start, ResizeEdge::BottomRight, 80, 50, 600, 400);
        assert_eq!(r2.left, 100);
        assert_eq!(r2.top, 100);
        assert_eq!(r2.right, 980);
        assert_eq!(r2.bottom, 750);
    }
}
