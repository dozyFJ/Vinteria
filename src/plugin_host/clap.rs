//! CLAP plugins: a DLL exporting `clap_entry`, plugins made by its plugin factory.
use super::win::Lib;
use super::{Host, MidiEv, Transport, MAX_BLOCK};
use std::ffi::{c_char, c_void, CStr};
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Mutex;

#[repr(C)]
#[derive(Clone, Copy)]
struct Version {
    major: u32,
    minor: u32,
    revision: u32,
}

const VERSION: Version = Version { major: 1, minor: 2, revision: 0 };

#[repr(C)]
struct Entry {
    version: Version,
    init: unsafe extern "C" fn(*const c_char) -> bool,
    deinit: unsafe extern "C" fn(),
    get_factory: unsafe extern "C" fn(*const c_char) -> *const c_void,
}

#[repr(C)]
struct Factory {
    get_plugin_count: unsafe extern "C" fn(*const Factory) -> u32,
    get_plugin_descriptor: unsafe extern "C" fn(*const Factory, u32) -> *const Descriptor,
    create_plugin: unsafe extern "C" fn(*const Factory, *const ClapHost, *const c_char) -> *const Plugin,
}

#[repr(C)]
struct Descriptor {
    version: Version,
    id: *const c_char,
    name: *const c_char,
    vendor: *const c_char,
    url: *const c_char,
    manual_url: *const c_char,
    support_url: *const c_char,
    version_str: *const c_char,
    description: *const c_char,
    features: *const *const c_char,
}

#[repr(C)]
struct ClapHost {
    version: Version,
    host_data: *mut c_void,
    name: *const c_char,
    vendor: *const c_char,
    url: *const c_char,
    version_str: *const c_char,
    get_extension: unsafe extern "C" fn(*const ClapHost, *const c_char) -> *const c_void,
    request_restart: unsafe extern "C" fn(*const ClapHost),
    request_process: unsafe extern "C" fn(*const ClapHost),
    request_callback: unsafe extern "C" fn(*const ClapHost),
}

#[repr(C)]
struct Plugin {
    desc: *const Descriptor,
    plugin_data: *mut c_void,
    init: unsafe extern "C" fn(*const Plugin) -> bool,
    destroy: unsafe extern "C" fn(*const Plugin),
    activate: unsafe extern "C" fn(*const Plugin, f64, u32, u32) -> bool,
    deactivate: unsafe extern "C" fn(*const Plugin),
    start_processing: unsafe extern "C" fn(*const Plugin) -> bool,
    stop_processing: unsafe extern "C" fn(*const Plugin),
    reset: unsafe extern "C" fn(*const Plugin),
    process: unsafe extern "C" fn(*const Plugin, *const Process) -> i32,
    get_extension: unsafe extern "C" fn(*const Plugin, *const c_char) -> *const c_void,
    on_main_thread: unsafe extern "C" fn(*const Plugin),
}

#[repr(C)]
struct AudioBuffer {
    data32: *mut *mut f32,
    data64: *mut *mut f64,
    channel_count: u32,
    latency: u32,
    constant_mask: u64,
}

#[repr(C)]
struct InEvents {
    ctx: *mut c_void,
    size: unsafe extern "C" fn(*const InEvents) -> u32,
    get: unsafe extern "C" fn(*const InEvents, u32) -> *const EventHeader,
}

#[repr(C)]
struct OutEvents {
    ctx: *mut c_void,
    try_push: unsafe extern "C" fn(*const OutEvents, *const EventHeader) -> bool,
}

