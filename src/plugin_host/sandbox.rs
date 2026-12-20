//! Plugins in a sandbox: each one in a process of its own (this same program started with `--plugin-host`), so a plugin
//! that crashes takes down only that process. The track goes quiet, the program plays on and starts the plugin again.
//!
//! Sound goes through shared memory, one block at a time: the audio thread writes the input, the notes and the
//! automation, sets the event `go` and waits for `done` (the child's audio thread played the block meanwhile).
//! Everything else (settings, the editor, parameter names) goes as short messages through the child's stdin / stdout:
//! `[op or status: u8][length: u32][payload]`.
use super::{instantiate, Host, MidiEv, PluginRef, Transport, MAX_BLOCK};
use std::ffi::c_void;
use std::io::{Read, Write};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{mpsc, Arc, Mutex};

type HANDLE = isize;

#[link(name = "kernel32")]
extern "system" {
    fn CreateFileMappingW(file: HANDLE, attrs: *const c_void, protect: u32, hi: u32, lo: u32, name: *const u16) -> HANDLE;
    fn OpenFileMappingW(access: u32, inherit: i32, name: *const u16) -> HANDLE;
    fn MapViewOfFile(map: HANDLE, access: u32, hi: u32, lo: u32, bytes: usize) -> *mut c_void;
    fn UnmapViewOfFile(p: *const c_void) -> i32;
    fn CreateEventW(attrs: *const c_void, manual: i32, initial: i32, name: *const u16) -> HANDLE;
    fn OpenEventW(access: u32, inherit: i32, name: *const u16) -> HANDLE;
    fn SetEvent(h: HANDLE) -> i32;
    fn WaitForSingleObject(h: HANDLE, ms: u32) -> u32;
    fn CloseHandle(h: HANDLE) -> i32;
    fn GetStdHandle(n: u32) -> HANDLE;
    fn SetStdHandle(n: u32, h: HANDLE) -> i32;
    fn SetErrorMode(mode: u32) -> u32;
    fn OpenProcess(access: u32, inherit: i32, pid: u32) -> HANDLE;
    fn GetCurrentProcessId() -> u32;
    fn GetCurrentThread() -> HANDLE;
    fn SetThreadPriority(thread: HANDLE, priority: i32) -> i32;
}

const PAGE_READWRITE: u32 = 4;
const FILE_MAP_ALL_ACCESS: u32 = 0xF001F;
const EVENT_ALL_ACCESS: u32 = 0x1F0003;
const SYNCHRONIZE: u32 = 0x0010_0000;
const STD_OUTPUT_HANDLE: u32 = -11i32 as u32;
const STD_ERROR_HANDLE: u32 = -12i32 as u32;
const WAIT_OBJECT_0: u32 = 0;

