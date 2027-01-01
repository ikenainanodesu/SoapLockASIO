//! 控件用逻辑坐标绘制，按对话框字体决定的实际像素尺寸缩放。
use super::{option, wide, Quality, View, CLOSE, PAGE, RATE, STATUS, TITLE};

#[derive(Default)]
#[repr(C)]
pub(super) struct Rect {
    pub(super) left: i32,
    pub(super) top: i32,
    pub(super) right: i32,
    pub(super) bottom: i32,
}

// Win32 DRAWITEMSTRUCT，窗口和 GDI 句柄均为指针宽度。
#[repr(C)]
pub(super) struct Item {
    kind: u32,
    id: u32,
    item_id: u32,
    action: u32,
    state: u32,
    hwnd: isize,
    dc: isize,
    rect: Rect,
    data: usize,
}

#[link(name = "gdi32")]
extern "system" {
    fn CreateCompatibleDC(dc: isize) -> isize;
    fn CreateCompatibleBitmap(dc: isize, width: i32, height: i32) -> isize;
    fn DeleteDC(dc: isize) -> i32;
    fn DeleteObject(obj: isize) -> i32;
    fn SelectObject(dc: isize, obj: isize) -> isize;
    fn GetStockObject(index: i32) -> isize;
    fn SetDCBrushColor(dc: isize, color: u32) -> u32;
    fn SetBkMode(dc: isize, mode: i32) -> i32;
    fn SetTextColor(dc: isize, color: u32) -> u32;
    fn SetBkColor(dc: isize, color: u32) -> u32;
    fn AddFontMemResourceEx(data: *const u8, size: u32, reserved: usize, count: *mut u32) -> isize;
    fn RemoveFontMemResourceEx(handle: isize) -> i32;
    fn CreateFontW(
        h: i32,
        w: i32,
        a: i32,
        b: i32,
        weight: i32,
        italic: u32,
        underline: u32,
        strike: u32,
        charset: u32,
        out: u32,
        clip: u32,
        quality: u32,
        pitch: u32,
        face: *const u16,
    ) -> isize;
    fn BitBlt(
        dst: isize,
        x: i32,
        y: i32,
        w: i32,
        h: i32,
        src: isize,
        sx: i32,
        sy: i32,
        op: u32,
    ) -> i32;
}
#[link(name = "user32")]
extern "system" {
    fn FillRect(dc: isize, rect: *const Rect, brush: isize) -> i32;
    pub(super) fn GetClientRect(hwnd: isize, rect: *mut Rect) -> i32;
    fn DrawTextW(dc: isize, text: *const u16, n: i32, rect: *mut Rect, flags: u32) -> i32;
    fn DrawFocusRect(dc: isize, rect: *const Rect) -> i32;
}

pub(super) const FACE: &str = "Maple Mono";
const BG: u32 = 0x0c1110;
const FIELD: u32 = 0x1c2926;
const TEXT: u32 = 0xe0eee6;
const DIM: u32 = 0x9bb5aa;
const RULE: u32 = 0x517065;
const LIME: u32 = 0xb2fb73;
const CYAN: u32 = 0x6be5d8;
const AMBER: u32 = 0xffbf66;
const LEFT: u32 = 0;
const CENTER: u32 = 1;
const RIGHT: u32 = 2;

// 保留上游完整版权及许可声明，与两份未修改的字体一同发布。
const REGULAR: &[u8; include_bytes!("../../assets/maple-mono/MapleMono-Regular.ttf").len()] =
    include_bytes!("../../assets/maple-mono/MapleMono-Regular.ttf");
const OFL: &[u8; include_bytes!("../../assets/maple-mono/LICENSE.txt").len()] =
    include_bytes!("../../assets/maple-mono/LICENSE.txt");

// 作为同一个只读资源嵌入，避免链接器单独裁掉许可文本。
#[repr(C)]
struct FontResource {
    notice: [u8; OFL.len()],
    regular: [u8; REGULAR.len()],
}
static RESOURCE: FontResource = FontResource {
    notice: *OFL,
    regular: *REGULAR,
};

pub(super) struct Fonts([isize; 2]);

impl Fonts {
    pub(super) fn load() -> Self {
        let files: [&[u8]; 2] = [
            &RESOURCE.regular,
            include_bytes!("../../assets/maple-mono/MapleMono-Bold.ttf"),
        ];
        Self(files.map(|bytes| unsafe {
            let mut count = 0;
            AddFontMemResourceEx(bytes.as_ptr(), bytes.len() as u32, 0, &mut count)
        }))
    }
}

