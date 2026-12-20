//! The bits of Win32 the plugin host needs: loading DLLs, the editor windows, the registry key of the VST2 folder.
#![allow(clippy::upper_case_acronyms)]
use std::ffi::c_void;
use std::sync::Mutex;

pub type HWND = isize;

#[repr(C)]
struct WNDCLASSEXW {
    cb_size: u32,
    style: u32,
    wnd_proc: unsafe extern "system" fn(HWND, u32, usize, isize) -> isize,
    cls_extra: i32,
    wnd_extra: i32,
    instance: isize,
    icon: isize,
    cursor: isize,
    background: isize,
    menu_name: *const u16,
    class_name: *const u16,
    icon_sm: isize,
}

#[repr(C)]
#[derive(Default)]
struct RECT {
    left: i32,
    top: i32,
    right: i32,
    bottom: i32,
}

#[link(name = "gdi32")]
extern "system" {
    fn CreateSolidBrush(color: u32) -> isize;
    fn DeleteObject(o: isize) -> i32;
    fn SetBkMode(dc: isize, mode: i32) -> i32;
    fn SetTextColor(dc: isize, color: u32) -> u32;
    fn SelectObject(dc: isize, o: isize) -> isize;
    fn CreateFontW(h: i32, w: i32, esc: i32, orient: i32, weight: i32, italic: u32, underline: u32, strike: u32, charset: u32,
        out: u32, clip: u32, quality: u32, pitch: u32, face: *const u16) -> isize;
}

#[link(name = "user32")]
extern "system" {
    fn RegisterClassExW(c: *const WNDCLASSEXW) -> u16;
    fn CreateWindowExW(ex: u32, class: *const u16, name: *const u16, style: u32, x: i32, y: i32, w: i32, h: i32, parent: HWND, menu: isize, inst: isize, param: *mut c_void) -> HWND;
    fn DefWindowProcW(h: HWND, m: u32, w: usize, l: isize) -> isize;
    fn DestroyWindow(h: HWND) -> i32;
    fn ShowWindow(h: HWND, cmd: i32) -> i32;
    fn SetWindowPos(h: HWND, after: HWND, x: i32, y: i32, w: i32, h: i32, flags: u32) -> i32;
    fn AdjustWindowRectEx(r: *mut RECT, style: u32, menu: i32, ex: u32) -> i32;
    fn GetForegroundWindow() -> HWND;
    fn GetWindowThreadProcessId(h: HWND, pid: *mut u32) -> u32;
    fn SetForegroundWindow(h: HWND) -> i32;
    fn IsWindow(h: HWND) -> i32;
    fn LoadCursorW(inst: isize, name: *const u16) -> isize;
    fn SetWindowTextW(h: HWND, text: *const u16) -> i32;
    fn PeekMessageW(msg: *mut [u8; 48], h: HWND, min: u32, max: u32, remove: u32) -> i32;
    fn TranslateMessage(msg: *const [u8; 48]) -> i32;
    fn DispatchMessageW(msg: *const [u8; 48]) -> isize;
    fn BeginPaint(h: HWND, ps: *mut [u8; 72]) -> isize;
    fn EndPaint(h: HWND, ps: *const [u8; 72]) -> i32;
    fn FillRect(dc: isize, r: *const RECT, brush: isize) -> i32;
    fn DrawTextW(dc: isize, text: *const u16, n: i32, r: *mut RECT, format: u32) -> i32;
    fn InvalidateRect(h: HWND, r: *const RECT, erase: i32) -> i32;
    fn GetClientRect(h: HWND, r: *mut RECT) -> i32;
    fn MoveWindow(h: HWND, x: i32, y: i32, w: i32, hh: i32, repaint: i32) -> i32;
    fn SetCapture(h: HWND) -> HWND;
    fn ReleaseCapture() -> i32;
    fn EnumChildWindows(parent: HWND, f: unsafe extern "system" fn(HWND, isize) -> i32, l: isize) -> i32;
}

