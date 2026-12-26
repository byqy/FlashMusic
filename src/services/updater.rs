use serde::Deserialize;
use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::mpsc::Sender;
use std::time::{Duration, Instant};

/// 当前应用版本号（来源于 Cargo.toml）
pub const CURRENT_VERSION: &str = env!("CARGO_PKG_VERSION");

/// GitHub Releases 最新版本 API 地址
const RELEASES_API_URL: &str = "https://api.github.com/repos/byqy/FlashMusic/releases/latest";

/// GitHub Releases 兜底页面地址
pub const RELEASES_PAGE_URL: &str = "https://github.com/byqy/FlashMusic/releases/latest";

/// HTTP User-Agent（GitHub API 强制要求）
const USER_AGENT: &str = concat!("FlashMusic/", env!("CARGO_PKG_VERSION"));

/// API 响应最大字节数（4 MB）
const MAX_API_BYTES: usize = 4 * 1024 * 1024;

/// 安装包下载最大字节数（128 MB 安全上限）
const MAX_INSTALLER_BYTES: u64 = 128 * 1024 * 1024;

/// 检测到的新版本元信息
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReleaseInfo {
    /// 规范化后的纯版本号（不含前导 `v`，如 `1.2.0`）
    pub version: String,
    /// 原始 Git 标签名（如 `v1.2.0`）
    pub tag_name: String,
    /// Release 详情页 URL
    pub html_url: String,
    /// `*_x64-setup.exe` 安装包直链（若存在）
    pub download_url: Option<String>,
    /// 安装包文件名
    pub asset_name: Option<String>,
    /// 安装包字节大小
    pub asset_size: Option<u64>,
    /// 更新日志正文
    pub body: String,
}

/// 检查更新结果
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UpdateCheckOutcome {
    /// 已是最新版本
    UpToDate { current_version: String },
    /// 发现更高版本
    UpdateAvailable(ReleaseInfo),
}

/// 应用内下载安装包的流式进度事件
#[derive(Debug, Clone)]
pub enum DownloadEvent {
    Progress { downloaded: u64, total: Option<u64> },
    Finished(PathBuf),
    Failed(String),
}

#[derive(Debug, Deserialize)]
struct GithubReleaseDto {
    tag_name: String,
    #[serde(default)]
    html_url: String,
    #[serde(default)]
    body: Option<String>,
    #[serde(default)]
    assets: Vec<GithubAssetDto>,
}

#[derive(Debug, Deserialize)]
struct GithubAssetDto {
    name: String,
    browser_download_url: String,
    #[serde(default)]
    size: Option<u64>,
}

/// 解析语义化版本号：`([major, minor, patch], is_prerelease)`
pub fn parse_semver(raw: &str) -> Option<((u64, u64, u64), bool)> {
    let trimmed = raw.trim().trim_start_matches(['v', 'V']);
    if trimmed.is_empty() {
        return None;
    }
    let without_build = trimmed.split('+').next().unwrap_or(trimmed);
    let mut dash_parts = without_build.splitn(2, '-');
    let core = dash_parts.next().unwrap_or("");
    let is_prerelease = dash_parts.next().is_some_and(|s| !s.is_empty());

    let mut nums = core.split('.');
    let major = nums.next()?.parse::<u64>().ok()?;
    let minor = nums.next().unwrap_or("0").parse::<u64>().ok()?;
    let patch = nums.next().unwrap_or("0").parse::<u64>().ok()?;
    Some(((major, minor, patch), is_prerelease))
}

/// 判断 `latest` 是否严格高于 `current`
pub fn is_newer_version(latest: &str, current: &str) -> bool {
    let (Some((l_ver, l_pre)), Some((c_ver, c_pre))) =
        (parse_semver(latest), parse_semver(current))
    else {
        return false;
    };
    if l_ver != c_ver {
        return l_ver > c_ver;
    }
    // 同主次修订号时，正式版高于预发布版
    !l_pre && c_pre
}

/// 允许访问与下载的 GitHub 官方主机白名单（严防 SSRF 与任意域跳转）
const ALLOWED_GITHUB_HOSTS: &[&str] = &[
    "api.github.com",
    "github.com",
    "objects.githubusercontent.com",
    "release-assets.githubusercontent.com",
    "github-releases.githubusercontent.com",
];
/// 最大允许下载的插件包体积（64 MB）
const MAX_PLUGIN_ARCHIVE_BYTES: u64 = 64 * 1024 * 1024;
/// 手动跟随 HTTPS 重定向最大跳数
const MAX_REDIRECT_HOPS: usize = 5;

fn is_windows_reserved_name(name: &str) -> bool {
    let stem = name.split('.').next().unwrap_or(name).trim_end();
    let upper = stem.to_ascii_uppercase();
    matches!(
        upper.as_str(),
        "CON"
            | "PRN"
            | "AUX"
            | "NUL"
            | "CONIN$"
            | "CONOUT$"
            | "COM0"
            | "COM1"
            | "COM2"
            | "COM3"
            | "COM4"
            | "COM5"
            | "COM6"
            | "COM7"
            | "COM8"
            | "COM9"
            | "LPT0"
            | "LPT1"
            | "LPT2"
            | "LPT3"
            | "LPT4"
            | "LPT5"
            | "LPT6"
            | "LPT7"
            | "LPT8"
            | "LPT9"
    )
}

fn is_safe_asset_name(trimmed: &str, ext: &str) -> bool {
    const INVALID: [char; 9] = ['\\', '/', ':', '*', '?', '"', '<', '>', '|'];
    !trimmed.is_empty()
        && !trimmed.contains("..")
        && !trimmed.ends_with('.')
        && !trimmed.ends_with(' ')
        && !trimmed
            .chars()
            .any(|c| INVALID.contains(&c) || c.is_control())
        && !is_windows_reserved_name(trimmed)
        && trimmed.to_ascii_lowercase().ends_with(ext)
}

fn is_valid_release_tag(tag: &str) -> bool {
    !tag.is_empty()
        && tag.len() <= 64
        && !tag.contains("..")
        && tag
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'+' | b'-'))
}

