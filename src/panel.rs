//! 原生模态对话框。Win32 模板按 DWORD 对齐，避免引入额外的 GUI 运行库。
mod draw;
use crate::{asio::Driver, clock::Monitor};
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
    running: bool,
    frames: Option<usize>,
}

impl View {
    fn state(&self) -> &'static str {
        match (self.clock.configured, self.clock.last, self.clock.error) {
            (false, ..) => "Local clock",
            (_, None, None) => "Waiting for NTP",
            (_, None, Some(_)) => "Local clock",
            (_, Some(_), None) => "NTP synchronized",
            (_, Some(_), Some(_)) => "Holdover",
        }
    }

    fn detail(&self) -> String {
        let reason = self.clock.error.unwrap_or_default();
        if let Some(last) = self.clock.last {
            let separator = if reason.is_empty() { "" } else { "   /   " };
            format!(
                "{reason}{separator}Last reply {} s ago",
                last.elapsed().as_secs()
            )
        } else if self.clock.error.is_some() {
            reason.into()
        } else if self.clock.configured {
            "Requesting first sample".into()
        } else {
            "No NTP server configured".into()
        }
    }

    fn metrics(&self) -> [String; 4] {
        let mut values = [
            "—".into(),
            "—".into(),
            "—".into(),
            self.clock.missed.to_string(),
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
        match (self.running, self.frames) {
            (true, Some(n)) => format!("Streaming · {n} frames"),
            (_, Some(n)) => format!("Ready · {n} frames"),
            _ => "Audio idle".into(),
        }
    }

    // 自绘静态控件保留可读文本，供辅助工具和测试宿主读取。
    fn summary(&self) -> String {
        let [offset, rtt, drift, missed] = self.metrics();
        format!("{} | {} | {}\r\nOffset {offset} ms   RTT {rtt} ms   Drift {drift} ppm   Late blocks: {missed}",
            self.audio(), self.state(), self.detail())
    }
}

struct Panel<'a> {
    driver: &'a Driver,
    view: RefCell<View>,
    font: draw::ControlFont,
}

impl Panel<'_> {
    unsafe fn refresh(&self, hwnd: Hwnd, tick: bool) {
        let text = {
            let mut view = self.view.borrow_mut();
            view.clock = self.driver.service.clock.monitor();
            (view.running, view.frames) = self.driver.stream_status();
            if tick {
                let missed = view.clock.missed;
                view.history.tick(missed);
            }
            view.summary()
        };
        // 发送窗口消息可能同步触发重绘，先释放可变借用。
        SetDlgItemTextW(hwnd, STATUS, wide(&text).as_ptr());
        InvalidateRect(GetDlgItem(hwnd, STATUS), std::ptr::null(), 0);
    }
}

fn template() -> Vec<u32> {
    // WS_POPUP | WS_CAPTION | WS_SYSMENU | DS_CENTER | DS_SETFONT | DS_MODALFRAME
    let mut w: Vec<u16> = vec![
        0x0840 | 0x80,
        0x80c8,
        0,
        0,
        10,
        0,
        0,
        344,
        249 + TITLE_HEIGHT,
        0,
        0,
    ];
    w.extend(wide(concat!("Soap Lock ASIO  ", env!("CARGO_PKG_VERSION"))));
    w.push(10);
    w.extend(wide(draw::FACE));
    let items: [(u16, u16, u32, [u16; 4], &str); 10] = [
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
        (3, 0x80, 0x1000b, [172, 221, 50, 18], "Apply"),
        (1, 0x80, 0x1000b, [228, 221, 50, 18], "OK"),
        (2, 0x80, 0x1000b, [284, 221, 50, 18], "Cancel"),
        (
            TITLE as u16,
            0x82,
            0x0d,
            [0, 0, 316, TITLE_HEIGHT],
            "ASIO Control Panel",
        ),
        (
            CLOSE as u16,
            0x80,
            0x1000b,
            [316, 0, 28, TITLE_HEIGHT],
            "Close",
        ),
    ];
    for (id, class, flags, mut rect, text) in items {
        if !matches!(i32::from(id), TITLE | CLOSE) {
            rect[1] += TITLE_HEIGHT;
        }
        if w.len() % 2 != 0 {
            w.push(0);
        }
        let style = flags | 0x50000000;
        w.extend([style as u16, (style >> 16) as u16, 0, 0]);
        w.extend(rect);
        w.extend([id, 0xffff, class]);
        w.extend(wide(text));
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
        for id in [HOST, 103, 104] {
            SendDlgItemMessageW(hwnd, id, 0x30, font as usize, 0);
        }
        SendDlgItemMessageW(hwnd, HOST, 0xc5, 253, 0);
        // EM_SETMARGINS：左右留白由终端外框统一控制。
        SendDlgItemMessageW(hwnd, HOST, 0xd3, 3, 0);
        SetDlgItemTextW(hwnd, HOST, wide(&service.clock.host()).as_ptr());
        panel.refresh(hwnd, true);
        SetTimer(hwnd, 1, 1000, 0);
        return 1;
    }
    let data = GetWindowLongPtrW(hwnd, USER) as *const Panel;
    if data.is_null() {
        return 0;
    }
    let panel = &*data;
    let service = &panel.driver.service;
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
        0x2b if matches!(w as i32, 1..=3 | STATUS | TITLE | CLOSE) => {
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
            1 | 3 => {
                let mut buf = [0; 256];
                let n = GetDlgItemTextW(hwnd, HOST, buf.as_mut_ptr(), 256) as usize;
                let host = String::from_utf16_lossy(&buf[..n]);
                let host = host.trim();
                let result = if w & 0xffff == 1 && host == service.clock.host() {
                    Ok(())
                } else {
                    service.apply(host)
                };
                if let Err(e) = result {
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
        assert_eq!(v.state(), "Waiting for NTP");
        v.clock.error = Some("No NTP reply");
        assert_eq!(v.state(), "Local clock");
        v.clock.last = Some(std::time::Instant::now());
        v.clock.samples.push_back(crate::ntp::Sample {
            at: 0.0,
            offset: -0.002,
            delay: 0.001,
        });
        v.clock.offset_ms = -2.0;
        assert_eq!(v.state(), "Holdover");
        assert!(v.detail().contains("No NTP reply"));
        assert_eq!(v.metrics(), ["-2.000", "1.00", "—", "0"]);
    }
}
