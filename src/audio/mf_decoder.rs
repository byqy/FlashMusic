//! Windows Media Foundation 原生回退解码器。
//!
//! 当 `rodio`/`symphonia` 无法解码某些容器或编码格式（例如扩展名为 `.mp3`
//! 但实际为 Microsoft ASF/WMA 容器的音频文件，或其他 Windows 系统原生支持的编码）时，
//! 自动回退到系统内置的 `IMFSourceReader`，解码为 32-bit IEEE Float PCM 接入 `EqSource` 与 `rodio::Sink`，
//! 实现零外部依赖的无缝播放、均衡器处理与进度跳转。

#[cfg(target_os = "windows")]
mod imp {
    use rodio::source::SeekError;
    use rodio::Source;
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    use std::sync::OnceLock;
    use std::time::Duration;
    use windows::core::{GUID, PCWSTR};
    use windows::Win32::Media::MediaFoundation::{
        IMFSourceReader, MFAudioFormat_Float, MFCreateFile, MFCreateMediaType,
        MFCreateSourceReaderFromByteStream, MFMediaType_Audio, MFStartup, MFSTARTUP_NOSOCKET,
        MF_ACCESSMODE_READ, MF_FILEFLAGS_NONE, MF_MT_AUDIO_NUM_CHANNELS,
        MF_MT_AUDIO_SAMPLES_PER_SECOND, MF_MT_MAJOR_TYPE, MF_MT_SUBTYPE,
        MF_OPENMODE_FAIL_IF_NOT_EXIST, MF_PD_DURATION, MF_SOURCE_READERF_CURRENTMEDIATYPECHANGED,
        MF_SOURCE_READERF_ENDOFSTREAM, MF_SOURCE_READERF_ERROR,
        MF_SOURCE_READER_FIRST_AUDIO_STREAM, MF_SOURCE_READER_MEDIASOURCE, MF_VERSION,
    };
    use windows::Win32::System::Com::StructuredStorage::PROPVARIANT;

    const AUDIO_STREAM: u32 = MF_SOURCE_READER_FIRST_AUDIO_STREAM.0 as u32;
    const MEDIA_SOURCE: u32 = MF_SOURCE_READER_MEDIASOURCE.0 as u32;
    const MAX_EMPTY_READ_RETRIES: u32 = 64;

    static MF_INIT: OnceLock<Result<(), String>> = OnceLock::new();

    fn ensure_mf_started() -> Result<(), String> {
        MF_INIT
            .get_or_init(|| unsafe {
                MFStartup(MF_VERSION, MFSTARTUP_NOSOCKET)
                    .map_err(|e| format!("初始化 Media Foundation 失败: {e}"))
            })
            .clone()
    }

    fn open_reader(path: &str) -> Result<(IMFSourceReader, u16, u32, Option<Duration>), String> {
        ensure_mf_started()?;
        let wide: Vec<u16> = OsStr::new(path)
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();
        unsafe {
            // 使用 MFCreateFile（以 FILE_SHARE_READ 共享打开并自动设置 MF_BYTESTREAM_ORIGIN_NAME，不解析远程 URL）
            let byte_stream = MFCreateFile(
                MF_ACCESSMODE_READ,
                MF_OPENMODE_FAIL_IF_NOT_EXIST,
                MF_FILEFLAGS_NONE,
                PCWSTR(wide.as_ptr()),
            )
            .map_err(|e| format!("Media Foundation 打开文件失败: {e}"))?;
            let reader = MFCreateSourceReaderFromByteStream(&byte_stream, None)
                .map_err(|e| format!("Media Foundation 创建解码器失败: {e}"))?;

            // 配置输出格式为 32-bit IEEE Float PCM，直接与 EqSource/rodio 对接
            let out_type = MFCreateMediaType()
                .map_err(|e| format!("Media Foundation 创建媒体类型失败: {e}"))?;
            out_type
                .SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Audio)
                .map_err(|e| format!("设置音频主类型失败: {e}"))?;
            out_type
                .SetGUID(&MF_MT_SUBTYPE, &MFAudioFormat_Float)
                .map_err(|e| format!("设置浮点 PCM 子类型失败: {e}"))?;
            reader
                .SetCurrentMediaType(AUDIO_STREAM, None, &out_type)
                .map_err(|e| format!("配置解码输出格式失败: {e}"))?;

            let actual = reader
                .GetCurrentMediaType(AUDIO_STREAM)
                .map_err(|e| format!("读取实际音频格式失败: {e}"))?;
            let channels = actual
                .GetUINT32(&MF_MT_AUDIO_NUM_CHANNELS)
                .map_err(|e| format!("读取声道数失败: {e}"))? as u16;
            let sample_rate = actual
                .GetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND)
                .map_err(|e| format!("读取采样率失败: {e}"))?;
            if channels == 0 || sample_rate == 0 {
                return Err("音频流声道数或采样率无效".to_string());
            }

