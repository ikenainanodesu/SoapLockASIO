use crate::{
    lock,
    ntp::{self, Sample},
};
use std::{
    collections::VecDeque,
    path::PathBuf,
    sync::{
        atomic::{AtomicBool, AtomicU64, Ordering},
        Arc, Condvar, Mutex,
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

fn config() -> Result<PathBuf, &'static str> {
    let base = std::env::var_os("LOCALAPPDATA").ok_or("LOCALAPPDATA unavailable")?;
    Ok(PathBuf::from(base).join("SoapLock").join("ntp.txt"))
}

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

// Fit offset vs monotonic time. Discard high-RTT outliers before regression.
pub(crate) fn estimate(history: &VecDeque<Sample>) -> (Model, bool) {
    let best = history
        .iter()
        .map(|s| s.delay)
        .fold(f64::INFINITY, f64::min);
    let good = history.iter().filter(|s| s.delay <= best + 0.003);
    let n = good.clone().count() as f64;
    let at = good.clone().map(|s| s.at).sum::<f64>() / n;
    let offset = good.clone().map(|s| s.offset).sum::<f64>() / n;
    let xx = good.clone().map(|s| (s.at - at).powi(2)).sum::<f64>();
    let xy = good.map(|s| (s.at - at) * (s.offset - offset)).sum::<f64>();
    // 区分尚无可靠频偏与实测频偏为零，调度仍沿用原来的零值回退。
    let rate_ready = n >= 2.0 && xx >= 450.0;
    let rate = if rate_ready {
        (xy / xx).clamp(-0.0002, 0.0002)
    } else {
        0.0
    };
    (
        Model {
            at,
            offset,
            rate,
            source: None,
        },
        rate_ready,
    )
}

#[derive(Clone, Default)]
pub struct Monitor {
    pub configured: bool,
    pub error: Option<&'static str>,
    pub last: Option<Instant>,
    pub offset_ms: f64,
    pub drift_ppm: Option<f64>,
    pub samples: VecDeque<Sample>,
    pub missed: u64,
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
        let (model, ready) = estimate(&self.samples);
        self.offset_ms = model.predict(sample.at) * 1e3;
        self.drift_ppm = ready.then_some(model.rate * 1e6);
        self.last = Some(Instant::now());
        self.error = None;
        model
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
    pub missed: AtomicU64,
}

impl Clock {
    pub fn new() -> Self {
        let host = config()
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
            missed: AtomicU64::new(0),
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
            missed: self.missed.load(Ordering::Relaxed),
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
        let path = config()?;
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
        let (m, ready) = estimate(&history);
        assert!(ready);
        assert!((m.rate - 30e-6).abs() < 1e-10);
        assert!((m.predict(512.0) - 0.03536).abs() < 1e-9);
    }
}
