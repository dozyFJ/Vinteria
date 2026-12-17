//! Prism: an additive synth. Every voice is a sum of up to 256 sine harmonics; the filters set the level of each
//! harmonic directly (a gain curve over frequency), so even a screaming resonance stays clean and never blows up.
//! Timbre (tilt, odd/even balance, stretch) shapes the spectrum, "pluck" lets the upper harmonics die first.
use crate::audio_engine::dsp::Adsr;
use crate::audio_engine::fastmath::Fast;
use crate::piano_roll::midi_to_freq;
use serde::{Deserialize, Serialize};
use std::f32::consts::TAU;

pub const MAX_PARTIALS: usize = 256;
const VOICES: usize = 8;
/// harmonic levels and filter curves are recomputed every BLOCK samples and ramped in between
const BLOCK: u32 = 64;

#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Debug)]
pub enum PrismFilter {
    Off,
    LowPass,
    HighPass,
    BandPass,
    Notch,
    /// peaks at every multiple of the cutoff: hollow, metallic, vocal
    Comb,
}

impl PrismFilter {
    pub const ALL: [PrismFilter; 6] = [PrismFilter::Off, PrismFilter::LowPass, PrismFilter::HighPass, PrismFilter::BandPass, PrismFilter::Notch, PrismFilter::Comb];
    pub fn name(self) -> &'static str {
        match self {
            PrismFilter::Off => "Off",
            PrismFilter::LowPass => "LP",
            PrismFilter::HighPass => "HP",
            PrismFilter::BandPass => "BP",
            PrismFilter::Notch => "Notch",
            PrismFilter::Comb => "Comb",
        }
    }
}

/// One harmonic filter: a gain curve over the harmonics.
#[derive(Clone, Copy, PartialEq, Serialize, Deserialize, Debug)]
#[serde(default)]
pub struct PrismFilterParams {
    pub kind: PrismFilter,
    pub cutoff: f32,
    /// height of the resonant peak at the cutoff, 0..1 (up to +30 dB)
    pub res: f32,
    /// width of the peak / notch in octaves
    pub width: f32,
    /// steepness past the cutoff, dB per octave
    pub slope: f32,
    /// how far the filter envelope moves this cutoff (octaves)
    pub env_amt: f32,
}

impl Default for PrismFilterParams {
    fn default() -> Self {
        PrismFilterParams { kind: PrismFilter::Off, cutoff: 2000.0, res: 0.0, width: 0.3, slope: 24.0, env_amt: 0.0 }
    }
}

#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PrismParams {
    /// how many harmonics sound (1..256)
    pub partials: f32,
    /// spectral slope, dB per octave: -6 = saw, -12 = soft, 0 = buzz
    pub tilt: f32,
    /// -1 = only odd harmonics (square-like), 0 = all, +1 = only even ones (and the fundamental)
    pub odd_even: f32,
    /// inharmonicity: > 0 pushes the upper harmonics sharp (bells, pianos), < 0 flat
    pub stretch: f32,
    /// upper harmonics die faster than the lower ones, 0..1
    pub pluck: f32,
    pub f1: PrismFilterParams,
    pub f2: PrismFilterParams,
    pub keytrack: f32,
    pub f_attack: f32,
    pub f_decay: f32,
    pub f_sustain: f32,
    pub f_release: f32,
    pub lfo_rate: f32,
    /// LFO on both cutoffs, octaves
    pub lfo_depth: f32,
    pub attack: f32,
    pub decay: f32,
    pub sustain: f32,
    pub release: f32,
    pub vel_sens: f32,
    pub semi: f32,
    pub fine: f32,
    pub glide_ms: f32,
    pub volume: f32,
}