const MAX_EV: usize = 1024;
const MAX_AUTO: usize = 64;
/// a block the child has not played in this long: it hangs (an export waits this long too, so it is generous)
const BLOCK_TIMEOUT_MS: u32 = 2500;

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct Ev {
    frame: u32,
    status: u8,
    d1: u8,
    d2: u8,
    _pad: u8,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct Auto {
    id: u32,
    _pad: u32,
    v: f64,
}

/// the shared memory of one sandboxed plugin
#[repr(C)]
struct Shm {
    /// number of the block asked for / played
    seq: AtomicU64,
    done: AtomicU64,
    n: u32,
    ok: u32,
    playing: u32,
    nev: u32,
    keyed: u32,
    nauto: u32,
    tempo: f64,
    beats: f64,
    sr: f64,
    /// child → host: the parameter moved last (+1), settings changed, editor size (w << 32 | h), 0 = nothing
    touched: AtomicU32,
    dirty: AtomicU32,
    resize: AtomicU64,
    /// host → child: stop
    quit: AtomicU32,
    events: [Ev; MAX_EV],
    autos: [Auto; MAX_AUTO],
    input: [[f32; MAX_BLOCK]; 2],
    key: [[f32; MAX_BLOCK]; 2],
    output: [[f32; MAX_BLOCK]; 2],
}

// what goes through the pipe
const OP_LOAD: u8 = 1;
const OP_SAVE: u8 = 2;
const OP_RESTORE: u8 = 3;
const OP_OPEN: u8 = 4;
const OP_CLOSE: u8 = 5;
const OP_TITLE: u8 = 6;
const OP_VALUE: u8 = 7;
const OP_RATE: u8 = 8;
const OP_QUIT: u8 = 9;
const OK: u8 = 0;
const FAIL: u8 = 1;

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// a view of the shared memory
struct Map {
    handle: HANDLE,
    ptr: *mut Shm,
}

unsafe impl Send for Map {}
unsafe impl Sync for Map {}

impl Map {
    fn create(name: &str) -> Option<Map> {
        let size = std::mem::size_of::<Shm>();
        unsafe {
            let handle = CreateFileMappingW(-1, std::ptr::null(), PAGE_READWRITE, (size as u64 >> 32) as u32, size as u32, wide(name).as_ptr());
            if handle == 0 {
                return None;
            }
            let ptr = MapViewOfFile(handle, FILE_MAP_ALL_ACCESS, 0, 0, size) as *mut Shm;
            if ptr.is_null() {
                CloseHandle(handle);
                return None;
            }
            Some(Map { handle, ptr })
        }
    }

    fn open(name: &str) -> Option<Map> {
        unsafe {
            let handle = OpenFileMappingW(FILE_MAP_ALL_ACCESS, 0, wide(name).as_ptr());
            if handle == 0 {
                return None;
            }
            let ptr = MapViewOfFile(handle, FILE_MAP_ALL_ACCESS, 0, 0, std::mem::size_of::<Shm>()) as *mut Shm;
            if ptr.is_null() {
                CloseHandle(handle);
                return None;
            }
            Some(Map { handle, ptr })
        }
    }

    #[allow(clippy::mut_from_ref)]
    fn shm(&self) -> &mut Shm {
        unsafe { &mut *self.ptr }
    }
}

impl Drop for Map {
    fn drop(&mut self) {
        unsafe {
            UnmapViewOfFile(self.ptr as *const c_void);
            CloseHandle(self.handle);
        }
    }
}

struct Event(HANDLE);

unsafe impl Send for Event {}
unsafe impl Sync for Event {}

impl Drop for Event {
    fn drop(&mut self) {
        unsafe { CloseHandle(self.0); }
    }
}

// ---------------------------------------------------------------- messages

fn write_frame(w: &mut impl Write, op: u8, payload: &[u8]) -> std::io::Result<()> {
    let mut head = [0u8; 5];
    head[0] = op;
    head[1..].copy_from_slice(&(payload.len() as u32).to_le_bytes());
    w.write_all(&head)?;
    w.write_all(payload)?;
    w.flush()
}

fn read_frame(r: &mut impl Read) -> std::io::Result<(u8, Vec<u8>)> {
    let mut head = [0u8; 5];
    r.read_exact(&mut head)?;
    let len = u32::from_le_bytes([head[1], head[2], head[3], head[4]]) as usize;
    let mut payload = vec![0u8; len];
    r.read_exact(&mut payload)?;
    Ok((head[0], payload))
}

#[derive(Default)]
struct Out(Vec<u8>);

impl Out {
    fn u8(mut self, v: u8) -> Self {
        self.0.push(v);
        self
    }
    fn u32(mut self, v: u32) -> Self {
        self.0.extend_from_slice(&v.to_le_bytes());
        self
    }
    fn i64(mut self, v: i64) -> Self {
        self.0.extend_from_slice(&v.to_le_bytes());
        self
    }
    fn f64(mut self, v: f64) -> Self {
        self.0.extend_from_slice(&v.to_le_bytes());
        self
    }
    fn bytes(self, v: &[u8]) -> Self {
        let mut s = self.u32(v.len() as u32);
        s.0.extend_from_slice(v);
        s
    }
}

struct In<'a>(&'a [u8]);

impl In<'_> {
    fn take(&mut self, n: usize) -> &[u8] {
        let n = n.min(self.0.len());
        let (a, b) = self.0.split_at(n);
        self.0 = b;
        a
    }
    fn u8(&mut self) -> u8 {
        self.take(1).first().copied().unwrap_or(0)
    }
    fn u32(&mut self) -> u32 {
        let b = self.take(4);
        if b.len() < 4 { 0 } else { u32::from_le_bytes([b[0], b[1], b[2], b[3]]) }
    }
    fn i64(&mut self) -> i64 {
        let b = self.take(8);
        if b.len() < 8 { 0 } else { i64::from_le_bytes(b.try_into().unwrap()) }
    }
    fn f64(&mut self) -> f64 {
        let b = self.take(8);
        if b.len() < 8 { 0.0 } else { f64::from_le_bytes(b.try_into().unwrap()) }
    }
    fn bytes(&mut self) -> Vec<u8> {
        let n = self.u32() as usize;
        self.take(n).to_vec()
    }
}

