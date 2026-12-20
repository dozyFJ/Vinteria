//! «Сакура»: Japanese instruments. Koto and shamisen are plucked strings (Karplus–Strong, the shamisen with the buzzing
//! bridge called sawari), shakuhachi is a breathy bamboo flute with a scoop into the note and a late vibrato, the temple
//! bell is a few inharmonic partials that beat against each other, taiko is a big drum whose pitch falls after the hit.
//! Notes can be held to a Japanese scale: a wrong key plays the nearest note of the scale.
//!
//! Nothing allocates after `new`: every voice owns its string buffer.
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Debug)]
pub enum SakuraKind {
    Koto,
    Shamisen,
    Shakuhachi,
    Bell,
    Taiko,
}

impl SakuraKind {
    pub const ALL: [SakuraKind; 5] = [SakuraKind::Koto, SakuraKind::Shamisen, SakuraKind::Shakuhachi, SakuraKind::Bell, SakuraKind::Taiko];
    pub fn name(self) -> &'static str {
        match self {
            SakuraKind::Koto => "Кото",
            SakuraKind::Shamisen => "Сямисэн",
            SakuraKind::Shakuhachi => "Сякухати",
            SakuraKind::Bell => "Храмовый колокол",
            SakuraKind::Taiko => "Тайко",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Debug)]
pub enum SakuraScale {
    Off,
    Hirajoshi,
    InSen,
    Yo,
    Iwato,
    Kumoi,
}

impl SakuraScale {
    pub const ALL: [SakuraScale; 6] = [SakuraScale::Off, SakuraScale::Hirajoshi, SakuraScale::InSen, SakuraScale::Yo, SakuraScale::Iwato, SakuraScale::Kumoi];
    pub fn name(self) -> &'static str {
        match self {
            SakuraScale::Off => "Любые ноты",
            SakuraScale::Hirajoshi => "Хирадзёси",
            SakuraScale::InSen => "Ин-сэн",
            SakuraScale::Yo => "Ё",
            SakuraScale::Iwato => "Ивато",
            SakuraScale::Kumoi => "Кумои",
        }
    }
    /// semitones above the root
    pub fn steps(self) -> &'static [u8] {
        match self {
            SakuraScale::Off => &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11],
            SakuraScale::Hirajoshi => &[0, 2, 3, 7, 8],
            SakuraScale::InSen => &[0, 1, 5, 7, 10],
            SakuraScale::Yo => &[0, 2, 5, 7, 9],
            SakuraScale::Iwato => &[0, 1, 5, 6, 10],
            SakuraScale::Kumoi => &[0, 2, 3, 7, 9],
        }
    }
    /// the nearest note of the scale (the lower one when two are as near)
    pub fn snap(self, note: u8, root: u8) -> u8 {
        let steps = self.steps();
        let mut best = note as i32;
        let mut dist = i32::MAX;
        for d in 0..=6i32 {
            for cand in [note as i32 - d, note as i32 + d] {
                let pc = (cand - root as i32).rem_euclid(12) as u8;
                if steps.contains(&pc) && d < dist {
                    best = cand;
                    dist = d;
                }
            }
            if dist != i32::MAX {
                break;
            }
        }
        best.clamp(0, 127) as u8
    }
}

#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SakuraParams {
    pub kind: SakuraKind,
    /// 0 dark .. 1 bright
    pub tone: f32,
    /// how long a note rings, 0.1 .. 3 (1 = natural)
    pub decay: f32,
    /// pluck position / body: 0 round .. 1 thin and nasal
    pub body: f32,
    /// semitones the note scoops up from at its start (koto oshide, shakuhachi meri), -3 .. 3
    pub bend: f32,
    pub vibrato: f32,
    /// shakuhachi: breath noise; shamisen: sawari buzz
    pub breath: f32,
    pub release: f32,
    pub scale: SakuraScale,
    /// pitch class of the scale's root, 0 = C
    pub root: u8,
    pub volume: f32,
}

impl Default for SakuraParams {
    fn default() -> Self {
        SakuraParams::preset(SakuraKind::Koto)
    }
}

