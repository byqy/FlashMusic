//! 屏幕正中央轻量 Toast 独立分层透明窗口（WS_EX_LAYERED + Direct2D + DirectWrite + UpdateLayeredWindow）
//!
//! - 懒启动：首次调用 `show()` 时才派生单个 Win32 线程，未触发时零线程、零内存占用；
//! - 全区域鼠标穿透、不抢焦点、不占任务栏/Alt-Tab；
//! - 居中于当前应用所在显示器工作区正中央（最小化到托盘时居中于主显示器工作区）；
//! - 淡入淡出仅通过 `UpdateLayeredWindow` 调整 `SourceConstantAlpha`，不重复重绘 Direct2D，
//!   停留期仅挂单次 `SetTimer`（0% CPU），隐藏后立即释放 DIB 位图缓冲。

/// 屏幕居中 Toast 显示载荷
#[derive(Debug, Clone)]
pub struct ToastPayload {
    pub message: String,
    pub bg_rgb: (u8, u8, u8),
    pub text_rgb: (u8, u8, u8),
    pub border_rgb: (u8, u8, u8),
    pub font_family: String,
    pub font_size: f32,
    pub duration_ms: u32,
    /// 锚定窗口 HWND（0 时回退主显示器）
    pub anchor_hwnd: isize,
}

#[derive(Debug, Clone)]
enum ToastCmd {
    Show(ToastPayload),
    Hide,
    Shutdown,
}

/// 纯计算：在指定显示器工作区内计算窗口居中坐标，并在超出工作区时安全夹紧
pub fn compute_screen_center_rect(
    work_left: i32,
    work_top: i32,
    work_right: i32,
    work_bottom: i32,
    win_w: i32,
    win_h: i32,
) -> (i32, i32) {
    let work_w = (work_right - work_left).max(1);
    let work_h = (work_bottom - work_top).max(1);
    let x = work_left + (work_w - win_w) / 2;
    let y = work_top + (work_h - win_h) / 2;
    let max_x = (work_right - win_w).max(work_left);
    let max_y = (work_bottom - win_h).max(work_top);
    (x.clamp(work_left, max_x), y.clamp(work_top, max_y))
}

#[cfg(target_os = "windows")]
struct ToastWorker {
    tx: std::sync::mpsc::Sender<ToastCmd>,
    hwnd_raw: std::sync::Arc<std::sync::atomic::AtomicIsize>,
}

/// 屏幕居中 Toast 控制器（驻留主线程，懒启动独立 Win32 分层窗口线程）
pub struct ScreenToastHandle {
    #[cfg(target_os = "windows")]
    worker: std::sync::Mutex<Option<ToastWorker>>,
}

impl Default for ScreenToastHandle {
    fn default() -> Self {
        Self::new()
    }
}

impl ScreenToastHandle {
    pub fn new() -> Self {
        Self {
            #[cfg(target_os = "windows")]
            worker: std::sync::Mutex::new(None),
        }
    }

    #[cfg(target_os = "windows")]
    fn wake(hwnd_raw: &std::sync::atomic::AtomicIsize) {
        let h = hwnd_raw.load(std::sync::atomic::Ordering::Acquire);
        if h != 0 {
            unsafe {
                use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
                use windows::Win32::UI::WindowsAndMessaging::PostMessageW;
                let _ = PostMessageW(
                    Some(HWND(h as *mut core::ffi::c_void)),
                    imp::WM_APP_CMD,
                    WPARAM(0),
                    LPARAM(0),
                );
            }
        }
    }

    /// 显示（或立即替换）屏幕正中央 Toast
    pub fn show(&self, payload: ToastPayload) {
        #[cfg(target_os = "windows")]
        {
            if let Ok(mut guard) = self.worker.lock() {
                if guard.is_none() {
                    let (tx, rx) = std::sync::mpsc::channel();
                    let hwnd_raw = std::sync::Arc::new(std::sync::atomic::AtomicIsize::new(0));
                    let hwnd_clone = hwnd_raw.clone();
                    std::thread::spawn(move || {
                        imp::run_toast_thread(rx, hwnd_clone);
                    });
                    *guard = Some(ToastWorker { tx, hwnd_raw });
                }
                if let Some(ref w) = *guard {
                    let _ = w.tx.send(ToastCmd::Show(payload));
                    Self::wake(&w.hwnd_raw);
                }
            }
        }
        #[cfg(not(target_os = "windows"))]
        let _ = payload;
    }

