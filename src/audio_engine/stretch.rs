//! Time stretching: an audio clip keeps its place in the beat while its pitch or the tempo of the project changes.
//!
//! The sound is split into what rings and what hits (median filters over the spectrogram). The ringing part goes through a
//! phase vocoder whose partials stay locked to their peaks; the hits are copied over untouched and only the gaps between them
//! get longer or shorter. Both channels of a stereo sound are turned by the same phases, so the stereo picture stays.
//!
//! Stretched sounds are made in the background and kept here; the audio thread only looks them up.
use crate::arrangement::Clip;
use crate::project::{Project, SampleData};
use arc_swap::ArcSwapOption;
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

/// ---- the transform ----
struct Fft { n: usize, cos: Vec<f32>, sin: Vec<f32>, swap: Vec<(u32, u32)> }

impl Fft {
    fn new(n: usize) -> Self {
        let bits = n.trailing_zeros();
        let turn = |i: usize| std::f64::consts::TAU * i as f64 / n as f64;
        Fft {
            n,
            cos: (0..n / 2).map(|i| turn(i).cos() as f32).collect(),
            sin: (0..n / 2).map(|i| -turn(i).sin() as f32).collect(),
            swap: (0..n as u32).map(|i| (i, i.reverse_bits() >> (32 - bits))).filter(|(a, b)| a < b).collect(),
        }
    }

    /// In place; the inverse is the same with `re` and `im` swapped, times n.
    fn run(&self, re: &mut [f32], im: &mut [f32]) {
        for &(a, b) in &self.swap { re.swap(a as usize, b as usize); im.swap(a as usize, b as usize); }
        let mut half = 1;
        while half < self.n {
            let step = self.n / (2 * half);
            for start in (0..self.n).step_by(2 * half) {
                let (ra, rb) = re[start..start + 2 * half].split_at_mut(half);
                let (ia, ib) = im[start..start + 2 * half].split_at_mut(half);
                for k in 0..half {
                    let (c, s) = (self.cos[k * step], self.sin[k * step]);
                    let (tr, ti) = (rb[k] * c - ib[k] * s, rb[k] * s + ib[k] * c);
                    rb[k] = ra[k] - tr; ib[k] = ia[k] - ti;
                    ra[k] += tr; ia[k] += ti;
                }
            }
            half *= 2;
        }
    }
}

/// Spectrum of one window of the sound: middle and side, bins 0..=n/2, as (re, im).
#[derive(Clone, Default)]
struct Frame { mid: Vec<[f32; 2]>, side: Vec<[f32; 2]> }

struct Stft { fft: Fft, window: Vec<f32>, re: Vec<f32>, im: Vec<f32> }

impl Stft {
    fn new(n: usize) -> Self {
        let window = (0..n).map(|i| (0.5 - 0.5 * (std::f64::consts::TAU * i as f64 / n as f64).cos()) as f32).collect();
        Stft { fft: Fft::new(n), window, re: vec![0.0; n], im: vec![0.0; n] }
    }

    /// The window that starts at `at` (it may hang over both ends of the sound).
    fn read(&mut self, sound: &Sound, at: i64, out: &mut Frame) {
        let n = self.fft.n;
        let get = |channel: &[f32], i: usize| usize::try_from(at + i as i64).ok().and_then(|i| channel.get(i)).copied().unwrap_or(0.0);
        for i in 0..n {
            self.re[i] = get(&sound.mid, i) * self.window[i];
            self.im[i] = if sound.side.is_empty() { 0.0 } else { get(&sound.side, i) * self.window[i] };
        }
        self.fft.run(&mut self.re, &mut self.im);
        out.mid.resize(n / 2 + 1, [0.0; 2]);
        out.side.resize(if sound.side.is_empty() { 0 } else { n / 2 + 1 }, [0.0; 2]);
        // two real signals in one complex transform
        for k in 0..=n / 2 {
            let (a, b) = (k, (n - k) % n);
            let (ar, ai, br, bi) = (self.re[a], self.im[a], self.re[b], self.im[b]);
            out.mid[k] = [(ar + br) * 0.5, (ai - bi) * 0.5];
            if let Some(side) = out.side.get_mut(k) { *side = [(ai + bi) * 0.5, (br - ar) * 0.5]; }
        }
    }