fn private_updates_dir() -> PathBuf {
    if let Some(local) = std::env::var_os("LOCALAPPDATA").filter(|v| !v.is_empty()) {
        let dir = PathBuf::from(local)
            .join("xyz.byqy.flashmusic")
            .join("updates");
        if fs::create_dir_all(&dir).is_ok() {
            return dir;
        }
    }
    std::env::temp_dir()
}

fn prune_old_updates_dir(dir: &Path) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let p = entry.path();
        if !p.is_file() {
            continue;
        }
        let name = p
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        if name.ends_with(".exe") || name.ends_with(".part") {
            let _ = fs::remove_file(&p);
        }
    }
}

fn unique_download_path(file_name: &str) -> (PathBuf, PathBuf) {
    let dir = private_updates_dir();
    if file_name.to_ascii_lowercase().ends_with(".exe") {
        prune_old_updates_dir(&dir);
    }
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let prefix = format!("{}-{nanos}-", std::process::id());
    let final_path = dir.join(format!("{prefix}{file_name}"));
    let part_path = dir.join(format!("{prefix}{file_name}.part"));
    (final_path, part_path)
}

/// 校验并清理安装包文件名，严防路径穿越、ADS 与保留设备名
fn sanitize_installer_filename(name: &str) -> Option<String> {
    let trimmed = name.trim();
    if !is_safe_asset_name(trimmed, ".exe") {
        return None;
    }
    let base = Path::new(trimmed).file_name()?.to_str()?;
    Some(base.to_string())
}

/// 从 GitHub Releases JSON 响应解析更新检测结果
pub fn parse_release_response(
    json_bytes: &[u8],
    current_version: &str,
) -> Result<UpdateCheckOutcome, String> {
    let dto: GithubReleaseDto =
        serde_json::from_slice(json_bytes).map_err(|e| format!("解析版本信息失败: {e}"))?;

    let normalized = dto
        .tag_name
        .trim()
        .trim_start_matches(['v', 'V'])
        .to_string();
    if !is_newer_version(&normalized, current_version) {
        return Ok(UpdateCheckOutcome::UpToDate {
            current_version: current_version.to_string(),
        });
    }

    // 优先匹配 `*_x64-setup.exe`，其次匹配任意 `.exe` 安装包
    let chosen_asset = dto
        .assets
        .iter()
        .find(|a| a.name.to_ascii_lowercase().ends_with("_x64-setup.exe"))
        .or_else(|| {
            dto.assets
                .iter()
                .find(|a| a.name.to_ascii_lowercase().ends_with(".exe"))
        });

    let (download_url, asset_name, asset_size) = match chosen_asset {
        Some(asset) => (
            Some(asset.browser_download_url.clone()),
            sanitize_installer_filename(&asset.name),
            asset.size,
        ),
        None => (None, None, None),
    };

    let html_url = if !dto.html_url.trim().is_empty() && parse_http_url(&dto.html_url).is_ok() {
        dto.html_url
    } else {
        RELEASES_PAGE_URL.to_string()
    };

    Ok(UpdateCheckOutcome::UpdateAvailable(ReleaseInfo {
        version: normalized,
        tag_name: dto.tag_name,
        html_url,
        download_url,
        asset_name,
        asset_size,
        body: dto.body.unwrap_or_default(),
    }))
}

fn strip_github_tag_prefix<'a>(location: &'a str, owner: &str, repo: &str) -> Option<&'a str> {
    let trimmed = location.trim();
    let abs = if trimmed.starts_with('/') && !trimmed.starts_with("//") {
        format!("https://github.com{trimmed}")
    } else {
        trimmed.to_string()
    };
    let expected = format!("https://github.com/{owner}/{repo}/releases/tag/");
    let lower_abs = abs.to_ascii_lowercase();
    let lower_exp = expected.to_ascii_lowercase();
    if lower_abs.starts_with(&lower_exp) {
        let offset = expected.len();
        return Some(&trimmed[trimmed.len().saturating_sub(abs.len() - offset)..]);
    }
    None
}

/// 从 `https://github.com/byqy/FlashMusic/releases/latest` 的 `302 Location` 重定向 URL 解析最新版本
///
/// 该路径属于普通网页重定向，不受 GitHub REST API 每 IP 每小时 60 次匿名限流影响。
pub fn parse_release_redirect_location(
    location: &str,
    current_version: &str,
) -> Result<UpdateCheckOutcome, String> {
    let trimmed = location.trim();
    let rest = strip_github_tag_prefix(trimmed, "byqy", "FlashMusic")
        .ok_or_else(|| format!("重定向地址不在预期仓库路径: {trimmed}"))?;
    let tag_part = rest
        .split(['?', '#', '/'])
        .next()
        .unwrap_or("")
        .trim()
        .to_string();
    if !is_valid_release_tag(&tag_part) {
        return Err(format!("无法从重定向地址解析合法版本号: {trimmed}"));
    }

    let normalized = tag_part.trim_start_matches(['v', 'V']).to_string();
    if !is_newer_version(&normalized, current_version) {
        return Ok(UpdateCheckOutcome::UpToDate {
            current_version: current_version.to_string(),
        });
    }

    let asset_name = format!("FlashMusic_{normalized}_x64-setup.exe");
    let download_url =
        format!("https://github.com/byqy/FlashMusic/releases/download/{tag_part}/{asset_name}");
    let html_url = format!("https://github.com/byqy/FlashMusic/releases/tag/{tag_part}");

    Ok(UpdateCheckOutcome::UpdateAvailable(ReleaseInfo {
        version: normalized,
        tag_name: tag_part,
        html_url,
        download_url: Some(download_url),
        asset_name: Some(asset_name),
        asset_size: None,
        body: String::new(),
    }))
}

/// 请求 GitHub Releases 检查是否存在新版本（阻塞调用，应在后台线程运行）
///
/// 优先请求 GitHub Releases API；若遭遇匿名限流（HTTP 403/429）或 API 异常，
/// 自动回退至 `releases/latest` 的 302 重定向免限流通道。
pub fn check_for_updates() -> Result<UpdateCheckOutcome, String> {
    match winhttp_get_bytes(RELEASES_API_URL, true)
        .and_then(|bytes| parse_release_response(&bytes, CURRENT_VERSION))
    {
        Ok(outcome) => Ok(outcome),
        Err(api_err) => match winhttp_head_redirect_location(RELEASES_PAGE_URL)
            .and_then(|loc| parse_release_redirect_location(&loc, CURRENT_VERSION))
        {
            Ok(outcome) => Ok(outcome),
            Err(_) => Err(api_err),
        },
    }
}

