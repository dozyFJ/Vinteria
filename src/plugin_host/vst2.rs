//! VST 2.4 plugins: a DLL with `VSTPluginMain`, talked to through the `AEffect` dispatcher.
use super::win::Lib;
use super::{Host, MidiEv, Transport, MAX_BLOCK};
use std::ffi::c_void;
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU64, Ordering};
use std::sync::Mutex;

type Dispatcher = unsafe extern "C" fn(*mut AEffect, i32, i32, isize, *mut c_void, f32) -> isize;
type ProcessFn = unsafe extern "C" fn(*mut AEffect, *mut *mut f32, *mut *mut f32, i32);
type SetParam = unsafe extern "C" fn(*mut AEffect, i32, f32);
type GetParam = unsafe extern "C" fn(*mut AEffect, i32) -> f32;
type HostCb = unsafe extern "C" fn(*mut AEffect, i32, i32, isize, *mut c_void, f32) -> isize;

#[repr(C)]
struct AEffect {
    magic: i32,
    dispatcher: Dispatcher,
    process: usize,
    set_parameter: SetParam,
    get_parameter: GetParam,
    num_programs: i32,
    num_params: i32,
    num_inputs: i32,
    num_outputs: i32,
    flags: i32,
    resvd1: isize,
    resvd2: isize,
    initial_delay: i32,
    real_qualities: i32,
    off_qualities: i32,
    io_ratio: f32,
    object: *mut c_void,
    user: *mut c_void,
    unique_id: i32,
    version: i32,
    process_replacing: Option<ProcessFn>,
    process_double_replacing: usize,
    future: [u8; 56],
}

#[repr(C)]
#[derive(Clone, Copy)]
struct VstMidiEvent {
    kind: i32,
    byte_size: i32,
    delta_frames: i32,
    flags: i32,
    note_length: i32,
    note_offset: i32,
    midi_data: [u8; 4],
    detune: i8,
    note_off_velocity: u8,
    reserved1: u8,
    reserved2: u8,
}

const MAX_EV: usize = 512;

#[repr(C)]
struct VstEvents {
    num: i32,
    reserved: isize,
    events: [*mut VstMidiEvent; MAX_EV],
}

#[repr(C)]
#[derive(Default, Clone, Copy)]
struct VstTimeInfo {
    sample_pos: f64,
    sample_rate: f64,
    nano_seconds: f64,
    ppq_pos: f64,
    tempo: f64,
    bar_start_pos: f64,
    cycle_start_pos: f64,
    cycle_end_pos: f64,
    time_sig_numerator: i32,
    time_sig_denominator: i32,
    smpte_offset: i32,
    smpte_frame_rate: i32,
    samples_to_next_clock: i32,
    flags: i32,
}

#[repr(C)]
struct ERect {
    top: i16,
    left: i16,
    bottom: i16,
    right: i16,
}

const MAGIC: i32 = 0x5673_7450; // 'VstP'
const FLAG_HAS_EDITOR: i32 = 1;
const FLAG_PROGRAM_CHUNKS: i32 = 1 << 5;
const FLAG_IS_SYNTH: i32 = 1 << 8;

/// what the host callback needs to know about one plugin (reached through `AEffect::resvd1`)
struct Shared {
    sr: f64,
    dirty: AtomicBool,
    resize: AtomicU64,
    time: std::cell::UnsafeCell<VstTimeInfo>,
    sample_pos: AtomicI32,
    /// the parameter moved last in the editor (index + 1; 0 = none yet)
    touched: AtomicI32,
}

unsafe impl Sync for Shared {}

