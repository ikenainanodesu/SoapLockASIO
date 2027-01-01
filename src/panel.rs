//! 原生模态对话框。Win32 模板按 DWORD 对齐，避免引入额外的 GUI 运行库。
mod draw;
use crate::{
    asio::{Driver, StreamStatus},
    audio::{Audio, RATES, SIZES},
    clock::{Monitor, Quality},
    diagnostics::{Snapshot, TimerMode, WINDOW},
};
use std::cell::RefCell;

type Hwnd = isize;
type Proc = unsafe extern "system" fn(Hwnd, u32, usize, isize) -> isize;
#[link(name = "user32")]
extern "system" {
    fn DialogBoxIndirectParamW(
        module: isize,
        template: *const u32,
        owner: Hwnd,
        proc: Proc,
        data: isize,
    ) -> isize;
    fn EndDialog(hwnd: Hwnd, code: isize) -> i32;
    fn SetDlgItemTextW(hwnd: Hwnd, id: i32, text: *const u16) -> i32;
    fn GetDlgItemTextW(hwnd: Hwnd, id: i32, text: *mut u16, length: i32) -> u32;
    fn SendDlgItemMessageW(hwnd: Hwnd, id: i32, msg: u32, w: usize, l: isize) -> isize;
    fn SetWindowLongPtrW(hwnd: Hwnd, index: i32, value: isize) -> isize;
    fn GetWindowLongPtrW(hwnd: Hwnd, index: i32) -> isize;
    fn SetTimer(hwnd: Hwnd, id: usize, ms: u32, proc: usize) -> usize;
    fn MessageBoxW(hwnd: Hwnd, text: *const u16, title: *const u16, flags: u32) -> i32;
    fn IsWindow(hwnd: Hwnd) -> i32;
    fn GetDlgItem(hwnd: Hwnd, id: i32) -> Hwnd;
    fn GetFocus() -> Hwnd;
    fn SetFocus(hwnd: Hwnd) -> Hwnd;
    fn GetWindowRect(hwnd: Hwnd, rect: *mut draw::Rect) -> i32;
    fn SetWindowPos(hwnd: Hwnd, after: Hwnd, x: i32, y: i32, cx: i32, cy: i32, flags: u32) -> i32;
    fn InvalidateRect(hwnd: Hwnd, rect: *const draw::Rect, erase: i32) -> i32;
}
#[link(name = "kernel32")]
extern "system" {
    fn GetModuleHandleW(name: *const u16) -> isize;
}

const HOST: i32 = 101;
const STATUS: i32 = 102;
const TITLE: i32 = 105;
const CLOSE: i32 = 106;
const HOST_FRAME: i32 = 107;
const PAGE: i32 = 108;
const RATE: i32 = 120;
const SIZE: i32 = 130;
const PERIOD: i32 = 110;
const HINT: i32 = 113;
const TITLE_HEIGHT: u16 = 16;
const MSG_RESULT: i32 = 0; // DWLP_MSGRESULT
const USER: i32 = 16; // DWLP_USER on Windows x64

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

// 面板打开时才跟踪迟到增量。首个计数是基线，不能当成本次新增。
#[derive(Default)]
struct History {
    previous: Option<u64>,
    bars: [u64; 30],
    count: usize,
}

impl History {
    fn tick(&mut self, total: u64) {
        if let Some(before) = self.previous.replace(total) {
            self.bars.rotate_left(1);
            self.bars[29] = total.saturating_sub(before);
            self.count = (self.count + 1).min(self.bars.len());
        }
    }
}

#[derive(Default)]
struct View {
    clock: Monitor,
    history: History,
    stream: StreamStatus,
    stats: Snapshot,
    now: u64,
    diagnostics: bool,
    // 定时刷新只更新实际状态，不能覆盖用户尚未应用的选择。
    choice: Audio,
}

impl View {
    fn quality(&self) -> (Quality, &'static str) {
        self.clock
            .quality(&self.stats, self.stream.running, self.now)
    }

    fn detail(&self) -> String {
        let (_, reason) = self.quality();
        if let Some(last) = self.clock.last {
            let separator = if reason.is_empty() { "" } else { " / " };
            format!(
                "{reason}{separator}Last reply {} s ago",
                last.elapsed().as_secs()
            )
        } else {
            reason.into()
        }
    }

