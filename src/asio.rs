//! Windows x64 IASIO layout. All long and ASIOBool fields are 32-bit.
use crate::{
    audio::{Audio, RATES, SIZES},
    clock::SyncService,
    com::{self, Object, Out},
    lock, panel,
    stream::*,
};
use std::{
    ffi::c_void,
    ptr,
    sync::{
        atomic::{AtomicIsize, Ordering},
        Arc, Mutex,
    },
};

const OK: i32 = 0;
const NO: i32 = -1000;
const INVALID: i32 = -998;
const MODE: i32 = -997;
const CLOCK: i32 = -995;
const FAILED: i32 = -999;

#[repr(C, packed(4))]
struct BufferInfo {
    input: i32,
    channel: i32,
    pointers: [*mut f32; 2],
}
#[repr(C)]
struct ChannelInfo {
    channel: i32,
    input: i32,
    active: i32,
    group: i32,
    format: i32,
    name: [u8; 32],
}
#[repr(C)]
struct Source {
    index: i32,
    channel: i32,
    group: i32,
    current: i32,
    name: [u8; 32],
}
const _: () = assert!(
    std::mem::size_of::<BufferInfo>() == 24
        && std::mem::size_of::<ChannelInfo>() == 52
        && std::mem::size_of::<Source>() == 48
);

type This = *mut Object;
type Long = *mut i32;
type Action = unsafe extern "system" fn(This) -> i32;
#[repr(C)]
pub struct VTable {
    query: unsafe extern "system" fn(This, *const [u8; 16], Out) -> i32,
    add: unsafe extern "system" fn(This) -> u32,
    release: unsafe extern "system" fn(This) -> u32,
    init: unsafe extern "system" fn(This, isize) -> i32,
    name: unsafe extern "system" fn(This, *mut u8),
    version: Action,
    error: unsafe extern "system" fn(This, *mut u8),
    start: Action,
    stop: Action,
    channels: unsafe extern "system" fn(This, Long, Long) -> i32,
    latency: unsafe extern "system" fn(This, Long, Long) -> i32,
    limits: unsafe extern "system" fn(This, Long, Long, Long, Long) -> i32,
    can_rate: unsafe extern "system" fn(This, f64) -> i32,
    rate: unsafe extern "system" fn(This, *mut f64) -> i32,
    set_rate: unsafe extern "system" fn(This, f64) -> i32,
    sources: unsafe extern "system" fn(This, *mut Source, Long) -> i32,
    source: unsafe extern "system" fn(This, i32) -> i32,
    position: unsafe extern "system" fn(This, *mut Words, *mut Words) -> i32,
    channel: unsafe extern "system" fn(This, *mut ChannelInfo) -> i32,
    create: unsafe extern "system" fn(This, *mut BufferInfo, i32, i32, *const Callbacks) -> i32,
    dispose: Action,
    control: Action,
    future: unsafe extern "system" fn(This, i32, *mut c_void) -> i32,
    ready: Action,
}
pub static VTABLE: VTable = VTable {
    query: com::query,
    add: com::add,
    release: com::release,
    init,
    name,
    version,
    error,
    start,
    stop,
    channels,
    latency,
    limits,
    can_rate,
    rate,
    set_rate,
    sources,
    source,
    position,
    channel,
    create,
    dispose,
    control,
    future,
    ready,
};

#[derive(Default)]
struct State {
    preferred: Audio,
    // 宿主可以单独协商本实例的采样率，不覆盖用户保存的偏好。
    rate: u32,
    playback: Option<Playback>,
    buffers: Option<Arc<Buffers>>,
    stopping: bool,
}

#[derive(Default)]
pub struct StreamStatus {
    pub running: bool,
    pub hz: u32,
    pub frames: Option<usize>,
    pub preferred: Audio,
}

impl State {
    fn active_rate(&self) -> u32 {
        self.playback.as_ref().map_or(self.rate, |p| p.hz)
    }
}

pub struct Driver {
    state: Mutex<State>,
    pos: Arc<Position>,
    owner: AtomicIsize,
    pub(crate) service: SyncService,
}
impl Driver {
    // 面板读取短暂快照，不持有缓冲区，也不访问音频样本。
    pub fn stream_status(&self) -> StreamStatus {
        let s = lock(&self.state);
        StreamStatus {
            running: s.playback.is_some(),
            hz: s.active_rate(),
            frames: s.buffers.as_ref().map(|b| b.size),
            preferred: s.preferred,
        }
    }

