//! 每个驱动实例只允许一个播放线程写入。面板关闭时也保留最近一轮的间隔和累计漏拍。
use crate::audio::Audio;
use std::sync::atomic::{
    fence, AtomicBool, AtomicI64, AtomicU64,
    Ordering::{AcqRel, Acquire, Relaxed, Release},
};

pub const WINDOW: usize = 1024;

#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub enum TimerMode {
    #[default]
    Pending,
    HighResolution,
    Sleep,
}

// 相位差只对应本次使用的参考源，换服务器后不能显示上一台的读数。
#[derive(Clone, Copy, Default)]
pub struct Adjustment {
    pub source: Option<u64>,
    pub phase_ns: i64,
    pub rate_ppb: i64,
}

#[derive(Default)]
pub struct Snapshot {
    pub blocks: u64,
    pub frames: u64,
    pub lost_ns: u64,
    pub last_miss_ns: Option<u64>,
    pub run: Option<Audio>,
    pub run_blocks: u64,
    pub stable_ns: u64,
    pub updated_ns: u64,
    pub intervals: usize,
    pub interval_ns: [u64; 2],
    pub jitter_ns: [u64; 2],
    pub peak_ns: Option<u64>,
    pub adjustment: Option<Adjustment>,
    pub timer: TimerMode,
    pub mmcss: bool,
}

struct Ring([AtomicU64; WINDOW]);

impl Default for Ring {
    fn default() -> Self {
        Self(std::array::from_fn(|_| AtomicU64::new(0)))
    }
}

// 与采样位置相同，使用奇偶版本号读取一致的快照。写端不等面板、不分配、不排序。
#[derive(Default)]
pub struct Diagnostics {
    sequence: AtomicU64,
    blocks: AtomicU64,
    frames: AtomicU64,
    lost_ns: AtomicU64,
    last_miss: AtomicU64,
    hz: AtomicU64,
    smp: AtomicU64,
    run_blocks: AtomicU64,
    stable_since: AtomicU64,
    updated: AtomicU64,
    count: AtomicU64,
    ring: Ring,
    peak: AtomicU64,
    source: AtomicU64,
    phase: AtomicI64,
    rate: AtomicI64,
    timer: AtomicU64,
    mmcss: AtomicBool,
}

impl Diagnostics {
    // 保留整个实例的漏拍记录。每轮重新从第一个时间戳计起，跨启停的间隔不入样。
    pub fn begin(&self, audio: Audio, now: u64, mmcss: bool, timer: TimerMode) {
        self.sequence.fetch_add(1, AcqRel);
        self.hz.store(audio.hz as u64, Relaxed);
        self.smp.store(audio.smp as u64, Relaxed);
        self.run_blocks.store(0, Relaxed);
        self.stable_since.store(now, Relaxed);
        self.updated.store(now, Relaxed);
        self.count.store(0, Relaxed);
        self.peak.store(0, Relaxed);
        self.source.store(u64::MAX, Relaxed);
        self.phase.store(0, Relaxed);
        self.rate.store(0, Relaxed);
        self.timer.store(timer as u64, Relaxed);
        self.mmcss.store(mmcss, Relaxed);
        self.sequence.fetch_add(1, Release);
    }

    pub fn record(
        &self,
        audio: Audio,
        now: u64,
        interval: Option<u64>,
        skipped: u64,
        adjustment: Adjustment,
        timer: TimerMode,
    ) {
        self.sequence.fetch_add(1, AcqRel);
        if let Some(ns) = interval {
            let n = self.count.load(Relaxed);
            self.ring.0[n as usize % WINDOW].store(ns, Relaxed);
            self.count.store(n + 1, Relaxed);
            let error = ns.abs_diff(audio.period_ns().round() as u64);
            if error > self.peak.load(Relaxed) {
                self.peak.store(error, Relaxed);
            }
        }
        if skipped > 0 {
            // 换档后每次漏拍的时长不同，不能把累计块数乘以当前周期。
            self.blocks.fetch_add(skipped, Relaxed);
            self.frames
                .fetch_add(skipped * u64::from(audio.smp), Relaxed);
            self.lost_ns
                .fetch_add((skipped as f64 * audio.period_ns()).round() as u64, Relaxed);
            self.last_miss.store(now, Relaxed);
            self.run_blocks.fetch_add(skipped, Relaxed);
            self.stable_since.store(now, Relaxed);
        }
        self.updated.store(now, Relaxed);
        self.source
            .store(adjustment.source.unwrap_or(u64::MAX), Relaxed);
        self.phase.store(adjustment.phase_ns, Relaxed);
        self.rate.store(adjustment.rate_ppb, Relaxed);
        self.timer.store(timer as u64, Relaxed);
        self.sequence.fetch_add(1, Release);
    }