    /// 立即隐藏当前 Toast
    #[allow(dead_code)]
    pub fn hide(&self) {
        #[cfg(target_os = "windows")]
        {
            if let Ok(guard) = self.worker.lock() {
                if let Some(ref w) = *guard {
                    let _ = w.tx.send(ToastCmd::Hide);
                    Self::wake(&w.hwnd_raw);
                }
            }
        }
    }

    /// 关闭后台 Toast 线程并释放资源
    pub fn shutdown(&self) {
        #[cfg(target_os = "windows")]
        {
            if let Ok(mut guard) = self.worker.lock() {
                if let Some(w) = guard.take() {
                    let _ = w.tx.send(ToastCmd::Shutdown);
                    Self::wake(&w.hwnd_raw);
                }
            }
        }
    }
}

impl Drop for ScreenToastHandle {
    fn drop(&mut self) {
        self.shutdown();
    }
}

#[cfg(target_os = "windows")]
mod imp {
    use super::*;
    use std::cell::RefCell;
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    use std::sync::atomic::{AtomicIsize, Ordering};
    use std::sync::Arc;
    use std::time::Instant;

    use windows::core::w;
    use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, RECT, SIZE, WPARAM};
    use windows::Win32::Graphics::Direct2D::Common::{
        D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_COLOR_F, D2D1_PIXEL_FORMAT, D2D_RECT_F,
    };
    use windows::Win32::Graphics::Direct2D::{
        D2D1CreateFactory, ID2D1DCRenderTarget, ID2D1Factory, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
        D2D1_DRAW_TEXT_OPTIONS_NONE, D2D1_FACTORY_TYPE_SINGLE_THREADED,
        D2D1_RENDER_TARGET_PROPERTIES, D2D1_RENDER_TARGET_TYPE_DEFAULT, D2D1_ROUNDED_RECT,
        D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE,
    };
    use windows::Win32::Graphics::DirectWrite::{
        DWriteCreateFactory, IDWriteFactory, DWRITE_FACTORY_TYPE_SHARED,
        DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_WEIGHT_SEMI_BOLD,
        DWRITE_PARAGRAPH_ALIGNMENT_CENTER, DWRITE_TEXT_ALIGNMENT_CENTER, DWRITE_TEXT_METRICS,
        DWRITE_WORD_WRAPPING_WRAP,
    };
    use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
    use windows::Win32::Graphics::Gdi::{
        CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, GetMonitorInfoW,
        MonitorFromPoint, MonitorFromWindow, SelectObject, AC_SRC_ALPHA, AC_SRC_OVER, BITMAPINFO,
        BITMAPINFOHEADER, BI_RGB, BLENDFUNCTION, DIB_RGB_COLORS, HBITMAP, HDC, HGDIOBJ,
        MONITORINFO, MONITOR_DEFAULTTONEAREST, MONITOR_DEFAULTTOPRIMARY,
    };
    use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED};
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
    use windows::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetMessageW, IsWindow,
        KillTimer, PostQuitMessage, RegisterClassW, SetTimer, ShowWindow, TranslateMessage,
        UpdateLayeredWindow, HWND_TOPMOST, MSG, SWP_NOACTIVATE, SWP_SHOWWINDOW, SW_HIDE, SW_SHOWNA,
        ULW_ALPHA, WM_APP, WNDCLASSW, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW,
        WS_EX_TOPMOST, WS_EX_TRANSPARENT, WS_POPUP,
    };
    use windows::Win32::UI::WindowsAndMessaging::{SetWindowPos, WM_TIMER};

    pub const WM_APP_CMD: u32 = WM_APP + 1;
    const TIMER_FADE: usize = 1;
    const TIMER_HOLD: usize = 2;
    const FADE_IN_MS: f32 = 140.0;
    const FADE_OUT_MS: f32 = 220.0;

    fn to_wide(s: &str) -> Vec<u16> {
        OsStr::new(s)
            .encode_wide()
            .chain(std::iter::once(0))
            .collect()
    }

    fn rgb_to_d2d((r, g, b): (u8, u8, u8), a: f32) -> D2D1_COLOR_F {
        D2D1_COLOR_F {
            r: r as f32 / 255.0,
            g: g as f32 / 255.0,
            b: b as f32 / 255.0,
            a,
        }
    }

    #[derive(Clone, Copy, PartialEq, Eq)]
    enum FadePhase {
        Hidden,
        FadingIn,
        Holding,
        FadingOut,
    }

    struct DibBuffer {
        dc: HDC,
        bitmap: HBITMAP,
        old_obj: HGDIOBJ,
        width: i32,
        height: i32,
        bits: *mut u8,
    }

    impl DibBuffer {
        unsafe fn new(width: i32, height: i32) -> Option<Self> {
            let w = width.max(1);
            let h = height.max(1);
            let dc = CreateCompatibleDC(None);
            if dc.is_invalid() {
                return None;
            }
            let bmi = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: w,
                    biHeight: -h,
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB.0,
                    ..Default::default()
                },
                ..Default::default()
            };
            let mut bits_ptr: *mut core::ffi::c_void = std::ptr::null_mut();
            let bitmap =
                match CreateDIBSection(Some(dc), &bmi, DIB_RGB_COLORS, &mut bits_ptr, None, 0) {
                    Ok(b) => b,
                    Err(_) => {
                        let _ = DeleteDC(dc);
                        return None;
                    }
                };
            if bitmap.is_invalid() || bits_ptr.is_null() {
                let _ = DeleteDC(dc);
                return None;
            }
            let old_obj = SelectObject(dc, HGDIOBJ(bitmap.0));
            Some(Self {
                dc,
                bitmap,
                old_obj,
                width: w,
                height: h,
                bits: bits_ptr as *mut u8,
            })
        }

        unsafe fn clear(&mut self) {
            let byte_len = (self.width as usize) * (self.height as usize) * 4;
            std::ptr::write_bytes(self.bits, 0, byte_len);
        }
    }

    impl Drop for DibBuffer {
        fn drop(&mut self) {
            unsafe {
                let _ = SelectObject(self.dc, self.old_obj);
                let _ = DeleteObject(HGDIOBJ(self.bitmap.0));
                let _ = DeleteDC(self.dc);
            }
        }
    }

    fn query_monitor_work_and_dpi(anchor_hwnd: isize) -> ((i32, i32, i32, i32), f32) {
        unsafe {
            let monitor = if anchor_hwnd != 0 {
                let h = HWND(anchor_hwnd as *mut core::ffi::c_void);
                if IsWindow(Some(h)).as_bool() {
                    MonitorFromWindow(h, MONITOR_DEFAULTTONEAREST)
                } else {
                    MonitorFromPoint(POINT { x: 0, y: 0 }, MONITOR_DEFAULTTOPRIMARY)
                }
            } else {
                MonitorFromPoint(POINT { x: 0, y: 0 }, MONITOR_DEFAULTTOPRIMARY)
            };
            let mut info = MONITORINFO {
                cbSize: std::mem::size_of::<MONITORINFO>() as u32,
                ..Default::default()
            };
            let work = if GetMonitorInfoW(monitor, &mut info).as_bool() {
                (
                    info.rcWork.left,
                    info.rcWork.top,
                    info.rcWork.right,
                    info.rcWork.bottom,
                )
            } else {
                (0, 0, 1920, 1080)
            };
            let mut dpi_x = 96u32;
            let mut dpi_y = 96u32;
            let dpi = if GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dpi_x, &mut dpi_y)
                .is_ok()
                && dpi_x > 0
            {
                dpi_x as f32 / 96.0
            } else {
                1.0
            };
            (work, dpi.clamp(1.0, 3.0))
        }
    }

    /// 离屏渲染 Toast 圆角胶囊至预乘 BGRA DIB（供窗口线程与单元测试复用）
    unsafe fn render_toast_to_dib(
        rt: &ID2D1DCRenderTarget,
        dwrite: &IDWriteFactory,
        payload: &ToastPayload,
        scale: f32,
        work_w: i32,
    ) -> Option<DibBuffer> {
        let font_family = if payload.font_family.trim().is_empty() {
            "Microsoft YaHei"
        } else {
            payload.font_family.trim()
        };
        let font_px = (payload.font_size.max(10.0) * scale).round();
        let family_w = to_wide(font_family);
        let locale_w = to_wide("");
        let fmt = dwrite
            .CreateTextFormat(
                windows::core::PCWSTR(family_w.as_ptr()),
                None,
                DWRITE_FONT_WEIGHT_SEMI_BOLD,
                DWRITE_FONT_STYLE_NORMAL,
                DWRITE_FONT_STRETCH_NORMAL,
                font_px,
                windows::core::PCWSTR(locale_w.as_ptr()),
            )
            .ok()?;
        let _ = fmt.SetWordWrapping(DWRITE_WORD_WRAPPING_WRAP);
        let _ = fmt.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER);
        let _ = fmt.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER);

        let max_text_w = (440.0 * scale)
            .min((work_w as f32 * 0.72).max(200.0))
            .max(120.0);
        let msg_w = to_wide(&payload.message);
        let msg_slice = &msg_w[..msg_w.len().saturating_sub(1)];
        let layout = dwrite
            .CreateTextLayout(msg_slice, &fmt, max_text_w, 400.0 * scale)
            .ok()?;
        let mut metrics = DWRITE_TEXT_METRICS::default();
        layout.GetMetrics(&mut metrics).ok()?;

        let pad_x = (18.0 * scale).round();
        let pad_y = (11.0 * scale).round();
        let shadow_margin = (8.0 * scale).round();

        let text_w = metrics.widthIncludingTrailingWhitespace.ceil().max(24.0);
        let text_h = metrics.height.ceil().max(font_px);
        let pill_w = (text_w + pad_x * 2.0).ceil();
        let pill_h = (text_h + pad_y * 2.0).ceil();
        let win_w = (pill_w + shadow_margin * 2.0).ceil() as i32;
        let win_h = (pill_h + shadow_margin * 2.0).ceil() as i32;

        let mut dib = DibBuffer::new(win_w, win_h)?;
        dib.clear();

        let bind_rect = RECT {
            left: 0,
            top: 0,
            right: win_w,
            bottom: win_h,
        };
        if rt.BindDC(dib.dc, &bind_rect).is_err() {
            return None;
        }
        rt.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
        rt.SetAntialiasMode(D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
        rt.BeginDraw();
        rt.Clear(Some(&D2D1_COLOR_F {
            r: 0.0,
            g: 0.0,
            b: 0.0,
            a: 0.0,
        }));

        let radius = (10.0 * scale).round();
        let left = shadow_margin;
        let top = shadow_margin;
        let right = shadow_margin + pill_w;
        let bottom = shadow_margin + pill_h;

        // 3 层柔和圆角阴影（无锯齿、轻量通透）
        for i in (1..=3).rev() {
            let spread = i as f32 * 2.0 * scale;
            let y_off = i as f32 * 1.1 * scale;
            let alpha = 0.08 / i as f32;
            if let Ok(sb) = rt.CreateSolidColorBrush(
                &D2D1_COLOR_F {
                    r: 0.0,
                    g: 0.0,
                    b: 0.0,
                    a: alpha,
                },
                None,
            ) {
                let srect = D2D1_ROUNDED_RECT {
                    rect: D2D_RECT_F {
                        left: left - spread,
                        top: top - spread * 0.5 + y_off,
                        right: right + spread,
                        bottom: bottom + spread + y_off,
                    },
                    radiusX: radius + spread,
                    radiusY: radius + spread,
                };
                rt.FillRoundedRectangle(&srect, &sb);
            }
        }

        let pill_rect = D2D1_ROUNDED_RECT {
            rect: D2D_RECT_F {
                left: left + 0.5,
                top: top + 0.5,
                right: right - 0.5,
                bottom: bottom - 0.5,
            },
            radiusX: radius,
            radiusY: radius,
        };
        if let Ok(bg_brush) = rt.CreateSolidColorBrush(&rgb_to_d2d(payload.bg_rgb, 0.96), None) {
            rt.FillRoundedRectangle(&pill_rect, &bg_brush);
        }
        if let Ok(border_brush) =
            rt.CreateSolidColorBrush(&rgb_to_d2d(payload.border_rgb, 0.92), None)
        {
            rt.DrawRoundedRectangle(&pill_rect, &border_brush, (1.25 * scale).max(1.0), None);
        }
        if let Ok(text_brush) = rt.CreateSolidColorBrush(&rgb_to_d2d(payload.text_rgb, 1.0), None) {
            // 将文本垂直/水平居中于胶囊内部区域
            let draw_x = left + pad_x + (pill_w - pad_x * 2.0 - max_text_w) * 0.5;
            let draw_y = top + pad_y + (text_h - 400.0 * scale) * 0.5;
            rt.DrawTextLayout(
                windows_numerics::Vector2 {
                    X: draw_x,
                    Y: draw_y,
                },
                &layout,
                &text_brush,
                D2D1_DRAW_TEXT_OPTIONS_NONE,
            );
        }

        if rt.EndDraw(None, None).is_err() {
            return None;
        }
        Some(dib)
    }

    struct ToastWindowState {
        hwnd: HWND,
        _d2d_factory: ID2D1Factory,
        rt: ID2D1DCRenderTarget,
        dwrite: IDWriteFactory,
        rx: std::sync::mpsc::Receiver<ToastCmd>,
        dib: Option<DibBuffer>,
        pos: (i32, i32),
        phase: FadePhase,
        phase_started: Instant,
        hold_ms: u32,
        last_alpha: u8,
    }

    impl ToastWindowState {
        unsafe fn push_layered_alpha(&mut self, alpha: u8) {
            let Some(ref dib) = self.dib else {
                return;
            };
            let dst = POINT {
                x: self.pos.0,
                y: self.pos.1,
            };
            let size = SIZE {
                cx: dib.width,
                cy: dib.height,
            };
            let src = POINT { x: 0, y: 0 };
            let blend = BLENDFUNCTION {
                BlendOp: AC_SRC_OVER as u8,
                BlendFlags: 0,
                SourceConstantAlpha: alpha,
                AlphaFormat: AC_SRC_ALPHA as u8,
            };
            let _ = UpdateLayeredWindow(
                self.hwnd,
                None,
                Some(&dst),
                Some(&size),
                Some(dib.dc),
                Some(&src),
                COLORREF(0),
                Some(&blend),
                ULW_ALPHA,
            );
            self.last_alpha = alpha;
        }

        unsafe fn show_payload(&mut self, payload: ToastPayload) {
            let _ = KillTimer(Some(self.hwnd), TIMER_FADE);
            let _ = KillTimer(Some(self.hwnd), TIMER_HOLD);

            let (work, scale) = query_monitor_work_and_dpi(payload.anchor_hwnd);
            let work_w = (work.2 - work.0).max(1);
            let Some(dib) = render_toast_to_dib(&self.rt, &self.dwrite, &payload, scale, work_w)
            else {
                return;
            };
            self.pos =
                compute_screen_center_rect(work.0, work.1, work.2, work.3, dib.width, dib.height);
            self.hold_ms = payload
                .duration_ms
                .saturating_sub((FADE_IN_MS + FADE_OUT_MS) as u32)
                .max(800);
            self.dib = Some(dib);

            let _ = SetWindowPos(
                self.hwnd,
                Some(HWND_TOPMOST),
                self.pos.0,
                self.pos.1,
                self.dib.as_ref().map(|d| d.width).unwrap_or(1),
                self.dib.as_ref().map(|d| d.height).unwrap_or(1),
                SWP_NOACTIVATE | SWP_SHOWWINDOW,
            );
            let _ = ShowWindow(self.hwnd, SW_SHOWNA);
            self.push_layered_alpha(1);
            self.phase = FadePhase::FadingIn;
            self.phase_started = Instant::now();
            let _ = SetTimer(Some(self.hwnd), TIMER_FADE, 16, None);
        }

        unsafe fn hide_now(&mut self) {
            let _ = KillTimer(Some(self.hwnd), TIMER_FADE);
            let _ = KillTimer(Some(self.hwnd), TIMER_HOLD);
            let _ = ShowWindow(self.hwnd, SW_HIDE);
            self.dib = None;
            self.phase = FadePhase::Hidden;
            self.last_alpha = 0;
        }

        unsafe fn handle_timer(&mut self, timer_id: usize) {
            match (self.phase, timer_id) {
                (FadePhase::FadingIn, TIMER_FADE) => {
                    let t = (self.phase_started.elapsed().as_secs_f32() * 1000.0 / FADE_IN_MS)
                        .clamp(0.0, 1.0);
                    let eased = 1.0 - (1.0 - t).powi(3);
                    let alpha = (eased * 255.0).round().clamp(0.0, 255.0) as u8;
                    if alpha != self.last_alpha {
                        self.push_layered_alpha(alpha);
                    }
                    if t >= 1.0 {
                        let _ = KillTimer(Some(self.hwnd), TIMER_FADE);
                        self.phase = FadePhase::Holding;
                        let _ = SetTimer(Some(self.hwnd), TIMER_HOLD, self.hold_ms, None);
                    }
                }
                (FadePhase::Holding, TIMER_HOLD) => {
                    let _ = KillTimer(Some(self.hwnd), TIMER_HOLD);
                    self.phase = FadePhase::FadingOut;
                    self.phase_started = Instant::now();
                    let _ = SetTimer(Some(self.hwnd), TIMER_FADE, 16, None);
                }
                (FadePhase::FadingOut, TIMER_FADE) => {
                    let t = (self.phase_started.elapsed().as_secs_f32() * 1000.0 / FADE_OUT_MS)
                        .clamp(0.0, 1.0);
                    let eased = (1.0 - t).powi(2);
                    let alpha = (eased * 255.0).round().clamp(0.0, 255.0) as u8;
                    if alpha != self.last_alpha {
                        self.push_layered_alpha(alpha);
                    }
                    if t >= 1.0 {
                        self.hide_now();
                    }
                }
                _ => {
                    let _ = KillTimer(Some(self.hwnd), timer_id);
                }
            }
        }
    }

    thread_local! {
        static TOAST_STATE: RefCell<Option<ToastWindowState>> = const { RefCell::new(None) };
    }

    unsafe extern "system" fn toast_wnd_proc(
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        match msg {
            WM_APP_CMD => {
                let mut should_quit = false;
                let mut pending_show: Option<ToastPayload> = None;
                let mut pending_hide = false;
                TOAST_STATE.with(|cell| {
                    if let Some(st) = cell.borrow_mut().as_mut() {
                        while let Ok(cmd) = st.rx.try_recv() {
                            match cmd {
                                ToastCmd::Show(p) => pending_show = Some(p),
                                ToastCmd::Hide => {
                                    pending_show = None;
                                    pending_hide = true;
                                }
                                ToastCmd::Shutdown => {
                                    should_quit = true;
                                    break;
                                }
                            }
                        }
                        if should_quit {
                            st.hide_now();
                        } else if let Some(p) = pending_show {
                            st.show_payload(p);
                        } else if pending_hide {
                            st.hide_now();
                        }
                    }
                });
                if should_quit {
                    let _ = DestroyWindow(hwnd);
                    PostQuitMessage(0);
                }
                LRESULT(0)
            }
            WM_TIMER => {
                TOAST_STATE.with(|cell| {
                    if let Some(st) = cell.borrow_mut().as_mut() {
                        st.handle_timer(wparam.0);
                    }
                });
                LRESULT(0)
            }
            _ => DefWindowProcW(hwnd, msg, wparam, lparam),
        }
    }

    pub fn run_toast_thread(rx: std::sync::mpsc::Receiver<ToastCmd>, hwnd_out: Arc<AtomicIsize>) {
        unsafe {
            let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
            let hinst = GetModuleHandleW(None).unwrap_or_default();
            let class_name = w!("FlashMusicScreenToastClass");
            let wc = WNDCLASSW {
                lpfnWndProc: Some(toast_wnd_proc),
                hInstance: hinst.into(),
                lpszClassName: class_name,
                ..Default::default()
            };
            let _ = RegisterClassW(&wc);

            let Ok(hwnd) = CreateWindowExW(
                WS_EX_LAYERED
                    | WS_EX_TRANSPARENT
                    | WS_EX_TOPMOST
                    | WS_EX_TOOLWINDOW
                    | WS_EX_NOACTIVATE,
                class_name,
                w!("FlashMusic Toast"),
                WS_POPUP,
                0,
                0,
                1,
                1,
                None,
                None,
                Some(hinst.into()),
                None,
            ) else {
                CoUninitialize();
                return;
            };

            let Ok(d2d_factory) =
                D2D1CreateFactory::<ID2D1Factory>(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)
            else {
                let _ = DestroyWindow(hwnd);
                CoUninitialize();
                return;
            };
            let rt_props = D2D1_RENDER_TARGET_PROPERTIES {
                r#type: D2D1_RENDER_TARGET_TYPE_DEFAULT,
                pixelFormat: D2D1_PIXEL_FORMAT {
                    format: DXGI_FORMAT_B8G8R8A8_UNORM,
                    alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
                },
                dpiX: 96.0,
                dpiY: 96.0,
                ..Default::default()
            };
            let Ok(rt) = d2d_factory.CreateDCRenderTarget(&rt_props) else {
                let _ = DestroyWindow(hwnd);
                CoUninitialize();
                return;
            };
            let Ok(dwrite) = DWriteCreateFactory::<IDWriteFactory>(DWRITE_FACTORY_TYPE_SHARED)
            else {
                let _ = DestroyWindow(hwnd);
                CoUninitialize();
                return;
            };

            TOAST_STATE.with(|cell| {
                *cell.borrow_mut() = Some(ToastWindowState {
                    hwnd,
                    _d2d_factory: d2d_factory,
                    rt,
                    dwrite,
                    rx,
                    dib: None,
                    pos: (0, 0),
                    phase: FadePhase::Hidden,
                    phase_started: Instant::now(),
                    hold_ms: 3000,
                    last_alpha: 0,
                });
            });

            hwnd_out.store(hwnd.0 as isize, Ordering::Release);
            // 线程启动前可能已有 Show/Shutdown 指令排队，立刻唤醒一次
            let _ = windows::Win32::UI::WindowsAndMessaging::PostMessageW(
                Some(hwnd),
                WM_APP_CMD,
                WPARAM(0),
                LPARAM(0),
            );

            let mut msg = MSG::default();
            while GetMessageW(&mut msg, None, 0, 0).as_bool() {
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }

            hwnd_out.store(0, Ordering::Release);
            TOAST_STATE.with(|cell| {
                *cell.borrow_mut() = None;
            });
            CoUninitialize();
        }
    }

    #[cfg(test)]
    pub(super) fn test_render_dib_pixels(payload: &ToastPayload) -> Option<(i32, i32, Vec<u8>)> {
        unsafe {
            let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
            let d2d_factory =
                D2D1CreateFactory::<ID2D1Factory>(D2D1_FACTORY_TYPE_SINGLE_THREADED, None).ok()?;
            let rt_props = D2D1_RENDER_TARGET_PROPERTIES {
                r#type: D2D1_RENDER_TARGET_TYPE_DEFAULT,
                pixelFormat: D2D1_PIXEL_FORMAT {
                    format: DXGI_FORMAT_B8G8R8A8_UNORM,
                    alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
                },
                dpiX: 96.0,
                dpiY: 96.0,
                ..Default::default()
            };
            let rt = d2d_factory.CreateDCRenderTarget(&rt_props).ok()?;
            let dwrite = DWriteCreateFactory::<IDWriteFactory>(DWRITE_FACTORY_TYPE_SHARED).ok()?;
            let dib = render_toast_to_dib(&rt, &dwrite, payload, 1.0, 1280)?;
            let len = (dib.width as usize) * (dib.height as usize) * 4;
            let bytes = std::slice::from_raw_parts(dib.bits, len).to_vec();
            let res = (dib.width, dib.height, bytes);
            drop(dib);
            CoUninitialize();
            Some(res)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compute_screen_center_rect_centers_inside_work_area_and_clamps() {
        // 主屏 1920x1040（排除底部 40px 任务栏）
        assert_eq!(
            compute_screen_center_rect(0, 0, 1920, 1040, 320, 60),
            (800, 490)
        );
        // 负坐标副屏
        assert_eq!(
            compute_screen_center_rect(-1920, -200, 0, 880, 400, 80),
            (-1160, 300)
        );
        // 尺寸超出工作区时夹紧到左上角
        assert_eq!(
            compute_screen_center_rect(100, 50, 300, 150, 500, 300),
            (100, 50)
        );
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn toast_d2d_renders_visible_pixels() {
        let payload = ToastPayload {
            message: "已保存外观方案 FlashMusic".to_string(),
            bg_rgb: (49, 50, 68),
            text_rgb: (224, 224, 224),
            border_rgb: (16, 185, 129),
            font_family: "Microsoft YaHei".to_string(),
            font_size: 13.0,
            duration_ms: 3500,
            anchor_hwnd: 0,
        };
        let (w, h, bytes) = imp::test_render_dib_pixels(&payload).expect("D2D 渲染 Toast 失败");
        assert!(w > 80 && h > 30);
        // 四角最外像素应保持透明
        let corner_alpha = bytes[3];
        assert!(corner_alpha < 20, "左上角不应有不透明底色: {corner_alpha}");
        // 胶囊正中心区域应有高不透明度背景与文字
        let cx = (w / 2) as usize;
        let cy = (h / 2) as usize;
        let center_alpha = bytes[(cy * w as usize + cx) * 4 + 3];
        assert!(
            center_alpha > 200,
            "胶囊中心像素应高度不透明: {center_alpha}"
        );
    }
}
