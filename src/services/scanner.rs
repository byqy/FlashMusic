use crate::models::{LyricFile, ScanResult, Track};
use crate::services::single_instance::is_audio_file;
use lofty::file::AudioFile;
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

/// 最大递归目录深度
const MAX_DEPTH: usize = 10;

/// 生成路径的 64 位 FNV-1a 十六进制哈希 ID（16 位小写）
pub fn path_id(path: &str) -> String {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in path.as_bytes() {
        hash ^= *byte as u64;
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    format!("{hash:016x}")
}

fn now_millis() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

/// 仅用 lofty 读取音频流属性中的时长（秒），显式关闭标签与内嵌封面解析
pub fn read_duration(path: &Path) -> u64 {
    let Ok(probe) = lofty::probe::Probe::open(path) else {
        return 0;
    };
    let opts = lofty::config::ParseOptions::new().read_tags(false);
    match probe.options(opts).read() {
        Ok(file) => file.properties().duration().as_secs(),
        Err(_) => 0,
    }
}

/// 由单个本地路径生成 Track（标题恒为文件名去最后扩展名；可复用已知时长跳过 lofty I/O）
pub fn track_from_path_with_cache(
    path: &Path,
    known_durations: Option<&HashMap<String, u64>>,
) -> Track {
    let path_str = path.to_string_lossy().to_string();
    let title = path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("未知歌曲")
        .to_string();
    let duration = known_durations
        .and_then(|m| m.get(&path_str.to_ascii_lowercase()).copied())
        .filter(|&d| d > 0)
        .unwrap_or_else(|| read_duration(path));
    Track {
        id: path_id(&path_str),
        path: path_str,
        title,
        duration,
        added_at: now_millis(),
        in_library: true,
    }
}

/// 由单个本地路径生成 Track（标题恒为文件名去最后扩展名）
pub fn track_from_path(path: &Path) -> Track {
    track_from_path_with_cache(path, None)
}

/// 由单个本地路径生成独立 Track（不加入「全部歌曲」，仅供歌单独立引用或外部双击临时播放）
pub fn standalone_track_from_path(path: &Path) -> Track {
    let mut t = track_from_path(path);
    t.in_library = false;
    t
}

/// 在后台线程批量读取用户选中的多个音频文件元数据（不加入「全部歌曲」）
pub async fn scan_standalone_files_async(paths: Vec<PathBuf>) -> Vec<Track> {
    tokio::task::spawn_blocking(move || {
        paths
            .into_iter()
            .filter(|p| p.is_file() && is_audio_file(p))
            .map(|p| standalone_track_from_path(&p))
            .collect()
    })
    .await
    .unwrap_or_default()
}

fn entry_kind(entry: &fs::DirEntry, path: &Path) -> Option<(bool, bool)> {
    let ft = entry.file_type().ok()?;
    if ft.is_symlink() {
        let meta = fs::metadata(path).ok()?;
        Some((meta.is_dir(), meta.is_file()))
    } else {
        Some((ft.is_dir(), ft.is_file()))
    }
}

fn scan_recursive(
    dir: &Path,
    depth: usize,
    visited: &mut HashSet<PathBuf>,
    known_durations: Option<&HashMap<String, u64>>,
    out: &mut Vec<Track>,
) {
    if depth > MAX_DEPTH {
        return;
    }
    if let Ok(canon) = fs::canonicalize(dir) {
        if !visited.insert(canon) {
            return;
        }
    }
    let entries = match fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(_) => return,
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let Some((is_dir, is_file)) = entry_kind(&entry, &path) else {
            continue;
        };
        if is_dir {
            scan_recursive(&path, depth + 1, visited, known_durations, out);
        } else if is_file && is_audio_file(&path) {
            out.push(track_from_path_with_cache(&path, known_durations));
        }
    }
}

/// 同步扫描文件夹列表（兼容传入已知时长缓存跳过重复 lofty I/O）
pub fn scan_folders_sync_with_cache(
    folders: &[String],
    known_durations: Option<&HashMap<String, u64>>,
) -> ScanResult {
    let mut tracks = Vec::new();
    let mut visited = HashSet::new();
    for folder in folders {
        let path = PathBuf::from(folder);
        if path.is_dir() {
            scan_recursive(&path, 0, &mut visited, known_durations, &mut tracks);
        } else if path.is_file() && is_audio_file(&path) {
            tracks.push(track_from_path_with_cache(&path, known_durations));
        }
    }
    let scanned = tracks.len() as u32;
    ScanResult { tracks, scanned }
}