impl SakuraParams {
    /// a preset by its key (the English name of the instrument: "Koto", "Shamisen", ...)
    pub fn preset_key(key: &str) -> Self {
        let kind = match key {
            "Shamisen" => SakuraKind::Shamisen,
            "Shakuhachi" => SakuraKind::Shakuhachi,
            "Bell" => SakuraKind::Bell,
            "Taiko" => SakuraKind::Taiko,
            "Koto Hirajoshi" => return SakuraParams { scale: SakuraScale::Hirajoshi, ..SakuraParams::preset(SakuraKind::Koto) },
            "Shakuhachi In-sen" => return SakuraParams { scale: SakuraScale::InSen, ..SakuraParams::preset(SakuraKind::Shakuhachi) },
            _ => SakuraKind::Koto,
        };
        SakuraParams::preset(kind)
    }
    /// the sound each instrument starts with
    pub fn preset(kind: SakuraKind) -> Self {
        let base = SakuraParams {
            kind,
            tone: 0.6,
            decay: 1.0,
            body: 0.3,
            bend: 0.0,
            vibrato: 0.0,
            breath: 0.0,
            release: 0.5,
            scale: SakuraScale::Off,
            root: 9,
            volume: 0.7,
        };
        match kind {
            SakuraKind::Koto => SakuraParams { tone: 0.62, body: 0.22, bend: -0.6, release: 0.8, ..base },
            SakuraKind::Shamisen => SakuraParams { tone: 0.78, decay: 0.55, body: 0.12, breath: 0.6, release: 0.25, ..base },
            SakuraKind::Shakuhachi => SakuraParams { tone: 0.4, decay: 1.0, bend: -1.0, vibrato: 0.45, breath: 0.45, release: 0.35, volume: 0.6, ..base },
            SakuraKind::Bell => SakuraParams { tone: 0.55, decay: 1.4, release: 2.5, volume: 0.55, ..base },
            SakuraKind::Taiko => SakuraParams { tone: 0.35, decay: 0.8, body: 0.5, release: 0.6, volume: 0.9, ..base },
        }
    }
}

const VOICES: usize = 12;
/// longest string: 8192 samples is 11.7 Hz at 96 kHz
const LINE: usize = 8192;
/// partials of the temple bell (ratios to the note), their level and how long each rings compared with the first
const BELL: [(f32, f32, f32); 6] = [(0.5, 0.35, 1.3), (1.0, 1.0, 1.0), (1.0067, 0.7, 1.0), (2.76, 0.5, 0.55), (5.40, 0.25, 0.3), (8.93, 0.12, 0.18)];

struct Voice {
    active: bool,
    /// the key that was pressed (note_off finds the voice by it); `note` is what sounds after the scale
    key: u8,
    note: u8,
    vel: f32,
    end_tick: u64,
    /// set by note_on; the first sample starts the sound with the parameters of that moment
    fresh: bool,
    released: bool,
    rel: f32,
    t: f32,
    age: u64,
    // string
    line: Vec<f32>,
    w: usize,
    lp: f32,
    dc_x: f32,
    dc_y: f32,
    // oscillators and filters
    ph: [f32; 6],
    bp1: f32,
    bp2: f32,
    noise_lp: f32,
    /// a slow follower of the output: a plucked note that has died away frees its voice
    level: f32,
    rng: u32,
}

impl Voice {
    fn new(seed: u32) -> Self {
        Voice {
            active: false, key: 0, note: 0, vel: 0.0, end_tick: 0, fresh: false, released: false, rel: 1.0, t: 0.0, age: 0,
            line: vec![0.0; LINE], w: 0, lp: 0.0, dc_x: 0.0, dc_y: 0.0,
            ph: [0.0; 6], bp1: 0.0, bp2: 0.0, noise_lp: 0.0, level: 1.0, rng: seed | 1,
        }
    }
    #[inline]
    fn noise(&mut self) -> f32 {
        self.rng ^= self.rng << 13;
        self.rng ^= self.rng >> 17;
        self.rng ^= self.rng << 5;
        (self.rng as f32 / u32::MAX as f32) * 2.0 - 1.0
    }
    #[inline]
    fn read(&self, delay: f32) -> f32 {
        let d = delay.clamp(2.0, (LINE - 2) as f32);
        let pos = self.w as f32 - d;
        let pos = if pos < 0.0 { pos + LINE as f32 } else { pos };
        let i = pos as usize;
        let f = pos - i as f32;
        let a = self.line[i % LINE];
        let b = self.line[(i + 1) % LINE];
        a + (b - a) * f
    }