#[link(name = "kernel32")]
extern "system" {
    fn GetModuleHandleW(name: *const u16) -> isize;
    fn LoadLibraryExW(name: *const u16, file: isize, flags: u32) -> isize;
    fn GetProcAddress(m: isize, name: *const u8) -> *mut c_void;
    fn GetCurrentProcessId() -> u32;
    fn GetLastError() -> u32;
}

#[link(name = "advapi32")]
extern "system" {
    fn RegGetValueW(key: isize, sub: *const u16, value: *const u16, flags: u32, ty: *mut u32, data: *mut c_void, len: *mut u32) -> i32;
}

pub fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// A plugin DLL. Plugins are never unloaded: many of them leave threads behind that would crash after FreeLibrary.
#[derive(Clone, Copy)]
pub struct Lib(isize);

unsafe impl Send for Lib {}
unsafe impl Sync for Lib {}

static LIBS: Mutex<Vec<(String, isize)>> = Mutex::new(Vec::new());

impl Lib {
    pub fn open(path: &std::path::Path) -> Result<Lib, String> {
        let key = path.to_string_lossy().to_lowercase();
        if let Some((_, h)) = LIBS.lock().unwrap().iter().find(|(p, _)| *p == key) {
            return Ok(Lib(*h));
        }
        let w = wide(&path.to_string_lossy());
        // LOAD_WITH_ALTERED_SEARCH_PATH: the DLLs next to the plugin are found
        let h = unsafe { LoadLibraryExW(w.as_ptr(), 0, 0x8) };
        if h == 0 {
            let e = unsafe { GetLastError() };
            return Err(match e {
                193 => "это 32-битный плагин, а программа 64-битная".to_string(),
                126 => "не найдена DLL, нужная плагину (установите Visual C++ Redistributable)".to_string(),
                2 | 3 => "файл не найден".to_string(),
                _ => format!("Windows не смогла загрузить файл (код {e})"),
            });
        }
        LIBS.lock().unwrap().push((key, h));
        Ok(Lib(h))
    }

    pub fn handle(&self) -> isize {
        self.0
    }

    pub fn sym(&self, name: &str) -> Option<*mut c_void> {
        let mut n: Vec<u8> = name.bytes().collect();
        n.push(0);
        let p = unsafe { GetProcAddress(self.0, n.as_ptr()) };
        (!p.is_null()).then_some(p)
    }
}

/// windows whose close button was pressed; the host closes the editor and then the window
static CLOSED: Mutex<Vec<HWND>> = Mutex::new(Vec::new());

pub fn take_closed() -> Vec<HWND> {
    std::mem::take(&mut *CLOSED.lock().unwrap())
}

// ---------------------------------------------------------------- the header of an editor window (Ableton/Bitwig style)

/// Height of the bar above the plugin's own editor.
pub const HEAD: i32 = 34;

/// What the header of one editor window shows: the plugin on or off, the user preset, A or B, dry/wet.
#[derive(Clone, Default)]
pub struct Header {
    pub on: bool,
    pub preset: String,
    /// 1 = A, 2 = B is the version playing
    pub ab: u8,
    /// dry/wet of an effect (0..1); None for an instrument (no ruler shown)
    pub mix: Option<f32>,
    /// plays in a process of its own
    pub sandbox: bool,
}

/// A click in a header, for the UI thread to carry out.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum HeaderAction { Toggle, Prev, Next, Save, A, B, Mix(f32), Automate, Sandbox }

#[derive(Clone, Copy, PartialEq)]
enum Part { Power, Prev, Name, Next, Save, A, B, Auto, Shield, Mix }

struct Headed { window: HWND, child: HWND, header: Header, dragging: bool }

static HEADERS: Mutex<Vec<Headed>> = Mutex::new(Vec::new());
static ACTIONS: Mutex<Vec<(HWND, HeaderAction)>> = Mutex::new(Vec::new());

/// The clicks in editor headers since the last call.
pub fn take_header_actions() -> Vec<(HWND, HeaderAction)> {
    std::mem::take(&mut *ACTIONS.lock().unwrap())
}

/// The window the plugin draws its editor into: under the header (the window itself when it has none).
pub fn editor_parent(window: HWND) -> HWND {
    HEADERS.lock().unwrap().iter().find(|e| e.window == window).map_or(window, |e| e.child)
}

