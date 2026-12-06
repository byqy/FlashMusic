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
    spawn_pipe_server(tx);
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

    let payload = serde_json::to_string(files).unwrap_or_else(|_| "[]".to_string());
    // 最多短暂重试 3 次，避开主实例刚处理完上一个连接重建管道的瞬间
    for _ in 0..3 {
        if let Ok(mut pipe) = OpenOptions::new().write(true).open(PIPE_NAME) {
            let _ = pipe.write_all(payload.as_bytes());
            let _ = pipe.flush();
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
}

/// 后台线程循环监听命名管道，接收来自新启动实例的唤起/打开文件请求
#[cfg(target_os = "windows")]
fn spawn_pipe_server(tx: mpsc::UnboundedSender<Vec<String>>) {
    use windows::core::PCWSTR;
    use windows::Win32::Foundation::{CloseHandle, ERROR_PIPE_CONNECTED};
    use windows::Win32::Storage::FileSystem::{ReadFile, PIPE_ACCESS_INBOUND};
    use windows::Win32::System::Pipes::{
        ConnectNamedPipe, CreateNamedPipeW, DisconnectNamedPipe, PIPE_READMODE_BYTE,
        PIPE_TYPE_BYTE, PIPE_WAIT,
    };

    std::thread::spawn(move || {
        let wide_pipe: Vec<u16> = PIPE_NAME.encode_utf16().chain(std::iter::once(0)).collect();
        loop {
            let pipe = unsafe {
                CreateNamedPipeW(
                    PCWSTR(wide_pipe.as_ptr()),
                    PIPE_ACCESS_INBOUND,
                    PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT,
                    4,
                    4096,
                    4096,
                    0,
                    None,
                )
            };
            if pipe.is_invalid() {
                std::thread::sleep(std::time::Duration::from_millis(200));
                continue;
            }

            let connected = unsafe {
                match ConnectNamedPipe(pipe, None) {
                    Ok(()) => true,
                    Err(e) => e.code() == ERROR_PIPE_CONNECTED.into(),
                }
            };

            if connected {
                let mut raw = Vec::new();
                let mut buf = [0u8; 4096];
                loop {
                    let mut read_bytes = 0u32;
                    let ok = unsafe { ReadFile(pipe, Some(&mut buf), Some(&mut read_bytes), None) };
                    if ok.is_err() || read_bytes == 0 {
                        break;
                    }
                    raw.extend_from_slice(&buf[..read_bytes as usize]);
                }
                let files = serde_json::from_slice::<Vec<String>>(&raw).unwrap_or_default();
                if tx.send(files).is_err() {
                    unsafe {
                        let _ = DisconnectNamedPipe(pipe);
                        let _ = CloseHandle(pipe);
                    }
                    break;
                }
                unsafe {
                    let _ = DisconnectNamedPipe(pipe);
                }
            }
            unsafe {
                let _ = CloseHandle(pipe);
            }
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
