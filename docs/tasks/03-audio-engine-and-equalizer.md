# Step 03：多格式原生音频播放引擎与 10 段真旁通均衡器

> **目标**：基于 `rodio = "=0.20.1"`（启用 `symphonia-all`）实现支持 `mp3 / flac / wav / m4a / ogg` 五种格式解码、精确跳转（Seek）、毫秒级进度读取、`play_token` 防异步切歌竞态的原生音频引擎，并内建与原项目 Web Audio 拓扑完全等价的 **10 段标准倍频程 RBJ Biquad 真旁通均衡器**。  
> **提交信息**：`feat: 实现多格式原生音频播放引擎与10段真旁通均衡器`

---

## 1. 实现 `src/audio/eq.rs`（10 段 RBJ Biquad 滤波器与真旁通 `EqSource<S>`）

### 1.1 关键设计要求（1:1 复刻原版音频图）
- **10 段中心频率**：`[31.0, 62.0, 125.0, 250.0, 500.0, 1000.0, 2000.0, 4000.0, 8000.0, 16000.0]` Hz；
- **滤波器类型**：
  - 第 0 段（31 Hz）：二阶低架滤波器（`LowShelf`，坡度 `S = 1.0`）；
  - 第 1~8 段（62 Hz ~ 8 kHz）：二阶峰值滤波器（`PeakingEQ`，带宽品质因数 $Q = \sqrt{2} \approx 1.41421356$，与原版 `f.Q.value = Math.SQRT2` 完全一致）；
  - 第 9 段（16 kHz）：二阶高架滤波器（`HighShelf`，坡度 `S = 1.0`）。
- **真旁通（True Bypass）**：
  - 当 `enabled == false` 时，采样点**直接原样返回**，完全跳过全部 10 级 IIR 滤波器（不仅零 CPU 损耗，而且彻底消除零增益 Peaking 滤波器的残余相位偏移，等价于原版 `dryGain=1 / wetGain=0`）。
- **实时无锁热更新**：UI 拖动推子时通过 `Arc<EqShared>` 更新参数并递增 `version: AtomicU64`，音频回调线程检测到版本号变化时就地重算滤波器系数（保留延迟线状态 `z1/z2` 不断流、无爆音）。

### 1.2 完整可编译参考实现（`src/audio/eq.rs`）

```rust
use crate::utils::equalizer::{clamp_gain, BAND_FREQUENCIES};
use rodio::source::SeekError;
use rodio::Source;
use std::f64::consts::{FRAC_1_SQRT_2, PI, SQRT_2};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, RwLock};
use std::time::Duration;

/// UI 线程与音频渲染线程共享的均衡器参数
pub struct EqShared {
    enabled: AtomicBool,
    gains: RwLock<[f64; 10]>,
    version: AtomicU64,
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
            gains: RwLock::new(gains.map(clamp_gain)),
            version: AtomicU64::new(1),
        }
    }

    pub fn update(&self, enabled: bool, gains: &[f64]) {
        self.enabled.store(enabled, Ordering::Release);
        if let Ok(mut guard) = self.gains.write() {
            for (i, slot) in guard.iter_mut().enumerate() {
                *slot = clamp_gain(gains.get(i).copied().unwrap_or(0.0));
            }
        }
        self.version.fetch_add(1, Ordering::AcqRel);
    }

    pub fn is_enabled(&self) -> bool {
        self.enabled.load(Ordering::Acquire)
    }

    pub fn version(&self) -> u64 {
        self.version.load(Ordering::Acquire)
    }

    pub fn gains_snapshot(&self) -> [f64; 10] {
        self.gains.read().map(|g| *g).unwrap_or([0.0; 10])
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
        // 奈奎斯特安全护栏（低采样率音频如 22050Hz 下跳过超限频段）
        if sample_rate <= 0.0 || freq >= sample_rate * 0.49 || db_gain.abs() < 1e-4 {
            return Self::default();
        }
        let a = 10.0_f64.powf(db_gain / 40.0);
        let w0 = 2.0 * PI * freq / sample_rate;
        let cos_w0 = w0.cos();
        let sin_w0 = w0.sin();

        let (b0, b1, b2, a0, a1, a2) = if band_idx == 0 {
            // LowShelf (S = 1 => Q = 1/sqrt(2))
            let alpha = sin_w0 / 2.0 * ((a + 1.0 / a) * (1.0 - 1.0) + 2.0).sqrt().max(FRAC_1_SQRT_2);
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

/// 包装任意 rodio f32 Source 的 10 段均衡器音频源（完美透传 try_seek 与时长）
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
    /// 每个声道独立持有 10 段滤波器延迟线状态（最多支持 8 声道环绕声）
    states: Vec<[BiquadState; 10]>,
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
        };
        me.sync_if_needed();
        me
    }

    fn sync_if_needed(&mut self) {
        let sr = self.inner.sample_rate();
        let ch = self.inner.channels().max(1) as usize;
        let ver = self.shared.version();
        if ver == self.applied_version && sr == self.sample_rate && ch == self.channels {
            return;
        }
        if ch != self.channels {
            self.channels = ch;
            self.states = vec![[BiquadState::default(); 10]; ch];
            self.channel_cursor = 0;
        }
        self.sample_rate = sr;
        self.applied_version = ver;
        let gains = self.shared.gains_snapshot();
        for (i, &freq) in BAND_FREQUENCIES.iter().enumerate() {
            self.coeffs[i] = BiquadCoeffs::design(i, freq as f64, sr as f64, gains[i]);
        }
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
        let ch_idx = self.channel_cursor;
        self.channel_cursor = (self.channel_cursor + 1) % self.channels.max(1);

        // 在每帧第 0 声道检查参数更新
        if ch_idx == 0 {
            self.sync_if_needed();
        }

        // 真旁通：直接输出原始干声样本，无任何相位与算力开销
        if !self.shared.is_enabled() {
            return Some(sample);
        }

        let mut acc = sample as f64;
        if let Some(bands) = self.states.get_mut(ch_idx) {
            for (band_idx, state) in bands.iter_mut().enumerate() {
                acc = state.process(acc, &self.coeffs[band_idx]);
            }
        }
        // 软限幅保护，避免 +12dB 叠加削波爆音
        Some((acc as f32).clamp(-1.0, 1.0))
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
        // Seek 后清空 IIR 历史状态与声道游标，防止瞬态冲击杂音
        self.channel_cursor = 0;
        for ch in &mut self.states {
            for b in ch.iter_mut() {
                b.reset();
            }
        }
        res
    }
}
```