    // 仅在面板线程执行。抢占导致写入中断时，保留上一帧，避免界面自旋等待。
    pub fn snapshot(&self) -> Option<Snapshot> {
        let mut values = [0; WINDOW];
        for _ in 0..4 {
            let before = self.sequence.load(Acquire);
            if before & 1 != 0 {
                continue;
            }
            let hz = self.hz.load(Relaxed) as u32;
            let smp = self.smp.load(Relaxed) as u32;
            let blocks = self.blocks.load(Relaxed);
            let updated_ns = self.updated.load(Relaxed);
            let source = self.source.load(Relaxed);
            let n = self.count.load(Relaxed).min(WINDOW as u64) as usize;
            let mut out = Snapshot {
                blocks,
                frames: self.frames.load(Relaxed),
                lost_ns: self.lost_ns.load(Relaxed),
                last_miss_ns: (blocks != 0).then(|| self.last_miss.load(Relaxed)),
                run: (hz != 0).then_some(Audio { hz, smp }),
                run_blocks: self.run_blocks.load(Relaxed),
                stable_ns: updated_ns.saturating_sub(self.stable_since.load(Relaxed)),
                updated_ns,
                intervals: n,
                peak_ns: (n > 0).then(|| self.peak.load(Relaxed)),
                timer: match self.timer.load(Relaxed) {
                    x if x == TimerMode::HighResolution as u64 => TimerMode::HighResolution,
                    x if x == TimerMode::Sleep as u64 => TimerMode::Sleep,
                    _ => TimerMode::Pending,
                },
                mmcss: self.mmcss.load(Relaxed),
                adjustment: (hz != 0 && source != u64::MAX).then(|| Adjustment {
                    source: Some(source),
                    phase_ns: self.phase.load(Relaxed),
                    rate_ppb: self.rate.load(Relaxed),
                }),
                ..Snapshot::default()
            };
            for (value, slot) in values[..n].iter_mut().zip(&self.ring.0) {
                *value = slot.load(Relaxed);
            }
            fence(Acquire);
            if before != self.sequence.load(Relaxed) {
                continue;
            }
            if let Some(audio) = out.run.filter(|_| n > 0) {
                let window = &mut values[..n];
                out.interval_ns = percentiles(window);
                let period = audio.period_ns().round() as u64;
                for ns in &mut *window {
                    *ns = ns.abs_diff(period);
                }
                out.jitter_ns = percentiles(window);
            }
            return Some(out);
        }
        None
    }
}

// 最近秩法，样本不足一百个也取实际测得的值。
fn percentiles(values: &mut [u64]) -> [u64; 2] {
    values.sort_unstable();
    [95, 99].map(|p| values[(values.len() * p).div_ceil(100) - 1])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn window_rolls_but_peak_and_misses_survive_until_restart() {
        let d = Diagnostics::default();
        let a = Audio::default();
        let period = a.period_ns().round() as u64;
        let start = 99_000;
        assert!(d.snapshot().unwrap().run.is_none());
        d.begin(a, start, true, TimerMode::Pending);
        let push = |now, ns, skip| {
            d.record(
                a,
                now,
                ns,
                skip,
                Adjustment::default(),
                TimerMode::HighResolution,
            );
        };
        push(start, None, 0);
        let s = d.snapshot().unwrap();
        assert_eq!(s.intervals, 0);
        assert_eq!(s.peak_ns, None);
        push(start + period * 3, Some(period * 3), 2);
        let s = d.snapshot().unwrap();
        assert_eq!(s.interval_ns, [period * 3; 2]);
        assert_eq!(s.jitter_ns, [period * 2; 2]);
        assert_eq!(s.stable_ns, 0);
        assert_eq!(s.last_miss_ns, Some(start + period * 3));
        // 刚好把异常样本挤出窗口。大多数间隔提前，验证抖动使用双向绝对值。
        for i in 1..=WINDOW as u64 {
            push(start + (3 + i) * period, Some(period - i), 0);
        }
        let s = d.snapshot().unwrap();
        assert_eq!(s.intervals, WINDOW);
        assert_eq!(s.interval_ns, [period - 52, period - 11]);
        assert_eq!(s.jitter_ns, [973, 1014]);
        assert_eq!(s.peak_ns, Some(period * 2));
        assert_eq!(s.run_blocks, 2);
        assert_eq!(s.stable_ns, WINDOW as u64 * period);
        assert_eq!(s.timer, TimerMode::HighResolution);
        assert!(s.mmcss);
        let b = Audio {
            hz: 96_000,
            smp: 128,
        };
        let next = s.updated_ns + 10_000_000_000;
        d.begin(b, next, false, TimerMode::Sleep);
        let s = d.snapshot().unwrap();
        assert_eq!(s.blocks, 2);
        assert_eq!(s.run_blocks, 0);
        assert_eq!(s.intervals, 0);
        assert_eq!(s.peak_ns, None);
        assert!(!s.mmcss);
        assert_eq!(s.timer, TimerMode::Sleep);
        d.record(
            b,
            next + 4_000_000,
            None,
            3,
            Adjustment::default(),
            TimerMode::Sleep,
        );
        let s = d.snapshot().unwrap();
        assert_eq!((s.blocks, s.frames, s.lost_ns), (5, 896, 14_666_667));
        assert_eq!(s.run_blocks, 3);
        assert_eq!(s.last_miss_ns, Some(next + 4_000_000));
    }

    #[test]
    fn snapshot_never_mixes_updates() {
        let d = Diagnostics::default();
        let audio = Audio::default();
        d.begin(audio, 0, false, TimerMode::Pending);
        // 写到一半时界面能立即返回，完成后再次读取。
        d.sequence.fetch_add(1, AcqRel);
        assert!(d.snapshot().is_none());
        d.sequence.fetch_add(1, Release);
        std::thread::scope(|scope| {
            let writer = scope.spawn(|| {
                for n in 1..=20_000 {
                    let change = Adjustment {
                        source: Some(5),
                        phase_ns: -(n as i64),
                        rate_ppb: n as i64,
                    };
                    d.record(audio, n, Some(1), 1, change, TimerMode::Sleep);
                }
            });
            loop {
                if let Some(s) = d.snapshot() {
                    assert_eq!(s.frames, s.blocks * 256);
                    assert_eq!(s.run_blocks, s.updated_ns);
                    if s.blocks > 0 {
                        let c = s.adjustment.unwrap();
                        assert_eq!(c.phase_ns, -(s.blocks as i64));
                        assert_eq!(c.rate_ppb, s.blocks as i64);
                    }
                }
                if writer.is_finished() {
                    break;
                }
            }
        });
        assert_eq!(d.snapshot().unwrap().blocks, 20_000);
    }
}