/// 流式下载新版安装包至 `%TEMP%`，通过 `tx` 持续上报进度与完成路径
pub fn download_installer_streaming(
    url: &str,
    asset_name: Option<&str>,
    expected_size: Option<u64>,
    tx: &Sender<DownloadEvent>,
) {
    let file_name = asset_name
        .and_then(sanitize_installer_filename)
        .unwrap_or_else(|| "FlashMusic_update_x64-setup.exe".to_string());
    let (final_path, part_path) = unique_download_path(&file_name);

    match winhttp_download_to_file(
        url,
        &part_path,
        expected_size,
        MAX_INSTALLER_BYTES,
        b"MZ",
        tx,
    ) {
        Ok(()) => {
            if let Err(e) = fs::rename(&part_path, &final_path) {
                // 若目标旧文件存在，尝试先删除再重命名
                let _ = fs::remove_file(&final_path);
                if let Err(e2) = fs::rename(&part_path, &final_path) {
                    let _ = fs::remove_file(&part_path);
                    let _ = tx.send(DownloadEvent::Failed(format!("保存安装包失败: {e} / {e2}")));
                    return;
                }
            }
            let _ = tx.send(DownloadEvent::Finished(final_path));
        }
        Err(err) => {
            let _ = fs::remove_file(&part_path);
            let _ = tx.send(DownloadEvent::Failed(err));
        }
    }
}

/// 校验并清理 `.fmplugin` 插件包文件名，严防路径穿越、ADS 与保留设备名
fn sanitize_plugin_filename(name: &str) -> Option<String> {
    let trimmed = name.trim();
    if !is_safe_asset_name(trimmed, ".fmplugin") {
        return None;
    }
    let base = Path::new(trimmed).file_name()?.to_str()?;
    Some(base.to_string())
}

/// 从 GitHub Releases JSON 响应解析插件最新版本（`current_version = None` 表示首次安装，恒返回最新 Release）
pub fn parse_plugin_release_response(
    json_bytes: &[u8],
    owner: &str,
    repo: &str,
    current_version: Option<&str>,
) -> Result<UpdateCheckOutcome, String> {
    let dto: GithubReleaseDto =
        serde_json::from_slice(json_bytes).map_err(|e| format!("解析插件版本信息失败: {e}"))?;

    let normalized = dto
        .tag_name
        .trim()
        .trim_start_matches(['v', 'V'])
        .to_string();
    if let Some(cur) = current_version {
        if !is_newer_version(&normalized, cur) {
            return Ok(UpdateCheckOutcome::UpToDate {
                current_version: cur.to_string(),
            });
        }
    }

    let chosen_asset = dto
        .assets
        .iter()
        .find(|a| a.name.to_ascii_lowercase().ends_with(".fmplugin"));

    let (download_url, asset_name, asset_size) = match chosen_asset {
        Some(asset) => (
            Some(asset.browser_download_url.clone()),
            Some(asset.name.clone()),
            asset.size,
        ),
        None => return Err("最新 Release 中未找到 .fmplugin 插件包".to_string()),
    };

    let html_url = if !dto.html_url.trim().is_empty() && parse_http_url(&dto.html_url).is_ok() {
        dto.html_url
    } else {
        format!("https://github.com/{owner}/{repo}/releases/latest")
    };

    Ok(UpdateCheckOutcome::UpdateAvailable(ReleaseInfo {
        version: normalized,
        tag_name: dto.tag_name,
        html_url,
        download_url,
        asset_name,
        asset_size,
        body: dto.body.unwrap_or_default(),
    }))
}

/// 免限流兜底：从插件仓库 `releases/latest` 的 302 Location 提取标签并构造 `.fmplugin` 直链
pub fn parse_plugin_redirect_location(
    location: &str,
    owner: &str,
    repo: &str,
    asset_template: &str,
    current_version: Option<&str>,
) -> Result<UpdateCheckOutcome, String> {
    let trimmed = location.trim();
    let rest = strip_github_tag_prefix(trimmed, owner, repo)
        .ok_or_else(|| format!("插件重定向地址不在预期仓库路径: {trimmed}"))?;
    let tag_part = rest
        .split(['?', '#', '/'])
        .next()
        .unwrap_or("")
        .trim()
        .to_string();
    if !is_valid_release_tag(&tag_part) {
        return Err(format!("无法从重定向地址解析合法插件版本号: {trimmed}"));
    }

    let normalized = tag_part.trim_start_matches(['v', 'V']).to_string();
    if let Some(cur) = current_version {
        if !is_newer_version(&normalized, cur) {
            return Ok(UpdateCheckOutcome::UpToDate {
                current_version: cur.to_string(),
            });
        }
    }

    let asset_name = asset_template.replace("{version}", &normalized);
    let download_url =
        format!("https://github.com/{owner}/{repo}/releases/download/{tag_part}/{asset_name}");
    let html_url = format!("https://github.com/{owner}/{repo}/releases/tag/{tag_part}");

    Ok(UpdateCheckOutcome::UpdateAvailable(ReleaseInfo {
        version: normalized,
        tag_name: tag_part,
        html_url,
        download_url: Some(download_url),
        asset_name: Some(asset_name),
        asset_size: None,
        body: String::new(),
    }))
}

/// 检查指定 GitHub 仓库预制插件的最新版本（优先 API，403/429 自动回退 302 免限流通道）
pub fn check_plugin_release(
    owner: &str,
    repo: &str,
    asset_template: &str,
    current_version: Option<&str>,
) -> Result<UpdateCheckOutcome, String> {
    let api_url = format!("https://api.github.com/repos/{owner}/{repo}/releases/latest");
    let page_url = format!("https://github.com/{owner}/{repo}/releases/latest");
    let api_bytes = match winhttp_get_bytes(&api_url, true) {
        Ok(bytes) => bytes,
        Err(api_err) => {
            return match winhttp_head_redirect_location(&page_url).and_then(|loc| {
                parse_plugin_redirect_location(&loc, owner, repo, asset_template, current_version)
            }) {
                Ok(outcome) => Ok(outcome),
                Err(_) => Err(api_err),
            };
        }
    };
    parse_plugin_release_response(&api_bytes, owner, repo, current_version)
}

