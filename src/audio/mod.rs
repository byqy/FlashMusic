pub mod eq;

use eq::{EqShared, EqSource};
use rodio::{Decoder, OutputStream, OutputStreamHandle, Sink, Source};
use std::fs::File;
use std::io::{self, BufReader, Read, Seek, SeekFrom};
use std::sync::Arc;
use std::time::Duration;

/// 限制最大可读/可定位字节长度的包装流，用于屏蔽 ISO-MP4/M4A 末尾的非标准附加垃圾数据（如酷狗 `kgmp3hash...`、尾部标签等）
struct BoundedReader<R> {
    inner: R,
    limit: u64,
    pos: u64,
}

impl<R> BoundedReader<R> {
    fn new(inner: R, limit: u64) -> Self {
        Self {
            inner,
            limit,
            pos: 0,
        }
    }
}

impl<R: Read> Read for BoundedReader<R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if self.pos >= self.limit {
            return Ok(0);
        }
        let max_len = (self.limit - self.pos).min(buf.len() as u64) as usize;
        let n = self.inner.read(&mut buf[..max_len])?;
        self.pos += n as u64;
        Ok(n)
    }
}

impl<R: Seek> Seek for BoundedReader<R> {
    fn seek(&mut self, pos: SeekFrom) -> io::Result<u64> {
        let target: i128 = match pos {
            SeekFrom::Start(offset) => offset as i128,
            SeekFrom::Current(delta) => self.pos as i128 + delta as i128,
            SeekFrom::End(delta) => self.limit as i128 + delta as i128,
        };
        if target < 0 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "invalid seek to a negative position",
            ));
        }
        let clamped = (target as u64).min(self.limit);
        let new_pos = self.inner.seek(SeekFrom::Start(clamped))?;
        self.pos = new_pos;
        Ok(new_pos)
    }
}

/// 探测 ISO-MP4/M4A 顶层 box 链的有效结束偏移。
///
/// 部分音乐平台（例如酷狗音乐在 `.m4a` 末尾追加 41 字节 `kgmp3hash...`）会在合法 MP4 容器之后写入非标准尾随数据，
/// 导致 `symphonia-format-isomp4` 把尾随字节误解析为超大未知 atom 并抛出 `IoError("end of stream")`。
/// 当且仅当文件以 `ftyp` 开头、已完整遍历 `moov` 与 `mdat`，且其后存在非法/残缺尾随字节时，返回有效截断长度。
fn detect_isomp4_valid_len<R: Read + Seek>(reader: &mut R) -> Option<u64> {
    let file_len = reader.seek(SeekFrom::End(0)).ok()?;
    reader.seek(SeekFrom::Start(0)).ok()?;
    if file_len < 16 {
        return None;
    }

    let mut hdr = [0u8; 8];
    if reader.read_exact(&mut hdr).is_err() {
        let _ = reader.seek(SeekFrom::Start(0));
        return None;
    }
    if &hdr[4..8] != b"ftyp" {
        let _ = reader.seek(SeekFrom::Start(0));
        return None;
    }

    let mut pos: u64 = 0;
    let mut seen_moov = false;
    let mut seen_mdat = false;

    while pos + 8 <= file_len {
        if reader.seek(SeekFrom::Start(pos)).is_err() {
            break;
        }
        if reader.read_exact(&mut hdr).is_err() {
            break;
        }
        let size32 = u32::from_be_bytes([hdr[0], hdr[1], hdr[2], hdr[3]]);
        let box_type = [hdr[4], hdr[5], hdr[6], hdr[7]];

        let box_size: u64 = match size32 {
            0 => file_len - pos,
            1 => {
                if pos + 16 > file_len {
                    break;
                }
                let mut ext = [0u8; 8];
                if reader.read_exact(&mut ext).is_err() {
                    break;
                }
                let large = u64::from_be_bytes(ext);
                if large < 16 {
                    break;
                }
                large
            }
            2..=7 => break,
            n => n as u64,
        };

        let Some(next_pos) = pos.checked_add(box_size) else {
            break;
        };
        if next_pos > file_len {
            break;
        }

        if &box_type == b"moov" {
            seen_moov = true;
        } else if &box_type == b"mdat" {
            seen_mdat = true;
        }
        pos = next_pos;
    }

    let _ = reader.seek(SeekFrom::Start(0));

    if seen_moov && seen_mdat && pos > 0 && pos < file_len {
        Some(pos)
    } else {
        None
    }
}