impl Drop for Fonts {
    fn drop(&mut self) {
        for handle in self.0 {
            if handle != 0 {
                unsafe {
                    RemoveFontMemResourceEx(handle);
                }
            }
        }
    }
}

fn color(rgb: u32) -> u32 {
    rgb.swap_bytes() >> 8
}

// 对话框模板的默认字符集可能映射到错误的字形；输入框和仪表显式共用相同的字体参数。
fn font(height: i32, width: i32, weight: i32) -> isize {
    unsafe {
        CreateFontW(
            -height,
            width,
            0,
            0,
            weight,
            0,
            0,
            0,
            1,
            0,
            0,
            5,
            0,
            wide(FACE).as_ptr(),
        )
    }
}

#[derive(Default)]
pub(super) struct ControlFont(std::cell::Cell<isize>);

impl ControlFont {
    pub(super) unsafe fn create(&self, status: isize) -> isize {
        let mut rect = Rect::default();
        GetClientRect(status, &mut rect);
        let handle = font((rect.bottom * 14 + 193) / 386, (rect.right + 43) / 86, 400);
        self.0.set(handle);
        handle
    }
}

impl Drop for ControlFont {
    fn drop(&mut self) {
        unsafe {
            DeleteObject(self.0.get());
        }
    }
}

pub(super) unsafe fn background(dc: isize, edit: bool) -> isize {
    let fill = color(if edit { FIELD } else { BG });
    SetTextColor(dc, color(if edit { LIME } else { DIM }));
    SetBkColor(dc, fill);
    SetDCBrushColor(dc, fill);
    GetStockObject(18)
}

struct Canvas {
    dc: isize,
    sx: f64,
    sy: f64,
}

impl Canvas {
    fn x(&self, x: i32) -> i32 {
        (x as f64 * self.sx).round() as i32
    }

    fn y(&self, y: i32) -> i32 {
        (y as f64 * self.sy).round() as i32
    }

    fn block(&self, x: i32, y: i32, w: i32, h: i32, fill: u32) {
        let rect = Rect {
            left: self.x(x),
            top: self.y(y),
            right: self.x(x + w).max(self.x(x) + 1),
            bottom: self.y(y + h).max(self.y(y) + 1),
        };
        unsafe {
            SetDCBrushColor(self.dc, color(fill));
            FillRect(self.dc, &rect, GetStockObject(18));
        }
    }

    fn text(&self, span: (i32, i32), y: i32, size: i32, rgb: u32, align: u32, text: &str) {
        let mut rect = Rect {
            left: self.x(span.0),
            right: self.x(span.1),
            top: self.y(y - size),
            bottom: self.y(y + size),
        };
        unsafe {
            let weight = if size >= 16 { 700 } else { 400 };
            let font = font(self.y(size), self.x((size * 4 + 3) / 7), weight);
            let old = SelectObject(self.dc, font);
            SetTextColor(self.dc, color(rgb));
            // DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX | DT_END_ELLIPSIS
            DrawTextW(self.dc, wide(text).as_ptr(), -1, &mut rect, 0x8824 | align);
            SelectObject(self.dc, old);
            DeleteObject(font);
        }
    }

    // 标题只保留面板用途和版本，避免和下方的大字标重复。
    fn title(&self) {
        self.block(0, 0, 472, 34, FIELD);
        for (index, height) in [6, 12, 18, 12, 6].into_iter().enumerate() {
            self.block(20 + index as i32 * 4, 17 - height / 2, 2, height, LIME);
        }
        self.text((52, 212), 17, 14, TEXT, LEFT, "ASIO CONTROL PANEL");
        self.text(
            (216, 304),
            17,
            14,
            LIME,
            LEFT,
            concat!("v", env!("CARGO_PKG_VERSION")),
        );
        for x in (310..461).step_by(8) {
            self.block(x, 17, 4, 1, RULE);
        }
    }

