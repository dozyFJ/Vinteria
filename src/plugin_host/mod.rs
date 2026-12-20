//! Third-party plugins: VST3, VST2 and CLAP instruments and effects (Windows, 64-bit).
//!
//! A plugin is created on the UI thread (`ui_sync`), which also owns its editor window. The audio thread finds the
//! running plugins in a lock-free list and plays them in blocks (`EnginePlugs`): a MIDI track with a plugin sends its
//! notes there instead of to the built-in synths, master effect plugins process the finished mix.
//! The plugin's settings are kept in the project (`PluginRef::state`), so they come back with the song.
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

#[cfg(windows)]
mod clap;
#[cfg(windows)]
mod vst2;
#[cfg(windows)]
mod vst3;
#[cfg(windows)]
pub mod win;
#[cfg(windows)]
pub mod sandbox;
pub(crate) mod pool;
pub mod rack_ui;

/// the biggest block the engine asks a plugin for
pub const MAX_BLOCK: usize = 4096;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum Format {
    Vst3,
    Vst2,
    Clap,
}

impl Format {
    pub fn label(self) -> &'static str {
        match self {
            Format::Vst3 => "VST3",
            Format::Vst2 => "VST2",
            Format::Clap => "CLAP",
        }
    }

    pub fn of_path(p: &Path) -> Option<Format> {
        let ext = p.extension()?.to_string_lossy().to_lowercase();
        match ext.as_str() {
            "vst3" => Some(Format::Vst3),
            "dll" => Some(Format::Vst2),
            "clap" => Some(Format::Clap),
            _ => None,
        }
    }
}

/// A plugin as the project stores it: where it is, what it is, and its settings.
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub struct PluginRef {
    pub id: u64,
    pub path: String,
    pub format: Format,
    pub name: String,
    #[serde(default)]
    pub instrument: bool,
    /// the plugin's own state (its preset), base64
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub state: String,
    #[serde(default = "yes")]
    pub on: bool,
    /// dry/wet of an effect plugin (1 = all wet, as plugins play by default)
    #[serde(default = "full", skip_serializing_if = "is_full")]
    pub mix: f32,
    /// plays in a process of its own: a crash takes down only that process
    #[serde(default, skip_serializing_if = "is_false")]
    pub sandbox: bool,
}

fn yes() -> bool {
    true
}
fn full() -> f32 { 1.0 }
fn is_full(m: &f32) -> bool { *m >= 0.999 }
fn is_false(b: &bool) -> bool { !*b }

impl PluginRef {
    pub fn new(path: &Path) -> Option<PluginRef> {
        let format = Format::of_path(path)?;
        let name = path.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
        Some(PluginRef { id: new_id(), path: path.to_string_lossy().to_string(), format, name, instrument: true, state: String::new(), on: true, mix: 1.0, sandbox: false })
    }
}

pub fn new_id() -> u64 {
    use std::sync::atomic::{AtomicU64, Ordering};
    static N: AtomicU64 = AtomicU64::new(1);
    let t = web_time::SystemTime::now().duration_since(web_time::UNIX_EPOCH).map(|d| d.as_nanos() as u64).unwrap_or(0);
    (t ^ N.fetch_add(0x9E37_79B9_7F4A_7C15, Ordering::Relaxed)).max(1)
}

/// one MIDI message at a frame of the block
#[derive(Clone, Copy, Default, Debug)]
pub struct MidiEv {
    pub frame: u32,
    pub status: u8,
    pub d1: u8,
    pub d2: u8,
}

/// where the song is, for plugins that follow the tempo (arpeggiators, synced LFOs and delays)
#[derive(Clone, Copy, Default)]
pub struct Transport {
    pub tempo: f64,
    pub playing: bool,
    /// song position in quarter notes
    pub beats: f64,
    pub sr: f64,
}

/// What every plugin format offers the host.
#[allow(dead_code)]
pub(crate) trait Host: Send + Sync {
    /// audio thread; `inputs` are silent for instruments
    fn process(&self, inputs: [&[f32]; 2], outputs: [&mut [f32]; 2], events: &[MidiEv], t: &Transport) -> bool;
    fn has_editor(&self) -> bool;
    /// UI thread: put the editor into the window, returns its size
    fn open_editor(&self, parent: isize) -> Option<(i32, i32)>;
    fn close_editor(&self);
    /// UI thread, every frame while the editor is open
    fn idle(&self) {}
    /// the editor asked for a new size
    fn take_resize(&self) -> Option<(i32, i32)> {
        None
    }
    fn save_state(&self) -> Vec<u8>;
    fn load_state(&self, data: &[u8]);
    /// something was changed in the plugin since the last call
    fn take_dirty(&self) -> bool {
        false
    }
    /// UI thread, every frame: plugins that asked for a main-thread callback get it here
    fn main_thread(&self) {}
    /// UI thread: play at another sample rate without starting the plugin again (false: it has to be restarted)
    fn set_sample_rate(&self, _sr: f64) -> bool {
        false
    }
    fn is_instrument(&self) -> bool;
    fn name(&self) -> String;
    /// the parameter the user moved last in the editor
    fn last_touched(&self) -> Option<u32> {
        None
    }
    fn param_title(&self, id: u32) -> String {
        format!("Параметр {id}")
    }
    /// current value of a parameter, 0..1
    fn param_value(&self, _id: u32) -> f64 {
        0.5
    }
    /// audio thread: set a parameter (0..1) from an automation lane
    fn automate(&self, _id: u32, _value: f64) {}
    /// the plugin has a sidechain input (a second audio input bus)
    fn has_sidechain(&self) -> bool {
        false
    }
    /// audio thread: like `process`, with `key` on the sidechain input
    fn process_key(&self, inputs: [&[f32]; 2], key: [&[f32]; 2], outputs: [&mut [f32]; 2], events: &[MidiEv], t: &Transport) -> bool {
        let _ = key;
        self.process(inputs, outputs, events, t)
    }
    /// false: the plugin's sandbox process is gone (crashed or hung)
    fn alive(&self) -> bool {
        true
    }
}

/// A running plugin.
pub struct Instance {
    pub id: u64,
    pub name: String,
    pub format: Format,
    pub instrument: bool,
    /// sample rate it plays at (f64 bits): changes in place when the sound card changes
    sr_bits: std::sync::atomic::AtomicU64,
    pub path: String,
    host: Box<dyn Host>,
    /// one thread at a time plays the plugin (the live player; an export waits)
    busy: Mutex<()>,
    /// what the audio thread did with it, for the instrument card: blocks played, notes sent, loudest output (f32 bits)
    pub blocks: std::sync::atomic::AtomicU64,
    pub notes: std::sync::atomic::AtomicU64,
    pub peak: std::sync::atomic::AtomicU32,
    /// dry/wet of an effect (f32 bits), set by the UI thread from the project
    mix_bits: std::sync::atomic::AtomicU32,
    /// plays in a sandbox process
    pub sandboxed: bool,
}