/// 原生音频播放引擎（驻留于主线程，支持 MP3/FLAC/WAV/M4A/OGG 与 10 段真旁通 EQ）
pub struct AudioEngine {
    output: Option<(OutputStream, OutputStreamHandle)>,
    sink: Option<Sink>,
    loaded_path: Option<String>,
    eq_shared: Arc<EqShared>,
}

impl Default for AudioEngine {
    fn default() -> Self {
        Self::new(false, &[0.0; 10])
    }
}

impl AudioEngine {
    pub fn new(eq_enabled: bool, eq_gains: &[f64]) -> Self {
        let mut arr = [0.0; 10];
        for (i, slot) in arr.iter_mut().enumerate() {
            *slot = eq_gains.get(i).copied().unwrap_or(0.0);
        }
        Self {
            output: None,
            sink: None,
            loaded_path: None,
            eq_shared: Arc::new(EqShared::new(eq_enabled, arr)),
        }
    }

    fn ensure_output(&mut self) -> Result<&OutputStreamHandle, String> {
        if self.output.is_none() {
            let pair =
                OutputStream::try_default().map_err(|e| format!("打开音频输出设备失败: {e}"))?;
            self.output = Some(pair);
        }
        Ok(&self.output.as_ref().unwrap().1)
    }

    /// 加载本地音频文件并立即播放；返回解码器探测到的流时长（秒）
    pub fn load_and_play(
        &mut self,
        path: &str,
        start_pos: f64,
        volume: f32,
    ) -> Result<Option<u64>, String> {
        self.stop();

        let file = File::open(path).map_err(|e| format!("打开音频文件失败: {e}"))?;
        let mut reader = BufReader::new(file);
        let (duration_secs, eq_source): (Option<u64>, Box<dyn Source<Item = f32> + Send>) =
            if let Some(valid_len) = detect_isomp4_valid_len(&mut reader) {
                let decoder = Decoder::new(BoundedReader::new(reader, valid_len))
                    .map_err(|e| format!("解码音频失败: {e}"))?;
                let dur = decoder.total_duration().map(|d| d.as_secs());
                (
                    dur,
                    Box::new(EqSource::new(
                        decoder.convert_samples::<f32>(),
                        self.eq_shared.clone(),
                    )),
                )
            } else {
                let decoder = Decoder::new(reader).map_err(|e| format!("解码音频失败: {e}"))?;
                let dur = decoder.total_duration().map(|d| d.as_secs());
                (
                    dur,
                    Box::new(EqSource::new(
                        decoder.convert_samples::<f32>(),
                        self.eq_shared.clone(),
                    )),
                )
            };

        let handle = self.ensure_output()?;
        let sink = Sink::try_new(handle).map_err(|e| format!("创建音频输出通道失败: {e}"))?;
        sink.set_volume(volume.clamp(0.0, 1.0));
        sink.append(eq_source);
        if start_pos > 0.0 {
            let _ = sink.try_seek(Duration::from_secs_f64(start_pos));
        }
        sink.play();

        self.sink = Some(sink);
        self.loaded_path = Some(path.to_string());
        Ok(duration_secs)
    }

    pub fn play(&self) {
        if let Some(sink) = &self.sink {
            sink.play();
        }
    }

    pub fn pause(&self) {
        if let Some(sink) = &self.sink {
            sink.pause();
        }
    }

    pub fn stop(&mut self) {
        if let Some(sink) = self.sink.take() {
            sink.stop();
        }
        // 停止时一并释放旧 WASAPI OutputStream，下次起播自动绑定当前最新默认音频设备，
        // 避免系统休眠唤醒或切换耳机/蓝牙设备后复用已失效的输出流
        self.output = None;
        self.loaded_path = None;
    }