impl Default for PrismParams {
    fn default() -> Self {
        PrismParams {
            partials: 128.0,
            tilt: -6.0,
            odd_even: 0.0,
            stretch: 0.0,
            pluck: 0.0,
            f1: PrismFilterParams { kind: PrismFilter::LowPass, cutoff: 2400.0, res: 0.25, width: 0.25, slope: 24.0, env_amt: 2.0 },
            f2: PrismFilterParams::default(),
            keytrack: 0.5,
            f_attack: 0.003,
            f_decay: 0.4,
            f_sustain: 0.3,
            f_release: 0.3,
            lfo_rate: 2.0,
            lfo_depth: 0.0,
            attack: 0.004,
            decay: 0.4,
            sustain: 0.7,
            release: 0.3,
            vel_sens: 0.6,
            semi: 0.0,
            fine: 0.0,
            glide_ms: 0.0,
            volume: 0.7,
        }
    }
}

pub const PRISM_PRESETS: [&str; 15] = [
    "Glass Pluck",
    "Silk Pad",
    "Comb Bell",
    "Deep Sub",
    "Reso Bass",
    "Hollow Lead",
    "Drawbar",
    "Stretched Bell",
    "Bright Saw",
    "Vowel Lead",
    "Air Pad",
    "Comb Pluck",
    "Square Keys",
    "Notch Sweep",
    "Wobble Bass",
];

