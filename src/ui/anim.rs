//! 五态面板轨道、搜索框与边缘把手缓动动画及拖拽边缘自动滚动计算

use std::time::Instant;

use crate::state::SideContent;

/// 面板标识（用于悬停显示对应面板边缘的梯形把手）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PanelKind {
    Playlists,
    Songs,
    Lyrics,
}

/// 边缘把手槽位标识（用于区分把手自身悬停高亮）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HandleSlot {
    PlaylistsRight,
    SongsLeft,
    SongsRight,
    LyricsLeft,
}

impl HandleSlot {
    const fn index(self) -> usize {
        match self {
            HandleSlot::PlaylistsRight => 0,
            HandleSlot::SongsLeft => 1,
            HandleSlot::SongsRight => 2,
            HandleSlot::LyricsLeft => 3,
        }
    }
}

/// 四处边缘梯形把手 1.5 秒平滑淡入淡出插值器
#[derive(Debug, Clone, Copy)]
pub struct HandleFadeAnim {
    pub(super) opacities: [f32; 4],
    pub(super) targets: [f32; 4],
    pub(super) last_tick: Option<Instant>,
}

impl HandleFadeAnim {
    const FADE_DURATION_SECS: f32 = 1.5;

    pub(super) fn new() -> Self {
        Self {
            opacities: [0.0; 4],
            targets: [0.0; 4],
            last_tick: None,
        }
    }

    pub(super) fn sync_targets(
        &mut self,
        hovered_panel: Option<PanelKind>,
        hovered_handle: Option<HandleSlot>,
    ) {
        let next = [
            if hovered_panel == Some(PanelKind::Playlists)
                || hovered_handle == Some(HandleSlot::PlaylistsRight)
            {
                1.0
            } else {
                0.0
            },
            if hovered_panel == Some(PanelKind::Songs)
                || hovered_handle == Some(HandleSlot::SongsLeft)
            {
                1.0
            } else {
                0.0
            },
            if hovered_panel == Some(PanelKind::Songs)
                || hovered_handle == Some(HandleSlot::SongsRight)
            {
                1.0
            } else {
                0.0
            },
            if hovered_panel == Some(PanelKind::Lyrics)
                || hovered_handle == Some(HandleSlot::LyricsLeft)
            {
                1.0
            } else {
                0.0
            },
        ];
        if next != self.targets {
            self.targets = next;
            if self.last_tick.is_none() {
                self.last_tick = Some(Instant::now());
            }
        }
    }

    pub(super) fn tick(&mut self, now: Instant) {
        let dt = self
            .last_tick
            .map(|prev| now.saturating_duration_since(prev).as_secs_f32())
            .unwrap_or(0.016)
            .clamp(0.0, 0.1);
        let step = dt / Self::FADE_DURATION_SECS;
        let mut active = false;
        for i in 0..4 {
            let diff = self.targets[i] - self.opacities[i];
            if diff.abs() <= step {
                self.opacities[i] = self.targets[i];
            } else {
                self.opacities[i] = (self.opacities[i] + diff.signum() * step).clamp(0.0, 1.0);
                active = true;
            }
        }
        self.last_tick = if active { Some(now) } else { None };
    }

    pub(super) fn is_animating(&self) -> bool {
        (0..4).any(|i| (self.targets[i] - self.opacities[i]).abs() > 0.001)
    }

    pub(super) fn opacity(&self, slot: HandleSlot) -> f32 {
        let t = self.opacities[slot.index()].clamp(0.0, 1.0);
        // 平滑 S 曲线（smoothstep）让 1.5s 淡入淡出更柔和自然
        t * t * (3.0 - 2.0 * t)
    }
}

/// 三面板宽度 280ms 缓动插值器
#[derive(Debug, Clone, Copy)]
pub(super) struct PanelWidthAnim {
    pub(super) from: [f32; 3],
    pub(super) target: [f32; 3],
    pub(super) current: [f32; 3],
    pub(super) started_at: Option<Instant>,
}

impl PanelWidthAnim {
    const DURATION_SECS: f32 = 0.28;

    pub(super) fn new(initial: [f32; 3]) -> Self {
        Self {
            from: initial,
            target: initial,
            current: initial,
            started_at: None,
        }
    }

