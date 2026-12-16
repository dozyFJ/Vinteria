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

unsafe extern "system" fn wnd_proc(h: HWND, m: u32, w: usize, l: isize) -> isize {
    const WM_CLOSE: u32 = 0x0010;
    if m == WM_CLOSE {
        CLOSED.lock().unwrap().push(h);
        return 0;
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

pub fn set_client_size(h: HWND, w: i32, hgt: i32) {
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