thread_local! {
    /// the plugin this thread is inside right now: if it crashes the program, the crash handler names it
    static INSIDE: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

/// Run `f` as a call into plugin `id`: a crash meanwhile puts the plugin on the black list.
fn inside<R>(id: u64, f: impl FnOnce() -> R) -> R {
    let before = INSIDE.with(|c| c.replace(id));
    let out = f();
    INSIDE.with(|c| c.set(before));
    out
}

impl Instance {
    pub fn sr(&self) -> f64 {
        f64::from_bits(self.sr_bits.load(std::sync::atomic::Ordering::Relaxed))
    }

    /// UI thread: the sound card plays at another rate; true when the plugin could follow without a restart
    fn retune(&self, sr: f64) -> bool {
        let Ok(_g) = self.busy.lock() else { return false };
        if self.host.set_sample_rate(sr) {
            self.sr_bits.store(sr.to_bits(), std::sync::atomic::Ordering::Relaxed);
            true
        } else {
            false
        }
    }

    pub fn process(&self, inputs: [&[f32]; 2], outputs: [&mut [f32]; 2], events: &[MidiEv], t: &Transport) -> bool {
        self.process_key(inputs, None, outputs, events, t)
    }

    /// `process` with a sidechain signal for plugins that take one
    pub fn process_key(&self, inputs: [&[f32]; 2], key: Option<[&[f32]; 2]>, outputs: [&mut [f32]; 2], events: &[MidiEv], t: &Transport) -> bool {
        use std::sync::atomic::Ordering::Relaxed;
        let Ok(_g) = self.busy.try_lock() else { return false };
        let note_ons = events.iter().filter(|e| e.status & 0xF0 == 0x90 && e.d2 > 0).count() as u64;
        let [ol, or] = outputs;
        let ok = inside(self.id, || match key {
            Some(key) => self.host.process_key(inputs, key, [&mut *ol, &mut *or], events, t),
            None => self.host.process(inputs, [&mut *ol, &mut *or], events, t),
        });
        // dry/wet of an effect: the input mixed back in
        let mix = f32::from_bits(self.mix_bits.load(Relaxed));
        if ok && !self.instrument && mix < 0.999 {
            let dry = 1.0 - mix;
            for (o, i) in ol.iter_mut().zip(inputs[0]) { *o = *o * mix + *i * dry; }
            for (o, i) in or.iter_mut().zip(inputs[1]) { *o = *o * mix + *i * dry; }
        }
        self.blocks.fetch_add(1, Relaxed);
        if note_ons > 0 { self.notes.fetch_add(note_ons, Relaxed); }
        if ok {
            let loud = ol.iter().chain(or.iter()).fold(0.0f32, |m, x| if x.is_finite() { m.max(x.abs()) } else { m });
            if loud > f32::from_bits(self.peak.load(Relaxed)) { self.peak.store(loud.to_bits(), Relaxed); }
        }
        ok
    }

    /// the plugin's main-thread housekeeping (for the stress test, which has no UI)
    pub fn main_thread_tick(&self) {
        self.host.main_thread();
    }

    /// read the plugin's settings now (what the program does while an editor is open), their size in bytes
    pub fn state_len(&self) -> usize {
        self.host.save_state().len()
    }

    /// blocks played, notes received, loudest output so far
    pub fn stats(&self) -> (u64, u64, f32) {
        use std::sync::atomic::Ordering::Relaxed;
        (self.blocks.load(Relaxed), self.notes.load(Relaxed), f32::from_bits(self.peak.load(Relaxed)))
    }
}

// ---------------------------------------------------------------- the list the audio thread reads

fn registry() -> &'static arc_swap::ArcSwap<Vec<Arc<Instance>>> {
    static R: std::sync::OnceLock<arc_swap::ArcSwap<Vec<Arc<Instance>>>> = std::sync::OnceLock::new();
    R.get_or_init(|| arc_swap::ArcSwap::from_pointee(Vec::new()))
}

pub fn running() -> Arc<Vec<Arc<Instance>>> {
    registry().load_full()
}

fn find(list: &[Arc<Instance>], id: u64) -> Option<&Arc<Instance>> {
    list.iter().find(|i| i.id == id)
}

