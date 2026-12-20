//! Effects & filters: state-variable filter, saturator, limiter, stereo delay.
use std::f32::consts::PI;
use crate::audio_engine::fastmath::Fast;

/// Cytomic state-variable filter.
#[derive(Clone, Copy, Default)]
pub struct Svf {
    ic1: f32,
    ic2: f32,
    fc: f32,
    g: f32,
}

impl Svf {
    /// returns (low, high). `res` in 0..1.
    #[inline]
    pub fn process(&mut self, x: f32, cutoff: f32, res: f32, sr: f32) -> (f32, f32) {
        let fc = cutoff.clamp(10.0, sr * 0.45);
        // tan() is expensive: only recompute when the cutoff moved by more than 0.2 %
        if (fc - self.fc).abs() > self.fc * 0.002 {
            self.fc = fc;
            self.g = (PI * fc / sr).ftan();
        }
        let g = self.g;
        let k = 2.0 - 1.95 * res.clamp(0.0, 1.0);
        let a1 = 1.0 / (1.0 + g * (g + k));
        let a2 = g * a1;
        let a3 = g * a2;
        let v3 = x - self.ic2;
        let v1 = a1 * self.ic1 + a2 * v3;
        let v2 = self.ic2 + a2 * self.ic1 + a3 * v3;
        self.ic1 = 2.0 * v1 - self.ic1;
        self.ic2 = 2.0 * v2 - self.ic2;
        (v2, x - k * v1 - v2)
    }
    pub fn reset(&mut self) {
        *self = Svf::default();
    }
}

/// 2x oversampling around a waveshaper (distortion, saturation, clipping): the curve runs at twice the rate, so the
/// overtones it makes above half the sample rate are filtered away instead of folding back as harsh aliasing.
/// Up: a 4-point midpoint between samples; down: the 7-tap half-band [-1 0 9 16 9 0 -1] / 32. The sound comes out
/// 3 samples late; `run` gives the dry input delayed the same, for the dry/wet mix.
#[derive(Clone, Copy)]
pub struct Os2 {
    x: [f32; 4],
    d: [f32; 8],
}

impl Os2 {
    pub const fn new() -> Self { Os2 { x: [0.0; 4], d: [0.0; 8] } }

    /// (shaped, dry), both 3 samples late
    #[inline]
    pub fn run(&mut self, input: f32, f: impl Fn(f32) -> f32) -> (f32, f32) {
        let x = &mut self.x;
        x.copy_within(1..4, 0);
        x[3] = input;
        let mid = (-x[0] + 9.0 * x[1] + 9.0 * x[2] - x[3]) * (1.0 / 16.0);
        let d = &mut self.d;
        d.copy_within(2..8, 0);
        d[6] = f(mid);
        d[7] = f(x[2]);
        // d[3] holds the shaped x[0]; the even taps around it are zero in a half-band
        let y = (-d[0] + 9.0 * d[2] + 16.0 * d[3] + 9.0 * d[4] - d[6]) * (1.0 / 32.0);
        (y, x[0])
    }
}

/// Normalised tanh saturation. `drive` >= 1.
#[inline]
pub fn saturate(x: f32, drive: f32) -> f32 {
    let d = drive.max(1.0);
    (x * d).ftanh() / d.ftanh()
}

/// Look-ahead peak limiter: the signal is delayed by ~2 ms while the gain is lowered smoothly *before* a
/// peak arrives, so there is no hard clipping and no gain "zipper" distortion.
pub struct Limiter {
    buf: Vec<[f32; 2]>,
    pos: usize,
    gain: f32,
    sr: f32,
    att: f32,
    rel: f32,
    /// the loudest sample inside the window, and how many samples ago it came in (the window is scanned again only
    /// when that one leaves it)
    peak: f32,
    peak_age: usize,
}

const LOOKAHEAD: usize = 96;