impl PrismParams {
    pub fn preset(name: &str) -> Self {
        use PrismFilter::*;
        let mut p = PrismParams::default();
        let f = |kind, cutoff, res, width, slope, env_amt| PrismFilterParams { kind, cutoff, res, width, slope, env_amt };
        match name {
            "Glass Pluck" => {
                p.tilt = -4.0; p.pluck = 0.55; p.stretch = 0.08;
                p.f1 = f(LowPass, 1400.0, 0.55, 0.18, 30.0, 3.0);
                p.f_decay = 0.22; p.f_sustain = 0.0;
                p.attack = 0.001; p.decay = 0.9; p.sustain = 0.0; p.release = 0.5;
            }
            "Silk Pad" => {
                p.tilt = -9.0; p.partials = 96.0;
                p.f1 = f(LowPass, 1200.0, 0.35, 0.4, 18.0, 1.0);
                p.f_attack = 1.2; p.f_decay = 2.0; p.f_sustain = 0.5;
                p.lfo_rate = 0.25; p.lfo_depth = 0.6;
                p.attack = 0.9; p.decay = 1.0; p.sustain = 0.85; p.release = 1.8; p.volume = 0.6;
            }
            "Comb Bell" => {
                p.tilt = -3.0; p.stretch = 0.15; p.pluck = 0.35;
                p.f1 = f(Comb, 880.0, 0.5, 0.3, 24.0, 0.0);
                p.f2 = f(LowPass, 6000.0, 0.0, 0.3, 12.0, 1.5);
                p.attack = 0.001; p.decay = 2.2; p.sustain = 0.0; p.release = 1.5; p.keytrack = 1.0;
            }
            "Deep Sub" => {
                p.tilt = -18.0; p.partials = 12.0; p.odd_even = -0.4;
                p.f1 = f(LowPass, 300.0, 0.1, 0.3, 24.0, 1.0);
                p.attack = 0.002; p.decay = 0.6; p.sustain = 0.8; p.release = 0.15; p.glide_ms = 40.0; p.volume = 0.85;
            }
            "Reso Bass" => {
                p.tilt = -5.0;
                p.f1 = f(LowPass, 260.0, 0.85, 0.12, 36.0, 3.5);
                p.f_decay = 0.25; p.f_sustain = 0.05; p.keytrack = 0.8;
                p.attack = 0.002; p.decay = 0.5; p.sustain = 0.7; p.release = 0.12; p.volume = 0.65;
            }
            "Hollow Lead" => {
                p.tilt = -5.0; p.odd_even = -1.0;
                p.f1 = f(LowPass, 3000.0, 0.4, 0.2, 24.0, 1.0);
                p.lfo_rate = 5.5; p.lfo_depth = 0.25; p.glide_ms = 60.0;
                p.attack = 0.01; p.sustain = 0.85; p.release = 0.25;
            }
            "Drawbar" => {
                p.tilt = -10.0; p.partials = 16.0; p.odd_even = 0.3;
                p.f1 = f(LowPass, 5000.0, 0.0, 0.3, 12.0, 0.0);
                p.attack = 0.005; p.decay = 0.1; p.sustain = 1.0; p.release = 0.08;
            }
            "Stretched Bell" => {
                p.tilt = -4.0; p.stretch = 0.6; p.pluck = 0.45; p.partials = 64.0;
                p.f1 = f(BandPass, 2200.0, 0.3, 0.6, 9.0, 0.0);
                p.attack = 0.001; p.decay = 3.0; p.sustain = 0.0; p.release = 2.5; p.volume = 0.8;
            }
            "Bright Saw" => {
                p.tilt = -6.0; p.partials = 256.0;
                p.f1 = f(LowPass, 7000.0, 0.15, 0.3, 18.0, 0.5);
                p.attack = 0.004; p.sustain = 0.9; p.release = 0.2; p.volume = 0.55;
            }
            "Vowel Lead" => {
                p.tilt = -4.0;
                p.f1 = f(BandPass, 700.0, 0.7, 0.35, 12.0, 0.0);
                p.f2 = f(BandPass, 1200.0, 0.6, 0.3, 6.0, 0.0);
                p.lfo_rate = 0.8; p.lfo_depth = 0.5; p.glide_ms = 50.0;
                p.attack = 0.02; p.sustain = 0.9; p.release = 0.3; p.volume = 0.8;
            }
            "Air Pad" => {
                p.tilt = -2.0; p.partials = 200.0; p.stretch = 0.02;
                p.f1 = f(HighPass, 900.0, 0.3, 0.3, 18.0, 0.0);
                p.f2 = f(LowPass, 5000.0, 0.2, 0.4, 12.0, 0.0);
                p.lfo_rate = 0.15; p.lfo_depth = 0.8;
                p.attack = 1.5; p.sustain = 0.9; p.release = 2.5; p.volume = 0.45;
            }
            "Comb Pluck" => {
                p.tilt = -4.0; p.pluck = 0.4;
                p.f1 = f(Comb, 600.0, 0.7, 0.3, 24.0, 2.5);
                p.f2 = f(LowPass, 4000.0, 0.0, 0.3, 18.0, 2.0);
                p.f_decay = 0.3; p.f_sustain = 0.0;
                p.attack = 0.001; p.decay = 0.6; p.sustain = 0.0; p.release = 0.3;
            }
            "Square Keys" => {
                p.tilt = -6.0; p.odd_even = -1.0; p.pluck = 0.25;
                p.f1 = f(LowPass, 1800.0, 0.2, 0.3, 18.0, 1.8);
                p.f_decay = 0.5; p.f_sustain = 0.2;
                p.attack = 0.002; p.decay = 1.2; p.sustain = 0.3; p.release = 0.4;
            }
            "Notch Sweep" => {
                p.tilt = -5.0;
                p.f1 = f(Notch, 1000.0, 0.8, 0.5, 24.0, 0.0);
                p.lfo_rate = 0.3; p.lfo_depth = 1.5;
                p.attack = 0.3; p.sustain = 0.9; p.release = 1.0; p.volume = 0.6;
            }
            "Wobble Bass" => {
                p.tilt = -5.0; p.partials = 160.0;
                p.f1 = f(LowPass, 500.0, 0.7, 0.15, 30.0, 0.0);
                p.lfo_rate = 3.0; p.lfo_depth = 2.2; p.keytrack = 0.6;
                p.attack = 0.003; p.sustain = 0.9; p.release = 0.12; p.glide_ms = 30.0; p.volume = 0.7;
            }
            _ => {}
        }
        p
    }