    pub fn apply_audio(&self, audio: Audio) -> Result<(), &'static str> {
        audio.save()?;
        let mut s = lock(&self.state);
        if audio.hz != s.preferred.hz {
            s.rate = audio.hz;
        }
        s.preferred = audio;
        // 运行中的线程继续使用启动时的参数。宿主负责停止并重建双缓冲。
        let reset = s.buffers.as_ref().and_then(|b| b.callbacks.message);
        drop(s);
        if let Some(message) = reset {
            // kAsioResetRequest，允许宿主在回调中重新查询参数。
            unsafe { message(3, 0, ptr::null_mut(), ptr::null_mut()) };
        }
        Ok(())
    }

    pub fn new() -> std::io::Result<Self> {
        let preferred = Audio::load();
        Ok(Self {
            state: Mutex::new(State {
                preferred,
                rate: preferred.hz,
                ..State::default()
            }),
            pos: Arc::default(),
            owner: AtomicIsize::new(0),
            service: SyncService::launch()?,
        })
    }
}

unsafe extern "system" fn init(this: This, handle: isize) -> i32 {
    (*this).driver.owner.store(handle, Ordering::Relaxed);
    1
}

unsafe fn string(dst: *mut u8, bytes: &[u8]) {
    if !dst.is_null() {
        ptr::copy_nonoverlapping(bytes.as_ptr(), dst, bytes.len());
    }
}

unsafe extern "system" fn name(_: This, out: *mut u8) {
    string(out, b"Soap Lock ASIO\0");
}
unsafe extern "system" fn version(_: This) -> i32 {
    include!(concat!(env!("OUT_DIR"), "/version.rs"))
}
unsafe extern "system" fn error(_: This, out: *mut u8) {
    string(
        out,
        b"Soap Lock ASIO: check device state, rate and buffers\0",
    );
}

unsafe extern "system" fn start(this: This) -> i32 {
    let d = &(*this).driver;
    let mut s = lock(&d.state);
    if s.stopping || s.playback.is_some() {
        return MODE;
    }
    let Some(b) = s.buffers.clone() else {
        return MODE;
    };
    match Playback::start(d.service.clock.clone(), b, d.pos.clone(), s.rate) {
        Ok(playback) => {
            s.playback = Some(playback);
            OK
        }
        Err(_) => FAILED,
    }
}

unsafe extern "system" fn stop(this: This) -> i32 {
    let d = &(*this).driver;
    let mut s = lock(&d.state);
    if s.stopping || s.playback.as_ref().is_some_and(Playback::on_worker) {
        return MODE;
    }
    s.stopping = true;
    let worker = s.playback.take();
    drop(s); // a host may still call getChannelInfo during its last callback
    drop(worker);
    lock(&d.state).stopping = false;
    OK
}

unsafe extern "system" fn channels(_: This, input: Long, output: Long) -> i32 {
    if input.is_null() || output.is_null() {
        return INVALID;
    }
    *input = 2;
    *output = 2;
    OK
}

unsafe extern "system" fn latency(this: This, input: Long, output: Long) -> i32 {
    if input.is_null() || output.is_null() {
        return INVALID;
    }
    let s = lock(&(*this).driver.state);
    *input = s
        .buffers
        .as_ref()
        .map_or(s.preferred.smp as i32, |b| b.size as i32);
    *output = 0;
    OK
}

unsafe extern "system" fn limits(
    this: This,
    min: Long,
    max: Long,
    preferred: Long,
    step: Long,
) -> i32 {
    if [min, max, preferred, step].iter().any(|p| p.is_null()) {
        return INVALID;
    }
    *min = SIZES[0] as i32;
    *max = SIZES[SIZES.len() - 1] as i32;
    *preferred = lock(&(*this).driver.state).preferred.smp as i32;
    *step = -1;
    OK
}

unsafe extern "system" fn can_rate(_: This, rate: f64) -> i32 {
    if RATES.iter().any(|&hz| rate == hz as f64) {
        OK
    } else {
        CLOCK
    }
}

unsafe extern "system" fn set_rate(this: This, rate: f64) -> i32 {
    if can_rate(this, rate) != OK {
        return CLOCK;
    }
    let mut s = lock(&(*this).driver.state);
    if s.stopping || s.playback.is_some() {
        return if rate == s.active_rate() as f64 {
            OK
        } else {
            MODE
        };
    }
    s.rate = rate as u32;
    OK
}