    fn metrics(&self) -> [String; 4] {
        let mut values = [
            "—".into(),
            "—".into(),
            "—".into(),
            self.stats.blocks.to_string(),
        ];
        if let Some(last) = self.clock.samples.back() {
            values[0] = format!("{:+.3}", self.clock.offset_ms);
            values[1] = format!("{:.2}", last.delay * 1e3);
            if let Some(ppm) = self.clock.drift_ppm {
                values[2] = format!("{ppm:+.1}");
            }
        }
        values
    }

    fn audio(&self) -> String {
        let stream = &self.stream;
        let state = match (stream.running, stream.frames) {
            (true, _) => "Streaming",
            (_, Some(_)) => "Ready",
            _ => "Audio idle",
        };
        let frames = stream.frames.unwrap_or(stream.preferred.smp as usize);
        format!("{state} · {} Hz · {frames} smp", stream.hz)
    }

    // 诊断页和辅助工具用同一组有单位的数值。停播时保留上一轮，避免把空白误读成零。
    fn diagnostic_rows(&self) -> [[(&'static str, String); 10]; 2] {
        let s = &self.stats;
        let missing = || "—".to_string();
        let ms = |ns: u64| format!("{:.3} ms", ns as f64 / 1e6);
        let interval = |ns| if s.intervals > 0 { ms(ns) } else { missing() };
        let run = |value: String| if s.run.is_some() { value } else { missing() };
        let elapsed = s.stable_ns / 1_000_000_000;
        let stable = format!(
            "{:02}:{:02}:{:02}",
            elapsed / 3600,
            elapsed / 60 % 60,
            elapsed % 60
        );
        let timer = match s.timer {
            TimerMode::Pending => "—",
            TimerMode::HighResolution => "HI-RES",
            TimerMode::Sleep => "SLEEP",
        };
        let adj = s
            .adjustment
            .filter(|c| c.source == Some(self.clock.generation));
        let fit = &self.clock.fit;
        let mode = if self.stream.running {
            "LIVE"
        } else {
            "LAST RUN"
        };
        [
            [
                ("MISSED BLOCKS", "ALL RUNS".into()),
                ("Blocks", s.blocks.to_string()),
                ("Frames", s.frames.to_string()),
                ("Time missed", ms(s.lost_ns)),
                (
                    "Last miss",
                    s.last_miss_ns.map_or_else(missing, |t| {
                        format!("{} s ago", self.now.saturating_sub(t) / 1_000_000_000)
                    }),
                ),
                (
                    mode,
                    s.run
                        .map_or_else(missing, |a| format!("{} Hz / {} smp", a.hz, a.smp)),
                ),
                ("Run misses", run(s.run_blocks.to_string())),
                ("No misses for", run(stable)),
                ("Timer", run(timer.into())),
                (
                    "MMCSS",
                    run(if s.mmcss { "PRO AUDIO" } else { "OFF" }.into()),
                ),
            ],
            [
                ("TIMING", format!("[{}/{WINDOW}]", s.intervals)),
                ("Interval P95", interval(s.interval_ns[0])),
                ("Interval P99", interval(s.interval_ns[1])),
                ("Jitter P95", interval(s.jitter_ns[0])),
                ("Jitter P99", interval(s.jitter_ns[1])),
                ("Peak jitter", s.peak_ns.map_or_else(missing, ms)),
                (
                    "Rate trim",
                    adj.map_or_else(missing, |a| format!("{:+.1} ppm", a.rate_ppb as f64 / 1e3)),
                ),
                (
                    "Phase error",
                    adj.map_or_else(missing, |a| format!("{:+.3} ms", a.phase_ns as f64 / 1e6)),
                ),
                (
                    "NTP samples used",
                    format!("{} / {}", fit.used, self.clock.samples.len()),
                ),
                (
                    "NTP fit error",
                    if fit.used >= 3 && fit.ready {
                        format!("{:.3} ms", fit.max_error_ms)
                    } else {
                        missing()
                    },
                ),
            ],
        ]
    }

    // 自绘静态控件保留可读文本，供辅助工具和测试宿主读取。
    fn summary(&self) -> String {
        let [offset, rtt, drift, missed] = self.metrics();
        let mut text = format!("{} | {} | {}\r\nOffset {offset} ms   RTT {rtt} ms   Drift {drift} ppm   Late blocks: {missed}",
            self.audio(), self.quality().0.label(), self.detail());
        if self.diagnostics {
            for (label, value) in self.diagnostic_rows().into_iter().flatten() {
                text.push_str(&format!("\r\n{label} {value}"));
            }
        }
        text
    }
}

struct Panel<'a> {
    driver: &'a Driver,
    view: RefCell<View>,
    font: draw::ControlFont,
}

impl Panel<'_> {
    unsafe fn refresh(&self, hwnd: Hwnd, tick: bool) {
        let (text, hint) = {
            let mut view = self.view.borrow_mut();
            let clock = &self.driver.service.clock;
            view.clock = clock.monitor();
            view.stream = self.driver.stream_status();
            if let Some(stats) = clock.diagnostics.snapshot() {
                view.stats = stats;
            }
            view.now = clock.elapsed_ns();
            if tick {
                let missed = view.stats.blocks;
                view.history.tick(missed);
            }
            let s = &view.stream;
            let hint = if s.hz != s.preferred.hz
                || s.frames.is_some_and(|n| n != s.preferred.smp as usize)
            {
                "HOST DIFFERS"
            } else {
                ""
            };
            (view.summary(), hint)
        };
        // 发送窗口消息可能同步触发重绘，先释放可变借用。
        SetDlgItemTextW(hwnd, STATUS, wide(&text).as_ptr());
        SetDlgItemTextW(hwnd, HINT, wide(hint).as_ptr());
        InvalidateRect(GetDlgItem(hwnd, STATUS), std::ptr::null(), 0);
    }

