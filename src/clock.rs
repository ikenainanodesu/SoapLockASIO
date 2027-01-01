use crate::{
    config,
    diagnostics::{Diagnostics, Snapshot},
    lock,
    ntp::{self, Sample},
};
use std::{
    collections::VecDeque,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Condvar, Mutex,
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

#[derive(Default, Clone, Copy)]
pub struct Model {
    pub source: Option<u64>,
    pub at: f64,
    pub offset: f64,
    pub rate: f64,
}

impl Model {
    pub fn predict(self, now: f64) -> f64 {
        self.offset + (now - self.at) * self.rate
    }
}

// 保留参与拟合的样本数和最大残差。只凭两点总能画直线，不能据此宣布锁定。
#[derive(Clone, Default)]
pub(crate) struct Fit {
    pub model: Model,
    pub used: usize,
    pub ready: bool,
    pub max_error_ms: f64,
    latest_used: bool,
    clipped: bool,
}

pub(crate) fn estimate(history: &VecDeque<Sample>) -> Fit {
    let best = history
        .iter()
        .map(|s| s.delay)
        .fold(f64::INFINITY, f64::min);
    let good = history.iter().filter(|s| s.delay <= best + 0.003);
    let n = good.clone().count() as f64;
    let at = good.clone().map(|s| s.at).sum::<f64>() / n;
    let offset = good.clone().map(|s| s.offset).sum::<f64>() / n;
    let xx = good.clone().map(|s| (s.at - at).powi(2)).sum::<f64>();
    let xy = good
        .clone()
        .map(|s| (s.at - at) * (s.offset - offset))
        .sum::<f64>();
    // 区分尚无可靠频偏与实测频偏为零，调度仍沿用原来的零值回退。
    let rate_ready = n >= 2.0 && xx >= 450.0;
    let raw_rate = if rate_ready { xy / xx } else { 0.0 };
    let model = Model {
        at,
        offset,
        rate: raw_rate.clamp(-0.0002, 0.0002),
        source: None,
    };
    Fit {
        model,
        used: n as usize,
        ready: rate_ready,
        max_error_ms: good
            .map(|s| (model.predict(s.at) - s.offset).abs() * 1e3)
            .fold(0.0, f64::max),
        latest_used: history.back().is_some_and(|s| s.delay <= best + 0.003),
        clipped: raw_rate.abs() > 0.0002,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Quality {
    Local,
    Acquiring,
    Learning,
    Locked,
    Holdover,
    Degraded,
}

impl Quality {
    pub fn label(self) -> &'static str {
        match self {
            Self::Local => "LOCAL",
            Self::Acquiring => "ACQUIRING",
            Self::Learning => "LEARNING",
            Self::Locked => "LOCKED",
            Self::Holdover => "HOLDOVER",
            Self::Degraded => "DEGRADED",
        }
    }
}

#[derive(Clone, Default)]
pub struct Monitor {
    pub configured: bool,
    pub error: Option<&'static str>,
    pub last: Option<Instant>,
    pub offset_ms: f64,
    pub drift_ppm: Option<f64>,
    pub samples: VecDeque<Sample>,
    pub fit: Fit,
    pub generation: u64,
}

impl Monitor {
    fn record(&mut self, sample: Sample) -> Model {
        if self
            .samples
            .back()
            .is_some_and(|last| sample.at - last.at > 256.0)
        {
            self.samples.clear();
        }
        if self.samples.len() == 8 {
            self.samples.pop_front();
        }
        self.samples.push_back(sample);
        self.fit = estimate(&self.samples);
        let model = self.fit.model;
        self.offset_ms = model.predict(sample.at) * 1e3;
        self.drift_ppm = self.fit.ready.then_some(model.rate * 1e6);
        self.last = Some(Instant::now());
        self.error = None;
        model
    }

    // 判断授时和调度是否都可信。漏拍告警只影响当前一轮；历史计数在告警消失后仍保留。
    pub fn quality(&self, stats: &Snapshot, running: bool, now: u64) -> (Quality, &'static str) {
        use Quality::*;
        if let Some(error) = self.error {
            return (
                if self.last.is_some() {
                    Holdover
                } else {
                    Degraded
                },
                error,
            );
        }
        if self
            .last
            .is_some_and(|t| t.elapsed() > Duration::from_secs(96))
        {
            return (Holdover, "NTP reply overdue");
        }
        if running {
            if stats.run.is_some() && now.saturating_sub(stats.updated_ns) > 1_000_000_000 {
                return (Degraded, "No callback for 1 s");
            }
            if stats.run_blocks > 0 && stats.stable_ns < 5_000_000_000 {
                return (Degraded, "Recent missed blocks");
            }
        }
        if !self.configured {
            return (Local, "No NTP server configured");
        }
        if self.last.is_none() {
            return (Acquiring, "Requesting first sample");
        }
        if !self.fit.latest_used {
            return (Degraded, "High RTT sample ignored");
        }
        if self.fit.clipped {
            return (Degraded, "Drift outside range");
        }
        if !self.fit.ready || self.fit.used < 3 {
            return (Learning, "Collecting samples");
        }
        if self.fit.max_error_ms > 0.5 {
            return (Degraded, "Unstable NTP samples");
        }
        // 空闲时仅判断参考源。播放时还要等音频线程用上当前参考并跟上节拍。
        if running {
            let Some((audio, change)) = stats
                .run
                .zip(stats.adjustment)
                .filter(|(_, c)| c.source == Some(self.generation))
            else {
                return (Learning, "Waiting for audio clock");
            };
            let tolerance_ns = (audio.period_ns() / 4.0).min(500_000.0);
            if change.phase_ns.unsigned_abs() as f64 > tolerance_ns {
                return (Degraded, "Audio clock settling");
            }
        }
        (Locked, "")
    }
}

struct Settings {
    host: String,
    generation: u64,
    monitor: Monitor,
}

pub struct Clock {
    origin: Instant,
    pub epoch_ns: u64,
    settings: Mutex<Settings>,
    model: Mutex<Model>,
    exit: AtomicBool,
    wake: Condvar,
    pub diagnostics: Diagnostics,
}

impl Clock {
    pub fn new() -> Self {
        let host = config("ntp.txt")
            .ok()
            .and_then(|p| std::fs::read_to_string(p).ok())
            .map(|s| s.trim().to_owned())
            .filter(|s| ntp::valid_host(s))
            .unwrap_or_default();
        let origin = Instant::now();
        let epoch_ns = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos() as u64;
        Self {
            origin,
            epoch_ns,
            exit: AtomicBool::new(false),
            wake: Condvar::new(),
            diagnostics: Diagnostics::default(),
            model: Mutex::new(Model::default()),
            settings: Mutex::new(Settings {
                host,
                generation: 0,
                monitor: Monitor::default(),
            }),
        }
    }

    pub fn elapsed_ns(&self) -> u64 {
        self.origin.elapsed().as_nanos() as u64
    }

    // Never block the audio callback on the polling thread.
    pub fn read(&self, previous: Model) -> Model {
        self.model.try_lock().map(|m| *m).unwrap_or(previous)
    }

    pub fn host(&self) -> String {
        lock(&self.settings).host.clone()
    }

    // 只在界面线程复制最多八个采样，绘制期间不持有锁。
    pub fn monitor(&self) -> Monitor {
        let s = lock(&self.settings);
        Monitor {
            configured: !s.host.is_empty(),
            generation: s.generation,
            ..s.monitor.clone()
        }
    }

    fn poll(&self) {
        while !self.exit.load(Ordering::Acquire) {
            let (host, generation) = {
                let s = lock(&self.settings);
                (s.host.clone(), s.generation)
            };
            let mut interval = 64;
            if !host.is_empty() {
                let result = ntp::query(&host, self);
                let mut s = lock(&self.settings);
                if s.generation != generation {
                    continue;
                }
                match result {
                    Ok(sample) => {
                        *lock(&self.model) = Model {
                            source: Some(generation),
                            ..s.monitor.record(sample)
                        };
                    }
                    Err(e) => {
                        if e == "Kiss-o'-Death" {
                            interval = 1024;
                        }
                        s.monitor.error = Some(e);
                    }
                }
            }
            let guard = lock(&self.settings);
            drop(
                self.wake
                    .wait_timeout_while(guard, Duration::from_secs(interval), |s| {
                        !self.exit.load(Ordering::Acquire) && s.generation == generation
                    }),
            );
        }
    }
}

pub struct SyncService {
    pub clock: Arc<Clock>,
    worker: Option<JoinHandle<()>>,
}

impl SyncService {
    pub fn launch() -> std::io::Result<Self> {
        let clock = Arc::new(Clock::new());
        let copy = clock.clone();
        let worker = thread::Builder::new()
            .name("Soap Lock NTP".into())
            .spawn(move || copy.poll())?;
        Ok(Self {
            clock,
            worker: Some(worker),
        })
    }

    pub fn apply(&self, host: &str) -> Result<(), &'static str> {
        if !ntp::valid_host(host) {
            return Err("Enter a DNS name or IP address, optionally followed by a valid port.");
        }
        let path = config("ntp.txt")?;
        std::fs::create_dir_all(path.parent().unwrap())
            .map_err(|_| "Cannot create settings directory")?;
        std::fs::write(path, host).map_err(|_| "Cannot save NTP server")?;
        let mut s = lock(&self.clock.settings);
        s.host = host.to_owned();
        s.generation = s.generation.wrapping_add(1);
        s.monitor = Monitor::default();
        *lock(&self.clock.model) = Model::default();
        self.clock.wake.notify_one();
        Ok(())
    }
}

impl Drop for SyncService {
    fn drop(&mut self) {
        {
            let _guard = lock(&self.clock.settings);
            self.clock.exit.store(true, Ordering::Release);
            self.clock.wake.notify_one();
        }
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{audio::Audio, diagnostics::Adjustment};

    fn sample(at: f64) -> Sample {
        Sample {
            at,
            offset: 0.012 + at * 25e-6,
            delay: 0.001,
        }
    }

    #[test]
    fn quality_requires_three_good_samples_and_a_live_reference() {
        let mut m = Monitor::default();
        let s = Snapshot::default();
        let state = |m: &Monitor| m.quality(&s, false, 0).0;
        assert_eq!(state(&m), Quality::Local);
        m.configured = true;
        assert_eq!(state(&m), Quality::Acquiring);
        m.error = Some("Invalid NTP packet");
        assert_eq!(state(&m), Quality::Degraded);
        for at in [0.0, 64.0] {
            m.record(sample(at));
            assert_eq!(state(&m), Quality::Learning);
        }
        assert!(m.fit.ready);
        m.record(sample(128.0));
        assert_eq!(state(&m), Quality::Locked);
        m.error = Some("No NTP reply");
        assert_eq!(state(&m), Quality::Holdover);
        assert!(m.drift_ppm.is_some());
        m.record(sample(256.0));
        assert_eq!(state(&m), Quality::Locked);
        m.last = Some(Instant::now() - Duration::from_secs(97));
        assert_eq!(state(&m), Quality::Holdover);
        m.record(sample(600.0));
        assert_eq!(state(&m), Quality::Learning);
        assert_eq!(m.fit.used, 1);
    }

    #[test]
    fn poor_reference_quality_never_appears_locked() {
        let mut m = Monitor {
            configured: true,
            ..Monitor::default()
        };
        let s = Snapshot::default();
        for at in [0.0, 64.0, 128.0] {
            m.record(sample(at));
        }
        // 新回包虽然有效，但路径耗时过长，被筛掉后不能宣布同步正常。
        m.record(Sample {
            delay: 0.020,
            ..sample(192.0)
        });
        assert_eq!(m.fit.used, 3);
        assert_eq!(m.quality(&s, false, 0).0, Quality::Degraded);
        m.record(sample(256.0));
        assert_eq!(m.quality(&s, false, 0).0, Quality::Locked);
        m.record(Sample {
            offset: 0.025,
            ..sample(320.0)
        });
        assert!(m.fit.max_error_ms > 0.5);
        assert_eq!(m.quality(&s, false, 0).0, Quality::Degraded);
        // 频偏很大时拟合已经限幅，避免把限幅后的数值当成稳定。
        for at in [1000.0, 1064.0, 1128.0] {
            m.record(Sample {
                offset: at * 250e-6,
                ..sample(at)
            });
        }
        assert!(m.fit.clipped);
        assert_eq!(m.quality(&s, false, 0).0, Quality::Degraded);
    }

    #[test]
    fn playing_requires_current_source_small_phase_error_and_no_recent_misses() {
        let mut m = Monitor {
            configured: true,
            generation: 4,
            ..Monitor::default()
        };
        for at in [0.0, 64.0, 128.0] {
            m.record(sample(at));
        }
        let now = 9_000_000_000;
        let mut s = Snapshot {
            run: Some(Audio::default()),
            updated_ns: now,
            ..Snapshot::default()
        };
        let state = |s: &Snapshot| m.quality(s, true, now).0;
        assert_eq!(state(&s), Quality::Learning);
        s.adjustment = Some(Adjustment {
            source: Some(3),
            phase_ns: 500_000,
            rate_ppb: 0,
        });
        assert_eq!(state(&s), Quality::Learning);
        s.adjustment.as_mut().unwrap().source = Some(4);
        assert_eq!(state(&s), Quality::Locked);
        s.adjustment.as_mut().unwrap().phase_ns = -500_001;
        assert_eq!(state(&s), Quality::Degraded);
        s.run = Some(Audio {
            hz: 192_000,
            smp: 64,
        });
        s.adjustment.as_mut().unwrap().phase_ns = 83_334;
        assert_eq!(state(&s), Quality::Degraded);
        s.adjustment.as_mut().unwrap().phase_ns = -83_333;
        assert_eq!(state(&s), Quality::Locked);
        s.run_blocks = 1;
        s.stable_ns = 4_999_999_999;
        assert_eq!(state(&s), Quality::Degraded);
        s.stable_ns += 1;
        assert_eq!(state(&s), Quality::Locked);
        s.updated_ns = now - 1_000_000_001;
        assert_eq!(state(&s), Quality::Degraded);
        assert_eq!(m.quality(&s, false, now).0, Quality::Locked);
    }

    #[test]
    fn monitor_tracks_window_and_resets_after_gap() {
        let mut monitor = Monitor::default();
        let sample = |at| Sample {
            at,
            offset: 0.012,
            delay: 0.001,
        };
        monitor.record(sample(0.0));
        assert_eq!(monitor.drift_ppm, None);
        assert_eq!(monitor.offset_ms, 12.0);
        // 两个有效采样之间的偏移相同，确实为零。
        monitor.record(sample(64.0));
        assert_eq!(monitor.drift_ppm, Some(0.0));
        for i in 2..10 {
            monitor.record(sample(i as f64 * 64.0));
        }
        assert_eq!(monitor.samples.len(), 8);
        assert_eq!(monitor.samples[0].at, 128.0);
        monitor.error = Some("No NTP reply");
        monitor.record(sample(900.0));
        assert_eq!(monitor.samples.len(), 1);
        assert_eq!(monitor.drift_ppm, None);
        assert_eq!(monitor.error, None);
    }

    #[test]
    fn tracks_skew_despite_jitter() {
        let mut history = VecDeque::new();
        for i in 0..8 {
            let at = i as f64 * 64.0;
            let spike = if i == 4 { 0.05 } else { 0.0 };
            history.push_back(Sample {
                at,
                offset: 0.02 + at * 30e-6 + spike,
                delay: 0.001 + spike,
            });
        }
        let fit = estimate(&history);
        assert!(fit.ready);
        let m = fit.model;
        assert!((m.rate - 30e-6).abs() < 1e-10);
        assert!((m.predict(512.0) - 0.03536).abs() < 1e-9);
    }
}
