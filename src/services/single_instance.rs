use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use tokio::sync::mpsc;

/// 支持的音频扩展名（与扫描器和默认应用检测保持一致）
pub const AUDIO_EXTENSIONS: [&str; 5] = ["mp3", "flac", "wav", "m4a", "ogg"];

/// 支持的插件包扩展名
pub const PLUGIN_EXTENSION: &str = "fmplugin";

type StartupContext = (Vec<String>, Option<mpsc::UnboundedReceiver<Vec<String>>>);
static STARTUP_CONTEXT: OnceLock<Mutex<Option<StartupContext>>> = OnceLock::new();

/// 保存主进程启动时传入的外部文件参数与单实例 IPC 接收端，供 `App::new` 一次性接管
pub fn set_startup_context(
    initial_files: Vec<String>,
    ipc_rx: mpsc::UnboundedReceiver<Vec<String>>,
) {
    let lock = STARTUP_CONTEXT.get_or_init(|| Mutex::new(None));
    if let Ok(mut guard) = lock.lock() {
        *guard = Some((initial_files, Some(ipc_rx)));
    }
}

/// 取出启动时的外部文件参数与单实例 IPC 接收端
pub fn take_startup_context() -> StartupContext {
    let Some(lock) = STARTUP_CONTEXT.get() else {
        return (Vec::new(), None);
    };
    lock.lock()
        .ok()
        .and_then(|mut g| g.take())
        .unwrap_or_else(|| (Vec::new(), None))
}

/// 单实例互斥量名与命名管道路径（严格使用新包名 xyz.byqy.flashmusic）
const MUTEX_NAME: &str = "Local\\xyz.byqy.flashmusic.instance";
const PIPE_NAME: &str = r"\\.\pipe\xyz.byqy.flashmusic.ipc";

/// 判断路径扩展名是否为受支持的音频格式（大小写不敏感）
pub fn is_audio_file(path: &Path) -> bool {
    path.extension()
        .and_then(|ext| ext.to_str())
        .map(|ext| AUDIO_EXTENSIONS.contains(&ext.to_ascii_lowercase().as_str()))
        .unwrap_or(false)
}

/// 判断路径扩展名是否为 `.fmplugin` 插件包（大小写不敏感）
pub fn is_plugin_file(path: &Path) -> bool {
    path.extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| ext.eq_ignore_ascii_case(PLUGIN_EXTENSION))
}

/// 从命令行参数中筛选真实存在的受支持音频文件；args[0] 是 exe 路径，必须跳过
pub fn audio_paths_from_args(args: &[String]) -> Vec<String> {
    args.iter()
        .skip(1)
        .map(PathBuf::from)
        .filter(|path| path.is_file() && is_audio_file(path))
        .map(|path| path.to_string_lossy().to_string())
        .collect()
}

/// 从命令行参数中筛选所有可由 FlashMusic 打开的外部文件（受支持音频 + `.fmplugin` 插件包）
pub fn openable_paths_from_args(args: &[String]) -> Vec<String> {
    args.iter()
        .skip(1)
        .map(PathBuf::from)
        .filter(|path| path.is_file() && (is_audio_file(path) || is_plugin_file(path)))
        .map(|path| path.to_string_lossy().to_string())
        .collect()
}

/// 持有单实例内核互斥锁的守卫，生命周期需覆盖整个进程
pub struct SingleInstanceGuard {
    #[cfg(target_os = "windows")]
    handle: windows::Win32::Foundation::HANDLE,
}

#[cfg(target_os = "windows")]
unsafe impl Send for SingleInstanceGuard {}

#[cfg(target_os = "windows")]
impl Drop for SingleInstanceGuard {
    fn drop(&mut self) {
        if !self.handle.is_invalid() {
            unsafe {
                let _ = windows::Win32::Foundation::CloseHandle(self.handle);
            }
        }
    }
}