    unsafe fn apply(&self, hwnd: Hwnd, close: bool) -> Result<(), &'static str> {
        let audio = self.view.borrow().choice;
        let mut buf = [0; 256];
        let n = GetDlgItemTextW(hwnd, HOST, buf.as_mut_ptr(), 256) as usize;
        let host = String::from_utf16_lossy(&buf[..n]);
        let service = &self.driver.service;
        let changed = audio != self.driver.stream_status().preferred;
        // 仅调整音频时保留 NTP 历史。未修改参数时仍可点 Apply 重新请求同步。
        if host.trim() != service.clock.host() || (!close && !changed) {
            service.apply(host.trim())?;
        }
        if changed {
            self.driver.apply_audio(audio)?;
        }
        Ok(())
    }
}

// 两行按钮分别占用独立的控件编号，按钮文字保留单位供辅助工具读取。
fn option(id: i32) -> Option<(i32, u32)> {
    [(RATE, RATES), (SIZE, SIZES)]
        .into_iter()
        .find_map(|(base, values)| values.get((id - base) as usize).map(|&n| (base, n)))
}

unsafe fn preview(hwnd: Hwnd, audio: Audio) {
    let text = format!("{:.2} ms / block", audio.period_ns() / 1e6);
    SetDlgItemTextW(hwnd, PERIOD, wide(&text).as_ptr());
}

fn template() -> Vec<u32> {
    // WS_POPUP | WS_CAPTION | WS_SYSMENU | DS_CENTER | DS_SETFONT | DS_MODALFRAME
    let mut w: Vec<u16> = vec![
        0x0840 | 0x80,
        0x80c8,
        0,
        0,
        0, // 写入所有控件后回填数量
        0,
        0,
        344,
        289 + TITLE_HEIGHT,
        0,
        0,
    ];
    w.extend(wide(concat!("Soap Lock ASIO  ", env!("CARGO_PKG_VERSION"))));
    w.push(10);
    w.extend(wide(draw::FACE));
    let mut items = vec![
        (STATUS as u16, 0x82, 0x0d, [0, 0, 344, 182], ""),
        (
            103,
            0x82,
            2,
            [82, 185, 252, 12],
            "HOST[:PORT]  /  UDP 123  /  EMPTY = LOCAL",
        ),
        (104, 0x82, 0, [10, 185, 72, 12], "&NTP SERVER"),
        // 保留原生单行编辑和水平滚动，外框位于编辑框下层并裁掉重叠区域。
        (HOST as u16, 0x81, 0x10080, [26, 201, 300, 10], ""),
        (HOST_FRAME as u16, 0x82, 0x0400010d, [10, 197, 324, 17], ""),
    ];
    for (base, values, label, y) in [
        (RATE, RATES, "SAMPLE &RATE / Hz", 220),
        (SIZE, SIZES, "&BUFFER / smp", 239),
    ] {
        items.push((base as u16 - 1, 0x82, 0x200, [10, y, 68, 16], label));
        for i in 0..values.len() as u16 {
            let flags: u32 = if i == 0 { 0x3000b } else { 0x1000b };
            items.push((base as u16 + i, 0x80, flags, [79 + 43 * i, y, 40, 16], ""));
        }
    }
    items.extend([
        (PERIOD as u16, 0x82, 0x200, [10, 261, 80, 18], ""),
        (HINT as u16, 0x82, 0x200, [92, 261, 76, 18], ""),
        (3, 0x80, 0x3000b, [172, 261, 50, 18], "Apply"),
        (1, 0x80, 0x1000b, [228, 261, 50, 18], "OK"),
        (2, 0x80, 0x1000b, [284, 261, 50, 18], "Cancel"),
        (
            TITLE as u16,
            0x82,
            0x0d,
            [0, 0, 236, TITLE_HEIGHT],
            "ASIO Control Panel",
        ),
        (
            PAGE as u16,
            0x80,
            0x1000b,
            [236, 0, 80, TITLE_HEIGHT],
            "Diagnostics",
        ),
        (
            CLOSE as u16,
            0x80,
            0x1000b,
            [316, 0, 28, TITLE_HEIGHT],
            "Close",
        ),
    ]);
    w[4] = items.len() as u16;
    for (id, class, flags, mut rect, text) in items {
        if !matches!(i32::from(id), TITLE | PAGE | CLOSE) {
            rect[1] += TITLE_HEIGHT;
        }
        if w.len() % 2 != 0 {
            w.push(0);
        }
        let style = flags | 0x50000000;
        w.extend([style as u16, (style >> 16) as u16, 0, 0]);
        w.extend(rect);
        w.extend([id, 0xffff, class]);
        if let Some((base, n)) = option(id as i32) {
            let unit = if base == RATE { "Hz" } else { "smp" };
            w.extend(wide(&format!("{n} {unit}")));
        } else {
            w.extend(wide(text));
        }
        w.push(0);
    }
    if w.len() % 2 != 0 {
        w.push(0);
    }
    w.chunks_exact(2)
        .map(|p| u32::from(p[0]) | (u32::from(p[1]) << 16))
        .collect()
}

