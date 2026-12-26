//! Win32 分层透明桌面歌词窗口（WS_EX_LAYERED + Direct2D + DirectWrite 灰度抗锯齿 + UpdateLayeredWindow）

use tokio::sync::mpsc;

/// 桌面歌词推送快照（从主应用状态同步到独立 Win32 渲染线程）
#[derive(Debug, Clone, PartialEq)]
pub struct DesktopLyricsSnapshot {
    pub track_id: String,
    pub track_title: String,
    pub has_lyrics: bool,
    pub cur_time_ms: i64,
    pub cur_text: String,
    pub next_text: String,
    /// 当前句双色扫描初始进度（0.0 ~ 1.0）
    pub fill_progress: f32,
    /// 当前句持续时长（毫秒，用于桌面歌词线程独立本地推演扫词进度，免主窗口高频心跳）
    pub line_duration_ms: u32,
    /// 当前是否正在播放（暂停时停用本地扫词定时器，零 CPU）
    pub is_playing: bool,
    pub font_size: u32,
    pub font_family: String,
    pub is_dark: bool,
    pub brand_from_rgb: (u8, u8, u8),
    pub brand_to_rgb: (u8, u8, u8),
    /// 主题声明的未唱歌词 RGB 覆写（跟随主题时生效，严禁描边或阴影）
    pub unplayed_rgb: Option<(u8, u8, u8)>,
}

/// 桌面歌词窗口发回主应用的事件
#[derive(Debug, Clone, Copy)]
pub enum DesktopLyricsEvent {
    /// 用户拖动结束后回报最新物理屏幕坐标
    PositionChanged { x: i32, y: i32 },
    /// 用户按 Alt+F4 关闭歌词窗（仅隐藏并同步取消开关）
    ClosedByUser,
}

#[derive(Debug, Clone)]
enum DesktopLyricsCmd {
    SetVisible(bool),
    SetUnlocked(bool),
    UpdateSnapshot(DesktopLyricsSnapshot),
    Shutdown,
}

/// 桌面歌词控制器（驻留主线程，向独立 Win32 分层窗口线程投递指令）
pub struct DesktopLyricsHandle {
    tx: std::sync::mpsc::Sender<DesktopLyricsCmd>,
    #[cfg(target_os = "windows")]
    hwnd_raw: std::sync::Arc<std::sync::atomic::AtomicIsize>,
}

impl DesktopLyricsHandle {
    /// 启动独立桌面歌词 Win32 线程，返回控制器与回传事件通道
    pub fn spawn(
        initial_pos: Option<(i32, i32)>,
        initial_visible: bool,
    ) -> (Self, mpsc::UnboundedReceiver<DesktopLyricsEvent>) {
        let (cmd_tx, cmd_rx) = std::sync::mpsc::channel();
        let (ev_tx, ev_rx) = mpsc::unbounded_channel();

        #[cfg(target_os = "windows")]
        let hwnd_raw = std::sync::Arc::new(std::sync::atomic::AtomicIsize::new(0));
        #[cfg(target_os = "windows")]
        let hwnd_clone = hwnd_raw.clone();

        #[cfg(target_os = "windows")]
        std::thread::spawn(move || {
            imp::run_window_thread(initial_pos, initial_visible, cmd_rx, ev_tx, hwnd_clone);
        });

        #[cfg(not(target_os = "windows"))]
        let _ = (initial_pos, initial_visible, cmd_rx, ev_tx);

        (
            Self {
                tx: cmd_tx,
                #[cfg(target_os = "windows")]
                hwnd_raw,
            },
            ev_rx,
        )
    }