/// 流式下载 `.fmplugin` 插件包至 `%TEMP%`，通过 `tx` 持续上报进度与完成路径
pub fn download_plugin_archive_streaming(
    url: &str,
    asset_name: Option<&str>,
    expected_size: Option<u64>,
    tx: &Sender<DownloadEvent>,
) {
    let file_name = asset_name
        .and_then(sanitize_plugin_filename)
        .unwrap_or_else(|| "flashmusic_preset_plugin.fmplugin".to_string());
    let (final_path, part_path) = unique_download_path(&file_name);

    match winhttp_download_to_file(
        url,
        &part_path,
        expected_size,
        MAX_PLUGIN_ARCHIVE_BYTES,
        b"PK",
        tx,
    ) {
        Ok(()) => {
            if let Err(e) = fs::rename(&part_path, &final_path) {
                let _ = fs::remove_file(&final_path);
                if let Err(e2) = fs::rename(&part_path, &final_path) {
                    let _ = fs::remove_file(&part_path);
                    let _ = tx.send(DownloadEvent::Failed(format!("保存插件包失败: {e} / {e2}")));
                    return;
                }
            }
            let _ = tx.send(DownloadEvent::Finished(final_path));
        }
        Err(err) => {
            let _ = fs::remove_file(&part_path);
            let _ = tx.send(DownloadEvent::Failed(err));
        }
    }
}

/// 使用系统默认浏览器打开经过白名单与 HTTPS 校验的 URL
pub fn open_url_in_browser(url: &str) {
    let trimmed = url.trim();
    if trimmed.contains('"') || parse_http_url(trimmed).is_err() {
        return;
    }
    #[cfg(target_os = "windows")]
    {
        let _ = shell_open_target(trimmed);
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = trimmed;
    }
}

/// 启动已下载的 NSIS 安装包
pub fn launch_installer(path: &Path) -> Result<(), String> {
    if !path.is_file() {
        return Err("安装包文件不存在".to_string());
    }
    #[cfg(target_os = "windows")]
    {
        let target = path.to_string_lossy();
        shell_open_target(&target)
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = path;
        Err("当前平台不支持自动运行安装包".to_string())
    }
}

#[cfg(target_os = "windows")]
fn to_wide_null(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

#[cfg(target_os = "windows")]
fn shell_open_target(target: &str) -> Result<(), String> {
    use windows::core::PCWSTR;
    use windows::Win32::UI::Shell::ShellExecuteW;
    use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

    let verb = to_wide_null("open");
    let file = to_wide_null(target);
    let ret = unsafe {
        ShellExecuteW(
            None,
            PCWSTR(verb.as_ptr()),
            PCWSTR(file.as_ptr()),
            PCWSTR::null(),
            PCWSTR::null(),
            SW_SHOWNORMAL,
        )
    };
    if (ret.0 as isize) <= 32 {
        return Err(format!("启动目标失败（错误码 {}）", ret.0 as isize));
    }
    Ok(())
}

#[cfg(target_os = "windows")]
struct WinHttpHandle(*mut core::ffi::c_void);

#[cfg(target_os = "windows")]
impl Drop for WinHttpHandle {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe {
                let _ = windows::Win32::Networking::WinHttp::WinHttpCloseHandle(self.0);
            }
        }
    }
}

struct ParsedUrl {
    host: String,
    port: u16,
    path_and_query: String,
}

/// 严格校验 HTTPS 更新链接并限定在 GitHub 官方域名白名单与 443 端口内（拒绝 `http://`、`@`、`#` 与控制字符）
fn parse_http_url(url: &str) -> Result<ParsedUrl, String> {
    let trimmed = url.trim();
    if trimmed
        .chars()
        .any(|c| c.is_control() || c.is_whitespace() || c == '#')
    {
        return Err("更新链接包含非法字符".to_string());
    }
    if trimmed.len() < 8 || !trimmed[..8].eq_ignore_ascii_case("https://") {
        return Err("仅允许使用 HTTPS 协议的更新链接".to_string());
    }
    let rest = &trimmed[8..];
    let (authority, path_and_query) = match rest.find(['/', '?']) {
        Some(idx) => {
            if rest.as_bytes()[idx] == b'?' {
                (&rest[..idx], format!("/{}", &rest[idx..]))
            } else {
                (&rest[..idx], rest[idx..].to_string())
            }
        }
        None => (rest, "/".to_string()),
    };
    if authority.is_empty() || authority.contains('@') || authority.contains('\\') {
        return Err("无效的更新服务器地址".to_string());
    }
    let (host, port) = match authority.rsplit_once(':') {
        Some((h, p)) => {
            let port = p
                .parse::<u16>()
                .map_err(|_| "无效的更新服务器端口".to_string())?;
            (h.to_ascii_lowercase(), port)
        }
        None => (authority.to_ascii_lowercase(), 443),
    };
    if port != 443 {
        return Err(format!("安全拦截：不允许的更新服务器端口 ({port})"));
    }
    if !ALLOWED_GITHUB_HOSTS.contains(&host.as_str()) {
        return Err(format!("安全拦截：不允许的更新服务器域名 ({host})"));
    }
    Ok(ParsedUrl {
        host,
        port,
        path_and_query,
    })
}

/// 将重定向 Location（支持绝对 URL、`//host/...`、`/path` 及相对路径）解析为完整 URL
fn resolve_redirect_url(base: &ParsedUrl, location: &str) -> String {
    let loc = location.trim();
    if loc.len() >= 8 && loc[..8].eq_ignore_ascii_case("https://")
        || loc.len() >= 7 && loc[..7].eq_ignore_ascii_case("http://")
    {
        return loc.to_string();
    }
    if loc.starts_with("//") {
        return format!("https:{loc}");
    }
    if loc.starts_with('/') {
        return format!("https://{}{loc}", base.host);
    }
    let base_path = base.path_and_query.split('?').next().unwrap_or("/");
    let parent = match base_path.rfind('/') {
        Some(idx) => &base_path[..=idx],
        None => "/",
    };
    format!("https://{}{parent}{loc}", base.host)
}