thread_local! {
    static AUDIO_THREAD: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// the plugin helpers of the audio thread count as the audio thread
pub(crate) fn mark_audio_thread() {
    AUDIO_THREAD.with(|a| a.set(true));
}

pub fn is_audio_thread() -> bool {
    AUDIO_THREAD.with(|a| a.get())
}

// ---------------------------------------------------------------- the engine side

const MAX_EVENTS: usize = 1024;

/// The plugin of one Playlist track as the audio thread sees it.
pub struct LanePlug {
    inst: Option<Arc<Instance>>,
    events: Vec<MidiEv>,
    /// notes that sound: pitch and the tick they end at
    held: Vec<(u8, u64)>,
    out: [Vec<f32>; 2],
    /// samples in a row the plugin was silent with no notes: after a while it is not played (Smart disable)
    quiet: usize,
    /// this block was played (not skipped)
    played: bool,
    /// time this track's plugin took since the last `take_lane_ns` (nanoseconds, for the per-track load)
    ns: u64,
    /// the automation values last sent to the plugin (parameter, value): only changes are sent
    auto_last: Vec<(u32, f32)>,
}

/// an instrument silent this long with no notes held is skipped until the next note
const QUIET_SECONDS: f64 = 2.0;
/// below this (-90 dB) a plugin counts as silent
const QUIET_LEVEL: f32 = 3.2e-5;

/// what the helpers need to play one block of the plugin tracks
struct BlockJobs {
    lanes: *mut LanePlug,
    jobs: *const usize,
    zero: *const f32,
    n: usize,
    t: Transport,
}

/// play the plugin of track `jobs[k]` into its own output (each job touches only its own track)
unsafe fn play_lane(ctx: *const (), k: usize) {
    let c = &*(ctx as *const BlockJobs);
    let l = &mut *c.lanes.add(*c.jobs.add(k));
    let n = c.n;
    let zero = std::slice::from_raw_parts(c.zero, n);
    let Some(inst) = l.inst.as_ref() else { return };
    let started = std::time::Instant::now();
    let [ol, or] = &mut l.out;
    let ok = inst.process([zero, zero], [&mut ol[..n], &mut or[..n]], &l.events, &c.t);
    if !ok {
        ol[..n].fill(0.0);
        or[..n].fill(0.0);
    }
    let mut loud = 0.0f32;
    for x in ol[..n].iter_mut().chain(or[..n].iter_mut()) {
        if !x.is_finite() {
            *x = 0.0;
        }
        loud = loud.max(x.abs());
    }
    if loud > QUIET_LEVEL || !l.events.is_empty() || !l.held.is_empty() {
        l.quiet = 0;
    } else {
        l.quiet = l.quiet.saturating_add(n);
    }
    l.played = true;
    l.ns += started.elapsed().as_nanos() as u64;
}

pub struct EnginePlugs {
    lanes: Vec<LanePlug>,
    /// frame of the block being rendered: notes fired now start here in the next block
    pub frame: u32,
    zero: Vec<f32>,
    buf: [Vec<f32>; 4],
    pub transport: Transport,
    /// this engine renders an export: it plays the plugins while the live player leaves them alone
    pub offline: bool,
    /// the tracks to play in this block
    jobs: Vec<usize>,
    /// helper threads for the other cores (started the first time two plugin tracks play together)
    pool: Option<pool::Pool>,
    pool_tried: bool,
    /// the sidechain key of this block (the sound of the tracks marked as sidechain source), for master effects
    key: [Vec<f32>; 2],
    /// something was put into `key` this block
    keyed: bool,
}

static OFFLINE: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

/// while one lives, an export owns the plugins
pub struct OfflineGuard;

impl OfflineGuard {
    #[allow(clippy::new_without_default)]
    pub fn new() -> Self {
        OFFLINE.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        OfflineGuard
    }
}

impl Drop for OfflineGuard {
    fn drop(&mut self) {
        OFFLINE.fetch_sub(1, std::sync::atomic::Ordering::SeqCst);
    }
}

impl EnginePlugs {
    pub fn new(lanes: usize) -> Self {
        EnginePlugs {
            lanes: (0..lanes)
                .map(|_| LanePlug { inst: None, events: Vec::with_capacity(MAX_EVENTS), held: Vec::with_capacity(256), out: [vec![0.0; MAX_BLOCK], vec![0.0; MAX_BLOCK]], quiet: 0, played: false, ns: 0, auto_last: Vec::with_capacity(32) })
                .collect(),
            frame: 0,
            zero: vec![0.0; MAX_BLOCK],
            buf: [vec![0.0; MAX_BLOCK], vec![0.0; MAX_BLOCK], vec![0.0; MAX_BLOCK], vec![0.0; MAX_BLOCK]],
            key: [vec![0.0; MAX_BLOCK], vec![0.0; MAX_BLOCK]],
            keyed: false,
            transport: Transport::default(),
            offline: false,
            jobs: Vec::with_capacity(lanes),
            pool: None,
            pool_tried: false,
        }
    }

    /// any track has a plugin in this block
    pub fn any(&self) -> bool {
        self.lanes.iter().any(|l| l.inst.is_some())
    }

    pub fn has(&self, lane: usize) -> bool {
        self.lanes.get(lane).is_some_and(|l| l.inst.is_some())
    }

    fn push(&mut self, lane: usize, ev: MidiEv) {
        if let Some(l) = self.lanes.get_mut(lane) {
            if l.events.len() < MAX_EVENTS {
                l.events.push(ev);
            }
        }
    }

    pub fn note_on(&mut self, lane: usize, pitch: u8, vel: f32, end: u64) {
        let frame = self.frame;
        let v = (vel * 127.0).round().clamp(1.0, 127.0) as u8;
        let Some(l) = self.lanes.get_mut(lane) else { return };
        // the same key again: end the old note first
        if let Some(k) = l.held.iter().position(|h| h.0 == pitch) {
            l.held.swap_remove(k);
            self.push(lane, MidiEv { frame, status: 0x80, d1: pitch, d2: 0 });
        }
        let l = &mut self.lanes[lane];
        if l.held.len() < l.held.capacity() {
            l.held.push((pitch, end));
        }
        self.push(lane, MidiEv { frame, status: 0x90, d1: pitch, d2: v });
    }

    pub fn note_off(&mut self, lane: usize, pitch: u8) {
        let frame = self.frame;
        let Some(l) = self.lanes.get_mut(lane) else { return };
        if let Some(k) = l.held.iter().position(|h| h.0 == pitch) {
            l.held.swap_remove(k);
        }
        self.push(lane, MidiEv { frame, status: 0x80, d1: pitch, d2: 0 });
    }

    /// end the notes whose length is over
    pub fn release_due(&mut self, abs: u64) {
        let frame = self.frame;
        for l in self.lanes.iter_mut() {
            let mut k = 0;
            while k < l.held.len() {
                if l.held[k].1 <= abs {
                    let p = l.held.swap_remove(k).0;
                    if l.events.len() < MAX_EVENTS {
                        l.events.push(MidiEv { frame, status: 0x80, d1: p, d2: 0 });
                    }
                } else {
                    k += 1;
                }
            }
        }
    }

    /// Stop / Pause: every note ends, plus "all notes off" for plugins that hold notes on their own
    pub fn release_all(&mut self) {
        let frame = self.frame;
        for l in self.lanes.iter_mut() {
            for (p, _) in l.held.drain(..) {
                if l.events.len() < MAX_EVENTS {
                    l.events.push(MidiEv { frame, status: 0x80, d1: p, d2: 0 });
                }
            }
            if l.inst.is_some() && l.events.len() + 2 < MAX_EVENTS {
                l.events.push(MidiEv { frame, status: 0xB0, d1: 64, d2: 0 });
                l.events.push(MidiEv { frame, status: 0xB0, d1: 123, d2: 0 });
            }
        }
    }

    /// Start of a block: find the plugins of the tracks and play the notes collected so far into `out`.
    /// The plugin sound of this block is ready before the sample loop reads it.
    pub fn begin_block(&mut self, proj: &crate::project::Project, n: usize, t: Transport) {
        if !self.offline {
            AUDIO_THREAD.with(|a| a.set(true));
        }
        // the live player keeps quiet while an export plays the plugins
        let paused = !self.offline && OFFLINE.load(std::sync::atomic::Ordering::Relaxed) > 0;
        self.transport = t;
        self.frame = 0;
        if self.keyed {
            self.key[0].fill(0.0);
            self.key[1].fill(0.0);
            self.keyed = false;
        }
        let list = registry().load();
        let n = n.min(MAX_BLOCK);
        for (lane, l) in self.lanes.iter_mut().enumerate() {
            // a frozen track plays its render: its plugin rests (the instance stays in the list for when it thaws)
            let want = if paused { None } else { proj.arrangement.tracks.get(lane).filter(|t| t.frozen.is_none())
                .and_then(|t| t.plugin.as_ref()).filter(|p| p.on).map(|p| p.id) };
            let now = l.inst.as_ref().map(|i| i.id);
            if want != now {
                // the running list keeps its own reference, so no plugin is destroyed on this thread
                // a plugin started at another sample rate would play out of tune: it waits for the UI to restart it
                l.inst = want.and_then(|id| find(&list, id).filter(|i| (i.sr() - t.sr).abs() < 1.0).cloned());
                l.quiet = 0;
                if l.inst.is_none() {
                    l.held.clear();
                    l.events.clear();
                }
            }
            let Some(inst) = l.inst.clone() else {
                l.events.clear();
                continue;
            };
            // the track's automation lanes of this plugin: their values go to its parameters
            if t.playing && proj.song_mode {
                if let Some(track) = proj.arrangement.tracks.get(lane) {
                    let tick = (t.beats * crate::sequencer::PPQ as f64).max(0.0) as u32;
                    for clip in track.fx_automation.iter().filter(|c| c.effect == inst.id) {
                        let Some(v) = clip.value_at(tick) else { continue };
                        let param = clip.param as u32;
                        match l.auto_last.iter().position(|e| e.0 == param) {
                            Some(k) if (l.auto_last[k].1 - v).abs() < 1e-5 => continue,
                            Some(k) => l.auto_last[k].1 = v,
                            None if l.auto_last.len() < l.auto_last.capacity() => l.auto_last.push((param, v)),
                            None => {}
                        }
                        inside(inst.id, || inst.host.automate(param, v.clamp(0.0, 1.0) as f64));
                    }
                }
            }
            // events stay in time order (live notes arrive between the sequencer's ones)
            for i in 1..l.events.len() {
                let mut j = i;
                while j > 0 && l.events[j - 1].frame > l.events[j].frame {
                    l.events.swap(j - 1, j);
                    j -= 1;
                }
            }
            for e in l.events.iter_mut() {
                e.frame = e.frame.min(n.saturating_sub(1) as u32);
            }
            l.played = false;
            // Smart disable: an instrument that has been silent with no notes is not played until a note comes
            let quiet = inst.instrument && l.events.is_empty() && l.held.is_empty() && l.quiet as f64 > QUIET_SECONDS * t.sr;
            if quiet {
                l.out[0][..n].fill(0.0);
                l.out[1][..n].fill(0.0);
                continue;
            }
            self.jobs.push(lane);
        }
        // the plugin tracks play side by side on the other cores
        if self.jobs.len() >= 2 && !self.pool_tried {
            self.pool_tried = true;
            let cores = std::thread::available_parallelism().map(|c| c.get()).unwrap_or(1);
            // WINTERIA_NO_POOL: one thread plays every plugin (for tracking down driver trouble)
            if cores >= 2 && crate::env_var("NO_POOL").is_none() {
                self.pool = Some(pool::Pool::new((cores - 1).min(7)));
            }
        }
        let ctx = BlockJobs { lanes: self.lanes.as_mut_ptr(), jobs: self.jobs.as_ptr(), zero: self.zero.as_ptr(), n, t };
        match &self.pool {
            Some(pool) if self.jobs.len() >= 2 && pool.helpers() > 0 => pool.run(self.jobs.len(), &ctx as *const BlockJobs as *const (), play_lane),
            _ => {
                for k in 0..self.jobs.len() {
                    unsafe { play_lane(&ctx as *const BlockJobs as *const (), k) };
                }
            }
        }
        self.jobs.clear();
        for l in self.lanes.iter_mut() {
            l.events.clear();
        }
    }

    /// time the plugin of a track took since the last call (nanoseconds)
    pub fn take_lane_ns(&mut self, lane: usize) -> u64 {
        self.lanes.get_mut(lane).map_or(0, |l| std::mem::take(&mut l.ns))
    }

    /// tracks whose plugin is resting (Smart disable) in the last block
    pub fn resting(&self) -> usize {
        self.lanes.iter().filter(|l| l.inst.is_some() && !l.played).count()
    }

    /// the plugin sound of a track at frame `i` of the block
    #[inline]
    pub fn sample(&self, lane: usize, i: usize) -> Option<(f32, f32)> {
        let l = self.lanes.get(lane)?;
        l.inst.as_ref()?;
        Some((l.out[0][i], l.out[1][i]))
    }

    /// the engine, sample by sample: sound of the sidechain source tracks at frame `i`
    #[inline]
    pub fn key_add(&mut self, i: usize, l: f32, r: f32) {
        if i < MAX_BLOCK && (l != 0.0 || r != 0.0) {
            self.key[0][i] += l;
            self.key[1][i] += r;
            self.keyed = true;
        }
    }

    /// master effect plugins over the finished block (interleaved stereo)
    pub fn master(&mut self, proj: &crate::project::Project, out: &mut [f32]) {
        if proj.master_plugins.is_empty() || (!self.offline && OFFLINE.load(std::sync::atomic::Ordering::Relaxed) > 0) {
            return;
        }
        let list = registry().load();
        let n = (out.len() / 2).min(MAX_BLOCK);
        for p in proj.master_plugins.iter().filter(|p| p.on) {
            let Some(inst) = find(&list, p.id).filter(|i| (i.sr() - self.transport.sr).abs() < 1.0) else { continue };
            let [il, ir, ol, or] = &mut self.buf;
            for i in 0..n {
                il[i] = out[i * 2];
                ir[i] = out[i * 2 + 1];
            }
            let key = inst.host.has_sidechain().then(|| [&self.key[0][..n], &self.key[1][..n]]);
            if inst.process_key([&il[..n], &ir[..n]], key, [&mut ol[..n], &mut or[..n]], &[], &self.transport) {
                for i in 0..n {
                    out[i * 2] = if ol[i].is_finite() { ol[i].clamp(-4.0, 4.0) } else { 0.0 };
                    out[i * 2 + 1] = if or[i].is_finite() { or[i].clamp(-4.0, 4.0) } else { 0.0 };
                }
            }
        }
    }
}

// ---------------------------------------------------------------- the UI side

/// create a plugin (UI thread)
#[cfg(windows)]
fn instantiate(r: &PluginRef, sr: f64) -> Result<Instance, String> {
    let path = Path::new(&r.path);
    if !path.exists() {
        return Err("файл плагина не найден".into());
    }
    let host: Box<dyn Host> = match r.format {
        Format::Vst2 => Box::new(vst2::Vst2::load(path, sr)?),
        Format::Vst3 => Box::new(vst3::Vst3::load(path, sr)?),
        Format::Clap => Box::new(clap::Clap::load(path, sr)?),
    };
    if !r.state.is_empty() {
        if let Some(bytes) = b64_decode(&r.state) {
            host.load_state(&bytes);
        }
    }
    Ok(Instance { id: r.id, name: host.name(), format: r.format, instrument: host.is_instrument(), sr_bits: sr.to_bits().into(), path: r.path.clone(), host, busy: Mutex::new(()), blocks: Default::default(), notes: Default::default(), peak: Default::default(), mix_bits: 1.0f32.to_bits().into(), sandboxed: false })
}

/// create a plugin in its own process (UI thread)
#[cfg(windows)]
fn instantiate_sandboxed(r: &PluginRef, sr: f64) -> Result<Instance, String> {
    if !Path::new(&r.path).exists() {
        return Err("файл плагина не найден".into());
    }
    let host = sandbox::Remote::start(r, sr)?;
    Ok(Instance { id: r.id, name: host.name(), format: r.format, instrument: host.is_instrument(), sr_bits: sr.to_bits().into(), path: r.path.clone(), host: Box::new(host), busy: Mutex::new(()), blocks: Default::default(), notes: Default::default(), peak: Default::default(), mix_bits: 1.0f32.to_bits().into(), sandboxed: true })
}

#[cfg(not(windows))]
fn instantiate_sandboxed(r: &PluginRef, sr: f64) -> Result<Instance, String> {
    instantiate(r, sr)
}

/// `--plugin-test <file>`: load a plugin, play one note, report what came out and whether its window opens. No UI.
#[cfg(windows)]
pub fn self_test(path: &Path, sandboxed: bool) -> Result<String, String> {
    let r = PluginRef::new(path).ok_or("это не файл плагина")?;
    let sr = 48000.0;
    let inst = if sandboxed { instantiate_sandboxed(&r, sr)? } else { instantiate(&r, sr)? };
    let n = 512;
    let zero_in = vec![0.0f32; n];
    let (mut wl, mut wr) = (vec![0.0f32; n], vec![0.0f32; n]);
    let warm = Transport { tempo: 120.0, playing: false, beats: 0.0, sr };
    // plugins load their sounds in the background: give it 3 s with window messages and silent blocks, like the real program
    for _ in 0..60 {
        win::pump();
        inst.host.main_thread();
        inst.host.idle();
        inst.process([&zero_in, &zero_in], [&mut wl, &mut wr], &[], &warm);
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    let zero = vec![0.0f32; n];
    let (mut l, mut rr) = (vec![0.0f32; n], vec![0.0f32; n]);
    let t = Transport { tempo: 120.0, playing: true, beats: 0.0, sr };
    let mut peak = 0.0f32;
    let mut ok_blocks = 0;
    for block in 0..200 {
        let events: Vec<MidiEv> = match block {
            0 => vec![MidiEv { frame: 0, status: 0x90, d1: 60, d2: 110 }, MidiEv { frame: 0, status: 0x90, d1: 64, d2: 110 }],
            120 => vec![MidiEv { frame: 0, status: 0x80, d1: 60, d2: 0 }, MidiEv { frame: 0, status: 0x80, d1: 64, d2: 0 }],
            _ => vec![],
        };
        let mut t = t;
        t.beats = block as f64 * n as f64 / sr * 2.0;
        if inst.process([&zero, &zero], [&mut l, &mut rr], &events, &t) { ok_blocks += 1; }
        peak = l.iter().chain(rr.iter()).fold(peak, |m, x| if x.is_finite() { m.max(x.abs()) } else { m });
        // real time: a block of 512 at 48 kHz is ~10 ms
        if block % 8 == 0 { win::pump(); inst.host.main_thread(); }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    let editor = if inst.host.has_editor() {
        let h = win::create_window("Winteria plugin test");
        let size = inst.host.open_editor(h);
        inst.host.close_editor();
        win::destroy(h);
        match size { Some((w, hh)) => format!("окно открылось {w}x{hh}"), None => "окно не открылось".to_owned() }
    } else {
        "своего окна нет".to_owned()
    };
    let state = inst.host.save_state().len();
    Ok(format!("{} ({}{}): инструмент={}, блоков обработано={ok_blocks}/200, пик={peak:.4}, {editor}, состояние={state} байт", inst.name, r.format.label(), if sandboxed { ", песочница" } else { "" }, inst.instrument))
}

#[cfg(not(windows))]
fn instantiate(_r: &PluginRef, _sr: f64) -> Result<Instance, String> {
    Err("плагины VST/CLAP работают только в версии для Windows".into())
}

struct UiState {
    /// plugins that failed: not tried again until the project changes their path
    failed: Vec<(u64, String)>,
    /// removed plugins wait a moment, so the audio thread lets go of them first
    graveyard: Vec<(web_time::Instant, Arc<Instance>)>,
    /// open editors: plugin id and window
    editors: Vec<(u64, isize)>,
    last_pull: web_time::Instant,
    /// pulls since the last full read of an open editor's settings
    pulls: u32,
    messages: Vec<String>,
    checked_crash: bool,
    blocked: Vec<String>,
    /// how often each sandboxed plugin went down in this run
    crashes: Vec<(u64, u32)>,
    /// plugins started again whose editor opens again once they run
    reopen: Vec<u64>,
}

thread_local! {
    static UI: std::cell::RefCell<UiState> = std::cell::RefCell::new(UiState {
        failed: vec![],
        graveyard: vec![],
        editors: vec![],
        last_pull: web_time::Instant::now(),
        pulls: 0,
        messages: vec![],
        checked_crash: false,
        blocked: vec![],
        crashes: vec![],
        reopen: vec![],
    });
}

/// written before a plugin loads and removed after: if it is still there at start, that plugin took the program down
const LOADING_MARK: &str = "plugin_loading.txt";

// ---------------------------------------------------------------- the black list (Ableton / Reaper style)

/// Plugins that took the program down: one per line, `path<TAB>why`. They are not started until the user lets them back.
const BLACKLIST: &str = "plugin_blacklist.txt";

/// bumped on every change of the list: the screen keeps a copy and reads the file again only then (the plugin browser asks
/// for every row on every frame)
static BLACKLIST_GEN: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(1);
static BLACKLIST_CACHE: Mutex<(u32, Vec<(String, String)>)> = Mutex::new((0, Vec::new()));

fn blacklist_read() -> Vec<(String, String)> {
    std::fs::read_to_string(BLACKLIST).unwrap_or_default().lines().filter_map(|line| {
        let (path, why) = line.split_once('\t').unwrap_or((line, ""));
        (!path.trim().is_empty()).then(|| (path.trim().to_owned(), why.trim().to_owned()))
    }).collect()
}

/// Every plugin on the black list: (file, why).
pub fn blacklist() -> Vec<(String, String)> {
    let gen = BLACKLIST_GEN.load(std::sync::atomic::Ordering::Acquire);
    // a crash handler may hold nothing here: try_lock, and read the file if the copy is busy
    let Ok(mut cache) = BLACKLIST_CACHE.try_lock() else { return blacklist_read() };
    if cache.0 != gen { *cache = (gen, blacklist_read()); }
    cache.1.clone()
}

/// Why a plugin file is on the black list, if it is.
pub fn blacklisted(path: &str) -> Option<String> {
    let gen = BLACKLIST_GEN.load(std::sync::atomic::Ordering::Acquire);
    let Ok(mut cache) = BLACKLIST_CACHE.try_lock() else {
        return blacklist_read().into_iter().find(|(p, _)| p.eq_ignore_ascii_case(path)).map(|(_, why)| why);
    };
    if cache.0 != gen { *cache = (gen, blacklist_read()); }
    if cache.1.is_empty() { return None; }
    cache.1.iter().find(|(p, _)| p.eq_ignore_ascii_case(path)).map(|(_, why)| why.clone())
}

pub fn blacklist_add(path: &str, why: &str) {
    if blacklisted(path).is_some() { return; }
    let mut text = std::fs::read_to_string(BLACKLIST).unwrap_or_default();
    text.push_str(&format!("{path}\t{why}\n"));
    let _ = std::fs::write(BLACKLIST, text);
    BLACKLIST_GEN.fetch_add(1, std::sync::atomic::Ordering::Release);
}

/// Let a plugin back: it is started again the next time the project has it.
pub fn blacklist_remove(path: &str) {
    let text: String = blacklist().into_iter().filter(|(p, _)| !p.eq_ignore_ascii_case(path)).map(|(p, why)| format!("{p}\t{why}\n")).collect();
    let _ = std::fs::write(BLACKLIST, text);
    BLACKLIST_GEN.fetch_add(1, std::sync::atomic::Ordering::Release);
    UI.with(|u| u.borrow_mut().blocked.retain(|b| !b.eq_ignore_ascii_case(path)));
}

/// Windows calls this when the program is about to crash: if the crashing thread was inside a plugin, that plugin goes on
/// the black list, so the next start does not crash again. Nothing else changes: the crash goes on as before.
#[cfg(windows)]
unsafe extern "system" fn on_crash(_info: *const std::ffi::c_void) -> i32 {
    let id = INSIDE.with(|c| c.get());
    if id != 0 {
        if let Some(i) = running().iter().find(|i| i.id == id) {
            blacklist_add(&i.path, "уронил программу во время работы");
        }
    }
    0 // EXCEPTION_CONTINUE_SEARCH
}

/// Watch for crashes inside plugins (once, at start).
pub fn install_crash_watch() {
    #[cfg(windows)]
    {
        #[link(name = "kernel32")]
        extern "system" {
            fn SetUnhandledExceptionFilter(f: Option<unsafe extern "system" fn(*const std::ffi::c_void) -> i32>) -> isize;
        }
        unsafe { SetUnhandledExceptionFilter(Some(on_crash)); }
    }
}

/// messages for the status line (a plugin that failed to load and why)
pub fn take_messages() -> Vec<String> {
    UI.with(|u| std::mem::take(&mut u.borrow_mut().messages))
}

pub fn failure(id: u64) -> Option<String> {
    UI.with(|u| u.borrow().failed.iter().find(|f| f.0 == id).map(|f| f.1.clone()))
}

/// try a failed plugin again
pub fn retry(id: u64) {
    UI.with(|u| u.borrow_mut().failed.retain(|f| f.0 != id));
}

pub fn editor_open(id: u64) -> bool {
    UI.with(|u| u.borrow().editors.iter().any(|e| e.0 == id))
}

/// id and file of every plugin the song uses (the stored settings are not copied every frame)
fn all_refs(project: &crate::project::Project) -> Vec<(u64, String)> {
    project
        .arrangement
        .tracks
        .iter()
        .take(crate::session::MAX_LANES)
        .filter_map(|t| t.plugin.as_ref())
        .chain(project.master_plugins.iter())
        .map(|p| (p.id, p.path.clone()))
        .collect()
}

fn ref_mut(project: &mut crate::project::Project, id: u64) -> Option<&mut PluginRef> {
    if let Some(p) = project.arrangement.tracks.iter_mut().filter_map(|t| t.plugin.as_mut()).find(|p| p.id == id) {
        return Some(p);
    }
    project.master_plugins.iter_mut().find(|p| p.id == id)
}

/// Every frame on the UI thread: start the plugins the project has, stop the ones it lost, keep their editors
/// alive and copy their settings into the project. `sr` = sample rate of the audio device.
/// Returns true when only the stored plugin settings changed (no step for Undo).
pub fn ui_sync(project: &mut crate::project::Project, sr: f64) -> bool {
    let mut settings_only = false;
    let sr = if sr > 1000.0 { sr } else { 44100.0 };
    UI.with(|u| {
        let mut u = u.borrow_mut();
        if !u.checked_crash {
            u.checked_crash = true;
            if let Ok(p) = std::fs::read_to_string(LOADING_MARK) {
                let p = p.trim().to_string();
                if !p.is_empty() {
                    let name = Path::new(&p).file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
                    u.messages.push(format!("Плагин «{name}» закрыл программу при загрузке: теперь он работает в песочнице (отдельном процессе)"));
                    blacklist_add(&p, "уронил программу при загрузке");
                    u.blocked.push(p);
                }
                let _ = std::fs::remove_file(LOADING_MARK);
            }
        }
    });
    let refs = all_refs(project);
    let list = running();
    let mut next: Vec<Arc<Instance>> = Vec::with_capacity(refs.len());
    let mut changed = false;
    for (id, path) in &refs {
        // a plugin that took the program down before plays in a sandbox from now on
        let unsafe_plugin = blacklisted(path).is_some() || UI.with(|u| u.borrow().blocked.iter().any(|b| b == path));
        let want_sandbox = unsafe_plugin || ref_mut(project, *id).is_some_and(|m| m.sandbox);
        if let Some(i) = find(&list, *id) {
            if !i.host.alive() {
                // its process went down: the track is quiet; started again with the settings the song has
                let n = UI.with(|u| {
                    let mut u = u.borrow_mut();
                    if u.editors.iter().any(|e| e.0 == *id) { u.reopen.push(*id); }
                    let n = match u.crashes.iter_mut().find(|c| c.0 == *id) {
                        Some(c) => { c.1 += 1; c.1 }
                        None => { u.crashes.push((*id, 1)); 1 }
                    };
                    if n >= 3 {
                        u.messages.push(format!("«{}» упал {n} раза в песочнице и выключен до перезапуска программы", i.name));
                        u.failed.push((*id, "падает в песочнице".into()));
                    } else {
                        u.messages.push(format!("«{}» упал в песочнице: программа работает дальше, плагин запускается заново", i.name));
                    }
                    n
                });
                let _ = n;
                changed = true;
                continue;
            }
            if i.sandboxed != want_sandbox {
                // into the sandbox or out of it: start again with the settings it has now
                UI.with(|u| {
                    let mut u = u.borrow_mut();
                    if u.editors.iter().any(|e| e.0 == *id) { u.reopen.push(*id); }
                });
                let state = b64_encode(&i.host.save_state());
                if let Some(m) = ref_mut(project, *id) {
                    if !state.is_empty() { m.state = state; }
                }
                changed = true;
                continue;
            }
            if i.path == *path && (i.sr() - sr).abs() < 1.0 {
                next.push(Arc::clone(i));
                continue;
            }
            // only the sample rate moved: the same plugin plays on at the new rate (taking it down and up again
            // makes some plugins crash)
            if i.path == *path && i.retune(sr) {
                next.push(Arc::clone(i));
                changed = true;
                continue;
            }
            // other file or other sample rate: start again with the settings it has now
            let state = b64_encode(&i.host.save_state());
            if let Some(m) = ref_mut(project, *id) {
                // a sandbox that did not answer keeps the settings the song has
                if !(state.is_empty() && i.sandboxed) { m.state = state; }
            }
            changed = true;
            continue;
        }
        let skip = UI.with(|u| {
            let u = u.borrow();
            u.failed.iter().any(|f| f.0 == *id)
        });
        if skip {
            continue;
        }
        let Some(r) = ref_mut(project, *id).map(|m| m.clone()) else { continue };
        if unsafe_plugin && !UI.with(|u| u.borrow().blocked.iter().any(|b| b == path)) {
            // said once
            UI.with(|u| {
                let mut u = u.borrow_mut();
                u.messages.push(format!("Плагин «{}» раньше ронял программу: теперь он работает в песочнице", r.name));
                u.blocked.push(path.clone());
            });
        }
        let made = if want_sandbox && cfg!(windows) {
            instantiate_sandboxed(&r, sr)
        } else {
            let _ = std::fs::write(LOADING_MARK, &r.path);
            let made = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| instantiate(&r, sr))).unwrap_or_else(|_| Err("плагин упал при запуске".into()));
            if made.is_err() && made.as_ref().err().is_some_and(|e| e.contains("упал")) {
                blacklist_add(&r.path, "упал при запуске");
            }
            let _ = std::fs::remove_file(LOADING_MARK);
            made
        };
        match made {
            Ok(inst) => {
                if let Some(m) = ref_mut(project, r.id) {
                    if m.name != inst.name && !inst.name.is_empty() {
                        m.name = inst.name.clone();
                    }
                    m.instrument = inst.instrument;
                }
                next.push(Arc::new(inst));
                changed = true;
            }
            Err(e) => {
                UI.with(|u| {
                    let mut u = u.borrow_mut();
                    u.messages.push(format!("{} ({}): {e}", r.name, r.format.label()));
                    u.failed.push((r.id, e));
                });
            }
        }
    }
    // gone from the project
    for i in list.iter() {
        if !next.iter().any(|n| Arc::ptr_eq(n, i)) {
            close_editor(i.id);
            UI.with(|u| u.borrow_mut().graveyard.push((web_time::Instant::now(), Arc::clone(i))));
            changed = true;
        }
    }
    if changed {
        registry().store(Arc::new(next));
    }
    let list = running();
    #[cfg(windows)]
    {
        let ready: Vec<u64> = UI.with(|u| {
            let mut u = u.borrow_mut();
            let ready: Vec<u64> = u.reopen.iter().copied().filter(|id| find(&list, *id).is_some() && !u.editors.iter().any(|e| e.0 == *id)).collect();
            u.reopen.retain(|id| !ready.contains(id));
            ready
        });
        for id in ready {
            if let Err(e) = open_editor(id) {
                UI.with(|u| u.borrow_mut().messages.push(e));
            }
        }
    }
    // editors: closed windows, resizes, idle time
    #[cfg(windows)]
    for h in win::take_closed() {
        let id = UI.with(|u| u.borrow().editors.iter().find(|e| e.1 == h).map(|e| e.0));
        match id {
            Some(id) => close_editor(id),
            None => win::destroy(h),
        }
    }
    let editors = UI.with(|u| u.borrow().editors.clone());
    for i in list.iter() {
        i.host.main_thread();
    }
    // dry/wet of every running plugin follows the project
    for i in list.iter() {
        let mix = ref_mut(project, i.id).map_or(1.0, |m| m.mix.clamp(0.0, 1.0));
        i.mix_bits.store(mix.to_bits(), std::sync::atomic::Ordering::Relaxed);
    }
    #[cfg(windows)]
    header_sync(project, &list, &editors);
    #[cfg(windows)]
    for (id, h) in &editors {
        inside(*id, || win::pump_editor(*h));
        if let Some(i) = find(&list, *id) {
            inside(i.id, || i.host.idle());
            if let Some((w, hh)) = i.host.take_resize() {
                win::set_client_size(*h, w, hh);
            }
        }
    }
    // settings into the project: often while an editor is open, otherwise when the plugin says it changed
    let pull = UI.with(|u| {
        let mut u = u.borrow_mut();
        // reading a big plugin's settings takes up to ~25 ms: not often, or the screen jerks (saving reads them anyway)
        let due = u.last_pull.elapsed() > std::time::Duration::from_millis(5000);
        if due {
            u.last_pull = web_time::Instant::now();
            u.pulls = (u.pulls + 1) % 2;
        }
        (due, due && u.pulls == 0)
    });
    // a big plugin (Serum) takes a while to hand over its settings: an open editor is read every ~9 s,
    // sooner when the plugin says something changed
    let (pull, full) = pull;
    if pull {
        for i in list.iter() {
            let dirty = i.host.take_dirty();
            if dirty || (full && editors.iter().any(|e| e.0 == i.id)) {
                let state = b64_encode(&i.host.save_state());
                if let Some(m) = ref_mut(project, i.id) {
                    if m.state != state && !(state.is_empty() && i.sandboxed) {
                        m.state = state;
                        settings_only = true;
                    }
                }
            }
        }
    }
    UI.with(|u| u.borrow_mut().graveyard.retain(|(t, _)| t.elapsed() < std::time::Duration::from_secs(2)));
    settings_only && !changed
}

// ---------------------------------------------------------------- the editor header: on/off, presets, A/B, dry/wet

/// The A/B versions of a plugin's settings (plugin id → (A, B, which plays)).
thread_local! {
    static AB: std::cell::RefCell<Vec<(u64, Option<Vec<u8>>, Option<Vec<u8>>, u8)>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// Where the user presets of a plugin are kept: Documents/Winteria Presets/<plugin name>.
pub fn preset_dir(name: &str) -> PathBuf {
    let home = std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME")).map(PathBuf::from).unwrap_or_default();
    let safe: String = name.chars().map(|c| if "\\/:*?\"<>|".contains(c) { '_' } else { c }).collect();
    home.join("Documents").join("Winteria Presets").join(safe.trim())
}

/// The user presets of a plugin, sorted by name.
pub fn presets(name: &str) -> Vec<PathBuf> {
    let mut list: Vec<PathBuf> = std::fs::read_dir(preset_dir(name)).map(|d| d.flatten().map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e == "wpreset")).collect()).unwrap_or_default();
    list.sort();
    list
}

