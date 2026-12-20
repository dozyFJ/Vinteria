//! VST3 hosting (effects): finds `.vst3` plugins, loads one into an insert slot and runs it block by block.
//! The mixer works sample by sample, so `Vst3Fx` collects `BLOCK` samples, hands them to the plugin and plays
//! the result one block later (about 3 ms of latency). Parameters are the plugin's first `MAX_P` writable ones.
#![allow(non_snake_case, non_upper_case_globals, clippy::missing_safety_doc)]

use crate::fx_ext::{Params, Stereo};
use std::cell::Cell;
use std::ffi::c_void;
use std::path::{Path, PathBuf};
use vst3::{Class, ComPtr, ComWrapper, Interface, Steinberg::Vst::*, Steinberg::*};

pub const BLOCK: usize = 128;
pub const MAX_P: usize = 12;

/// One plugin found on disk.
#[derive(Clone, Debug, PartialEq)]
pub struct Found {
    pub name: String,
    pub path: PathBuf,
}

const DIRS_FILE: &str = "vst3_dirs.txt";

/// Folders the user added in the settings (one per line in `vst3_dirs.txt`).
pub fn extra_dirs() -> Vec<String> {
    std::fs::read_to_string(DIRS_FILE).map(|t| t.lines().map(|l| l.trim().to_owned()).filter(|l| !l.is_empty()).collect()).unwrap_or_default()
}

pub fn set_extra_dirs(dirs: &[String]) {
    let _ = std::fs::write(DIRS_FILE, dirs.join("\n"));
    rescan();
    crate::vst2::rescan();
}

/// The standard places where VST3 plugins live (Windows), then the folders the user added.
fn search_dirs() -> Vec<PathBuf> {
    let mut dirs = vec![PathBuf::from(r"C:\Program Files\Common Files\VST3")];
    if let Ok(local) = std::env::var("LOCALAPPDATA") { dirs.push(PathBuf::from(local).join(r"Programs\Common\VST3")); }
    if let Ok(extra) = std::env::var("VST3_PATH") { dirs.extend(extra.split(';').filter(|s| !s.is_empty()).map(PathBuf::from)); }
    dirs.extend(extra_dirs().into_iter().map(PathBuf::from));
    dirs
}

/// The binary inside a `.vst3` (a single file, or a bundle folder with `Contents/x86_64-win/<name>.vst3`).
fn binary_of(entry: &Path) -> Option<PathBuf> {
    if entry.is_file() { return Some(entry.to_path_buf()); }
    let inner = entry.join("Contents").join("x86_64-win").join(entry.file_name()?);
    inner.is_file().then_some(inner)
}

fn collect(dir: &Path, depth: u32, out: &mut Vec<Found>) {
    let Ok(read) = std::fs::read_dir(dir) else { return };
    for entry in read.flatten() {
        let path = entry.path();
        let is_plugin = path.extension().is_some_and(|e| e.eq_ignore_ascii_case("vst3"));
        if is_plugin {
            if let Some(binary) = binary_of(&path) {
                let name = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
                out.push(Found { name, path: binary });
            }
        } else if depth > 0 && path.is_dir() {
            collect(&path, depth - 1, out);
        }
    }
}

/// All VST3 plugins found in the standard folders, sorted by name.
pub fn scan() -> Vec<Found> {
    let mut out = Vec::new();
    for dir in search_dirs() { collect(&dir, 2, &mut out); }
    out.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
    out.dedup_by(|a, b| a.path == b.path);
    out
}

type Listed = &'static [(PathBuf, &'static str)];
static LIST: std::sync::Mutex<Option<Listed>> = std::sync::Mutex::new(None);