/// 单实例初始化结果
pub enum InstanceAcquireResult {
    /// 当前进程是首个实例：持有互斥锁守卫并监听后续实例发来的文件参数
    Primary {
        guard: SingleInstanceGuard,
        rx: mpsc::UnboundedReceiver<Vec<String>>,
    },
    /// 已有实例在运行：已将参数转发给主实例，当前进程应立即退出
    SecondaryForwarded,
}

/// 尝试抢占单实例互斥锁；若已有实例运行，通过命名管道将命令行音频路径转发过去
#[cfg(target_os = "windows")]
pub fn acquire_or_forward(args: &[String]) -> InstanceAcquireResult {
    use windows::core::PCWSTR;
    use windows::Win32::Foundation::{GetLastError, ERROR_ALREADY_EXISTS};
    use windows::Win32::System::Threading::CreateMutexW;

    let wide_name: Vec<u16> = MUTEX_NAME
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();
    let handle = unsafe { CreateMutexW(None, false, PCWSTR(wide_name.as_ptr())) };

    let handle = match handle {
        Ok(h) => h,
        Err(e) => {
            eprintln!("创建单实例互斥锁失败，继续启动: {e}");
            let (_tx, rx) = mpsc::unbounded_channel();
            return InstanceAcquireResult::Primary {
                guard: SingleInstanceGuard {
                    handle: windows::Win32::Foundation::HANDLE::default(),
                },
                rx,
            };
        }
    };

    if unsafe { GetLastError() } == ERROR_ALREADY_EXISTS {
        unsafe {
            let _ = windows::Win32::Foundation::CloseHandle(handle);
        }
        let files = openable_paths_from_args(args);
        forward_to_primary(&files);
        return InstanceAcquireResult::SecondaryForwarded;
    }

    let (tx, rx) = mpsc::unbounded_channel();
    let (ready_tx, ready_rx) = std::sync::mpsc::sync_channel::<()>(1);
    spawn_pipe_server(tx, ready_tx);
    // 同步等待命名管道就绪（最多 500ms），消除资源管理器同时双击多文件时的启动竞态
    let _ = ready_rx.recv_timeout(std::time::Duration::from_millis(500));
    InstanceAcquireResult::Primary {
        guard: SingleInstanceGuard { handle },
        rx,
    }
}

/// 将文件列表（可为空，表示仅唤起主窗）写入主实例命名管道
#[cfg(target_os = "windows")]
fn forward_to_primary(files: &[String]) {
    use std::fs::OpenOptions;
    use std::io::Write;
    use windows::core::PCWSTR;
    use windows::Win32::Foundation::ERROR_PIPE_BUSY;
    use windows::Win32::System::Pipes::WaitNamedPipeW;

    let payload = serde_json::to_string(files).unwrap_or_else(|_| "[]".to_string());
    let wide_pipe: Vec<u16> = PIPE_NAME.encode_utf16().chain(std::iter::once(0)).collect();
    // 最多等待/重试约 4 秒，兼容资源管理器同时打开多个文件时的占线排队
    for attempt in 0..40 {
        match OpenOptions::new().write(true).open(PIPE_NAME) {
            Ok(mut pipe) => {
                let _ = pipe.write_all(payload.as_bytes());
                let _ = pipe.flush();
                return;
            }
            Err(e) if e.raw_os_error() == Some(ERROR_PIPE_BUSY.0 as i32) => unsafe {
                let _ = WaitNamedPipeW(PCWSTR(wide_pipe.as_ptr()), 150);
            },
            Err(_) => {
                let backoff = 25 + ((attempt % 5) * 15) as u64;
                std::thread::sleep(std::time::Duration::from_millis(backoff));
            }
        }
    }
}