    fn button(&self, id: i32, state: u32, view: &View, width: i32, height: i32) {
        // 选中档位沿用 OK 键的反色和方括号，焦点框独立于选中状态。
        let value = option(id);
        let selected = value.is_some_and(|(base, n)| {
            n == if base == RATE {
                view.choice.hz
            } else {
                view.choice.smp
            }
        });
        let (bg, fg) = if state & 1 != 0 {
            (TEXT, BG)
        } else if id == 1 || selected {
            (LIME, BG)
        } else if id == PAGE {
            (FIELD, CYAN)
        } else {
            (FIELD, TEXT)
        };
        let number;
        let label = if let Some((_, n)) = value {
            number = if selected {
                format!("[{n}]")
            } else {
                n.to_string()
            };
            number.as_str()
        } else {
            match id {
                1 => "[ OK ]",
                2 => "[ CANCEL ]",
                CLOSE => "[ X ]",
                PAGE if view.diagnostics => "[ OVERVIEW ]",
                PAGE => "[ DIAGNOSTICS ]",
                _ => "[ APPLY ]",
            }
        };
        self.block(0, 0, width, height, bg);
        self.text((0, width), height / 2, 14, fg, CENTER, label);
        if state & 0x10 != 0 && state & 0x200 == 0 {
            unsafe {
                DrawFocusRect(
                    self.dc,
                    &Rect {
                        left: self.x(3),
                        top: self.y(3),
                        right: self.x(width - 3),
                        bottom: self.y(height - 3),
                    },
                );
            }
        }
    }

    // 五行点阵字标，每行低五位从左到右对应一排亮点。
    fn banner(&self, hz: u32) {
        let s = [15, 16, 14, 1, 30];
        let o = [14, 17, 17, 17, 14];
        let a = [14, 17, 31, 17, 17];
        let letters = [
            s,
            o,
            a,
            [30, 17, 30, 16, 16],
            [16, 16, 16, 16, 31],
            o,
            [15, 16, 16, 16, 15],
            [17, 18, 28, 18, 17],
            a,
            s,
            [31, 4, 4, 4, 31],
            o,
        ];
        for (i, rows) in letters.iter().enumerate() {
            let x = 20 + i as i32 * 36 + (i / 4) as i32 * 14;
            for (row, bits) in rows.iter().enumerate() {
                for col in 0..5 {
                    if bits & (16 >> col) != 0 {
                        self.block(
                            x + col * 6,
                            19 + row as i32 * 6,
                            5,
                            5,
                            if i < 8 { LIME } else { TEXT },
                        );
                    }
                }
            }
        }
        self.text(
            (20, 492),
            69,
            14,
            DIM,
            LEFT,
            &format!("{hz} Hz  /  FLOAT32  /  2 IN + 2 OUT  /  LOOPBACK"),
        );
    }

    // 终端分隔符以逻辑字符宽度定位；缩放后各列仍与数值对齐。
    fn rule(&self, y: i32, joints: &[i32]) {
        for x in (20..=668).step_by(8) {
            self.block(x - 3, y, 6, 1, RULE);
        }
        for &x in joints {
            self.block(x - 4, y, 9, 1, DIM);
            self.block(x, y - 4, 1, 9, DIM);
        }
    }

    fn dashboard(&self, view: &View) {
        self.banner(view.stream.hz);
        let stream = match (view.stream.running, view.stream.frames) {
            (true, _) => "[>] STREAMING",
            (_, Some(_)) => "[=] READY",
            _ => "[-] AUDIO IDLE",
        };
        self.text(
            (491, 668),
            31,
            16,
            if view.stream.running { LIME } else { DIM },
            RIGHT,
            stream,
        );
        let frames = view
            .stream
            .frames
            .unwrap_or(view.stream.preferred.smp as usize);
        self.text(
            (490, 668),
            68,
            14,
            DIM,
            RIGHT,
            &format!("BUF  {frames} smp"),
        );

        for x in [20, 668] {
            self.block(x, 95, 1, 279, RULE);
        }
        self.block(348, 138, 1, 236, RULE);
        self.rule(95, &[20, 668]);
        self.rule(374, &[20, 348, 668]);
        let (quality, _) = view.quality();
        let (tag, accent) = match quality {
            Quality::Local => ("[~]", CYAN),
            Quality::Acquiring => ("[?]", AMBER),
            Quality::Learning => ("[+]", CYAN),
            Quality::Locked => ("[*]", LIME),
            Quality::Holdover | Quality::Degraded => ("[!]", AMBER),
        };
        self.text(
            (36, 280),
            116,
            16,
            accent,
            LEFT,
            &format!("{tag} {}", quality.label()),
        );
        self.text(
            (220, 652),
            116,
            14,
            if matches!(quality, Quality::Holdover | Quality::Degraded) {
                AMBER
            } else {
                DIM
            },
            RIGHT,
            &view.detail(),
        );

        if view.diagnostics {
            self.rule(138, &[20, 348, 668]);
            self.diagnostics(view);
            return;
        }
        for x in [196, 508] {
            self.block(x, 138, 1, 75, RULE);
        }
        self.rule(138, &[20, 196, 348, 508, 668]);
        self.rule(213, &[20, 196, 348, 508, 668]);
        let values = view.metrics();
        let labels = ["OFFSET / ms", "RTT / ms", "DRIFT / ppm", "LATE BLOCKS"];
        for (i, &(x, end)) in [(36, 186), (212, 338), (364, 498), (524, 658)]
            .iter()
            .enumerate()
        {
            let rgb = if values[i] == "—" {
                RULE
            } else if i == 3 && view.stats.blocks > 0 {
                AMBER
            } else {
                TEXT
            };
            self.text((x, end), 158, 14, DIM, LEFT, labels[i]);
            let size = ((end - x) * 7 / (4 * values[i].len() as i32)).clamp(13, 23);
            self.text((x, end), 188, size, rgb, LEFT, &values[i]);
        }
        self.offset_chart(view);
        self.late_chart(view);
    }