thread_local! {
    /// the preset each plugin plays now (plugin id → file)
    static CURRENT_PRESET: std::cell::RefCell<Vec<(u64, PathBuf)>> = const { std::cell::RefCell::new(Vec::new()) };
}

fn current_preset(id: u64) -> Option<PathBuf> {
    CURRENT_PRESET.with(|c| c.borrow().iter().find(|e| e.0 == id).map(|e| e.1.clone()))
}
fn set_current_preset(id: u64, path: PathBuf) {
    CURRENT_PRESET.with(|c| {
        let mut c = c.borrow_mut();
        c.retain(|e| e.0 != id);
        c.push((id, path));
    });
}

/// «Автоматизировать» in an editor header: a lane on the plugin's track for the parameter moved last in its editor.
fn automate_touched(project: &mut crate::project::Project, i: &Instance) -> String {
    use crate::arrangement::{AutoPoint, FxAutomationClip};
    use crate::sequencer::TICKS_PER_BAR;
    let Some(lane) = project.arrangement.tracks.iter().position(|t| t.plugin.as_ref().is_some_and(|p| p.id == i.id)) else {
        return "Автоматизация есть у плагинов на дорожках (не на мастере)".into();
    };
    let Some(param) = inside(i.id, || i.host.last_touched()) else {
        return format!("Покрути ручку в окне {}, потом нажми «Автоматизировать»", i.name);
    };
    let title = inside(i.id, || i.host.param_title(param));
    let len = project.arrangement.song_end_bar().max(4) * TICKS_PER_BAR;
    let track = &mut project.arrangement.tracks[lane];
    if track.fx_automation.iter().any(|c| c.effect == i.id && c.param == param as usize) {
        return format!("Дорожка «{title}» уже есть в плейлисте");
    }
    let v = inside(i.id, || i.host.param_value(param)).clamp(0.0, 1.0) as f32;
    let points = [0, len].map(|tick| AutoPoint { tick, v, curve: 0.0 }).to_vec();
    track.fx_automation.push(FxAutomationClip { effect: i.id, param: param as usize, label: format!("{} · {title}", i.name), start: 0, len, min: 0.0, max: 1.0, points });
    format!("Автоматизация «{title}»: дорожка под {} в плейлисте", project.arrangement.tracks[lane].name)
}