unsafe extern "C" fn host_cb(effect: *mut AEffect, opcode: i32, index: i32, value: isize, ptr: *mut c_void, _opt: f32) -> isize {
    let shared = if effect.is_null() || (*effect).resvd1 == 0 { None } else { Some(&*((*effect).resvd1 as *const Shared)) };
    let copy_str = |s: &str| {
        if !ptr.is_null() {
            let b = s.as_bytes();
            std::ptr::copy_nonoverlapping(b.as_ptr(), ptr as *mut u8, b.len());
            *(ptr as *mut u8).add(b.len()) = 0;
        }
    };
    match opcode {
        0 | 43 | 44 => {
            // automate, begin / end edit: the settings changed
            if let Some(s) = shared {
                s.dirty.store(true, Ordering::Relaxed);
                if opcode != 44 && index >= 0 {
                    s.touched.store(index + 1, Ordering::Relaxed);
                }
            }
            1
        }
        1 => 2400, // version
        6 => 1,    // wantMidi
        7 => match shared {
            Some(s) => s.time.get() as isize,
            None => 0,
        },
        13 => 1, // ioChanged
        15 => {
            if let Some(s) = shared {
                s.resize.store(((index as u32 as u64) << 32) | value as u32 as u64, Ordering::Relaxed);
            }
            1
        }
        16 => shared.map_or(44100, |s| s.sr as isize),
        17 => MAX_BLOCK as isize,
        23 => {
            if super::is_audio_thread() {
                2
            } else {
                1
            }
        }
        24 => 1,
        32 => {
            copy_str("Vinteria");
            1
        }
        33 => {
            copy_str("Vinteria Daw");
            1
        }
        34 => 1000,
        37 => {
            if ptr.is_null() {
                return 0;
            }
            let q = std::ffi::CStr::from_ptr(ptr as *const std::ffi::c_char).to_string_lossy();
            match q.as_ref() {
                "sendVstEvents" | "sendVstMidiEvent" | "sendVstTimeInfo" | "receiveVstEvents" | "receiveVstMidiEvent" | "sizeWindow" | "supplyIdle" | "supportShell" | "shellCategory" => 1,
                _ => 0,
            }
        }
        38 => 1, // English
        42 => 1, // updateDisplay
        _ => 0,
    }
}

struct Proc {
    ins: Vec<Vec<f32>>,
    outs: Vec<Vec<f32>>,
    events: Box<VstEvents>,
    storage: Box<[VstMidiEvent; MAX_EV]>,
}

pub struct Vst2 {
    effect: *mut AEffect,
    shared: *mut Shared,
    proc: Mutex<Proc>,
    name: String,
    instrument: bool,
    _lib: Lib,
}

unsafe impl Send for Vst2 {}
unsafe impl Sync for Vst2 {}

impl Vst2 {
    fn dispatch(&self, op: i32, index: i32, value: isize, ptr: *mut c_void, opt: f32) -> isize {
        unsafe { ((*self.effect).dispatcher)(self.effect, op, index, value, ptr, opt) }
    }

    pub fn load(path: &Path, sr: f64) -> Result<Vst2, String> {
        let lib = Lib::open(path)?;
        let main = lib.sym("VSTPluginMain").or_else(|| lib.sym("main")).ok_or("это не VST2-плагин (нет VSTPluginMain)")?;
        let main: unsafe extern "C" fn(HostCb) -> *mut AEffect = unsafe { std::mem::transmute(main) };
        let effect = unsafe { main(host_cb) };
        if effect.is_null() {
            return Err("плагин не создался (возможно, не активирован или нет лицензии)".into());
        }
        unsafe {
            if (*effect).magic != MAGIC {
                return Err("это не VST2-плагин".into());
            }
            if (*effect).process_replacing.is_none() {
                return Err("слишком старый VST-плагин (нет processReplacing)".into());
            }
        }
        let shared = Box::into_raw(Box::new(Shared { sr, dirty: AtomicBool::new(false), resize: AtomicU64::new(0), time: std::cell::UnsafeCell::new(VstTimeInfo::default()), sample_pos: AtomicI32::new(0), touched: AtomicI32::new(0) }));
        unsafe {
            (*effect).resvd1 = shared as isize;
        }
        let (ni, no) = unsafe { ((*effect).num_inputs.max(0) as usize, (*effect).num_outputs.max(0) as usize) };
        let storage = Box::new([VstMidiEvent { kind: 1, byte_size: 32, delta_frames: 0, flags: 1, note_length: 0, note_offset: 0, midi_data: [0; 4], detune: 0, note_off_velocity: 0, reserved1: 0, reserved2: 0 }; MAX_EV]);
        let events = Box::new(VstEvents { num: 0, reserved: 0, events: [std::ptr::null_mut(); MAX_EV] });
        let mut v = Vst2 {
            effect,
            shared,
            proc: Mutex::new(Proc { ins: vec![vec![0.0; MAX_BLOCK]; ni.max(1)], outs: vec![vec![0.0; MAX_BLOCK]; no.max(2)], events, storage }),
            name: String::new(),
            instrument: false,
            _lib: lib,
        };
        v.dispatch(0, 0, 0, std::ptr::null_mut(), 0.0); // open
        v.dispatch(10, 0, 0, std::ptr::null_mut(), sr as f32); // sample rate
        v.dispatch(11, 0, MAX_BLOCK as isize, std::ptr::null_mut(), 0.0); // block size
        v.dispatch(12, 0, 1, std::ptr::null_mut(), 0.0); // mains on
        v.dispatch(71, 0, 0, std::ptr::null_mut(), 0.0); // start process
        let mut name = [0u8; 256];
        v.dispatch(45, 0, 0, name.as_mut_ptr() as *mut c_void, 0.0);
        let n = name.iter().position(|&c| c == 0).unwrap_or(0);
        v.name = String::from_utf8_lossy(&name[..n]).trim().to_string();
        if v.name.is_empty() {
            v.name = path.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
        }
        let flags = unsafe { (*effect).flags };
        let category = v.dispatch(35, 0, 0, std::ptr::null_mut(), 0.0);
        v.instrument = flags & FLAG_IS_SYNTH != 0 || category == 2 || (ni == 0 && no > 0);
        Ok(v)
    }