    // 使用原有的字号、字符分隔线和左右栏，切换诊断时整个窗口尺寸保持不变。
    fn diagnostics(&self, view: &View) {
        for (column, rows) in view.diagnostic_rows().into_iter().enumerate() {
            let (x, end) = if column == 0 { (36, 332) } else { (364, 652) };
            for (row, (label, value)) in rows.into_iter().enumerate() {
                let y = 158 + row as i32 * 22;
                let heading = row == 0 || (column == 0 && row == 5);
                let alert = column == 0
                    && match row {
                        1..=4 => view.stats.blocks > 0,
                        6 => view.stats.run_blocks > 0,
                        8 | 9 => matches!(value.as_str(), "SLEEP" | "OFF"),
                        _ => false,
                    };
                let ink = if value == "—" {
                    RULE
                } else if alert {
                    AMBER
                } else if heading {
                    CYAN
                } else {
                    TEXT
                };
                let split = x + 8 * (label.len() as i32 + 1);
                self.text(
                    (x, split),
                    y,
                    14,
                    if heading { LIME } else { DIM },
                    LEFT,
                    label,
                );
                let size = if value.len() as i32 * 8 > end - split {
                    13
                } else {
                    14
                };
                self.text((split, end), y, size, ink, RIGHT, &value);
            }
        }
    }

    fn offset_chart(&self, view: &View) {
        let samples = &view.clock.samples;
        self.text((36, 250), 235, 14, CYAN, LEFT, "RAW OFFSET / ms");
        self.text(
            (251, 332),
            235,
            14,
            DIM,
            RIGHT,
            &format!("[{:02}/08]", samples.len()),
        );
        let values = samples.iter().map(|s| s.offset * 1e3);
        let min = values.clone().fold(f64::INFINITY, f64::min);
        let max = values.clone().fold(f64::NEG_INFINITY, f64::max);
        let mid = (min + max) / 2.0;
        let span = (max - min).max(0.01);
        let mut chart = [[b' '; 25]; 6];
        let mut prev: Option<usize> = None;
        // 星号是实际采样。仅连接相邻样本，单个采样不虚构趋势。
        for (i, v) in values.enumerate() {
            let x = 24 - (samples.len() - 1 - i) * 3;
            let y = (2.5 - (v - mid) * 5.0 / span).round().clamp(0.0, 5.0) as usize;
            if let Some(last) = prev {
                let symbol = if last == y {
                    b'-'
                } else if last < y {
                    b'\\'
                } else {
                    b'/'
                };
                for step in 1..3 {
                    let row: usize = (last * (3 - step) + y * step + 1) / 3;
                    chart[row][x - 3 + step] = symbol;
                }
            }
            chart[y][x] = b'*';
            prev = Some(y);
        }
        for (i, row) in chart.iter().enumerate() {
            let y = 261 + i as i32 * 18;
            if !samples.is_empty() && (i == 0 || i == 5) {
                let v = if i == 0 {
                    mid + span * 0.5
                } else {
                    mid - span * 0.5
                };
                self.text((27, 108), y, 13, DIM, RIGHT, &format!("{v:.3}"));
            }
            self.text((112, 332), y, 14, RULE, LEFT, "| .  .  .  .  .  .  .  .  .");
            self.text((128, 334), y, 14, CYAN, LEFT, &String::from_utf8_lossy(row));
        }
        if samples.is_empty() {
            self.block(32, 283, 303, 40, BG);
            self.text((32, 335), 302, 14, DIM, CENTER, "< NO NTP SAMPLES >");
        }
    }