/// 后台线程循环监听命名管道，接收来自新启动实例的唤起/打开文件请求。
/// 安全加固：限制当前用户 SID 的 DACL、`PIPE_REJECT_REMOTE_CLIENTS`、`FILE_FLAG_FIRST_PIPE_INSTANCE`、
/// 复用单句柄消除竞态窗口、限制负载 <= 64 KiB 并通过 overlapped I/O 施加 2s 读取超时。
#[cfg(target_os = "windows")]
fn spawn_pipe_server(
    tx: mpsc::UnboundedSender<Vec<String>>,
    ready_tx: std::sync::mpsc::SyncSender<()>,
) {
    use windows::core::PCWSTR;
    use windows::Win32::Foundation::{
        CloseHandle, ERROR_IO_PENDING, ERROR_PIPE_CONNECTED, WAIT_OBJECT_0,
    };
    use windows::Win32::Security::{
        AddAccessAllowedAce, GetTokenInformation, InitializeAcl, InitializeSecurityDescriptor,
        SetSecurityDescriptorDacl, TokenUser, ACL, PSECURITY_DESCRIPTOR, SECURITY_ATTRIBUTES,
        SECURITY_DESCRIPTOR, TOKEN_QUERY, TOKEN_USER,
    };
    use windows::Win32::Storage::FileSystem::{
        ReadFile, FILE_FLAG_FIRST_PIPE_INSTANCE, FILE_FLAG_OVERLAPPED, PIPE_ACCESS_INBOUND,
    };
    use windows::Win32::System::Pipes::{
        ConnectNamedPipe, CreateNamedPipeW, DisconnectNamedPipe, PIPE_READMODE_BYTE,
        PIPE_REJECT_REMOTE_CLIENTS, PIPE_TYPE_BYTE, PIPE_WAIT,
    };
    use windows::Win32::System::Threading::{
        CreateEventW, GetCurrentProcess, OpenProcessToken, ResetEvent, WaitForSingleObject,
    };
    use windows::Win32::System::IO::{CancelIo, GetOverlappedResult, OVERLAPPED};

    const MAX_IPC_BYTES: usize = 64 * 1024;
    const IPC_READ_TIMEOUT_MS: u32 = 2000;
    const GENERIC_ALL_ACCESS: u32 = 0x1000_0000;
    const ACL_REVISION_NUM: u32 = 2;
    const SECURITY_DESCRIPTOR_REVISION_NUM: u32 = 1;

    struct PipeSecurity {
        sd: SECURITY_DESCRIPTOR,
        _acl_buf: Vec<u64>,
        _token_user_buf: Vec<u64>,
    }

    unsafe fn build_current_user_security() -> Option<PipeSecurity> {
        let mut token = windows::Win32::Foundation::HANDLE::default();
        OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token).ok()?;
        let mut needed = 0u32;
        let _ = GetTokenInformation(token, TokenUser, None, 0, &mut needed);
        if needed == 0 {
            let _ = CloseHandle(token);
            return None;
        }
        // 使用 Vec<u64> 确保满足 TOKEN_USER 与 ACL 的 8 字节/4 字节对齐要求
        let mut token_user_buf = vec![0u64; (needed as usize).div_ceil(8)];
        let ok = GetTokenInformation(
            token,
            TokenUser,
            Some(token_user_buf.as_mut_ptr().cast()),
            needed,
            &mut needed,
        );
        let _ = CloseHandle(token);
        if ok.is_err() {
            return None;
        }
        let user_sid = (*(token_user_buf.as_ptr() as *const TOKEN_USER)).User.Sid;
        let acl_size = 256usize;
        let mut acl_buf = vec![0u64; acl_size / 8];
        let acl_ptr = acl_buf.as_mut_ptr() as *mut ACL;
        let acl_rev = windows::Win32::Security::ACE_REVISION(ACL_REVISION_NUM);
        if InitializeAcl(acl_ptr, acl_size as u32, acl_rev).is_err() {
            return None;
        }
        if AddAccessAllowedAce(acl_ptr, acl_rev, GENERIC_ALL_ACCESS, user_sid).is_err() {
            return None;
        }
        let mut sd = SECURITY_DESCRIPTOR::default();
        let psd = PSECURITY_DESCRIPTOR((&mut sd as *mut SECURITY_DESCRIPTOR).cast());
        if InitializeSecurityDescriptor(psd, SECURITY_DESCRIPTOR_REVISION_NUM).is_err() {
            return None;
        }
        if SetSecurityDescriptorDacl(psd, true, Some(acl_ptr), false).is_err() {
            return None;
        }
        Some(PipeSecurity {
            sd,
            _acl_buf: acl_buf,
            _token_user_buf: token_user_buf,
        })
    }

    std::thread::spawn(move || {
        let wide_pipe: Vec<u16> = PIPE_NAME.encode_utf16().chain(std::iter::once(0)).collect();
        let mut sec = unsafe { build_current_user_security() };
        let sa = sec.as_mut().map(|s| SECURITY_ATTRIBUTES {
            nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor: (&mut s.sd as *mut SECURITY_DESCRIPTOR).cast(),
            bInheritHandle: false.into(),
        });
        let sa_ptr = sa.as_ref().map(|s| s as *const SECURITY_ATTRIBUTES);

        // 重试最多 10×100ms，避免旧实例释放互斥量后管道句柄尚未完全销毁导致永久失去单实例 IPC
        let mut pipe = windows::Win32::Foundation::HANDLE::default();
        for _ in 0..10 {
            let cand = unsafe {
                CreateNamedPipeW(
                    PCWSTR(wide_pipe.as_ptr()),
                    PIPE_ACCESS_INBOUND | FILE_FLAG_FIRST_PIPE_INSTANCE | FILE_FLAG_OVERLAPPED,
                    PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS,
                    1,
                    4096,
                    4096,
                    0,
                    sa_ptr,
                )
            };
            if !cand.is_invalid() {
                pipe = cand;
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
        if pipe.is_invalid() {
            let _ = ready_tx.send(());
            return;
        }
        let _ = ready_tx.send(());
        let Ok(event) = (unsafe { CreateEventW(None, true, false, PCWSTR::null()) }) else {
            unsafe {
                let _ = CloseHandle(pipe);
            }
            return;
        };

        loop {
            unsafe {
                let _ = ResetEvent(event);
            }
            let mut ov = OVERLAPPED {
                hEvent: event,
                ..Default::default()
            };
            let connected = unsafe {
                match ConnectNamedPipe(pipe, Some(&mut ov)) {
                    Ok(()) => true,
                    Err(e) if e.code() == ERROR_PIPE_CONNECTED.into() => true,
                    Err(e) if e.code() == ERROR_IO_PENDING.into() => {
                        let wait = WaitForSingleObject(event, u32::MAX);
                        if wait == WAIT_OBJECT_0 {
                            let mut transferred = 0u32;
                            GetOverlappedResult(pipe, &ov, &mut transferred, false).is_ok()
                        } else {
                            let _ = CancelIo(pipe);
                            let mut tr = 0u32;
                            let _ = GetOverlappedResult(pipe, &ov, &mut tr, true);
                            false
                        }
                    }
                    Err(_) => {
                        let _ = DisconnectNamedPipe(pipe);
                        std::thread::sleep(std::time::Duration::from_millis(50));
                        false
                    }
                }
            };

            if connected {
                let mut raw = Vec::new();
                let mut buf = [0u8; 4096];
                let mut timed_out = false;
                let mut overflow = false;
                let deadline = std::time::Instant::now()
                    + std::time::Duration::from_millis(IPC_READ_TIMEOUT_MS as u64);
                loop {
                    let now = std::time::Instant::now();
                    if now >= deadline {
                        timed_out = true;
                        break;
                    }
                    let remain_ms = (deadline
                        .duration_since(now)
                        .as_millis()
                        .min(IPC_READ_TIMEOUT_MS as u128)
                        as u32)
                        .max(1);
                    let max_chunk = (MAX_IPC_BYTES + 1 - raw.len()).min(buf.len());
                    unsafe {
                        let _ = ResetEvent(event);
                    }
                    let mut read_ov = OVERLAPPED {
                        hEvent: event,
                        ..Default::default()
                    };
                    // Overlapped ReadFile 必须将 lpNumberOfBytesRead 置为 None，统一经 GetOverlappedResult 获取字节数
                    let ok = unsafe {
                        ReadFile(pipe, Some(&mut buf[..max_chunk]), None, Some(&mut read_ov))
                    };
                    let got = match ok {
                        Ok(()) => {
                            let mut tr = 0u32;
                            if unsafe { GetOverlappedResult(pipe, &read_ov, &mut tr, false) }
                                .is_ok()
                            {
                                tr
                            } else {
                                0
                            }
                        }
                        Err(e) if e.code() == ERROR_IO_PENDING.into() => {
                            let wait = unsafe { WaitForSingleObject(event, remain_ms) };
                            if wait == WAIT_OBJECT_0 {
                                let mut tr = 0u32;
                                if unsafe { GetOverlappedResult(pipe, &read_ov, &mut tr, false) }
                                    .is_ok()
                                {
                                    tr
                                } else {
                                    0
                                }
                            } else {
                                timed_out = true;
                                unsafe {
                                    let _ = CancelIo(pipe);
                                    let mut tr = 0u32;
                                    let _ = GetOverlappedResult(pipe, &read_ov, &mut tr, true);
                                }
                                0
                            }
                        }
                        Err(_) => 0,
                    };
                    if got == 0 {
                        break;
                    }
                    raw.extend_from_slice(&buf[..got as usize]);
                    if raw.len() > MAX_IPC_BYTES {
                        overflow = true;
                        break;
                    }
                }
                if !timed_out && !overflow {
                    if let Ok(files) = serde_json::from_slice::<Vec<String>>(&raw) {
                        let send_ok = tx.send(files).is_ok();
                        if send_ok {
                            crate::win::notify_background_wake();
                        } else {
                            unsafe {
                                let _ = DisconnectNamedPipe(pipe);
                            }
                            break;
                        }
                    }
                }
                unsafe {
                    let _ = DisconnectNamedPipe(pipe);
                }
            }
        }
        unsafe {
            let _ = CloseHandle(event);
            let _ = CloseHandle(pipe);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn temp_dir(tag: &str) -> PathBuf {
        let ms = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_millis())
            .unwrap_or(0);
        let dir =
            std::env::temp_dir().join(format!("flashmusic-args-{tag}-{}-{ms}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn audio_paths_from_args_skips_exe_missing_and_non_audio() {
        let dir = temp_dir("filter");
        let mp3 = dir.join("song.mp3");
        let flac = dir.join("track.FLAC");
        let txt = dir.join("readme.txt");
        fs::write(&mp3, b"fake").unwrap();
        fs::write(&flac, b"fake").unwrap();
        fs::write(&txt, b"fake").unwrap();

        let args = vec![
            "flash-music.exe".to_string(),
            mp3.to_string_lossy().to_string(),
            txt.to_string_lossy().to_string(),
            flac.to_string_lossy().to_string(),
            dir.join("missing.mp3").to_string_lossy().to_string(),
        ];

        assert_eq!(
            audio_paths_from_args(&args),
            vec![
                mp3.to_string_lossy().to_string(),
                flac.to_string_lossy().to_string(),
            ]
        );

        let plugin = dir.join("demo.fmplugin");
        let plugin_upper = dir.join("theme.FMPLUGIN");
        let plain_zip = dir.join("archive.zip");
        fs::write(&plugin, b"fake").unwrap();
        fs::write(&plugin_upper, b"fake").unwrap();
        fs::write(&plain_zip, b"fake").unwrap();

        let open_args = vec![
            "flash-music.exe".to_string(),
            mp3.to_string_lossy().to_string(),
            plugin.to_string_lossy().to_string(),
            plugin_upper.to_string_lossy().to_string(),
            plain_zip.to_string_lossy().to_string(),
            txt.to_string_lossy().to_string(),
        ];
        assert_eq!(
            openable_paths_from_args(&open_args),
            vec![
                mp3.to_string_lossy().to_string(),
                plugin.to_string_lossy().to_string(),
                plugin_upper.to_string_lossy().to_string(),
            ]
        );

        let _ = fs::remove_dir_all(&dir);
    }
}