    pub fn seek(&mut self, seconds: f64) {
        let target_secs = seconds.max(0.0);
        let need_recover = if let Some(sink) = &self.sink {
            if sink.try_seek(Duration::from_secs_f64(target_secs)).is_err() {
                Some((sink.is_paused(), sink.volume()))
            } else {
                None
            }
        } else {
            None
        };

        // 若当前音频输出流已失效（try_seek 超时/失败），自动在最新默认音频设备上重建并定位继续
        if let Some((was_paused, vol)) = need_recover {
            if let Some(path) = self.loaded_path.clone() {
                if self.load_and_play(&path, target_secs, vol).is_ok() && was_paused {
                    self.pause();
                }
            }
        }
    }

    pub fn set_volume(&self, volume: f32) {
        if let Some(sink) = &self.sink {
            sink.set_volume(volume.clamp(0.0, 1.0));
        }
    }

    pub fn update_eq(&self, enabled: bool, gains: &[f64]) {
        self.eq_shared.update(enabled, gains);
    }

    pub fn has_loaded_path(&self, path: &str) -> bool {
        self.loaded_path.as_deref() == Some(path) && self.sink.is_some()
    }

    pub fn has_active_track(&self) -> bool {
        self.sink.is_some() && self.loaded_path.is_some()
    }

    pub fn current_position(&self) -> Option<f64> {
        self.sink
            .as_ref()
            .filter(|s| !s.empty())
            .map(|s| s.get_pos().as_secs_f64())
    }

    /// 是否已自然播放完毕
    pub fn is_finished(&self) -> bool {
        self.sink.as_ref().map(|s| s.empty()).unwrap_or(false)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    fn make_box(box_type: &[u8; 4], payload_len: usize) -> Vec<u8> {
        let total = (8 + payload_len) as u32;
        let mut out = Vec::with_capacity(8 + payload_len);
        out.extend_from_slice(&total.to_be_bytes());
        out.extend_from_slice(box_type);
        out.resize(8 + payload_len, 0);
        out
    }

    #[test]
    fn isomp4_trims_trailing_kugou_hash() {
        let mut data = Vec::new();
        data.extend_from_slice(&make_box(b"ftyp", 24));
        data.extend_from_slice(&make_box(b"moov", 64));
        data.extend_from_slice(&make_box(b"free", 16));
        data.extend_from_slice(&make_box(b"mdat", 128));
        let valid_end = data.len() as u64;
        // 追加 41 字节酷狗尾随校验串
        data.extend_from_slice(b"kgmp3hashca2f33b16a94e3b28d5a29eaddc62ced");

        let mut cursor = Cursor::new(data);
        assert_eq!(detect_isomp4_valid_len(&mut cursor), Some(valid_end));
        assert_eq!(cursor.position(), 0);

        let mut bounded = BoundedReader::new(cursor, valid_end);
        assert_eq!(bounded.seek(SeekFrom::End(0)).unwrap(), valid_end);
        bounded.seek(SeekFrom::Start(0)).unwrap();
        let mut all = Vec::new();
        bounded.read_to_end(&mut all).unwrap();
        assert_eq!(all.len() as u64, valid_end);
    }

    #[test]
    fn isomp4_normal_file_returns_none() {
        let mut data = Vec::new();
        data.extend_from_slice(&make_box(b"ftyp", 24));
        data.extend_from_slice(&make_box(b"moov", 64));
        data.extend_from_slice(&make_box(b"mdat", 128));

        let mut cursor = Cursor::new(data);
        assert_eq!(detect_isomp4_valid_len(&mut cursor), None);
        assert_eq!(cursor.position(), 0);
    }

    #[test]
    fn isomp4_truncated_mdat_returns_none() {
        let mut data = Vec::new();
        data.extend_from_slice(&make_box(b"ftyp", 24));
        data.extend_from_slice(&make_box(b"moov", 64));
        // 声明 500 字节的 mdat 但实际只写入 40 字节
        data.extend_from_slice(&500u32.to_be_bytes());
        data.extend_from_slice(b"mdat");
        data.resize(data.len() + 32, 0);

        let mut cursor = Cursor::new(data);
        assert_eq!(detect_isomp4_valid_len(&mut cursor), None);
        assert_eq!(cursor.position(), 0);
    }

    #[test]
    fn non_isomp4_returns_none() {
        let mut cursor = Cursor::new(b"ID3\x03\x00\x00\x00\x00\x00\x20hello mp3".to_vec());
        assert_eq!(detect_isomp4_valid_len(&mut cursor), None);
        assert_eq!(cursor.position(), 0);
    }
}