    fn late_chart(&self, view: &View) {
        let h = &view.history;
        self.text((364, 553), 235, 14, LIME, LEFT, "NEW LATE BLOCKS");
        self.text((549, 652), 235, 14, DIM, RIGHT, "[30 TICKS]");
        let peak = h.bars.iter().copied().max().unwrap_or(0).max(1);
        for row in 0..6 {
            let y = 261 + row * 18;
            if row == 0 || row == 5 {
                self.text(
                    (353, 392),
                    y,
                    13,
                    DIM,
                    RIGHT,
                    &if row == 0 {
                        peak.to_string()
                    } else {
                        "0".into()
                    },
                );
            }
            self.text(
                (396, 657),
                y,
                14,
                RULE,
                LEFT,
                "| . . . . . . . . . . . . . . .",
            );
            let mut bars = [b' '; 30];
            let mut baseline = [b' '; 30];
            for (i, &n) in h.bars.iter().enumerate().skip(30 - h.count) {
                if n > 0 && (n as f64 * 6.0 / peak as f64).ceil() as i32 >= 6 - row {
                    bars[i] = b'#';
                } else if n == 0 && row == 5 {
                    baseline[i] = b'_';
                }
            }
            self.text(
                (412, 657),
                y,
                14,
                AMBER,
                LEFT,
                &String::from_utf8_lossy(&bars),
            );
            if row == 5 {
                self.text(
                    (412, 657),
                    y,
                    14,
                    LIME,
                    LEFT,
                    &String::from_utf8_lossy(&baseline),
                );
            }
        }
    }
}

// 提示符和方括号不属于编辑文本，复制地址时不会带入装饰字符。
pub(super) unsafe fn host_frame(item: &Item, focused: bool) {
    let canvas = Canvas {
        dc: item.dc,
        sx: (item.rect.right - item.rect.left) as f64 / 648.0,
        sy: (item.rect.bottom - item.rect.top) as f64 / 36.0,
    };
    let edge = if focused { LIME } else { RULE };
    canvas.block(0, 0, 648, 36, FIELD);
    for x in [0, 640] {
        canvas.block(x, 0, 8, 2, edge);
        canvas.block(x, 34, 8, 2, edge);
    }
    for x in [0, 646] {
        canvas.block(x, 0, 2, 36, edge);
    }
    let mode = SetBkMode(item.dc, 1);
    canvas.text(
        (6, 32),
        18,
        16,
        if focused { CYAN } else { DIM },
        CENTER,
        ">",
    );
    SetBkMode(item.dc, mode);
}

// 先绘制到内存位图，避免每秒刷新时闪烁。退出前还原并释放位图和 DC。
pub(super) unsafe fn item(item: &Item, view: &View) {
    let w = item.rect.right - item.rect.left;
    let h = item.rect.bottom - item.rect.top;
    let dc = CreateCompatibleDC(item.dc);
    if dc == 0 {
        return;
    }
    let bitmap = CreateCompatibleBitmap(item.dc, w, h);
    if bitmap == 0 {
        DeleteDC(dc);
        return;
    }
    let old = SelectObject(dc, bitmap);
    SetBkMode(dc, 1);

    let (width, height) = match item.id as i32 {
        STATUS => (688, 386),
        TITLE => (472, 34),
        PAGE => (160, 34),
        CLOSE => (56, 34),
        id if option(id).is_some() => (80, 34),
        _ => (100, 40),
    };
    let canvas = Canvas {
        dc,
        sx: w as f64 / width as f64,
        sy: h as f64 / height as f64,
    };
    canvas.block(0, 0, width, height, BG);
    match item.id as i32 {
        STATUS => canvas.dashboard(view),
        TITLE => canvas.title(),
        id => canvas.button(id, item.state, view, width, height),
    }
    BitBlt(
        item.dc,
        item.rect.left,
        item.rect.top,
        w,
        h,
        dc,
        0,
        0,
        0xcc0020,
    );
    SelectObject(dc, old);
    DeleteObject(bitmap);
    DeleteDC(dc);
}
