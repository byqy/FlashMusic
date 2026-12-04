pub mod eq;

use eq::{EqShared, EqSource};
use rodio::{Decoder, OutputStream, OutputStreamHandle, Sink, Source};
use std::fs::File;
use std::io::BufReader;
use std::sync::Arc;
use std::time::Duration;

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
        let decoder =
            Decoder::new(BufReader::new(file)).map_err(|e| format!("解码音频失败: {e}"))?;
        let duration_secs = decoder.total_duration().map(|d| d.as_secs());
        let eq_source = EqSource::new(decoder.convert_samples::<f32>(), self.eq_shared.clone());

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
        self.loaded_path = None;
    }

    pub fn seek(&self, seconds: f64) {
        if let Some(sink) = &self.sink {
            let _ = sink.try_seek(Duration::from_secs_f64(seconds.max(0.0)));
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