unsafe extern "system" fn dialog(hwnd: Hwnd, msg: u32, w: usize, l: isize) -> isize {
    if msg == 0x110 {
        // WM_INITDIALOG
        SetWindowLongPtrW(hwnd, USER, l);
        let panel = &*(l as *const Panel);
        let service = &panel.driver.service;
        // 先让系统按对话框字体和 DPI 布局，再去掉原有非客户区占用的额外尺寸。
        let mut client = draw::Rect::default();
        if draw::GetClientRect(hwnd, &mut client) != 0 {
            // SWP_FRAMECHANGED | SWP_NOACTIVATE | SWP_NOZORDER | SWP_NOMOVE
            SetWindowPos(hwnd, 0, 0, 0, client.right, client.bottom, 0x36);
        }
        let font = panel.font.create(GetDlgItem(hwnd, STATUS));
        for id in [HOST, 103, 104, PERIOD, RATE - 1, SIZE - 1, HINT] {
            SendDlgItemMessageW(hwnd, id, 0x30, font as usize, 0);
        }
        SendDlgItemMessageW(hwnd, HOST, 0xc5, 253, 0);
        // EM_SETMARGINS：左右留白由终端外框统一控制。
        SendDlgItemMessageW(hwnd, HOST, 0xd3, 3, 0);
        SetDlgItemTextW(hwnd, HOST, wide(&service.clock.host()).as_ptr());
        let audio = panel.driver.stream_status().preferred;
        panel.view.borrow_mut().choice = audio;
        preview(hwnd, audio);
        panel.refresh(hwnd, true);
        SetTimer(hwnd, 1, 1000, 0);
        return 1;
    }
    let data = GetWindowLongPtrW(hwnd, USER) as *const Panel;
    if data.is_null() {
        return 0;
    }
    let panel = &*data;
    match msg {
        0x113 if w == 1 => panel.refresh(hwnd, true),
        // 保留窗口标题、系统菜单和快捷键，标题栏像素交由面板绘制。
        0x83 => {
            SetWindowLongPtrW(hwnd, MSG_RESULT, 0);
        }
        0x84 => {
            // WM_NCHITTEST 使用带符号屏幕坐标，兼容主屏左侧和上方的显示器。
            let x = l as i16 as i32;
            let y = (l >> 16) as i16 as i32;
            let mut bar = draw::Rect::default();
            let drag = GetWindowRect(GetDlgItem(hwnd, TITLE), &mut bar) != 0
                && (bar.left..bar.right).contains(&x)
                && (bar.top..bar.bottom).contains(&y);
            // HTCAPTION 由 Windows 处理拖动，右侧关闭按钮仍属于客户区。
            SetWindowLongPtrW(hwnd, MSG_RESULT, if drag { 2 } else { 1 });
        }
        0x2b if w as i32 == HOST_FRAME => {
            draw::host_frame(
                &*(l as *const draw::Item),
                GetFocus() == GetDlgItem(hwnd, HOST),
            );
        }
        0x2b if matches!(w as i32, 1..=3 | STATUS | TITLE | PAGE | CLOSE)
            || option(w as i32).is_some() =>
        {
            draw::item(&*(l as *const draw::Item), &panel.view.borrow())
        }
        0x133 | 0x135 | 0x136 | 0x138 => return draw::background(w as isize, msg == 0x133),
        0x10 => {
            EndDialog(hwnd, 2);
        }
        0x111 => match (w & 0xffff) as i32 {
            // EN_SETFOCUS / EN_KILLFOCUS：只重绘提示符和边框，不影响光标和选区。
            HOST if matches!(w >> 16, 0x100 | 0x200) => {
                InvalidateRect(GetDlgItem(hwnd, HOST_FRAME), std::ptr::null(), 0);
            }
            HOST_FRAME if w >> 16 == 0 => {
                SetFocus(GetDlgItem(hwnd, HOST));
            }
            PAGE if w >> 16 == 0 => {
                // 切页只换上半部分，保留输入、音频选项、统计和同步状态。
                let diagnostics = !panel.view.borrow().diagnostics;
                panel.view.borrow_mut().diagnostics = diagnostics;
                let target = if diagnostics {
                    "Overview"
                } else {
                    "Diagnostics"
                };
                SetDlgItemTextW(hwnd, PAGE, wide(target).as_ptr());
                InvalidateRect(GetDlgItem(hwnd, PAGE), std::ptr::null(), 0);
                panel.refresh(hwnd, false);
            }
            1 | 3 => {
                if let Err(e) = panel.apply(hwnd, w & 0xffff == 1) {
                    MessageBoxW(
                        hwnd,
                        wide(e).as_ptr(),
                        wide("Soap Lock ASIO").as_ptr(),
                        0x30,
                    );
                } else if w & 0xffff == 1 {
                    EndDialog(hwnd, 1);
                } else {
                    panel.refresh(hwnd, false);
                }
            }
            2 | CLOSE => {
                EndDialog(hwnd, 2);
            }
            id if w >> 16 == 0 => {
                let Some((base, n)) = option(id) else {
                    return 0;
                };
                let mut audio = panel.view.borrow().choice;
                if base == RATE {
                    audio.hz = n;
                } else {
                    audio.smp = n;
                }
                panel.view.borrow_mut().choice = audio;
                preview(hwnd, audio);
                for i in 0..RATES.len() as i32 {
                    InvalidateRect(GetDlgItem(hwnd, base + i), std::ptr::null(), 0);
                }
            }
            _ => return 0,
        },
        _ => return 0,
    }
    1
}

