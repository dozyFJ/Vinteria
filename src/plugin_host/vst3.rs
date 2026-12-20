//! VST3 plugins: `GetPluginFactory` of the module, the component (audio) and the edit controller (parameters, editor)
//! talked to through their COM-style interfaces. The host objects a plugin needs (host application, messages,
//! streams, event and parameter lists, component handler, plug frame) are implemented here.
#![allow(clippy::missing_safety_doc)]
use super::win::Lib;
use super::{Host, MidiEv, Transport, MAX_BLOCK};
use std::collections::HashMap;
use std::ffi::{c_char, c_void, CStr};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::Mutex;

type Tuid = [u8; 16];
type Ptr = *mut c_void;

const OK: i32 = 0;
const FALSE: i32 = 1;
const NO_INTERFACE: i32 = 0x8000_4002u32 as i32;
const INVALID: i32 = 0x8007_0057u32 as i32;

/// FUID as Windows stores it (COM byte order)
const fn uid(l1: u32, l2: u32, l3: u32, l4: u32) -> Tuid {
    [
        l1 as u8, (l1 >> 8) as u8, (l1 >> 16) as u8, (l1 >> 24) as u8,
        (l2 >> 16) as u8, (l2 >> 24) as u8, l2 as u8, (l2 >> 8) as u8,
        (l3 >> 24) as u8, (l3 >> 16) as u8, (l3 >> 8) as u8, l3 as u8,
        (l4 >> 24) as u8, (l4 >> 16) as u8, (l4 >> 8) as u8, l4 as u8,
    ]
}

const IID_FUNKNOWN: Tuid = uid(0x0000_0000, 0x0000_0000, 0xC000_0000, 0x0000_0046);
const IID_PLUGIN_FACTORY2: Tuid = uid(0x0007_B650, 0xF24B_4C0B, 0xA464_EDB9, 0xF00B_2ABB);
const IID_COMPONENT: Tuid = uid(0xE831_FF31, 0xF2D5_4301, 0x928E_BBEE, 0x2569_7802);
const IID_AUDIO_PROCESSOR: Tuid = uid(0x4204_3F99, 0xB7DA_453C, 0xA569_E79D, 0x9AAE_C33D);
const IID_EDIT_CONTROLLER: Tuid = uid(0xDCD7_BBE3, 0x7742_448D, 0xA874_AACC, 0x979C_759E);
const IID_CONNECTION_POINT: Tuid = uid(0x70A4_156F, 0x6E6E_4026, 0x9891_48BF, 0xAA60_D8D1);
const IID_PLUG_VIEW: Tuid = uid(0x5BC3_2507, 0xD060_49EA, 0xA615_1B52, 0x2B75_5B29);
const IID_HOST_APPLICATION: Tuid = uid(0x58E5_95CC, 0xDB2D_4969, 0x8B6A_AF8C, 0x36A6_64E5);
const IID_BSTREAM: Tuid = uid(0xC3BF_6EA2, 0x3099_4752, 0x9B6B_F990, 0x1EE3_3E9B);
const IID_COMPONENT_HANDLER: Tuid = uid(0x93A0_BEA3, 0x0BD0_45DB, 0x8E89_0B0C, 0xC1E4_6AC6);
const IID_PLUG_FRAME: Tuid = uid(0x367F_AF01, 0xAFA9_4693, 0x8D4D_A2A0, 0xED08_82A3);
const IID_MESSAGE: Tuid = uid(0x936F_033B, 0xC6C0_47DB, 0xBB08_82F8, 0x13C1_E613);
const IID_ATTRIBUTE_LIST: Tuid = uid(0x1E5F_0AEB, 0xCC7F_4533, 0xA254_4011, 0x38AD_5EE4);

// ------------------------------------------------ the plugin's interfaces (vtables)

#[repr(C)]
struct Unk {
    query_interface: unsafe extern "system" fn(Ptr, *const Tuid, *mut Ptr) -> i32,
    add_ref: unsafe extern "system" fn(Ptr) -> u32,
    release: unsafe extern "system" fn(Ptr) -> u32,
}

#[repr(C)]
struct FactoryV {
    unk: Unk,
    get_factory_info: unsafe extern "system" fn(Ptr, Ptr) -> i32,
    count_classes: unsafe extern "system" fn(Ptr) -> i32,
    get_class_info: unsafe extern "system" fn(Ptr, i32, *mut ClassInfo) -> i32,
    create_instance: unsafe extern "system" fn(Ptr, *const Tuid, *const Tuid, *mut Ptr) -> i32,
}

#[repr(C)]
struct Factory2V {
    f: FactoryV,
    get_class_info2: unsafe extern "system" fn(Ptr, i32, *mut ClassInfo2) -> i32,
}

#[repr(C)]
struct ClassInfo {
    cid: Tuid,
    cardinality: i32,
    category: [c_char; 32],
    name: [c_char; 64],
}

#[repr(C)]
struct ClassInfo2 {
    cid: Tuid,
    cardinality: i32,
    category: [c_char; 32],
    name: [c_char; 64],
    class_flags: u32,
    sub_categories: [c_char; 128],
    vendor: [c_char; 64],
    version: [c_char; 64],
    sdk_version: [c_char; 64],
}

#[repr(C)]
struct ComponentV {
    unk: Unk,
    initialize: unsafe extern "system" fn(Ptr, Ptr) -> i32,
    terminate: unsafe extern "system" fn(Ptr) -> i32,
    get_controller_class_id: unsafe extern "system" fn(Ptr, *mut Tuid) -> i32,
    set_io_mode: unsafe extern "system" fn(Ptr, i32) -> i32,
    get_bus_count: unsafe extern "system" fn(Ptr, i32, i32) -> i32,
    get_bus_info: unsafe extern "system" fn(Ptr, i32, i32, i32, *mut BusInfo) -> i32,
    get_routing_info: unsafe extern "system" fn(Ptr, Ptr, Ptr) -> i32,
    activate_bus: unsafe extern "system" fn(Ptr, i32, i32, i32, u8) -> i32,
    set_active: unsafe extern "system" fn(Ptr, u8) -> i32,
    set_state: unsafe extern "system" fn(Ptr, Ptr) -> i32,
    get_state: unsafe extern "system" fn(Ptr, Ptr) -> i32,
}

#[repr(C)]
struct BusInfo {
    media_type: i32,
    direction: i32,
    channel_count: i32,
    name: [u16; 128],
    bus_type: i32,
    flags: u32,
}

#[repr(C)]
struct ProcessorV {
    unk: Unk,
    set_bus_arrangements: unsafe extern "system" fn(Ptr, *mut u64, i32, *mut u64, i32) -> i32,
    get_bus_arrangement: unsafe extern "system" fn(Ptr, i32, i32, *mut u64) -> i32,
    can_process_sample_size: unsafe extern "system" fn(Ptr, i32) -> i32,
    get_latency_samples: unsafe extern "system" fn(Ptr) -> u32,
    setup_processing: unsafe extern "system" fn(Ptr, *mut ProcessSetup) -> i32,
    set_processing: unsafe extern "system" fn(Ptr, u8) -> i32,
    process: unsafe extern "system" fn(Ptr, *mut ProcessData) -> i32,
    get_tail_samples: unsafe extern "system" fn(Ptr) -> u32,
}