    fn rect(&self) -> Option<(i32, i32)> {
        let mut r: *mut ERect = std::ptr::null_mut();
        self.dispatch(13, 0, 0, &mut r as *mut _ as *mut c_void, 0.0);
        if r.is_null() {
            return None;
        }
        let r = unsafe { &*r };
        let (w, h) = ((r.right - r.left) as i32, (r.bottom - r.top) as i32);
        (w > 0 && h > 0).then_some((w, h))
    }
}

impl Host for Vst2 {
    fn last_touched(&self) -> Option<u32> {
        match unsafe { (*self.shared).touched.load(Ordering::Relaxed) } { 0 => None, i => Some((i - 1) as u32) }
    }

    fn param_title(&self, id: u32) -> String {
        let mut buf = [0u8; 64];
        self.dispatch(8, id as i32, 0, buf.as_mut_ptr() as *mut c_void, 0.0); // effGetParamName
        let n = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
        let t = String::from_utf8_lossy(&buf[..n]).trim().to_owned();
        if t.is_empty() { format!("Параметр {}", id + 1) } else { t }
    }

    fn param_value(&self, id: u32) -> f64 {
        unsafe { ((*self.effect).get_parameter)(self.effect, id as i32) as f64 }
    }

    fn automate(&self, id: u32, value: f64) {
        unsafe {
            if (id as i32) < (*self.effect).num_params {
                ((*self.effect).set_parameter)(self.effect, id as i32, value as f32);
            }
        }
    }

    fn process(&self, inputs: [&[f32]; 2], outputs: [&mut [f32]; 2], events: &[MidiEv], t: &Transport) -> bool {
        let n = outputs[0].len().min(MAX_BLOCK);
        let Ok(mut p) = self.proc.lock() else { return false };
        let p = &mut *p;
        unsafe {
            let s = &*self.shared;
            let ti = &mut *s.time.get();
            ti.sample_rate = t.sr;
            ti.tempo = t.tempo;
            ti.ppq_pos = t.beats;
            ti.bar_start_pos = (t.beats / 4.0).floor() * 4.0;
            ti.time_sig_numerator = 4;
            ti.time_sig_denominator = 4;
            ti.sample_pos = t.beats * 60.0 / t.tempo.max(1.0) * t.sr;
            ti.flags = (1 << 9) | (1 << 10) | (1 << 11) | (1 << 13) | if t.playing { 2 } else { 0 };
            let _ = s.sample_pos.load(Ordering::Relaxed);
        }
        if !events.is_empty() {
            let k = events.len().min(MAX_EV);
            for (i, e) in events.iter().take(k).enumerate() {
                let m = &mut p.storage[i];
                m.delta_frames = e.frame as i32;
                m.midi_data = [e.status, e.d1, e.d2, 0];
                p.events.events[i] = m as *mut VstMidiEvent;
            }
            p.events.num = k as i32;
            self.dispatch(25, 0, 0, &mut *p.events as *mut VstEvents as *mut c_void, 0.0);
        }
        for (k, b) in p.ins.iter_mut().enumerate() {
            b[..n].copy_from_slice(&inputs[k.min(1)][..n]);
        }
        for b in p.outs.iter_mut() {
            b[..n].fill(0.0);
        }
        let mut ins: Vec<*mut f32> = Vec::new();
        let mut outs: Vec<*mut f32> = Vec::new();
        // the pointer arrays are small and fixed: built on the stack when possible
        let mut ins_a = [std::ptr::null_mut::<f32>(); 32];
        let mut outs_a = [std::ptr::null_mut::<f32>(); 64];
        let (ip, op) = unsafe {
            let ni = ((*self.effect).num_inputs.max(0) as usize).min(p.ins.len());
            let no = ((*self.effect).num_outputs.max(0) as usize).min(p.outs.len());
            let ip = if ni <= 32 {
                for k in 0..ni {
                    ins_a[k] = p.ins[k].as_mut_ptr();
                }
                ins_a.as_mut_ptr()
            } else {
                ins = p.ins.iter_mut().map(|b| b.as_mut_ptr()).collect();
                ins.as_mut_ptr()
            };
            let op = if no <= 64 {
                for k in 0..no {
                    outs_a[k] = p.outs[k].as_mut_ptr();
                }
                outs_a.as_mut_ptr()
            } else {
                outs = p.outs.iter_mut().map(|b| b.as_mut_ptr()).collect();
                outs.as_mut_ptr()
            };
            (ip, op)
        };
        unsafe {
            if let Some(f) = (*self.effect).process_replacing {
                f(self.effect, ip, op, n as i32);
            }
        }
        drop((ins, outs));
        let no = unsafe { (*self.effect).num_outputs.max(0) as usize };
        let [ol, or] = outputs;
        ol[..n].copy_from_slice(&p.outs[0][..n]);
        if no >= 2 {
            or[..n].copy_from_slice(&p.outs[1][..n]);
        } else {
            or[..n].copy_from_slice(&p.outs[0][..n]);
        }
        true
    }