    /// Adds the window back into `sound` at `at`.
    fn write(&mut self, frame: &Frame, at: i64, sound: &mut Sound) {
        let n = self.fft.n;
        for k in 0..=n / 2 {
            let [mr, mi] = frame.mid[k];
            let [sr, si] = frame.side.get(k).copied().unwrap_or_default();
            // swapped on purpose: this makes the transform the inverse one
            self.im[k] = mr - si; self.re[k] = mi + sr;
            if k > 0 && k < n / 2 { self.im[n - k] = mr + si; self.re[n - k] = sr - mi; }
        }
        self.fft.run(&mut self.re, &mut self.im);
        let scale = 1.0 / n as f32;
        for i in 0..n {
            let Ok(to) = usize::try_from(at + i as i64) else { continue };
            if to >= sound.mid.len() { break; }
            sound.mid[to] += self.im[i] * self.window[i] * scale;
            if let Some(side) = sound.side.get_mut(to) { *side += self.re[i] * self.window[i] * scale; }
        }
    }
}

/// ---- the sound ----
#[derive(Clone, Default)]
struct Sound { mid: Vec<f32>, side: Vec<f32> }

impl Sound {
    fn silent(like: &Sound, len: usize) -> Sound { Sound { mid: vec![0.0; len], side: vec![0.0; if like.side.is_empty() { 0 } else { len }] } }
    fn each(&mut self, with: &Sound, f: impl Fn(&mut f32, f32)) {
        for (a, b) in self.mid.iter_mut().zip(&with.mid) { f(a, *b); }
        for (a, b) in self.side.iter_mut().zip(&with.side) { f(a, *b); }
    }
}

const MEDIAN: usize = 17;

fn median(values: &mut [f32; MEDIAN]) -> f32 { *values.select_nth_unstable_by(MEDIAN / 2, f32::total_cmp).1 }

/// The hits of a sound: what is wide in frequency and short in time. The rest of the sound is what rings.
fn hits(sound: &Sound, rate: u32) -> Sound {
    let n = if rate > 60000 { 2048 } else { 1024 };
    let hop = n / 4;
    let mut stft = Stft::new(n);
    let mut out = Sound::silent(sound, sound.mid.len());
    let frames = sound.mid.len() / hop + 5;
    let place = |frame: usize| (frame * hop) as i64 - (n - hop) as i64;
    let mut ring: VecDeque<(Frame, Vec<f32>)> = VecDeque::new();
    let reach = MEDIAN / 2;
    let mut line = Vec::new();
    for now in 0..frames {
        while ring.len() < MEDIAN {
            // the ring is centred on `now`; the first one starts with frames before the sound, which are silent
            let index = now as i64 - reach as i64 + ring.len() as i64;
            let mut frame = Frame::default();
            stft.read(sound, if index < 0 { -(4 * n as i64) } else { place(index as usize) }, &mut frame);
            let power = (0..=n / 2).map(|k| {
                let [a, b] = frame.mid[k];
                let [c, d] = frame.side.get(k).copied().unwrap_or_default();
                a * a + b * b + c * c + d * d
            }).collect();
            ring.push_back((frame, power));
        }
        line.clear();
        line.extend_from_slice(&ring[reach].1);
        let (mut frame, _) = ring[reach].clone();
        for k in 0..=n / 2 {
            let mut time = [0.0; MEDIAN];
            for (value, (_, power)) in time.iter_mut().zip(&ring) { *value = power[k]; }
            let mut tone = [0.0; MEDIAN];
            // near the ends the window stays inside, so that a bass note does not look as if it were wide
            let first = k.saturating_sub(reach).min(n / 2 + 1 - MEDIAN);
            tone.copy_from_slice(&line[first..first + MEDIAN]);
            let (rings, strikes) = (median(&mut time), median(&mut tone));
            // the deep bass always rings: its waves are longer than this window can tell apart
            let deep = ((k as f32 * rate as f32 / n as f32 - 120.0) / 120.0).clamp(0.0, 1.0);
            let share = deep * strikes * strikes / (strikes * strikes + rings * rings + 1e-24);
            for part in [frame.mid.get_mut(k), frame.side.get_mut(k)].into_iter().flatten() { part[0] *= share; part[1] *= share; }
        }
        stft.write(&frame, place(now), &mut out);
        ring.pop_front();
    }
    for value in out.mid.iter_mut().chain(&mut out.side) { *value /= 1.5; }
    out
}