#[repr(C)]
struct ControllerV {
    unk: Unk,
    initialize: unsafe extern "system" fn(Ptr, Ptr) -> i32,
    terminate: unsafe extern "system" fn(Ptr) -> i32,
    set_component_state: unsafe extern "system" fn(Ptr, Ptr) -> i32,
    set_state: unsafe extern "system" fn(Ptr, Ptr) -> i32,
    get_state: unsafe extern "system" fn(Ptr, Ptr) -> i32,
    get_parameter_count: unsafe extern "system" fn(Ptr) -> i32,
    get_parameter_info: unsafe extern "system" fn(Ptr, i32, Ptr) -> i32,
    get_param_string_by_value: unsafe extern "system" fn(Ptr, u32, f64, *mut u16) -> i32,
    get_param_value_by_string: unsafe extern "system" fn(Ptr, u32, *const u16, *mut f64) -> i32,
    normalized_param_to_plain: unsafe extern "system" fn(Ptr, u32, f64) -> f64,
    plain_param_to_normalized: unsafe extern "system" fn(Ptr, u32, f64) -> f64,
    get_param_normalized: unsafe extern "system" fn(Ptr, u32) -> f64,
    set_param_normalized: unsafe extern "system" fn(Ptr, u32, f64) -> i32,
    set_component_handler: unsafe extern "system" fn(Ptr, Ptr) -> i32,
    create_view: unsafe extern "system" fn(Ptr, *const c_char) -> Ptr,
}

#[repr(C)]
struct ConnectionV {
    unk: Unk,
    connect: unsafe extern "system" fn(Ptr, Ptr) -> i32,
    disconnect: unsafe extern "system" fn(Ptr, Ptr) -> i32,
    notify: unsafe extern "system" fn(Ptr, Ptr) -> i32,
}

#[repr(C)]
#[derive(Default, Clone, Copy)]
struct ViewRect {
    left: i32,
    top: i32,
    right: i32,
    bottom: i32,
}

#[repr(C)]
struct ViewV {
    unk: Unk,
    is_platform_type_supported: unsafe extern "system" fn(Ptr, *const c_char) -> i32,
    attached: unsafe extern "system" fn(Ptr, Ptr, *const c_char) -> i32,
    removed: unsafe extern "system" fn(Ptr) -> i32,
    on_wheel: unsafe extern "system" fn(Ptr, f32) -> i32,
    on_key_down: unsafe extern "system" fn(Ptr, u16, i16, i16) -> i32,
    on_key_up: unsafe extern "system" fn(Ptr, u16, i16, i16) -> i32,
    get_size: unsafe extern "system" fn(Ptr, *mut ViewRect) -> i32,
    on_size: unsafe extern "system" fn(Ptr, *mut ViewRect) -> i32,
    on_focus: unsafe extern "system" fn(Ptr, u8) -> i32,
    set_frame: unsafe extern "system" fn(Ptr, Ptr) -> i32,
    can_resize: unsafe extern "system" fn(Ptr) -> i32,
    check_size_constraint: unsafe extern "system" fn(Ptr, *mut ViewRect) -> i32,
}

#[repr(C)]
struct ProcessSetup {
    process_mode: i32,
    symbolic_sample_size: i32,
    max_samples_per_block: i32,
    sample_rate: f64,
}

#[repr(C)]
struct AudioBusBuffers {
    num_channels: i32,
    silence_flags: u64,
    buffers: *mut *mut f32,
}

#[repr(C)]
struct ProcessData {
    process_mode: i32,
    symbolic_sample_size: i32,
    num_samples: i32,
    num_inputs: i32,
    num_outputs: i32,
    inputs: *mut AudioBusBuffers,
    outputs: *mut AudioBusBuffers,
    input_parameter_changes: Ptr,
    output_parameter_changes: Ptr,
    input_events: Ptr,
    output_events: Ptr,
    process_context: *mut ProcessContext,
}

#[repr(C)]
#[derive(Default)]
struct ProcessContext {
    state: u32,
    sample_rate: f64,
    project_time_samples: i64,
    system_time: i64,
    continous_time_samples: i64,
    project_time_music: f64,
    bar_position_music: f64,
    cycle_start_music: f64,
    cycle_end_music: f64,
    tempo: f64,
    time_sig_numerator: i32,
    time_sig_denominator: i32,
    chord: [u8; 4],
    smpte_offset_subframes: i32,
    frame_rate: [u32; 2],
    samples_to_next_clock: i32,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct Event {
    bus_index: i32,
    sample_offset: i32,
    ppq_position: f64,
    flags: u16,
    kind: u16,
    pad: u32,
    data: [u8; 24],
}

unsafe fn vt<'a, T>(obj: Ptr) -> &'a T {
    &**(obj as *mut *const T)
}

unsafe fn release(obj: Ptr) {
    if !obj.is_null() {
        (vt::<Unk>(obj).release)(obj);
    }
}

unsafe fn query(obj: Ptr, iid: &Tuid) -> Ptr {
    let mut out: Ptr = std::ptr::null_mut();
    if obj.is_null() {
        return out;
    }
    if (vt::<Unk>(obj).query_interface)(obj, iid, &mut out) != OK {
        return std::ptr::null_mut();
    }
    out
}

fn cstr(b: &[c_char]) -> String {
    let n = b.iter().position(|&c| c == 0).unwrap_or(b.len());
    let v: Vec<u8> = b[..n].iter().map(|&c| c as u8).collect();
    String::from_utf8_lossy(&v).to_string()
}

// ------------------------------------------------ host objects

/// every host object starts with its vtable pointer and a reference count
#[repr(C)]
struct Obj<V: 'static, D> {
    vtbl: &'static V,
    refs: AtomicU32,
    data: D,
}

impl<V: 'static, D> Obj<V, D> {
    fn new(vtbl: &'static V, data: D) -> *mut Self {
        Box::into_raw(Box::new(Obj { vtbl, refs: AtomicU32::new(1), data }))
    }
}

unsafe extern "system" fn add_ref<V: 'static, D>(this: Ptr) -> u32 {
    (*(this as *mut Obj<V, D>)).refs.fetch_add(1, Ordering::AcqRel) + 1
}

unsafe extern "system" fn release_obj<V: 'static, D>(this: Ptr) -> u32 {
    let o = this as *mut Obj<V, D>;
    let n = (*o).refs.fetch_sub(1, Ordering::AcqRel) - 1;
    if n == 0 {
        drop(Box::from_raw(o));
    }
    n
}

/// objects the host keeps for the life of the plugin: references are counted but never free them
unsafe extern "system" fn add_ref_static(_this: Ptr) -> u32 {
    2
}
unsafe extern "system" fn release_static(_this: Ptr) -> u32 {
    1
}

macro_rules! qi_fn {
    ($name:ident, $($iid:expr),*) => {
        unsafe extern "system" fn $name(this: Ptr, iid: *const Tuid, out: *mut Ptr) -> i32 {
            if out.is_null() || iid.is_null() {
                return INVALID;
            }
            let iid = &*iid;
            if *iid == IID_FUNKNOWN $(|| *iid == $iid)* {
                (vt::<Unk>(this).add_ref)(this);
                *out = this;
                return OK;
            }
            *out = std::ptr::null_mut();
            NO_INTERFACE
        }
    };
}

// --- host application: names the host and makes messages for the plugin

#[repr(C)]
struct HostAppV {
    unk: Unk,
    get_name: unsafe extern "system" fn(Ptr, *mut u16) -> i32,
    create_instance: unsafe extern "system" fn(Ptr, *const Tuid, *const Tuid, *mut Ptr) -> i32,
}

qi_fn!(host_app_qi, IID_HOST_APPLICATION);

unsafe extern "system" fn host_app_name(_this: Ptr, out: *mut u16) -> i32 {
    for (i, c) in "Vinteria Daw".encode_utf16().chain(std::iter::once(0)).enumerate() {
        *out.add(i) = c;
    }
    OK
}

