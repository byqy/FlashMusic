//! Windows 系统托盘：鼠标悬浮显示迷你小窗、左键单击唤起主窗、右键工作区夹紧菜单（严格遵守 Shell WM_NULL 协议）

use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicU64, Ordering};
use tokio::sync::mpsc;

use crate::i18n::Texts;

static MINI_HWND_RAW: AtomicIsize = AtomicIsize::new(0);

/// 同步当前迷你小窗 HWND 给托盘模块（右键弹出菜单前可同步立即隐藏小窗，避免二者重叠）
pub fn set_mini_hwnd(hwnd: Option<isize>) {
    MINI_HWND_RAW.store(hwnd.unwrap_or(0), Ordering::SeqCst);
}

#[cfg(target_os = "windows")]
fn hide_mini_window_immediately() {
    let raw = MINI_HWND_RAW.load(Ordering::SeqCst);
    if raw != 0 {
        unsafe {
            use windows::Win32::Foundation::HWND;
            use windows::Win32::UI::WindowsAndMessaging::{ShowWindow, SW_HIDE};
            let _ = ShowWindow(HWND(raw as *mut core::ffi::c_void), SW_HIDE);
        }
    }
}

/// 托盘发往主应用循环的事件
#[derive(Debug, Clone, Copy)]
pub enum TrayAppEvent {
    /// 鼠标悬停在托盘图标上（已过 120ms 防误触延迟），携带物理锚点坐标与图标矩形
    HoverShow {
        x: i32,
        y: i32,
        rect: (i32, i32, i32, i32),
    },
    /// 鼠标离开托盘图标区域
    HoverLeave,
    /// 左键单击（或双击）：立即关闭迷你窗并唤起/聚焦主窗口
    OpenMain,
    /// 右键打开菜单前先收起迷你窗
    CloseMini,
    /// 右键菜单：切换桌面歌词开关
    MenuToggleLyrics,
    /// 右键菜单：切换调整桌面歌词位置
    MenuToggleAdjustLyrics,
    /// 右键菜单：安全退出程序
    MenuQuit,
}

static QUIT_CONFIRMED: AtomicBool = AtomicBool::new(false);

/// 标记安全退出落盘已确认（供 10 秒看门狗检测）
pub fn mark_quit_confirmed() {
    QUIT_CONFIRMED.store(true, Ordering::SeqCst);
}

/// 启动 10 秒安全退出兜底看门狗线程
pub fn arm_quit_watchdog() {
    QUIT_CONFIRMED.store(false, Ordering::SeqCst);
    std::thread::spawn(|| {
        std::thread::sleep(std::time::Duration::from_secs(10));
        if !QUIT_CONFIRMED.load(Ordering::SeqCst) {
            std::process::exit(0);
        }
    });
}

/// 工作区矩形（物理像素）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WorkArea {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

/// 将托盘右键菜单弹出坐标夹紧到显示器工作区内侧（留 4px 安全边距，绝不压任务栏）
pub fn clamp_tray_menu_point(x: i32, y: i32, work: WorkArea) -> (i32, i32) {
    const MENU_GAP: i32 = 4;
    let min_x = work.left + MENU_GAP;
    let max_x = (work.right - MENU_GAP).max(min_x);
    let min_y = work.top + MENU_GAP;
    let max_y = (work.bottom - MENU_GAP).max(min_y);
    (x.clamp(min_x, max_x), y.clamp(min_y, max_y))
}

/// 计算 320×190 迷你窗口的物理弹出坐标（水平居中于点击点，优先贴工作区底缘或点击点上方，四周留 8px 边距）
pub fn compute_mini_window_pos(
    click_x: i32,
    click_y: i32,
    win_w: i32,
    win_h: i32,
    work: WorkArea,
) -> (i32, i32) {
    const GAP: i32 = 8;
    let min_x = work.left + GAP;
    let max_x = (work.right - win_w - GAP).max(min_x);
    let min_y = work.top + GAP;
    let max_y = (work.bottom - win_h - GAP).max(min_y);

    let x = (click_x - win_w / 2).clamp(min_x, max_x);
    let preferred_y = if click_y >= work.bottom {
        work.bottom - win_h - GAP
    } else if click_y <= work.top {
        work.top + GAP
    } else {
        click_y - win_h - GAP
    };
    let y = preferred_y.clamp(min_y, max_y);
    (x, y)
}

