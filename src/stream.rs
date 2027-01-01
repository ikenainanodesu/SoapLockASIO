use crate::{
    audio::Audio,
    clock::{Clock, Model},
    diagnostics::{Adjustment, TimerMode},
};
use std::{
    cell::UnsafeCell,
    ffi::c_void,
    ptr,
    sync::{
        atomic::{AtomicBool, AtomicU64, Ordering},
        Arc,
    },
    thread::{self, JoinHandle},
    time::Duration,
};

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Words {
    hi: u32,
    lo: u32,
}

impl From<u64> for Words {
    fn from(n: u64) -> Self {
        Self {
            hi: (n >> 32) as u32,
            lo: n as u32,
        }
    }
}

#[repr(C, packed(4))]
pub struct Time {
    reserved: [i32; 4],
    speed: f64,
    timestamp: Words,
    samples: Words,
    rate: f64,
    flags: u32,
    spare: [u8; 12],
    time_code: [u8; 84],
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct Callbacks {
    pub switch: Option<unsafe extern "C" fn(i32, i32)>,
    rate_changed: Option<unsafe extern "C" fn(f64)>,
    pub message: Option<unsafe extern "C" fn(i32, i32, *mut c_void, *mut f64) -> i32>,
    pub timed: Option<unsafe extern "C" fn(*mut Time, i32, i32) -> *mut Time>,
}

const _: () = assert!(std::mem::size_of::<Time>() == 148 && std::mem::size_of::<Callbacks>() == 32);

// Eight stable, planar float buffers. Only the audio thread and host callback
// may access their contents, serially under ASIO's double-buffer contract.
pub struct Buffers {
    pub size: usize,
    pub active: [bool; 4],
    pub callbacks: Callbacks,
    data: [Box<[UnsafeCell<f32>]>; 8],
}
unsafe impl Sync for Buffers {}

impl Buffers {
    pub fn new(size: usize, active: [bool; 4], callbacks: Callbacks) -> Self {
        let data = std::array::from_fn(|_| (0..size).map(|_| UnsafeCell::new(0.0)).collect());
        Self {
            size,
            active,
            callbacks,
            data,
        }
    }
    pub fn plane(&self, channel: usize, half: usize) -> *mut f32 {
        self.data[channel * 2 + half].as_ptr().cast_mut().cast()
    }
    unsafe fn prepare(&self, half: usize, first: bool) {
        for ch in 0..2 {
            if self.active[ch] {
                let dst = self.plane(ch, half);
                if first || !self.active[ch + 2] {
                    ptr::write_bytes(dst, 0, self.size);
                } else {
                    ptr::copy_nonoverlapping(self.plane(ch + 2, half ^ 1), dst, self.size);
                }
            }
            if self.active[ch + 2] {
                ptr::write_bytes(self.plane(ch + 2, half), 0, self.size);
            }
        }
    }
}

#[derive(Default)]
pub struct Position {
    seq: AtomicU64,
    samples: AtomicU64,
    stamp: AtomicU64,
}
impl Position {
    fn update(&self, samples: u64, stamp: u64) {
        use Ordering::SeqCst;
        self.seq.fetch_add(1, SeqCst);
        self.samples.store(samples, SeqCst);
        self.stamp.store(stamp, SeqCst);
        self.seq.fetch_add(1, SeqCst);
    }
    pub fn get(&self) -> (Words, Words) {
        use Ordering::SeqCst;
        loop {
            let seq = self.seq.load(SeqCst);
            let pair = (
                self.samples.load(SeqCst).into(),
                self.stamp.load(SeqCst).into(),
            );
            if seq & 1 == 0 && seq == self.seq.load(SeqCst) {
                return pair;
            }
            std::hint::spin_loop();
        }
    }
}

#[link(name = "kernel32")]
extern "system" {
    fn CreateWaitableTimerExW(attr: usize, name: usize, flags: u32, access: u32) -> isize;
    fn SetWaitableTimer(
        timer: isize,
        due: *const i64,
        period: i32,
        func: usize,
        arg: usize,
        resume: i32,
    ) -> i32;
    fn WaitForSingleObject(handle: isize, ms: u32) -> u32;
    fn CloseHandle(handle: isize) -> i32;
    fn QueryPerformanceCounter(value: *mut i64) -> i32;
    fn QueryPerformanceFrequency(value: *mut i64) -> i32;
}
#[link(name = "avrt")]
extern "system" {
    fn AvSetMmThreadCharacteristicsW(task: *const u16, index: *mut u32) -> isize;
    fn AvRevertMmThreadCharacteristics(handle: isize) -> i32;
}

struct Timer {
    handle: isize,
    mmcss: isize,
    frequency: i64,
    mode: TimerMode,
}

impl Timer {
    fn new() -> Self {
        unsafe {
            let task: Vec<u16> = "Pro Audio\0".encode_utf16().collect();
            let mut frequency = 0;
            QueryPerformanceFrequency(&mut frequency);
            let handle = CreateWaitableTimerExW(0, 0, 2, 0x100002);
            Self {
                handle,
                mmcss: AvSetMmThreadCharacteristicsW(task.as_ptr(), &mut 0),
                frequency,
                mode: if handle == 0 {
                    TimerMode::Sleep
                } else {
                    TimerMode::Pending
                },
            }
        }
    }
    fn timestamp(&self) -> u64 {
        let mut ticks = 0;
        unsafe {
            QueryPerformanceCounter(&mut ticks);
        }
        (ticks as u128 * 1_000_000_000 / self.frequency.max(1) as u128) as u64
    }
    fn wait(&mut self, clock: &Clock, deadline: f64) {
        loop {
            let ns = deadline - clock.elapsed_ns() as f64;
            if ns <= 0.0 {
                break;
            }
            if ns < 30_000.0 {
                std::hint::spin_loop();
                continue;
            }
            let due = -((ns - 15_000.0) / 100.0) as i64;
            unsafe {
                if self.handle != 0
                    && SetWaitableTimer(self.handle, &due, 0, 0, 0, 0) != 0
                    && WaitForSingleObject(self.handle, 100) == 0
                {
                    self.mode = TimerMode::HighResolution;
                    continue;
                }
            }
            // 记录实际等待方式。等待失败可能已经耗时，不能再睡一整个旧周期。
            self.mode = TimerMode::Sleep;
            let remaining = deadline - clock.elapsed_ns() as f64;
            if remaining > 0.0 {
                thread::sleep(Duration::from_nanos(remaining as u64));
            }
        }
    }
}
impl Drop for Timer {
    fn drop(&mut self) {
        unsafe {
            if self.mmcss != 0 {
                AvRevertMmThreadCharacteristics(self.mmcss);
            }
            if self.handle != 0 {
                CloseHandle(self.handle);
            }
        }
    }
}

// Work in nanoseconds relative to the monotonic origin. Grid phase is modulo
// one ASIO block. A new server must never step the host's sample counter.
fn phase(epoch: u64, deadline: f64, offset: f64, audio: Audio) -> f64 {
    let ns = epoch as i128 + deadline.round() as i128 + (offset * 1e9).round() as i128;
    // 先乘采样率再按块取模，避免把非整数纳秒的周期舍入后累积纪元误差。
    let span = audio.smp as i128 * 1_000_000_000;
    ((ns * audio.hz as i128 + span / 2).rem_euclid(span) - span / 2) as f64 / audio.hz as f64
}

// Resolve the nearest block only when acquiring a new reference. Thereafter
// integrate the applied correction so drift larger than half a block between
// NTP polls cannot silently slip a whole cycle.
struct Grid {
    audio: Audio,
    applied_ns: f64,
    source: Option<u64>,
}

impl Grid {
    fn next(&mut self, epoch: u64, deadline: f64, model: Model) -> (f64, Adjustment) {
        let offset = model.predict(deadline * 1e-9);
        if self.source != model.source {
            self.source = model.source;
            self.applied_ns = offset * 1e9 - phase(epoch, deadline, offset, self.audio);
        }
        let error = offset * 1e9 - self.applied_ns;
        let slew = (model.rate + error / 10e9).clamp(-300e-6, 300e-6);
        let period = self.audio.period_ns();
        let interval = period / (1.0 + slew);
        self.applied_ns += period - interval;
        // 保留实际使用的限幅结果和本次校正前的相位差，供面板单独显示。
        (
            deadline + interval,
            Adjustment {
                source: model.source,
                phase_ns: error.round() as i64,
                rate_ppb: (slew * 1e9).round() as i64,
            },
        )
    }
}

fn run(clock: Arc<Clock>, b: Arc<Buffers>, pos: Arc<Position>, quit: Arc<AtomicBool>, hz: u32) {
    let mut timer = Timer::new();
    let audio = Audio {
        hz,
        smp: b.size as u32,
    };
    let period = audio.period_ns();
    let mut model = clock.read(Model::default());
    let start = clock.elapsed_ns();
    clock
        .diagnostics
        .begin(audio, start, timer.mmcss != 0, timer.mode);
    let mut previous = None;
    let now = start as f64;
    let mut deadline =
        now + (-phase(clock.epoch_ns, now, model.predict(now * 1e-9), audio)).rem_euclid(period);
    let mut grid = Grid {
        audio,
        applied_ns: model.predict(now * 1e-9) * 1e9,
        source: model.source,
    };
    let mut count = 0u64;
    let mut half = 0;
    while !quit.load(Ordering::Acquire) {
        timer.wait(&clock, deadline);
        if quit.load(Ordering::Acquire) {
            break;
        }
        let stamp = timer.timestamp();
        pos.update(count, stamp);
        unsafe {
            b.prepare(half, count == 0);
            if let Some(callback) = b.callbacks.timed {
                let mut t = Time {
                    reserved: [0; 4],
                    speed: 1.0,
                    timestamp: stamp.into(),
                    samples: count.into(),
                    rate: hz as f64,
                    flags: 7,
                    spare: [0; 12],
                    time_code: [0; 84],
                };
                callback(&mut t, half as i32, 1);
            } else if let Some(callback) = b.callbacks.switch {
                callback(half as i32, 1);
            }
        }
        half ^= 1;
        count += b.size as u64;
        model = clock.read(model);
        let (next, adjustment) = grid.next(clock.epoch_ns, deadline, model);
        deadline = next;
        let now = clock.elapsed_ns();
        let mut skipped = 0;
        if now as f64 > deadline {
            skipped = ((now as f64 - deadline) / period).floor() as u64 + 1;
            deadline += skipped as f64 * period;
        }
        // 与宿主看到的 ASIO 时间戳一致，首次回调没有可比较的间隔。
        let interval = previous
            .replace(stamp)
            .map(|last| stamp.saturating_sub(last));
        clock
            .diagnostics
            .record(audio, now, interval, skipped, adjustment, timer.mode);
    }
}

pub struct Playback {
    pub hz: u32,
    quit: Arc<AtomicBool>,
    worker: Option<JoinHandle<()>>,
}

impl Playback {
    pub fn start(
        clock: Arc<Clock>,
        buffers: Arc<Buffers>,
        pos: Arc<Position>,
        hz: u32,
    ) -> std::io::Result<Self> {
        let quit = Arc::new(AtomicBool::new(false));
        let flag = quit.clone();
        pos.update(0, 0);
        let worker = thread::Builder::new()
            .name("Soap Lock ASIO".into())
            .spawn(move || run(clock, buffers, pos, flag, hz))?;
        Ok(Self {
            hz,
            quit,
            worker: Some(worker),
        })
    }
    pub fn on_worker(&self) -> bool {
        self.worker
            .as_ref()
            .is_some_and(|w| w.thread().id() == thread::current().id())
    }
}
impl Drop for Playback {
    fn drop(&mut self) {
        self.quit.store(true, Ordering::Release);
        if !self.on_worker() {
            if let Some(w) = self.worker.take() {
                let _ = w.join();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn phase_at_large_epoch_for_every_format() {
        // 纪元取 2048 秒的整数倍，所有档位都应处于块边界。
        let epoch = 900_000 * 2048 * 1_000_000_000u64;
        for hz in crate::audio::RATES {
            for smp in crate::audio::SIZES {
                let audio = Audio { hz, smp };
                assert_eq!(phase(epoch, 0.0, 0.0, audio), 0.0);
                assert!(phase(epoch, audio.period_ns(), 0.0, audio).abs() <= 0.5);
                assert_eq!(phase(epoch, 0.0, -0.00001, audio), -10_000.0);
            }
        }
    }

    #[test]
    fn eight_hours_without_cycle_slip() {
        use crate::{clock::estimate, ntp::Sample};
        use std::collections::VecDeque;
        let audio = Audio::default();
        let period = audio.period_ns();
        let mut grid = Grid {
            audio,
            applied_ns: 0.0,
            source: Some(0),
        };
        let mut samples = VecDeque::new();
        let mut model = Model::default();
        let mut t = 0.0;
        let mut poll = 0.0;
        let mut worst: f64 = 0.0;
        // 55 ppm produces 3.52 ms of drift per poll, more than half a block.
        let skew = 55e-6;
        for n in 0..5_400_000 {
            let at = t * 1e-9;
            if at >= poll {
                if samples.len() == 8 {
                    samples.pop_front();
                }
                samples.push_back(Sample {
                    at,
                    offset: at * skew,
                    delay: 0.001,
                });
                model = Model {
                    source: Some(0),
                    ..estimate(&samples).model
                };
                poll += 64.0;
            }
            let error = (t * (1.0 + skew) - n as f64 * period).abs();
            worst = worst.max(error);
            t = grid.next(0, t, model).0;
        }
        assert!(worst < 4_500_000.0, "peak error {worst} ns");
        assert!((t * (1.0 + skew) - 28_800e9).abs() < 10_000.0);
    }

    #[test]
    fn bounded_slew_converges() {
        let audio = Audio::default();
        let period = audio.period_ns();
        let mut t = 0.0;
        let m = Model {
            at: 0.0,
            offset: 0.001,
            rate: 35e-6,
            source: Some(1),
        };
        let mut grid = Grid {
            audio,
            applied_ns: 0.0,
            source: None,
        };
        for _ in 0..20000 {
            let (d, adjustment) = grid.next(0, t, m);
            assert!(adjustment.rate_ppb.abs() <= 300_000);
            assert!(((d - t) / period - 1.0).abs() < 0.000301);
            t = d;
        }
        assert!(phase(0, t, m.predict(t * 1e-9), audio).abs() < 100.0);
    }
}