unsafe extern "system" fn host_app_create(_this: Ptr, cid: *const Tuid, iid: *const Tuid, out: *mut Ptr) -> i32 {
    let want = if !iid.is_null() { *iid } else { *cid };
    let class = if !cid.is_null() { *cid } else { want };
    if class == IID_MESSAGE || want == IID_MESSAGE {
        *out = new_message();
        return OK;
    }
    if class == IID_ATTRIBUTE_LIST || want == IID_ATTRIBUTE_LIST {
        *out = Obj::new(&ATTR_V, Mutex::new(HashMap::<String, Attr>::new())) as Ptr;
        return OK;
    }
    *out = std::ptr::null_mut();
    NO_INTERFACE
}

static HOST_APP_V: HostAppV = HostAppV { unk: Unk { query_interface: host_app_qi, add_ref: add_ref_static, release: release_static }, get_name: host_app_name, create_instance: host_app_create };

#[repr(C)]
struct HostApp {
    vtbl: &'static HostAppV,
}
static HOST_APP: HostApp = HostApp { vtbl: &HOST_APP_V };

fn host_app() -> Ptr {
    &HOST_APP as *const HostApp as Ptr
}

// --- messages and their attribute lists: the component and the controller talk with these

enum Attr {
    Int(i64),
    Float(f64),
    Str(Vec<u16>),
    Bin(Vec<u8>),
}

type AttrMap = Mutex<HashMap<String, Attr>>;

#[repr(C)]
struct AttrV {
    unk: Unk,
    set_int: unsafe extern "system" fn(Ptr, *const c_char, i64) -> i32,
    get_int: unsafe extern "system" fn(Ptr, *const c_char, *mut i64) -> i32,
    set_float: unsafe extern "system" fn(Ptr, *const c_char, f64) -> i32,
    get_float: unsafe extern "system" fn(Ptr, *const c_char, *mut f64) -> i32,
    set_string: unsafe extern "system" fn(Ptr, *const c_char, *const u16) -> i32,
    get_string: unsafe extern "system" fn(Ptr, *const c_char, *mut u16, u32) -> i32,
    set_binary: unsafe extern "system" fn(Ptr, *const c_char, *const c_void, u32) -> i32,
    get_binary: unsafe extern "system" fn(Ptr, *const c_char, *mut *const c_void, *mut u32) -> i32,
}

qi_fn!(attr_qi, IID_ATTRIBUTE_LIST);

unsafe fn attrs<'a>(this: Ptr) -> &'a AttrMap {
    &(*(this as *mut Obj<AttrV, AttrMap>)).data
}
unsafe fn key(id: *const c_char) -> String {
    if id.is_null() {
        String::new()
    } else {
        CStr::from_ptr(id).to_string_lossy().to_string()
    }
}
unsafe extern "system" fn attr_set_int(this: Ptr, id: *const c_char, v: i64) -> i32 {
    attrs(this).lock().unwrap().insert(key(id), Attr::Int(v));
    OK
}
unsafe extern "system" fn attr_get_int(this: Ptr, id: *const c_char, v: *mut i64) -> i32 {
    match attrs(this).lock().unwrap().get(&key(id)) {
        Some(Attr::Int(x)) => {
            *v = *x;
            OK
        }
        _ => FALSE,
    }
}
unsafe extern "system" fn attr_set_float(this: Ptr, id: *const c_char, v: f64) -> i32 {
    attrs(this).lock().unwrap().insert(key(id), Attr::Float(v));
    OK
}
unsafe extern "system" fn attr_get_float(this: Ptr, id: *const c_char, v: *mut f64) -> i32 {
    match attrs(this).lock().unwrap().get(&key(id)) {
        Some(Attr::Float(x)) => {
            *v = *x;
            OK
        }
        _ => FALSE,
    }
}
unsafe extern "system" fn attr_set_string(this: Ptr, id: *const c_char, s: *const u16) -> i32 {
    let mut v = vec![];
    if !s.is_null() {
        let mut i = 0;
        while *s.add(i) != 0 {
            v.push(*s.add(i));
            i += 1;
        }
    }
    attrs(this).lock().unwrap().insert(key(id), Attr::Str(v));
    OK
}
unsafe extern "system" fn attr_get_string(this: Ptr, id: *const c_char, out: *mut u16, bytes: u32) -> i32 {
    match attrs(this).lock().unwrap().get(&key(id)) {
        Some(Attr::Str(s)) => {
            let cap = (bytes as usize / 2).saturating_sub(1);
            let n = s.len().min(cap);
            std::ptr::copy_nonoverlapping(s.as_ptr(), out, n);
            *out.add(n) = 0;
            OK
        }
        _ => FALSE,
    }
}
unsafe extern "system" fn attr_set_binary(this: Ptr, id: *const c_char, data: *const c_void, size: u32) -> i32 {
    let v = if data.is_null() { vec![] } else { std::slice::from_raw_parts(data as *const u8, size as usize).to_vec() };
    attrs(this).lock().unwrap().insert(key(id), Attr::Bin(v));
    OK
}
unsafe extern "system" fn attr_get_binary(this: Ptr, id: *const c_char, data: *mut *const c_void, size: *mut u32) -> i32 {
    match attrs(this).lock().unwrap().get(&key(id)) {
        Some(Attr::Bin(b)) => {
            // the bytes stay where they are until the list changes or dies, as the interface promises
            *data = b.as_ptr() as *const c_void;
            *size = b.len() as u32;
            OK
        }
        _ => FALSE,
    }
}

static ATTR_V: AttrV = AttrV {
    unk: Unk { query_interface: attr_qi, add_ref: add_ref::<AttrV, AttrMap>, release: release_obj::<AttrV, AttrMap> },
    set_int: attr_set_int,
    get_int: attr_get_int,
    set_float: attr_set_float,
    get_float: attr_get_float,
    set_string: attr_set_string,
    get_string: attr_get_string,
    set_binary: attr_set_binary,
    get_binary: attr_get_binary,
};

struct MsgData {
    id: Mutex<std::ffi::CString>,
    attrs: Ptr,
}

impl Drop for MsgData {
    fn drop(&mut self) {
        unsafe { release(self.attrs) };
    }
}

#[repr(C)]
struct MessageV {
    unk: Unk,
    get_message_id: unsafe extern "system" fn(Ptr) -> *const c_char,
    set_message_id: unsafe extern "system" fn(Ptr, *const c_char),
    get_attributes: unsafe extern "system" fn(Ptr) -> Ptr,
}

qi_fn!(msg_qi, IID_MESSAGE);

unsafe fn msg<'a>(this: Ptr) -> &'a MsgData {
    &(*(this as *mut Obj<MessageV, MsgData>)).data
}
unsafe extern "system" fn msg_get_id(this: Ptr) -> *const c_char {
    msg(this).id.lock().unwrap().as_ptr()
}
unsafe extern "system" fn msg_set_id(this: Ptr, id: *const c_char) {
    let s = if id.is_null() { std::ffi::CString::default() } else { CStr::from_ptr(id).to_owned() };
    *msg(this).id.lock().unwrap() = s;
}
unsafe extern "system" fn msg_attrs(this: Ptr) -> Ptr {
    msg(this).attrs
}

static MESSAGE_V: MessageV = MessageV {
    unk: Unk { query_interface: msg_qi, add_ref: add_ref::<MessageV, MsgData>, release: release_obj::<MessageV, MsgData> },
    get_message_id: msg_get_id,
    set_message_id: msg_set_id,
    get_attributes: msg_attrs,
};