/// 获取指定物理点所在显示器的工作区矩形与 DPI 缩放比
#[cfg(target_os = "windows")]
pub fn monitor_work_area_at(x: i32, y: i32) -> (WorkArea, f32) {
    use windows::Win32::Foundation::POINT;
    use windows::Win32::Graphics::Gdi::{
        GetMonitorInfoW, MonitorFromPoint, MONITORINFO, MONITOR_DEFAULTTONEAREST,
    };
    use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};

    unsafe {
        let hmon = MonitorFromPoint(POINT { x, y }, MONITOR_DEFAULTTONEAREST);
        let mut info = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        let work = if GetMonitorInfoW(hmon, &mut info).as_bool() {
            WorkArea {
                left: info.rcWork.left,
                top: info.rcWork.top,
                right: info.rcWork.right,
                bottom: info.rcWork.bottom,
            }
        } else {
            WorkArea {
                left: 0,
                top: 0,
                right: 1920,
                bottom: 1040,
            }
        };
        let mut dpi_x = 96u32;
        let mut dpi_y = 96u32;
        let scale = if GetDpiForMonitor(hmon, MDT_EFFECTIVE_DPI, &mut dpi_x, &mut dpi_y).is_ok()
            && dpi_x > 0
        {
            dpi_x as f32 / 96.0
        } else {
            1.0
        };
        (work, scale)
    }
}

#[cfg(not(target_os = "windows"))]
pub fn monitor_work_area_at(_x: i32, _y: i32) -> (WorkArea, f32) {
    (
        WorkArea {
            left: 0,
            top: 0,
            right: 1920,
            bottom: 1040,
        },
        1.0,
    )
}

/// 检测当前鼠标物理坐标是否位于迷你小窗（含 16px 过渡桥接边距）或托盘图标（含 8px 边距）内
pub fn is_cursor_near_mini_or_tray(
    mini_hwnd: Option<isize>,
    tray_rect: Option<(i32, i32, i32, i32)>,
) -> bool {
    #[cfg(target_os = "windows")]
    unsafe {
        use windows::Win32::Foundation::{HWND, POINT, RECT};
        use windows::Win32::UI::WindowsAndMessaging::{GetCursorPos, GetWindowRect};

        let mut pt = POINT::default();
        if GetCursorPos(&mut pt).is_err() {
            return false;
        }
        if let Some((l, t, r, b)) = tray_rect {
            const TRAY_PAD: i32 = 8;
            if pt.x >= l - TRAY_PAD
                && pt.x <= r + TRAY_PAD
                && pt.y >= t - TRAY_PAD
                && pt.y <= b + TRAY_PAD
            {
                return true;
            }
        }
        if let Some(raw) = mini_hwnd {
            let hwnd = HWND(raw as *mut core::ffi::c_void);
            let mut rect = RECT::default();
            if GetWindowRect(hwnd, &mut rect).is_ok() {
                const MINI_BRIDGE_PAD: i32 = 16;
                if pt.x >= rect.left - MINI_BRIDGE_PAD
                    && pt.x <= rect.right + MINI_BRIDGE_PAD
                    && pt.y >= rect.top - MINI_BRIDGE_PAD
                    && pt.y <= rect.bottom + MINI_BRIDGE_PAD
                {
                    return true;
                }
            }
        }
        false
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = (mini_hwnd, tray_rect);
        false
    }
}

/// 为迷你播放器窗口设置 WS_EX_TOOLWINDOW（使其不进任务栏）
pub fn apply_tool_window_style(hwnd_raw: isize) {
    #[cfg(target_os = "windows")]
    unsafe {
        use windows::Win32::Foundation::HWND;
        use windows::Win32::UI::WindowsAndMessaging::{
            GetWindowLongW, SetWindowLongW, SetWindowPos, GWL_EXSTYLE, SWP_FRAMECHANGED,
            SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER, WS_EX_APPWINDOW,
            WS_EX_TOOLWINDOW,
        };
        let hwnd = HWND(hwnd_raw as *mut core::ffi::c_void);
        let cur = GetWindowLongW(hwnd, GWL_EXSTYLE) as u32;
        let next = (cur | WS_EX_TOOLWINDOW.0) & !WS_EX_APPWINDOW.0;
        SetWindowLongW(hwnd, GWL_EXSTYLE, next as i32);
        let _ = SetWindowPos(
            hwnd,
            None,
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED,
        );
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = hwnd_raw;
    }
}