/// Where the hits start, in samples: all of them, and only the strong ones.
fn onsets(sound: &Sound, hits: &Sound, rate: u32) -> (Vec<usize>, Vec<usize>) {
    let block = (rate as usize / 400).max(16);
    let loud = |i: usize| hits.mid[i].powi(2) + hits.side.get(i).map_or(0.0, |s| s * s);
    let energy: Vec<f32> = (0..hits.mid.len() / block).map(|b| (b * block..(b + 1) * block).map(loud).sum::<f32>() / block as f32).collect();
    let top = energy.iter().copied().fold(0.0f32, f32::max);
    let (mut found, mut strong): (Vec<usize>, Vec<usize>) = (Vec::new(), Vec::new());
    for b in 0..energy.len() {
        let before = &energy[b.saturating_sub(12)..b];
        let usual = before.iter().sum::<f32>() / before.len().max(1) as f32;
        if energy[b] < top * 1e-5 || energy[b] < usual * 3.0 || (b > 0 && energy[b] < energy[b - 1] * 1.5) { continue; }
        let high = (b * block..((b + 2) * block).min(hits.mid.len())).map(loud).fold(0.0f32, f32::max);
        // the hits are known only to within a window: the exact place is where the sound itself jumps the most
        let edge = |i: usize| if i == 0 { sound.mid[0].powi(2) } else {
            (sound.mid[i] - sound.mid[i - 1]).powi(2) + sound.side.get(i).map_or(0.0, |s| (s - sound.side[i - 1]).powi(2))
        };
        let bit = (rate as usize / 2000).max(4);
        let first = (b * block).saturating_sub(bit * 4) / bit;
        let power: Vec<f32> = (first.saturating_sub(8)..(first + 60).min(sound.mid.len() / bit)).map(|p| (p * bit..(p + 1) * bit).map(edge).sum()).collect();
        let jump = |p: usize| power[p] - power[p.saturating_sub(8)..p].iter().sum::<f32>() / (p.min(8)).max(1) as f32;
        let steepest = (0..power.len()).map(jump).fold(0.0f32, f32::max);
        let lead = first.min(8);
        let Some(at) = (0..power.len()).find(|&p| jump(p) > steepest * 0.3) else { continue };
        let start = (first - lead + at) * bit;
        if found.last().is_none_or(|last| start > last + rate as usize / 28) {
            found.push(start);
            // strong: the whole sound gets louder, not only its top
            let part = |from: usize, to: usize| sound.mid[from.min(sound.mid.len())..to.min(sound.mid.len())].iter().map(|v| v * v).sum::<f32>();
            let span = rate as usize / 60;
            if high > top * 0.02 || part(start, start + span) > part(start.saturating_sub(span), start) * 2.5 { strong.push(start); }
        }
    }
    (found, strong)
}

/// Where every moment of the new sound comes from. Around a hit, from `pre` before it to `keep` after it, time runs as it did;
/// the rest of each gap makes up for it.
struct Map(Vec<(f64, f64)>);

impl Map {
    fn new(starts: &[usize], factor: f64, old_len: usize, new_len: usize, pre: f64, keep: f64) -> Map {
        // (new place, old place); between two points the way is straight
        let mut map = vec![(0.0f64, 0.0f64)];
        for (i, &start) in starts.iter().enumerate() {
            let before = start as f64 - if i > 0 { starts[i - 1] as f64 } else { 0.0 };
            let after = starts.get(i + 1).map_or(old_len, |next| *next) as f64 - start as f64;
            // a fifth of a gap is always left for the change
            let room = 0.8 * factor.min(1.0);
            let share = pre / (pre + keep);
            let (pre, keep) = (pre.min(before * room * share), keep.min(after * room * (1.0 - share)));
            let (start, to) = (start as f64, start as f64 * factor);
            for (new, old) in [(to - pre, start - pre), (to + keep, start + keep)] {
                let last = map[map.len() - 1];
                if new > last.0 && old >= last.1 { map.push((new, old)); }
            }
        }
        let last = map[map.len() - 1];
        map.push(((new_len as f64).max(last.0 + 1.0), (old_len as f64).max(last.1)));
        Map(map)
    }