/// What the header of `window` shows; repainted when it changed.
pub fn set_header(window: HWND, header: Header) {
    let mut list = HEADERS.lock().unwrap();
    let Some(entry) = list.iter_mut().find(|e| e.window == window) else { return };
    let same = entry.header.sandbox == header.sandbox && entry.header.on == header.on && entry.header.preset == header.preset && entry.header.ab == header.ab
        && entry.header.mix.map(|m| (m * 100.0).round()) == header.mix.map(|m| (m * 100.0).round());
    entry.header = header;
    if !same {
        let bar = RECT { left: 0, top: 0, right: 4000, bottom: HEAD };
        unsafe { InvalidateRect(window, &bar, 0); }
    }
}

fn parts(width: i32) -> Vec<(Part, RECT)> {
    let mut x = 8;
    let mut out = Vec::new();
    let mut put = |part: Part, w: i32, out: &mut Vec<(Part, RECT)>, x: &mut i32| {
        out.push((part, RECT { left: *x, top: 5, right: *x + w, bottom: HEAD - 5 }));
        *x += w + 6;
    };
    put(Part::Power, 64, &mut out, &mut x);
    x += 6;
    put(Part::Prev, 24, &mut out, &mut x);
    x -= 2;
    put(Part::Name, (width - 700).clamp(90, 200), &mut out, &mut x);
    x -= 2;
    put(Part::Next, 24, &mut out, &mut x);
    put(Part::Save, 84, &mut out, &mut x);
    x += 6;
    put(Part::A, 26, &mut out, &mut x);
    x -= 3;
    put(Part::B, 26, &mut out, &mut x);
    x += 6;
    put(Part::Auto, 118, &mut out, &mut x);
    put(Part::Shield, 88, &mut out, &mut x);
    x += 2;
    put(Part::Mix, 120, &mut out, &mut x);
    out
}

fn mix_at(r: &RECT, px: i32) -> f32 {
    ((px - r.left - 52) as f32 / (r.right - r.left - 56).max(1) as f32).clamp(0.0, 1.0)
}

const fn bgr(rgb: u32) -> u32 { ((rgb & 0xFF) << 16) | (rgb & 0xFF00) | ((rgb >> 16) & 0xFF) }