/// 从可执行文件内嵌资源（`assets/icons/icon.ico`，资源 ID 1）加载 32×32 默认紫托盘图标
fn decode_tray_icon() -> Result<tray_icon::Icon, String> {
    tray_icon::Icon::from_resource(1, Some((32, 32))).map_err(|e| e.to_string())
}

/// 系统托盘管理器（持有 TrayIcon 与三语勾选菜单项）
pub struct SystemTray {
    alive: std::sync::Arc<std::sync::atomic::AtomicBool>,
    _tray: tray_icon::TrayIcon,
    _menu: tray_icon::menu::Menu,
    item_lyrics: tray_icon::menu::CheckMenuItem,
    item_adjust: tray_icon::menu::CheckMenuItem,
    item_quit: tray_icon::menu::MenuItem,
}

impl Drop for SystemTray {
    fn drop(&mut self) {
        // 先置位失效标记并摘除全局回调，防止 _tray/_menu 析构后仍访问悬垂 HWND/HMENU
        self.alive.store(false, Ordering::Release);
        tray_icon::TrayIconEvent::set_event_handler::<fn(tray_icon::TrayIconEvent)>(None);
    }
}

impl SystemTray {
    /// 初始化系统托盘并返回事件接收通道
    pub fn new(
        t: &Texts,
        lyrics_enabled: bool,
        lyrics_unlocked: bool,
    ) -> Result<(Self, mpsc::UnboundedReceiver<TrayAppEvent>), String> {
        use std::sync::{Arc, Mutex};
        use std::time::{Duration, Instant};
        use tray_icon::menu::{CheckMenuItem, ContextMenu, Menu, MenuItem};
        use tray_icon::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};

        let icon = decode_tray_icon()?;
        let item_lyrics = CheckMenuItem::new(t.desktop_lyrics, true, lyrics_enabled, None);
        let item_adjust =
            CheckMenuItem::new(t.tray_adjust_lyrics, lyrics_enabled, lyrics_unlocked, None);
        let item_quit = MenuItem::new(t.tray_exit, true, None);

        let menu = Menu::new();
        menu.append(&item_lyrics).map_err(|e| e.to_string())?;
        menu.append(&item_adjust).map_err(|e| e.to_string())?;
        menu.append(&item_quit).map_err(|e| e.to_string())?;

        // 不绑定 with_menu（右键菜单由下方 Win32 工作区夹紧单次弹出），
        // 且不设置系统 tooltip，避免鼠标悬浮时原生 "FlashMusic" 提示框遮挡迷你小窗。
        let tray = TrayIconBuilder::new()
            .with_icon(icon)
            .with_menu_on_left_click(false)
            .build()
            .map_err(|e| e.to_string())?;

        let (tx, rx) = mpsc::unbounded_channel();

        #[cfg(target_os = "windows")]
        let menu_hwnd_raw = tray.window_handle() as isize;
        #[cfg(target_os = "windows")]
        let hmenu_raw = menu.hpopupmenu();

        let hover_gen = Arc::new(AtomicU64::new(0));
        let last_hover_arm = Arc::new(Mutex::new(Option::<Instant>::None));
        let last_click = Arc::new(Mutex::new(Option::<Instant>::None));