    fn old(&self, new: f64) -> f64 {
        let part = self.0.partition_point(|point| point.0 <= new).clamp(1, self.0.len() - 1);
        let ((a, x), (b, y)) = (self.0[part - 1], self.0[part]);
        if new <= 0.0 { new } else { x + (new - a) * (y - x) / (b - a) }
    }
}

/// The hits at their new places, each one as it was.
fn move_hits(hits: &Sound, starts: &[usize], factor: f64, len: usize, rate: u32) -> Sound {
    const N: usize = 512;
    let hop = N / 2;
    let map = Map::new(starts, factor, hits.mid.len(), len, hop as f64, 0.07 * rate as f64);
    let mut out = Sound::silent(hits, len);
    for frame in 0..=len / hop + 1 {
        let to = (frame * hop) as f64;
        let from = map.old(to).round() as i64 - hop as i64;
        for i in 0..N {
            let (Ok(new), Ok(old)) = (usize::try_from(to as i64 - hop as i64 + i as i64), usize::try_from(from + i as i64)) else { continue };
            if new >= len || old >= hits.mid.len() { break; }
            let window = (0.5 - 0.5 * (std::f32::consts::TAU * i as f32 / N as f32).cos()).max(0.0);
            out.mid[new] += hits.mid[old] * window;
            if let Some(side) = out.side.get_mut(new) { *side += hits.side[old] * window; }
        }
    }
    out
}

/// The ringing part at its new length: a phase vocoder that measures how far every partial turns during one step.
fn stretch_tone(tone: &Sound, starts: &[usize], factor: f64, len: usize, rate: u32) -> Sound {
    let n = if rate > 60000 { 8192 } else { 4096 };
    let hop = n / 4;
    let mut stft = Stft::new(n);
    let mut out = Sound::silent(tone, len);
    let (mut here, mut before, mut last) = (Frame::default(), Frame::default(), Frame::default());
    let mut power = vec![0.0f32; n / 2 + 1];
    let map = Map::new(starts, factor, tone.mid.len(), len, n as f64 / 2.0, n as f64 / 2.0);
    let mut peaks: Vec<usize> = Vec::new();
    let half = (n / 2) as i64;
    for step in 0..=len / hop + 3 {
        let to = (step * hop) as i64 - hop as i64;
        let from = map.old(to as f64).round() as i64;
        stft.read(tone, from - half, &mut here);
        if step > 0 {
            stft.read(tone, from - hop as i64 - half, &mut before);
            for (k, value) in power.iter_mut().enumerate() {
                let [a, b] = here.mid[k];
                let [c, d] = here.side.get(k).copied().unwrap_or_default();
                *value = a * a + b * b + c * c + d * d;
            }
            peaks.clear();
            for k in 0..=n / 2 {
                let near = k.saturating_sub(2)..=(k + 2).min(n / 2);
                if power[k] > 0.0 && near.clone().all(|other| power[other] < power[k] || (other >= k && power[other] <= power[k])) { peaks.push(k); }
            }
            let mut from_bin = 0;
            for (i, &peak) in peaks.iter().enumerate() {
                // the bins around a peak belong to it, up to the quietest one between two peaks
                let to_bin = peaks.get(i + 1).map_or(n / 2 + 1, |&next| (peak..next).min_by(|a, b| power[*a].total_cmp(&power[*b])).unwrap_or(peak) + 1);
                let mut turn = [0.0f32; 2];
                let mut had = 0.0;
                for (past, now) in [(&last.mid, &before.mid), (&last.side, &before.side)] {
                    if let (Some([a, b]), Some([c, d])) = (past.get(peak), now.get(peak)) { turn[0] += a * c + b * d; turn[1] += b * c - a * d; had += a * a + b * b; }
                }
                let size = turn[0].hypot(turn[1]);
                // a partial that has just started keeps the phase of its attack
                let [c, s] = if size > 1e-20 && power[peak] < had * 6.0 { [turn[0] / size, turn[1] / size] } else { [1.0, 0.0] };
                for k in from_bin..to_bin {
                    for part in [here.mid.get_mut(k), here.side.get_mut(k)].into_iter().flatten() { *part = [part[0] * c - part[1] * s, part[0] * s + part[1] * c]; }
                }
                from_bin = to_bin;
            }
        }
        stft.write(&here, to - half, &mut out);
        std::mem::swap(&mut last, &mut here);
    }
    for value in out.mid.iter_mut().chain(&mut out.side) { *value /= 1.5; }
    out
}