fn new_message() -> Ptr {
    let attrs = Obj::new(&ATTR_V, Mutex::new(HashMap::<String, Attr>::new())) as Ptr;
    Obj::new(&MESSAGE_V, MsgData { id: Mutex::new(std::ffi::CString::default()), attrs }) as Ptr
}

// --- a stream in memory: the plugin's state goes through it

struct Mem {
    data: Vec<u8>,
    pos: usize,
}

#[repr(C)]
struct StreamV {
    unk: Unk,
    read: unsafe extern "system" fn(Ptr, Ptr, i32, *mut i32) -> i32,
    write: unsafe extern "system" fn(Ptr, Ptr, i32, *mut i32) -> i32,
    seek: unsafe extern "system" fn(Ptr, i64, i32, *mut i64) -> i32,
    tell: unsafe extern "system" fn(Ptr, *mut i64) -> i32,
}

qi_fn!(stream_qi, IID_BSTREAM);

unsafe fn mem<'a>(this: Ptr) -> &'a mut Mem {
    &mut (*(this as *mut Obj<StreamV, Mem>)).data
}
unsafe extern "system" fn stream_read(this: Ptr, buf: Ptr, n: i32, read: *mut i32) -> i32 {
    let m = mem(this);
    let k = (n.max(0) as usize).min(m.data.len().saturating_sub(m.pos));
    std::ptr::copy_nonoverlapping(m.data.as_ptr().add(m.pos), buf as *mut u8, k);
    m.pos += k;
    if !read.is_null() {
        *read = k as i32;
    }
    OK
}
unsafe extern "system" fn stream_write(this: Ptr, buf: Ptr, n: i32, written: *mut i32) -> i32 {
    let m = mem(this);
    let n = n.max(0) as usize;
    let src = std::slice::from_raw_parts(buf as *const u8, n);
    if m.pos + n > m.data.len() {
        m.data.resize(m.pos + n, 0);
    }
    m.data[m.pos..m.pos + n].copy_from_slice(src);
    m.pos += n;
    if !written.is_null() {
        *written = n as i32;
    }
    OK
}
unsafe extern "system" fn stream_seek(this: Ptr, pos: i64, mode: i32, result: *mut i64) -> i32 {
    let m = mem(this);
    let base = match mode {
        1 => m.pos as i64,
        2 => m.data.len() as i64,
        _ => 0,
    };
    m.pos = (base + pos).clamp(0, m.data.len() as i64) as usize;
    if !result.is_null() {
        *result = m.pos as i64;
    }
    OK
}
unsafe extern "system" fn stream_tell(this: Ptr, pos: *mut i64) -> i32 {
    if !pos.is_null() {
        *pos = mem(this).pos as i64;
    }
    OK
}

static STREAM_V: StreamV = StreamV {
    unk: Unk { query_interface: stream_qi, add_ref: add_ref::<StreamV, Mem>, release: release_obj::<StreamV, Mem> },
    read: stream_read,
    write: stream_write,
    seek: stream_seek,
    tell: stream_tell,
};

/// a stream with `data` in it; the caller adds a reference while it is in use and releases it after
struct Stream(Ptr);

impl Stream {
    fn new(data: Vec<u8>) -> Stream {
        Stream(Obj::new(&STREAM_V, Mem { data, pos: 0 }) as Ptr)
    }
    fn rewind(&self) {
        unsafe { mem(self.0).pos = 0 };
    }
    fn take(&self) -> Vec<u8> {
        unsafe { std::mem::take(&mut mem(self.0).data) }
    }
}

impl Drop for Stream {
    fn drop(&mut self) {
        unsafe { release(self.0) };
    }
}

// --- event list (notes into process) and parameter changes (edits from the editor into process)

struct Events {
    list: Vec<Event>,
}

#[repr(C)]
struct EventListV {
    unk: Unk,
    get_event_count: unsafe extern "system" fn(Ptr) -> i32,
    get_event: unsafe extern "system" fn(Ptr, i32, *mut Event) -> i32,
    add_event: unsafe extern "system" fn(Ptr, *mut Event) -> i32,
}

qi_fn!(events_qi,);

unsafe fn evs<'a>(this: Ptr) -> &'a mut Events {
    &mut (*(this as *mut Obj<EventListV, Events>)).data
}
unsafe extern "system" fn ev_count(this: Ptr) -> i32 {
    evs(this).list.len() as i32
}
unsafe extern "system" fn ev_get(this: Ptr, i: i32, e: *mut Event) -> i32 {
    match evs(this).list.get(i.max(0) as usize) {
        Some(x) => {
            *e = *x;
            OK
        }
        None => INVALID,
    }
}
unsafe extern "system" fn ev_add(this: Ptr, e: *mut Event) -> i32 {
    let l = &mut evs(this).list;
    if l.len() < l.capacity() {
        l.push(*e);
        OK
    } else {
        FALSE
    }
}

static EVENT_LIST_V: EventListV = EventListV {
    unk: Unk { query_interface: events_qi, add_ref: add_ref_static, release: release_static },
    get_event_count: ev_count,
    get_event: ev_get,
    add_event: ev_add,
};

/// one value change of one parameter
#[repr(C)]
struct Queue {
    vtbl: &'static QueueV,
    id: u32,
    value: f64,
}

#[repr(C)]
struct QueueV {
    unk: Unk,
    get_parameter_id: unsafe extern "system" fn(Ptr) -> u32,
    get_point_count: unsafe extern "system" fn(Ptr) -> i32,
    get_point: unsafe extern "system" fn(Ptr, i32, *mut i32, *mut f64) -> i32,
    add_point: unsafe extern "system" fn(Ptr, i32, f64, *mut i32) -> i32,
}

qi_fn!(queue_qi,);

unsafe extern "system" fn q_id(this: Ptr) -> u32 {
    (*(this as *mut Queue)).id
}
unsafe extern "system" fn q_count(_this: Ptr) -> i32 {
    1
}
unsafe extern "system" fn q_get(this: Ptr, i: i32, offset: *mut i32, value: *mut f64) -> i32 {
    if i != 0 {
        return INVALID;
    }
    *offset = 0;
    *value = (*(this as *mut Queue)).value;
    OK
}
unsafe extern "system" fn q_add(_this: Ptr, _o: i32, _v: f64, _i: *mut i32) -> i32 {
    FALSE
}

static QUEUE_V: QueueV = QueueV { unk: Unk { query_interface: queue_qi, add_ref: add_ref_static, release: release_static }, get_parameter_id: q_id, get_point_count: q_count, get_point: q_get, add_point: q_add };

const MAX_PARAM_CHANGES: usize = 128;

struct Changes {
    queues: Vec<Queue>,
    count: usize,
}

#[repr(C)]
struct ChangesV {
    unk: Unk,
    get_parameter_count: unsafe extern "system" fn(Ptr) -> i32,
    get_parameter_data: unsafe extern "system" fn(Ptr, i32) -> Ptr,
    add_parameter_data: unsafe extern "system" fn(Ptr, *const u32, *mut i32) -> Ptr,
}

qi_fn!(changes_qi,);

unsafe fn changes<'a>(this: Ptr) -> &'a mut Changes {
    &mut (*(this as *mut Obj<ChangesV, Changes>)).data
}
unsafe extern "system" fn ch_count(this: Ptr) -> i32 {
    changes(this).count as i32
}
unsafe extern "system" fn ch_get(this: Ptr, i: i32) -> Ptr {
    let c = changes(this);
    if i < 0 || i as usize >= c.count {
        return std::ptr::null_mut();
    }
    &mut c.queues[i as usize] as *mut Queue as Ptr
}
unsafe extern "system" fn ch_add(_this: Ptr, _id: *const u32, index: *mut i32) -> Ptr {
    if !index.is_null() {
        *index = 0;
    }
    std::ptr::null_mut()
}