#[cfg(target_os = "windows")]
fn query_location_header(request: *mut core::ffi::c_void) -> Result<String, String> {
    use windows::core::PCWSTR;
    use windows::Win32::Foundation::ERROR_INSUFFICIENT_BUFFER;
    use windows::Win32::Networking::WinHttp::{WinHttpQueryHeaders, WINHTTP_QUERY_LOCATION};

    const MAX_LOCATION_BYTES: usize = 16 * 1024;
    let mut byte_len = 0u32;
    let first = unsafe {
        WinHttpQueryHeaders(
            request,
            WINHTTP_QUERY_LOCATION,
            PCWSTR::null(),
            None,
            &mut byte_len,
            std::ptr::null_mut(),
        )
    };
    if let Err(e) = first {
        if e.code() != ERROR_INSUFFICIENT_BUFFER.into() {
            return Err(format!("读取重定向 Location 长度失败: {e}"));
        }
    }
    if byte_len == 0 || (byte_len as usize) > MAX_LOCATION_BYTES {
        return Err("重定向 Location 头长度异常".to_string());
    }
    let mut loc_buf = vec![0u16; (byte_len as usize).div_ceil(2)];
    let mut actual_len = (loc_buf.len() * 2) as u32;
    unsafe {
        WinHttpQueryHeaders(
            request,
            WINHTTP_QUERY_LOCATION,
            PCWSTR::null(),
            Some(loc_buf.as_mut_ptr().cast()),
            &mut actual_len,
            std::ptr::null_mut(),
        )
        .map_err(|e| format!("读取重定向 Location 失败: {e}"))?;
    }
    let chars = (actual_len as usize / 2).min(loc_buf.len());
    Ok(String::from_utf16_lossy(&loc_buf[..chars])
        .trim()
        .trim_end_matches('\0')
        .to_string())
}

#[cfg(target_os = "windows")]
fn open_winhttp_request(
    url: &str,
    accept_github_json: bool,
) -> Result<(WinHttpHandle, WinHttpHandle, WinHttpHandle, Option<u64>), String> {
    use windows::core::PCWSTR;
    use windows::Win32::Networking::WinHttp::{
        WinHttpAddRequestHeaders, WinHttpConnect, WinHttpOpen, WinHttpOpenRequest,
        WinHttpQueryHeaders, WinHttpReceiveResponse, WinHttpSendRequest, WinHttpSetOption,
        WinHttpSetTimeouts, WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, WINHTTP_ADDREQ_FLAG_ADD,
        WINHTTP_DISABLE_REDIRECTS, WINHTTP_FLAG_SECURE, WINHTTP_OPTION_DISABLE_FEATURE,
        WINHTTP_QUERY_CONTENT_LENGTH, WINHTTP_QUERY_FLAG_NUMBER, WINHTTP_QUERY_STATUS_CODE,
    };

    let mut current_url = url.to_string();
    let ua_w = to_wide_null(USER_AGENT);
    let session = unsafe {
        WinHttpOpen(
            PCWSTR(ua_w.as_ptr()),
            WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
            PCWSTR::null(),
            PCWSTR::null(),
            0,
        )
    };
    if session.is_null() {
        return Err("初始化 WinHTTP 会话失败".to_string());
    }
    let session = WinHttpHandle(session);
    unsafe {
        let _ = WinHttpSetTimeouts(session.0, 10_000, 10_000, 15_000, 30_000);
    }

    for _hop in 0..=MAX_REDIRECT_HOPS {
        let parsed = parse_http_url(&current_url)?;
        let host_w = to_wide_null(&parsed.host);
        let connect = unsafe { WinHttpConnect(session.0, PCWSTR(host_w.as_ptr()), parsed.port, 0) };
        if connect.is_null() {
            return Err("连接更新服务器失败".to_string());
        }
        let connect = WinHttpHandle(connect);

        let method_w = to_wide_null("GET");
        let path_w = to_wide_null(&parsed.path_and_query);
        let request = unsafe {
            WinHttpOpenRequest(
                connect.0,
                PCWSTR(method_w.as_ptr()),
                PCWSTR(path_w.as_ptr()),
                PCWSTR::null(),
                PCWSTR::null(),
                std::ptr::null(),
                WINHTTP_FLAG_SECURE,
            )
        };
        if request.is_null() {
            return Err("创建更新请求失败".to_string());
        }
        let request = WinHttpHandle(request);

        // 强制禁用自动重定向，每一跳均经过 HTTPS 与域名白名单校验（不强开在线 OCSP/CRL 吊销检查以防代理/内网受阻）
        let disable_bytes = WINHTTP_DISABLE_REDIRECTS.to_ne_bytes();
        unsafe {
            WinHttpSetOption(
                Some(request.0),
                WINHTTP_OPTION_DISABLE_FEATURE,
                Some(&disable_bytes),
            )
            .map_err(|e| format!("禁用自动重定向失败: {e}"))?;
        }

        if accept_github_json {
            let hdr_w = to_wide_null("Accept: application/vnd.github+json\r\n");
            let _ = unsafe {
                WinHttpAddRequestHeaders(
                    request.0,
                    &hdr_w[..hdr_w.len() - 1],
                    WINHTTP_ADDREQ_FLAG_ADD,
                )
            };
        }

        unsafe {
            WinHttpSendRequest(request.0, None, None, 0, 0, 0)
                .map_err(|e| format!("发送网络请求失败: {e}"))?;
            WinHttpReceiveResponse(request.0, std::ptr::null_mut())
                .map_err(|e| format!("接收服务器响应失败: {e}"))?;
        }

        let mut status_code: u32 = 0;
        let mut status_len = std::mem::size_of::<u32>() as u32;
        unsafe {
            WinHttpQueryHeaders(
                request.0,
                WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
                PCWSTR::null(),
                Some((&mut status_code as *mut u32).cast()),
                &mut status_len,
                std::ptr::null_mut(),
            )
            .map_err(|e| format!("读取 HTTP 状态码失败: {e}"))?;
        }

        if matches!(status_code, 301 | 302 | 303 | 307 | 308) {
            let next_loc = query_location_header(request.0)?;
            current_url = resolve_redirect_url(&parsed, &next_loc);
            continue;
        }

        if status_code != 200 {
            return Err(format!("更新服务器返回异常状态码 HTTP {status_code}"));
        }

        let mut content_len_str_buf = [0u16; 32];
        let mut byte_len = (content_len_str_buf.len() * 2) as u32;
        let content_length = unsafe {
            WinHttpQueryHeaders(
                request.0,
                WINHTTP_QUERY_CONTENT_LENGTH,
                PCWSTR::null(),
                Some(content_len_str_buf.as_mut_ptr().cast()),
                &mut byte_len,
                std::ptr::null_mut(),
            )
            .ok()
            .and_then(|_| {
                let chars = (byte_len as usize) / 2;
                let s = String::from_utf16_lossy(&content_len_str_buf[..chars]);
                s.trim().trim_end_matches('\0').parse::<u64>().ok()
            })
        };

        return Ok((session, connect, request, content_length));
    }

    Err("更新请求重定向次数过多".to_string())
}