    /// fill the string with the pick's noise (plucked instruments) and reset the rest
    fn start(&mut self, p: &SakuraParams, sr: f32) {
        self.fresh = false;
        self.t = 0.0;
        self.rel = 1.0;
        self.lp = 0.0;
        self.dc_x = 0.0;
        self.dc_y = 0.0;
        self.ph = [0.0; 6];
        self.bp1 = 0.0;
        self.bp2 = 0.0;
        self.noise_lp = 0.0;
        self.level = 1.0;
        self.note = p.scale.snap(self.key, p.root % 12);
        if matches!(p.kind, SakuraKind::Koto | SakuraKind::Shamisen) {
            let f = midi_hz(self.note);
            let period = (sr / f).clamp(2.0, (LINE - 2) as f32) as usize;
            self.line.iter_mut().for_each(|x| *x = 0.0);
            // brighter tone = less smoothing of the noise burst; the pick position cuts the harmonics it sits on
            let smooth = 0.75 - 0.65 * p.tone.clamp(0.0, 1.0);
            let mut s = 0.0f32;
            let pick = ((0.08 + 0.35 * p.body.clamp(0.0, 1.0)) * period as f32) as usize;
            let mut burst = [0.0f32; LINE];
            for x in burst.iter_mut().take(period) {
                s += (1.0 - smooth) * (self.noise() - s);
                *x = s;
            }
            for i in 0..period {
                let shifted = if i >= pick { burst[i - pick] } else { 0.0 };
                self.line[i] = (burst[i] - shifted) * 0.9;
            }
            self.w = period;
        }
    }