        let alive = Arc::new(std::sync::atomic::AtomicBool::new(true));
        let alive_cb = alive.clone();
        let tx_ev = tx;
        TrayIconEvent::set_event_handler(Some(move |event: TrayIconEvent| {
            if !alive_cb.load(Ordering::Acquire) {
                return;
            }
            match event {
                // tray-icon 0.25 在 Windows 上存在 entered 状态不复位导致后续悬浮只发 Move 不发 Enter 的已知问题，
                // 因此同时监听 Enter 与 Move，并用真实 GetCursorPos 复核悬停状态，确保每次悬浮都稳定弹出。
                TrayIconEvent::Enter { position, rect, .. }
                | TrayIconEvent::Move { position, rect, .. } => {
                    let within_click = last_click
                        .lock()
                        .ok()
                        .and_then(|g| *g)
                        .map(|t0| t0.elapsed() < Duration::from_millis(450))
                        .unwrap_or(false);
                    if within_click {
                        return;
                    }
                    if let Ok(mut guard) = last_hover_arm.lock() {
                        if guard.is_some_and(|t0| t0.elapsed() < Duration::from_millis(90)) {
                            return;
                        }
                        *guard = Some(Instant::now());
                    }
                    let gen_id = hover_gen.fetch_add(1, Ordering::SeqCst) + 1;
                    let gen_c = hover_gen.clone();
                    let last_click_c = last_click.clone();
                    let tx_c = tx_ev.clone();

                    let rl = rect.position.x.round() as i32;
                    let rt = rect.position.y.round() as i32;
                    let rw = rect.size.width as i32;
                    let rh = rect.size.height as i32;
                    let (px, py, icon_rect) = if rw > 0 && rh > 0 {
                        (rl + rw / 2, rt + rh / 2, (rl, rt, rl + rw, rt + rh))
                    } else {
                        let x = position.x.round() as i32;
                        let y = position.y.round() as i32;
                        (x, y, (x - 16, y - 16, x + 16, y + 16))
                    };

                    std::thread::spawn(move || {
                        std::thread::sleep(Duration::from_millis(90));
                        if gen_c.load(Ordering::SeqCst) != gen_id {
                            return;
                        }
                        let clicked_recently = last_click_c
                            .lock()
                            .ok()
                            .and_then(|g| *g)
                            .map(|t0| t0.elapsed() < Duration::from_millis(450))
                            .unwrap_or(false);
                        if !clicked_recently && is_cursor_near_mini_or_tray(None, Some(icon_rect)) {
                            let _ = tx_c.send(TrayAppEvent::HoverShow {
                                x: px,
                                y: py,
                                rect: icon_rect,
                            });
                            crate::win::notify_background_wake();
                        }
                    });
                }
                TrayIconEvent::Leave { .. } => {
                    let _ = tx_ev.send(TrayAppEvent::HoverLeave);
                    crate::win::notify_background_wake();
                }
                TrayIconEvent::Click {
                    button: MouseButton::Left,
                    button_state: MouseButtonState::Up,
                    ..
                }
                | TrayIconEvent::DoubleClick {
                    button: MouseButton::Left,
                    ..
                } => {
                    hover_gen.fetch_add(1, Ordering::SeqCst);
                    if let Ok(mut g) = last_click.lock() {
                        *g = Some(Instant::now());
                    }
                    #[cfg(target_os = "windows")]
                    unsafe {
                        use windows::Win32::System::Threading::GetCurrentProcessId;
                        use windows::Win32::UI::WindowsAndMessaging::AllowSetForegroundWindow;
                        let _ = AllowSetForegroundWindow(GetCurrentProcessId());
                    }
                    let _ = tx_ev.send(TrayAppEvent::OpenMain);
                    crate::win::notify_background_wake();
                }
                TrayIconEvent::Click {
                    button: MouseButton::Right,
                    button_state: MouseButtonState::Up,
                    position,
                    ..
                } => {
                    hover_gen.fetch_add(1, Ordering::SeqCst);
                    if let Ok(mut g) = last_click.lock() {
                        *g = Some(Instant::now());
                    }
                    let _ = tx_ev.send(TrayAppEvent::CloseMini);
                    crate::win::notify_background_wake();
                    #[cfg(target_os = "windows")]
                    {
                        // 先同步隐藏迷你小窗，确保右键菜单与小窗绝不同时出现
                        hide_mini_window_immediately();
                        let px = position.x.round() as i32;
                        let py = position.y.round() as i32;
                        show_tray_context_menu_win32(menu_hwnd_raw, hmenu_raw, px, py, &tx_ev);
                    }
                }
                _ => {}
            }
        }));

