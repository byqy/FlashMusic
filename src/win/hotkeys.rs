//! Windows 系统全局热键（RegisterHotKey）、硬件媒体键与 Windows SMTC 媒体浮层集成
//!
//! 独立隐藏顶级窗口运行于轻量后台消息线程（严格 GetMessageW 阻塞，空闲 0% CPU）；
//! SMTC 可用时由系统媒体会话接管多媒体键与蓝牙耳机线控并在音量浮层展示曲名，
//! SMTC 不可用时自动回退至 RegisterHotKey 注册 VK_MEDIA_*。

use std::collections::HashSet;
use std::sync::mpsc as std_mpsc;

use tokio::sync::mpsc;

use crate::utils::shortcuts::{ShortcutAction, ShortcutSettings};

/// 后台热键 / 媒体键 / SMTC 回传给 UI 的事件
#[derive(Debug, Clone)]
pub enum HotkeyEvent {
    Action(ShortcutAction),
    MediaPlay,
    MediaPause,
    MediaPlayPause,
    MediaStop,
    MediaNext,
    MediaPrev,
    RegistrationReport {
        failed_global: HashSet<ShortcutAction>,
        smtc_available: bool,
    },
}

/// 同步到 Windows SMTC 媒体浮层的最小状态快照（严禁读取 ID3 歌手，固定展示 "FlashMusic"）
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct SmtcSnapshot {
    pub enabled: bool,
    pub is_playing: bool,
    pub has_track: bool,
    pub title: String,
}

#[allow(dead_code)]
enum HotkeyCmd {
    ApplySettings(ShortcutSettings),
    SetSuspended(bool),
    UpdateSmtc(SmtcSnapshot),
    Shutdown,
}

/// 系统全局热键与 SMTC 控制器句柄
pub struct HotkeyManagerHandle {
    #[cfg(target_os = "windows")]
    cmd_tx: Option<std_mpsc::Sender<HotkeyCmd>>,
    #[cfg(target_os = "windows")]
    hwnd: std::sync::Arc<std::sync::atomic::AtomicIsize>,
    #[cfg(target_os = "windows")]
    thread: Option<std::thread::JoinHandle<()>>,
}

impl HotkeyManagerHandle {
    /// 启动后台热键与 SMTC 消息线程
    pub fn spawn(
        settings: &ShortcutSettings,
        initial_smtc: SmtcSnapshot,
    ) -> (Self, mpsc::UnboundedReceiver<HotkeyEvent>) {
        let (event_tx, event_rx) = mpsc::unbounded_channel();

        #[cfg(target_os = "windows")]
        {
            let (cmd_tx, cmd_rx) = std_mpsc::channel();
            let hwnd_atomic = std::sync::Arc::new(std::sync::atomic::AtomicIsize::new(0));
            let hwnd_for_thread = hwnd_atomic.clone();
            let init_settings = settings.clone();

            let thread = std::thread::Builder::new()
                .name("flashmusic-hotkeys".to_string())
                .spawn(move || {
                    imp::run_message_loop(
                        init_settings,
                        initial_smtc,
                        cmd_rx,
                        event_tx,
                        hwnd_for_thread,
                    );
                })
                .ok();

            (
                Self {
                    cmd_tx: Some(cmd_tx),
                    hwnd: hwnd_atomic,
                    thread,
                },
                event_rx,
            )
        }

        #[cfg(not(target_os = "windows"))]
        {
            let _ = (settings, initial_smtc, event_tx);
            (Self {}, event_rx)
        }
    }

    /// 应用新的快捷键配置并重新注册系统热键
    pub fn apply_settings(&self, settings: &ShortcutSettings) {
        #[cfg(target_os = "windows")]
        self.send_cmd(HotkeyCmd::ApplySettings(settings.clone()));
        #[cfg(not(target_os = "windows"))]
        let _ = settings;
    }

    /// 临时挂起或恢复全局热键（快捷键录入态期间挂起，防止触发已有全局绑定）
    pub fn set_suspended(&self, suspended: bool) {
        #[cfg(target_os = "windows")]
        self.send_cmd(HotkeyCmd::SetSuspended(suspended));
        #[cfg(not(target_os = "windows"))]
        let _ = suspended;
    }