unsafe extern "system" fn rate(this: This, out: *mut f64) -> i32 {
    if out.is_null() {
        return INVALID;
    }
    *out = lock(&(*this).driver.state).active_rate() as f64;
    OK
}

unsafe extern "system" fn sources(_: This, out: *mut Source, count: Long) -> i32 {
    if out.is_null() || count.is_null() || *count < 1 {
        return INVALID;
    }
    *out = Source {
        index: 0,
        channel: -1,
        group: -1,
        current: 1,
        name: [0; 32],
    };
    string((*out).name.as_mut_ptr(), b"Virtual clock / NTP\0");
    *count = 1;
    OK
}
unsafe extern "system" fn source(_: This, index: i32) -> i32 {
    if index == 0 {
        OK
    } else {
        INVALID
    }
}
unsafe extern "system" fn position(this: This, samples: *mut Words, stamp: *mut Words) -> i32 {
    if samples.is_null() || stamp.is_null() {
        return INVALID;
    }
    let d = &(*this).driver;
    let (p, t) = d.pos.get();
    *samples = p;
    *stamp = t;
    OK
}

fn index(input: i32, channel: i32) -> Option<usize> {
    if !(0..2).contains(&input) || !(0..2).contains(&channel) {
        return None;
    }
    Some((2 * (1 - input) + channel) as usize)
}

unsafe extern "system" fn channel(this: This, out: *mut ChannelInfo) -> i32 {
    if out.is_null() {
        return INVALID;
    }
    let Some(i) = index((*out).input, (*out).channel) else {
        return INVALID;
    };
    let s = lock(&(*this).driver.state);
    (*out).active = s.buffers.as_ref().is_some_and(|b| b.active[i]) as i32;
    (*out).group = 0;
    (*out).format = 19; // ASIOSTFloat32LSB
    let names: [&[u8]; 4] = [b"Return L\0", b"Return R\0", b"Send L\0", b"Send R\0"];
    string((*out).name.as_mut_ptr(), names[i]);
    OK
}

unsafe extern "system" fn create(
    this: This,
    info: *mut BufferInfo,
    count: i32,
    size: i32,
    cb: *const Callbacks,
) -> i32 {
    if info.is_null()
        || cb.is_null()
        || !(1..=4).contains(&count)
        || !SIZES.contains(&(size as u32))
    {
        return INVALID;
    }
    let mut callbacks = cb.read_unaligned();
    let mut active = [false; 4];
    let mut indices = [0usize; 4];
    for (n, slot) in indices.iter_mut().enumerate().take(count as usize) {
        let item = info.add(n);
        let Some(i) = index((*item).input, (*item).channel) else {
            return INVALID;
        };
        if active[i] {
            return INVALID;
        }
        active[i] = true;
        *slot = i;
    }
    // kAsioSupportsTimeInfo = 7. Query the host outside the state lock.
    if callbacks.timed.is_none()
        || !callbacks
            .message
            .is_some_and(|f| f(7, 0, ptr::null_mut(), ptr::null_mut()) == 1)
    {
        callbacks.timed = None;
    }
    if callbacks.switch.is_none() && callbacks.timed.is_none() {
        return INVALID;
    }
    let mut s = lock(&(*this).driver.state);
    if s.buffers.is_some() || s.stopping {
        return MODE;
    }
    let b = Arc::new(Buffers::new(size as usize, active, callbacks));
    for (n, &i) in indices.iter().enumerate().take(count as usize) {
        (*info.add(n)).pointers = [b.plane(i, 0), b.plane(i, 1)];
    }
    s.buffers = Some(b);
    OK
}

unsafe extern "system" fn dispose(this: This) -> i32 {
    let mut s = lock(&(*this).driver.state);
    if s.playback.is_some() || s.stopping {
        return MODE;
    }
    s.buffers = None;
    OK
}

unsafe extern "system" fn control(this: This) -> i32 {
    let d = &(*this).driver;
    if panel::show(d.owner.load(Ordering::Relaxed), d) {
        OK
    } else {
        FAILED
    }
}

unsafe extern "system" fn future(_: This, _: i32, _: *mut c_void) -> i32 {
    NO
}
unsafe extern "system" fn ready(_: This) -> i32 {
    NO
}
