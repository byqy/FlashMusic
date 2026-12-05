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
    /// 当前句双色扫描进度（0.0 ~ 1.0）
    pub fill_progress: f32,
    pub font_size: u32,
    pub is_dark: bool,
    pub brand_to_rgb: (u8, u8, u8),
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
        D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_COLOR_F, D2D1_PIXEL_FORMAT, D2D_RECT_F,
    };
    use windows::Win32::Graphics::Direct2D::{
        D2D1CreateFactory, ID2D1DCRenderTarget, ID2D1Factory, ID2D1StrokeStyle,
        D2D1_ANTIALIAS_MODE_PER_PRIMITIVE, D2D1_DASH_STYLE_DASH, D2D1_FACTORY_TYPE_SINGLE_THREADED,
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
        GetWindowRect, KillTimer, LoadCursorW, PostQuitMessage, RegisterClassW, SetCursor,
        SetTimer, SetWindowLongPtrW, ShowWindow, SystemParametersInfoW, TranslateMessage,
        UpdateLayeredWindow, GWL_EXSTYLE, HTCAPTION, IDC_ARROW, IDC_SIZEALL, MSG, SPI_GETWORKAREA,
        SW_HIDE, SW_SHOWNA, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS, ULW_ALPHA, WM_APP, WM_CLOSE,
        WM_CONTEXTMENU, WM_EXITSIZEMOVE, WM_LBUTTONDOWN, WM_NCLBUTTONDOWN, WM_NCRBUTTONUP,
        WM_SETCURSOR, WM_TIMER, WNDCLASSW, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW,
        WS_EX_TOPMOST, WS_EX_TRANSPARENT, WS_POPUP,
    };

    pub const WM_APP_CMD: u32 = WM_APP + 101;
    const TIMER_ROLL: usize = 1;
    const LOGICAL_W: f32 = 720.0;
    const LOGICAL_H: f32 = 132.0;

    struct WindowCtx {
        hwnd: HWND,
        cmd_rx: std::sync::mpsc::Receiver<DesktopLyricsCmd>,
        ev_tx: mpsc::UnboundedSender<DesktopLyricsEvent>,
        visible: bool,
        unlocked: bool,
        dpi_scale: f32,
        phys_w: i32,
        phys_h: i32,
        snapshot: DesktopLyricsSnapshot,
        last_line_key: String,
        leaving_lines: Option<(String, String)>,
        roll_started_at: Option<Instant>,
        _d2d_factory: ID2D1Factory,
        dwrite_factory: IDWriteFactory,
        rt: ID2D1DCRenderTarget,
        dash_style: Option<ID2D1StrokeStyle>,
        mem_dc: HDC,
        dib: HBITMAP,
        old_obj: HGDIOBJ,
    }

    thread_local! {
        static CTX: RefCell<Option<WindowCtx>> = const { RefCell::new(None) };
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
            let dib = CreateDIBSection(Some(dc), &bmi, DIB_RGB_COLORS, &mut bits, None, 0).ok()?;
            let old = SelectObject(dc, dib.into());
            Some((dc, dib, old))
        }
    }

    fn make_text_format(
        dwrite: &IDWriteFactory,
        size_px: f32,
        semibold: bool,
    ) -> Option<IDWriteTextFormat> {
        unsafe {
            let weight = if semibold {
                DWRITE_FONT_WEIGHT_SEMI_BOLD
            } else {
                DWRITE_FONT_WEIGHT_NORMAL
            };
            let fmt = dwrite
                .CreateTextFormat(
                    w!("Microsoft YaHei"),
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
        fn render(&mut self) {
            if !self.visible {
                return;
            }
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
                let idle_px = (fs * 0.75 * dpi).round();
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
                        if let Some(badge_fmt) =
                            make_text_format(&self.dwrite_factory, (14.0 * dpi).round(), false)
                        {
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

                let (br, bg, bb) = self.snapshot.brand_to_rgb;
                let sung_col = D2D1_COLOR_F {
                    r: br as f32 / 255.0,
                    g: bg as f32 / 255.0,
                    b: bb as f32 / 255.0,
                    a: 1.0,
                };
                let pending_col = if self.snapshot.is_dark {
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
                        make_text_format(&self.dwrite_factory, idle_px, false),
                        self.rt.CreateSolidColorBrush(&idle_col, None),
                    ) {
                        let wide = to_wide(title);
                        self.rt.DrawText(
                            &wide[..wide.len().saturating_sub(1)],
                            &fmt,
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
                        if let Some((ref old_cur, ref old_next)) = self.leaving_lines {
                            let dy = (-roll_dist * anim_p).round();
                            let alpha = (1.0 - anim_p).clamp(0.0, 1.0);
                            self.draw_plain_line(
                                old_cur,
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
                                    old_next,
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

                    self.draw_karaoke_line(
                        &self.snapshot.cur_text.clone(),
                        font_px,
                        cur_top_base + enter_dy,
                        cur_slot_h,
                        w,
                        self.snapshot.fill_progress,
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
            &self,
            text: &str,
            size_px: f32,
            semibold: bool,
            top: f32,
            height: f32,
            width: f32,
            color: D2D1_COLOR_F,
        ) {
            if text.is_empty() {
                return;
            }
            let Some(fmt) = make_text_format(&self.dwrite_factory, size_px, semibold) else {
                return;
            };
            let Ok(brush) = self.rt.CreateSolidColorBrush(&color, None) else {
                return;
            };
            let wide = to_wide(text);
            self.rt.DrawText(
                &wide[..wide.len().saturating_sub(1)],
                &fmt,
                &D2D_RECT_F {
                    left: 12.0,
                    top,
                    right: width - 12.0,
                    bottom: top + height,
                },
                &brush,
                windows::Win32::Graphics::Direct2D::D2D1_DRAW_TEXT_OPTIONS_NONE,
                windows::Win32::Graphics::DirectWrite::DWRITE_MEASURING_MODE_NATURAL,
            );
        }

        #[allow(clippy::too_many_arguments)]
        unsafe fn draw_karaoke_line(
            &self,
            text: &str,
            size_px: f32,
            top: f32,
            height: f32,
            width: f32,
            fill_progress: f32,
            sung_color: D2D1_COLOR_F,
            pending_color: D2D1_COLOR_F,
        ) {
            if text.is_empty() {
                return;
            }
            let Some(fmt) = make_text_format(&self.dwrite_factory, size_px, true) else {
                return;
            };
            let wide = to_wide(text);
            let slice = &wide[..wide.len().saturating_sub(1)];
            let layout_w = (width - 24.0).max(1.0);
            let Ok(layout) = self
                .dwrite_factory
                .CreateTextLayout(slice, &fmt, layout_w, height)
            else {
                return;
            };
            let mut metrics = DWRITE_TEXT_METRICS::default();
            if layout.GetMetrics(&mut metrics).is_err() {
                return;
            }
            let origin = windows_numerics::Vector2 { X: 12.0, Y: top };
            let text_left = 12.0 + metrics.left;
            let text_w = metrics.widthIncludingTrailingWhitespace.max(0.0);
            let split_x = text_left + text_w * fill_progress.clamp(0.0, 1.0);

            if let Ok(sung_brush) = self.rt.CreateSolidColorBrush(&sung_color, None) {
                if split_x > text_left + 0.5 {
                    self.rt.PushAxisAlignedClip(
                        &D2D_RECT_F {
                            left: 0.0,
                            top,
                            right: split_x,
                            bottom: top + height,
                        },
                        D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
                    );
                    self.rt.DrawTextLayout(
                        origin,
                        &layout,
                        &sung_brush,
                        windows::Win32::Graphics::Direct2D::D2D1_DRAW_TEXT_OPTIONS_NONE,
                    );
                    self.rt.PopAxisAlignedClip();
                }
            }
            if let Ok(pending_brush) = self.rt.CreateSolidColorBrush(&pending_color, None) {
                if split_x < width {
                    self.rt.PushAxisAlignedClip(
                        &D2D_RECT_F {
                            left: split_x,
                            top,
                            right: width,
                            bottom: top + height,
                        },
                        D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
                    );
                    self.rt.DrawTextLayout(
                        origin,
                        &layout,
                        &pending_brush,
                        windows::Win32::Graphics::Direct2D::D2D1_DRAW_TEXT_OPTIONS_NONE,
                    );
                    self.rt.PopAxisAlignedClip();
                }
            }
        }

        fn process_commands(&mut self) -> bool {
            let mut dirty = false;
            while let Ok(cmd) = self.cmd_rx.try_recv() {
                match cmd {
                    DesktopLyricsCmd::SetVisible(vis) => {
                        self.visible = vis;
                        unsafe {
                            let _ = ShowWindow(self.hwnd, if vis { SW_SHOWNA } else { SW_HIDE });
                        }
                        if vis {
                            dirty = true;
                        }
                    }
                    DesktopLyricsCmd::SetUnlocked(unlocked) => {
                        if self.unlocked != unlocked {
                            self.unlocked = unlocked;
                            // 仅切换穿透与非激活属性，严禁重设窗口位置以防弹回！
                            unsafe {
                                let base = WS_EX_LAYERED.0 | WS_EX_TOPMOST.0 | WS_EX_TOOLWINDOW.0;
                                let next_ex = if unlocked {
                                    base
                                } else {
                                    base | WS_EX_TRANSPARENT.0 | WS_EX_NOACTIVATE.0
                                };
                                SetWindowLongPtrW(self.hwnd, GWL_EXSTYLE, next_ex as isize);
                                if !unlocked {
                                    let mut rc = RECT::default();
                                    if GetWindowRect(self.hwnd, &mut rc).is_ok() {
                                        let _ =
                                            self.ev_tx.send(DesktopLyricsEvent::PositionChanged {
                                                x: rc.left,
                                                y: rc.top,
                                            });
                                    }
                                }
                            }
                            dirty = true;
                        }
                    }
                    DesktopLyricsCmd::UpdateSnapshot(next) => {
                        let next_key = format!(
                            "{}|{}|{}|{}",
                            next.track_id, next.cur_time_ms, next.cur_text, next.next_text
                        );
                        if !self.last_line_key.is_empty()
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
                        dirty = true;
                    }
                    DesktopLyricsCmd::Shutdown => {
                        unsafe {
                            let _ = DestroyWindow(self.hwnd);
                            PostQuitMessage(0);
                        }
                        return false;
                    }
                }
            }
            if dirty {
                self.render();
            }
            true
        }
    }

    impl Drop for WindowCtx {
        fn drop(&mut self) {
            unsafe {
                let _ = KillTimer(Some(self.hwnd), TIMER_ROLL);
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
        match msg {
            WM_APP_CMD => {
                CTX.with(|cell| {
                    if let Some(ref mut ctx) = *cell.borrow_mut() {
                        ctx.process_commands();
                    }
                });
                LRESULT(0)
            }
            WM_TIMER if wparam.0 == TIMER_ROLL => {
                CTX.with(|cell| {
                    if let Some(ref mut ctx) = *cell.borrow_mut() {
                        ctx.render();
                    }
                });
                LRESULT(0)
            }
            WM_LBUTTONDOWN => {
                let unlocked =
                    CTX.with(|c| c.borrow().as_ref().map(|x| x.unlocked).unwrap_or(false));
                if unlocked {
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
                        if let Some(ref ctx) = *cell.borrow() {
                            let _ = ctx.ev_tx.send(DesktopLyricsEvent::PositionChanged {
                                x: rc.left,
                                y: rc.top,
                            });
                        }
                    });
                }
                LRESULT(0)
            }
            WM_SETCURSOR => {
                let unlocked =
                    CTX.with(|c| c.borrow().as_ref().map(|x| x.unlocked).unwrap_or(false));
                let cur_id = if unlocked { IDC_SIZEALL } else { IDC_ARROW };
                if let Ok(hcur) = LoadCursorW(None, cur_id) {
                    SetCursor(Some(hcur));
                    return LRESULT(1);
                }
                DefWindowProcW(hwnd, msg, wparam, lparam)
            }
            WM_CONTEXTMENU | WM_NCRBUTTONUP => LRESULT(0),
            WM_CLOSE => {
                // Alt+F4：仅隐藏窗口并通知主状态机关闭开关，绝不销毁窗口也不影响主程序
                let _ = ShowWindow(hwnd, SW_HIDE);
                CTX.with(|cell| {
                    if let Some(ref mut ctx) = *cell.borrow_mut() {
                        ctx.visible = false;
                        let _ = ctx.ev_tx.send(DesktopLyricsEvent::ClosedByUser);
                    }
                });
                LRESULT(0)
            }
            _ => DefWindowProcW(hwnd, msg, wparam, lparam),
        }
    }

    pub fn run_window_thread(
        initial_pos: Option<(i32, i32)>,
        initial_visible: bool,
        cmd_rx: std::sync::mpsc::Receiver<DesktopLyricsCmd>,
        ev_tx: mpsc::UnboundedSender<DesktopLyricsEvent>,
        hwnd_out: Arc<AtomicIsize>,
    ) {
        unsafe {
            let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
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

            let init_w = LOGICAL_W as i32;
            let init_h = LOGICAL_H as i32;
            let (x, y) = initial_pos.unwrap_or_else(|| {
                let cx = work.left + ((work.right - work.left) - init_w) / 2;
                let cy = work.bottom - init_h - 80;
                (cx, cy)
            });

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
                x,
                y,
                init_w,
                init_h,
                None,
                None,
                Some(hinst.into()),
                None,
            ) else {
                CoUninitialize();
                return;
            };

            let dpi = GetDpiForWindow(hwnd);
            let dpi_scale = if dpi > 0 { dpi as f32 / 96.0 } else { 1.0 };
            let phys_w = (LOGICAL_W * dpi_scale).round() as i32;
            let phys_h = (LOGICAL_H * dpi_scale).round() as i32;
            if phys_w != init_w || phys_h != init_h {
                let _ = windows::Win32::UI::WindowsAndMessaging::SetWindowPos(
                    hwnd,
                    None,
                    x,
                    y,
                    phys_w,
                    phys_h,
                    windows::Win32::UI::WindowsAndMessaging::SWP_NOZORDER
                        | windows::Win32::UI::WindowsAndMessaging::SWP_NOACTIVATE,
                );
            }

            let Ok(d2d_factory) =
                D2D1CreateFactory::<ID2D1Factory>(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)
            else {
                let _ = DestroyWindow(hwnd);
                CoUninitialize();
                return;
            };
            let Ok(dwrite_factory) =
                DWriteCreateFactory::<IDWriteFactory>(DWRITE_FACTORY_TYPE_SHARED)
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
                CoUninitialize();
                return;
            };

            let mut ctx = WindowCtx {
                hwnd,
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
                    font_size: 24,
                    is_dark: true,
                    brand_to_rgb: (139, 92, 246),
                },
                last_line_key: String::new(),
                leaving_lines: None,
                roll_started_at: None,
                _d2d_factory: d2d_factory,
                dwrite_factory,
                rt,
                dash_style,
                mem_dc,
                dib,
                old_obj,
            };

            if initial_visible {
                let _ = ShowWindow(hwnd, SW_SHOWNA);
                ctx.render();
            }

            CTX.with(|cell| {
                *cell.borrow_mut() = Some(ctx);
            });
            hwnd_out.store(hwnd.0 as isize, Ordering::Release);

            let mut msg = MSG::default();
            while GetMessageW(&mut msg, None, 0, 0).as_bool() {
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }

            CTX.with(|cell| {
                *cell.borrow_mut() = None;
            });
            CoUninitialize();
        }
    }
}
