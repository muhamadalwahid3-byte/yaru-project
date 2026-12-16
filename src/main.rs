//! Pemantau sistem ringan bergaya Ubuntu (Yaru).
//! Win32 + GDI murni: tanpa GPU, tanpa framework UI, berbasis event (GetMessage).
#![windows_subsystem = "windows"]

use std::mem::{size_of, zeroed};
use std::ptr::{addr_of_mut, null, null_mut};

use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::ProcessStatus::*;
use windows_sys::Win32::System::SystemInformation::*;
use windows_sys::Win32::System::Threading::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

// ---------- Warna (COLORREF = 0x00BBGGRR) ----------
const fn rgb(r: u8, g: u8, b: u8) -> u32 {
    (r as u32) | ((g as u32) << 8) | ((b as u32) << 16)
}

const ACCENT: u32 = rgb(233, 84, 32); // oranye Ubuntu
const AUBERGINE: u32 = rgb(44, 0, 30); // ungu terong Ubuntu
const WHITE: u32 = rgb(255, 255, 255);

struct Theme {
    bg: u32,
    panel: u32,
    sidebar: u32,
    text: u32,
    muted: u32,
    track: u32,
    hover: u32,
}

const DARK: Theme = Theme {
    bg: rgb(48, 48, 48),
    panel: rgb(61, 61, 61),
    sidebar: rgb(41, 41, 41),
    text: rgb(255, 255, 255),
    muted: rgb(174, 167, 159),
    track: rgb(88, 88, 88),
    hover: rgb(66, 66, 66),
};

const LIGHT: Theme = Theme {
    bg: rgb(244, 242, 240),
    panel: rgb(255, 255, 255),
    sidebar: rgb(235, 233, 231),
    text: rgb(51, 51, 51),
    muted: rgb(119, 110, 100),
    track: rgb(222, 219, 215),
    hover: rgb(222, 219, 215),
};

// ---------- Layout (piksel pada 96 DPI) ----------
const HDR: i32 = 48;
const SB: i32 = 200;
const ROW_H: i32 = 38;
const ROW_GAP: i32 = 44;

const TIMER_ID: usize = 1;

// ---------- State ----------
struct State {
    page: u8,
    dark: bool,
    hover: i32,
    dpi: i32,
    font: HFONT,
    font_b: HFONT,
    font_s: HFONT,
    font_l: HFONT,
    last_idle: u64,
    last_total: u64,
    cpu: u32,
    mem_load: u32,
    total_mb: u64,
    used_mb: u64,
    proc_kb: usize,
    ticks: u32,
}

static mut ST: State = State {
    page: 0,
    dark: true,
    hover: -1,
    dpi: 96,
    font: null_mut(),
    font_b: null_mut(),
    font_s: null_mut(),
    font_l: null_mut(),
    last_idle: 0,
    last_total: 0,
    cpu: 0,
    mem_load: 0,
    total_mb: 0,
    used_mb: 0,
    proc_kb: 0,
    ticks: 0,
};

fn st() -> &'static mut State {
    unsafe { &mut *addr_of_mut!(ST) }
}

fn sc(v: i32) -> i32 {
    v * st().dpi / 96
}