    /// Frequency and level (0..1, relative to the loudest) of every harmonic of a held note at `f0`, filters at rest:
    /// the picture of the spectrum in the editor.
    pub fn spectrum(&self, f0: f32) -> Vec<(f32, f32)> {
        let stretch = 1.0 + self.stretch.clamp(-1.0, 1.0) * 0.1;
        let (lc1, lc2) = (self.f1.cutoff.max(10.0).log2(), self.f2.cutoff.max(10.0).log2());
        let lf0 = f0.log2();
        let mut out: Vec<(f32, f32)> = (0..MAX_PARTIALS)
            .map(|n| {
                let l2 = ((n + 1) as f32).log2();
                let lfn = lf0 + l2 * stretch;
                let freq = lfn.exp2();
                let g = self.base_level(n + 1, l2) * filter_gain(&self.f1, lfn - lc1, freq / self.f1.cutoff.max(10.0)) * filter_gain(&self.f2, lfn - lc2, freq / self.f2.cutoff.max(10.0));
                (freq, g)
            })
            .filter(|(f, _)| *f < 20000.0)
            .collect();
        let top = out.iter().fold(1e-9f32, |m, (_, g)| m.max(*g));
        for (_, g) in out.iter_mut() {
            *g /= top;
        }
        out
    }

    /// Level of harmonic `n` (1-based) before the filters.
    #[inline]
    fn base_level(&self, n: usize, log2n: f32) -> f32 {
        let count = self.partials.clamp(1.0, MAX_PARTIALS as f32);
        let nf = n as f32;
        if nf > count.ceil() {
            return 0.0;
        }
        // the last harmonic fades in with the fraction of the count, so the knob sweeps smoothly
        let edge = if nf > count { 1.0 - (nf - count) } else { 1.0 };
        let mut g = (self.tilt / 6.0206 * log2n).fexp2() * edge;
        if n > 1 {
            let oe = self.odd_even.clamp(-1.0, 1.0);
            g *= if n % 2 == 1 { (1.0 - oe).min(1.0) } else { (1.0 + oe).min(1.0) };
        }
        g
    }
}

/// Linear gain of one filter for a harmonic `x` octaves above (or below, x < 0) the cutoff, `ratio` = f / cutoff.
#[inline(always)]
fn filter_gain(f: &PrismFilterParams, x: f32, ratio: f32) -> f32 {
    let w = f.width.clamp(0.02, 4.0);
    let peak = |x: f32| {
        let u = x / w;
        if u.abs() > 4.0 { 0.0 } else { (-u * u).fexp() }
    };
    let db = match f.kind {
        PrismFilter::Off => return 1.0,
        PrismFilter::LowPass => (if x > 0.0 { -f.slope * x } else { 0.0 }) + f.res * 30.0 * peak(x),
        PrismFilter::HighPass => (if x < 0.0 { f.slope * x } else { 0.0 }) + f.res * 30.0 * peak(x),
        PrismFilter::BandPass => -f.slope * x.abs() + f.res * 30.0 * peak(x),
        PrismFilter::Notch => -(12.0 + f.res * 48.0) * peak(x),
        PrismFilter::Comb => {
            let c = 0.5 + 0.5 * (ratio * TAU).fsin_cos_turn();
            return c.max(0.0).powf(1.0 + f.res * 6.0).max(0.0) * 0.8 + 0.2 * (1.0 - f.res);
        }
    };
    (db.max(-120.0) / 6.0206).fexp2()
}

trait CosTurn {
    fn fsin_cos_turn(self) -> f32;
}
impl CosTurn for f32 {
    /// cos(x) for x in radians, through the fast sine
    #[inline(always)]
    fn fsin_cos_turn(self) -> f32 {
        (self + std::f32::consts::FRAC_PI_2).fsin()
    }
}