#[cfg(windows)]
fn header_sync(project: &mut crate::project::Project, list: &[Arc<Instance>], editors: &[(u64, isize)]) {
    // the clicks first
    for (window, action) in win::take_header_actions() {
        let Some(&(id, _)) = editors.iter().find(|e| e.1 == window) else { continue };
        let Some(i) = find(list, id) else { continue };
        match action {
            win::HeaderAction::Toggle => if let Some(m) = ref_mut(project, id) { m.on = !m.on; },
            win::HeaderAction::Sandbox => {
                if let Some(m) = ref_mut(project, id) {
                    m.sandbox = !i.sandboxed;
                    let msg = if m.sandbox {
                        format!("«{}» переходит в песочницу: отдельный процесс, его падение не закроет программу. Окно откроется заново", i.name)
                    } else {
                        format!("«{}» снова работает внутри программы", i.name)
                    };
                    UI.with(|u| u.borrow_mut().messages.push(msg));
                }
            }
            win::HeaderAction::Automate => {
                let msg = automate_touched(project, &i);
                UI.with(|u| u.borrow_mut().messages.push(msg));
            }
            win::HeaderAction::Mix(v) => if let Some(m) = ref_mut(project, id) { m.mix = v; },
            win::HeaderAction::Save => {
                let dir = preset_dir(&i.name);
                let _ = std::fs::create_dir_all(&dir);
                let n = (1..).find(|n| !dir.join(format!("Пресет {n}.wpreset")).exists()).unwrap_or(1);
                let path = dir.join(format!("Пресет {n}.wpreset"));
                let state = inside(id, || i.host.save_state());
                if std::fs::write(&path, state).is_ok() {
                    set_current_preset(id, path.clone());
                    UI.with(|u| u.borrow_mut().messages.push(format!("Пресет сохранён: {}", path.display())));
                }
            }
            win::HeaderAction::Prev | win::HeaderAction::Next => {
                let all = presets(&i.name);
                if all.is_empty() {
                    UI.with(|u| u.borrow_mut().messages.push("Своих пресетов ещё нет: нажми «Сохранить» в шапке окна плагина".into()));
                    continue;
                }
                let at = current_preset(id).and_then(|p| all.iter().position(|q| *q == p));
                let next = match (action, at) {
                    (win::HeaderAction::Next, Some(k)) => (k + 1) % all.len(),
                    (win::HeaderAction::Prev, Some(k)) => (k + all.len() - 1) % all.len(),
                    (win::HeaderAction::Prev, None) => all.len() - 1,
                    _ => 0,
                };
                if let Ok(data) = std::fs::read(&all[next]) {
                    inside(id, || i.host.load_state(&data));
                    set_current_preset(id, all[next].clone());
                    if let Some(m) = ref_mut(project, id) { m.state = b64_encode(&data); }
                }
            }
            win::HeaderAction::A | win::HeaderAction::B => {
                let want: u8 = if action == win::HeaderAction::A { 1 } else { 2 };
                let now = inside(id, || i.host.save_state());
                let load = AB.with(|ab| {
                    let mut ab = ab.borrow_mut();
                    if !ab.iter().any(|e| e.0 == id) { ab.push((id, None, None, 1)); }
                    let e = ab.iter_mut().find(|e| e.0 == id).unwrap();
                    if e.3 == want { return None; }
                    // the version playing keeps what was done to it; the other one comes back (a copy the first time)
                    if e.3 == 1 { e.1 = Some(now.clone()); } else { e.2 = Some(now.clone()); }
                    e.3 = want;
                    let other = if want == 1 { &mut e.1 } else { &mut e.2 };
                    Some(other.get_or_insert_with(|| now.clone()).clone())
                });
                if let Some(data) = load {
                    inside(id, || i.host.load_state(&data));
                    if let Some(m) = ref_mut(project, id) { m.state = b64_encode(&data); }
                }
            }
        }
    }
    // what each header shows
    for &(id, window) in editors {
        let Some(i) = find(list, id) else { continue };
        let Some(m) = ref_mut(project, id) else { continue };
        let preset = current_preset(id).and_then(|p| p.file_stem().map(|s| s.to_string_lossy().to_string())).unwrap_or_default();
        let ab = AB.with(|ab| ab.borrow().iter().find(|e| e.0 == id).map_or(1, |e| e.3));
        win::set_header(window, win::Header { on: m.on, preset, ab, mix: (!i.instrument).then_some(m.mix), sandbox: i.sandboxed });
    }
}