impl Limiter {
    pub fn new() -> Self {
        Limiter { buf: vec![[0.0; 2]; LOOKAHEAD], pos: 0, gain: 1.0, sr: 0.0, att: 0.0, rel: 0.0, peak: 0.0, peak_age: 0 }
    }
    /// Takes over the sound that is inside `other`, without allocating.
    pub fn copy_from(&mut self, other: &Limiter) {
        self.buf.copy_from_slice(&other.buf);
        (self.pos, self.gain, self.sr, self.att, self.rel) = (other.pos, other.gain, other.sr, other.att, other.rel);
        (self.peak, self.peak_age) = (other.peak, other.peak_age);
    }
    #[inline]
    pub fn process(&mut self, l: f32, r: f32, sr: f32) -> (f32, f32) {
        // -0.9 dBFS: headroom for inter-sample peaks after Bluetooth / AAC / MP3 encoding
        let ceiling = 0.9;
        self.buf[self.pos] = [l, r];
        // loudest sample inside the look-ahead window
        let level = l.abs().max(r.abs());
        if level >= self.peak {
            (self.peak, self.peak_age) = (level, 0);
        } else {
            self.peak_age += 1;
            if self.peak_age >= LOOKAHEAD {
                // the loudest one has left the window: find the next, and how old it is
                (self.peak, self.peak_age) = (0.0, 0);
                for age in 0..LOOKAHEAD {
                    let s = self.buf[(self.pos + LOOKAHEAD - age) % LOOKAHEAD];
                    let v = s[0].abs().max(s[1].abs());
                    if v > self.peak { (self.peak, self.peak_age) = (v, age); }
                }
            }
        }
        let peak = self.peak;
        let target = if peak > ceiling { ceiling / peak } else { 1.0 };
        if sr != self.sr {
            self.sr = sr;
            self.att = 1.0 - (-1.0 / (0.0005 * sr)).exp();
            self.rel = 1.0 - (-1.0 / (0.12 * sr)).exp();
        }
        self.gain += (target - self.gain) * if target < self.gain { self.att } else { self.rel };
        self.pos = (self.pos + 1) % LOOKAHEAD;
        let d = self.buf[self.pos]; // oldest sample = input delayed by LOOKAHEAD-1 samples
        // safety net: smooth saturation instead of a hard clip if a peak still gets through
        let sat = |x: f32| if x.abs() > 0.97 { x.signum() * (0.97 + 0.03 * ((x.abs() - 0.97) * 8.0).ftanh()) } else { x };
        (sat(d[0] * self.gain), sat(d[1] * self.gain))
    }
}

/// "Punch" on the master, for beats that still hit on cheap earbuds and phone speakers:
/// - psychoacoustic bass: harmonics of everything under ~110 Hz are added at 90–360 Hz, so the ear rebuilds an 808 the
///   earbud cannot play;
/// - mono low end under 120 Hz;
/// - a soft clipper that rounds kick / 808 peaks off before the limiter (louder without the limiter pumping).
/// `amount` 0 = off (bit-exact bypass), 1 = max.
#[derive(Default)]
pub struct Punch {
    side_hp_a: Svf,
    side_hp_b: Svf,
    low_a: Svf,
    low_b: Svf,
    band_hp: Svf,
    band_lp: Svf,
}

impl Punch {
    pub fn new() -> Self {
        Punch::default()
    }

    #[inline]
    pub fn process(&mut self, l: f32, r: f32, amount: f32, sr: f32) -> (f32, f32) {
        if amount <= 0.0 {
            return (l, r);
        }
        let amount = amount.min(1.0);
        let mut mid = (l + r) * 0.5;
        let mut side = (l - r) * 0.5;
        // mono below 120 Hz: the side signal goes through a 24 dB/oct high-pass
        let (_, side_hp) = self.side_hp_a.process(side, 120.0, 0.0, sr);
        let (_, side_hp) = self.side_hp_b.process(side_hp, 120.0, 0.0, sr);
        side = side_hp;
        // psychoacoustic bass: even (|x|) and odd (tanh) harmonics of the low band, kept to 90–360 Hz
        let (low, _) = self.low_a.process(mid, 110.0, 0.0, sr);
        let (low, _) = self.low_b.process(low, 110.0, 0.0, sr);
        let harmonics = low.abs() * 1.6 + ((low * 4.0).ftanh() / 4.0 - low) * 2.5;
        let (_, above) = self.band_hp.process(harmonics, 90.0, 0.0, sr);
        let (band, _) = self.band_lp.process(above, 360.0, 0.0, sr);
        mid += band * 1.8 * amount;
        // soft clipper: a little drive, then peaks above the knee are rounded off (never above 1.0)
        let drive = 1.0 + 0.5 * amount;
        let clip = |x: f32| {
            let x = x * drive;
            let knee = 0.72;
            let a = x.abs();
            if a <= knee { x } else { x.signum() * (knee + (1.0 - knee) * ((a - knee) / (1.0 - knee)).ftanh()) }
        };
        (clip(mid + side), clip(mid - side))
    }
}