fn w(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

// ---------- Statistik ----------
unsafe fn update_stats() -> bool {
    let s = st();
    let before = (s.cpu, s.used_mb, s.proc_kb / 64);

    let mut ms: MEMORYSTATUSEX = zeroed();
    ms.dwLength = size_of::<MEMORYSTATUSEX>() as u32;
    if GlobalMemoryStatusEx(&mut ms) != 0 {
        s.mem_load = ms.dwMemoryLoad;
        s.total_mb = ms.ullTotalPhys >> 20;
        s.used_mb = (ms.ullTotalPhys - ms.ullAvailPhys) >> 20;
    }

    let mut idle: FILETIME = zeroed();
    let mut kernel: FILETIME = zeroed();
    let mut user: FILETIME = zeroed();
    if GetSystemTimes(&mut idle, &mut kernel, &mut user) != 0 {
        let f = |t: FILETIME| ((t.dwHighDateTime as u64) << 32) | t.dwLowDateTime as u64;
        let idle_v = f(idle);
        let total_v = f(kernel) + f(user); // kernel sudah termasuk idle
        let di = idle_v.wrapping_sub(s.last_idle);
        let dt = total_v.wrapping_sub(s.last_total);
        if s.last_total != 0 && dt > 0 {
            s.cpu = (100 - (di * 100 / dt).min(100)) as u32;
        }
        s.last_idle = idle_v;
        s.last_total = total_v;
    }

    let mut pmc: PROCESS_MEMORY_COUNTERS = zeroed();
    pmc.cb = size_of::<PROCESS_MEMORY_COUNTERS>() as u32;
    if K32GetProcessMemoryInfo(GetCurrentProcess(), &mut pmc, pmc.cb) != 0 {
        s.proc_kb = pmc.WorkingSetSize / 1024;
    }

    before != (s.cpu, s.used_mb, s.proc_kb / 64)
}

unsafe fn trim_memory() {
    K32EmptyWorkingSet(GetCurrentProcess());
}

// ---------- Primitif gambar ----------
unsafe fn rect(dc: HDC, l: i32, t: i32, r: i32, b: i32, c: u32) {
    let br = CreateSolidBrush(c);
    let rc = RECT { left: l, top: t, right: r, bottom: b };
    FillRect(dc, &rc, br);
    DeleteObject(br);
}

unsafe fn rrect(dc: HDC, l: i32, t: i32, r: i32, b: i32, rad: i32, c: u32) {
    let br = CreateSolidBrush(c);
    let pen = CreatePen(PS_NULL, 0, 0);
    let ob = SelectObject(dc, br);
    let op = SelectObject(dc, pen);
    RoundRect(dc, l, t, r, b, rad, rad);
    SelectObject(dc, ob);
    SelectObject(dc, op);
    DeleteObject(br);
    DeleteObject(pen);
}

unsafe fn text(dc: HDC, x: i32, y: i32, s: &str, c: u32, font: HFONT) {
    SelectObject(dc, font);
    SetTextColor(dc, c);
    let v: Vec<u16> = s.encode_utf16().collect();
    TextOutW(dc, x, y, v.as_ptr(), v.len() as i32);
}

unsafe fn make_font(face: &str, px: i32, weight: i32) -> HFONT {
    let f = w(face);
    CreateFontW(-px, 0, 0, 0, weight, 0, 0, 0, 1, 0, 0, 5, 0, f.as_ptr())
}

unsafe fn pick_face(dc: HDC) -> &'static str {
    // Pakai font Ubuntu jika terpasang, jika tidak Segoe UI.
    let probe = make_font("Ubuntu", 14, 400);
    let old = SelectObject(dc, probe);
    let mut buf = [0u16; 64];
    let n = GetTextFaceW(dc, 64, buf.as_mut_ptr());
    SelectObject(dc, old);
    DeleteObject(probe);
    let got = String::from_utf16_lossy(&buf[..(n.max(1) as usize - 1).min(63)]);
    if got.eq_ignore_ascii_case("Ubuntu") {
        "Ubuntu"
    } else {
        "Segoe UI"
    }
}

// ---------- Geometri ----------
fn sidebar_hit(x: i32, y: i32) -> i32 {
    for i in 0..3 {
        let top = sc(HDR + 12 + i * ROW_GAP);
        if x >= sc(8) && x <= sc(SB - 8) && y >= top && y <= top + sc(ROW_H) {
            return i;
        }
    }
    -1
}

fn style_card(i: i32) -> (i32, i32, i32, i32) {
    let l = sc(SB + 28) + i * sc(232);
    let t = sc(HDR + 64);
    (l, t, l + sc(212), t + sc(150))
}

// ---------- Menggambar ----------
unsafe fn card(dc: HDC, x: i32, y: i32, wd: i32, t: &Theme, title: &str, value: &str, pct: u32) {
    let s = st();
    let h = sc(96);
    rrect(dc, x, y, x + wd, y + h, sc(12), t.panel);
    text(dc, x + sc(16), y + sc(12), title, t.muted, s.font_s);
    text(dc, x + sc(16), y + sc(32), value, t.text, s.font_l);
    let bx = x + sc(16);
    let bw = wd - sc(32);
    let by = y + h - sc(24);
    rrect(dc, bx, by, bx + bw, by + sc(10), sc(10), t.track);
    let fw = (bw * pct.min(100) as i32 / 100).max(if pct > 0 { sc(10) } else { 0 });
    if fw > 0 {
        rrect(dc, bx, by, bx + fw, by + sc(10), sc(10), ACCENT);
    }
}