---

## 2. 实现 `src/audio/mod.rs`（`AudioEngine` 播放控制与异常自愈）

### 2.1 核心职责
1. **惰性建立输出流**：保存 `Option<(OutputStream, OutputStreamHandle)>` 与当前 `Option<Sink>`；注意 `OutputStream` 不可 `Send`，但 `AudioEngine` 只驻留在主线程 `AppState` 中直接调用，无需跨线程搬运 `OutputStream`！（若用户机器暂时未插耳机/无音频设备，静默降级返回 `Err`，绝不 `unwrap` 崩溃；下次点播放自动重试打开默认输出设备）。
2. **加载与播放 `load_and_play(path: &str, start_pos: f64, volume: f32) -> Result<Option<u64>, String>`**：
   - 先停掉并丢弃旧 `Sink`（彻底取消上一首播放，天然无残留声音）；
   - `File::open(path)` → `BufReader::new(file)` → `rodio::Decoder::new(reader)` → `.convert_samples::<f32>()` → 包装 `EqSource::new(decoder, eq_shared.clone())`；
   - 提取 `total_duration().map(|d| d.as_secs())` 供未扫出时长的曲目回填；
   - 若 `start_pos > 0.0`（如启动恢复续播 `needs_resume` 或重命名当前播放文件无缝续播），在 `sink.append(source)` 后立即调用 `let _ = sink.try_seek(Duration::from_secs_f64(start_pos));`；
   - 设置 `sink.set_volume(volume.clamp(0.0, 1.0))` 并 `sink.play()`。
3. **进度查询与播完检测**：
   - `current_position(&self) -> Option<f64>`：当 `Sink` 存在且未结束时返回 `Some(sink.get_pos().as_secs_f64())`；
   - `is_finished(&self) -> bool`：当存在活动曲目且 `sink.empty()` 为真时表示自然播放完毕，驱动上层状态机自动执行 `next()`！
4. **`seek(&self, seconds: f64)`**：调用 `sink.try_seek(Duration::from_secs_f64(seconds.max(0.0)))`。

---

## 3. 本步单元测试要求

在 `src/audio/eq.rs` 中编写纯算法单测（无需声卡硬件即可在沙箱/CI 跑通）：
- `bypass_leaves_samples_bit_identical`：构造正弦波测试源，`enabled = false` 时输出 `f32` 序列与输入逐位相等；
- `flat_0db_gains_preserve_signal_amplitude`：`enabled = true` 且 10 段全 `0.0 dB` 时输出与输入误差 `< 1e-6`；
- `positive_boost_increases_target_band_energy`：`1000 Hz` 正弦波在 `band[5] = +12.0 dB` 时幅度显著增大、`-12.0 dB` 时显著衰减；
- `seek_resets_filter_states_cleanly`。

跑通 `cargo fmt --check`、`cargo clippy -- -D warnings`、`cargo test` 后立即提交 Commit。