/// Ping-pong stereo delay. Buffer is allocated once at construction.
pub struct Delay {
    buf: Vec<[f32; 2]>,
    w: usize,
}

impl Delay {
    pub fn new(sr: f32) -> Self {
        Delay { buf: vec![[0.0; 2]; (sr * 4.0) as usize + 8], w: 0 }
    }
    #[inline]
    pub fn process(&mut self, l: f32, r: f32, delay_samples: f32, feedback: f32) -> (f32, f32) {
        let len = self.buf.len();
        let d = (delay_samples as usize).clamp(1, len - 1);
        let rd = (self.w + len - d) % len;
        let [dl, dr] = self.buf[rd];
        self.buf[self.w] = [l + dr * feedback, r + dl * feedback];
        self.w = (self.w + 1) % len;
        (dl, dr)
    }
}

/// Feed-forward stereo-linked compressor (peak detector, 5 ms attack / 140 ms release).
pub struct Compressor {
    env: f32,
    sr: f32,
    att: f32,
    rel: f32,
}

impl Compressor {
    pub fn new() -> Self {
        Compressor { env: 0.0, sr: 0.0, att: 0.0, rel: 0.0 }
    }
    /// Returns the processed pair and the current gain reduction in dB (>= 0).
    #[inline]
    pub fn process(&mut self, l: f32, r: f32, threshold_db: f32, ratio: f32, makeup_db: f32, sr: f32) -> (f32, f32, f32) {
        let lvl = l.abs().max(r.abs());
        if sr != self.sr {
            self.sr = sr;
            self.att = 1.0 - (-1.0 / (0.005 * sr)).exp();
            self.rel = 1.0 - (-1.0 / (0.14 * sr)).exp();
        }
        self.env += (lvl - self.env) * if lvl > self.env { self.att } else { self.rel };
        let db = 20.0 * self.env.max(1e-6).flog10();
        let over = db - threshold_db;
        let gr = if over > 0.0 { over * (1.0 - 1.0 / ratio.max(1.0)) } else { 0.0 };
        let g = ((makeup_db - gr) * (std::f32::consts::LN_10 / 20.0)).fexp();
        (l * g, r * g, gr)
    }
}

/// RBJ biquad (direct form I), used as low / high shelf.
#[derive(Clone, Copy, Default)]
pub struct Biquad {
    b0: f32,
    b1: f32,
    b2: f32,
    a1: f32,
    a2: f32,
    x1: f32,
    x2: f32,
    y1: f32,
    y2: f32,
}