fn build() -> Listed {
    let list: Vec<(PathBuf, &'static str)> = scan().into_iter().map(|f| (f.path, &*Box::leak(f.name.into_boxed_str()))).collect();
    Box::leak(list.into_boxed_slice())
}

/// The scan walks the disk, so it is kept until `rescan()`; names live for the whole program.
pub fn cached() -> Listed {
    let mut list = LIST.lock().unwrap();
    *list.get_or_insert_with(build)
}

/// Look at the folders again (after the user added or removed one).
pub fn rescan() {
    *LIST.lock().unwrap() = Some(build());
}

// ------------------------------------------------------------------ host side objects

struct HostApp;
impl Class for HostApp { type Interfaces = (IHostApplication,); }
impl IHostApplicationTrait for HostApp {
    unsafe fn getName(&self, name: *mut String128) -> tresult {
        let text = "Winteria DAW";
        let name = &mut *name;
        for (i, c) in text.encode_utf16().enumerate() { name[i] = c as TChar; }
        name[text.len()] = 0;
        kResultOk
    }
    unsafe fn createInstance(&self, _cid: *mut TUID, _iid: *mut TUID, _obj: *mut *mut c_void) -> tresult { kNoInterface }
}

/// The plugin tells us about edits; the sample-by-sample mixer has nothing to do with them yet.
struct Handler;
impl Class for Handler { type Interfaces = (IComponentHandler,); }
impl IComponentHandlerTrait for Handler {
    unsafe fn beginEdit(&self, _id: ParamID) -> tresult { kResultOk }
    unsafe fn performEdit(&self, _id: ParamID, _value: ParamValue) -> tresult { kResultOk }
    unsafe fn endEdit(&self, _id: ParamID) -> tresult { kResultOk }
    unsafe fn restartComponent(&self, _flags: int32) -> tresult { kResultOk }
}

/// One parameter's change for the next block.
struct Queue { id: Cell<ParamID>, value: Cell<f64> }
impl Class for Queue { type Interfaces = (IParamValueQueue,); }
impl IParamValueQueueTrait for Queue {
    unsafe fn getParameterId(&self) -> ParamID { self.id.get() }
    unsafe fn getPointCount(&self) -> int32 { 1 }
    unsafe fn getPoint(&self, index: int32, offset: *mut int32, value: *mut ParamValue) -> tresult {
        if index != 0 { return kInvalidArgument; }
        *offset = 0;
        *value = self.value.get();
        kResultOk
    }
    unsafe fn addPoint(&self, _offset: int32, value: ParamValue, index: *mut int32) -> tresult {
        self.value.set(value);
        *index = 0;
        kResultOk
    }
}

/// The list of changes handed to `process`.
struct Changes { queues: Vec<ComWrapper<Queue>>, count: Cell<usize> }
impl Class for Changes { type Interfaces = (IParameterChanges,); }
impl IParameterChangesTrait for Changes {
    unsafe fn getParameterCount(&self) -> int32 { self.count.get() as int32 }
    unsafe fn getParameterData(&self, index: int32) -> *mut IParamValueQueue {
        match self.queues.get(index as usize).filter(|_| (index as usize) < self.count.get()) {
            Some(queue) => queue.as_com_ref::<IParamValueQueue>().map_or(std::ptr::null_mut(), |r| r.as_ptr()),
            None => std::ptr::null_mut(),
        }
    }
    unsafe fn addParameterData(&self, _id: *const ParamID, _index: *mut int32) -> *mut IParamValueQueue { std::ptr::null_mut() }
}

// ------------------------------------------------------------------ the loaded plugin

struct Loaded {
    // the COM objects must go before the library that holds their code
    processor: ComPtr<IAudioProcessor>,
    component: ComPtr<IComponent>,
    controller: Option<ComPtr<IEditController>>,
    controller_separate: bool,
    param_ids: Vec<ParamID>,
    param_defaults: Vec<f64>,
    changes: ComWrapper<Changes>,
    _host: ComWrapper<HostApp>,
    _handler: ComWrapper<Handler>,
    exit: Option<unsafe extern "system" fn() -> bool>,
    _lib: libloading::Library,
}

pub struct Vst3Fx {
    plugin: Option<Loaded>,
    in_l: Vec<f32>,
    in_r: Vec<f32>,
    out_l: Vec<f32>,
    out_r: Vec<f32>,
    pos: usize,
    last: [f32; MAX_P],
    primed: bool,
    pub error: Option<String>,
    /// how late the sound comes out: the block this adapter gathers plus the plugin's own look-ahead (for PDC)
    latency: u32,
}

unsafe impl Send for Vst3Fx {}

fn class_id_of(factory: &ComPtr<IPluginFactory>, want_category: &str) -> Option<TUID> {
    unsafe {
        for i in 0..factory.countClasses() {
            let mut info: PClassInfo = std::mem::zeroed();
            if factory.getClassInfo(i, &mut info) != kResultOk { continue; }
            let category: String = info.category.iter().take_while(|&&c| c != 0).map(|&c| c as u8 as char).collect();
            if category == want_category { return Some(info.cid); }
        }
    }
    None
}

unsafe fn load(path: &Path, sr: f32) -> Result<Loaded, String> {
    let lib = libloading::Library::new(path).map_err(|e| format!("не открылся файл плагина: {e}"))?;
    if let Ok(init) = lib.get::<unsafe extern "system" fn() -> bool>(b"InitDll\0") { init(); }
    let exit = lib.get::<unsafe extern "system" fn() -> bool>(b"ExitDll\0").ok().map(|f| *f);
    let get_factory: libloading::Symbol<unsafe extern "system" fn() -> *mut IPluginFactory> =
        lib.get(b"GetPluginFactory\0").map_err(|_| "в файле нет GetPluginFactory, это не VST3".to_owned())?;
    let factory = ComPtr::from_raw(get_factory()).ok_or("плагин не дал фабрику")?;
    let cid = class_id_of(&factory, "Audio Module Class").ok_or("в плагине нет аудио-модуля")?;

    let host = ComWrapper::new(HostApp);
    let host_unknown = host.as_com_ref::<FUnknown>().ok_or("host")?.as_ptr();

    let mut raw: *mut c_void = std::ptr::null_mut();
    if factory.createInstance(cid.as_ptr(), IComponent::IID.as_ptr() as *const _, &mut raw) != kResultOk || raw.is_null() {
        return Err("плагин не создался".into());
    }
    let component: ComPtr<IComponent> = ComPtr::from_raw(raw as *mut IComponent).ok_or("component")?;
    if component.initialize(host_unknown) != kResultOk { return Err("плагин не инициализировался".into()); }
    let processor = component.cast::<IAudioProcessor>().ok_or("у плагина нет обработки звука")?;

    // the edit controller is either the same object or a separate class
    let mut controller: Option<ComPtr<IEditController>> = component.cast::<IEditController>();
    let mut separate = false;
    if controller.is_none() {
        let mut ctrl_id: TUID = [0; 16];
        if component.getControllerClassId(&mut ctrl_id) == kResultOk {
            let mut raw: *mut c_void = std::ptr::null_mut();
            if factory.createInstance(ctrl_id.as_ptr(), IEditController::IID.as_ptr() as *const _, &mut raw) == kResultOk && !raw.is_null() {
                if let Some(ctrl) = ComPtr::from_raw(raw as *mut IEditController) {
                    ctrl.initialize(host_unknown);
                    separate = true;
                    controller = Some(ctrl);
                }
            }
        }
    }
    let handler = ComWrapper::new(Handler);
    if let Some(ctrl) = &controller {
        if let Some(h) = handler.as_com_ref::<IComponentHandler>() { ctrl.setComponentHandler(h.as_ptr()); }
        if separate {
            if let (Some(a), Some(b)) = (component.cast::<IConnectionPoint>(), ctrl.cast::<IConnectionPoint>()) {
                a.connect(b.as_ptr());
                b.connect(a.as_ptr());
            }
        }
    }

    // stereo in, stereo out; the first (main) buses only
    let mut arrangement: SpeakerArrangement = SpeakerArr::kStereo;
    processor.setBusArrangements(&mut arrangement, 1, &mut arrangement, 1);
    component.activateBus(MediaTypes_::kAudio as MediaType, BusDirections_::kInput as BusDirection, 0, 1);
    component.activateBus(MediaTypes_::kAudio as MediaType, BusDirections_::kOutput as BusDirection, 0, 1);
    let mut setup = ProcessSetup {
        processMode: ProcessModes_::kRealtime as int32,
        symbolicSampleSize: SymbolicSampleSizes_::kSample32 as int32,
        maxSamplesPerBlock: BLOCK as int32,
        sampleRate: sr as f64,
    };
    if processor.setupProcessing(&mut setup) != kResultOk { return Err("плагин не принял частоту дискретизации".into()); }
    component.setActive(1);
    processor.setProcessing(1);

    let mut param_ids = Vec::new();
    let mut param_defaults = Vec::new();
    if let Some(ctrl) = &controller {
        for i in 0..ctrl.getParameterCount() {
            let mut info: ParameterInfo = std::mem::zeroed();
            if ctrl.getParameterInfo(i, &mut info) != kResultOk { continue; }
            let writable = info.flags & ParameterInfo_::ParameterFlags_::kCanAutomate as int32 != 0
                && info.flags & ParameterInfo_::ParameterFlags_::kIsReadOnly as int32 == 0;
            if writable && param_ids.len() < MAX_P {
                param_ids.push(info.id);
                param_defaults.push(info.defaultNormalizedValue);
            }
        }
    }
    let queues = (0..MAX_P).map(|_| ComWrapper::new(Queue { id: Cell::new(0), value: Cell::new(0.0) })).collect();
    Ok(Loaded {
        processor, component, controller, controller_separate: separate, param_ids, param_defaults,
        changes: ComWrapper::new(Changes { queues, count: Cell::new(0) }),
        _host: host, _handler: handler, exit, _lib: lib,
    })
}

impl Drop for Loaded {
    fn drop(&mut self) {
        unsafe {
            self.processor.setProcessing(0);
            self.component.setActive(0);
            if let Some(ctrl) = &self.controller { if self.controller_separate { ctrl.terminate(); } }
            self.component.terminate();
            if let Some(exit) = self.exit { exit(); }
        }
    }
}

impl Vst3Fx {
    pub fn load(path: &Path, sr: f32) -> Vst3Fx {
        let (plugin, error) = match unsafe { load(path, sr) } {
            Ok(p) => (Some(p), None),
            Err(e) => (None, Some(e)),
        };
        // the knobs start at the plugin's own defaults, so loading changes nothing until one is moved
        let mut last = [0.5f32; MAX_P];
        if let Some(p) = &plugin { for (i, d) in p.param_defaults.iter().enumerate() { last[i] = *d as f32; } }
        let latency = plugin.as_ref().map_or(0, |p| BLOCK as u32 + unsafe { p.processor.getLatencySamples() }.min(48_000));
        Vst3Fx { plugin, in_l: vec![0.0; BLOCK], in_r: vec![0.0; BLOCK], out_l: vec![0.0; BLOCK], out_r: vec![0.0; BLOCK],
            pos: 0, last, primed: false, error, latency }
    }

    pub fn param_defaults(&self) -> Vec<f64> { self.plugin.as_ref().map_or(vec![], |p| p.param_defaults.clone()) }

    fn process_block(&mut self, a: &Params) {
        let Some(p) = &self.plugin else { return };
        unsafe {
            // the knobs the user turned become parameter changes for this block
            let mut n = 0;
            if !self.primed {
                self.last = *a;
                self.primed = true;
            }
            for (i, &id) in p.param_ids.iter().enumerate() {
                if (a[i] - self.last[i]).abs() > 1e-6 {
                    self.last[i] = a[i];
                    let q = &p.changes.queues[n];
                    q.id.set(id);
                    q.value.set(a[i].clamp(0.0, 1.0) as f64);
                    n += 1;
                }
            }
            p.changes.count.set(n);

            let mut in_ptrs = [self.in_l.as_mut_ptr(), self.in_r.as_mut_ptr()];
            let mut out_ptrs = [self.out_l.as_mut_ptr(), self.out_r.as_mut_ptr()];
            let mut input = AudioBusBuffers { numChannels: 2, silenceFlags: 0, __field0: AudioBusBuffers__type0 { channelBuffers32: in_ptrs.as_mut_ptr() } };
            let mut output = AudioBusBuffers { numChannels: 2, silenceFlags: 0, __field0: AudioBusBuffers__type0 { channelBuffers32: out_ptrs.as_mut_ptr() } };
            let changes_ptr = p.changes.as_com_ref::<IParameterChanges>().map_or(std::ptr::null_mut(), |r| r.as_ptr());
            let mut data = ProcessData {
                processMode: ProcessModes_::kRealtime as int32,
                symbolicSampleSize: SymbolicSampleSizes_::kSample32 as int32,
                numSamples: BLOCK as int32,
                numInputs: 1,
                numOutputs: 1,
                inputs: &mut input,
                outputs: &mut output,
                inputParameterChanges: changes_ptr,
                outputParameterChanges: std::ptr::null_mut(),
                inputEvents: std::ptr::null_mut(),
                outputEvents: std::ptr::null_mut(),
                processContext: std::ptr::null_mut(),
            };
            if p.processor.process(&mut data) != kResultOk {
                self.out_l.copy_from_slice(&self.in_l);
                self.out_r.copy_from_slice(&self.in_r);
            }
        }
    }
}

impl Stereo for Vst3Fx {
    fn latency(&self) -> u32 { self.latency }
    fn run(&mut self, l: f32, r: f32, a: &Params, _sr: f32, _bpm: f32) -> (f32, f32) {
        if self.plugin.is_none() { return (l, r); }
        let out = (self.out_l[self.pos], self.out_r[self.pos]);
        self.in_l[self.pos] = l;
        self.in_r[self.pos] = r;
        self.pos += 1;
        if self.pos == BLOCK {
            self.pos = 0;
            self.process_block(a);
        }
        // a plugin that returns garbage must not blow up the mix
        if out.0.is_finite() && out.1.is_finite() { out } else { (0.0, 0.0) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_plugin_passes_audio_through() {
        let mut fx = Vst3Fx::load(Path::new("/no/such/plugin.vst3"), 48000.0);
        assert!(fx.error.is_some());
        assert_eq!(fx.run(0.25, -0.5, &[0.0; 12], 48000.0, 120.0), (0.25, -0.5));
    }

    #[test]
    fn scan_never_panics() {
        let _ = scan();
    }
}