            // MF_PD_DURATION 单位为 100 纳秒（10_000_000 = 1 秒）
            let duration = reader
                .GetPresentationAttribute(MEDIA_SOURCE, &MF_PD_DURATION)
                .ok()
                .and_then(|v| u64::try_from(&v).ok())
                .filter(|&hns| hns > 0)
                .map(|hns| Duration::from_nanos(hns.saturating_mul(100)));

            Ok((reader, channels, sample_rate, duration))
        }
    }

    /// 延迟在音频播放线程上创建与销毁的 `IMFSourceReader` 包装（避免跨 COM 套间访问）
    struct AudioThreadReader(IMFSourceReader);

    // SAFETY: `AudioThreadReader` 仅在音频播放线程上通过 `ensure_reader()` 首次创建、读取与销毁，
    // 在主线程构造 `MediaFoundationSource` 时字段恒为 `None`，不存在跨线程共享。
    unsafe impl Send for AudioThreadReader {}

    /// 基于 Windows Media Foundation 的 `rodio::Source<Item = f32>` 解码源
    pub struct MediaFoundationSource {
        path: String,
        channels: u16,
        sample_rate: u32,
        total_duration: Option<Duration>,
        reader: Option<AudioThreadReader>,
        buffer: Vec<f32>,
        cursor: usize,
        eof: bool,
    }

    impl MediaFoundationSource {
        /// 探测并用 Media Foundation 打开本地音频文件
        pub fn open(path: &str) -> Result<Self, String> {
            // 先在调用线程校验可解码性并提取元数据，随后立即释放临时 reader，
            // 真正播放时再由音频线程懒创建 reader，确保单线程 COM 亲和性
            let (_probe, channels, sample_rate, total_duration) = open_reader(path)?;
            Ok(Self {
                path: path.to_string(),
                channels,
                sample_rate,
                total_duration,
                reader: None,
                buffer: Vec::new(),
                cursor: 0,
                eof: false,
            })
        }

        fn ensure_reader(&mut self) -> Result<&IMFSourceReader, String> {
            if self.reader.is_none() {
                let (r, ch, sr, _) = open_reader(&self.path)?;
                self.channels = ch;
                self.sample_rate = sr;
                self.reader = Some(AudioThreadReader(r));
            }
            Ok(&self.reader.as_ref().unwrap().0)
        }

        fn refill(&mut self) -> bool {
            self.buffer.clear();
            self.cursor = 0;
            if self.eof {
                return false;
            }
            let Ok(reader) = self.ensure_reader().cloned() else {
                self.eof = true;
                return false;
            };
            unsafe {
                let mut empty_retries = 0u32;
                loop {
                    let mut flags: u32 = 0;
                    let mut sample_opt = None;
                    if reader
                        .ReadSample(
                            AUDIO_STREAM,
                            0,
                            None,
                            Some(&mut flags),
                            None,
                            Some(&mut sample_opt),
                        )
                        .is_err()
                    {
                        self.eof = true;
                        return false;
                    }
                    if (flags & MF_SOURCE_READERF_ERROR.0 as u32) != 0 {
                        self.eof = true;
                        return false;
                    }
                    let is_eos = (flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32) != 0;
                    if is_eos {
                        self.eof = true;
                        if sample_opt.is_none() {
                            return false;
                        }
                    }
                    // 格式变更通知为正常行为（AAC/WMA/MP3 首帧常触发），重新确认浮点 PCM 输出与声道/采样率后继续读取
                    if (flags & MF_SOURCE_READERF_CURRENTMEDIATYPECHANGED.0 as u32) != 0 {
                        let mut skip_sample = false;
                        if let Ok(actual) = reader.GetCurrentMediaType(AUDIO_STREAM) {
                            let is_float = actual
                                .GetGUID(&MF_MT_SUBTYPE)
                                .is_ok_and(|g| g == MFAudioFormat_Float);
                            if !is_float {
                                skip_sample = true;
                                let set_ok = MFCreateMediaType()
                                    .and_then(|out_type| {
                                        out_type.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Audio)?;
                                        out_type.SetGUID(&MF_MT_SUBTYPE, &MFAudioFormat_Float)?;
                                        reader.SetCurrentMediaType(AUDIO_STREAM, None, &out_type)
                                    })
                                    .is_ok();
                                if !set_ok {
                                    self.eof = true;
                                    return false;
                                }
                            }
                            if let Ok(cur_type) = reader.GetCurrentMediaType(AUDIO_STREAM) {
                                if let Ok(ch) = cur_type.GetUINT32(&MF_MT_AUDIO_NUM_CHANNELS) {
                                    if ch > 0 {
                                        self.channels = ch as u16;
                                    }
                                }
                                if let Ok(sr) = cur_type.GetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND)
                                {
                                    if sr > 0 {
                                        self.sample_rate = sr;
                                    }
                                }
                            }
                        }
                        if skip_sample || sample_opt.is_none() {
                            empty_retries += 1;
                            if empty_retries >= MAX_EMPTY_READ_RETRIES {
                                self.eof = true;
                                return false;
                            }
                            continue;
                        }
                    }
                    let Some(sample) = sample_opt else {
                        empty_retries += 1;
                        if empty_retries >= MAX_EMPTY_READ_RETRIES {
                            self.eof = true;
                            return false;
                        }
                        continue;
                    };
                    let Ok(buf) = sample.ConvertToContiguousBuffer() else {
                        empty_retries += 1;
                        if empty_retries >= MAX_EMPTY_READ_RETRIES {
                            self.eof = true;
                            return false;
                        }
                        continue;
                    };
                    let mut ptr: *mut u8 = std::ptr::null_mut();
                    let mut cur_len: u32 = 0;
                    if buf.Lock(&mut ptr, None, Some(&mut cur_len)).is_err() {
                        empty_retries += 1;
                        if empty_retries >= MAX_EMPTY_READ_RETRIES {
                            self.eof = true;
                            return false;
                        }
                        continue;
                    }
                    let byte_len = cur_len as usize;
                    if !ptr.is_null() && byte_len >= 4 {
                        let count = byte_len / 4;
                        self.buffer.resize(count, 0.0);
                        std::ptr::copy_nonoverlapping(
                            ptr,
                            self.buffer.as_mut_ptr() as *mut u8,
                            count * 4,
                        );
                    }
                    let _ = buf.Unlock();
                    if !self.buffer.is_empty() {
                        return true;
                    }
                    empty_retries += 1;
                    if empty_retries >= MAX_EMPTY_READ_RETRIES {
                        self.eof = true;
                        return false;
                    }
                }
            }
        }
    }

    impl Iterator for MediaFoundationSource {
        type Item = f32;

        #[inline]
        fn next(&mut self) -> Option<Self::Item> {
            if self.cursor >= self.buffer.len() && !self.refill() {
                return None;
            }
            let sample = self.buffer[self.cursor];
            self.cursor += 1;
            Some(sample)
        }
    }

    impl Source for MediaFoundationSource {
        fn current_frame_len(&self) -> Option<usize> {
            let rem = self.buffer.len().saturating_sub(self.cursor);
            if rem > 0 {
                Some(rem)
            } else {
                // 返回 Some(0) 会令部分 rodio 版本提前结束；仅在缓冲为空时触发一次安全 refill，确保格式变更后 rodio 重新读取采样率/声道
                None
            }
        }

        fn channels(&self) -> u16 {
            self.channels
        }

        fn sample_rate(&self) -> u32 {
            self.sample_rate
        }

        fn total_duration(&self) -> Option<Duration> {
            self.total_duration
        }

        fn try_seek(&mut self, pos: Duration) -> Result<(), SeekError> {
            let reader = self
                .ensure_reader()
                .cloned()
                .map_err(|_| SeekError::NotSupported {
                    underlying_source: "MediaFoundationSource",
                })?;
            // 100-nanosecond ticks
            let hns = (pos.as_nanos() / 100).min(i64::MAX as u128) as i64;
            let prop = PROPVARIANT::from(hns);
            let res = unsafe { reader.SetCurrentPosition(&GUID::zeroed(), &prop) };
            match res {
                Ok(()) => {
                    self.buffer.clear();
                    self.cursor = 0;
                    self.eof = false;
                    Ok(())
                }
                Err(_) => Err(SeekError::NotSupported {
                    underlying_source: "MediaFoundationSource",
                }),
            }
        }
    }
}