/// One sample of all harmonics: turn every oscillator by its step (a complex rotation), move every level one ramp step,
/// and sum level * sine. The lengths are equal multiples of 8.
#[cfg(target_arch = "x86_64")]
#[inline]
fn rotate_and_sum(re: &mut [f32], im: &mut [f32], cr: &[f32], ci: &[f32], lvl: &mut [f32], step: &[f32]) -> f32 {
    use std::arch::x86_64::*;
    let n = re.len().min(im.len()).min(cr.len()).min(ci.len()).min(lvl.len()).min(step.len()) & !3;
    // SAFETY: SSE is part of every x86_64 CPU; every index stays below n, which no slice is shorter than
    unsafe {
        let (mut a0, mut a1) = (_mm_setzero_ps(), _mm_setzero_ps());
        let mut i = 0;
        while i + 8 <= n {
            for (k, acc) in [(i, &mut a0), (i + 4, &mut a1)] {
                let r = _mm_loadu_ps(re.as_ptr().add(k));
                let m = _mm_loadu_ps(im.as_ptr().add(k));
                let c = _mm_loadu_ps(cr.as_ptr().add(k));
                let sn = _mm_loadu_ps(ci.as_ptr().add(k));
                let nr = _mm_sub_ps(_mm_mul_ps(r, c), _mm_mul_ps(m, sn));
                let nm = _mm_add_ps(_mm_mul_ps(r, sn), _mm_mul_ps(m, c));
                _mm_storeu_ps(re.as_mut_ptr().add(k), nr);
                _mm_storeu_ps(im.as_mut_ptr().add(k), nm);
                let l = _mm_add_ps(_mm_loadu_ps(lvl.as_ptr().add(k)), _mm_loadu_ps(step.as_ptr().add(k)));
                _mm_storeu_ps(lvl.as_mut_ptr().add(k), l);
                *acc = _mm_add_ps(*acc, _mm_mul_ps(l, nm));
            }
            i += 8;
        }
        let mut out = [0.0f32; 4];
        _mm_storeu_ps(out.as_mut_ptr(), _mm_add_ps(a0, a1));
        out.iter().sum()
    }
}

#[cfg(not(target_arch = "x86_64"))]
#[inline]
fn rotate_and_sum(re: &mut [f32], im: &mut [f32], cr: &[f32], ci: &[f32], lvl: &mut [f32], step: &[f32]) -> f32 {
    let mut acc = [0.0f32; 8];
    let rot = re.chunks_exact_mut(8).zip(im.chunks_exact_mut(8)).zip(cr.chunks_exact(8).zip(ci.chunks_exact(8)));
    for (((re, im), (cr, ci)), (lvl, step)) in rot.zip(lvl.chunks_exact_mut(8).zip(step.chunks_exact(8))) {
        for j in 0..8 {
            let (r, m) = (re[j], im[j]);
            let nm = r * ci[j] + m * cr[j];
            re[j] = r * cr[j] - m * ci[j];
            im[j] = nm;
            let l = lvl[j] + step[j];
            lvl[j] = l;
            acc[j] += l * nm;
        }
    }
    acc.iter().sum()
}

#[derive(Clone)]
struct Voice {
    active: bool,
    note: u8,
    vel: f32,
    freq: f32,
    target: f32,
    gl: f32,
    end_tick: u64,
    age: u64,
    /// seconds since the note started (for the pluck)
    time: f32,
    amp: Adsr,
    fenv: Adsr,
    /// frequency the rotations were computed for
    coef_freq: f32,
    /// harmonics processed per sample (a multiple of 8)
    n_proc: usize,
    re: Box<[f32; MAX_PARTIALS]>,
    im: Box<[f32; MAX_PARTIALS]>,
    cr: Box<[f32; MAX_PARTIALS]>,
    ci: Box<[f32; MAX_PARTIALS]>,
    lvl: Box<[f32; MAX_PARTIALS]>,
    step: Box<[f32; MAX_PARTIALS]>,
}

impl Voice {
    fn new() -> Self {
        Voice {
            active: false,
            note: 0,
            vel: 0.0,
            freq: 440.0,
            target: 440.0,
            gl: 0.0,
            end_tick: u64::MAX,
            age: 0,
            time: 0.0,
            amp: Adsr::new(),
            fenv: Adsr::new(),
            coef_freq: -1.0,
            n_proc: 0,
            re: Box::new([1.0; MAX_PARTIALS]),
            im: Box::new([0.0; MAX_PARTIALS]),
            cr: Box::new([1.0; MAX_PARTIALS]),
            ci: Box::new([0.0; MAX_PARTIALS]),
            lvl: Box::new([0.0; MAX_PARTIALS]),
            step: Box::new([0.0; MAX_PARTIALS]),
        }
    }
}