    fn wake(&self) {
        #[cfg(target_os = "windows")]
        {
            let h = self.hwnd_raw.load(std::sync::atomic::Ordering::Acquire);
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
    }

    pub fn set_visible(&self, visible: bool) {
        let _ = self.tx.send(DesktopLyricsCmd::SetVisible(visible));
        self.wake();
    }

    pub fn set_unlocked(&self, unlocked: bool) {
        let _ = self.tx.send(DesktopLyricsCmd::SetUnlocked(unlocked));
        self.wake();
    }

    pub fn update_snapshot(&self, snapshot: DesktopLyricsSnapshot) {
        let _ = self.tx.send(DesktopLyricsCmd::UpdateSnapshot(snapshot));
        self.wake();
    }

    pub fn shutdown(&self) {
        let _ = self.tx.send(DesktopLyricsCmd::Shutdown);
        self.wake();
    }
}

impl Drop for DesktopLyricsHandle {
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
        D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_COLOR_F, D2D1_GRADIENT_STOP, D2D1_PIXEL_FORMAT,
        D2D_RECT_F,
    };
    use windows::Win32::Graphics::Direct2D::{
        D2D1CreateFactory, ID2D1DCRenderTarget, ID2D1Factory, ID2D1StrokeStyle,
        D2D1_ANTIALIAS_MODE_PER_PRIMITIVE, D2D1_DASH_STYLE_DASH, D2D1_EXTEND_MODE_CLAMP,
        D2D1_FACTORY_TYPE_SINGLE_THREADED, D2D1_GAMMA_2_2, D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES,
        D2D1_RENDER_TARGET_PROPERTIES, D2D1_RENDER_TARGET_TYPE_DEFAULT,
        D2D1_STROKE_STYLE_PROPERTIES, D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE,
    };
    use windows::Win32::Graphics::DirectWrite::{
        DWriteCreateFactory, IDWriteFactory, IDWriteTextFormat, DWRITE_FACTORY_TYPE_SHARED,
        DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_WEIGHT_NORMAL,
        DWRITE_FONT_WEIGHT_SEMI_BOLD, DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
        DWRITE_TEXT_ALIGNMENT_CENTER, DWRITE_TEXT_METRICS, DWRITE_WORD_WRAPPING_NO_WRAP,
    };
    use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
    use windows::Win32::Graphics::Gdi::{
        CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, SelectObject, AC_SRC_ALPHA,
        AC_SRC_OVER, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, BLENDFUNCTION, DIB_RGB_COLORS, HBITMAP,
        HDC, HGDIOBJ,
    };
    use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED};
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows::Win32::UI::HiDpi::GetDpiForWindow;
    use windows::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetMessageW,
        GetSystemMetrics, GetWindowRect, KillTimer, LoadCursorW, PostMessageW, PostQuitMessage,
        RegisterClassW, SetCursor, SetTimer, SetWindowLongPtrW, SetWindowPos, ShowWindow,
        SystemParametersInfoW, TranslateMessage, UpdateLayeredWindow, GWL_EXSTYLE, HTCAPTION,
        HWND_TOPMOST, IDC_ARROW, IDC_SIZEALL, MSG, SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN,
        SM_XVIRTUALSCREEN, SM_YVIRTUALSCREEN, SPI_GETWORKAREA, SWP_FRAMECHANGED, SWP_NOACTIVATE,
        SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER, SWP_SHOWWINDOW, SW_HIDE, SW_SHOWNA,
        SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS, ULW_ALPHA, WM_APP, WM_CLOSE, WM_CONTEXTMENU,
        WM_DPICHANGED, WM_EXITSIZEMOVE, WM_LBUTTONDOWN, WM_NCHITTEST, WM_NCLBUTTONDOWN,
        WM_NCRBUTTONUP, WM_SETCURSOR, WM_SETTINGCHANGE, WM_TIMER, WNDCLASSW, WS_EX_LAYERED,
        WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_EX_TRANSPARENT, WS_POPUP,
    };

    pub const WM_APP_CMD: u32 = WM_APP + 101;
    const TIMER_ROLL: usize = 1;
    const TIMER_SWEEP: usize = 2;
    const LOGICAL_W: f32 = 720.0;
    const LOGICAL_H: f32 = 132.0;

    struct ComGuard {
        initialized: bool,
    }

    impl ComGuard {
        fn init_sta() -> Self {
            // S_OK (0) 与 S_FALSE (1) 均增加 COM 引用计数，必须在作用域末尾（全部 COM 对象释放后）配对释放
            let hr = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
            Self {
                initialized: hr.is_ok(),
            }
        }
    }

    impl Drop for ComGuard {
        fn drop(&mut self) {
            if self.initialized {
                unsafe { CoUninitialize() };
            }
        }
    }

    struct CachedKaraokeLayout {
        text: String,
        font_size: u32,
        font_family: String,
        layout_w_bits: u32,
        height_bits: u32,
        layout: windows::Win32::Graphics::DirectWrite::IDWriteTextLayout,
        text_left: f32,
        text_w: f32,
    }

    struct CachedKaraokeBrushes {
        from_key: [u32; 4],
        to_key: [u32; 4],
        start_x_bits: u32,
        end_x_bits: u32,
        brush: windows::Win32::Graphics::Direct2D::ID2D1LinearGradientBrush,
    }

    struct CachedSolidBrush {
        color_key: [u32; 4],
        brush: windows::Win32::Graphics::Direct2D::ID2D1SolidColorBrush,
    }

    struct WindowCtx {
        hwnd: HWND,
        hwnd_out: Arc<AtomicIsize>,
        cmd_rx: std::sync::mpsc::Receiver<DesktopLyricsCmd>,
        ev_tx: mpsc::UnboundedSender<DesktopLyricsEvent>,
        visible: bool,
        unlocked: bool,
        dpi_scale: f32,
        phys_w: i32,
        phys_h: i32,
        snapshot: DesktopLyricsSnapshot,
        snap_received_at: Instant,
        sweep_timer_active: bool,
        last_line_key: String,
        leaving_lines: Option<(String, String)>,
        roll_started_at: Option<Instant>,
        _d2d_factory: ID2D1Factory,
        dwrite_factory: IDWriteFactory,
        rt: ID2D1DCRenderTarget,
        dash_style: Option<ID2D1StrokeStyle>,
        cached_font_size: u32,
        cached_font_family: String,
        fmt_cur: Option<IDWriteTextFormat>,
        fmt_next: Option<IDWriteTextFormat>,
        fmt_idle: Option<IDWriteTextFormat>,
        karaoke_layout: Option<CachedKaraokeLayout>,
        karaoke_grad_brush: Option<CachedKaraokeBrushes>,
        pending_brush: Option<CachedSolidBrush>,
        plain_brush: Option<windows::Win32::Graphics::Direct2D::ID2D1SolidColorBrush>,
        mem_dc: HDC,
        dib: HBITMAP,
        old_obj: HGDIOBJ,
    }

    enum PendingWinAction {
        SetVisible(bool),
        SetUnlocked(bool),
        Shutdown,
    }

    thread_local! {
        static CTX: RefCell<Option<WindowCtx>> = const { RefCell::new(None) };
        /// 独立存储解锁态，避免 WM_NCHITTEST/WM_SETCURSOR/WM_LBUTTONDOWN 重入借用 CTX 导致 panic
        static UNLOCKED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    }

    fn to_wide(s: &str) -> Vec<u16> {
        OsStr::new(s).encode_wide().chain(Some(0)).collect()
    }

    fn create_dib_surface(w: i32, h: i32) -> Option<(HDC, HBITMAP, HGDIOBJ)> {
        unsafe {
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
            let mut bits: *mut core::ffi::c_void = std::ptr::null_mut();
            let Ok(dib) = CreateDIBSection(Some(dc), &bmi, DIB_RGB_COLORS, &mut bits, None, 0)
            else {
                let _ = DeleteDC(dc);
                return None;
            };
            let old = SelectObject(dc, dib.into());
            Some((dc, dib, old))
        }
    }

    fn make_text_format(
        dwrite: &IDWriteFactory,
        font_family: &str,
        size_px: f32,
        semibold: bool,
    ) -> Option<IDWriteTextFormat> {
        unsafe {
            let weight = if semibold {
                DWRITE_FONT_WEIGHT_SEMI_BOLD
            } else {
                DWRITE_FONT_WEIGHT_NORMAL
            };
            let family = if font_family.trim().is_empty() {
                "Microsoft YaHei"
            } else {
                font_family.trim()
            };
            let family_w = to_wide(family);
            let fmt = dwrite
                .CreateTextFormat(
                    windows::core::PCWSTR(family_w.as_ptr()),
                    None,
                    weight,
                    DWRITE_FONT_STYLE_NORMAL,
                    DWRITE_FONT_STRETCH_NORMAL,
                    size_px.max(8.0),
                    w!("zh-CN"),
                )
                .ok()?;
            let _ = fmt.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER);
            let _ = fmt.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER);
            let _ = fmt.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP);
            Some(fmt)
        }
    }

    impl WindowCtx {
        fn ensure_text_formats(&mut self) {
            let fs_u32 = self.snapshot.font_size;
            let fam = if self.snapshot.font_family.trim().is_empty() {
                "Microsoft YaHei".to_string()
            } else {
                self.snapshot.font_family.trim().to_string()
            };
            if self.cached_font_size == fs_u32
                && self.cached_font_family == fam
                && self.fmt_cur.is_some()
            {
                return;
            }
            let dpi = self.dpi_scale;
            let fs = fs_u32 as f32;
            let font_px = (fs * dpi).round();
            let next_px = (fs * 0.62 * dpi).round();
            let idle_px = (fs * 0.75 * dpi).round();
            self.fmt_cur = make_text_format(&self.dwrite_factory, &fam, font_px, true);
            self.fmt_next = make_text_format(&self.dwrite_factory, &fam, next_px, false);
            self.fmt_idle = make_text_format(&self.dwrite_factory, &fam, idle_px, false);
            self.cached_font_size = fs_u32;
            self.cached_font_family = fam;
        }

        fn sync_sweep_timer(&mut self) {
            let need = self.visible
                && self.snapshot.has_lyrics
                && self.snapshot.is_playing
                && self.snapshot.line_duration_ms > 0
                && self.effective_fill_progress() < 1.0;
            unsafe {
                if need && !self.sweep_timer_active {
                    let _ = SetTimer(Some(self.hwnd), TIMER_SWEEP, 50, None);
                    self.sweep_timer_active = true;
                } else if !need && self.sweep_timer_active {
                    let _ = KillTimer(Some(self.hwnd), TIMER_SWEEP);
                    self.sweep_timer_active = false;
                }
            }
        }

        fn effective_fill_progress(&self) -> f32 {
            let base = self.snapshot.fill_progress.clamp(0.0, 1.0);
            if !self.snapshot.is_playing || self.snapshot.line_duration_ms == 0 {
                return base;
            }
            let elapsed_ms = self.snap_received_at.elapsed().as_secs_f32() * 1000.0;
            let delta = elapsed_ms / (self.snapshot.line_duration_ms as f32).max(1.0);
            (base + delta).clamp(0.0, 1.0)
        }

        fn render(&mut self) {
            if !self.visible {
                return;
            }
            self.ensure_text_formats();
            let rect = RECT {
                left: 0,
                top: 0,
                right: self.phys_w,
                bottom: self.phys_h,
            };
            unsafe {
                if self.rt.BindDC(self.mem_dc, &rect).is_err() {
                    return;
                }
                self.rt.BeginDraw();
                self.rt
                    .SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
                self.rt.Clear(Some(&D2D1_COLOR_F {
                    r: 0.0,
                    g: 0.0,
                    b: 0.0,
                    a: 0.0,
                }));

                let w = self.phys_w as f32;
                let h = self.phys_h as f32;
                let dpi = self.dpi_scale;
                let fs = self.snapshot.font_size as f32;

                // 所有派生字号与位移一律取整数像素，杜绝半像素发糊
                let font_px = (fs * dpi).round();
                let next_px = (fs * 0.62 * dpi).round();
                let roll_dist = ((fs * 1.3 + 4.0) * dpi).round();

                // 解锁调整态：微透明底 + 虚线边框 + 右上角 "↔" 提示
                if self.unlocked {
                    if let Ok(bg_brush) = self.rt.CreateSolidColorBrush(
                        &D2D1_COLOR_F {
                            r: 0.08,
                            g: 0.08,
                            b: 0.12,
                            a: 0.25,
                        },
                        None,
                    ) {
                        self.rt.FillRectangle(
                            &D2D_RECT_F {
                                left: 2.0,
                                top: 2.0,
                                right: w - 2.0,
                                bottom: h - 2.0,
                            },
                            &bg_brush,
                        );
                    }
                    if let Ok(border_brush) = self.rt.CreateSolidColorBrush(
                        &D2D1_COLOR_F {
                            r: 1.0,
                            g: 1.0,
                            b: 1.0,
                            a: 0.35,
                        },
                        None,
                    ) {
                        self.rt.DrawRectangle(
                            &D2D_RECT_F {
                                left: 2.5,
                                top: 2.5,
                                right: w - 2.5,
                                bottom: h - 2.5,
                            },
                            &border_brush,
                            1.0,
                            self.dash_style.as_ref(),
                        );
                        if let Some(badge_fmt) = make_text_format(
                            &self.dwrite_factory,
                            "Microsoft YaHei",
                            (14.0 * dpi).round(),
                            false,
                        ) {
                            let badge = to_wide("↔");
                            self.rt.DrawText(
                                &badge[..badge.len().saturating_sub(1)],
                                &badge_fmt,
                                &D2D_RECT_F {
                                    left: w - 28.0 * dpi,
                                    top: 4.0 * dpi,
                                    right: w - 8.0 * dpi,
                                    bottom: 24.0 * dpi,
                                },
                                &border_brush,
                                windows::Win32::Graphics::Direct2D::D2D1_DRAW_TEXT_OPTIONS_NONE,
                                windows::Win32::Graphics::DirectWrite::DWRITE_MEASURING_MODE_NATURAL,
                            );
                        }
                    }
                }

                let (fr, fg, fb) = self.snapshot.brand_from_rgb;
                let sung_from_col = D2D1_COLOR_F {
                    r: fr as f32 / 255.0,
                    g: fg as f32 / 255.0,
                    b: fb as f32 / 255.0,
                    a: 1.0,
                };
                let (br, bg, bb) = self.snapshot.brand_to_rgb;
                let sung_col = D2D1_COLOR_F {
                    r: br as f32 / 255.0,
                    g: bg as f32 / 255.0,
                    b: bb as f32 / 255.0,
                    a: 1.0,
                };
                let mut pending_col = if self.snapshot.is_dark {
                    D2D1_COLOR_F {
                        r: 1.0,
                        g: 1.0,
                        b: 1.0,
                        a: 0.78,
                    }
                } else {
                    D2D1_COLOR_F {
                        r: 38.0 / 255.0,
                        g: 38.0 / 255.0,
                        b: 44.0 / 255.0,
                        a: 0.72,
                    }
                };
                if let Some((ur, ug, ub)) = self.snapshot.unplayed_rgb {
                    pending_col.r = ur as f32 / 255.0;
                    pending_col.g = ug as f32 / 255.0;
                    pending_col.b = ub as f32 / 255.0;
                }
                let idle_col = if self.snapshot.is_dark {
                    D2D1_COLOR_F {
                        r: 1.0,
                        g: 1.0,
                        b: 1.0,
                        a: 0.82,
                    }
                } else {
                    D2D1_COLOR_F {
                        r: 38.0 / 255.0,
                        g: 38.0 / 255.0,
                        b: 44.0 / 255.0,
                        a: 0.80,
                    }
                };

                if !self.snapshot.has_lyrics {
                    // 无歌词时居中显示当前歌曲标题（或 FlashMusic）
                    let title = if self.snapshot.track_title.is_empty() {
                        "FlashMusic"
                    } else {
                        &self.snapshot.track_title
                    };
                    if let (Some(fmt), Ok(brush)) = (
                        self.fmt_idle.as_ref(),
                        self.rt.CreateSolidColorBrush(&idle_col, None),
                    ) {
                        let wide = to_wide(title);
                        self.rt.DrawText(
                            &wide[..wide.len().saturating_sub(1)],
                            fmt,
                            &D2D_RECT_F {
                                left: 12.0,
                                top: 0.0,
                                right: w - 12.0,
                                bottom: h,
                            },
                            &brush,
                            windows::Win32::Graphics::Direct2D::D2D1_DRAW_TEXT_OPTIONS_NONE,
                            windows::Win32::Graphics::DirectWrite::DWRITE_MEASURING_MODE_NATURAL,
                        );
                    }
                } else {
                    // 计算 360ms 上卷动画进度
                    let anim_p = if let Some(started) = self.roll_started_at {
                        let raw = (started.elapsed().as_secs_f32() / 0.36).clamp(0.0, 1.0);
                        if raw >= 1.0 {
                            self.roll_started_at = None;
                            self.leaving_lines = None;
                            let _ = KillTimer(Some(self.hwnd), TIMER_ROLL);
                            1.0
                        } else {
                            1.0 - (1.0 - raw).powi(3)
                        }
                    } else {
                        1.0
                    };

                    let cur_slot_h = (font_px * 1.35).round();
                    let next_slot_h = (next_px * 1.4).round();
                    let cur_top_base = ((h - cur_slot_h - next_slot_h) * 0.5).round();
                    let next_top_base = cur_top_base + cur_slot_h;

                    // 绘制退场旧两行
                    if anim_p < 1.0 {
                        if let Some((old_cur, old_next)) = self.leaving_lines.clone() {
                            let dy = (-roll_dist * anim_p).round();
                            let alpha = (1.0 - anim_p).clamp(0.0, 1.0);
                            self.draw_plain_line(
                                &old_cur,
                                font_px,
                                true,
                                cur_top_base + dy,
                                cur_slot_h,
                                w,
                                D2D1_COLOR_F {
                                    a: sung_col.a * alpha,
                                    ..sung_col
                                },
                            );
                            if !old_next.is_empty() {
                                self.draw_plain_line(
                                    &old_next,
                                    next_px,
                                    false,
                                    next_top_base + dy,
                                    next_slot_h,
                                    w,
                                    D2D1_COLOR_F {
                                        a: pending_col.a * alpha,
                                        ..pending_col
                                    },
                                );
                            }
                        }
                    }

                    // 绘制入场/当前两行（当前句双色硬边界连续扫描）
                    let enter_dy = if anim_p < 1.0 {
                        (roll_dist * (1.0 - anim_p)).round()
                    } else {
                        0.0
                    };
                    let enter_alpha = anim_p.clamp(0.0, 1.0);

                    let fill_now = self.effective_fill_progress();
                    if fill_now >= 1.0 && self.sweep_timer_active {
                        let _ = KillTimer(Some(self.hwnd), TIMER_SWEEP);
                        self.sweep_timer_active = false;
                    }
                    self.draw_karaoke_line(
                        &self.snapshot.cur_text.clone(),
                        font_px,
                        cur_top_base + enter_dy,
                        cur_slot_h,
                        w,
                        fill_now,
                        D2D1_COLOR_F {
                            a: sung_from_col.a * enter_alpha,
                            ..sung_from_col
                        },
                        D2D1_COLOR_F {
                            a: sung_col.a * enter_alpha,
                            ..sung_col
                        },
                        D2D1_COLOR_F {
                            a: pending_col.a * enter_alpha,
                            ..pending_col
                        },
                    );

                    if !self.snapshot.next_text.is_empty() {
                        self.draw_plain_line(
                            &self.snapshot.next_text.clone(),
                            next_px,
                            false,
                            next_top_base + enter_dy,
                            next_slot_h,
                            w,
                            D2D1_COLOR_F {
                                a: pending_col.a * enter_alpha,
                                ..pending_col
                            },
                        );
                    }
                }

                let _ = self.rt.EndDraw(None, None);

                let pt_src = POINT { x: 0, y: 0 };
                let size = SIZE {
                    cx: self.phys_w,
                    cy: self.phys_h,
                };
                let blend = BLENDFUNCTION {
                    BlendOp: AC_SRC_OVER as u8,
                    BlendFlags: 0,
                    SourceConstantAlpha: 255,
                    AlphaFormat: AC_SRC_ALPHA as u8,
                };
                let _ = UpdateLayeredWindow(
                    self.hwnd,
                    None,
                    None,
                    Some(&size),
                    Some(self.mem_dc),
                    Some(&pt_src),
                    COLORREF(0),
                    Some(&blend),
                    ULW_ALPHA,
                );
            }
        }

        #[allow(clippy::too_many_arguments)]
        unsafe fn draw_plain_line(
            &mut self,
            text: &str,
            _size_px: f32,
            semibold: bool,
            top: f32,
            height: f32,
            width: f32,
            color: D2D1_COLOR_F,
        ) {
            if text.is_empty() {
                return;
            }
            if self.plain_brush.is_none() {
                self.plain_brush = self.rt.CreateSolidColorBrush(&color, None).ok();
            }
            let fmt = if semibold {
                self.fmt_cur.as_ref()
            } else {
                self.fmt_next.as_ref()
            };
            let (Some(fmt), Some(brush)) = (fmt, self.plain_brush.as_ref()) else {
                return;
            };
            brush.SetColor(&color);
            let wide = to_wide(text);
            self.rt.DrawText(
                &wide[..wide.len().saturating_sub(1)],
                fmt,
                &D2D_RECT_F {
                    left: 12.0,
                    top,
                    right: width - 12.0,
                    bottom: top + height,
                },
                brush,
                windows::Win32::Graphics::Direct2D::D2D1_DRAW_TEXT_OPTIONS_NONE,
                windows::Win32::Graphics::DirectWrite::DWRITE_MEASURING_MODE_NATURAL,
            );
        }

        #[allow(clippy::too_many_arguments)]
        unsafe fn draw_karaoke_line(
            &mut self,
            text: &str,
            _size_px: f32,
            top: f32,
            height: f32,
            width: f32,
            fill_progress: f32,
            sung_from: D2D1_COLOR_F,
            sung_to: D2D1_COLOR_F,
            pending_color: D2D1_COLOR_F,
        ) {
            if text.is_empty() {
                return;
            }
            let Some(fmt) = self.fmt_cur.as_ref() else {
                return;
            };
            let layout_w = (width - 24.0).max(1.0);
            let layout_w_bits = layout_w.to_bits();
            let height_bits = height.to_bits();
            let need_layout = self.karaoke_layout.as_ref().is_none_or(|c| {
                c.text != text
                    || c.font_size != self.snapshot.font_size
                    || c.font_family != self.snapshot.font_family
                    || c.layout_w_bits != layout_w_bits
                    || c.height_bits != height_bits
            });
            if need_layout {
                let wide = to_wide(text);
                let slice = &wide[..wide.len().saturating_sub(1)];
                let Ok(layout) = self
                    .dwrite_factory
                    .CreateTextLayout(slice, fmt, layout_w, height)
                else {
                    return;
                };
                let mut metrics = DWRITE_TEXT_METRICS::default();
                if layout.GetMetrics(&mut metrics).is_err() {
                    return;
                }
                self.karaoke_layout = Some(CachedKaraokeLayout {
                    text: text.to_string(),
                    font_size: self.snapshot.font_size,
                    font_family: self.snapshot.font_family.clone(),
                    layout_w_bits,
                    height_bits,
                    layout,
                    text_left: 12.0 + metrics.left,
                    text_w: metrics.widthIncludingTrailingWhitespace.max(0.0),
                });
            }
            let Some(cached) = self.karaoke_layout.as_ref() else {
                return;
            };
            let origin = windows_numerics::Vector2 { X: 12.0, Y: top };
            let text_left = cached.text_left;
            let text_w = cached.text_w;
            let fp = fill_progress.clamp(0.0, 1.0);
            let split_x = text_left + text_w * fp;

            if fp > 0.0 {
                let clip_right = if fp >= 1.0 { width } else { split_x };
                if clip_right > 0.5 {
                    let from_key = [
                        sung_from.r.to_bits(),
                        sung_from.g.to_bits(),
                        sung_from.b.to_bits(),
                        sung_from.a.to_bits(),
                    ];
                    let to_key = [
                        sung_to.r.to_bits(),
                        sung_to.g.to_bits(),
                        sung_to.b.to_bits(),
                        sung_to.a.to_bits(),
                    ];
                    let start_x_bits = text_left.to_bits();
                    let end_x_bits = (text_left + text_w.max(1.0)).to_bits();
                    let need_brush = self.karaoke_grad_brush.as_ref().is_none_or(|b| {
                        b.from_key != from_key
                            || b.to_key != to_key
                            || b.start_x_bits != start_x_bits
                            || b.end_x_bits != end_x_bits
                    });
                    if need_brush {
                        let stops = [
                            D2D1_GRADIENT_STOP {
                                position: 0.0,
                                color: sung_from,
                            },
                            D2D1_GRADIENT_STOP {
                                position: 1.0,
                                color: sung_to,
                            },
                        ];
                        let grad_props = D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
                            startPoint: windows_numerics::Vector2 {
                                X: text_left,
                                Y: 0.0,
                            },
                            endPoint: windows_numerics::Vector2 {
                                X: text_left + text_w.max(1.0),
                                Y: 0.0,
                            },
                        };
                        self.karaoke_grad_brush = self
                            .rt
                            .CreateGradientStopCollection(
                                &stops,
                                D2D1_GAMMA_2_2,
                                D2D1_EXTEND_MODE_CLAMP,
                            )
                            .ok()
                            .and_then(|stop_col| {
                                self.rt
                                    .CreateLinearGradientBrush(&grad_props, None, &stop_col)
                                    .ok()
                            })
                            .map(|brush| CachedKaraokeBrushes {
                                from_key,
                                to_key,
                                start_x_bits,
                                end_x_bits,
                                brush,
                            });
                    }
                    if let Some(grad) = self.karaoke_grad_brush.as_ref() {
                        self.rt.PushAxisAlignedClip(
                            &D2D_RECT_F {
                                left: 0.0,
                                top,
                                right: clip_right,
                                bottom: top + height,
                            },
                            D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
                        );
                        self.rt.DrawTextLayout(
                            origin,
                            &cached.layout,
                            &grad.brush,
                            windows::Win32::Graphics::Direct2D::D2D1_DRAW_TEXT_OPTIONS_NONE,
                        );
                        self.rt.PopAxisAlignedClip();
                    } else if let Ok(sung_brush) = self.rt.CreateSolidColorBrush(&sung_to, None) {
                        self.rt.PushAxisAlignedClip(
                            &D2D_RECT_F {
                                left: 0.0,
                                top,
                                right: clip_right,
                                bottom: top + height,
                            },
                            D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
                        );
                        self.rt.DrawTextLayout(
                            origin,
                            &cached.layout,
                            &sung_brush,
                            windows::Win32::Graphics::Direct2D::D2D1_DRAW_TEXT_OPTIONS_NONE,
                        );
                        self.rt.PopAxisAlignedClip();
                    }
                }
            }
            if fp < 1.0 {
                let color_key = [
                    pending_color.r.to_bits(),
                    pending_color.g.to_bits(),
                    pending_color.b.to_bits(),
                    pending_color.a.to_bits(),
                ];
                let need_pending = self
                    .pending_brush
                    .as_ref()
                    .is_none_or(|b| b.color_key != color_key);
                if need_pending {
                    self.pending_brush = self
                        .rt
                        .CreateSolidColorBrush(&pending_color, None)
                        .ok()
                        .map(|brush| CachedSolidBrush { color_key, brush });
                }
                if let Some(pb) = self.pending_brush.as_ref() {
                    let clip_left = if fp <= 0.0 { 0.0 } else { split_x };
                    if clip_left < width {
                        self.rt.PushAxisAlignedClip(
                            &D2D_RECT_F {
                                left: clip_left,
                                top,
                                right: width,
                                bottom: top + height,
                            },
                            D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
                        );
                        self.rt.DrawTextLayout(
                            origin,
                            &cached.layout,
                            &pb.brush,
                            windows::Win32::Graphics::Direct2D::D2D1_DRAW_TEXT_OPTIONS_NONE,
                        );
                        self.rt.PopAxisAlignedClip();
                    }
                }
            }
        }

        fn process_commands(&mut self) -> (bool, Vec<PendingWinAction>) {
            let mut dirty = false;
            let mut actions = Vec::new();
            while let Ok(cmd) = self.cmd_rx.try_recv() {
                match cmd {
                    DesktopLyricsCmd::SetVisible(vis) => {
                        self.visible = vis;
                        actions.push(PendingWinAction::SetVisible(vis));
                        if vis {
                            dirty = true;
                        } else {
                            self.roll_started_at = None;
                            self.leaving_lines = None;
                            unsafe {
                                let _ = KillTimer(Some(self.hwnd), TIMER_ROLL);
                            }
                        }
                        self.sync_sweep_timer();
                    }
                    DesktopLyricsCmd::SetUnlocked(unlocked) => {
                        if self.unlocked != unlocked {
                            self.unlocked = unlocked;
                            UNLOCKED.with(|u| u.set(unlocked));
                            actions.push(PendingWinAction::SetUnlocked(unlocked));
                            dirty = true;
                        }
                    }
                    DesktopLyricsCmd::UpdateSnapshot(next) => {
                        let next_key = format!(
                            "{}|{}|{}|{}",
                            next.track_id, next.cur_time_ms, next.cur_text, next.next_text
                        );
                        if self.visible
                            && !self.last_line_key.is_empty()
                            && self.last_line_key != next_key
                            && next.has_lyrics
                            && self.snapshot.has_lyrics
                        {
                            self.leaving_lines = Some((
                                self.snapshot.cur_text.clone(),
                                self.snapshot.next_text.clone(),
                            ));
                            self.roll_started_at = Some(Instant::now());
                            unsafe {
                                let _ = SetTimer(Some(self.hwnd), TIMER_ROLL, 16, None);
                            }
                        }
                        self.last_line_key = next_key;
                        self.snapshot = next;
                        self.snap_received_at = Instant::now();
                        self.sync_sweep_timer();
                        dirty = true;
                    }
                    DesktopLyricsCmd::Shutdown => {
                        self.hwnd_out.store(0, Ordering::Release);
                        actions.push(PendingWinAction::Shutdown);
                        return (false, actions);
                    }
                }
            }
            (dirty, actions)
        }
    }

    impl Drop for WindowCtx {
        fn drop(&mut self) {
            unsafe {
                let _ = KillTimer(Some(self.hwnd), TIMER_ROLL);
                let _ = KillTimer(Some(self.hwnd), TIMER_SWEEP);
                SelectObject(self.mem_dc, self.old_obj);
                let _ = DeleteObject(self.dib.into());
                let _ = DeleteDC(self.mem_dc);
            }
        }
    }

    unsafe extern "system" fn wnd_proc(
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        let res = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| match msg {
            WM_APP_CMD => {
                let (dirty, actions, ev_tx) = CTX.with(|cell| {
                    if let Ok(mut guard) = cell.try_borrow_mut() {
                        if let Some(ref mut ctx) = *guard {
                            let (d, a) = ctx.process_commands();
                            return (d, a, Some(ctx.ev_tx.clone()));
                        }
                    }
                    (false, Vec::new(), None)
                });
                // 先处理不需要显示窗口的样式切换与关闭，并在显示窗口前完成最新帧渲染，避免闪出隐藏前旧帧
                let mut need_render = dirty;
                let mut show_after_render = false;
                for act in actions {
                    match act {
                        PendingWinAction::SetVisible(vis) => {
                            if vis {
                                show_after_render = true;
                                need_render = true;
                            } else {
                                show_after_render = false;
                                let _ = ShowWindow(hwnd, SW_HIDE);
                            }
                        }
                        PendingWinAction::SetUnlocked(unlocked) => {
                            // 仅切换穿透与非激活属性，严禁重设窗口位置以防弹回！
                            let base = WS_EX_LAYERED.0 | WS_EX_TOPMOST.0 | WS_EX_TOOLWINDOW.0;
                            let next_ex = if unlocked {
                                base
                            } else {
                                base | WS_EX_TRANSPARENT.0 | WS_EX_NOACTIVATE.0
                            };
                            SetWindowLongPtrW(hwnd, GWL_EXSTYLE, next_ex as isize);
                            let _ = SetWindowPos(
                                hwnd,
                                None,
                                0,
                                0,
                                0,
                                0,
                                SWP_NOMOVE
                                    | SWP_NOSIZE
                                    | SWP_NOZORDER
                                    | SWP_NOACTIVATE
                                    | SWP_FRAMECHANGED,
                            );
                            if !unlocked {
                                let mut rc = RECT::default();
                                if GetWindowRect(hwnd, &mut rc).is_ok() {
                                    if let Some(ref tx) = ev_tx {
                                        let _ = tx.send(DesktopLyricsEvent::PositionChanged {
                                            x: rc.left,
                                            y: rc.top,
                                        });
                                        crate::win::notify_background_wake();
                                    }
                                }
                            }
                        }
                        PendingWinAction::Shutdown => {
                            let _ = DestroyWindow(hwnd);
                            PostQuitMessage(0);
                            return LRESULT(0);
                        }
                    }
                }
                if need_render {
                    CTX.with(|cell| {
                        if let Ok(mut guard) = cell.try_borrow_mut() {
                            if let Some(ref mut ctx) = *guard {
                                ctx.render();
                            }
                        }
                    });
                }
                if show_after_render {
                    let _ = SetWindowPos(
                        hwnd,
                        Some(HWND_TOPMOST),
                        0,
                        0,
                        0,
                        0,
                        SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW,
                    );
                }
                LRESULT(0)
            }
            WM_TIMER if wparam.0 == TIMER_ROLL || wparam.0 == TIMER_SWEEP => {
                CTX.with(|cell| {
                    if let Ok(mut guard) = cell.try_borrow_mut() {
                        if let Some(ref mut ctx) = *guard {
                            ctx.render();
                        }
                    }
                });
                LRESULT(0)
            }
            WM_NCHITTEST => {
                // 解锁态直接返回 HTCAPTION，使鼠标与 Windows 原生触摸屏拖动均顺滑生效
                if UNLOCKED.with(|u| u.get()) {
                    return LRESULT(HTCAPTION as isize);
                }
                DefWindowProcW(hwnd, msg, wparam, lparam)
            }
            WM_LBUTTONDOWN => {
                if UNLOCKED.with(|u| u.get()) {
                    return DefWindowProcW(
                        hwnd,
                        WM_NCLBUTTONDOWN,
                        WPARAM(HTCAPTION as usize),
                        lparam,
                    );
                }
                LRESULT(0)
            }
            WM_EXITSIZEMOVE => {
                let mut rc = RECT::default();
                if GetWindowRect(hwnd, &mut rc).is_ok() {
                    CTX.with(|cell| {
                        if let Ok(guard) = cell.try_borrow() {
                            if let Some(ref ctx) = *guard {
                                let _ = ctx.ev_tx.send(DesktopLyricsEvent::PositionChanged {
                                    x: rc.left,
                                    y: rc.top,
                                });
                                crate::win::notify_background_wake();
                            }
                        }
                    });
                }
                LRESULT(0)
            }
            WM_SETCURSOR => {
                let cur_id = if UNLOCKED.with(|u| u.get()) {
                    IDC_SIZEALL
                } else {
                    IDC_ARROW
                };
                if let Ok(hcur) = LoadCursorW(None, cur_id) {
                    SetCursor(Some(hcur));
                    return LRESULT(1);
                }
                DefWindowProcW(hwnd, msg, wparam, lparam)
            }
            WM_CONTEXTMENU | WM_NCRBUTTONUP => LRESULT(0),
            WM_SETTINGCHANGE => {
                crate::win::mark_system_theme_changed();
                DefWindowProcW(hwnd, msg, wparam, lparam)
            }
            WM_DPICHANGED => {
                let new_dpi = (wparam.0 & 0xFFFF) as u32;
                let suggested = if lparam.0 != 0 {
                    Some(*(lparam.0 as *const RECT))
                } else {
                    None
                };
                CTX.with(|cell| {
                    if let Ok(mut guard) = cell.try_borrow_mut() {
                        if let Some(ref mut ctx) = *guard {
                            let new_scale = if new_dpi > 0 {
                                new_dpi as f32 / 96.0
                            } else {
                                1.0
                            };
                            let new_w = (LOGICAL_W * new_scale).round().max(1.0) as i32;
                            let new_h = (LOGICAL_H * new_scale).round().max(1.0) as i32;
                            if let Some((new_dc, new_dib, new_old)) =
                                create_dib_surface(new_w, new_h)
                            {
                                SelectObject(ctx.mem_dc, ctx.old_obj);
                                let _ = DeleteObject(ctx.dib.into());
                                let _ = DeleteDC(ctx.mem_dc);
                                ctx.mem_dc = new_dc;
                                ctx.dib = new_dib;
                                ctx.old_obj = new_old;
                                ctx.dpi_scale = new_scale;
                                ctx.phys_w = new_w;
                                ctx.phys_h = new_h;
                                ctx.cached_font_size = 0;
                                ctx.karaoke_layout = None;
                                let (tx, ty) = if let Some(rc) = suggested {
                                    (rc.left, rc.top)
                                } else {
                                    let mut cur = RECT::default();
                                    if GetWindowRect(hwnd, &mut cur).is_ok() {
                                        (cur.left, cur.top)
                                    } else {
                                        (0, 0)
                                    }
                                };
                                let _ = SetWindowPos(
                                    hwnd,
                                    Some(HWND_TOPMOST),
                                    tx,
                                    ty,
                                    new_w,
                                    new_h,
                                    SWP_NOACTIVATE,
                                );
                                ctx.render();
                            }
                        }
                    }
                });
                LRESULT(0)
            }
            WM_CLOSE => {
                // Alt+F4：仅隐藏窗口、停止动画定时器并重置锁定穿透态，绝不销毁窗口也不影响主程序
                let _ = ShowWindow(hwnd, SW_HIDE);
                let _ = KillTimer(Some(hwnd), TIMER_ROLL);
                CTX.with(|cell| {
                    if let Ok(mut guard) = cell.try_borrow_mut() {
                        if let Some(ref mut ctx) = *guard {
                            ctx.visible = false;
                            ctx.roll_started_at = None;
                            ctx.leaving_lines = None;
                            ctx.sync_sweep_timer();
                            ctx.unlocked = false;
                            let _ = ctx.ev_tx.send(DesktopLyricsEvent::ClosedByUser);
                            crate::win::notify_background_wake();
                        }
                    }
                });
                UNLOCKED.with(|u| u.set(false));
                let locked_ex = WS_EX_LAYERED.0
                    | WS_EX_TOPMOST.0
                    | WS_EX_TOOLWINDOW.0
                    | WS_EX_TRANSPARENT.0
                    | WS_EX_NOACTIVATE.0;
                SetWindowLongPtrW(hwnd, GWL_EXSTYLE, locked_ex as isize);
                let _ = SetWindowPos(
                    hwnd,
                    None,
                    0,
                    0,
                    0,
                    0,
                    SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED,
                );
                LRESULT(0)
            }
            _ => DefWindowProcW(hwnd, msg, wparam, lparam),
        }));
        res.unwrap_or_else(|_| DefWindowProcW(hwnd, msg, wparam, lparam))
    }

    /// 计算初始窗口物理坐标：
    /// - 未保存坐标时按物理宽高与 DPI 缩放底部居中于主屏工作区；
    /// - 已保存坐标若落出当前虚拟桌面（如外接屏断开或分辨率变化），自动回退到主屏底部居中并返回 `repaired = true`。
    pub(super) fn resolve_initial_pos(
        initial_pos: Option<(i32, i32)>,
        phys_w: i32,
        phys_h: i32,
        dpi_scale: f32,
        work: RECT,
        vscreen: RECT,
    ) -> ((i32, i32), bool) {
        let margin_bottom = (80.0 * dpi_scale).round() as i32;
        let def_x = work.left + ((work.right - work.left) - phys_w) / 2;
        let def_y = (work.bottom - phys_h - margin_bottom).max(work.top);

        if let Some((sx, sy)) = initial_pos {
            let overlap_w = (sx + phys_w).min(vscreen.right) - sx.max(vscreen.left);
            let overlap_h = (sy + phys_h).min(vscreen.bottom) - sy.max(vscreen.top);
            if overlap_w >= (phys_w / 4).max(1) && overlap_h >= (phys_h / 2).max(1) {
                return ((sx, sy), false);
            }
            return ((def_x, def_y), true);
        }
        ((def_x, def_y), false)
    }

    pub fn run_window_thread(
        initial_pos: Option<(i32, i32)>,
        initial_visible: bool,
        cmd_rx: std::sync::mpsc::Receiver<DesktopLyricsCmd>,
        ev_tx: mpsc::UnboundedSender<DesktopLyricsEvent>,
        hwnd_out: Arc<AtomicIsize>,
    ) {
        unsafe {
            let _com_guard = ComGuard::init_sta();
            let hinst = GetModuleHandleW(None).unwrap_or_default();
            let class_name = w!("FlashMusicDesktopLyricsClass");

            let wc = WNDCLASSW {
                lpfnWndProc: Some(wnd_proc),
                hInstance: hinst.into(),
                lpszClassName: class_name,
                ..Default::default()
            };
            let _ = RegisterClassW(&wc);

            let mut work = RECT {
                left: 0,
                top: 0,
                right: 1920,
                bottom: 1040,
            };
            let _ = SystemParametersInfoW(
                SPI_GETWORKAREA,
                0,
                Some(&mut work as *mut RECT as *mut core::ffi::c_void),
                SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
            );
            let vx = GetSystemMetrics(SM_XVIRTUALSCREEN);
            let vy = GetSystemMetrics(SM_YVIRTUALSCREEN);
            let vw = GetSystemMetrics(SM_CXVIRTUALSCREEN);
            let vh = GetSystemMetrics(SM_CYVIRTUALSCREEN);
            let vscreen = if vw > 0 && vh > 0 {
                RECT {
                    left: vx,
                    top: vy,
                    right: vx + vw,
                    bottom: vy + vh,
                }
            } else {
                work
            };

            let init_w = LOGICAL_W as i32;
            let init_h = LOGICAL_H as i32;

            let ex_style = WS_EX_LAYERED
                | WS_EX_TOPMOST
                | WS_EX_TOOLWINDOW
                | WS_EX_NOACTIVATE
                | WS_EX_TRANSPARENT;

            let Ok(hwnd) = CreateWindowExW(
                ex_style,
                class_name,
                w!("FlashMusic Lyrics"),
                WS_POPUP,
                work.left,
                work.top,
                init_w,
                init_h,
                None,
                None,
                Some(hinst.into()),
                None,
            ) else {
                return;
            };

            // 先移至目标位置所在显示器，再查询该显示器的 DPI 以避免副屏首次创建尺寸错误
            if let Some((px, py)) = initial_pos {
                let _ = SetWindowPos(
                    hwnd,
                    Some(HWND_TOPMOST),
                    px,
                    py,
                    init_w,
                    init_h,
                    SWP_NOACTIVATE | SWP_NOSIZE,
                );
            }
            let dpi = GetDpiForWindow(hwnd);
            let dpi_scale = if dpi > 0 { dpi as f32 / 96.0 } else { 1.0 };
            let phys_w = (LOGICAL_W * dpi_scale).round() as i32;
            let phys_h = (LOGICAL_H * dpi_scale).round() as i32;
            let ((x, y), repaired) =
                resolve_initial_pos(initial_pos, phys_w, phys_h, dpi_scale, work, vscreen);
            let _ = SetWindowPos(
                hwnd,
                Some(HWND_TOPMOST),
                x,
                y,
                phys_w,
                phys_h,
                SWP_NOACTIVATE,
            );
            if repaired {
                let _ = ev_tx.send(DesktopLyricsEvent::PositionChanged { x, y });
                crate::win::notify_background_wake();
            }

            let Ok(d2d_factory) =
                D2D1CreateFactory::<ID2D1Factory>(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)
            else {
                let _ = DestroyWindow(hwnd);
                return;
            };
            let Ok(dwrite_factory) =
                DWriteCreateFactory::<IDWriteFactory>(DWRITE_FACTORY_TYPE_SHARED)
            else {
                let _ = DestroyWindow(hwnd);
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
                return;
            };
            let dash_style = d2d_factory
                .CreateStrokeStyle(
                    &D2D1_STROKE_STYLE_PROPERTIES {
                        dashStyle: D2D1_DASH_STYLE_DASH,
                        ..Default::default()
                    },
                    None,
                )
                .ok();
            let Some((mem_dc, dib, old_obj)) = create_dib_surface(phys_w, phys_h) else {
                let _ = DestroyWindow(hwnd);
                return;
            };

            let mut ctx = WindowCtx {
                hwnd,
                hwnd_out: hwnd_out.clone(),
                cmd_rx,
                ev_tx,
                visible: initial_visible,
                unlocked: false,
                dpi_scale,
                phys_w,
                phys_h,
                snapshot: DesktopLyricsSnapshot {
                    track_id: String::new(),
                    track_title: String::new(),
                    has_lyrics: false,
                    cur_time_ms: 0,
                    cur_text: String::new(),
                    next_text: String::new(),
                    fill_progress: 0.0,
                    line_duration_ms: 5000,
                    is_playing: false,
                    font_size: 24,
                    font_family: "Microsoft YaHei".to_string(),
                    is_dark: true,
                    brand_from_rgb: (99, 102, 241),
                    brand_to_rgb: (139, 92, 246),
                    unplayed_rgb: None,
                },
                snap_received_at: Instant::now(),
                sweep_timer_active: false,
                last_line_key: String::new(),
                leaving_lines: None,
                roll_started_at: None,
                _d2d_factory: d2d_factory,
                dwrite_factory,
                rt,
                dash_style,
                cached_font_size: 0,
                cached_font_family: String::new(),
                fmt_cur: None,
                fmt_next: None,
                fmt_idle: None,
                karaoke_layout: None,
                karaoke_grad_brush: None,
                pending_brush: None,
                plain_brush: None,
                mem_dc,
                dib,
                old_obj,
            };

            UNLOCKED.with(|u| u.set(false));
            if initial_visible {
                ctx.render();
                let _ = ShowWindow(hwnd, SW_SHOWNA);
            }

            CTX.with(|cell| {
                *cell.borrow_mut() = Some(ctx);
            });
            hwnd_out.store(hwnd.0 as isize, Ordering::Release);
            // 立即唤醒处理线程初始化期间已入队的早期指令（避免首帧快照丢失）
            let _ = PostMessageW(Some(hwnd), WM_APP_CMD, WPARAM(0), LPARAM(0));

            let mut msg = MSG::default();
            while GetMessageW(&mut msg, None, 0, 0).0 > 0 {
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }

            hwnd_out.store(0, Ordering::Release);
            CTX.with(|cell| {
                *cell.borrow_mut() = None;
            });
            // _com_guard 在所有 COM 接口 Drop 完成后自动调用 CoUninitialize
        }
    }

    #[cfg(test)]
    pub(super) fn probe_render_non_empty_pixels() -> Result<usize, String> {
        unsafe {
            let _com_guard = ComGuard::init_sta();
            let hinst = GetModuleHandleW(None).unwrap_or_default();
            let class_name = w!("FlashMusicDesktopLyricsProbeClass");
            let wc = WNDCLASSW {
                lpfnWndProc: Some(wnd_proc),
                hInstance: hinst.into(),
                lpszClassName: class_name,
                ..Default::default()
            };
            let _ = RegisterClassW(&wc);
            let ex_style = WS_EX_LAYERED
                | WS_EX_TOPMOST
                | WS_EX_TOOLWINDOW
                | WS_EX_NOACTIVATE
                | WS_EX_TRANSPARENT;
            let hwnd = CreateWindowExW(
                ex_style,
                class_name,
                w!("Probe"),
                WS_POPUP,
                100,
                100,
                720,
                132,
                None,
                None,
                Some(hinst.into()),
                None,
            )
            .map_err(|e| format!("CreateWindowExW: {e:?}"))?;
            let phys_w = 720;
            let phys_h = 132;
            let d2d_factory =
                D2D1CreateFactory::<ID2D1Factory>(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)
                    .map_err(|e| format!("D2D1CreateFactory: {e:?}"))?;
            let dwrite_factory = DWriteCreateFactory::<IDWriteFactory>(DWRITE_FACTORY_TYPE_SHARED)
                .map_err(|e| format!("DWriteCreateFactory: {e:?}"))?;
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
            let rt = d2d_factory
                .CreateDCRenderTarget(&rt_props)
                .map_err(|e| format!("CreateDCRenderTarget: {e:?}"))?;
            let dc = CreateCompatibleDC(None);
            let bmi = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: phys_w,
                    biHeight: -phys_h,
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB.0,
                    ..Default::default()
                },
                ..Default::default()
            };
            let mut bits: *mut core::ffi::c_void = std::ptr::null_mut();
            let dib = CreateDIBSection(Some(dc), &bmi, DIB_RGB_COLORS, &mut bits, None, 0)
                .map_err(|e| format!("CreateDIBSection: {e:?}"))?;
            let old = SelectObject(dc, dib.into());
            let rect = RECT {
                left: 0,
                top: 0,
                right: phys_w,
                bottom: phys_h,
            };
            rt.BindDC(dc, &rect).map_err(|e| format!("BindDC: {e:?}"))?;
            rt.BeginDraw();
            rt.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
            rt.Clear(Some(&D2D1_COLOR_F {
                r: 0.0,
                g: 0.0,
                b: 0.0,
                a: 0.0,
            }));
            let fmt = make_text_format(&dwrite_factory, "Microsoft YaHei", 24.0, true)
                .ok_or_else(|| "make_text_format".to_string())?;
            let brush = rt
                .CreateSolidColorBrush(
                    &D2D1_COLOR_F {
                        r: 0.55,
                        g: 0.36,
                        b: 0.96,
                        a: 1.0,
                    },
                    None,
                )
                .map_err(|e| format!("CreateSolidColorBrush: {e:?}"))?;
            let wide = to_wide("东风夜放花千树");
            rt.DrawText(
                &wide[..wide.len() - 1],
                &fmt,
                &D2D_RECT_F {
                    left: 12.0,
                    top: 0.0,
                    right: phys_w as f32 - 12.0,
                    bottom: phys_h as f32,
                },
                &brush,
                windows::Win32::Graphics::Direct2D::D2D1_DRAW_TEXT_OPTIONS_NONE,
                windows::Win32::Graphics::DirectWrite::DWRITE_MEASURING_MODE_NATURAL,
            );
            rt.EndDraw(None, None)
                .map_err(|e| format!("EndDraw: {e:?}"))?;

            let slice =
                std::slice::from_raw_parts(bits as *const u8, (phys_w * phys_h * 4) as usize);
            let non_zero_alpha = slice
                .as_chunks::<4>()
                .0
                .iter()
                .filter(|px| px[3] > 0)
                .count();

            let pt_src = POINT { x: 0, y: 0 };
            let size = SIZE {
                cx: phys_w,
                cy: phys_h,
            };
            let blend = BLENDFUNCTION {
                BlendOp: AC_SRC_OVER as u8,
                BlendFlags: 0,
                SourceConstantAlpha: 255,
                AlphaFormat: AC_SRC_ALPHA as u8,
            };
            UpdateLayeredWindow(
                hwnd,
                None,
                None,
                Some(&size),
                Some(dc),
                Some(&pt_src),
                COLORREF(0),
                Some(&blend),
                ULW_ALPHA,
            )
            .map_err(|e| format!("UpdateLayeredWindow: {e:?}"))?;
            SelectObject(dc, old);
            let _ = DeleteObject(dib.into());
            let _ = DeleteDC(dc);
            let _ = DestroyWindow(hwnd);
            Ok(non_zero_alpha)
        }
    }
}