static CHANGES_V: ChangesV = ChangesV {
    unk: Unk { query_interface: changes_qi, add_ref: add_ref_static, release: release_static },
    get_parameter_count: ch_count,
    get_parameter_data: ch_get,
    add_parameter_data: ch_add,
};

// --- component handler and plug frame: the controller and the editor call the host through these

struct Shared {
    /// parameter edits made in the editor, on their way to the audio processor
    edits: Mutex<Vec<(u32, f64)>>,
    dirty: AtomicBool,
    resize: AtomicU64,
    /// the parameter the user moved last in the editor (id + 1; 0 = none yet), for «Автоматизировать»
    touched: AtomicU64,
}

/// What the edit controller tells about one parameter.
#[repr(C)]
struct ParameterInfo {
    id: u32,
    title: [u16; 128],
    short_title: [u16; 128],
    units: [u16; 128],
    step_count: i32,
    default_normalized: f64,
    unit_id: i32,
    flags: i32,
}

#[repr(C)]
struct HandlerV {
    unk: Unk,
    begin_edit: unsafe extern "system" fn(Ptr, u32) -> i32,
    perform_edit: unsafe extern "system" fn(Ptr, u32, f64) -> i32,
    end_edit: unsafe extern "system" fn(Ptr, u32) -> i32,
    restart_component: unsafe extern "system" fn(Ptr, i32) -> i32,
}

#[repr(C)]
struct HostRef {
    vtbl: *const c_void,
    shared: *const Shared,
}

qi_fn!(handler_qi, IID_COMPONENT_HANDLER);

unsafe fn host_shared<'a>(this: Ptr) -> &'a Shared {
    &*(*(this as *mut HostRef)).shared
}
unsafe extern "system" fn h_begin(_this: Ptr, _id: u32) -> i32 {
    OK
}
unsafe extern "system" fn h_perform(this: Ptr, id: u32, v: f64) -> i32 {
    let s = host_shared(this);
    if let Ok(mut e) = s.edits.lock() {
        // a knob that moves again before the audio took it: only its newest value counts (looked for among the last
        // few only: a preset sends thousands of different parameters, and a search through all of them for every one
        // costs the editor whole frames)
        let n = e.len();
        if let Some(x) = e[n.saturating_sub(8)..].iter_mut().find(|x| x.0 == id) {
            x.1 = v;
        } else if n < 16384 {
            e.push((id, v));
        }
    }
    s.dirty.store(true, Ordering::Relaxed);
    s.touched.store(id as u64 + 1, Ordering::Relaxed);
    OK
}
unsafe extern "system" fn h_end(this: Ptr, _id: u32) -> i32 {
    host_shared(this).dirty.store(true, Ordering::Relaxed);
    OK
}
unsafe extern "system" fn h_restart(this: Ptr, _flags: i32) -> i32 {
    host_shared(this).dirty.store(true, Ordering::Relaxed);
    OK
}

static HANDLER_V: HandlerV = HandlerV {
    unk: Unk { query_interface: handler_qi, add_ref: add_ref_static, release: release_static },
    begin_edit: h_begin,
    perform_edit: h_perform,
    end_edit: h_end,
    restart_component: h_restart,
};

#[repr(C)]
struct FrameV {
    unk: Unk,
    resize_view: unsafe extern "system" fn(Ptr, Ptr, *mut ViewRect) -> i32,
}

qi_fn!(frame_qi, IID_PLUG_FRAME);

unsafe extern "system" fn frame_resize(this: Ptr, view: Ptr, r: *mut ViewRect) -> i32 {
    if r.is_null() {
        return INVALID;
    }
    let rect = *r;
    let (w, h) = ((rect.right - rect.left).max(1) as u32, (rect.bottom - rect.top).max(1) as u32);
    host_shared(this).resize.store(((w as u64) << 32) | h as u64, Ordering::Relaxed);
    if !view.is_null() {
        let mut rr = rect;
        (vt::<ViewV>(view).on_size)(view, &mut rr);
    }
    OK
}

static FRAME_V: FrameV = FrameV { unk: Unk { query_interface: frame_qi, add_ref: add_ref_static, release: release_static }, resize_view: frame_resize };

// ------------------------------------------------ the plugin

struct Proc {
    ins: Vec<Vec<f32>>,
    outs: Vec<Vec<f32>>,
    in_bus: Vec<i32>,
    out_bus: Vec<i32>,
    /// the input bus that takes the sidechain (an aux bus of an effect, turned on)
    sc_bus: Option<usize>,
    events: Box<Obj<EventListV, Events>>,
    out_events: Box<Obj<EventListV, Events>>,
    changes: Box<Obj<ChangesV, Changes>>,
    out_changes: Box<Obj<ChangesV, Changes>>,
    ctx: Box<ProcessContext>,
    samples: i64,
    processing: bool,
}

pub struct Vst3 {
    component: Ptr,
    processor: Ptr,
    controller: Ptr,
    /// the controller is an object of its own (not the component itself)
    separate: bool,
    cp_component: Ptr,
    cp_controller: Ptr,
    shared: Box<Shared>,
    handler: Box<HostRef>,
    frame: Box<HostRef>,
    view: Mutex<Ptr>,
    proc: Mutex<Proc>,
    name: String,
    instrument: bool,
    /// an effect with a sidechain input
    sidechain: bool,
    _lib: Lib,
}

unsafe impl Send for Vst3 {}
unsafe impl Sync for Vst3 {}

/// the DLL inside a .vst3 bundle (a folder), or the .vst3 file itself
fn module_path(path: &Path) -> PathBuf {
    if path.is_dir() {
        let stem = path.file_name().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
        let dir = path.join("Contents").join("x86_64-win");
        let p = dir.join(&stem);
        if p.is_file() {
            return p;
        }
        if let Ok(rd) = std::fs::read_dir(&dir) {
            for e in rd.flatten() {
                if Format_is_vst3(&e.path()) {
                    return e.path();
                }
            }
        }
        return p;
    }
    path.to_path_buf()
}

#[allow(non_snake_case)]
fn Format_is_vst3(p: &Path) -> bool {
    p.is_file() && p.extension().is_some_and(|x| x.eq_ignore_ascii_case("vst3"))
}

const AUDIO: i32 = 0;
const EVENT: i32 = 1;
const INPUT: i32 = 0;
const OUTPUT: i32 = 1;