#[cfg(target_os = "windows")]
fn winhttp_head_redirect_location(url: &str) -> Result<String, String> {
    use windows::core::PCWSTR;
    use windows::Win32::Networking::WinHttp::{
        WinHttpConnect, WinHttpOpen, WinHttpOpenRequest, WinHttpQueryHeaders,
        WinHttpReceiveResponse, WinHttpSendRequest, WinHttpSetOption, WinHttpSetTimeouts,
        WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, WINHTTP_DISABLE_REDIRECTS, WINHTTP_FLAG_SECURE,
        WINHTTP_OPTION_DISABLE_FEATURE, WINHTTP_QUERY_FLAG_NUMBER, WINHTTP_QUERY_STATUS_CODE,
    };

    let parsed = parse_http_url(url)?;
    let ua_w = to_wide_null(USER_AGENT);
    let session = unsafe {
        WinHttpOpen(
            PCWSTR(ua_w.as_ptr()),
            WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
            PCWSTR::null(),
            PCWSTR::null(),
            0,
        )
    };
    if session.is_null() {
        return Err("初始化 WinHTTP 会话失败".to_string());
    }
    let session = WinHttpHandle(session);
    unsafe {
        let _ = WinHttpSetTimeouts(session.0, 10_000, 10_000, 15_000, 30_000);
    }

    let host_w = to_wide_null(&parsed.host);
    let connect = unsafe { WinHttpConnect(session.0, PCWSTR(host_w.as_ptr()), parsed.port, 0) };
    if connect.is_null() {
        return Err("连接更新服务器失败".to_string());
    }
    let connect = WinHttpHandle(connect);

    let method_w = to_wide_null("HEAD");
    let path_w = to_wide_null(&parsed.path_and_query);
    let request = unsafe {
        WinHttpOpenRequest(
            connect.0,
            PCWSTR(method_w.as_ptr()),
            PCWSTR(path_w.as_ptr()),
            PCWSTR::null(),
            PCWSTR::null(),
            std::ptr::null(),
            WINHTTP_FLAG_SECURE,
        )
    };
    if request.is_null() {
        return Err("创建更新重定向请求失败".to_string());
    }
    let request = WinHttpHandle(request);

    // 强制禁用自动重定向，直接读取 302 Location 头中的目标 tag URL
    let disable_bytes = WINHTTP_DISABLE_REDIRECTS.to_ne_bytes();
    unsafe {
        WinHttpSetOption(
            Some(request.0),
            WINHTTP_OPTION_DISABLE_FEATURE,
            Some(&disable_bytes),
        )
        .map_err(|e| format!("禁用自动重定向失败: {e}"))?;
        WinHttpSendRequest(request.0, None, None, 0, 0, 0)
            .map_err(|e| format!("发送重定向探测请求失败: {e}"))?;
        WinHttpReceiveResponse(request.0, std::ptr::null_mut())
            .map_err(|e| format!("接收重定向响应失败: {e}"))?;
    }

    let mut status_code: u32 = 0;
    let mut status_len = std::mem::size_of::<u32>() as u32;
    unsafe {
        WinHttpQueryHeaders(
            request.0,
            WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
            PCWSTR::null(),
            Some((&mut status_code as *mut u32).cast()),
            &mut status_len,
            std::ptr::null_mut(),
        )
        .map_err(|e| format!("读取重定向状态码失败: {e}"))?;
    }
    if !matches!(status_code, 301 | 302 | 303 | 307 | 308) {
        return Err(format!("重定向探测返回非预期状态码 HTTP {status_code}"));
    }

    query_location_header(request.0)
}

#[cfg(target_os = "windows")]
fn winhttp_get_bytes(url: &str, accept_github_json: bool) -> Result<Vec<u8>, String> {
    use windows::Win32::Networking::WinHttp::{WinHttpQueryDataAvailable, WinHttpReadData};

    let (_session, _connect, request, _) = open_winhttp_request(url, accept_github_json)?;
    let mut body = Vec::new();
    let mut chunk = vec![0u8; 16 * 1024];

    loop {
        let mut avail: u32 = 0;
        unsafe {
            WinHttpQueryDataAvailable(request.0, &mut avail)
                .map_err(|e| format!("查询响应数据失败: {e}"))?;
        }
        if avail == 0 {
            break;
        }
        let to_read = (avail as usize).min(chunk.len()) as u32;
        let mut read: u32 = 0;
        unsafe {
            WinHttpReadData(request.0, chunk.as_mut_ptr().cast(), to_read, &mut read)
                .map_err(|e| format!("读取响应数据失败: {e}"))?;
        }
        if read == 0 {
            break;
        }
        if body.len() + (read as usize) > MAX_API_BYTES {
            return Err("更新接口响应体积超限".to_string());
        }
        body.extend_from_slice(&chunk[..read as usize]);
    }
    Ok(body)
}