        Ok((
            Self {
                alive,
                _tray: tray,
                _menu: menu,
                item_lyrics,
                item_adjust,
                item_quit,
            },
            rx,
        ))
    }

    /// 同步右键菜单三语文案与桌面歌词勾选状态
    pub fn sync_menu(&self, t: &Texts, lyrics_enabled: bool, lyrics_unlocked: bool) {
        self.item_lyrics.set_text(t.desktop_lyrics);
        self.item_lyrics.set_checked(lyrics_enabled);
        self.item_adjust.set_text(t.tray_adjust_lyrics);
        self.item_adjust.set_enabled(lyrics_enabled);
        self.item_adjust
            .set_checked(lyrics_enabled && lyrics_unlocked);
        self.item_quit.set_text(t.tray_exit);
    }
}

#[cfg(target_os = "windows")]
fn show_tray_context_menu_win32(
    menu_hwnd_raw: isize,
    hmenu_raw: isize,
    click_x: i32,
    click_y: i32,
    tx: &mpsc::UnboundedSender<TrayAppEvent>,
) {
    use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
    use windows::Win32::UI::WindowsAndMessaging::{
        GetMenuItemID, PostMessageW, SetForegroundWindow, TrackPopupMenuEx, HMENU, TPM_LEFTALIGN,
        TPM_RETURNCMD, TPM_RIGHTBUTTON, TPM_WORKAREA, WM_NULL,
    };

    let (work, _) = monitor_work_area_at(click_x, click_y);
    let (x, y) = clamp_tray_menu_point(click_x, click_y, work);
    let hwnd = HWND(menu_hwnd_raw as *mut core::ffi::c_void);
    let hmenu = HMENU(hmenu_raw as *mut core::ffi::c_void);

    unsafe {
        let _ = SetForegroundWindow(hwnd);
        let flags = TPM_LEFTALIGN | TPM_RETURNCMD | TPM_RIGHTBUTTON | TPM_WORKAREA;
        let cmd = TrackPopupMenuEx(hmenu, flags.0, x, y, hwnd, None);
        // 强制收尾协议：必须立刻投递 WM_NULL 释放 Explorer 菜单捕获，否则全系统鼠标左键失灵！
        let _ = PostMessageW(Some(hwnd), WM_NULL, WPARAM(0), LPARAM(0));

        if cmd.0 != 0 {
            let cmd_id = cmd.0 as u32;
            let id0 = GetMenuItemID(hmenu, 0);
            let id1 = GetMenuItemID(hmenu, 1);
            let id2 = GetMenuItemID(hmenu, 2);
            if cmd_id == id0 {
                let _ = tx.send(TrayAppEvent::MenuToggleLyrics);
                crate::win::notify_background_wake();
            } else if cmd_id == id1 {
                let _ = tx.send(TrayAppEvent::MenuToggleAdjustLyrics);
                crate::win::notify_background_wake();
            } else if cmd_id == id2 {
                let _ = tx.send(TrayAppEvent::MenuQuit);
                crate::win::notify_background_wake();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clamp_tray_menu_respects_work_area_on_all_four_taskbar_edges() {
        // 任务栏在底部
        let bottom_bar = WorkArea {
            left: 0,
            top: 0,
            right: 1920,
            bottom: 1032,
        };
        assert_eq!(clamp_tray_menu_point(1850, 1060, bottom_bar), (1850, 1028));

        // 任务栏在顶部
        let top_bar = WorkArea {
            left: 0,
            top: 48,
            right: 1920,
            bottom: 1080,
        };
        assert_eq!(clamp_tray_menu_point(1850, 20, top_bar), (1850, 52));

        // 任务栏在左侧
        let left_bar = WorkArea {
            left: 60,
            top: 0,
            right: 1920,
            bottom: 1080,
        };
        assert_eq!(clamp_tray_menu_point(20, 900, left_bar), (64, 900));

        // 任务栏在右侧
        let right_bar = WorkArea {
            left: 0,
            top: 0,
            right: 1860,
            bottom: 1080,
        };
        assert_eq!(clamp_tray_menu_point(1900, 900, right_bar), (1856, 900));
    }

    #[test]
    fn mini_window_position_clamps_cleanly_inside_work_area() {
        let work = WorkArea {
            left: 0,
            top: 0,
            right: 1920,
            bottom: 1032,
        };
        let (x, y) = compute_mini_window_pos(1880, 1056, 320, 190, work);
        assert_eq!(x, 1920 - 320 - 8);
        assert_eq!(y, 1032 - 190 - 8);
    }
}