impl Vst3 {
    pub fn load(path: &Path, sr: f64) -> Result<Vst3, String> {
        let module = module_path(path);
        if !module.is_file() {
            return Err("в папке .vst3 нет 64-битной версии плагина".into());
        }
        let lib = Lib::open(&module)?;
        let factory = module_factory(&lib)?;
        unsafe {
            let f = vt::<FactoryV>(factory);
            let f2 = query(factory, &IID_PLUGIN_FACTORY2);
            let n = (f.count_classes)(factory);
            let mut pick: Option<(Tuid, String, bool)> = None;
            for i in 0..n {
                let mut info: ClassInfo = std::mem::zeroed();
                if (f.get_class_info)(factory, i, &mut info) != OK || cstr(&info.category) != "Audio Module Class" {
                    continue;
                }
                let mut instrument = false;
                if !f2.is_null() {
                    let mut info2: ClassInfo2 = std::mem::zeroed();
                    if (vt::<Factory2V>(f2).get_class_info2)(f2, i, &mut info2) == OK {
                        instrument = cstr(&info2.sub_categories).contains("Instrument");
                    }
                }
                pick = Some((info.cid, cstr(&info.name), instrument));
                break;
            }
            release(f2);
            let Some((cid, name, mut instrument)) = pick else {
                /* the factory stays for the life of the program */
                return Err("в файле нет аудио-плагина".into());
            };
            let mut component: Ptr = std::ptr::null_mut();
            if (f.create_instance)(factory, &cid, &IID_COMPONENT, &mut component) != OK || component.is_null() {
                /* the factory stays for the life of the program */
                return Err("плагин не создался (возможно, не активирован или нет лицензии)".into());
            }
            let cv = vt::<ComponentV>(component);
            if (cv.initialize)(component, host_app()) != OK {
                release(component);
                /* the factory stays for the life of the program */
                return Err("плагин не инициализировался".into());
            }
            let processor = query(component, &IID_AUDIO_PROCESSOR);
            if processor.is_null() {
                (cv.terminate)(component);
                release(component);
                /* the factory stays for the life of the program */
                return Err("у плагина нет аудио-процессора".into());
            }
            // the edit controller: the component itself, or a class of its own
            let mut controller = query(component, &IID_EDIT_CONTROLLER);
            let mut separate = false;
            if controller.is_null() {
                let mut ccid: Tuid = [0; 16];
                if (cv.get_controller_class_id)(component, &mut ccid) == OK && ccid != [0; 16] {
                    let mut c: Ptr = std::ptr::null_mut();
                    if (f.create_instance)(factory, &ccid, &IID_EDIT_CONTROLLER, &mut c) == OK && !c.is_null() {
                        if (vt::<ControllerV>(c).initialize)(c, host_app()) == OK {
                            controller = c;
                            separate = true;
                        } else {
                            release(c);
                        }
                    }
                }
            }
            /* the factory stays for the life of the program */
            let shared = Box::new(Shared { edits: Mutex::new(Vec::with_capacity(256)), dirty: AtomicBool::new(false), resize: AtomicU64::new(0), touched: AtomicU64::new(0) });
            let handler = Box::new(HostRef { vtbl: &HANDLER_V as *const HandlerV as *const c_void, shared: &*shared });
            let frame = Box::new(HostRef { vtbl: &FRAME_V as *const FrameV as *const c_void, shared: &*shared });
            let (mut cp_component, mut cp_controller) = (std::ptr::null_mut(), std::ptr::null_mut());
            if !controller.is_null() {
                let ctl = vt::<ControllerV>(controller);
                (ctl.set_component_handler)(controller, &*handler as *const HostRef as Ptr);
                if separate {
                    cp_component = query(component, &IID_CONNECTION_POINT);
                    cp_controller = query(controller, &IID_CONNECTION_POINT);
                    if !cp_component.is_null() && !cp_controller.is_null() {
                        (vt::<ConnectionV>(cp_component).connect)(cp_component, cp_controller);
                        (vt::<ConnectionV>(cp_controller).connect)(cp_controller, cp_component);
                    }
                }
                // the controller learns the component's starting state
                let s = Stream::new(vec![]);
                if (cv.get_state)(component, s.0) == OK {
                    s.rewind();
                    (ctl.set_component_state)(controller, s.0);
                }
            }
            // busses: stereo main in / out, the first event input on
            let pv = vt::<ProcessorV>(processor);
            let n_in = (cv.get_bus_count)(component, AUDIO, INPUT).max(0) as usize;
            let n_out = (cv.get_bus_count)(component, AUDIO, OUTPUT).max(0) as usize;
            let n_ev = (cv.get_bus_count)(component, EVENT, INPUT).max(0);
            if n_out == 0 {
                instrument = false;
            }
            if n_in == 0 && n_ev > 0 {
                instrument = true;
            }
            let mut in_arr: Vec<u64> = (0..n_in).map(|i| {
                let mut a = 0u64;
                (pv.get_bus_arrangement)(processor, INPUT, i as i32, &mut a);
                a
            }).collect();
            let mut out_arr: Vec<u64> = (0..n_out).map(|i| {
                let mut a = 0u64;
                (pv.get_bus_arrangement)(processor, OUTPUT, i as i32, &mut a);
                a
            }).collect();
            if let Some(a) = in_arr.first_mut() {
                *a = 3;
            }
            // an effect's first aux input is its sidechain: stereo, turned on
            let sc_bus = if instrument { None } else {
                (1..n_in).find(|&i| {
                    let mut info: BusInfo = std::mem::zeroed();
                    (cv.get_bus_info)(component, AUDIO, INPUT, i as i32, &mut info) == OK && info.bus_type == 1
                })
            };
            if let Some(i) = sc_bus {
                in_arr[i] = 3;
            }
            if let Some(a) = out_arr.first_mut() {
                *a = 3;
            }
            (pv.set_bus_arrangements)(processor, in_arr.as_mut_ptr(), n_in as i32, out_arr.as_mut_ptr(), n_out as i32);
            let bus_channels = |dir: i32, n: usize| -> Vec<i32> {
                (0..n).map(|i| {
                    let mut info: BusInfo = std::mem::zeroed();
                    if (cv.get_bus_info)(component, AUDIO, dir, i as i32, &mut info) == OK {
                        info.channel_count.clamp(0, 32)
                    } else {
                        2
                    }
                }).collect()
            };
            let in_bus = bus_channels(INPUT, n_in);
            let out_bus = bus_channels(OUTPUT, n_out);
            if n_in > 0 {
                (cv.activate_bus)(component, AUDIO, INPUT, 0, 1);
            }
            if let Some(i) = sc_bus {
                (cv.activate_bus)(component, AUDIO, INPUT, i as i32, 1);
            }
            if n_out > 0 {
                (cv.activate_bus)(component, AUDIO, OUTPUT, 0, 1);
            }
            if n_ev > 0 {
                (cv.activate_bus)(component, EVENT, INPUT, 0, 1);
            }
            let mut setup = ProcessSetup { process_mode: 0, symbolic_sample_size: 0, max_samples_per_block: MAX_BLOCK as i32, sample_rate: sr };
            (pv.setup_processing)(processor, &mut setup);
            (cv.set_active)(component, 1);
            let total_in: usize = in_bus.iter().map(|&c| c as usize).sum();
            let total_out: usize = out_bus.iter().map(|&c| c as usize).sum();
            let proc = Proc {
                ins: vec![vec![0.0; MAX_BLOCK]; total_in],
                outs: vec![vec![0.0; MAX_BLOCK]; total_out.max(2)],
                in_bus,
                out_bus,
                sc_bus,
                events: Box::new(Obj { vtbl: &EVENT_LIST_V, refs: AtomicU32::new(1), data: Events { list: Vec::with_capacity(1024) } }),
                out_events: Box::new(Obj { vtbl: &EVENT_LIST_V, refs: AtomicU32::new(1), data: Events { list: Vec::with_capacity(1024) } }),
                changes: Box::new(Obj { vtbl: &CHANGES_V, refs: AtomicU32::new(1), data: Changes { queues: (0..MAX_PARAM_CHANGES).map(|_| Queue { vtbl: &QUEUE_V, id: 0, value: 0.0 }).collect(), count: 0 } }),
                out_changes: Box::new(Obj { vtbl: &CHANGES_V, refs: AtomicU32::new(1), data: Changes { queues: vec![], count: 0 } }),
                ctx: Box::default(),
                samples: 0,
                processing: false,
            };
            Ok(Vst3 {
                component,
                processor,
                controller,
                separate,
                cp_component,
                cp_controller,
                shared,
                handler,
                frame,
                view: Mutex::new(std::ptr::null_mut()),
                sidechain: proc.sc_bus.is_some(),
                proc: Mutex::new(proc),
                name: if name.is_empty() { path.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default() } else { name },
                instrument,
                _lib: lib,
            })
        }
    }
}