impl Biquad {
    fn set(&mut self, b0: f32, b1: f32, b2: f32, a0: f32, a1: f32, a2: f32) {
        self.b0 = b0 / a0;
        self.b1 = b1 / a0;
        self.b2 = b2 / a0;
        self.a1 = a1 / a0;
        self.a2 = a2 / a0;
    }
    /// How much the filter lifts or cuts a frequency, in dB (for drawing its curve).
    pub fn gain_at(&self, freq: f32, sr: f32) -> f32 {
        let w = std::f32::consts::TAU * freq / sr;
        let power = |k0: f32, k1: f32, k2: f32| {
            let re = k0 + k1 * w.cos() + k2 * (2.0 * w).cos();
            let im = k1 * w.sin() + k2 * (2.0 * w).sin();
            re * re + im * im
        };
        10.0 * (power(self.b0, self.b1, self.b2) / power(1.0, self.a1, self.a2).max(1e-12)).max(1e-12).log10()
    }
    pub fn low_shelf(&mut self, freq: f32, gain_db: f32, sr: f32) {
        let a = 10f32.powf(gain_db / 40.0);
        let w = std::f32::consts::TAU * freq / sr;
        let (s, c) = (w.sin(), w.cos());
        let alpha = s / 2.0 * std::f32::consts::SQRT_2;
        let t = 2.0 * a.sqrt() * alpha;
        self.set(
            a * ((a + 1.0) - (a - 1.0) * c + t),
            2.0 * a * ((a - 1.0) - (a + 1.0) * c),
            a * ((a + 1.0) - (a - 1.0) * c - t),
            (a + 1.0) + (a - 1.0) * c + t,
            -2.0 * ((a - 1.0) + (a + 1.0) * c),
            (a + 1.0) + (a - 1.0) * c - t,
        );
    }
    /// peaking EQ band
    pub fn peak(&mut self, freq: f32, gain_db: f32, q: f32, sr: f32) {
        let a = 10f32.powf(gain_db / 40.0);
        let w = std::f32::consts::TAU * freq / sr;
        let (s, c) = (w.sin(), w.cos());
        let alpha = s / (2.0 * q.max(0.1));
        self.set(1.0 + alpha * a, -2.0 * c, 1.0 - alpha * a, 1.0 + alpha / a, -2.0 * c, 1.0 - alpha / a);
    }
    pub fn high_shelf(&mut self, freq: f32, gain_db: f32, sr: f32) {
        let a = 10f32.powf(gain_db / 40.0);
        let w = std::f32::consts::TAU * freq / sr;
        let (s, c) = (w.sin(), w.cos());
        let alpha = s / 2.0 * std::f32::consts::SQRT_2;
        let t = 2.0 * a.sqrt() * alpha;
        self.set(
            a * ((a + 1.0) + (a - 1.0) * c + t),
            -2.0 * a * ((a - 1.0) + (a + 1.0) * c),
            a * ((a + 1.0) + (a - 1.0) * c - t),
            (a + 1.0) - (a - 1.0) * c + t,
            2.0 * ((a - 1.0) - (a + 1.0) * c),
            (a + 1.0) - (a - 1.0) * c - t,
        );
    }
    /// Boost of the filter at `hz`, dB.
    pub fn response_db(&self, hz: f32, sr: f32) -> f32 {
        let w = std::f64::consts::TAU * hz as f64 / sr as f64;
        let part = |a: f32, b: f32, c: f32| {
            let (a, b, c) = (a as f64, b as f64, c as f64);
            (a + b * w.cos() + c * (2.0 * w).cos()).powi(2) + (b * w.sin() + c * (2.0 * w).sin()).powi(2)
        };
        (10.0 * (part(self.b0, self.b1, self.b2) / part(1.0, self.a1, self.a2)).log10()) as f32
    }
    #[inline]
    pub fn process(&mut self, x: f32) -> f32 {
        let y = self.b0 * x + self.b1 * self.x1 + self.b2 * self.x2 - self.a1 * self.y1 - self.a2 * self.y2;
        self.x2 = self.x1;
        self.x1 = x;
        self.y2 = self.y1;
        self.y1 = y;
        y
    }
}

#[cfg(test)]
mod limiter_tests {
    use super::*;

    /// the window peak that is kept up to date gives the same sound as looking at the whole window every sample
    #[test]
    fn running_peak_matches_full_scan() {
        let mut fast = Limiter::new();
        let mut buf = vec![[0.0f32; 2]; LOOKAHEAD];
        let (mut pos, mut gain, sr) = (0usize, 1.0f32, 48000.0f32);
        let att = 1.0 - (-1.0 / (0.0005 * sr)).exp();
        let rel = 1.0 - (-1.0 / (0.12 * sr)).exp();
        let mut seed = 12345u32;
        for n in 0..20000 {
            seed ^= seed << 13; seed ^= seed >> 17; seed ^= seed << 5;
            let burst = if (n / 700) % 3 == 0 { 2.5 } else { 0.4 };
            let l = ((seed % 2000) as f32 / 1000.0 - 1.0) * burst;
            let r = (((seed >> 11) % 2000) as f32 / 1000.0 - 1.0) * burst * 0.7;
            let got = fast.process(l, r, sr);
            buf[pos] = [l, r];
            let peak = buf.iter().fold(0.0f32, |m, s| m.max(s[0].abs()).max(s[1].abs()));
            let target = if peak > 0.9 { 0.9 / peak } else { 1.0 };
            gain += (target - gain) * if target < gain { att } else { rel };
            pos = (pos + 1) % LOOKAHEAD;
            let d = buf[pos];
            let sat = |x: f32| if x.abs() > 0.97 { x.signum() * (0.97 + 0.03 * ((x.abs() - 0.97) * 8.0).ftanh()) } else { x };
            assert_eq!(got, (sat(d[0] * gain), sat(d[1] * gain)), "sample {n}");
        }
    }
}

#[cfg(test)]
mod punch_tests {
    use super::*;

