/// 一行歌词：起始时间（秒）+ 文本
#[derive(Debug, Clone, PartialEq)]
pub struct LyricLine {
    pub time: f64,
    pub text: String,
}

/// 解析标准 LRC 文本为按时间升序排列的歌词行：
/// - 支持一行多个时间标签 [mm:ss] / [mm:ss.xx] / [mm:ss.xxx] / [mm:ss:xx]
/// - 支持 [offset:±ms] 全局偏移，严格按主流实现直接加到时间戳（正延后 / 负提前）
/// - 忽略无时间标签的元信息行（如 [ti:] / [ar:]）
pub fn parse_lrc(raw: &str) -> Vec<LyricLine> {
    let mut lines = Vec::new();
    if raw.is_empty() {
        return lines;
    }
    // 两遍扫描：先提取 [offset:±ms]（兼容置于文件末尾的偏移标签），再统一应用到所有时间戳
    let mut offset_ms: i64 = 0;
    for raw_line in raw.lines() {
        let line = raw_line.trim_end_matches('\r');
        if let Some(off) = parse_offset_tag(line) {
            offset_ms = off;
        }
    }

    for raw_line in raw.lines() {
        let line = raw_line.trim_end_matches('\r');
        let (times, text) = extract_time_tags(line);
        if times.is_empty() {
            continue;
        }
        for t in times {
            lines.push(LyricLine {
                time: (t + offset_ms as f64 / 1000.0).max(0.0),
                text: text.clone(),
            });
        }
    }

    lines.sort_by(|a, b| {
        a.time
            .partial_cmp(&b.time)
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    lines
}

fn parse_offset_tag(line: &str) -> Option<i64> {
    let lower = line.to_ascii_lowercase();
    let start = lower.find("[offset:")?;
    let rest = &line[start + 8..];
    let end = rest.find(']')?;
    rest[..end].trim().parse::<i64>().ok()
}

fn extract_time_tags(line: &str) -> (Vec<f64>, String) {
    let mut times = Vec::new();
    let mut text = String::new();
    let bytes = line.as_bytes();
    let mut i = 0;

    while i < bytes.len() {
        if bytes[i] == b'[' {
            if let Some(rel_end) = line[i + 1..].find(']') {
                let inside = &line[i + 1..i + 1 + rel_end];
                if let Some(t) = parse_single_time(inside) {
                    times.push(t);
                    i = i + 1 + rel_end + 1;
                    continue;
                }
            }
        }
        // 安全推进一个完整 UTF-8 字符
        let ch = line[i..].chars().next().unwrap();
        text.push(ch);
        i += ch.len_utf8();
    }

    (times, text.trim().to_string())
}

fn parse_single_time(inside: &str) -> Option<f64> {
    let colon = inside.find(':')?;
    let mm_str = &inside[..colon];
    if mm_str.is_empty() || mm_str.len() > 3 || !mm_str.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let rest = &inside[colon + 1..];
    let (ss_str, frac_str) = match rest.find(['.', ':']) {
        Some(pos) => (&rest[..pos], Some(&rest[pos + 1..])),
        None => (rest, None),
    };
    if ss_str.is_empty() || ss_str.len() > 2 || !ss_str.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let mm: f64 = mm_str.parse().ok()?;
    let ss: f64 = ss_str.parse().ok()?;
    let frac = match frac_str {
        Some(f) if !f.is_empty() && f.len() <= 6 && f.bytes().all(|b| b.is_ascii_digit()) => {
            let val: f64 = f.parse().ok()?;
            val / 10.0_f64.powi(f.len() as i32)
        }
        Some(_) => return None,
        None => 0.0,
    };
    Some(mm * 60.0 + ss + frac)
}

/// 返回当前时间对应的歌词行下标（最后一行 time <= time + 1e-3，二分查找 O(log L)）
pub fn find_active_line_index(lines: &[LyricLine], time: f64) -> Option<usize> {
    let pos = lines.partition_point(|line| line.time <= time + 1e-3);
    pos.checked_sub(1)
}

/// 当前行的双色扫描进度（0.0 ~ 1.0）；末行无下一句时按 5 秒窗口推进
pub fn lyric_fill_progress(position: f64, line_time: f64, next_time: Option<f64>) -> f32 {
    let duration = next_time
        .filter(|&nt| nt > line_time)
        .map(|nt| nt - line_time)
        .unwrap_or(5.0);
    ((position - line_time) / duration).clamp(0.0, 1.0) as f32
}

/// 构造音频同目录同名 .lrc 路径
pub fn to_lrc_path(audio_path: &str) -> String {
    let slash = audio_path
        .rfind('/')
        .max(audio_path.rfind('\\'))
        .map(|i| i as isize)
        .unwrap_or(-1);
    if let Some(dot) = audio_path.rfind('.') {
        if (dot as isize) > slash {
            return format!("{}.lrc", &audio_path[..dot]);
        }
    }
    format!("{audio_path}.lrc")
}

/// 取路径的文件名主体（无目录、无最后扩展名）并小写化
pub fn lyric_base_name(path: &str) -> String {
    let base = match path.rfind(['/', '\\']) {
        Some(idx) => &path[idx + 1..],
        None => path,
    };
    let stem = match base.rfind('.') {
        Some(dot) if dot > 0 => &base[..dot],
        _ => base,
    };
    stem.to_lowercase()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_lrc_applies_positive_offset_as_delay_and_multi_tags() {
        let raw = "[ti:夜曲]\n[offset: +500]\n[00:01.00][00:10.00]副歌\n[00:05.50]中间";
        let lines = parse_lrc(raw);
        assert_eq!(lines.len(), 3);
        assert!((lines[0].time - 1.5).abs() < 1e-6);
        assert_eq!(lines[0].text, "副歌");
        assert!((lines[1].time - 6.0).abs() < 1e-6);
        assert!((lines[2].time - 10.5).abs() < 1e-6);
    }

    #[test]
    fn fill_progress_uses_5s_window_for_last_line() {
        assert!((lyric_fill_progress(12.5, 10.0, None) - 0.5).abs() < 1e-6);
        assert!((lyric_fill_progress(15.0, 10.0, Some(20.0)) - 0.5).abs() < 1e-6);
    }

    #[test]
    fn path_helpers_handle_windows_and_unix_slashes() {
        assert_eq!(to_lrc_path(r"D:\Music\夜曲.mp3"), r"D:\Music\夜曲.lrc");
        assert_eq!(lyric_base_name(r"D:\Music\Song.FLAC"), "song");
    }

    #[test]
    fn find_active_line_index_binary_search_edges() {
        let empty: Vec<LyricLine> = Vec::new();
        assert_eq!(find_active_line_index(&empty, 0.0), None);
        assert_eq!(find_active_line_index(&empty, 10.0), None);

        let lines = vec![
            LyricLine {
                time: 5.0,
                text: "a".into(),
            },
            LyricLine {
                time: 10.0,
                text: "b".into(),
            },
            LyricLine {
                time: 20.0,
                text: "c".into(),
            },
        ];
        assert_eq!(find_active_line_index(&lines, 0.0), None);
        assert_eq!(find_active_line_index(&lines, 4.99), None);
        assert_eq!(find_active_line_index(&lines, 5.0), Some(0));
        assert_eq!(find_active_line_index(&lines, 15.0), Some(1));
        assert_eq!(find_active_line_index(&lines, 20.0), Some(2));
        assert_eq!(find_active_line_index(&lines, 99.0), Some(2));
    }
}