    fn has_editor(&self) -> bool {
        unsafe { (*self.effect).flags & FLAG_HAS_EDITOR != 0 }
    }

    fn open_editor(&self, parent: isize) -> Option<(i32, i32)> {
        let before = self.rect();
        let ok = self.dispatch(14, 0, 0, parent as *mut c_void, 0.0);
        let _ = ok;
        self.rect().or(before).or(Some((640, 400)))
    }

    fn close_editor(&self) {
        self.dispatch(15, 0, 0, std::ptr::null_mut(), 0.0);
    }

    fn idle(&self) {
        self.dispatch(19, 0, 0, std::ptr::null_mut(), 0.0);
    }

    fn set_sample_rate(&self, sr: f64) -> bool {
        let Ok(_p) = self.proc.lock() else { return false };
        unsafe { (*self.shared).sr = sr };
        self.dispatch(72, 0, 0, std::ptr::null_mut(), 0.0); // stop process
        self.dispatch(12, 0, 0, std::ptr::null_mut(), 0.0); // mains off
        self.dispatch(10, 0, 0, std::ptr::null_mut(), sr as f32);
        self.dispatch(12, 0, 1, std::ptr::null_mut(), 0.0); // mains on
        self.dispatch(71, 0, 0, std::ptr::null_mut(), 0.0); // start process
        true
    }

    fn take_resize(&self) -> Option<(i32, i32)> {
        let v = unsafe { (*self.shared).resize.swap(0, Ordering::Relaxed) };
        (v != 0).then(|| ((v >> 32) as i32, v as u32 as i32))
    }

    fn save_state(&self) -> Vec<u8> {
        let flags = unsafe { (*self.effect).flags };
        if flags & FLAG_PROGRAM_CHUNKS != 0 {
            let mut data: *mut u8 = std::ptr::null_mut();
            let len = self.dispatch(23, 0, 0, &mut data as *mut _ as *mut c_void, 0.0);
            if len > 0 && !data.is_null() {
                let mut v = vec![b'C'];
                v.extend_from_slice(unsafe { std::slice::from_raw_parts(data, len as usize) });
                return v;
            }
        }
        let n = unsafe { (*self.effect).num_params.max(0) };
        let mut v = vec![b'P'];
        for i in 0..n {
            let x = unsafe { ((*self.effect).get_parameter)(self.effect, i) };
            v.extend_from_slice(&x.to_le_bytes());
        }
        v
    }

    fn load_state(&self, data: &[u8]) {
        match data.first() {
            Some(b'C') => {
                let mut chunk = data[1..].to_vec();
                self.dispatch(24, 0, chunk.len() as isize, chunk.as_mut_ptr() as *mut c_void, 0.0);
            }
            Some(b'P') => {
                let n = unsafe { (*self.effect).num_params.max(0) as usize };
                for (i, b) in data[1..].chunks_exact(4).take(n).enumerate() {
                    let x = f32::from_le_bytes([b[0], b[1], b[2], b[3]]);
                    unsafe { ((*self.effect).set_parameter)(self.effect, i as i32, x) };
                }
            }
            _ => {}
        }
    }

    fn take_dirty(&self) -> bool {
        unsafe { (*self.shared).dirty.swap(false, Ordering::Relaxed) }
    }

    fn is_instrument(&self) -> bool {
        self.instrument
    }

    fn name(&self) -> String {
        self.name.clone()
    }
}

impl Drop for Vst2 {
    fn drop(&mut self) {
        self.dispatch(72, 0, 0, std::ptr::null_mut(), 0.0); // stop process
        self.dispatch(12, 0, 0, std::ptr::null_mut(), 0.0); // mains off
        self.dispatch(1, 0, 0, std::ptr::null_mut(), 0.0); // close: the plugin frees itself
        unsafe {
            drop(Box::from_raw(self.shared));
        }
    }
}