/// Before a save: the running plugins' settings as they are this moment, into the project being written.
pub fn fresh_states(project: &mut crate::project::Project) {
    for i in running().iter() {
        let state = b64_encode(&i.host.save_state());
        if let Some(m) = ref_mut(project, i.id) {
            if !(state.is_empty() && i.sandboxed) { m.state = state; }
        }
    }
}

const OPEN_WHEN_RUNNING: &str = "plugin_open_when_running";

/// open the editor of a plugin as soon as `ui_sync` has started it
pub fn open_when_running(ctx: &egui::Context, id: u64) {
    ctx.data_mut(|d| d.insert_temp(egui::Id::new(OPEN_WHEN_RUNNING), id));
}

/// every frame after `ui_sync`: the editor that waited for its plugin; a message when it could not open
pub fn open_pending(ctx: &egui::Context) -> Option<String> {
    let id = ctx.data(|d| d.get_temp::<u64>(egui::Id::new(OPEN_WHEN_RUNNING)))?;
    if failure(id).is_some() {
        ctx.data_mut(|d| d.remove::<u64>(egui::Id::new(OPEN_WHEN_RUNNING)));
        return None;
    }
    if !running().iter().any(|i| i.id == id) {
        return None;
    }
    ctx.data_mut(|d| d.remove::<u64>(egui::Id::new(OPEN_WHEN_RUNNING)));
    open_editor(id).err()
}