pub struct PrismSynth {
    /// empty until the first note: hundreds of silent Prism copies (one per track and bank) cost no memory
    voices: Vec<Voice>,
    counter: u64,
    lfo: f32,
    phase: u32,
    log2n: Box<[f32; MAX_PARTIALS]>,
    base: Box<[f32; MAX_PARTIALS]>,
    norm: f32,
    /// harmonics that sound at all (the Count knob)
    count: usize,
}

impl Default for PrismSynth {
    fn default() -> Self {
        Self::new()
    }
}

impl PrismSynth {
    pub fn new() -> Self {
        let mut log2n = Box::new([0.0f32; MAX_PARTIALS]);
        for (i, l) in log2n.iter_mut().enumerate() {
            *l = ((i + 1) as f32).log2();
        }
        PrismSynth { voices: Vec::new(), counter: 0, lfo: 0.0, phase: 0, log2n, base: Box::new([0.0; MAX_PARTIALS]), norm: 1.0, count: MAX_PARTIALS }
    }

    pub fn note_on(&mut self, note: u8, vel: f32, end_tick: u64) {
        if self.voices.is_empty() {
            self.voices = (0..VOICES).map(|_| Voice::new()).collect();
        }
        self.counter += 1;
        let idx = self.voices.iter().position(|v| !v.active).unwrap_or_else(|| {
            self.voices.iter().enumerate().min_by_key(|(_, v)| v.age).map(|(i, _)| i).unwrap_or(0)
        });
        let v = &mut self.voices[idx];
        let was = v.active;
        v.active = true;
        v.note = note;
        v.vel = vel;
        v.target = midi_to_freq(note as f32);
        if !was {
            v.freq = v.target;
            v.re.fill(1.0);
            v.im.fill(0.0);
            v.lvl.fill(0.0);
            v.step.fill(0.0);
            v.n_proc = 0;
            v.coef_freq = -1.0;
        }
        v.gl = 0.0;
        v.time = 0.0;
        v.end_tick = end_tick;
        v.age = self.counter;
        v.amp = Adsr::new();
        v.amp.gate_on();
        v.fenv = Adsr::new();
        v.fenv.gate_on();
        // the new note's harmonics are set at the next sample, not up to a block later
        self.phase = 0;
    }

    /// FL-style slide: the newest sounding voice glides to `note`. False when nothing sounds.
    pub fn slide_to(&mut self, note: u8, vel: f32, end_tick: u64, glide_s: f32, sr: f32) -> bool {
        let Some(v) = self.voices.iter_mut().filter(|v| v.active && !v.amp.is_released()).max_by_key(|v| v.age) else { return false };
        v.note = note;
        v.vel = vel;
        v.end_tick = end_tick;
        v.target = midi_to_freq(note as f32);
        v.gl = 1.0 - (-(BLOCK as f32) / (glide_s.max(0.01) * 0.3 * sr)).exp();
        true
    }

    pub fn note_off(&mut self, note: u8) {
        for v in self.voices.iter_mut() {
            if v.active && v.note == note && v.end_tick == u64::MAX && !v.amp.is_released() {
                v.amp.gate_off();
                v.fenv.gate_off();
            }
        }
    }

    pub fn release_due(&mut self, abs_tick: u64) {
        for v in self.voices.iter_mut() {
            if v.active && v.end_tick <= abs_tick && !v.amp.is_released() {
                v.amp.gate_off();
                v.fenv.gate_off();
            }
        }
    }

    pub fn release_all(&mut self) {
        for v in self.voices.iter_mut() {
            v.amp.gate_off();
            v.fenv.gate_off();
        }
    }

    #[inline]
    pub fn idle(&self) -> bool {
        !self.voices.iter().any(|v| v.active)
    }