    pub(super) fn set_target(&mut self, next_target: [f32; 3], animate: bool) {
        if !animate {
            self.from = next_target;
            self.target = next_target;
            self.current = next_target;
            self.started_at = None;
            return;
        }
        let changed = (0..3).any(|i| (self.target[i] - next_target[i]).abs() > 0.5);
        if changed {
            self.from = self.current;
            self.target = next_target;
            self.started_at = Some(Instant::now());
        }
    }

    pub(super) fn is_animating(&self) -> bool {
        self.started_at.is_some()
    }

    pub(super) fn tick(&mut self, now: Instant, total_w: f32) {
        let Some(start) = self.started_at else {
            return;
        };
        let t = (now.saturating_duration_since(start).as_secs_f32() / Self::DURATION_SECS)
            .clamp(0.0, 1.0);
        // cubic-bezier(0.22, 0.61, 0.36, 1) 近似 easeOutCubic
        let eased = 1.0 - (1.0 - t).powi(3);
        let w0 = self.from[0] + (self.target[0] - self.from[0]) * eased;
        let w1 = self.from[1] + (self.target[1] - self.from[1]) * eased;
        let w2 = (total_w - w0 - w1).max(0.0);
        self.current = [w0, w1, w2];
        if t >= 1.0 {
            self.current = self.target;
            self.started_at = None;
        }
    }
}

/// 搜索框 180ms 宽度插值器
#[derive(Debug, Clone, Copy)]
pub(super) struct SearchWidthAnim {
    pub(super) from: f32,
    pub(super) target: f32,
    pub(super) current: f32,
    pub(super) started_at: Option<Instant>,
}

impl SearchWidthAnim {
    const DURATION_SECS: f32 = 0.18;

    pub(super) fn new(initial: f32) -> Self {
        Self {
            from: initial,
            target: initial,
            current: initial,
            started_at: None,
        }
    }

    pub(super) fn set_target(&mut self, next_target: f32, animate: bool) {
        if !animate {
            self.from = next_target;
            self.target = next_target;
            self.current = next_target;
            self.started_at = None;
            return;
        }
        if (self.target - next_target).abs() > 0.5 {
            self.from = self.current;
            self.target = next_target;
            self.started_at = Some(Instant::now());
        }
    }

    pub(super) fn is_animating(&self) -> bool {
        self.started_at.is_some()
    }

    pub(super) fn tick(&mut self, now: Instant) {
        let Some(start) = self.started_at else {
            return;
        };
        let t = (now.saturating_duration_since(start).as_secs_f32() / Self::DURATION_SECS)
            .clamp(0.0, 1.0);
        let eased = 1.0 - (1.0 - t).powi(3);
        self.current = self.from + (self.target - self.from) * eased;
        if t >= 1.0 {
            self.current = self.target;
            self.started_at = None;
        }
    }
}

/// 计算 5 态面板布局下 `[歌单, 歌曲, 歌词]` 的精确目标宽度（之和恒等于 total_w）
pub fn compute_panel_targets(
    main_is_lyrics: bool,
    side_content: SideContent,
    total_w: f32,
) -> [f32; 3] {
    let total = total_w.max(0.0);
    let side_w = 250.0_f32.min(total);
    let w_playlists = if side_content == SideContent::Playlists {
        side_w
    } else {
        0.0
    };
    let w_songs = if !main_is_lyrics {
        (total - w_playlists).max(0.0)
    } else if side_content == SideContent::Songs {
        side_w
    } else {
        0.0
    };
    let w_lyrics = if !main_is_lyrics {
        0.0
    } else {
        (total - w_playlists - w_songs).max(0.0)
    };
    [w_playlists, w_songs, w_lyrics]
}

/// 拖拽排序边缘自动滚动每帧位移（16ms 步长）：
/// 指针进入列表顶部/底部 56px 热区或拖出列表上下方时按深入程度线性加速滚动
pub(super) fn drag_autoscroll_delta(pointer_y: f32, list_top: f32, list_bottom: f32) -> f32 {
    const EDGE_ZONE: f32 = 56.0;
    if pointer_y < list_top + EDGE_ZONE {
        let intensity = ((list_top + EDGE_ZONE - pointer_y) / EDGE_ZONE).clamp(0.0, 2.0);
        -(4.0 + intensity * 12.0)
    } else if pointer_y > list_bottom - EDGE_ZONE {
        let intensity = ((pointer_y - (list_bottom - EDGE_ZONE)) / EDGE_ZONE).clamp(0.0, 2.0);
        4.0 + intensity * 12.0
    } else {
        0.0
    }
}