pub fn show(owner: Hwnd, driver: &Driver) -> bool {
    // 在系统根据字体计算对话框尺寸之前注册，所有子窗口销毁后再卸载。
    let _fonts = draw::Fonts::load();
    let data = template();
    let panel = Panel {
        driver,
        view: RefCell::default(),
        font: draw::ControlFont::default(),
    };
    unsafe {
        let parent = if IsWindow(owner) != 0 { owner } else { 0 };
        DialogBoxIndirectParamW(
            GetModuleHandleW(std::ptr::null()),
            data.as_ptr(),
            parent,
            dialog,
            &panel as *const Panel as isize,
        ) > 0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn late_bars_only_count_new_misses() {
        let mut h = History::default();
        h.tick(17);
        assert_eq!(h.count, 0);
        h.tick(20);
        h.tick(20);
        assert_eq!(&h.bars[28..], &[3, 0]);
        for _ in 0..29 {
            h.tick(20);
        }
        assert_eq!(h.count, 30);
        assert_eq!(h.bars, [0; 30]);
    }

    #[test]
    fn holdover_keeps_last_reading_and_error() {
        let mut v = View::default();
        v.clock.configured = true;
        assert_eq!(v.quality().0, Quality::Acquiring);
        v.clock.error = Some("No NTP reply");
        assert_eq!(v.quality().0, Quality::Degraded);
        v.clock.last = Some(std::time::Instant::now());
        v.clock.samples.push_back(crate::ntp::Sample {
            at: 0.0,
            offset: -0.002,
            delay: 0.001,
        });
        v.clock.offset_ms = -2.0;
        assert_eq!(v.quality().0, Quality::Holdover);
        assert!(v.detail().contains("No NTP reply"));
        assert_eq!(v.metrics(), ["-2.000", "1.00", "—", "0"]);
    }
}