    /// New harmonic levels for every voice: called once a block.
    fn update(&mut self, p: &PrismParams, sr: f32) {
        let bsr = sr / BLOCK as f32;
        let mut power = 0.0;
        for n in 0..(p.partials.clamp(1.0, MAX_PARTIALS as f32).ceil() as usize).min(MAX_PARTIALS) {
            let g = p.base_level(n + 1, self.log2n[n]);
            self.base[n] = g;
            power += g * g;
        }
        self.norm = 0.42 / power.sqrt().max(1e-6);
        self.count = (p.partials.clamp(1.0, MAX_PARTIALS as f32).ceil() as usize).min(MAX_PARTIALS);
        let lfo = (self.lfo * TAU).fsin() * p.lfo_depth;
        self.lfo = (self.lfo + p.lfo_rate / bsr).fract();
        let glide = if p.glide_ms < 1.0 { 1.0 } else { 1.0 - (-(BLOCK as f32) / (p.glide_ms * 0.001 * sr)).exp() };
        let tune = ((p.semi + p.fine / 100.0) / 12.0).exp2();
        let stretch = 1.0 + p.stretch.clamp(-1.0, 1.0) * 0.1;
        let pluck_rate = p.pluck.clamp(0.0, 1.0).powi(2) * 40.0;
        let dt = BLOCK as f32 / sr;
        let top = 0.47 * sr;
        let fade_w = 0.05 * sr;
        let inv_blk = 1.0 / BLOCK as f32;
        for v in self.voices.iter_mut() {
            if !v.active {
                continue;
            }
            let fe = v.fenv.next(p.f_attack, p.f_decay, p.f_sustain, p.f_release, bsr);
            v.freq += (v.target - v.freq) * if v.gl > 0.0 { v.gl } else { glide };
            let f0 = v.freq * tune;
            let lf0 = f0.log2();
            let kt = (v.note as f32 - 60.0) / 12.0 * p.keytrack;
            let lc1 = p.f1.cutoff.max(10.0).log2() + p.f1.env_amt * fe + kt + lfo;
            let lc2 = p.f2.cutoff.max(10.0).log2() + p.f2.env_amt * fe + kt + lfo;
            let (c1, c2) = (lc1.exp2(), lc2.exp2());
            let recoef = (f0 - v.coef_freq).abs() > f0 * 1e-5;
            if recoef {
                v.coef_freq = f0;
            }
            if recoef {
                for n in 0..MAX_PARTIALS {
                    let w = TAU * ((lf0 + self.log2n[n] * stretch).exp2() / sr).min(0.5);
                    v.cr[n] = w.cos();
                    v.ci[n] = w.sin();
                }
            }
            // harmonics past the count are silent: only those that still fade out need a look
            let lim = (self.count.max(v.n_proc)).min(MAX_PARTIALS);
            let mut last = 0usize;
            for n in 0..lim {
                let b = self.base[n];
                let lfn = lf0 + self.log2n[n] * stretch;
                let freq = lfn.fexp2();
                let mut g = 0.0;
                if b > 0.0 && freq < top {
                    g = b * self.norm * filter_gain(&p.f1, lfn - lc1, freq / c1) * filter_gain(&p.f2, lfn - lc2, freq / c2);
                    if freq > top - fade_w {
                        g *= (top - freq) / fade_w;
                    }
                    if pluck_rate > 0.0 && n > 0 {
                        g *= (-(v.time * pluck_rate * self.log2n[n]).min(60.0)).fexp();
                    }
                }
                if g < 1e-5 {
                    g = 0.0;
                }
                v.step[n] = (g - v.lvl[n]) * inv_blk;
                if g > 0.0 || v.lvl[n] > 0.0 {
                    last = n + 1;
                }
                // keep the rotation on the unit circle
                let (r, i) = (v.re[n], v.im[n]);
                let k = 1.5 - 0.5 * (r * r + i * i);
                v.re[n] = r * k;
                v.im[n] = i * k;
            }
            v.n_proc = (last + 7) & !7;
            v.time += dt;
        }
    }