/// Where the hits of a sound start, in samples.
pub fn hit_starts(source: &SampleData) -> Vec<usize> {
    let sound = Sound { mid: source.mono.clone(), side: source.side.clone().unwrap_or_default() };
    let strikes = hits(&sound, source.rate);
    onsets(&sound, &strikes, source.rate).1
}

/// The same sound, `factor` times as long, at the same pitch.
pub fn stretch(source: &SampleData, factor: f64) -> SampleData {
    let len = (source.mono.len() as f64 * factor).round().max(2.0) as usize;
    let sound = Sound { mid: source.mono.clone(), side: source.side.clone().unwrap_or_default() };
    let strikes = hits(&sound, source.rate);
    let (starts, strong) = onsets(&sound, &strikes, source.rate);
    let mut tone = sound;
    tone.each(&strikes, |value, hit| *value -= hit);
    let mut out = stretch_tone(&tone, &strong, factor, len, source.rate);
    out.each(&move_hits(&strikes, &starts, factor, len, source.rate), |value, hit| *value += hit);
    SampleData { rate: source.rate, mono: out.mid, side: source.side.is_some().then_some(out.side) }
}

/// Tempo of a loop, 70 to 180 BPM: from a number in its name ("Loop 140bpm"), or else from how its hits repeat.
pub fn tempo(name: &str, source: &SampleData) -> Option<f32> {
    named_tempo(name).or_else(|| heard_tempo(source))
}

/// The number right before "bpm" in a file name.
pub fn named_tempo(name: &str) -> Option<f32> {
    let name = name.to_lowercase();
    let before = name[..name.find("bpm")?].trim_end_matches([' ', '_', '-']);
    let digits = before.len() - before.trim_end_matches(|c: char| c.is_ascii_digit()).len();
    before[before.len() - digits..].parse::<f32>().ok().filter(|bpm| (40.0..=300.0).contains(bpm))
}