    #[inline]
    fn render(&mut self, p: &SakuraParams, sr: f32) -> f32 {
        if self.fresh {
            self.start(p, sr);
        }
        let dt = 1.0 / sr;
        self.t += dt;
        // the scoop into the note: starts `bend` semitones off and arrives in ~90 ms
        let scoop = p.bend * (-self.t / 0.03).exp();
        // vibrato comes in after the note has settled
        let vib = p.vibrato * 0.35 * ((self.t - 0.25) / 0.4).clamp(0.0, 1.0) * (std::f32::consts::TAU * 5.2 * self.t).sin();
        let f = midi_hz(self.note) * 2f32.powf((scoop + vib) / 12.0);
        let decay = p.decay.clamp(0.1, 3.0);
        if self.released {
            self.rel *= (-dt / p.release.clamp(0.02, 5.0) * 4.6).exp();
        }
        let out = match p.kind {
            SakuraKind::Koto | SakuraKind::Shamisen => {
                let shamisen = p.kind == SakuraKind::Shamisen;
                let mut delay = sr / f;
                // sawari: the string touches the bridge, its length wobbles with its own swing (the buzz)
                if shamisen {
                    delay *= 1.0 - p.breath.clamp(0.0, 1.0) * 0.03 * self.lp.abs().min(1.0);
                }
                let x = self.read(delay);
                // loop filter: brightness, and the loss per pass that makes the note ring `t60` seconds
                let t60 = if shamisen { 1.2 } else { 3.2 } * decay;
                let g = 10f32.powf(-3.0 / (t60 * f));
                let c = 0.25 + 0.7 * p.tone.clamp(0.0, 1.0);
                self.lp += c * (x - self.lp);
                self.line[self.w] = self.lp * g;
                self.w = (self.w + 1) % LINE;
                // the bachi's click on the shamisen
                let click = if shamisen && self.t < 0.004 { self.noise() * (1.0 - self.t / 0.004) * 0.6 } else { 0.0 };
                x + click
            }
            SakuraKind::Shakuhachi => {
                let attack = (self.t / 0.09).min(1.0);
                for k in 0..3 {
                    self.ph[k] = (self.ph[k] + f * (k + 1) as f32 * dt).fract();
                }
                let tau = std::f32::consts::TAU;
                let tone = p.tone.clamp(0.0, 1.0);
                let body = (tau * self.ph[0]).sin() + (0.12 + 0.25 * tone) * (tau * self.ph[1]).sin() + 0.08 * tone * (tau * self.ph[2]).sin();
                // breath: noise through a resonance at the note, and a puff at the start (muraiki)
                let n = self.noise();
                // state-variable band-pass at the note (bp1 low, bp2 band)
                let w = 2.0 * (std::f32::consts::PI * (f * 1.02).min(sr * 0.2) / sr).sin();
                let high = n - self.bp1 - 0.25 * self.bp2;
                self.bp2 += w * high;
                self.bp1 += w * self.bp2;
                let puff = (-self.t / 0.07).exp() * 0.5;
                let breath = p.breath.clamp(0.0, 1.0) * (0.18 * self.bp2.clamp(-6.0, 6.0) + puff * n);
                // a breath can't hold forever: slow fade
                let hold = (-self.t / (6.0 * decay)).exp();
                (body * 0.6 + breath) * attack * hold
            }
            SakuraKind::Bell => {
                let tau = std::f32::consts::TAU;
                let mut s = 0.0;
                for (k, &(ratio, level, ring)) in BELL.iter().enumerate() {
                    self.ph[k] = (self.ph[k] + f * ratio * dt).fract();
                    let life = 4.5 * decay * ring * (1.0 - 0.4 * p.tone.clamp(0.0, 1.0) * (k as f32 / 5.0));
                    s += (tau * self.ph[k]).sin() * level * (-self.t / life.max(0.05)).exp();
                }
                let strike = if self.t < 0.006 { self.noise() * (1.0 - self.t / 0.006) * 0.4 * p.tone } else { 0.0 };
                s * 0.45 + strike
            }
            SakuraKind::Taiko => {
                let tau = std::f32::consts::TAU;
                // the skin is struck tight and settles: pitch falls from 1.7x to the note in ~50 ms
                let fall = 1.0 + 0.7 * (-self.t / 0.05).exp();
                self.ph[0] = (self.ph[0] + f * fall * dt).fract();
                self.ph[1] = (self.ph[1] + f * 1.59 * fall * dt).fract();
                let life = 0.55 * decay;
                let membrane = (tau * self.ph[0]).sin() * (-self.t / life).exp()
                    + 0.35 * p.body.clamp(0.0, 1.0) * (tau * self.ph[1]).sin() * (-self.t / (life * 0.5)).exp();
                // the stick's thump: low noise for a few ms
                let n = self.noise();
                self.noise_lp += (0.08 + 0.4 * p.tone.clamp(0.0, 1.0)) * (n - self.noise_lp);
                let thump = self.noise_lp * (-self.t / 0.02).exp() * 1.4;
                membrane + thump
            }
        };
        // remove the DC a buzzing string can build up
        let y = out - self.dc_x + 0.995 * self.dc_y;
        self.dc_x = out;
        self.dc_y = y;
        let s = y * self.vel * self.rel;
        if self.released && self.rel < 1e-4 {
            self.active = false;
        }
        // a plucked or struck sound that has died out frees its voice even while the key is held
        self.level += 0.0005 * (y.abs() - self.level);
        if self.t > 0.3 && self.level < 2e-5 && p.kind != SakuraKind::Shakuhachi {
            self.active = false;
        }
        self.age = self.age.wrapping_add(1);
        s
    }
}

#[inline]
fn midi_hz(n: u8) -> f32 {
    440.0 * 2f32.powf((n as f32 - 69.0) / 12.0)
}

pub struct SakuraSynth {
    voices: Vec<Voice>,
    clock: u64,
}

impl Default for SakuraSynth {
    fn default() -> Self {
        Self::new()
    }
}

impl SakuraSynth {
    pub fn new() -> Self {
        SakuraSynth { voices: (0..VOICES).map(|i| Voice::new(0x9E37_79B9u32.wrapping_mul(i as u32 + 1))).collect(), clock: 0 }
    }