#[cfg(target_os = "windows")]
fn winhttp_download_to_file(
    url: &str,
    dest_path: &Path,
    expected_size: Option<u64>,
    max_bytes: u64,
    expected_magic: &[u8; 2],
    tx: &Sender<DownloadEvent>,
) -> Result<(), String> {
    use windows::Win32::Networking::WinHttp::{WinHttpQueryDataAvailable, WinHttpReadData};

    let (_session, _connect, request, header_len) = open_winhttp_request(url, false)?;
    let total = header_len.or(expected_size);
    if let Some(t) = total {
        if t > max_bytes {
            return Err("下载文件体积超出安全上限".to_string());
        }
    }

    let mut file = File::create(dest_path).map_err(|e| format!("创建临时安装包失败: {e}"))?;
    let mut chunk = vec![0u8; 32 * 1024];
    let mut downloaded: u64 = 0;
    let mut magic = [0u8; 2];
    let mut magic_len = 0usize;
    let mut last_report = Instant::now();
    let _ = tx.send(DownloadEvent::Progress {
        downloaded: 0,
        total,
    });

    loop {
        let mut avail: u32 = 0;
        unsafe {
            WinHttpQueryDataAvailable(request.0, &mut avail)
                .map_err(|e| format!("下载中断: {e}"))?;
        }
        if avail == 0 {
            break;
        }
        let to_read = (avail as usize).min(chunk.len()) as u32;
        let mut read: u32 = 0;
        unsafe {
            WinHttpReadData(request.0, chunk.as_mut_ptr().cast(), to_read, &mut read)
                .map_err(|e| format!("读取安装包数据失败: {e}"))?;
        }
        if read == 0 {
            break;
        }
        let slice = &chunk[..read as usize];
        if magic_len < 2 {
            let take = (2 - magic_len).min(slice.len());
            magic[magic_len..magic_len + take].copy_from_slice(&slice[..take]);
            magic_len += take;
        }
        downloaded += read as u64;
        if downloaded > max_bytes {
            return Err("下载文件体积超出安全上限".to_string());
        }
        file.write_all(slice)
            .map_err(|e| format!("写入临时安装包失败: {e}"))?;

        if last_report.elapsed() >= Duration::from_millis(80) {
            let _ = tx.send(DownloadEvent::Progress { downloaded, total });
            last_report = Instant::now();
        }
    }

    if let Some(exp) = header_len {
        if downloaded != exp {
            return Err("下载文件不完整，长度校验失败".to_string());
        }
    }
    if downloaded < 64 || &magic != expected_magic {
        return Err("下载的文件格式无效或已损坏".to_string());
    }
    file.flush()
        .and_then(|_| file.sync_all())
        .map_err(|e| format!("刷盘临时安装包失败: {e}"))?;
    let _ = tx.send(DownloadEvent::Progress { downloaded, total });
    Ok(())
}

#[cfg(not(target_os = "windows"))]
fn winhttp_head_redirect_location(_url: &str) -> Result<String, String> {
    Err("仅支持在 Windows 平台检查更新".to_string())
}

#[cfg(not(target_os = "windows"))]
fn winhttp_get_bytes(_url: &str, _accept_github_json: bool) -> Result<Vec<u8>, String> {
    Err("仅支持在 Windows 平台检查更新".to_string())
}

