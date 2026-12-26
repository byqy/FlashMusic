use crate::utils::equalizer::{clamp_gain, BAND_FREQUENCIES};
use rodio::source::SeekError;
use rodio::Source;
use std::f64::consts::{PI, SQRT_2};
use std::sync::atomic::{AtomicBool, AtomicI16, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Duration;

fn gain_to_tenths_db(g: f64) -> i16 {
    (clamp_gain(g) * 10.0).round().clamp(-120.0, 120.0) as i16
}

fn tenths_db_to_gain(v: i16) -> f64 {
    clamp_gain(v as f64 / 10.0)
}

/// UI 线程与音频渲染线程共享的均衡器参数（全无锁原子操作，避免 WASAPI 回调线程优先级反转）
pub struct EqShared {
    enabled: AtomicBool,
    gains_tenths: [AtomicI16; 10],
    version: AtomicU64,
    /// 音频线程拉取帧计数（用于检测 WASAPI 输出线程无声卡死并触发自动重建）
    frames_pulled: AtomicU64,
}

impl Default for EqShared {
    fn default() -> Self {
        Self::new(false, [0.0; 10])
    }
}

impl EqShared {
    pub fn new(enabled: bool, gains: [f64; 10]) -> Self {
        Self {
            enabled: AtomicBool::new(enabled),
            gains_tenths: std::array::from_fn(|i| AtomicI16::new(gain_to_tenths_db(gains[i]))),
            version: AtomicU64::new(1),
            frames_pulled: AtomicU64::new(0),
        }
    }

    pub fn update(&self, enabled: bool, gains: &[f64]) {
        for (i, slot) in self.gains_tenths.iter().enumerate() {
            let v = gain_to_tenths_db(gains.get(i).copied().unwrap_or(0.0));
            slot.store(v, Ordering::Relaxed);
        }
        self.enabled.store(enabled, Ordering::Relaxed);
        self.version.fetch_add(1, Ordering::Release);
    }

    pub fn is_enabled(&self) -> bool {
        self.enabled.load(Ordering::Acquire)
    }

    pub fn version(&self) -> u64 {
        self.version.load(Ordering::Acquire)
    }

    pub fn gains_snapshot(&self) -> [f64; 10] {
        std::array::from_fn(|i| tenths_db_to_gain(self.gains_tenths[i].load(Ordering::Relaxed)))
    }

    #[inline]
    pub fn record_frames_pulled(&self, count: u64) {
        self.frames_pulled.fetch_add(count, Ordering::Relaxed);
    }

    pub fn frames_pulled(&self) -> u64 {
        self.frames_pulled.load(Ordering::Relaxed)
    }
}

/// 归一化二阶 IIR Biquad 系数（Direct Form II Transposed）
#[derive(Clone, Copy)]
struct BiquadCoeffs {
    b0: f64,
    b1: f64,
    b2: f64,
    a1: f64,
    a2: f64,
}

impl Default for BiquadCoeffs {
    fn default() -> Self {
        Self {
            b0: 1.0,
            b1: 0.0,
            b2: 0.0,
            a1: 0.0,
            a2: 0.0,
        }
    }
}

impl BiquadCoeffs {
    /// Robert Bristow-Johnson Audio EQ Cookbook 标准公式
    fn design(band_idx: usize, freq: f64, sample_rate: f64, db_gain: f64) -> Self {
        if sample_rate <= 0.0 || freq >= sample_rate * 0.49 || db_gain.abs() < 1e-4 {
            return Self::default();
        }
        let a = 10.0_f64.powf(db_gain / 40.0);
        let w0 = 2.0 * PI * freq / sample_rate;
        let cos_w0 = w0.cos();
        let sin_w0 = w0.sin();

        let (b0, b1, b2, a0, a1, a2) = if band_idx == 0 {
            // LowShelf (S = 1)
            let alpha = sin_w0 / 2.0 * SQRT_2;
            let two_sqrt_a_alpha = 2.0 * a.sqrt() * alpha;
            (
                a * ((a + 1.0) - (a - 1.0) * cos_w0 + two_sqrt_a_alpha),
                2.0 * a * ((a - 1.0) - (a + 1.0) * cos_w0),
                a * ((a + 1.0) - (a - 1.0) * cos_w0 - two_sqrt_a_alpha),
                (a + 1.0) + (a - 1.0) * cos_w0 + two_sqrt_a_alpha,
                -2.0 * ((a - 1.0) + (a + 1.0) * cos_w0),
                (a + 1.0) + (a - 1.0) * cos_w0 - two_sqrt_a_alpha,
            )
        } else if band_idx == BAND_FREQUENCIES.len() - 1 {
            // HighShelf (S = 1)
            let alpha = sin_w0 / 2.0 * SQRT_2;
            let two_sqrt_a_alpha = 2.0 * a.sqrt() * alpha;
            (
                a * ((a + 1.0) + (a - 1.0) * cos_w0 + two_sqrt_a_alpha),
                -2.0 * a * ((a - 1.0) + (a + 1.0) * cos_w0),
                a * ((a + 1.0) + (a - 1.0) * cos_w0 - two_sqrt_a_alpha),
                (a + 1.0) - (a - 1.0) * cos_w0 + two_sqrt_a_alpha,
                2.0 * ((a - 1.0) - (a + 1.0) * cos_w0),
                (a + 1.0) - (a - 1.0) * cos_w0 - two_sqrt_a_alpha,
            )
        } else {
            // PeakingEQ (Q = sqrt(2))
            let alpha = sin_w0 / (2.0 * SQRT_2);
            (
                1.0 + alpha * a,
                -2.0 * cos_w0,
                1.0 - alpha * a,
                1.0 + alpha / a,
                -2.0 * cos_w0,
                1.0 - alpha / a,
            )
        };

        Self {
            b0: b0 / a0,
            b1: b1 / a0,
            b2: b2 / a0,
            a1: a1 / a0,
            a2: a2 / a0,
        }
    }
}

#[derive(Clone, Copy, Default)]
struct BiquadState {
    z1: f64,
    z2: f64,
}

impl BiquadState {
    #[inline]
    fn process(&mut self, x: f64, c: &BiquadCoeffs) -> f64 {
        let y = c.b0 * x + self.z1;
        self.z1 = c.b1 * x - c.a1 * y + self.z2;
        self.z2 = c.b2 * x - c.a2 * y;
        y
    }

    fn reset(&mut self) {
        self.z1 = 0.0;
        self.z2 = 0.0;
    }
}

/// 包装任意 rodio f32 Source 的 10 段均衡器音频源（透传 try_seek 与时长）
pub struct EqSource<S>
where
    S: Source<Item = f32>,
{
    inner: S,
    shared: Arc<EqShared>,
    applied_version: u64,
    sample_rate: u32,
    channels: usize,
    channel_cursor: usize,
    coeffs: [BiquadCoeffs; 10],
    states: Vec<[BiquadState; 10]>,
    enabled: bool,
    active_bands: [usize; 10],
    active_len: usize,
    pending_frames: u64,
}

impl<S> EqSource<S>
where
    S: Source<Item = f32>,
{
    pub fn new(inner: S, shared: Arc<EqShared>) -> Self {
        let sr = inner.sample_rate();
        let ch = inner.channels().max(1) as usize;
        let mut me = Self {
            inner,
            shared,
            applied_version: 0,
            sample_rate: sr,
            channels: ch,
            channel_cursor: 0,
            coeffs: [BiquadCoeffs::default(); 10],
            states: vec![[BiquadState::default(); 10]; ch],
            enabled: false,
            active_bands: [0; 10],
            active_len: 0,
            pending_frames: 0,
        };
        me.sync_if_needed();
        me
    }

    fn sync_if_needed(&mut self) {
        let sr = self.inner.sample_rate();
        let ch = self.inner.channels().max(1) as usize;
        let ver = self.shared.version();
        let en = self.shared.is_enabled();
        if ver == self.applied_version
            && sr == self.sample_rate
            && ch == self.channels
            && en == self.enabled
        {
            return;
        }
        let reset_states = ch != self.channels || sr != self.sample_rate || (!self.enabled && en);
        if ch != self.channels {
            self.channels = ch;
            self.states = vec![[BiquadState::default(); 10]; ch];
        } else if reset_states {
            for ch_states in &mut self.states {
                for st in ch_states.iter_mut() {
                    st.reset();
                }
            }
        }
        self.sample_rate = sr;
        self.applied_version = ver;
        self.enabled = en;
        let gains = self.shared.gains_snapshot();
        let mut active_len = 0usize;
        for (i, &freq) in BAND_FREQUENCIES.iter().enumerate() {
            self.coeffs[i] = BiquadCoeffs::design(i, freq as f64, sr as f64, gains[i]);
            if gains[i].abs() >= 1e-4 && (freq as f64) < sr as f64 * 0.49 {
                self.active_bands[active_len] = i;
                active_len += 1;
            } else {
                // 频段回到 0 dB 或超出奈奎斯特频率时清空延迟状态，避免再次启用产生爆音
                for ch_states in &mut self.states {
                    ch_states[i].reset();
                }
            }
        }
        self.active_len = active_len;
    }
}

impl<S> Iterator for EqSource<S>
where
    S: Source<Item = f32>,
{
    type Item = f32;

    #[inline]
    fn next(&mut self) -> Option<Self::Item> {
        let sample = self.inner.next()?;
        if self.channel_cursor == 0 {
            let cur_ch = self.inner.channels().max(1) as usize;
            if self.pending_frames == 0 || cur_ch != self.channels {
                self.sync_if_needed();
            }
            self.pending_frames += 1;
            if self.pending_frames >= 256 {
                self.shared.record_frames_pulled(self.pending_frames);
                self.pending_frames = 0;
            }
        }
        let ch_idx = self.channel_cursor;
        let next_ch = ch_idx + 1;
        self.channel_cursor = if next_ch >= self.channels { 0 } else { next_ch };

        // 真旁通或全 0 dB：直接输出原始干声样本，无任何相位与算力开销
        if !self.enabled || self.active_len == 0 {
            return Some(sample);
        }

        let mut acc = if sample.is_finite() {
            sample as f64
        } else {
            0.0
        };
        if let Some(bands) = self.states.get_mut(ch_idx) {
            for &band_idx in &self.active_bands[..self.active_len] {
                acc = bands[band_idx].process(acc, &self.coeffs[band_idx]);
            }
        }
        let out = if acc.is_finite() {
            (acc as f32).clamp(-1.0, 1.0)
        } else {
            0.0
        };
        Some(out)
    }
}

impl<S> Source for EqSource<S>
where
    S: Source<Item = f32>,
{
    fn current_frame_len(&self) -> Option<usize> {
        self.inner.current_frame_len()
    }

    fn channels(&self) -> u16 {
        self.inner.channels()
    }

    fn sample_rate(&self) -> u32 {
        self.inner.sample_rate()
    }

    fn total_duration(&self) -> Option<Duration> {
        self.inner.total_duration()
    }

    fn try_seek(&mut self, pos: Duration) -> Result<(), SeekError> {
        let res = self.inner.try_seek(pos);
        self.channel_cursor = 0;
        self.pending_frames = 0;
        for ch in &mut self.states {
            for b in ch.iter_mut() {
                b.reset();
            }
        }
        res
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct SineSource {
        freq: f64,
        sample_rate: u32,
        total: usize,
        pos: usize,
    }

    impl Iterator for SineSource {
        type Item = f32;
        fn next(&mut self) -> Option<f32> {
            if self.pos >= self.total {
                return None;
            }
            let t = self.pos as f64 / self.sample_rate as f64;
            self.pos += 1;
            Some((0.25 * (2.0 * PI * self.freq * t).sin()) as f32)
        }
    }

    impl Source for SineSource {
        fn current_frame_len(&self) -> Option<usize> {
            None
        }
        fn channels(&self) -> u16 {
            1
        }
        fn sample_rate(&self) -> u32 {
            self.sample_rate
        }
        fn total_duration(&self) -> Option<Duration> {
            Some(Duration::from_secs_f64(
                self.total as f64 / self.sample_rate as f64,
            ))
        }
        fn try_seek(&mut self, pos: Duration) -> Result<(), SeekError> {
            self.pos = (pos.as_secs_f64() * self.sample_rate as f64) as usize;
            Ok(())
        }
    }

    fn rms(samples: &[f32]) -> f64 {
        let sum: f64 = samples.iter().map(|&s| (s as f64) * (s as f64)).sum();
        (sum / samples.len().max(1) as f64).sqrt()
    }

    #[test]
    fn bypass_leaves_samples_bit_identical() {
        let shared = Arc::new(EqShared::new(false, [12.0; 10]));
        let raw: Vec<f32> = SineSource {
            freq: 1000.0,
            sample_rate: 44100,
            total: 512,
            pos: 0,
        }
        .collect();
        let processed: Vec<f32> = EqSource::new(
            SineSource {
                freq: 1000.0,
                sample_rate: 44100,
                total: 512,
                pos: 0,
            },
            shared,
        )
        .collect();
        assert_eq!(raw, processed);
    }

    #[test]
    fn flat_0db_gains_preserve_signal_amplitude() {
        let shared = Arc::new(EqShared::new(true, [0.0; 10]));
        let raw: Vec<f32> = SineSource {
            freq: 1000.0,
            sample_rate: 44100,
            total: 512,
            pos: 0,
        }
        .collect();
        let processed: Vec<f32> = EqSource::new(
            SineSource {
                freq: 1000.0,
                sample_rate: 44100,
                total: 512,
                pos: 0,
            },
            shared,
        )
        .collect();
        for (a, b) in raw.iter().zip(processed.iter()) {
            assert!((a - b).abs() < 1e-6);
        }
    }

    #[test]
    fn positive_boost_increases_target_band_energy() {
        let mut boost = [0.0; 10];
        boost[5] = 12.0; // 1000 Hz
        let mut cut = [0.0; 10];
        cut[5] = -12.0;

        let base_rms = rms(&SineSource {
            freq: 1000.0,
            sample_rate: 44100,
            total: 4096,
            pos: 0,
        }
        .collect::<Vec<_>>()[2048..]);
        let boost_rms = rms(&EqSource::new(
            SineSource {
                freq: 1000.0,
                sample_rate: 44100,
                total: 4096,
                pos: 0,
            },
            Arc::new(EqShared::new(true, boost)),
        )
        .collect::<Vec<_>>()[2048..]);
        let cut_rms = rms(&EqSource::new(
            SineSource {
                freq: 1000.0,
                sample_rate: 44100,
                total: 4096,
                pos: 0,
            },
            Arc::new(EqShared::new(true, cut)),
        )
        .collect::<Vec<_>>()[2048..]);

        assert!(boost_rms > base_rms * 2.5);
        assert!(cut_rms < base_rms * 0.4);
    }

    #[test]
    fn seek_resets_filter_states_cleanly() {
        let shared = Arc::new(EqShared::new(true, [6.0; 10]));
        let mut src = EqSource::new(
            SineSource {
                freq: 1000.0,
                sample_rate: 44100,
                total: 44100,
                pos: 0,
            },
            shared,
        );
        for _ in 0..100 {
            let _ = src.next();
        }
        assert!(src.try_seek(Duration::from_millis(500)).is_ok());
        assert_eq!(src.channel_cursor, 0);
        assert_eq!(src.states[0][0].z1, 0.0);
        assert_eq!(src.states[0][0].z2, 0.0);
    }

    #[test]
    fn channel_count_change_keeps_cursor_aligned() {
        struct SwitchingChannelSource {
            pos: usize,
            channels: u16,
        }
        impl Iterator for SwitchingChannelSource {
            type Item = f32;
            fn next(&mut self) -> Option<f32> {
                if self.pos == 2 {
                    self.channels = 2;
                }
                self.pos += 1;
                Some(0.1)
            }
        }
        impl Source for SwitchingChannelSource {
            fn current_frame_len(&self) -> Option<usize> {
                None
            }
            fn channels(&self) -> u16 {
                self.channels
            }
            fn sample_rate(&self) -> u32 {
                44100
            }
            fn total_duration(&self) -> Option<Duration> {
                None
            }
        }

        let shared = Arc::new(EqShared::new(false, [0.0; 10]));
        let mut src = EqSource::new(
            SwitchingChannelSource {
                pos: 0,
                channels: 1,
            },
            shared,
        );
        // 第 1、2 个单声道样本正常推进
        let _ = src.next();
        assert_eq!(src.channel_cursor, 0);
        let _ = src.next();
        assert_eq!(src.channel_cursor, 0);
        // 第 3 个样本前声道数切为 2：先同步为 2 声道再按 ch=0 消费并把游标推进到 1
        let _ = src.next();
        assert_eq!(src.channels, 2);
        assert_eq!(src.channel_cursor, 1);
        // 第 4 个样本按 ch=1 消费后回卷到 0
        let _ = src.next();
        assert_eq!(src.channel_cursor, 0);
    }
}