    pub fn note_on(&mut self, note: u8, vel: f32, end_tick: u64) {
        self.clock += 1;
        // the same key again restarts its own voice; else a free one; else the oldest
        let idx = self.voices.iter().position(|v| v.active && v.key == note)
            .or_else(|| self.voices.iter().position(|v| !v.active))
            .unwrap_or_else(|| (0..self.voices.len()).min_by_key(|&i| self.voices[i].end_tick).unwrap_or(0));
        let v = &mut self.voices[idx];
        v.active = true;
        v.key = note;
        v.vel = vel.clamp(0.0, 1.0);
        v.end_tick = end_tick;
        v.fresh = true;
        v.released = false;
        v.age = 0;
    }

    pub fn note_off(&mut self, note: u8) {
        for v in self.voices.iter_mut().filter(|v| v.active && v.key == note && !v.released) {
            v.released = true;
        }
    }

    pub fn release_due(&mut self, abs_tick: u64) {
        for v in self.voices.iter_mut().filter(|v| v.active && !v.released && v.end_tick <= abs_tick) {
            v.released = true;
        }
    }

    pub fn release_all(&mut self) {
        for v in self.voices.iter_mut().filter(|v| v.active) {
            v.released = true;
        }
    }

    pub fn idle(&self) -> bool {
        self.voices.iter().all(|v| !v.active)
    }

    #[inline]
    pub fn render_sample(&mut self, p: &SakuraParams, sr: f32) -> f32 {
        let mut s = 0.0;
        for v in self.voices.iter_mut() {
            if v.active {
                s += v.render(p, sr);
            }
        }
        (s * p.volume.clamp(0.0, 1.5) * 0.5).clamp(-4.0, 4.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn play(kind: SakuraKind, note: u8, secs: f32) -> Vec<f32> {
        let p = SakuraParams::preset(kind);
        let mut s = SakuraSynth::new();
        s.note_on(note, 0.9, u64::MAX);
        let sr = 48000.0;
        (0..(secs * sr) as usize).map(|_| s.render_sample(&p, sr)).collect()
    }

    #[test]
    fn every_instrument_sounds_and_stays_finite() {
        for kind in SakuraKind::ALL {
            let x = play(kind, 57, 1.0);
            let peak = x.iter().fold(0.0f32, |m, v| m.max(v.abs()));
            assert!(x.iter().all(|v| v.is_finite()), "{kind:?} not finite");
            assert!(peak > 0.02, "{kind:?} too quiet: {peak}");
            assert!(peak < 2.5, "{kind:?} too loud: {peak}");
        }
    }

    #[test]
    fn koto_rings_at_its_note() {
        // the strongest autocorrelation lag over a piece of a koto A3 (220 Hz); zero crossings would count the harmonics too
        let x = play(SakuraKind::Koto, 57, 0.6);
        let tail = &x[9600..9600 + 4800];
        let corr = |lag: usize| tail.iter().zip(&tail[lag..]).map(|(a, b)| a * b).sum::<f32>();
        let lag = (60..600).max_by(|&a, &b| corr(a).total_cmp(&corr(b))).unwrap();
        let hz = 48000.0 / lag as f32;
        assert!((hz - 220.0).abs() < 12.0, "koto at {hz} Hz");
    }

    #[test]
    fn scale_snaps_to_nearest_note() {
        // A hirajoshi: A B C E F
        let s = SakuraScale::Hirajoshi;
        assert_eq!(s.snap(57, 9), 57); // A
        assert_eq!(s.snap(58, 9), 57); // A# -> A (lower of the two nearest)
        assert_eq!(s.snap(62, 9), 60); // D -> C
        assert_eq!(s.snap(63, 9), 64); // D# -> E
        assert_eq!(SakuraScale::Off.snap(61, 9), 61);
    }

    #[test]
    fn released_notes_end() {
        let p = SakuraParams::preset(SakuraKind::Shakuhachi);
        let mut s = SakuraSynth::new();
        s.note_on(69, 0.8, u64::MAX);
        for _ in 0..4800 { s.render_sample(&p, 48000.0); }
        s.note_off(69);
        for _ in 0..(48000 * 3) { s.render_sample(&p, 48000.0); }
        assert!(s.idle());
    }
}