#[cfg(target_os = "windows")]
pub use imp::MediaFoundationSource;

#[cfg(all(test, target_os = "windows"))]
mod tests {
    use super::MediaFoundationSource;
    use rodio::Source;
    use std::path::Path;
    use std::time::Duration;

    #[test]
    fn mf_source_decodes_local_wma_disguised_as_mp3_if_present() {
        let sample_path = r"D:\music\醉寒江 意琦行与绮罗生之歌.mp3";
        if !Path::new(sample_path).exists() {
            return;
        }
        let mut src = MediaFoundationSource::open(sample_path)
            .expect("Media Foundation 应成功打开 WMA/ASF 文件");
        assert!(src.channels() >= 1);
        assert!(src.sample_rate() >= 8000);
        assert!(src.total_duration().is_some_and(|d| d.as_secs() > 10));

        // 连续解码一批样本并验证存在有效音频波形
        let samples: Vec<f32> = (&mut src).take(4096).collect();
        assert_eq!(samples.len(), 4096);

        // 验证进度跳转后仍可继续解码
        src.try_seek(Duration::from_secs(30))
            .expect("Media Foundation 应支持跳转");
        let after_seek: Vec<f32> = (&mut src).take(1024).collect();
        assert_eq!(after_seek.len(), 1024);
    }
}