#[repr(C)]
struct Process {
    steady_time: i64,
    frames_count: u32,
    transport: *const TransportEv,
    audio_inputs: *const AudioBuffer,
    audio_outputs: *mut AudioBuffer,
    audio_inputs_count: u32,
    audio_outputs_count: u32,
    in_events: *const InEvents,
    out_events: *const OutEvents,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct EventHeader {
    size: u32,
    time: u32,
    space_id: u16,
    kind: u16,
    flags: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct NoteEv {
    header: EventHeader,
    note_id: i32,
    port_index: i16,
    channel: i16,
    key: i16,
    velocity: f64,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct MidiEvent {
    header: EventHeader,
    port_index: u16,
    data: [u8; 3],
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct TransportEv {
    header: EventHeader,
    flags: u32,
    song_pos_beats: i64,
    song_pos_seconds: i64,
    tempo: f64,
    tempo_inc: f64,
    loop_start_beats: i64,
    loop_end_beats: i64,
    loop_start_seconds: i64,
    loop_end_seconds: i64,
    bar_start: i64,
    bar_number: i32,
    tsig_num: u16,
    tsig_denom: u16,
}

#[repr(C)]
struct AudioPortInfo {
    id: u32,
    name: [c_char; 256],
    flags: u32,
    channel_count: u32,
    port_type: *const c_char,
    in_place_pair: u32,
}

#[repr(C)]
struct AudioPortsExt {
    count: unsafe extern "C" fn(*const Plugin, bool) -> u32,
    get: unsafe extern "C" fn(*const Plugin, u32, bool, *mut AudioPortInfo) -> bool,
}

#[repr(C)]
struct NotePortsExt {
    count: unsafe extern "C" fn(*const Plugin, bool) -> u32,
}

#[repr(C)]
struct Window {
    api: *const c_char,
    handle: *mut c_void,
}

#[repr(C)]
struct GuiExt {
    is_api_supported: unsafe extern "C" fn(*const Plugin, *const c_char, bool) -> bool,
    get_preferred_api: unsafe extern "C" fn(*const Plugin, *mut *const c_char, *mut bool) -> bool,
    create: unsafe extern "C" fn(*const Plugin, *const c_char, bool) -> bool,
    destroy: unsafe extern "C" fn(*const Plugin),
    set_scale: unsafe extern "C" fn(*const Plugin, f64) -> bool,
    get_size: unsafe extern "C" fn(*const Plugin, *mut u32, *mut u32) -> bool,
    can_resize: unsafe extern "C" fn(*const Plugin) -> bool,
    get_resize_hints: unsafe extern "C" fn(*const Plugin, *mut c_void) -> bool,
    adjust_size: unsafe extern "C" fn(*const Plugin, *mut u32, *mut u32) -> bool,
    set_size: unsafe extern "C" fn(*const Plugin, u32, u32) -> bool,
    set_parent: unsafe extern "C" fn(*const Plugin, *const Window) -> bool,
    set_transient: unsafe extern "C" fn(*const Plugin, *const Window) -> bool,
    suggest_title: unsafe extern "C" fn(*const Plugin, *const c_char),
    show: unsafe extern "C" fn(*const Plugin) -> bool,
    hide: unsafe extern "C" fn(*const Plugin) -> bool,
}

#[repr(C)]
struct OStream {
    ctx: *mut c_void,
    write: unsafe extern "C" fn(*const OStream, *const c_void, u64) -> i64,
}

#[repr(C)]
struct IStream {
    ctx: *mut c_void,
    read: unsafe extern "C" fn(*const IStream, *mut c_void, u64) -> i64,
}

#[repr(C)]
struct StateExt {
    save: unsafe extern "C" fn(*const Plugin, *const OStream) -> bool,
    load: unsafe extern "C" fn(*const Plugin, *const IStream) -> bool,
}

#[repr(C)]
struct ParamsExt {
    count: unsafe extern "C" fn(*const Plugin) -> u32,
    get_info: usize,
    get_value: usize,
    value_to_text: usize,
    text_to_value: usize,
    flush: unsafe extern "C" fn(*const Plugin, *const InEvents, *const OutEvents),
}

// ------------------------------------------------ what the host offers the plugin

/// per plugin, reached through `ClapHost::host_data`
struct Shared {
    callback: AtomicBool,
    dirty: AtomicBool,
    flush: AtomicBool,
    resize: AtomicU64,
    closed: AtomicBool,
    main_thread: std::thread::ThreadId,
}

unsafe fn shared<'a>(h: *const ClapHost) -> &'a Shared {
    &*((*h).host_data as *const Shared)
}

unsafe extern "C" fn host_get_extension(_h: *const ClapHost, id: *const c_char) -> *const c_void {
    let id = CStr::from_ptr(id).to_bytes();
    match id {
        b"clap.thread-check" => &THREAD_CHECK as *const _ as *const c_void,
        b"clap.log" => &LOG as *const _ as *const c_void,
        b"clap.gui" => &HOST_GUI as *const _ as *const c_void,
        b"clap.state" => &HOST_STATE as *const _ as *const c_void,
        b"clap.params" => &HOST_PARAMS as *const _ as *const c_void,
        b"clap.latency" => &HOST_LATENCY as *const _ as *const c_void,
        b"clap.audio-ports" => &HOST_AUDIO_PORTS as *const _ as *const c_void,
        b"clap.note-ports" => &HOST_NOTE_PORTS as *const _ as *const c_void,
        _ => std::ptr::null(),
    }
}
unsafe extern "C" fn host_request_restart(_h: *const ClapHost) {}
unsafe extern "C" fn host_request_process(_h: *const ClapHost) {}
unsafe extern "C" fn host_request_callback(h: *const ClapHost) {
    shared(h).callback.store(true, Ordering::Release);
}

#[repr(C)]
struct ThreadCheck {
    is_main_thread: unsafe extern "C" fn(*const ClapHost) -> bool,
    is_audio_thread: unsafe extern "C" fn(*const ClapHost) -> bool,
}
unsafe extern "C" fn is_main(h: *const ClapHost) -> bool {
    std::thread::current().id() == shared(h).main_thread
}
unsafe extern "C" fn is_audio(_h: *const ClapHost) -> bool {
    super::is_audio_thread()
}
static THREAD_CHECK: ThreadCheck = ThreadCheck { is_main_thread: is_main, is_audio_thread: is_audio };

#[repr(C)]
struct Log {
    log: unsafe extern "C" fn(*const ClapHost, i32, *const c_char),
}
unsafe extern "C" fn log(_h: *const ClapHost, _sev: i32, _msg: *const c_char) {}
static LOG: Log = Log { log };

#[repr(C)]
struct HostGui {
    resize_hints_changed: unsafe extern "C" fn(*const ClapHost),
    request_resize: unsafe extern "C" fn(*const ClapHost, u32, u32) -> bool,
    request_show: unsafe extern "C" fn(*const ClapHost) -> bool,
    request_hide: unsafe extern "C" fn(*const ClapHost) -> bool,
    closed: unsafe extern "C" fn(*const ClapHost, bool),
}
unsafe extern "C" fn gui_hints(_h: *const ClapHost) {}
unsafe extern "C" fn gui_resize(h: *const ClapHost, w: u32, hh: u32) -> bool {
    shared(h).resize.store(((w as u64) << 32) | hh as u64, Ordering::Relaxed);
    true
}
unsafe extern "C" fn gui_show(_h: *const ClapHost) -> bool {
    true
}
unsafe extern "C" fn gui_hide(_h: *const ClapHost) -> bool {
    true
}
unsafe extern "C" fn gui_closed(h: *const ClapHost, _destroyed: bool) {
    shared(h).closed.store(true, Ordering::Relaxed);
}
static HOST_GUI: HostGui = HostGui { resize_hints_changed: gui_hints, request_resize: gui_resize, request_show: gui_show, request_hide: gui_hide, closed: gui_closed };

#[repr(C)]
struct HostState {
    mark_dirty: unsafe extern "C" fn(*const ClapHost),
}
unsafe extern "C" fn mark_dirty(h: *const ClapHost) {
    shared(h).dirty.store(true, Ordering::Relaxed);
}
static HOST_STATE: HostState = HostState { mark_dirty };

#[repr(C)]
struct HostParams {
    rescan: unsafe extern "C" fn(*const ClapHost, u32),
    clear: unsafe extern "C" fn(*const ClapHost, u32, u32),
    request_flush: unsafe extern "C" fn(*const ClapHost),
}
unsafe extern "C" fn params_rescan(h: *const ClapHost, _f: u32) {
    shared(h).dirty.store(true, Ordering::Relaxed);
}
unsafe extern "C" fn params_clear(_h: *const ClapHost, _id: u32, _f: u32) {}
unsafe extern "C" fn params_flush(h: *const ClapHost) {
    let s = shared(h);
    s.flush.store(true, Ordering::Relaxed);
    s.dirty.store(true, Ordering::Relaxed);
}
static HOST_PARAMS: HostParams = HostParams { rescan: params_rescan, clear: params_clear, request_flush: params_flush };

#[repr(C)]
struct HostLatency {
    changed: unsafe extern "C" fn(*const ClapHost),
}
unsafe extern "C" fn latency_changed(_h: *const ClapHost) {}
static HOST_LATENCY: HostLatency = HostLatency { changed: latency_changed };

#[repr(C)]
struct HostAudioPorts {
    is_rescan_flag_supported: unsafe extern "C" fn(*const ClapHost, u32) -> bool,
    rescan: unsafe extern "C" fn(*const ClapHost, u32),
}
unsafe extern "C" fn ports_flag(_h: *const ClapHost, _f: u32) -> bool {
    false
}
unsafe extern "C" fn ports_rescan(_h: *const ClapHost, _f: u32) {}
static HOST_AUDIO_PORTS: HostAudioPorts = HostAudioPorts { is_rescan_flag_supported: ports_flag, rescan: ports_rescan };

#[repr(C)]
struct HostNotePorts {
    supported_dialects: unsafe extern "C" fn(*const ClapHost) -> u32,
    rescan: unsafe extern "C" fn(*const ClapHost, u32),
}
unsafe extern "C" fn dialects(_h: *const ClapHost) -> u32 {
    1 | 2 // CLAP notes and MIDI
}
unsafe extern "C" fn note_rescan(_h: *const ClapHost, _f: u32) {}
static HOST_NOTE_PORTS: HostNotePorts = HostNotePorts { supported_dialects: dialects, rescan: note_rescan };

// ------------------------------------------------ event lists handed to process()

/// the events of one block: header pointers into `notes`/`midi`, in time order
struct EvList {
    ptrs: Vec<*const EventHeader>,
}

unsafe extern "C" fn in_size(l: *const InEvents) -> u32 {
    (*((*l).ctx as *const EvList)).ptrs.len() as u32
}
unsafe extern "C" fn in_get(l: *const InEvents, i: u32) -> *const EventHeader {
    let list = &*((*l).ctx as *const EvList);
    list.ptrs.get(i as usize).copied().unwrap_or(std::ptr::null())
}
unsafe extern "C" fn out_push(_l: *const OutEvents, _e: *const EventHeader) -> bool {
    true
}

unsafe extern "C" fn ostream_write(s: *const OStream, buf: *const c_void, n: u64) -> i64 {
    let v = &mut *((*s).ctx as *mut Vec<u8>);
    v.extend_from_slice(std::slice::from_raw_parts(buf as *const u8, n as usize));
    n as i64
}

struct Reader<'a> {
    data: &'a [u8],
    pos: usize,
}

unsafe extern "C" fn istream_read(s: *const IStream, buf: *mut c_void, n: u64) -> i64 {
    let r = &mut *((*s).ctx as *mut Reader);
    let k = (n as usize).min(r.data.len() - r.pos);
    std::ptr::copy_nonoverlapping(r.data.as_ptr().add(r.pos), buf as *mut u8, k);
    r.pos += k;
    k as i64
}

struct Proc {
    started: bool,
    steady: i64,
    ins: Vec<Vec<f32>>,
    outs: Vec<Vec<f32>>,
    notes: Vec<NoteEv>,
    midi: Vec<MidiEvent>,
    list: Box<EvList>,
    transport: Box<TransportEv>,
}

pub struct Clap {
    plugin: *const Plugin,
    host: *mut ClapHost,
    shared: *mut Shared,
    /// channel count of each input and output port
    in_ports: Vec<u32>,
    out_ports: Vec<u32>,
    proc: Mutex<Proc>,
    gui: Option<*const GuiExt>,
    state: Option<*const StateExt>,
    params: Option<*const ParamsExt>,
    name: String,
    instrument: bool,
    _lib: Lib,
    _strings: Vec<std::ffi::CString>,
}

unsafe impl Send for Clap {}
unsafe impl Sync for Clap {}

/// entries are initialised once per DLL
static INITED: Mutex<Vec<usize>> = Mutex::new(Vec::new());

impl Clap {
    pub fn load(path: &Path, sr: f64) -> Result<Clap, String> {
        let lib = Lib::open(path)?;
        let entry = lib.sym("clap_entry").ok_or("это не CLAP-плагин (нет clap_entry)")? as *const Entry;
        let cpath = std::ffi::CString::new(path.to_string_lossy().as_bytes()).map_err(|_| "плохой путь")?;
        unsafe {
            if (*entry).version.major < 1 {
                return Err("слишком старая версия CLAP".into());
            }
            let mut inited = INITED.lock().unwrap();
            if !inited.contains(&(entry as usize)) {
                if !((*entry).init)(cpath.as_ptr()) {
                    return Err("плагин не инициализировался".into());
                }
                inited.push(entry as usize);
            }
        }
        let factory = unsafe { ((*entry).get_factory)(c"clap.plugin-factory".as_ptr()) } as *const Factory;
        if factory.is_null() {
            return Err("в файле нет фабрики плагинов".into());
        }
        let count = unsafe { ((*factory).get_plugin_count)(factory) };
        if count == 0 {
            return Err("в файле нет плагинов".into());
        }
        let desc = unsafe { ((*factory).get_plugin_descriptor)(factory, 0) };
        if desc.is_null() {
            return Err("у плагина нет описания".into());
        }
        let cstr = |p: *const c_char| if p.is_null() { String::new() } else { unsafe { CStr::from_ptr(p).to_string_lossy().to_string() } };
        let name = cstr(unsafe { (*desc).name });
        let mut features = vec![];
        unsafe {
            let mut f = (*desc).features;
            while !f.is_null() && !(*f).is_null() {
                features.push(cstr(*f));
                f = f.add(1);
            }
        }
        let strings = vec![c"Vinteria Daw".to_owned(), c"Vinteria".to_owned(), c"https://github.com".to_owned(), c"1.0.0".to_owned()];
        let shared = Box::into_raw(Box::new(Shared {
            callback: AtomicBool::new(false),
            dirty: AtomicBool::new(false),
            flush: AtomicBool::new(false),
            resize: AtomicU64::new(0),
            closed: AtomicBool::new(false),
            main_thread: std::thread::current().id(),
        }));
        let host = Box::into_raw(Box::new(ClapHost {
            version: VERSION,
            host_data: shared as *mut c_void,
            name: strings[0].as_ptr(),
            vendor: strings[1].as_ptr(),
            url: strings[2].as_ptr(),
            version_str: strings[3].as_ptr(),
            get_extension: host_get_extension,
            request_restart: host_request_restart,
            request_process: host_request_process,
            request_callback: host_request_callback,
        }));
        let free = || unsafe {
            drop(Box::from_raw(host));
            drop(Box::from_raw(shared));
        };
        let plugin = unsafe { ((*factory).create_plugin)(factory, host, (*desc).id) };
        if plugin.is_null() {
            free();
            return Err("плагин не создался".into());
        }
        if !unsafe { ((*plugin).init)(plugin) } {
            unsafe { ((*plugin).destroy)(plugin) };
            free();
            return Err("плагин не инициализировался".into());
        }
        let ext = |id: &CStr| unsafe { ((*plugin).get_extension)(plugin, id.as_ptr()) };
        let ports = ext(c"clap.audio-ports") as *const AudioPortsExt;
        let mut in_ports = vec![];
        let mut out_ports = vec![];
        if !ports.is_null() {
            for (input, v) in [(true, &mut in_ports), (false, &mut out_ports)] {
                let n = unsafe { ((*ports).count)(plugin, input) };
                for k in 0..n.min(16) {
                    let mut info: AudioPortInfo = unsafe { std::mem::zeroed() };
                    let ok = unsafe { ((*ports).get)(plugin, k, input, &mut info) };
                    v.push(if ok { info.channel_count.clamp(1, 8) } else { 2 });
                }
            }
        } else {
            out_ports.push(2);
        }
        let note_ports = ext(c"clap.note-ports") as *const NotePortsExt;
        let note_inputs = if note_ports.is_null() { 0 } else { unsafe { ((*note_ports).count)(plugin, true) } };
        let instrument = features.iter().any(|f| f == "instrument") || (in_ports.is_empty() && note_inputs > 0);
        let gui = ext(c"clap.gui") as *const GuiExt;
        let state = ext(c"clap.state") as *const StateExt;
        let params = ext(c"clap.params") as *const ParamsExt;
        if !unsafe { ((*plugin).activate)(plugin, sr, 1, MAX_BLOCK as u32) } {
            unsafe { ((*plugin).destroy)(plugin) };
            free();
            return Err("плагин не включился на этой частоте".into());
        }
        let chans_in: usize = in_ports.iter().map(|&c| c as usize).sum();
        let chans_out: usize = out_ports.iter().map(|&c| c as usize).sum();
        let mut proc = Proc {
            started: false,
            steady: 0,
            ins: vec![vec![0.0; MAX_BLOCK]; chans_in],
            outs: vec![vec![0.0; MAX_BLOCK]; chans_out.max(2)],
            notes: Vec::with_capacity(1024),
            midi: Vec::with_capacity(1024),
            list: Box::new(EvList { ptrs: Vec::with_capacity(2048) }),
            transport: Box::new(TransportEv::default()),
        };
        proc.notes.clear();
        Ok(Clap {
            plugin,
            host,
            shared,
            in_ports,
            out_ports,
            proc: Mutex::new(proc),
            gui: (!gui.is_null()).then_some(gui),
            state: (!state.is_null()).then_some(state),
            params: (!params.is_null()).then_some(params),
            name: if name.is_empty() { path.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default() } else { name },
            instrument,
            _lib: lib,
            _strings: strings,
        })
    }
}

const WIN32: &CStr = c"win32";

impl Host for Clap {
    fn process(&self, inputs: [&[f32]; 2], outputs: [&mut [f32]; 2], events: &[MidiEv], t: &Transport) -> bool {
        let n = outputs[0].len().min(MAX_BLOCK);
        let Ok(mut p) = self.proc.lock() else { return false };
        let p = &mut *p;
        if !p.started {
            if !unsafe { ((*self.plugin).start_processing)(self.plugin) } {
                return false;
            }
            p.started = true;
        }
        // events: notes as CLAP notes, controllers as MIDI
        p.notes.clear();
        p.midi.clear();
        for e in events {
            let kind = e.status & 0xF0;
            let ch = (e.status & 0x0F) as i16;
            if (kind == 0x90 && e.d2 > 0) || kind == 0x80 || kind == 0x90 {
                let on = kind == 0x90 && e.d2 > 0;
                p.notes.push(NoteEv {
                    header: EventHeader { size: std::mem::size_of::<NoteEv>() as u32, time: e.frame, space_id: 0, kind: if on { 0 } else { 1 }, flags: 0 },
                    note_id: -1,
                    port_index: 0,
                    channel: ch,
                    key: e.d1 as i16,
                    velocity: if on { e.d2 as f64 / 127.0 } else { 0.0 },
                });
            } else {
                p.midi.push(MidiEvent { header: EventHeader { size: std::mem::size_of::<MidiEvent>() as u32, time: e.frame, space_id: 0, kind: 10, flags: 0 }, port_index: 0, data: [e.status, e.d1, e.d2] });
            }
        }
        // merge the two in time order
        p.list.ptrs.clear();
        let (mut a, mut b) = (0, 0);
        while a < p.notes.len() || b < p.midi.len() {
            let take_note = b >= p.midi.len() || (a < p.notes.len() && p.notes[a].header.time <= p.midi[b].header.time);
            if take_note {
                p.list.ptrs.push(&p.notes[a].header as *const EventHeader);
                a += 1;
            } else {
                p.list.ptrs.push(&p.midi[b].header as *const EventHeader);
                b += 1;
            }
        }
        let in_ev = InEvents { ctx: &*p.list as *const EvList as *mut c_void, size: in_size, get: in_get };
        let out_ev = OutEvents { ctx: std::ptr::null_mut(), try_push: out_push };
        // transport
        let tr = &mut *p.transport;
        tr.header = EventHeader { size: std::mem::size_of::<TransportEv>() as u32, time: 0, space_id: 0, kind: 9, flags: 0 };
        tr.flags = 1 | 2 | 4 | if t.playing { 32 } else { 0 };
        tr.tempo = t.tempo;
        tr.song_pos_beats = (t.beats * (1i64 << 31) as f64) as i64;
        tr.song_pos_seconds = (t.beats * 60.0 / t.tempo.max(1.0) * (1i64 << 31) as f64) as i64;
        tr.bar_start = ((t.beats / 4.0).floor() * 4.0 * (1i64 << 31) as f64) as i64;
        tr.bar_number = (t.beats / 4.0).floor() as i32;
        tr.tsig_num = 4;
        tr.tsig_denom = 4;
        // audio: inputs get the signal (both sides on every stereo port), outputs start silent
        let mut k = 0;
        for &c in &self.in_ports {
            for ch in 0..c as usize {
                p.ins[k][..n].copy_from_slice(&inputs[ch.min(1)][..n]);
                k += 1;
            }
        }
        for b in p.outs.iter_mut() {
            b[..n].fill(0.0);
        }
        let mut in_ptrs = [std::ptr::null_mut::<f32>(); 64];
        let mut out_ptrs = [std::ptr::null_mut::<f32>(); 64];
        for (i, b) in p.ins.iter_mut().take(64).enumerate() {
            in_ptrs[i] = b.as_mut_ptr();
        }
        for (i, b) in p.outs.iter_mut().take(64).enumerate() {
            out_ptrs[i] = b.as_mut_ptr();
        }
        let mut in_bufs: [AudioBuffer; 16] = unsafe { std::mem::zeroed() };
        let mut out_bufs: [AudioBuffer; 16] = unsafe { std::mem::zeroed() };
        let mut off = 0;
        for (i, &c) in self.in_ports.iter().enumerate() {
            in_bufs[i] = AudioBuffer { data32: unsafe { in_ptrs.as_mut_ptr().add(off) }, data64: std::ptr::null_mut(), channel_count: c, latency: 0, constant_mask: 0 };
            off += c as usize;
        }
        let mut off = 0;
        let outs = if self.out_ports.is_empty() { &[2u32][..] } else { &self.out_ports[..] };
        for (i, &c) in outs.iter().enumerate() {
            out_bufs[i] = AudioBuffer { data32: unsafe { out_ptrs.as_mut_ptr().add(off) }, data64: std::ptr::null_mut(), channel_count: c, latency: 0, constant_mask: 0 };
            off += c as usize;
        }
        let process = Process {
            steady_time: p.steady,
            frames_count: n as u32,
            transport: &*p.transport,
            audio_inputs: in_bufs.as_ptr(),
            audio_outputs: out_bufs.as_mut_ptr(),
            audio_inputs_count: self.in_ports.len() as u32,
            audio_outputs_count: outs.len() as u32,
            in_events: &in_ev,
            out_events: &out_ev,
        };
        let status = unsafe { ((*self.plugin).process)(self.plugin, &process) };
        p.steady += n as i64;
        if status == 0 {
            return false; // CLAP_PROCESS_ERROR
        }
        let [ol, or] = outputs;
        ol[..n].copy_from_slice(&p.outs[0][..n]);
        let right = if outs[0] >= 2 { 1 } else { 0 };
        or[..n].copy_from_slice(&p.outs[right][..n]);
        true
    }

    fn has_editor(&self) -> bool {
        self.gui.is_some_and(|g| unsafe { ((*g).is_api_supported)(self.plugin, WIN32.as_ptr(), false) })
    }

    fn open_editor(&self, parent: isize) -> Option<(i32, i32)> {
        let g = self.gui?;
        unsafe {
            if !((*g).create)(self.plugin, WIN32.as_ptr(), false) {
                return None;
            }
            let w = Window { api: WIN32.as_ptr(), handle: parent as *mut c_void };
            if !((*g).set_parent)(self.plugin, &w) {
                ((*g).destroy)(self.plugin);
                return None;
            }
            let (mut wd, mut ht) = (0u32, 0u32);
            if !((*g).get_size)(self.plugin, &mut wd, &mut ht) || wd == 0 || ht == 0 {
                wd = 640;
                ht = 400;
            }
            ((*g).show)(self.plugin);
            Some((wd as i32, ht as i32))
        }
    }

    fn close_editor(&self) {
        if let Some(g) = self.gui {
            unsafe {
                ((*g).hide)(self.plugin);
                ((*g).destroy)(self.plugin);
            }
        }
    }

    fn take_resize(&self) -> Option<(i32, i32)> {
        let v = unsafe { (*self.shared).resize.swap(0, Ordering::Relaxed) };
        if v == 0 {
            return None;
        }
        let (w, h) = ((v >> 32) as u32, v as u32);
        if let Some(g) = self.gui {
            unsafe { ((*g).set_size)(self.plugin, w, h) };
        }
        Some((w as i32, h as i32))
    }

    fn save_state(&self) -> Vec<u8> {
        let Some(s) = self.state else { return vec![] };
        let mut v: Vec<u8> = Vec::new();
        let os = OStream { ctx: &mut v as *mut Vec<u8> as *mut c_void, write: ostream_write };
        let ok = unsafe { ((*s).save)(self.plugin, &os) };
        if ok {
            v
        } else {
            vec![]
        }
    }

    fn load_state(&self, data: &[u8]) {
        let Some(s) = self.state else { return };
        if data.is_empty() {
            return;
        }
        let mut r = Reader { data, pos: 0 };
        let is = IStream { ctx: &mut r as *mut Reader as *mut c_void, read: istream_read };
        unsafe { ((*s).load)(self.plugin, &is) };
    }

    fn take_dirty(&self) -> bool {
        unsafe { (*self.shared).dirty.swap(false, Ordering::Relaxed) }
    }

    fn main_thread(&self) {
        let s = unsafe { &*self.shared };
        if s.callback.swap(false, Ordering::Acquire) {
            unsafe { ((*self.plugin).on_main_thread)(self.plugin) };
        }
        // a plugin that is not playing gets its parameter changes flushed here
        if s.flush.swap(false, Ordering::Relaxed) {
            if let Some(pe) = self.params {
                if let Ok(p) = self.proc.try_lock() {
                    if !p.started {
                        let list = EvList { ptrs: vec![] };
                        let in_ev = InEvents { ctx: &list as *const EvList as *mut c_void, size: in_size, get: in_get };
                        let out_ev = OutEvents { ctx: std::ptr::null_mut(), try_push: out_push };
                        unsafe { ((*pe).flush)(self.plugin, &in_ev, &out_ev) };
                    }
                }
            }
        }
    }

    fn is_instrument(&self) -> bool {
        self.instrument
    }

    fn name(&self) -> String {
        self.name.clone()
    }
}

impl Drop for Clap {
    fn drop(&mut self) {
        unsafe {
            if let Ok(p) = self.proc.lock() {
                if p.started {
                    ((*self.plugin).stop_processing)(self.plugin);
                }
            }
            ((*self.plugin).deactivate)(self.plugin);
            ((*self.plugin).destroy)(self.plugin);
            drop(Box::from_raw(self.host));
            drop(Box::from_raw(self.shared));
        }
    }
}