unsafe fn draw(dc: HDC, wd: i32, h: i32) {
    let s = st();
    let t = if s.dark { &DARK } else { &LIGHT };
    SetBkMode(dc, TRANSPARENT as i32);
    rect(dc, 0, 0, wd, h, t.bg);

    // Header aubergine
    rect(dc, 0, 0, wd, sc(HDR), AUBERGINE);
    rect(dc, 0, sc(HDR) - sc(2), wd, sc(HDR), ACCENT);
    text(dc, sc(16), sc(12), "Pemantau Sistem", WHITE, s.font_b);

    // Sidebar
    rect(dc, 0, sc(HDR), sc(SB), h, t.sidebar);
    let items = ["Ringkasan", "Memori", "Tampilan"];
    for (i, name) in items.iter().enumerate() {
        let y = sc(HDR + 12 + i as i32 * ROW_GAP);
        let sel = s.page as usize == i;
        if sel {
            rrect(dc, sc(8), y, sc(SB - 8), y + sc(ROW_H), sc(10), ACCENT);
        } else if s.hover == i as i32 {
            rrect(dc, sc(8), y, sc(SB - 8), y + sc(ROW_H), sc(10), t.hover);
        }
        text(dc, sc(22), y + sc(9), name, if sel { WHITE } else { t.text }, s.font);
    }

    // Konten
    let cx = sc(SB + 28);
    let cw = wd - cx - sc(28);
    let top = sc(HDR + 24);

    match s.page {
        0 => {
            card(
                dc, cx, top, cw, t, "Memori sistem",
                &format!("{} / {} MB", s.used_mb, s.total_mb),
                s.mem_load,
            );
            card(dc, cx, top + sc(112), cw, t, "Prosesor", &format!("{}%", s.cpu), s.cpu);
            let mb = s.proc_kb as f32 / 1024.0;
            card(
                dc, cx, top + sc(224), cw, t, "Memori aplikasi ini",
                &format!("{:.1} MB", mb),
                ((s.proc_kb * 100) / (64 * 1024)) as u32,
            );
        }
        1 => {
            text(dc, cx, top, "Detail memori", t.text, s.font_l);
            let rows = [
                ("Total", format!("{} MB", s.total_mb)),
                ("Terpakai", format!("{} MB", s.used_mb)),
                ("Tersedia", format!("{} MB", s.total_mb.saturating_sub(s.used_mb))),
                ("Beban memori", format!("{}%", s.mem_load)),
                ("Working set aplikasi", format!("{} KB", s.proc_kb)),
            ];
            let py = top + sc(44);
            rrect(dc, cx, py, cx + cw, py + sc(rows.len() as i32 * 44 + 16), sc(12), t.panel);
            for (i, (k, v)) in rows.iter().enumerate() {
                let y = py + sc(16) + sc(i as i32 * 44);
                text(dc, cx + sc(18), y, k, t.muted, s.font);
                text(dc, cx + cw / 2, y, v, t.text, s.font);
            }
        }
        _ => {
            text(dc, cx, top, "Gaya", t.text, s.font_l);
            for i in 0..2 {
                let (l, tp, r, b) = style_card(i);
                let selected = (i == 1) == s.dark;
                if selected {
                    rrect(dc, l - sc(3), tp - sc(3), r + sc(3), b + sc(3), sc(14), ACCENT);
                }
                let pv = if i == 1 { &DARK } else { &LIGHT };
                rrect(dc, l, tp, r, b, sc(12), pv.bg);
                // pratinjau jendela mini
                rrect(dc, l + sc(14), tp + sc(14), r - sc(14), tp + sc(34), sc(6), AUBERGINE);
                rrect(dc, l + sc(14), tp + sc(42), l + sc(70), b - sc(14), sc(6), pv.sidebar);
                rrect(dc, l + sc(78), tp + sc(42), r - sc(14), tp + sc(70), sc(6), pv.panel);
                rrect(dc, l + sc(78), tp + sc(78), r - sc(14), tp + sc(92), sc(6), ACCENT);
                let label = if i == 1 { "Gelap" } else { "Terang" };
                text(dc, l, b + sc(10), label, t.text, s.font);
            }
        }
    }
}

unsafe fn paint(hwnd: HWND) {
    let mut ps: PAINTSTRUCT = zeroed();
    let hdc = BeginPaint(hwnd, &mut ps);
    let mut rc: RECT = zeroed();
    GetClientRect(hwnd, &mut rc);
    let (wd, h) = (rc.right, rc.bottom);
    if wd > 0 && h > 0 {
        // Double buffering: tanpa kedip, bitmap dibuat dan dibebaskan tiap paint
        let mdc = CreateCompatibleDC(hdc);
        let bmp = CreateCompatibleBitmap(hdc, wd, h);
        let old = SelectObject(mdc, bmp);
        draw(mdc, wd, h);
        BitBlt(hdc, 0, 0, wd, h, mdc, 0, 0, SRCCOPY);
        SelectObject(mdc, old);
        DeleteObject(bmp);
        DeleteDC(mdc);
    }
    EndPaint(hwnd, &ps);
}