/// open (or bring to front) the editor of a running plugin
#[cfg(windows)]
pub fn open_editor(id: u64) -> Result<(), String> {
    let list = running();
    let Some(i) = find(&list, id) else { return Err("плагин ещё не запущен".into()) };
    if let Some(h) = UI.with(|u| u.borrow().editors.iter().find(|e| e.0 == id).map(|e| e.1)) {
        win::show(h);
        return Ok(());
    }
    if !i.host.has_editor() {
        return Err(format!("у «{}» нет своего окна", i.name));
    }
    let h = win::create_headed_window(&format!("{} — {}", i.name, i.format.label()));
    if h == 0 {
        return Err("не удалось создать окно".into());
    }
    match inside(i.id, || i.host.open_editor(win::editor_parent(h))) {
        Some((w, hh)) => {
            win::set_client_size(h, w, hh);
            win::show(h);
            UI.with(|u| u.borrow_mut().editors.push((id, h)));
            Ok(())
        }
        None => {
            win::destroy(h);
            Err(format!("«{}» не открыл своё окно", i.name))
        }
    }
}

#[cfg(not(windows))]
pub fn open_editor(_id: u64) -> Result<(), String> {
    Err("только в версии для Windows".into())
}

pub fn close_editor(id: u64) {
    let Some(h) = UI.with(|u| {
        let mut u = u.borrow_mut();
        let k = u.editors.iter().position(|e| e.0 == id)?;
        Some(u.editors.remove(k).1)
    }) else {
        return;
    };
    if let Some(i) = find(&running(), id) {
        i.host.close_editor();
    }
    #[cfg(windows)]
    win::destroy(h);
    let _ = h;
}