#[cfg(all(test, target_os = "windows"))]
mod tests {
    use windows::Win32::Foundation::RECT;

    #[test]
    fn resolve_initial_pos_repairs_offscreen_and_centers_with_dpi() {
        let work = RECT {
            left: 0,
            top: 0,
            right: 2560,
            bottom: 1504,
        };
        let vscreen = RECT {
            left: 0,
            top: 0,
            right: 2560,
            bottom: 1600,
        };
        // 默认位置（200% DPI: 1440x264）：水平居中 (2560-1440)/2 = 560，距底 160px => 1504-264-160 = 1080
        let (pos, repaired) = super::imp::resolve_initial_pos(None, 1440, 264, 2.0, work, vscreen);
        assert_eq!(pos, (560, 1080));
        assert!(!repaired);

        // 合法已保存坐标原样保留
        let (pos, repaired) =
            super::imp::resolve_initial_pos(Some((300, 900)), 1440, 264, 2.0, work, vscreen);
        assert_eq!(pos, (300, 900));
        assert!(!repaired);

        // 越界坐标（如 y=1865 超出 1600 屏底）自动回退到底部居中并标记修复
        let (pos, repaired) =
            super::imp::resolve_initial_pos(Some((276, 1865)), 1440, 264, 2.0, work, vscreen);
        assert_eq!(pos, (560, 1080));
        assert!(repaired);
    }

    #[test]
    fn desktop_lyrics_d2d_renders_visible_pixels() {
        let non_zero = super::imp::probe_render_non_empty_pixels().expect("D2D 渲染初始化应成功");
        assert!(
            non_zero > 50,
            "桌面歌词 DIB 应包含可见抗锯齿像素，实际 non_zero={non_zero}"
        );
    }
}