fn format_code(f: super::Format) -> u8 {
    match f {
        super::Format::Vst3 => 0,
        super::Format::Vst2 => 1,
        super::Format::Clap => 2,
    }
}

fn format_of(code: u8) -> super::Format {
    match code {
        1 => super::Format::Vst2,
        2 => super::Format::Clap,
        _ => super::Format::Vst3,
    }
}

// ---------------------------------------------------------------- the host side

/// A plugin that plays in a process of its own.
pub struct Remote {
    map: Map,
    go: Event,
    done: Event,
    child: Mutex<std::process::Child>,
    process: HANDLE,
    tx: Mutex<std::process::ChildStdin>,
    rx: Mutex<mpsc::Receiver<(u8, Vec<u8>)>>,
    name: String,
    instrument: bool,
    editor: bool,
    sidechain: bool,
    dead: AtomicBool,
    /// automation values waiting for the next block
    autos: Mutex<Vec<(u32, f64)>>,
    events: Mutex<()>,
}

unsafe impl Send for Remote {}
unsafe impl Sync for Remote {}

static NEXT: AtomicU64 = AtomicU64::new(1);

impl Remote {
    /// Start the plugin `r` in a new process. UI thread.
    pub fn start(r: &PluginRef, sr: f64) -> Result<Remote, String> {
        use std::os::windows::io::AsRawHandle;
        use std::os::windows::process::CommandExt;
        let base = format!("Local\\WinteriaPlug-{}-{}-{}", unsafe { GetCurrentProcessId() }, r.id, NEXT.fetch_add(1, Ordering::Relaxed));
        let map = Map::create(&base).ok_or("песочница: нет общей памяти")?;
        let go = Event(unsafe { CreateEventW(std::ptr::null(), 0, 0, wide(&format!("{base}-go")).as_ptr()) });
        let done = Event(unsafe { CreateEventW(std::ptr::null(), 0, 0, wide(&format!("{base}-done")).as_ptr()) });
        if go.0 == 0 || done.0 == 0 {
            return Err("песочница: нет событий".into());
        }
        let exe = std::env::current_exe().map_err(|e| e.to_string())?;
        let mut child = std::process::Command::new(exe)
            .arg("--plugin-host")
            .arg(&base)
            .arg(unsafe { GetCurrentProcessId() }.to_string())
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::null())
            .creation_flags(0x0800_0000) // CREATE_NO_WINDOW
            .spawn()
            .map_err(|e| format!("песочница не запустилась: {e}"))?;
        let process = child.as_raw_handle() as HANDLE;
        let tx = child.stdin.take().ok_or("песочница: нет канала")?;
        let mut stdout = child.stdout.take().ok_or("песочница: нет канала")?;
        let (send, rx) = mpsc::channel();
        std::thread::Builder::new()
            .name("winteria-sandbox-read".into())
            .spawn(move || {
                while let Ok(frame) = read_frame(&mut stdout) {
                    if send.send(frame).is_err() {
                        break;
                    }
                }
            })
            .map_err(|e| e.to_string())?;
        let mut remote = Remote {
            map, go, done, child: Mutex::new(child), process, tx: Mutex::new(tx), rx: Mutex::new(rx),
            name: String::new(), instrument: false, editor: false, sidechain: false,
            dead: AtomicBool::new(false), autos: Mutex::new(Vec::with_capacity(MAX_AUTO)), events: Mutex::new(()),
        };
        let state = if r.state.is_empty() { Vec::new() } else { super::b64_decode(&r.state).unwrap_or_default() };
        let load = Out::default().u8(format_code(r.format)).f64(sr).i64(r.id as i64).bytes(r.path.as_bytes()).bytes(&state).bytes(r.name.as_bytes());
        // a big plugin takes its time to start (sounds, licence check)
        let mut reply = remote.call(OP_LOAD, &load.0, 60_000).map_err(|e| if e.is_empty() { "плагин упал при запуске в песочнице".to_owned() } else { e })?;
        let mut i = In(&reply);
        remote.name = String::from_utf8_lossy(&i.bytes()).to_string();
        remote.instrument = i.u8() != 0;
        remote.editor = i.u8() != 0;
        remote.sidechain = i.u8() != 0;
        reply.clear();
        Ok(remote)
    }

    /// A message to the child and its answer. Err("") when the child is gone.
    fn call(&self, op: u8, payload: &[u8], timeout_ms: u64) -> Result<Vec<u8>, String> {
        if self.dead.load(Ordering::Relaxed) {
            return Err(String::new());
        }
        let (Ok(mut tx), Ok(rx)) = (self.tx.lock(), self.rx.lock()) else { return Err(String::new()) };
        // answers to calls that gave up waiting earlier
        while rx.try_recv().is_ok() {}
        if write_frame(&mut *tx, op, payload).is_err() {
            self.die();
            return Err(String::new());
        }
        // the plugin's editor is a child of one of our windows: opening, resizing and closing it send messages to our
        // window's thread, so that thread answers them while it waits (a plain wait deadlocked until the timeout, and
        // the timeout ended the sandbox: closing a plugin window killed the plugin and lost its state)
        let start = web_time::Instant::now();
        let reply = loop {
            match rx.recv_timeout(std::time::Duration::from_millis(5)) {
                Ok(reply) => break Some(reply),
                Err(mpsc::RecvTimeoutError::Disconnected) => break None,
                Err(mpsc::RecvTimeoutError::Timeout) => {
                    super::win::answer_sent();
                    if start.elapsed().as_millis() as u64 >= timeout_ms {
                        break None;
                    }
                }
            }
        };
        match reply {
            Some((OK, reply)) => Ok(reply),
            Some((_, reply)) => Err(String::from_utf8_lossy(&reply).to_string()),
            None => {
                if std::env::var_os("WINTERIA_SANDBOX_DEBUG").is_some() {
                    eprintln!("sandbox op {op}: no answer in {timeout_ms} ms");
                }
                self.die();
                Err(String::new())
            }
        }
    }

    fn die(&self) {
        if !self.dead.swap(true, Ordering::Relaxed) {
            if let Ok(mut c) = self.child.try_lock() {
                let _ = c.kill();
            }
        }
    }

    fn child_alive(&self) -> bool {
        unsafe { WaitForSingleObject(self.process, 0) != WAIT_OBJECT_0 }
    }
}