#[cfg(not(target_os = "windows"))]
fn winhttp_download_to_file(
    _url: &str,
    _dest_path: &Path,
    _expected_size: Option<u64>,
    _max_bytes: u64,
    _expected_magic: &[u8; 2],
    _tx: &Sender<DownloadEvent>,
) -> Result<(), String> {
    Err("仅支持在 Windows 平台下载安装包".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn semver_comparison_handles_v_prefix_and_prerelease() {
        assert!(is_newer_version("v1.2.0", "1.1.0"));
        assert!(is_newer_version("1.1.1", "v1.1.0"));
        assert!(is_newer_version("2.0.0", "1.9.9"));
        assert!(is_newer_version("1.1.0", "1.1.0-beta.1"));
        assert!(!is_newer_version("v1.1.0", "1.1.0"));
        assert!(!is_newer_version("1.0.9", "1.1.0"));
        assert!(!is_newer_version("1.1.0-rc.1", "1.1.0"));
    }

    #[test]
    fn parse_github_release_extracts_installer_asset() {
        let payload = br###"{
            "tag_name": "v1.2.0",
            "html_url": "https://github.com/byqy/FlashMusic/releases/tag/v1.2.0",
            "body": "## What's new\n- Update checker",
            "assets": [
                {
                    "name": "checksums.txt",
                    "browser_download_url": "https://example.com/checksums.txt",
                    "size": 128
                },
                {
                    "name": "FlashMusic_1.2.0_x64-setup.exe",
                    "browser_download_url": "https://example.com/FlashMusic_1.2.0_x64-setup.exe",
                    "size": 3278794
                }
            ]
        }"###;
        let outcome = parse_release_response(payload, "1.1.0").unwrap();
        match outcome {
            UpdateCheckOutcome::UpdateAvailable(info) => {
                assert_eq!(info.version, "1.2.0");
                assert_eq!(info.tag_name, "v1.2.0");
                assert_eq!(
                    info.download_url.as_deref(),
                    Some("https://example.com/FlashMusic_1.2.0_x64-setup.exe")
                );
                assert_eq!(
                    info.asset_name.as_deref(),
                    Some("FlashMusic_1.2.0_x64-setup.exe")
                );
                assert_eq!(info.asset_size, Some(3278794));
            }
            _ => panic!("expected UpdateAvailable"),
        }
    }

    #[test]
    fn parse_github_release_returns_up_to_date_when_not_newer() {
        let payload = br#"{
            "tag_name": "v1.1.0",
            "html_url": "https://github.com/byqy/FlashMusic/releases/tag/v1.1.0",
            "assets": []
        }"#;
        let outcome = parse_release_response(payload, "1.1.0").unwrap();
        assert_eq!(
            outcome,
            UpdateCheckOutcome::UpToDate {
                current_version: "1.1.0".to_string()
            }
        );
    }

    #[test]
    fn sanitize_asset_name_blocks_path_traversal() {
        assert_eq!(
            sanitize_installer_filename("FlashMusic_1.2.0_x64-setup.exe"),
            Some("FlashMusic_1.2.0_x64-setup.exe".to_string())
        );
        assert_eq!(sanitize_installer_filename("evil.bat"), None);
        assert_eq!(sanitize_installer_filename("../evil.exe"), None);
    }

    #[test]
    fn redirect_location_fallback_parses_newer_and_up_to_date() {
        let outcome = parse_release_redirect_location(
            "https://github.com/byqy/FlashMusic/releases/tag/v1.3.0",
            "1.2.0",
        )
        .unwrap();
        match outcome {
            UpdateCheckOutcome::UpdateAvailable(info) => {
                assert_eq!(info.version, "1.3.0");
                assert_eq!(info.tag_name, "v1.3.0");
                assert_eq!(
                    info.download_url.as_deref(),
                    Some(
                        "https://github.com/byqy/FlashMusic/releases/download/v1.3.0/FlashMusic_1.3.0_x64-setup.exe"
                    )
                );
            }
            _ => panic!("expected UpdateAvailable"),
        }

        let same = parse_release_redirect_location(
            "https://github.com/byqy/FlashMusic/releases/tag/v1.2.0",
            "1.2.0",
        )
        .unwrap();
        assert_eq!(
            same,
            UpdateCheckOutcome::UpToDate {
                current_version: "1.2.0".to_string()
            }
        );
    }

    #[test]
    fn parse_plugin_release_handles_install_upgrade_and_up_to_date() {
        let payload = br###"{
            "tag_name": "v1.0.1",
            "html_url": "https://github.com/byqy/fmp-lrc/releases/tag/v1.0.1",
            "assets": [
                {
                    "name": "fmp-lrc-v1.0.1-windows-x64.fmplugin",
                    "browser_download_url": "https://github.com/byqy/fmp-lrc/releases/download/v1.0.1/fmp-lrc-v1.0.1-windows-x64.fmplugin",
                    "size": 959120
                }
            ]
        }"###;

        // 首次安装（current_version = None）应直接返回可下载版本
        let fresh = parse_plugin_release_response(payload, "byqy", "fmp-lrc", None).unwrap();
        match fresh {
            UpdateCheckOutcome::UpdateAvailable(info) => {
                assert_eq!(info.version, "1.0.1");
                assert_eq!(
                    info.asset_name.as_deref(),
                    Some("fmp-lrc-v1.0.1-windows-x64.fmplugin")
                );
                assert_eq!(info.asset_size, Some(959120));
            }
            _ => panic!("expected UpdateAvailable for fresh install"),
        }

        // 旧版本检查更新应返回新版本
        let upgrade =
            parse_plugin_release_response(payload, "byqy", "fmp-lrc", Some("1.0.0")).unwrap();
        assert!(matches!(upgrade, UpdateCheckOutcome::UpdateAvailable(_)));

        // 同版本应返回已是最新
        let same =
            parse_plugin_release_response(payload, "byqy", "fmp-lrc", Some("1.0.1")).unwrap();
        assert_eq!(
            same,
            UpdateCheckOutcome::UpToDate {
                current_version: "1.0.1".to_string()
            }
        );
    }

    #[test]
    fn parse_plugin_redirect_builds_download_url() {
        let outcome = parse_plugin_redirect_location(
            "https://github.com/byqy/fmp-lrc/releases/tag/v1.0.1",
            "byqy",
            "fmp-lrc",
            "fmp-lrc-v{version}-windows-x64.fmplugin",
            None,
        )
        .unwrap();
        match outcome {
            UpdateCheckOutcome::UpdateAvailable(info) => {
                assert_eq!(info.version, "1.0.1");
                assert_eq!(
                    info.download_url.as_deref(),
                    Some(
                        "https://github.com/byqy/fmp-lrc/releases/download/v1.0.1/fmp-lrc-v1.0.1-windows-x64.fmplugin"
                    )
                );
            }
            _ => panic!("expected UpdateAvailable"),
        }
    }

    #[test]
    fn sanitize_plugin_filename_blocks_invalid_names() {
        assert_eq!(
            sanitize_plugin_filename("fmp-lrc-v1.0.1-windows-x64.fmplugin"),
            Some("fmp-lrc-v1.0.1-windows-x64.fmplugin".to_string())
        );
        assert_eq!(sanitize_plugin_filename("evil.exe"), None);
        assert_eq!(sanitize_plugin_filename("../a.fmplugin"), None);
        assert_eq!(sanitize_plugin_filename("NUL.fmplugin"), None);
        assert_eq!(sanitize_plugin_filename("a:b.fmplugin"), None);
        assert_eq!(sanitize_installer_filename("CON.exe"), None);
        assert_eq!(sanitize_installer_filename("a:b.exe"), None);
    }

    #[test]
    fn parse_http_url_enforces_https_and_github_allowlist() {
        assert!(parse_http_url("https://github.com/byqy/FlashMusic/releases/latest").is_ok());
        assert!(parse_http_url("https://objects.githubusercontent.com/some/asset.exe").is_ok());
        assert!(parse_http_url("http://github.com/byqy/FlashMusic").is_err());
        assert!(parse_http_url("https://evil.example.com/setup.exe").is_err());
        assert!(parse_http_url("https://user@github.com/byqy/FlashMusic").is_err());
        assert!(parse_http_url("https://github.com/byqy/FlashMusic#frag").is_err());
        assert!(parse_http_url("https://github.com/byqy/FlashMusic\r\nEvil").is_err());
        assert!(parse_http_url("HTTPS://github.com/byqy/FlashMusic").is_ok());
        assert_eq!(
            parse_http_url("https://github.com?foo=bar")
                .unwrap()
                .path_and_query,
            "/?foo=bar"
        );
        assert!(parse_http_url("https://github.com:8080/byqy/FlashMusic").is_err());
        assert!(parse_http_url("https://github.com:0/byqy/FlashMusic").is_err());

        let base = parse_http_url("https://github.com/byqy/FlashMusic/releases/latest").unwrap();
        assert_eq!(
            resolve_redirect_url(&base, "/byqy/FlashMusic/releases/tag/v1.5.0"),
            "https://github.com/byqy/FlashMusic/releases/tag/v1.5.0"
        );
        assert_eq!(
            resolve_redirect_url(&base, "//objects.githubusercontent.com/a.exe"),
            "https://objects.githubusercontent.com/a.exe"
        );
        assert!(
            parse_release_redirect_location("/BYQY/flashmusic/releases/tag/v1.5.0", "1.4.0")
                .is_ok()
        );
    }
}