    /// 推送最新播放状态与标题到 Windows SMTC 浮层
    pub fn update_smtc(&self, snapshot: SmtcSnapshot) {
        #[cfg(target_os = "windows")]
        self.send_cmd(HotkeyCmd::UpdateSmtc(snapshot));
        #[cfg(not(target_os = "windows"))]
        let _ = snapshot;
    }

    /// 反注册全部热键、关闭 SMTC 并退出后台消息线程
    pub fn shutdown(&mut self) {
        #[cfg(target_os = "windows")]
        {
            if let Some(tx) = self.cmd_tx.take() {
                let _ = tx.send(HotkeyCmd::Shutdown);
                imp::wake_hwnd(self.hwnd.load(std::sync::atomic::Ordering::Acquire));
            }
            if let Some(join) = self.thread.take() {
                let _ = join.join();
            }
        }
    }

    #[cfg(target_os = "windows")]
    fn send_cmd(&self, cmd: HotkeyCmd) {
        if let Some(ref tx) = self.cmd_tx {
            if tx.send(cmd).is_ok() {
                imp::wake_hwnd(self.hwnd.load(std::sync::atomic::Ordering::Acquire));
            }
        }
    }
}

impl Drop for HotkeyManagerHandle {
    fn drop(&mut self) {
        self.shutdown();
    }
}