unsafe fn paint_header(h: HWND) {
    let mut ps = [0u8; 72];
    let dc = BeginPaint(h, &mut ps);
    let mut client = RECT::default();
    GetClientRect(h, &mut client);
    let header = HEADERS.lock().unwrap().iter().find(|e| e.window == h).map(|e| e.header.clone());
    if let Some(header) = header {
        let fill = |r: &RECT, rgb: u32| { let b = CreateSolidBrush(bgr(rgb)); FillRect(dc, r, b); DeleteObject(b); };
        fill(&RECT { left: 0, top: 0, right: client.right, bottom: HEAD }, 0x14222E);
        fill(&RECT { left: 0, top: HEAD - 1, right: client.right, bottom: HEAD }, 0x2A4152);
        let face = wide("Segoe UI");
        let font = CreateFontW(-13, 0, 0, 0, 600, 0, 0, 0, 1, 0, 0, 5, 0, face.as_ptr());
        let old = SelectObject(dc, font);
        SetBkMode(dc, 1);
        let text = |r: &RECT, s: &str, rgb: u32, align: u32| {
            let t = wide(s);
            let mut r = RECT { left: r.left + 4, top: r.top, right: r.right - 4, bottom: r.bottom };
            SetTextColor(dc, bgr(rgb));
            DrawTextW(dc, t.as_ptr(), -1, &mut r, align | 0x4 | 0x20 | 0x8000); // VCENTER | SINGLELINE | END_ELLIPSIS
        };
        const ACCENT: u32 = 0x4FD8F5;
        const CELL: u32 = 0x22384A;
        const INK: u32 = 0xE6EEF4;
        const DIM: u32 = 0x8CA3B4;
        for (part, r) in parts(client.right) {
            if r.left >= client.right { break; }
            match part {
                Part::Power => {
                    fill(&r, if header.on { ACCENT } else { CELL });
                    text(&r, if header.on { "⏻ Вкл" } else { "⏻ Выкл" }, if header.on { 0x08131D } else { DIM }, 1);
                }
                Part::Prev | Part::Next => { fill(&r, CELL); text(&r, if part == Part::Prev { "◀" } else { "▶" }, INK, 1); }
                Part::Name => {
                    fill(&r, 0x0E1A24);
                    text(&r, if header.preset.is_empty() { "Пресет: —" } else { &header.preset }, if header.preset.is_empty() { DIM } else { INK }, 0);
                }
                Part::Save => { fill(&r, CELL); text(&r, "Сохранить", INK, 1); }
                Part::Auto => { fill(&r, CELL); text(&r, "Автоматизировать", INK, 1); }
                Part::Shield => {
                    fill(&r, if header.sandbox { ACCENT } else { CELL });
                    text(&r, "Песочница", if header.sandbox { 0x08131D } else { INK }, 1);
                }
                Part::A | Part::B => {
                    let lit = header.ab == if part == Part::A { 1 } else { 2 };
                    fill(&r, if lit { ACCENT } else { CELL });
                    text(&r, if part == Part::A { "A" } else { "B" }, if lit { 0x08131D } else { INK }, 1);
                }
                Part::Mix => {
                    let Some(mix) = header.mix else { continue };
                    text(&RECT { left: r.left, top: r.top, right: r.left + 52, bottom: r.bottom }, "Dry/Wet", DIM, 0);
                    let rail = RECT { left: r.left + 52, top: r.top + 9, right: r.right - 4, bottom: r.top + 15 };
                    fill(&rail, CELL);
                    let x = rail.left + ((rail.right - rail.left) as f32 * mix) as i32;
                    fill(&RECT { left: rail.left, top: rail.top, right: x, bottom: rail.bottom }, ACCENT);
                    fill(&RECT { left: x - 3, top: r.top + 4, right: x + 3, bottom: r.bottom - 4 }, INK);
                    text(&RECT { left: r.right + 2, top: r.top, right: r.right + 48, bottom: r.bottom }, &format!("{}%", (mix * 100.0).round()), DIM, 0);
                }
            }
        }
        SelectObject(dc, old);
        DeleteObject(font);
    }
    EndPaint(h, &ps);
}

unsafe extern "system" fn wnd_proc(h: HWND, m: u32, w: usize, l: isize) -> isize {
    const WM_CLOSE: u32 = 0x0010;
    const WM_PAINT: u32 = 0x000F;
    const WM_SIZE: u32 = 0x0005;
    const WM_LBUTTONDOWN: u32 = 0x0201;
    const WM_LBUTTONUP: u32 = 0x0202;
    const WM_MOUSEMOVE: u32 = 0x0200;
    let (px, py) = ((l & 0xFFFF) as i16 as i32, ((l >> 16) & 0xFFFF) as i16 as i32);
    match m {
        WM_CLOSE => {
            CLOSED.lock().unwrap().push(h);
            return 0;
        }
        WM_PAINT if HEADERS.lock().unwrap().iter().any(|e| e.window == h) => {
            paint_header(h);
            return 0;
        }
        WM_SIZE => {
            let child = HEADERS.lock().unwrap().iter().find(|e| e.window == h).map(|e| e.child);
            if let Some(child) = child {
                let mut c = RECT::default();
                GetClientRect(h, &mut c);
                MoveWindow(child, 0, HEAD, c.right, (c.bottom - HEAD).max(1), 1);
            }
        }
        WM_LBUTTONDOWN if py < HEAD => {
            let mut c = RECT::default();
            GetClientRect(h, &mut c);
            let hit = parts(c.right).into_iter().find(|(_, r)| px >= r.left && px < r.right + if r.right - r.left > 100 { 40 } else { 0 });
            let action = match hit {
                Some((Part::Power, _)) => Some(HeaderAction::Toggle),
                Some((Part::Prev, _)) => Some(HeaderAction::Prev),
                Some((Part::Next, _)) | Some((Part::Name, _)) => Some(HeaderAction::Next),
                Some((Part::Save, _)) => Some(HeaderAction::Save),
                Some((Part::A, _)) => Some(HeaderAction::A),
                Some((Part::B, _)) => Some(HeaderAction::B),
                Some((Part::Auto, _)) => Some(HeaderAction::Automate),
                Some((Part::Shield, _)) => Some(HeaderAction::Sandbox),
                Some((Part::Mix, r)) => {
                    let mut list = HEADERS.lock().unwrap();
                    if let Some(e) = list.iter_mut().find(|e| e.window == h && e.header.mix.is_some()) {
                        e.dragging = true;
                        SetCapture(h);
                        Some(HeaderAction::Mix(mix_at(&r, px)))
                    } else { None }
                }
                None => None,
            };
            if let Some(action) = action { ACTIONS.lock().unwrap().push((h, action)); }
            return 0;
        }
        WM_MOUSEMOVE | WM_LBUTTONUP => {
            let dragging = HEADERS.lock().unwrap().iter().any(|e| e.window == h && e.dragging);
            if dragging {
                let mut c = RECT::default();
                GetClientRect(h, &mut c);
                if let Some((_, r)) = parts(c.right).into_iter().find(|(p, _)| *p == Part::Mix) {
                    ACTIONS.lock().unwrap().push((h, HeaderAction::Mix(mix_at(&r, px))));
                }
                if m == WM_LBUTTONUP {
                    if let Some(e) = HEADERS.lock().unwrap().iter_mut().find(|e| e.window == h) { e.dragging = false; }
                    ReleaseCapture();
                }
                return 0;
            }
        }
        _ => {}
    }
    DefWindowProcW(h, m, w, l)
}