impl Host for Vst3 {
    fn last_touched(&self) -> Option<u32> {
        match self.shared.touched.load(Ordering::Relaxed) { 0 => None, id => Some((id - 1) as u32) }
    }

    fn param_title(&self, id: u32) -> String {
        if self.controller.is_null() { return format!("Параметр {id}"); }
        unsafe {
            let ctl = vt::<ControllerV>(self.controller);
            let count = (ctl.get_parameter_count)(self.controller).max(0);
            for i in 0..count {
                let mut info: ParameterInfo = std::mem::zeroed();
                if (ctl.get_parameter_info)(self.controller, i, &mut info as *mut ParameterInfo as Ptr) == OK && info.id == id {
                    let n = info.title.iter().position(|&c| c == 0).unwrap_or(128);
                    let title = String::from_utf16_lossy(&info.title[..n]);
                    if !title.trim().is_empty() { return title.trim().to_owned(); }
                }
            }
        }
        format!("Параметр {id}")
    }

    fn param_value(&self, id: u32) -> f64 {
        if self.controller.is_null() { return 0.5; }
        unsafe { (vt::<ControllerV>(self.controller).get_param_normalized)(self.controller, id) }
    }

    /// audio thread: the automation's value goes to the processor with the next block, like an edit from the editor
    fn automate(&self, id: u32, value: f64) {
        if let Ok(mut e) = self.shared.edits.try_lock() {
            let n = e.len();
            if let Some(x) = e[n.saturating_sub(8)..].iter_mut().find(|x| x.0 == id) {
                x.1 = value;
            } else if n < e.capacity() {
                e.push((id, value));
            }
        }
    }

    fn has_sidechain(&self) -> bool {
        self.sidechain
    }

    fn process(&self, inputs: [&[f32]; 2], outputs: [&mut [f32]; 2], events: &[MidiEv], t: &Transport) -> bool {
        self.process_key(inputs, [&[], &[]], outputs, events, t)
    }

    fn process_key(&self, inputs: [&[f32]; 2], key: [&[f32]; 2], outputs: [&mut [f32]; 2], events: &[MidiEv], t: &Transport) -> bool {
        let n = outputs[0].len().min(MAX_BLOCK);
        let Ok(mut p) = self.proc.lock() else { return false };
        let p = &mut *p;
        let pv = unsafe { vt::<ProcessorV>(self.processor) };
        if !p.processing {
            unsafe { (pv.set_processing)(self.processor, 1) };
            p.processing = true;
        }
        // notes
        let list = &mut p.events.data.list;
        list.clear();
        for e in events {
            let kind = e.status & 0xF0;
            let ch = (e.status & 0x0F) as i16;
            let mut ev = Event { bus_index: 0, sample_offset: e.frame as i32, ppq_position: 0.0, flags: 1, kind: 0, pad: 0, data: [0; 24] };
            if kind == 0x90 && e.d2 > 0 {
                ev.kind = 0;
                ev.data[0..2].copy_from_slice(&ch.to_le_bytes());
                ev.data[2..4].copy_from_slice(&(e.d1 as i16).to_le_bytes());
                ev.data[4..8].copy_from_slice(&0f32.to_le_bytes());
                ev.data[8..12].copy_from_slice(&(e.d2 as f32 / 127.0).to_le_bytes());
                ev.data[12..16].copy_from_slice(&0i32.to_le_bytes());
                ev.data[16..20].copy_from_slice(&(-1i32).to_le_bytes());
            } else if kind == 0x80 || kind == 0x90 {
                ev.kind = 1;
                ev.data[0..2].copy_from_slice(&ch.to_le_bytes());
                ev.data[2..4].copy_from_slice(&(e.d1 as i16).to_le_bytes());
                ev.data[4..8].copy_from_slice(&0f32.to_le_bytes());
                ev.data[8..12].copy_from_slice(&(-1i32).to_le_bytes());
                ev.data[12..16].copy_from_slice(&0f32.to_le_bytes());
            } else {
                continue;
            }
            if list.len() < list.capacity() {
                list.push(ev);
            }
        }
        p.out_events.data.list.clear();
        // knob moves from the editor
        let ch = &mut p.changes.data;
        ch.count = 0;
        // a preset sends every parameter at once: what does not fit this block goes in the next ones, none is lost
        if let Ok(mut edits) = self.shared.edits.try_lock() {
            let take = edits.len().min(MAX_PARAM_CHANGES);
            for (id, v) in edits.drain(..take) {
                ch.queues[ch.count].id = id;
                ch.queues[ch.count].value = v;
                ch.count += 1;
            }
        }
        // time
        let c = &mut *p.ctx;
        c.state = (1 << 9) | (1 << 10) | (1 << 11) | (1 << 13) | if t.playing { 2 } else { 0 };
        c.sample_rate = t.sr;
        c.tempo = t.tempo;
        c.project_time_music = t.beats;
        c.bar_position_music = (t.beats / 4.0).floor() * 4.0;
        c.project_time_samples = (t.beats * 60.0 / t.tempo.max(1.0) * t.sr) as i64;
        c.continous_time_samples = p.samples;
        c.time_sig_numerator = 4;
        c.time_sig_denominator = 4;
        p.samples += n as i64;
        // audio
        // main input: the sound; the sidechain bus: the key (silent without one); other busses silent
        let mut k = 0;
        for bus in 0..p.in_bus.len() {
            let c = p.in_bus[bus];
            for chn in 0..c as usize {
                let src: &[f32] = if bus == 0 { inputs[chn.min(1)] } else if Some(bus) == p.sc_bus { key[chn.min(1)] } else { &[] };
                if src.len() >= n {
                    p.ins[k][..n].copy_from_slice(&src[..n]);
                } else {
                    p.ins[k][..n].fill(0.0);
                }
                k += 1;
            }
        }
        for b in p.outs.iter_mut() {
            b[..n].fill(0.0);
        }
        let mut in_ptrs = [std::ptr::null_mut::<f32>(); 128];
        let mut out_ptrs = [std::ptr::null_mut::<f32>(); 128];
        for (i, b) in p.ins.iter_mut().take(128).enumerate() {
            in_ptrs[i] = b.as_mut_ptr();
        }
        for (i, b) in p.outs.iter_mut().take(128).enumerate() {
            out_ptrs[i] = b.as_mut_ptr();
        }
        let mut in_bufs: [AudioBusBuffers; 16] = unsafe { std::mem::zeroed() };
        let mut out_bufs: [AudioBusBuffers; 16] = unsafe { std::mem::zeroed() };
        let mut off = 0;
        let n_in = p.in_bus.len().min(16);
        for i in 0..n_in {
            let c = p.in_bus[i];
            in_bufs[i] = AudioBusBuffers { num_channels: c, silence_flags: 0, buffers: unsafe { in_ptrs.as_mut_ptr().add(off.min(127)) } };
            off += c as usize;
        }
        let mut off = 0;
        let n_out = p.out_bus.len().min(16);
        for i in 0..n_out {
            let c = p.out_bus[i];
            out_bufs[i] = AudioBusBuffers { num_channels: c, silence_flags: 0, buffers: unsafe { out_ptrs.as_mut_ptr().add(off.min(127)) } };
            off += c as usize;
        }
        let mut data = ProcessData {
            process_mode: 0,
            symbolic_sample_size: 0,
            num_samples: n as i32,
            num_inputs: n_in as i32,
            num_outputs: n_out as i32,
            inputs: in_bufs.as_mut_ptr(),
            outputs: out_bufs.as_mut_ptr(),
            input_parameter_changes: &mut *p.changes as *mut _ as Ptr,
            output_parameter_changes: &mut *p.out_changes as *mut _ as Ptr,
            input_events: &mut *p.events as *mut _ as Ptr,
            output_events: &mut *p.out_events as *mut _ as Ptr,
            process_context: &mut *p.ctx,
        };
        let r = unsafe { (pv.process)(self.processor, &mut data) };
        if r != OK {
            return false;
        }
        let [ol, or] = outputs;
        ol[..n].copy_from_slice(&p.outs[0][..n]);
        let right = if p.out_bus.first().copied().unwrap_or(2) >= 2 { 1 } else { 0 };
        or[..n].copy_from_slice(&p.outs[right][..n]);
        true
    }