#[cfg(target_os = "windows")]
mod imp {
    use super::*;
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    use std::sync::atomic::{AtomicIsize, Ordering};
    use std::sync::Arc;
    use windows::core::{HSTRING, PCWSTR};
    use windows::Foundation::TypedEventHandler;
    use windows::Media::{
        MediaPlaybackStatus, MediaPlaybackType, SystemMediaTransportControls,
        SystemMediaTransportControlsButton, SystemMediaTransportControlsButtonPressedEventArgs,
    };
    use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
    use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED};
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows::Win32::System::WinRT::ISystemMediaTransportControlsInterop;
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        RegisterHotKey, UnregisterHotKey, HOT_KEY_MODIFIERS, MOD_NOREPEAT,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetMessageW,
        GetWindowLongPtrW, PostMessageW, PostQuitMessage, RegisterClassW, SetWindowLongPtrW,
        TranslateMessage, CREATESTRUCTW, GWLP_USERDATA, MSG, WM_APP, WM_HOTKEY, WM_NCCREATE,
        WNDCLASSW, WS_OVERLAPPED,
    };

    const WM_HOTKEY_CMD: u32 = WM_APP + 1;
    const MEDIA_HOTKEY_PLAY_PAUSE: i32 = 2001;
    const MEDIA_HOTKEY_NEXT: i32 = 2002;
    const MEDIA_HOTKEY_PREV: i32 = 2003;
    const MEDIA_HOTKEY_STOP: i32 = 2004;

    const VK_MEDIA_NEXT_TRACK: u32 = 0xB0;
    const VK_MEDIA_PREV_TRACK: u32 = 0xB1;
    const VK_MEDIA_STOP: u32 = 0xB2;
    const VK_MEDIA_PLAY_PAUSE: u32 = 0xB3;

    pub(super) fn wake_hwnd(raw: isize) {
        if raw != 0 {
            let hwnd = HWND(raw as *mut core::ffi::c_void);
            unsafe {
                let _ = PostMessageW(Some(hwnd), WM_HOTKEY_CMD, WPARAM(0), LPARAM(0));
            }
        }
    }

    fn wide_null(s: &str) -> Vec<u16> {
        OsStr::new(s).encode_wide().chain(Some(0)).collect()
    }

    fn init_smtc(
        hwnd: HWND,
        event_tx: mpsc::UnboundedSender<HotkeyEvent>,
    ) -> Option<(SystemMediaTransportControls, i64)> {
        let interop: ISystemMediaTransportControlsInterop = windows::core::factory::<
            SystemMediaTransportControls,
            ISystemMediaTransportControlsInterop,
        >()
        .ok()?;
        let smtc: SystemMediaTransportControls = unsafe { interop.GetForWindow(hwnd).ok()? };
        let handler = TypedEventHandler::<
            SystemMediaTransportControls,
            SystemMediaTransportControlsButtonPressedEventArgs,
        >::new(move |_sender, args| {
            let Some(args) = args.as_ref() else {
                return Ok(());
            };
            let btn = match args.Button() {
                Ok(b) => b,
                Err(_) => return Ok(()),
            };
            let ev = match btn {
                SystemMediaTransportControlsButton::Play => Some(HotkeyEvent::MediaPlay),
                SystemMediaTransportControlsButton::Pause => Some(HotkeyEvent::MediaPause),
                SystemMediaTransportControlsButton::Stop => Some(HotkeyEvent::MediaStop),
                SystemMediaTransportControlsButton::Next => Some(HotkeyEvent::MediaNext),
                SystemMediaTransportControlsButton::Previous => Some(HotkeyEvent::MediaPrev),
                _ => None,
            };
            if let Some(ev) = ev {
                let _ = event_tx.send(ev);
                crate::win::notify_background_wake();
            }
            Ok(())
        });
        let token = smtc.ButtonPressed(&handler).ok()?;
        Some((smtc, token))
    }

    fn apply_smtc_snapshot(smtc: &SystemMediaTransportControls, snap: &SmtcSnapshot) {
        if !snap.enabled {
            let _ = smtc.SetPlaybackStatus(MediaPlaybackStatus::Closed);
            let _ = smtc.SetIsEnabled(false);
            return;
        }
        let _ = smtc.SetIsEnabled(true);
        let _ = smtc.SetIsPlayEnabled(true);
        let _ = smtc.SetIsPauseEnabled(true);
        let _ = smtc.SetIsStopEnabled(true);
        let _ = smtc.SetIsNextEnabled(true);
        let _ = smtc.SetIsPreviousEnabled(true);

        let status = if !snap.has_track {
            MediaPlaybackStatus::Stopped
        } else if snap.is_playing {
            MediaPlaybackStatus::Playing
        } else {
            MediaPlaybackStatus::Paused
        };
        let _ = smtc.SetPlaybackStatus(status);

        if let Ok(updater) = smtc.DisplayUpdater() {
            let _ = updater.SetType(MediaPlaybackType::Music);
            if let Ok(music) = updater.MusicProperties() {
                let title = if snap.title.trim().is_empty() {
                    "FlashMusic"
                } else {
                    snap.title.as_str()
                };
                let _ = music.SetTitle(&HSTRING::from(title));
                // 铁律：严禁读取 ID3 歌手标签，统一固定为 FlashMusic
                let _ = music.SetArtist(&HSTRING::from("FlashMusic"));
            }
            let _ = updater.Update();
        }
    }

    fn unregister_all(hwnd: HWND, registered_ids: &mut Vec<i32>) {
        for id in registered_ids.drain(..) {
            unsafe {
                let _ = UnregisterHotKey(Some(hwnd), id);
            }
        }
    }

    fn apply_hotkeys(
        hwnd: HWND,
        settings: &ShortcutSettings,
        suspended: bool,
        smtc_available: bool,
        registered_ids: &mut Vec<i32>,
        event_tx: &mpsc::UnboundedSender<HotkeyEvent>,
    ) {
        unregister_all(hwnd, registered_ids);

        let mut failed_global = HashSet::new();
        if !suspended && settings.global_enabled {
            for &action in crate::utils::shortcuts::ALL_SHORTCUT_ACTIONS {
                let Some(raw) =
                    settings.get(action, crate::utils::shortcuts::ShortcutScope::Global)
                else {
                    continue;
                };
                let Some(combo) = crate::utils::shortcuts::ShortcutCombo::parse(raw) else {
                    continue;
                };
                if !combo.is_valid_global() {
                    continue;
                }
                let Some((mods, vk)) = combo.to_win32_hotkey(action.allow_repeat()) else {
                    failed_global.insert(action);
                    continue;
                };
                let id = action.win32_hotkey_id();
                let res = unsafe { RegisterHotKey(Some(hwnd), id, HOT_KEY_MODIFIERS(mods), vk) };
                if res.is_ok() {
                    registered_ids.push(id);
                } else {
                    failed_global.insert(action);
                }
            }
        }

        // 仅在 SMTC 不可用时回退用 RegisterHotKey 注册硬件多媒体键，避免抢占 Windows 媒体会话
        if !suspended && settings.media_keys_enabled && !smtc_available {
            let media_keys = [
                (MEDIA_HOTKEY_PLAY_PAUSE, VK_MEDIA_PLAY_PAUSE),
                (MEDIA_HOTKEY_NEXT, VK_MEDIA_NEXT_TRACK),
                (MEDIA_HOTKEY_PREV, VK_MEDIA_PREV_TRACK),
                (MEDIA_HOTKEY_STOP, VK_MEDIA_STOP),
            ];
            for (id, vk) in media_keys {
                if unsafe { RegisterHotKey(Some(hwnd), id, MOD_NOREPEAT, vk) }.is_ok() {
                    registered_ids.push(id);
                }
            }
        }

        let _ = event_tx.send(HotkeyEvent::RegistrationReport {
            failed_global,
            smtc_available,
        });
        crate::win::notify_background_wake();
    }

    unsafe extern "system" fn wnd_proc(
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        if msg == WM_NCCREATE {
            let cs = lparam.0 as *const CREATESTRUCTW;
            if !cs.is_null() {
                unsafe {
                    SetWindowLongPtrW(hwnd, GWLP_USERDATA, (*cs).lpCreateParams as isize);
                }
            }
            return unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) };
        }
        if msg == WM_HOTKEY {
            let ptr = unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) }
                as *const mpsc::UnboundedSender<HotkeyEvent>;
            if !ptr.is_null() {
                let tx = unsafe { &*ptr };
                let id = wparam.0 as i32;
                let ev = match id {
                    MEDIA_HOTKEY_PLAY_PAUSE => Some(HotkeyEvent::MediaPlayPause),
                    MEDIA_HOTKEY_NEXT => Some(HotkeyEvent::MediaNext),
                    MEDIA_HOTKEY_PREV => Some(HotkeyEvent::MediaPrev),
                    MEDIA_HOTKEY_STOP => Some(HotkeyEvent::MediaStop),
                    _ => ShortcutAction::from_win32_hotkey_id(id).map(HotkeyEvent::Action),
                };
                if let Some(ev) = ev {
                    let _ = tx.send(ev);
                    crate::win::notify_background_wake();
                }
            }
            return LRESULT(0);
        }
        unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
    }

    pub(super) fn run_message_loop(
        mut settings: ShortcutSettings,
        mut smtc_snapshot: SmtcSnapshot,
        cmd_rx: std_mpsc::Receiver<HotkeyCmd>,
        event_tx: mpsc::UnboundedSender<HotkeyEvent>,
        hwnd_out: Arc<AtomicIsize>,
    ) {
        unsafe {
            let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        }

        let class_name = wide_null("FlashMusicHotkeyHost");
        let hinst = unsafe { GetModuleHandleW(None).unwrap_or_default() };
        let wc = WNDCLASSW {
            lpfnWndProc: Some(wnd_proc),
            hInstance: hinst.into(),
            lpszClassName: PCWSTR(class_name.as_ptr()),
            ..Default::default()
        };
        unsafe {
            let _ = RegisterClassW(&wc);
        }

        // 仅向 GWLP_USERDATA 存放只读的 sender 指针，杜绝 Box<LoopState> 别名 UB
        let tx_raw = Box::into_raw(Box::new(event_tx.clone()));
        let mut registered_ids: Vec<i32> = Vec::new();

        // 必须创建真实隐藏顶级窗口（严禁用 HWND_MESSAGE），否则 SMTC GetForWindow 会失败
        let hwnd = unsafe {
            CreateWindowExW(
                Default::default(),
                PCWSTR(class_name.as_ptr()),
                PCWSTR(class_name.as_ptr()),
                WS_OVERLAPPED,
                0,
                0,
                0,
                0,
                None,
                None,
                Some(hinst.into()),
                Some(tx_raw.cast()),
            )
        };
        let Ok(hwnd) = hwnd else {
            unsafe {
                drop(Box::from_raw(tx_raw));
                CoUninitialize();
            }
            return;
        };

        hwnd_out.store(hwnd.0 as isize, Ordering::Release);

        let smtc_state = init_smtc(hwnd, event_tx.clone());
        let smtc_available = smtc_state.is_some();
        if let Some((ref smtc, _)) = smtc_state {
            let mut init_snap = smtc_snapshot.clone();
            init_snap.enabled = settings.media_keys_enabled;
            apply_smtc_snapshot(smtc, &init_snap);
            smtc_snapshot = init_snap;
        }

        let mut suspended = false;
        apply_hotkeys(
            hwnd,
            &settings,
            suspended,
            smtc_available,
            &mut registered_ids,
            &event_tx,
        );

        // 先消费创建窗口期间可能已经入队的命令
        let mut should_quit = false;
        while let Ok(cmd) = cmd_rx.try_recv() {
            match cmd {
                HotkeyCmd::ApplySettings(next) => {
                    settings = next;
                    apply_hotkeys(
                        hwnd,
                        &settings,
                        suspended,
                        smtc_available,
                        &mut registered_ids,
                        &event_tx,
                    );
                    if let Some((ref smtc, _)) = smtc_state {
                        let mut snap = smtc_snapshot.clone();
                        snap.enabled = settings.media_keys_enabled;
                        apply_smtc_snapshot(smtc, &snap);
                        smtc_snapshot = snap;
                    }
                }
                HotkeyCmd::SetSuspended(s) => {
                    suspended = s;
                    apply_hotkeys(
                        hwnd,
                        &settings,
                        suspended,
                        smtc_available,
                        &mut registered_ids,
                        &event_tx,
                    );
                }
                HotkeyCmd::UpdateSmtc(snap) => {
                    smtc_snapshot = snap;
                    if let Some((ref smtc, _)) = smtc_state {
                        apply_smtc_snapshot(smtc, &smtc_snapshot);
                    }
                }
                HotkeyCmd::Shutdown => {
                    should_quit = true;
                    break;
                }
            }
        }

        if !should_quit {
            let mut msg = MSG::default();
            loop {
                let ret = unsafe { GetMessageW(&mut msg, None, 0, 0) };
                if ret.0 <= 0 {
                    break;
                }
                if msg.message == WM_HOTKEY_CMD {
                    while let Ok(cmd) = cmd_rx.try_recv() {
                        match cmd {
                            HotkeyCmd::ApplySettings(next) => {
                                settings = next;
                                apply_hotkeys(
                                    hwnd,
                                    &settings,
                                    suspended,
                                    smtc_available,
                                    &mut registered_ids,
                                    &event_tx,
                                );
                                if let Some((ref smtc, _)) = smtc_state {
                                    let mut snap = smtc_snapshot.clone();
                                    snap.enabled = settings.media_keys_enabled;
                                    apply_smtc_snapshot(smtc, &snap);
                                    smtc_snapshot = snap;
                                }
                            }
                            HotkeyCmd::SetSuspended(s) => {
                                suspended = s;
                                apply_hotkeys(
                                    hwnd,
                                    &settings,
                                    suspended,
                                    smtc_available,
                                    &mut registered_ids,
                                    &event_tx,
                                );
                            }
                            HotkeyCmd::UpdateSmtc(snap) => {
                                smtc_snapshot = snap;
                                if let Some((ref smtc, _)) = smtc_state {
                                    apply_smtc_snapshot(smtc, &smtc_snapshot);
                                }
                            }
                            HotkeyCmd::Shutdown => {
                                should_quit = true;
                                break;
                            }
                        }
                    }
                    if should_quit {
                        break;
                    }
                    continue;
                }
                unsafe {
                    let _ = TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
            }
        }

        unregister_all(hwnd, &mut registered_ids);
        if let Some((smtc, token)) = smtc_state {
            let _ = smtc.SetPlaybackStatus(MediaPlaybackStatus::Closed);
            let _ = smtc.SetIsEnabled(false);
            let _ = smtc.RemoveButtonPressed(token);
        }
        hwnd_out.store(0, Ordering::Release);
        unsafe {
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
            let _ = DestroyWindow(hwnd);
            drop(Box::from_raw(tx_raw));
            PostQuitMessage(0);
            CoUninitialize();
        }
    }
}