impl Drop for Remote {
    fn drop(&mut self) {
        self.map.shm().quit.store(1, Ordering::Relaxed);
        if !self.dead.load(Ordering::Relaxed) {
            if let Ok(mut tx) = self.tx.lock() {
                let _ = write_frame(&mut *tx, OP_QUIT, &[]);
            }
        }
        unsafe { SetEvent(self.go.0); }
        if let Ok(mut c) = self.child.lock() {
            // a moment to let go of the plugin properly, then it is ended
            let t = web_time::Instant::now();
            while t.elapsed() < std::time::Duration::from_millis(400) {
                if matches!(c.try_wait(), Ok(Some(_))) {
                    return;
                }
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            let _ = c.kill();
            let _ = c.wait();
        }
    }
}

impl Host for Remote {
    fn process(&self, inputs: [&[f32]; 2], outputs: [&mut [f32]; 2], events: &[MidiEv], t: &Transport) -> bool {
        self.process_key(inputs, [&[], &[]], outputs, events, t)
    }

    fn process_key(&self, inputs: [&[f32]; 2], key: [&[f32]; 2], outputs: [&mut [f32]; 2], events: &[MidiEv], t: &Transport) -> bool {
        let [ol, or] = outputs;
        let n = ol.len().min(or.len()).min(MAX_BLOCK);
        if self.dead.load(Ordering::Relaxed) {
            return false;
        }
        let Ok(_one) = self.events.try_lock() else { return false };
        let s = self.map.shm();
        s.n = n as u32;
        s.playing = t.playing as u32;
        s.tempo = t.tempo;
        s.beats = t.beats;
        s.sr = t.sr;
        for c in 0..2 {
            let src = inputs[c];
            if src.len() >= n { s.input[c][..n].copy_from_slice(&src[..n]); } else { s.input[c][..n].fill(0.0); }
        }
        let keyed = key[0].len() >= n && key[1].len() >= n && n > 0;
        s.keyed = keyed as u32;
        if keyed {
            s.key[0][..n].copy_from_slice(&key[0][..n]);
            s.key[1][..n].copy_from_slice(&key[1][..n]);
        }
        let ne = events.len().min(MAX_EV);
        for (d, e) in s.events.iter_mut().zip(&events[..ne]) {
            *d = Ev { frame: e.frame, status: e.status, d1: e.d1, d2: e.d2, _pad: 0 };
        }
        s.nev = ne as u32;
        s.nauto = 0;
        if let Ok(mut a) = self.autos.try_lock() {
            let k = a.len().min(MAX_AUTO);
            for (d, &(id, v)) in s.autos.iter_mut().zip(a.iter()) {
                *d = Auto { id, _pad: 0, v };
            }
            s.nauto = k as u32;
            a.clear();
        }
        let seq = s.seq.load(Ordering::Relaxed) + 1;
        s.seq.store(seq, Ordering::Release);
        unsafe { SetEvent(self.go.0); }
        // the answer to this block (a late answer to an earlier one only wakes us up)
        let start = web_time::Instant::now();
        loop {
            let left = BLOCK_TIMEOUT_MS.saturating_sub(start.elapsed().as_millis() as u32);
            let r = unsafe { WaitForSingleObject(self.done.0, left.min(250)) };
            if s.done.load(Ordering::Acquire) == seq {
                break;
            }
            if r != WAIT_OBJECT_0 && !self.child_alive() {
                self.dead.store(true, Ordering::Relaxed);
                return false;
            }
            if left == 0 {
                // hangs: it is ended and started again by the UI
                self.die();
                return false;
            }
        }
        if s.ok == 0 {
            return false;
        }
        ol[..n].copy_from_slice(&s.output[0][..n]);
        or[..n].copy_from_slice(&s.output[1][..n]);
        true
    }