// ---------- Window procedure ----------
unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_CREATE => {
            let s = st();
            let dc = GetDC(hwnd);
            let face = pick_face(dc);
            ReleaseDC(hwnd, dc);
            s.font = make_font(face, sc(15), 400);
            s.font_b = make_font(face, sc(18), 700);
            s.font_s = make_font(face, sc(13), 400);
            s.font_l = make_font(face, sc(22), 700);
            update_stats();
            SetTimer(hwnd, TIMER_ID, 1000, None);
            0
        }
        WM_PAINT => {
            paint(hwnd);
            0
        }
        WM_ERASEBKGND => 1,
        WM_TIMER => {
            let s = st();
            s.ticks += 1;
            let changed = update_stats();
            if changed {
                InvalidateRect(hwnd, null(), 0);
            }
            if s.ticks % 30 == 0 {
                trim_memory();
            }
            0
        }
        WM_SIZE => {
            if wp as u32 == SIZE_MINIMIZED {
                KillTimer(hwnd, TIMER_ID); // tidak ada kerja sama sekali saat diminimalkan
                trim_memory();
            } else {
                SetTimer(hwnd, TIMER_ID, 1000, None);
                update_stats();
                InvalidateRect(hwnd, null(), 0);
            }
            0
        }
        WM_GETMINMAXINFO => {
            let mmi = lp as *mut MINMAXINFO;
            (*mmi).ptMinTrackSize.x = sc(640);
            (*mmi).ptMinTrackSize.y = sc(460);
            0
        }
        WM_MOUSEMOVE => {
            let x = (lp & 0xFFFF) as i16 as i32;
            let y = ((lp >> 16) & 0xFFFF) as i16 as i32;
            let hv = sidebar_hit(x, y);
            let s = st();
            if hv != s.hover {
                s.hover = hv;
                InvalidateRect(hwnd, null(), 0);
            }
            0
        }
        WM_LBUTTONDOWN => {
            let x = (lp & 0xFFFF) as i16 as i32;
            let y = ((lp >> 16) & 0xFFFF) as i16 as i32;
            let s = st();
            let hit = sidebar_hit(x, y);
            if hit >= 0 {
                s.page = hit as u8;
            } else if s.page == 2 {
                for i in 0..2 {
                    let (l, t, r, b) = style_card(i);
                    if x >= l && x <= r && y >= t && y <= b {
                        s.dark = i == 1;
                    }
                }
            }
            InvalidateRect(hwnd, null(), 0);
            0
        }
        WM_DESTROY => {
            let s = st();
            for f in [s.font, s.font_b, s.font_s, s.font_l] {
                if !f.is_null() {
                    DeleteObject(f);
                }
            }
            PostQuitMessage(0);
            0
        }
        _ => DefWindowProcW(hwnd, msg, wp, lp),
    }
}

fn main() {
    unsafe {
        SetProcessDPIAware();

        let screen = GetDC(null_mut());
        st().dpi = GetDeviceCaps(screen, LOGPIXELSX as i32).max(96);
        ReleaseDC(null_mut(), screen);

        let hinst = GetModuleHandleW(null());
        let class = w("YaruMonitor");
        let wc = WNDCLASSW {
            style: CS_HREDRAW | CS_VREDRAW,
            lpfnWndProc: Some(wndproc),
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: hinst,
            hIcon: null_mut(),
            hCursor: LoadCursorW(null_mut(), IDC_ARROW),
            hbrBackground: null_mut(),
            lpszMenuName: null(),
            lpszClassName: class.as_ptr(),
        };
        RegisterClassW(&wc);

        let title = w("Pemantau Sistem");
        let hwnd = CreateWindowExW(
            0,
            class.as_ptr(),
            title.as_ptr(),
            WS_OVERLAPPEDWINDOW | WS_VISIBLE,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            sc(860),
            sc(540),
            null_mut(),
            null_mut(),
            hinst,
            null(),
        );
        if hwnd.is_null() {
            return;
        }

        trim_memory();

        // Loop berbasis event: GetMessage memblokir, jadi CPU 0% saat idle.
        let mut msg: MSG = zeroed();
        while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
}