/// 同步扫描文件夹列表（兼容直接传入单曲路径，供 backfill_durations 复用）
pub fn scan_folders_sync(folders: &[String]) -> ScanResult {
    scan_folders_sync_with_cache(folders, None)
}

/// 异步扫描文件夹（在阻塞线程池执行，绝不阻塞 UI 主线程）
pub async fn scan_folders_async(folders: Vec<String>) -> ScanResult {
    tokio::task::spawn_blocking(move || scan_folders_sync(&folders))
        .await
        .unwrap_or(ScanResult {
            tracks: Vec::new(),
            scanned: 0,
        })
}

/// 异步扫描文件夹并同时在后台线程池校验已有曲目磁盘存在性（复用已知时长跳过重复 lofty 解析）
pub async fn scan_folders_with_missing_check_async(
    folders: Vec<String>,
    existing_paths: Vec<String>,
    existing_durations: HashMap<String, u64>,
) -> (ScanResult, Vec<(String, bool)>) {
    tokio::task::spawn_blocking(move || {
        let scan = scan_folders_sync_with_cache(&folders, Some(&existing_durations));
        let exists = check_paths_exist(&existing_paths);
        let pairs = existing_paths.into_iter().zip(exists).collect();
        (scan, pairs)
    })
    .await
    .unwrap_or_else(|_| {
        (
            ScanResult {
                tracks: Vec::new(),
                scanned: 0,
            },
            Vec::new(),
        )
    })
}

/// 扫描「打开方式」传入的精确音频文件路径（不递归）
pub fn scan_files_sync(paths: &[String]) -> Vec<Track> {
    paths
        .iter()
        .map(PathBuf::from)
        .filter(|path| path.is_file() && is_audio_file(path))
        .map(|path| track_from_path(&path))
        .collect()
}

fn is_lyric_file(path: &Path) -> bool {
    path.extension()
        .and_then(|ext| ext.to_str())
        .map(|ext| ext.eq_ignore_ascii_case("lrc"))
        .unwrap_or(false)
}

fn scan_lyric_recursive(
    dir: &Path,
    depth: usize,
    visited: &mut HashSet<PathBuf>,
    out: &mut Vec<LyricFile>,
) {
    if depth > MAX_DEPTH {
        return;
    }
    if let Ok(canon) = fs::canonicalize(dir) {
        if !visited.insert(canon) {
            return;
        }
    }
    let entries = match fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(_) => return,
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let Some((is_dir, is_file)) = entry_kind(&entry, &path) else {
            continue;
        };
        if is_dir {
            scan_lyric_recursive(&path, depth + 1, visited, out);
        } else if is_file && is_lyric_file(&path) {
            let name = path
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or_default()
                .to_string();
            out.push(LyricFile {
                name,
                path: path.to_string_lossy().to_string(),
            });
        }
    }
}

/// 同步扫描歌词文件夹
pub fn scan_lyric_folders_sync(folders: &[String]) -> Vec<LyricFile> {
    let mut files = Vec::new();
    let mut visited = HashSet::new();
    for folder in folders {
        let path = PathBuf::from(folder);
        if path.is_dir() {
            scan_lyric_recursive(&path, 0, &mut visited, &mut files);
        } else if path.is_file() && is_lyric_file(&path) {
            let name = path
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or_default()
                .to_string();
            files.push(LyricFile {
                name,
                path: path.to_string_lossy().to_string(),
            });
        }
    }
    files
}

/// 异步扫描歌词文件夹
pub async fn scan_lyric_folders_async(folders: Vec<String>) -> Vec<LyricFile> {
    tokio::task::spawn_blocking(move || scan_lyric_folders_sync(&folders))
        .await
        .unwrap_or_default()
}

/// 批量检查磁盘路径是否存在
pub fn check_paths_exist(paths: &[String]) -> Vec<bool> {
    paths.iter().map(|p| Path::new(p).exists()).collect()
}