    /// energy of `x` at `hz` (one DFT bin)
    fn bin(x: &[f32], hz: f32, sr: f32) -> f32 {
        let (mut re, mut im) = (0.0f64, 0.0f64);
        for (n, v) in x.iter().enumerate() {
            let w = std::f64::consts::TAU * hz as f64 * n as f64 / sr as f64;
            re += *v as f64 * w.cos();
            im += *v as f64 * w.sin();
        }
        ((re * re + im * im).sqrt() / x.len() as f64) as f32
    }

    #[test]
    fn punch_off_is_a_bypass() {
        let mut p = Punch::new();
        for n in 0..1000 {
            let x = (n as f32 * 0.01).sin() * 0.9;
            assert_eq!(p.process(x, -x, 0.0, 48000.0), (x, -x));
        }
    }

    #[test]
    fn punch_makes_a_sub_808_audible_above_90_hz_and_stays_under_full_scale() {
        let sr = 48000.0;
        let mut p = Punch::new();
        // a 45 Hz "808": earbuds barely play it, its 2nd / 3rd harmonics (90 / 135 Hz) they do
        let dry: Vec<f32> = (0..sr as usize).map(|n| (std::f32::consts::TAU * 45.0 * n as f32 / sr).sin() * 0.8).collect();
        let wet: Vec<f32> = dry.iter().map(|&x| p.process(x, x, 0.6, sr).0).collect();
        let tail = &wet[4800..];
        let dry_tail = &dry[4800..];
        assert!(bin(tail, 135.0, sr) > 10.0 * bin(dry_tail, 135.0, sr).max(1e-6), "no 3rd harmonic added");
        assert!(bin(tail, 90.0, sr) > 0.01, "no 2nd harmonic added");
        assert!(wet.iter().all(|v| v.is_finite() && v.abs() <= 1.0));
    }

    #[test]
    fn punch_folds_the_low_end_to_mono() {
        let sr = 48000.0;
        let mut p = Punch::new();
        let mut diff = 0.0f32;
        for n in 0..48000 {
            let x = (std::f32::consts::TAU * 50.0 * n as f32 / sr).sin() * 0.3;
            let (l, r) = p.process(x, -x, 0.6, sr); // pure side signal at 50 Hz
            if n > 9600 { diff = diff.max((l - r).abs()); }
        }
        assert!(diff < 0.1, "side bass still {diff}");
    }
}

#[cfg(test)]
mod os_tests {
    use super::Os2;

    /// level of one frequency in a signal (a single DFT bin)
    fn level(x: &[f32], freq: f32, sr: f32) -> f32 {
        let (mut re, mut im) = (0.0f64, 0.0f64);
        for (i, v) in x.iter().enumerate() {
            let p = std::f64::consts::TAU * f64::from(freq) * i as f64 / f64::from(sr);
            re += f64::from(*v) * p.cos();
            im += f64::from(*v) * p.sin();
        }
        ((re * re + im * im).sqrt() * 2.0 / x.len() as f64) as f32
    }

    #[test]
    fn oversampling_keeps_the_sound_and_cuts_aliasing() {
        let sr = 48000.0;
        let n = 48000;
        // a straight line through: the same sound 3 samples late, the dry part exactly so
        let mut os = Os2::new();
        let sine = |f: f32, i: usize| (std::f32::consts::TAU * f * i as f32 / sr).sin();
        let mut worst = 0.0f32;
        for i in 0..n {
            let (y, dry) = os.run(sine(1000.0, i), |v| v);
            if i >= 3 {
                assert_eq!(dry, sine(1000.0, i - 3));
                worst = worst.max((y - dry).abs());
            }
        }
        assert!(worst < 0.01, "a 1 kHz tone passes unchanged ({worst})");
        // a hard clip of 7 kHz: its 5th overtone (35 kHz) folds back to 13 kHz without oversampling
        let clip = |v: f32| (v * 4.0).clamp(-1.0, 1.0);
        let plain: Vec<f32> = (0..n).map(|i| clip(sine(7000.0, i))).collect();
        let mut os = Os2::new();
        let over: Vec<f32> = (0..n).map(|i| os.run(sine(7000.0, i), clip).0).collect();
        let (a, b) = (level(&plain, 13000.0, sr), level(&over, 13000.0, sr));
        assert!(b < a * 0.6, "aliasing at 13 kHz: {a} plain, {b} oversampled");
        assert!(level(&over, 7000.0, sr) > level(&plain, 7000.0, sr) * 0.8, "the tone itself stays");
    }
}