    pub fn render_sample(&mut self, p: &PrismParams, sr: f32) -> f32 {
        if !self.voices.iter().any(|v| v.active) {
            return 0.0;
        }
        if self.phase == 0 {
            self.update(p, sr);
        }
        self.phase = (self.phase + 1) % BLOCK;
        let mut out = 0.0;
        for v in self.voices.iter_mut() {
            if !v.active {
                continue;
            }
            let ae = v.amp.next(p.attack, p.decay, p.sustain, p.release, sr);
            let n = v.n_proc;
            let s = rotate_and_sum(&mut v.re[..n], &mut v.im[..n], &v.cr[..n], &v.ci[..n], &mut v.lvl[..n], &v.step[..n]);
            let vel = 1.0 - p.vel_sens.clamp(0.0, 1.0) * (1.0 - v.vel);
            out += s * ae * vel;
            if v.amp.is_idle() {
                v.active = false;
            }
        }
        out * p.volume
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(p: &PrismParams, note: u8, frames: usize) -> Vec<f32> {
        let mut s = PrismSynth::new();
        s.note_on(note, 0.9, u64::MAX);
        (0..frames).map(|_| s.render_sample(p, 48000.0)).collect()
    }

    #[test]
    fn every_preset_sounds_and_stays_finite() {
        for name in std::iter::once("Init").chain(PRISM_PRESETS) {
            let out = run(&PrismParams::preset(name), 48, 24000);
            let peak = out.iter().fold(0.0f32, |m, x| m.max(x.abs()));
            assert!(out.iter().all(|x| x.is_finite()), "{name}: not finite");
            assert!(peak > 0.01, "{name}: silent ({peak})");
            assert!(peak < 4.0, "{name}: too loud ({peak})");
        }
    }

    #[test]
    fn a_low_pass_darkens_the_sound() {
        // brightness = mean |second difference| / mean |sample|
        let bright = |cut: f32| {
            let mut p = PrismParams::default();
            p.f1 = PrismFilterParams { kind: PrismFilter::LowPass, cutoff: cut, res: 0.0, width: 0.3, slope: 24.0, env_amt: 0.0 };
            let o = run(&p, 48, 9600);
            // second difference: high harmonics weigh far more than the fundamental
            let d: f32 = o.windows(3).map(|w| (w[2] - 2.0 * w[1] + w[0]).abs()).sum();
            let a: f32 = o.iter().map(|x| x.abs()).sum();
            d / a
        };
        let (lo, hi) = (bright(300.0), bright(8000.0));
        assert!(lo < hi * 0.2, "dark {lo} bright {hi}");
    }

    /// cargo test --release --lib prism_cost -- --ignored --nocapture
    #[test]
    #[ignore]
    fn prism_cost() {
        for name in ["Bright Saw", "Silk Pad", "Glass Pluck"] {
            let p = PrismParams::preset(name);
            let mut s = PrismSynth::new();
            for k in 0..8 {
                s.note_on(36 + k * 3, 0.8, u64::MAX);
            }
            let n = 48000;
            let t = std::time::Instant::now();
            let mut acc = 0.0;
            for _ in 0..n {
                acc += s.render_sample(&p, 48000.0);
            }
            let ns = t.elapsed().as_nanos() as f64 / n as f64;
            println!("{name}: 8 voices {ns:.0} ns/sample = {:.1}% of one core ({acc:.1})", ns / (1e9 / 48000.0) * 100.0);
            let t = std::time::Instant::now();
            for _ in 0..n / BLOCK as usize {
                s.update(&p, 48000.0);
            }
            println!("  of which the block updates: {:.0} ns/sample", t.elapsed().as_nanos() as f64 / n as f64);
        }
    }

    #[test]
    fn the_voice_ends_after_release() {
        let mut s = PrismSynth::new();
        let p = PrismParams::default();
        s.note_on(60, 0.8, u64::MAX);
        for _ in 0..4800 {
            s.render_sample(&p, 48000.0);
        }
        s.note_off(60);
        for _ in 0..96000 {
            s.render_sample(&p, 48000.0);
        }
        assert!(s.idle());
    }
}