const STYLE: u32 = 0x00C0_0000 | 0x0008_0000 | 0x0002_0000 | 0x0200_0000; // caption, sysmenu, minimize box, clip children
const CLASS: &str = "VinteriaPluginEditor";

fn class() -> Vec<u16> {
    static REGISTERED: std::sync::Once = std::sync::Once::new();
    let name = wide(CLASS);
    REGISTERED.call_once(|| unsafe {
        let c = WNDCLASSEXW {
            cb_size: std::mem::size_of::<WNDCLASSEXW>() as u32,
            style: 0,
            wnd_proc,
            cls_extra: 0,
            wnd_extra: 0,
            instance: GetModuleHandleW(std::ptr::null()),
            icon: 0,
            cursor: LoadCursorW(0, 32512 as *const u16),
            background: 6, // COLOR_WINDOW + 1
            menu_name: std::ptr::null(),
            class_name: name.as_ptr(),
            icon_sm: 0,
        };
        RegisterClassExW(&c);
    });
    name
}

/// A top-level window that holds a plugin editor. It belongs to the program's main window, so it stays above it.
pub fn create_window(title: &str) -> HWND {
    let class = class();
    let title = wide(title);
    unsafe {
        let mut owner = GetForegroundWindow();
        let mut pid = 0;
        GetWindowThreadProcessId(owner, &mut pid);
        if pid != GetCurrentProcessId() {
            owner = 0;
        }
        CreateWindowExW(0, class.as_ptr(), title.as_ptr(), STYLE, 120, 120, 480, 320, owner, 0, GetModuleHandleW(std::ptr::null()), std::ptr::null_mut())
    }
}

/// An editor window with the header bar on top: the plugin draws into a child window under it.
pub fn create_headed_window(title: &str) -> HWND {
    let window = create_window(title);
    if window == 0 { return 0; }
    let class = wide("STATIC");
    let child = unsafe {
        // WS_CHILD | WS_VISIBLE | WS_CLIPCHILDREN
        CreateWindowExW(0, class.as_ptr(), std::ptr::null(), 0x4000_0000 | 0x1000_0000 | 0x0200_0000, 0, HEAD, 480, 320 - HEAD,
            window, 0, GetModuleHandleW(std::ptr::null()), std::ptr::null_mut())
    };
    if child != 0 {
        HEADERS.lock().unwrap().push(Headed { window, child, header: Header { on: true, ..Default::default() }, dragging: false });
    }
    window
}