fn heard_tempo(source: &SampleData) -> Option<f32> {
    let seconds = source.mono.len() as f64 / source.rate.max(1) as f64;
    if seconds < 1.0 { return None; }
    // how much louder the sound gets in every two hundredth of a second, low and high parts apart
    const STEPS: f64 = 200.0;
    let block = source.rate as f64 / STEPS;
    let count = (seconds.min(90.0) * STEPS) as usize;
    let mut low = 0.0f32;
    let smooth = 1.0 - (-std::f32::consts::TAU * 150.0 / source.rate as f32).exp();
    let mut before = [0.0f32; 2];
    let mut rise: Vec<f32> = Vec::with_capacity(count);
    for step in 0..count {
        let mut power = [1e-9f32; 2];
        for &value in source.mono.get((step as f64 * block) as usize..((step + 1) as f64 * block) as usize)? {
            low += (value - low) * smooth;
            power[0] += low * low;
            power[1] += (value - low) * (value - low);
        }
        let mut sum = 0.0;
        for (now, before) in power.iter().zip(&mut before) {
            let level = now.sqrt();
            sum += (level - *before).max(0.0);
            // falls slowly, so that the waves of a bass are not taken for hits
            *before = level.max(*before * 0.93);
        }
        rise.push(sum);
    }
    let usual = rise.iter().sum::<f32>() / rise.len() as f32;
    for value in &mut rise { *value -= usual; }
    let same: f32 = rise.iter().map(|v| v * v).sum();
    if same <= 1e-9 { return None; }
    // how well the sound repeats after `lag` steps
    let repeat = |lag: f64| -> f32 {
        let (whole, part) = (lag as usize, lag.fract() as f32);
        if whole + 1 >= rise.len() { return 0.0; }
        let sum: f32 = (0..rise.len() - whole - 1).map(|i| rise[i] * (rise[i + whole] * (1.0 - part) + rise[i + whole + 1] * part)).sum();
        sum / same * rise.len() as f32 / (rise.len() - whole) as f32
    };
    let score = |bpm: f64| {
        let beat = STEPS * 60.0 / bpm;
        let (mut total, mut weights) = (0.0, 0.0);
        for (beats, weight) in [(1.0, 0.7f32), (2.0, 0.8), (4.0, 1.3), (8.0, 1.2)] {
            if beat * beats < rise.len() as f64 * 0.75 { total += repeat(beat * beats) * weight; weights += weight; }
        }
        // between two tempos, one twice the other, the one nearer to 120 wins
        if weights > 0.0 { total / weights * (1.0 - 0.35 * (bpm / 120.0).log2().abs() as f32) } else { f32::MIN }
    };
    let best = (0..=440).map(|i| 70.0 + i as f64 * 0.25).map(|bpm| (bpm, score(bpm))).max_by(|a, b| a.1.total_cmp(&b.1))?;
    if best.1 < 0.05 { return None; }
    // a loop cut to whole bars tells its tempo exactly, if its hits agree
    let whole = [1.0, 2.0, 4.0, 8.0, 16.0, 32.0].iter().map(|bars| bars * 240.0 / seconds).filter(|bpm| (70.0..=180.0).contains(bpm))
        .map(|bpm| (bpm, score(bpm))).max_by(|a, b| a.1.total_cmp(&b.1)).filter(|whole| whole.1 > best.1 * 0.6);
    let bpm = whole.map_or(best.0, |whole| whole.0);
    Some(if (bpm - bpm.round()).abs() < 0.3 { bpm.round() } else { bpm } as f32)
}

/// ---- stretched sounds of the project ----
struct Ready { source: Arc<SampleData>, factor: u32, sound: Arc<SampleData> }

/// the factor is kept in ten-thousandths: half a millisecond in five seconds
const FINE: f64 = 10000.0;
static READY: ArcSwapOption<Vec<Arc<Ready>>> = ArcSwapOption::const_empty();
/// replaced lists wait here a little, so the audio thread is never the one that frees them
static OLD: Mutex<VecDeque<Arc<Vec<Arc<Ready>>>>> = Mutex::new(VecDeque::new());
static WANTED: Mutex<Vec<(Arc<SampleData>, u32)>> = Mutex::new(Vec::new());
static WORKING: AtomicBool = AtomicBool::new(false);

/// How many times longer the sound of a clip has to be before it is played at the speed of its pitch. None: as it is.
pub fn factor(project: &Project, clip: &Clip) -> Option<f64> {
    if !clip.audio || !clip.keep { return None; }
    let track = project.arrangement.tracks.get(clip.lane).map_or(0, |track| track.transpose);
    factor_of(clip.warp, project.bpm, track + clip.pitch as i32)
}

pub fn factor_of(warp: f32, bpm: f32, semitones: i32) -> Option<f64> {
    let bpm = bpm.max(20.0) as f64;
    let tempo = if warp > 0.0 { warp as f64 / bpm } else { 1.0 };
    let factor = (tempo * 2f64.powf(semitones as f64 / 12.0)).clamp(0.1, 10.0);
    Some((factor * FINE).round() / FINE).filter(|f| (f - 1.0).abs() > 1e-4)
}

/// The stretched sound if it is there. Safe on the audio thread.
pub fn ready(source: &Arc<SampleData>, factor: f64) -> Option<Arc<SampleData>> {
    let key = (factor * FINE).round() as u32;
    READY.load().as_ref()?.iter().find(|r| r.factor == key && Arc::ptr_eq(&r.source, source)).map(|r| Arc::clone(&r.sound))
}