    fn has_editor(&self) -> bool {
        self.editor
    }

    fn open_editor(&self, parent: isize) -> Option<(i32, i32)> {
        let reply = self.call(OP_OPEN, &Out::default().i64(parent as i64).0, 15_000).ok()?;
        let mut i = In(&reply);
        Some((i.u32() as i32, i.u32() as i32))
    }

    fn close_editor(&self) {
        let _ = self.call(OP_CLOSE, &[], 5_000);
    }

    fn take_resize(&self) -> Option<(i32, i32)> {
        match self.map.shm().resize.swap(0, Ordering::Relaxed) {
            0 => None,
            v => Some(((v >> 32) as i32, v as u32 as i32)),
        }
    }

    fn save_state(&self) -> Vec<u8> {
        match self.call(OP_SAVE, &[], 15_000) {
            Ok(state) => state,
            Err(e) => {
                if std::env::var_os("WINTERIA_SANDBOX_DEBUG").is_some() {
                    eprintln!("sandbox save: {e:?}, dead={}, alive={}", self.dead.load(Ordering::Relaxed), self.child_alive());
                }
                Vec::new()
            }
        }
    }

    fn load_state(&self, data: &[u8]) {
        let _ = self.call(OP_RESTORE, data, 15_000);
    }

    fn take_dirty(&self) -> bool {
        self.map.shm().dirty.swap(0, Ordering::Relaxed) != 0
    }

    fn set_sample_rate(&self, sr: f64) -> bool {
        self.call(OP_RATE, &Out::default().f64(sr).0, 10_000).is_ok_and(|r| r.first() == Some(&1))
    }

    fn is_instrument(&self) -> bool {
        self.instrument
    }

    fn name(&self) -> String {
        self.name.clone()
    }

    fn last_touched(&self) -> Option<u32> {
        match self.map.shm().touched.load(Ordering::Relaxed) {
            0 => None,
            v => Some(v - 1),
        }
    }

    fn param_title(&self, id: u32) -> String {
        self.call(OP_TITLE, &Out::default().u32(id).0, 3_000).map(|r| String::from_utf8_lossy(&r).to_string()).unwrap_or_else(|_| format!("Параметр {id}"))
    }

    fn param_value(&self, id: u32) -> f64 {
        self.call(OP_VALUE, &Out::default().u32(id).0, 3_000).map(|r| In(&r).f64()).unwrap_or(0.5)
    }