/// the window title follows a renamed plugin
#[cfg(windows)]
pub fn retitle(id: u64, title: &str) {
    if let Some(h) = UI.with(|u| u.borrow().editors.iter().find(|e| e.0 == id).map(|e| e.1)) {
        win::set_title(h, title);
    }
}

// ---------------------------------------------------------------- finding plugins on the disk

#[derive(Clone, Debug)]
pub struct Found {
    pub path: PathBuf,
    pub format: Format,
    pub name: String,
}

const USER_FOLDERS: &str = "plugin_folders.txt";

/// folders and single plugin files the user added
pub fn user_places() -> Vec<PathBuf> {
    std::fs::read_to_string(USER_FOLDERS).map(|t| t.lines().map(str::trim).filter(|l| !l.is_empty()).map(PathBuf::from).collect()).unwrap_or_default()
}

pub fn add_user_place(p: &Path) {
    let mut v = user_places();
    if !v.iter().any(|x| x == p) {
        v.push(p.to_path_buf());
    }
    let text: Vec<String> = v.iter().map(|p| p.to_string_lossy().to_string()).collect();
    let _ = std::fs::write(USER_FOLDERS, text.join("\n"));
}

pub fn standard_dirs() -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = vec![];
    let pf = std::env::var("ProgramFiles").unwrap_or_else(|_| r"C:\Program Files".into());
    let common = std::env::var("CommonProgramFiles").unwrap_or_else(|_| format!(r"{pf}\Common Files"));
    let local = std::env::var("LOCALAPPDATA").unwrap_or_default();
    v.push(format!(r"{common}\VST3").into());
    v.push(format!(r"{common}\CLAP").into());
    v.push(format!(r"{common}\VST2").into());
    v.push(format!(r"{common}\Steinberg\VST2").into());
    v.push(format!(r"{pf}\VstPlugins").into());
    v.push(format!(r"{pf}\Steinberg\VstPlugins").into());
    v.push(format!(r"{pf}\Common Files\Avid\Audio\Plug-Ins").into());
    if !local.is_empty() {
        v.push(format!(r"{local}\Programs\Common\VST3").into());
        v.push(format!(r"{local}\Programs\Common\CLAP").into());
    }
    #[cfg(windows)]
    if let Some(d) = win::vst2_registry_dir() {
        v.push(d.into());
    }
    v.dedup();
    v
}

/// every plugin file in the standard folders and the user's ones (only names: nothing is loaded here)
pub fn scan() -> Vec<Found> {
    fn walk(dir: &Path, depth: u32, dll: bool, out: &mut Vec<Found>) {
        let Ok(rd) = std::fs::read_dir(dir) else { return };
        for e in rd.flatten() {
            let p = e.path();
            match Format::of_path(&p) {
                // .dll files only count in VST2 places (VST3 and CLAP folders keep helper DLLs)
                Some(f) => {
                    if f == Format::Vst2 && (!dll || !p.is_file()) {
                        continue;
                    }
                    let name = p.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
                    out.push(Found { path: p, format: f, name });
                }
                None if p.is_dir() && depth < 4 => walk(&p, depth + 1, dll, out),
                None => {}
            }
        }
    }
    let mut out = vec![];
    for d in standard_dirs().into_iter().chain(user_places()) {
        if d.is_file() {
            if let Some(f) = Format::of_path(&d) {
                let name = d.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
                out.push(Found { path: d, format: f, name });
            }
        } else {
            let last = d.file_name().map(|s| s.to_string_lossy().to_uppercase()).unwrap_or_default();
            walk(&d, 0, last != "VST3" && last != "CLAP" && last != "PLUG-INS", &mut out);
        }
    }
    // helper DLLs that are clearly not plugins
    out.retain(|f| {
        let n = f.name.to_lowercase();
        !(f.format == Format::Vst2 && (n.starts_with("msvc") || n.starts_with("vcruntime") || n.starts_with("api-ms") || n.contains("uninst") || n.starts_with("qt")))
    });
    out.sort_by_key(|f| f.path.to_string_lossy().to_lowercase());
    out.dedup_by(|a, b| a.path == b.path);
    out.sort_by_key(|f| (f.name.to_lowercase(), f.format as u8));
    out
}

// ---------------------------------------------------------------- base64 for the stored settings

const B64: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

pub fn b64_encode(data: &[u8]) -> String {
    let mut s = String::with_capacity(data.len().div_ceil(3) * 4);
    for c in data.chunks(3) {
        let b = [c[0], *c.get(1).unwrap_or(&0), *c.get(2).unwrap_or(&0)];
        let n = (b[0] as u32) << 16 | (b[1] as u32) << 8 | b[2] as u32;
        s.push(B64[(n >> 18) as usize & 63] as char);
        s.push(B64[(n >> 12) as usize & 63] as char);
        s.push(if c.len() > 1 { B64[(n >> 6) as usize & 63] as char } else { '=' });
        s.push(if c.len() > 2 { B64[n as usize & 63] as char } else { '=' });
    }
    s
}

pub fn b64_decode(s: &str) -> Option<Vec<u8>> {
    let mut val = [255u8; 256];
    for (i, c) in B64.iter().enumerate() {
        val[*c as usize] = i as u8;
    }
    let bytes: Vec<u8> = s.bytes().filter(|c| !c.is_ascii_whitespace()).collect();
    let mut out = Vec::with_capacity(bytes.len() / 4 * 3);
    for c in bytes.chunks(4) {
        let mut n = 0u32;
        let mut k = 0;
        for &b in c {
            if b == b'=' {
                break;
            }
            let v = val[b as usize];
            if v == 255 {
                return None;
            }
            n |= (v as u32) << (18 - 6 * k);
            k += 1;
        }
        if k >= 2 {
            out.push((n >> 16) as u8);
        }
        if k >= 3 {
            out.push((n >> 8) as u8);
        }
        if k >= 4 {
            out.push(n as u8);
        }
    }
    Some(out)
}

/// End the program right now, without unloading DLLs (Windows) or running exit handlers: plugins leave threads
/// behind that crash when their DLL goes away under them. Only after everything worth keeping is saved.
pub fn quit_now() -> ! {
    #[cfg(windows)]
    {
        #[link(name = "kernel32")]
        extern "system" {
            fn GetCurrentProcess() -> isize;
            fn TerminateProcess(p: isize, code: u32) -> i32;
        }
        unsafe {
            TerminateProcess(GetCurrentProcess(), 0);
        }
    }
    std::process::exit(0)
}