fn wanted(project: &Project) -> Vec<(Arc<SampleData>, u32)> {
    let mut list: Vec<(Arc<SampleData>, u32)> = Vec::new();
    for clip in &project.arrangement.clips {
        let Some(data) = project.audio_pool.get(clip.pattern).and_then(|sound| sound.data.as_ref()) else { continue };
        let track = project.arrangement.tracks.get(clip.lane).map_or(0, |track| track.transpose);
        // every stretch between warp markers has a speed of its own
        for seg in clip.warp_segments(project.bpm).filter(|seg| clip.audio && seg.keep) {
            let Some(factor) = factor_of(seg.warp, project.bpm, track + clip.pitch as i32) else { continue };
            let key = (factor * FINE).round() as u32;
            if !list.iter().any(|(other, k)| *k == key && Arc::ptr_eq(other, data)) { list.push((Arc::clone(data), key)); }
        }
    }
    list
}

fn make(source: Arc<SampleData>, key: u32, keep: &[(Arc<SampleData>, u32)]) {
    let factor = key as f64 / FINE;
    if ready(&source, factor).is_some() { return; }
    let sound = Arc::new(stretch(&source, factor));
    let Ok(mut old) = OLD.lock() else { return };
    let mut list: Vec<Arc<Ready>> = READY.load().as_ref().map(|list| list.to_vec()).unwrap_or_default();
    list.push(Arc::new(Ready { source, factor: key, sound }));
    // sounds of other pitches stay for a while: the knob often comes back
    let mut spare = list.len().saturating_sub(keep.len() + 24);
    list.retain(|r| {
        let needed = spare == 0 || keep.iter().any(|(source, key)| *key == r.factor && Arc::ptr_eq(source, &r.source));
        if !needed { spare -= 1; }
        needed
    });
    old.extend(READY.swap(Some(Arc::new(list))));
    while old.len() > 4 { old.pop_front(); }
}

/// Makes what the clips of the project need, in the background. Call after every edit; it costs nothing when all is there.
pub fn prepare(project: &Project) {
    let list = wanted(project);
    let missing = list.iter().any(|(source, key)| ready(source, *key as f64 / FINE).is_none());
    let Ok(mut wanted) = WANTED.lock() else { return };
    *wanted = list;
    if !missing || WORKING.swap(true, Ordering::AcqRel) { return; }
    drop(wanted);
    // a page has no threads of its own
    if cfg!(target_arch = "wasm32") { prepare_now(project); WORKING.store(false, Ordering::Release); return; }
    let started = std::thread::Builder::new().name("winteria-stretch".into()).spawn(|| loop {
        let next = {
            let Ok(list) = WANTED.lock() else { return };
            let next = list.iter().find(|(source, key)| ready(source, *key as f64 / FINE).is_none()).cloned();
            // under the lock, so that a request that comes now starts a new worker
            let Some(next) = next else { WORKING.store(false, Ordering::Release); return };
            (next, list.clone())
        };
        make(next.0 .0, next.0 .1, &next.1);
    });
    if started.is_err() { WORKING.store(false, Ordering::Release); }
}

/// True while a sound is being stretched.
pub fn working() -> bool { WORKING.load(Ordering::Relaxed) }

/// The same, but waits for it: an export must not start with sounds that are not there yet.
pub fn prepare_now(project: &Project) {
    let list = wanted(project);
    for (source, key) in &list { make(Arc::clone(source), *key, &list); }
}

/// The sound a clip really plays and how many times longer it is than the file. Waits when it has to be made.
pub fn sound_of(project: &Project, clip: &Clip) -> Option<(Arc<SampleData>, f64)> {
    let source = project.audio_pool.get(clip.pattern)?.data.as_ref()?;
    let Some(factor) = factor(project, clip) else { return Some((Arc::clone(source), 1.0)) };
    if ready(source, factor).is_none() { make(Arc::clone(source), (factor * FINE).round() as u32, &wanted(project)); }
    Some((ready(source, factor)?, factor))
}