    fn automate(&self, id: u32, value: f64) {
        if let Ok(mut a) = self.autos.try_lock() {
            if let Some(e) = a.iter_mut().find(|e| e.0 == id) {
                e.1 = value;
            } else if a.len() < MAX_AUTO {
                a.push((id, value));
            }
        }
    }

    fn has_sidechain(&self) -> bool {
        self.sidechain
    }

    fn alive(&self) -> bool {
        !self.dead.load(Ordering::Relaxed) && self.child_alive()
    }
}

// ---------------------------------------------------------------- the child: `--plugin-host <name> <host pid>`

/// The sandbox process: plays one plugin for the program that started it, until told to stop or the program is gone.
pub fn child_main() {
    // a crash ends this process quietly (no Windows error box)
    unsafe { SetErrorMode(0x0001 | 0x0002 | 0x8000); }
    let args: Vec<String> = std::env::args().collect();
    let Some(pos) = args.iter().position(|a| a == "--plugin-host") else { return };
    let base = args.get(pos + 1).cloned().unwrap_or_default();
    let host_pid: u32 = args.get(pos + 2).and_then(|p| p.parse().ok()).unwrap_or(0);
    let Some(map) = Map::open(&base) else { return };
    let go = Event(unsafe { OpenEventW(EVENT_ALL_ACCESS, 0, wide(&format!("{base}-go")).as_ptr()) });
    let done = Event(unsafe { OpenEventW(EVENT_ALL_ACCESS, 0, wide(&format!("{base}-done")).as_ptr()) });
    let host = Event(unsafe { OpenProcess(SYNCHRONIZE, 0, host_pid) });
    if go.0 == 0 || done.0 == 0 {
        return;
    }
    // the answers go to the program through stdout: a plugin that prints something must not get in between
    let mut out = unsafe {
        use std::os::windows::io::FromRawHandle;
        std::fs::File::from_raw_handle(GetStdHandle(STD_OUTPUT_HANDLE) as *mut c_void)
    };
    if let Ok(nul) = std::fs::OpenOptions::new().write(true).open("NUL") {
        use std::os::windows::io::IntoRawHandle;
        let h = nul.into_raw_handle() as HANDLE;
        unsafe {
            SetStdHandle(STD_OUTPUT_HANDLE, h);
            SetStdHandle(STD_ERROR_HANDLE, h);
        }
    }
    let (send, rx) = mpsc::channel::<(u8, Vec<u8>)>();
    let _ = std::thread::Builder::new().name("winteria-sandbox-in".into()).spawn(move || {
        let mut stdin = std::io::stdin();
        while let Ok(frame) = read_frame(&mut stdin) {
            if send.send(frame).is_err() {
                break;
            }
        }
    });
    // the first message says which plugin
    let Ok((OP_LOAD, load)) = rx.recv() else { return };
    let mut i = In(&load);
    let format = format_of(i.u8());
    let sr = i.f64();
    let id = i.i64() as u64;
    let path = String::from_utf8_lossy(&i.bytes()).to_string();
    let state = i.bytes();
    let name = String::from_utf8_lossy(&i.bytes()).to_string();
    let r = PluginRef { id, path, format, name, instrument: false, state: String::new(), on: true, mix: 1.0, sandbox: false };
    let inst = match instantiate(&r, sr) {
        Ok(inst) => Arc::new(inst),
        Err(e) => {
            let _ = write_frame(&mut out, FAIL, e.as_bytes());
            return;
        }
    };
    if !state.is_empty() {
        inst.host.load_state(&state);
    }
    let reply = Out::default().bytes(inst.name.as_bytes()).u8(inst.instrument as u8).u8(inst.host.has_editor() as u8).u8(inst.host.has_sidechain() as u8);
    if write_frame(&mut out, OK, &reply.0).is_err() {
        return;
    }
    let map = Arc::new(map);
    // the audio thread of the sandbox
    {
        let (inst, map) = (Arc::clone(&inst), Arc::clone(&map));
        let (go, done, host) = (go.0, done.0, host.0);
        let _ = std::thread::Builder::new().name("winteria-sandbox-audio".into()).spawn(move || {
            super::mark_audio_thread();
            unsafe { SetThreadPriority(GetCurrentThread(), 15); }
            let mut events: Vec<MidiEv> = Vec::with_capacity(MAX_EV);
            let (mut l, mut r) = (vec![0.0f32; MAX_BLOCK], vec![0.0f32; MAX_BLOCK]);
            let mut last = 0u64;
            loop {
                let w = unsafe { WaitForSingleObject(go, 1000) };
                let s = map.shm();
                if s.quit.load(Ordering::Relaxed) != 0 || (host != 0 && unsafe { WaitForSingleObject(host, 0) } == WAIT_OBJECT_0) {
                    std::process::exit(0);
                }
                let seq = s.seq.load(Ordering::Acquire);
                if w != WAIT_OBJECT_0 || seq == last {
                    continue;
                }
                last = seq;
                let n = (s.n as usize).min(MAX_BLOCK);
                for k in 0..(s.nauto as usize).min(MAX_AUTO) {
                    let a = s.autos[k];
                    inst.host.automate(a.id, a.v);
                }
                events.clear();
                events.extend(s.events[..(s.nev as usize).min(MAX_EV)].iter().map(|e| MidiEv { frame: e.frame, status: e.status, d1: e.d1, d2: e.d2 }));
                let t = Transport { tempo: s.tempo, playing: s.playing != 0, beats: s.beats, sr: s.sr };
                let key = (s.keyed != 0).then(|| [&s.key[0][..n], &s.key[1][..n]]);
                let ok = inst.process_key([&s.input[0][..n], &s.input[1][..n]], key, [&mut l[..n], &mut r[..n]], &events, &t);
                s.output[0][..n].copy_from_slice(&l[..n]);
                s.output[1][..n].copy_from_slice(&r[..n]);
                s.ok = ok as u32;
                s.done.store(seq, Ordering::Release);
                unsafe { SetEvent(done); }
            }
        });
    }
    // the main thread: messages, the editor, the plugin's own housekeeping
    let mut editor_open = false;
    loop {
        super::win::pump();
        inst.host.main_thread();
        let s = map.shm();
        if editor_open {
            inst.host.idle();
            if let Some((w, h)) = inst.host.take_resize() {
                s.resize.store(((w as u32 as u64) << 32) | h as u32 as u64, Ordering::Relaxed);
            }
        }
        if let Some(p) = inst.host.last_touched() {
            s.touched.store(p + 1, Ordering::Relaxed);
        }
        if inst.host.take_dirty() {
            s.dirty.store(1, Ordering::Relaxed);
        }
        loop {
            let (op, payload) = match rx.try_recv() {
                Ok(m) => m,
                Err(mpsc::TryRecvError::Empty) => break,
                // the program is gone
                Err(mpsc::TryRecvError::Disconnected) => std::process::exit(0),
            };
            let mut i = In(&payload);
            let answer: Result<Vec<u8>, String> = match op {
                OP_SAVE => Ok(inst.host.save_state()),
                OP_RESTORE => {
                    inst.host.load_state(&payload);
                    Ok(Vec::new())
                }
                OP_OPEN => {
                    let parent = i.i64() as isize;
                    match inst.host.open_editor(parent) {
                        Some((w, h)) => {
                            editor_open = true;
                            Ok(Out::default().u32(w as u32).u32(h as u32).0)
                        }
                        None => Err("окно не открылось".into()),
                    }
                }
                OP_CLOSE => {
                    if editor_open {
                        inst.host.close_editor();
                        editor_open = false;
                    }
                    Ok(Vec::new())
                }
                OP_TITLE => Ok(inst.host.param_title(i.u32()).into_bytes()),
                OP_VALUE => Ok(Out::default().f64(inst.host.param_value(i.u32())).0),
                OP_RATE => Ok(vec![inst.host.set_sample_rate(i.f64()) as u8]),
                OP_QUIT => {
                    if editor_open {
                        inst.host.close_editor();
                    }
                    let _ = write_frame(&mut out, OK, &[]);
                    std::process::exit(0);
                }
                _ => Err("?".into()),
            };
            let sent = match answer {
                Ok(data) => write_frame(&mut out, OK, &data),
                Err(e) => write_frame(&mut out, FAIL, e.as_bytes()),
            };
            if sent.is_err() {
                std::process::exit(0);
            }
        }
        std::thread::sleep(std::time::Duration::from_millis(8));
    }
}