    fn has_editor(&self) -> bool {
        !self.controller.is_null()
    }

    fn set_sample_rate(&self, sr: f64) -> bool {
        let Ok(mut p) = self.proc.lock() else { return false };
        unsafe {
            let pv = vt::<ProcessorV>(self.processor);
            let cv = vt::<ComponentV>(self.component);
            if p.processing {
                (pv.set_processing)(self.processor, 0);
                p.processing = false;
            }
            (cv.set_active)(self.component, 0);
            let mut setup = ProcessSetup { process_mode: 0, symbolic_sample_size: 0, max_samples_per_block: MAX_BLOCK as i32, sample_rate: sr };
            let ok = (pv.setup_processing)(self.processor, &mut setup) == OK;
            (cv.set_active)(self.component, 1);
            ok
        }
    }

    fn open_editor(&self, parent: isize) -> Option<(i32, i32)> {
        if self.controller.is_null() {
            return None;
        }
        unsafe {
            let view = (vt::<ControllerV>(self.controller).create_view)(self.controller, c"editor".as_ptr());
            if view.is_null() {
                return None;
            }
            let v = vt::<ViewV>(view);
            if (v.is_platform_type_supported)(view, c"HWND".as_ptr()) != OK {
                release(view);
                return None;
            }
            (v.set_frame)(view, &*self.frame as *const HostRef as Ptr);
            if (v.attached)(view, parent as Ptr, c"HWND".as_ptr()) != OK {
                (v.set_frame)(view, std::ptr::null_mut());
                release(view);
                return None;
            }
            let mut r = ViewRect::default();
            (v.get_size)(view, &mut r);
            let (w, h) = (r.right - r.left, r.bottom - r.top);
            *self.view.lock().unwrap() = view;
            self.shared.resize.store(0, Ordering::Relaxed);
            Some(if w > 0 && h > 0 { (w, h) } else { (640, 400) })
        }
    }

    fn close_editor(&self) {
        let view = std::mem::replace(&mut *self.view.lock().unwrap(), std::ptr::null_mut());
        if view.is_null() {
            return;
        }
        unsafe {
            let v = vt::<ViewV>(view);
            (v.removed)(view);
            (v.set_frame)(view, std::ptr::null_mut());
            release(view);
        }
    }

    fn take_resize(&self) -> Option<(i32, i32)> {
        let v = self.shared.resize.swap(0, Ordering::Relaxed);
        (v != 0).then(|| ((v >> 32) as i32, v as u32 as i32))
    }

    fn save_state(&self) -> Vec<u8> {
        unsafe {
            let a = Stream::new(vec![]);
            if (vt::<ComponentV>(self.component).get_state)(self.component, a.0) != OK {
                return vec![];
            }
            let a = a.take();
            let mut b = vec![];
            if self.separate && !self.controller.is_null() {
                let s = Stream::new(vec![]);
                if (vt::<ControllerV>(self.controller).get_state)(self.controller, s.0) == OK {
                    b = s.take();
                }
            }
            let mut out = b"VNV3".to_vec();
            out.extend_from_slice(&(a.len() as u32).to_le_bytes());
            out.extend_from_slice(&a);
            out.extend_from_slice(&b);
            out
        }
    }

    fn load_state(&self, data: &[u8]) {
        if data.len() < 8 || &data[..4] != b"VNV3" {
            return;
        }
        let n = u32::from_le_bytes([data[4], data[5], data[6], data[7]]) as usize;
        if 8 + n > data.len() {
            return;
        }
        let (a, b) = (&data[8..8 + n], &data[8 + n..]);
        unsafe {
            let s = Stream::new(a.to_vec());
            (vt::<ComponentV>(self.component).set_state)(self.component, s.0);
            if !self.controller.is_null() {
                let ctl = vt::<ControllerV>(self.controller);
                s.rewind();
                (ctl.set_component_state)(self.controller, s.0);
                if self.separate && !b.is_empty() {
                    let s2 = Stream::new(b.to_vec());
                    (ctl.set_state)(self.controller, s2.0);
                }
            }
        }
    }

    fn take_dirty(&self) -> bool {
        self.shared.dirty.swap(false, Ordering::Relaxed)
    }

    fn is_instrument(&self) -> bool {
        self.instrument
    }

    fn name(&self) -> String {
        self.name.clone()
    }
}

impl Drop for Vst3 {
    fn drop(&mut self) {
        self.close_editor();
        unsafe {
            if let Ok(p) = self.proc.lock() {
                if p.processing {
                    (vt::<ProcessorV>(self.processor).set_processing)(self.processor, 0);
                }
            }
            (vt::<ComponentV>(self.component).set_active)(self.component, 0);
            if !self.cp_component.is_null() && !self.cp_controller.is_null() {
                (vt::<ConnectionV>(self.cp_component).disconnect)(self.cp_component, self.cp_controller);
                (vt::<ConnectionV>(self.cp_controller).disconnect)(self.cp_controller, self.cp_component);
            }
            release(self.cp_component);
            release(self.cp_controller);
            if !self.controller.is_null() {
                (vt::<ControllerV>(self.controller).set_component_handler)(self.controller, std::ptr::null_mut());
                if self.separate {
                    (vt::<ControllerV>(self.controller).terminate)(self.controller);
                }
                release(self.controller);
            }
            release(self.processor);
            (vt::<ComponentV>(self.component).terminate)(self.component);
            release(self.component);
        }
        let _ = (&self.handler, &self.frame);
    }
}

/// The plugin factory of a VST3 DLL: `InitDll` once and one factory per DLL for as long as the program runs. Calling
/// `InitDll` again for every new instance, or letting the factory go, resets some plugins' inner state under the
/// instances that still play (Xpand!2 crashed that way).
fn module_factory(lib: &Lib) -> Result<Ptr, String> {
    static FACTORIES: std::sync::Mutex<Vec<(usize, usize)>> = std::sync::Mutex::new(Vec::new());
    let key = lib.handle() as usize;
    let mut list = FACTORIES.lock().map_err(|_| "список плагинов недоступен".to_string())?;
    if let Some((_, f)) = list.iter().find(|(k, _)| *k == key) {
        return Ok(*f as Ptr);
    }
    unsafe {
        if let Some(init) = lib.sym("InitDll") {
            let init: unsafe extern "system" fn() -> bool = std::mem::transmute(init);
            init();
        }
    }
    let get = lib.sym("GetPluginFactory").ok_or("это не VST3-плагин (нет GetPluginFactory)")?;
    let get: unsafe extern "system" fn() -> Ptr = unsafe { std::mem::transmute(get) };
    let factory = unsafe { get() };
    if factory.is_null() {
        return Err("плагин не отдал фабрику (возможно, не активирован)".into());
    }
    list.push((key, factory as usize));
    Ok(factory)
}