pub fn set_client_size(h: HWND, w: i32, hgt: i32) {
    // a window with a header is taller by the bar, and wide enough for its buttons
    let headed = HEADERS.lock().unwrap().iter().any(|e| e.window == h);
    let (w, hgt) = if headed { (w.max(750), hgt + HEAD) } else { (w, hgt) };
    let mut r = RECT { left: 0, top: 0, right: w.max(80), bottom: hgt.max(40) };
    unsafe {
        AdjustWindowRectEx(&mut r, STYLE, 0, 0);
        SetWindowPos(h, 0, 0, 0, r.right - r.left, r.bottom - r.top, 0x0002 | 0x0004 | 0x0010); // NOMOVE | NOZORDER | NOACTIVATE
    }
}

pub fn show(h: HWND) {
    unsafe {
        ShowWindow(h, 5); // SW_SHOW
        SetForegroundWindow(h);
    }
}

pub fn set_title(h: HWND, title: &str) {
    let t = wide(title);
    unsafe {
        SetWindowTextW(h, t.as_ptr());
    }
}

pub fn destroy(h: HWND) {
    HEADERS.lock().unwrap().retain(|e| e.window != h);
    unsafe {
        if IsWindow(h) != 0 {
            DestroyWindow(h);
        }
    }
}

/// HKLM\SOFTWARE\VST\VSTPluginsPath: the VST2 folder installers write to
pub fn vst2_registry_dir() -> Option<String> {
    const HKLM: isize = 0x8000_0002u32 as i32 as isize;
    const RRF_RT_REG_SZ: u32 = 0x2;
    let sub = wide(r"SOFTWARE\VST");
    let val = wide("VSTPluginsPath");
    let mut buf = vec![0u16; 1024];
    let mut len = (buf.len() * 2) as u32;
    let r = unsafe { RegGetValueW(HKLM, sub.as_ptr(), val.as_ptr(), RRF_RT_REG_SZ, std::ptr::null_mut(), buf.as_mut_ptr() as *mut c_void, &mut len) };
    if r != 0 {
        return None;
    }
    let n = buf.iter().position(|&c| c == 0).unwrap_or(0);
    let s = String::from_utf16_lossy(&buf[..n]);
    (!s.is_empty()).then_some(s)
}

/// handle the waiting window messages of this thread (for the plugin test, which has no event loop)
/// Answers the messages other threads and processes *send* to this thread's windows, and leaves the posted ones (input,
/// paint) in the queue: PeekMessage without PM_REMOVE does only that. A thread that waits on the sandbox must keep doing
/// it, or the plugin's window there (a child of ours) blocks on us while we block on it.
pub fn answer_sent() {
    let mut msg = [0u8; 48];
    unsafe {
        PeekMessageW(&mut msg, 0, 0, 0, 0);
    }
}

pub fn pump() {
    let mut msg = [0u8; 48];
    unsafe {
        while PeekMessageW(&mut msg, 0, 0, 0, 1) != 0 {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
}

unsafe extern "system" fn collect_child(h: HWND, l: isize) -> i32 {
    (*(l as *mut Vec<HWND>)).push(h);
    1
}

/// An editor's own window messages (clicks, timers, painting), handled now. While the song plays the main window
/// redraws all the time, and Windows hands out timer and paint messages only when nothing else waits, so a
/// plugin's editor would stop drawing without this.
pub fn pump_editor(h: HWND) {
    const WM_TIMER: u32 = 0x0113;
    let mut windows = vec![h];
    let mut msg = [0u8; 48];
    unsafe {
        EnumChildWindows(h, collect_child, &mut windows as *mut Vec<HWND> as isize);
        for &w in &windows {
            let mut k = 0;
            while k < 64 && PeekMessageW(&mut msg, w, 0, 0, 1) != 0 {
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
                k += 1;
            }
        }
        // thread timers (no window) that plugin GUIs use for their animation
        let mut k = 0;
        while k < 16 && PeekMessageW(&mut msg, -1, WM_TIMER, WM_TIMER, 1) != 0 {
            DispatchMessageW(&msg);
            k += 1;
        }
    }
}
