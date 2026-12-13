//! Listening correction between the engine and the speakers: ten band EQ, bass boost and a headphone profile.
//! Only the live output goes through it. Exports, bounces and the meters never hear it, so a mix stays what it is.
use crate::effects::{Biquad, Limiter};
use arc_swap::ArcSwapOption;
use serde::{Deserialize, Serialize};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

pub const FREQUENCIES: [f32; 10] = [32.0, 64.0, 125.0, 250.0, 500.0, 1000.0, 2000.0, 4000.0, 8000.0, 16000.0];
pub const BAND_DB: f32 = 12.0;
pub const BASS_DB: f32 = 8.0;
const BASS_HZ: f32 = 80.0;
const FILE: &str = "monitor.json";
/// headphone profile, EQ bands, bass boost
const FILTERS: usize = 10 + 10 + 1;

/// Name, EQ bands and the bass boost of every ready-made sound.
pub const PRESETS: [(&str, [f32; 10], f32); 9] = [
    ("Ровно", [0.0; 10], 0.0),
    ("Студия · панч", [3.0, 5.0, 3.0, -2.0, -1.0, 0.0, 1.5, 1.0, -1.0, -1.5], 0.0),
    ("Студия · саб", [8.0, 6.0, 2.0, -2.0, -1.0, 0.0, 0.0, 1.0, 0.0, -1.0], 0.0),
    ("Razer · музыка", [0.0, 0.0, -0.5, -1.0, 0.0, 0.5, 1.0, 0.0, -1.0, -1.0], 3.0),
    ("Глубокий бас", [9.0, 7.0, 5.0, 2.0, 0.0, -1.0, -1.0, 0.0, 1.0, 2.0], 0.0),
    ("Вокал", [-3.0, -2.0, -1.0, 1.0, 3.0, 5.0, 4.0, 2.0, 0.0, -2.0], 0.0),
    ("Кино", [6.0, 5.0, 3.0, 0.0, -2.0, -1.0, 2.0, 4.0, 3.0, 2.0], 0.0),
    ("Электроника", [6.0, 5.0, 2.0, 0.0, -2.0, 1.0, 3.0, 4.0, 5.0, 4.0], 0.0),
    ("Мягкий верх", [2.0, 2.0, 1.0, 0.0, 0.0, -1.0, -2.0, -4.0, -6.0, -8.0], 0.0),
];

#[derive(Clone, Copy, PartialEq, Debug, Serialize, Deserialize)]
pub enum Kind { Peak, Low, High }

#[derive(Clone, Copy, PartialEq, Debug, Serialize, Deserialize)]
pub struct Band { pub kind: Kind, pub hz: f32, pub db: f32, pub q: f32 }

/// Correction of one headphone model, read from an AutoEQ "ParametricEQ" text file.
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub struct Profile { pub name: String, pub on: bool, pub preamp: f32, pub bands: Vec<Band> }

#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings { pub on: bool, pub eq: [f32; 10], pub bass: f32, pub auto_level: bool, pub headphones: Option<Profile> }

impl Default for Settings {
    fn default() -> Self { Settings { on: false, eq: [0.0; 10], bass: 0.0, auto_level: true, headphones: None } }
}

impl Profile {
    /// "Preamp: -6.2 dB" and lines such as "Filter 1: ON PK Fc 105 Hz Gain 3.1 dB Q 0.70".
    pub fn parse(name: &str, text: &str) -> Result<Self, String> {
        let mut profile = Profile { name: name.to_owned(), on: true, preamp: 0.0, bands: vec![] };
        let mut preamp = false;
        let number = |word: Option<&&str>| word.and_then(|w| w.parse::<f32>().ok()).filter(|v| v.is_finite());
        for line in text.trim_start_matches('\u{feff}').lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#')) {
            let words: Vec<&str> = line.split_whitespace().collect();
            if words[0].eq_ignore_ascii_case("Preamp:") {
                profile.preamp = number(words.get(1)).filter(|v| (-30.0..=0.0).contains(v)).ok_or("непонятный Preamp")?;
                preamp = true;
                continue;
            }
            let after = |key: &str| words.iter().position(|w| w.eq_ignore_ascii_case(key)).and_then(|i| number(words.get(i + 1)));
            if !words[0].eq_ignore_ascii_case("Filter") || words.len() < 4 { return Err("нужен файл AutoEQ «ParametricEQ.txt»".into()); }
            if words[2].eq_ignore_ascii_case("OFF") { continue; }
            let kind = match words[3].to_ascii_uppercase().as_str() {
                "PK" => Kind::Peak,
                "LS" | "LSC" => Kind::Low,
                "HS" | "HSC" => Kind::High,
                other => return Err(format!("фильтр {other} не поддерживается")),
            };
            let (Some(hz), Some(db), Some(q)) = (after("Fc"), after("Gain"), after("Q")) else { return Err("у фильтра нет частоты, усиления или Q".into()) };
            // the shelves of the engine have one slope, the one AutoEQ writes
            if !(20.0..=20000.0).contains(&hz) || db.abs() > 20.0 || !(0.1..=10.0).contains(&q) || (kind != Kind::Peak && (q - 0.707).abs() > 0.02) {
                return Err("значения фильтра вне допустимых".into());
            }
            profile.bands.push(Band { kind, hz, db, q });
        }
        if !preamp || profile.bands.is_empty() { return Err("нужен файл AutoEQ «ParametricEQ.txt»".into()); }
        if profile.bands.len() > 10 { return Err("больше 10 фильтров".into()); }
        Ok(profile)
    }
}

/// What the audio thread needs: the filters in their fixed places and the level in front of the limiter.
#[derive(Clone, Copy, PartialEq)]
pub struct Plan { on: bool, gain: f32, bands: [Option<Band>; FILTERS] }

impl Plan {
    pub fn new(s: &Settings) -> Self {
        let mut bands = [None; FILTERS];
        let headphones = s.headphones.as_ref().filter(|p| p.on);
        for (slot, band) in bands.iter_mut().zip(headphones.into_iter().flat_map(|p| &p.bands)) { *slot = Some(*band); }
        for i in 0..10 { bands[10 + i] = Some(Band { kind: Kind::Peak, hz: FREQUENCIES[i], db: s.eq[i].clamp(-BAND_DB, BAND_DB), q: 1.4 }); }
        bands[20] = Some(Band { kind: Kind::Low, hz: BASS_HZ, db: s.bass.clamp(0.0, BASS_DB), q: 0.707 });
        for slot in &mut bands { if slot.is_some_and(|b| b.db.abs() < 0.01) { *slot = None; } }
        let mut plan = Plan { on: s.on, gain: 1.0, bands };
        let preamp = headphones.map_or(0.0, |p| p.preamp);
        // automatic level: no frequency gets louder than it was, so nothing new runs into the limiter
        let db = if s.auto_level { (preamp + plan.loudest()).max(0.0) } else { 0.0 };
        plan.gain = 10f32.powf((preamp - db) / 20.0);
        plan
    }

    /// Boost of the filters at `hz`, dB.
    pub fn response(&self, hz: f32) -> f32 {
        self.bands.iter().flatten().map(|b| filter(*b, 48000.0).response_db(hz, 48000.0)).sum()
    }

    fn loudest(&self) -> f32 {
        (0..240).map(|i| self.response(20.0 * 1000f32.powf(i as f32 / 239.0))).fold(0.0, f32::max)
    }
}

fn filter(band: Band, sr: f32) -> Biquad {
    let mut f = Biquad::default();
    tune(&mut f, band, sr);
    f
}

fn tune(f: &mut Biquad, b: Band, sr: f32) {
    let hz = b.hz.min(sr * 0.45);
    match b.kind {
        Kind::Peak => f.peak(hz, b.db, b.q, sr),
        Kind::Low => f.low_shelf(hz, b.db, sr),
        Kind::High => f.high_shelf(hz, b.db, sr),
    }
}

struct Chain { plan: Plan, filters: [[Biquad; FILTERS]; 2], limiter: Limiter }

impl Chain {
    fn new() -> Self { Chain { plan: Plan { on: false, gain: 1.0, bands: [None; FILTERS] }, filters: [[Biquad::default(); FILTERS]; 2], limiter: Limiter::new() } }

    /// The sound of `from` so far, the curve of `plan` from now on. No allocation: this runs on the audio thread.
    fn retune(&mut self, from: &Chain, plan: Plan, sr: f32) {
        self.filters = from.filters;
        self.limiter.copy_from(&from.limiter);
        for (i, band) in plan.bands.iter().enumerate() {
            for side in 0..2 {
                match band {
                    Some(b) => tune(&mut self.filters[side][i], *b, sr),
                    None => self.filters[side][i] = Biquad::default(),
                }
            }
        }
        self.plan = plan;
    }

    #[inline]
    fn process(&mut self, l: f32, r: f32, sr: f32) -> (f32, f32) {
        if !self.plan.on { return (l, r); }
        let (mut l, mut r) = (l * self.plan.gain, r * self.plan.gain);
        for (i, band) in self.plan.bands.iter().enumerate() {
            if band.is_some() {
                l = self.filters[0][i].process(l);
                r = self.filters[1][i].process(r);
            }
        }
        self.limiter.process(l, r, sr)
    }
}

/// The correction as the audio callback owns it. A new curve fades in over the old one, so that a moved slider never clicks.
pub struct Monitor { now: Chain, next: Chain, fade: u32, seen: *const Plan }

// the pointer is only compared, never followed
unsafe impl Send for Monitor {}

impl Monitor {
    pub fn new() -> Self { Monitor { now: Chain::new(), next: Chain::new(), fade: 0, seen: std::ptr::null() } }

    /// Looks for new settings; called once per buffer.
    pub fn update(&mut self, sr: f32) {
        if self.fade > 0 { return; }
        let plan = PLAN.load();
        let Some(plan) = plan.as_ref() else { return };
        if Arc::as_ptr(plan) != self.seen {
            self.seen = Arc::as_ptr(plan);
            if **plan != self.now.plan { self.start(**plan, sr); }
        }
    }

    pub fn start(&mut self, plan: Plan, sr: f32) {
        self.next.retune(&self.now, plan, sr);
        self.fade = 1;
    }

    #[inline]
    pub fn process(&mut self, l: f32, r: f32, sr: f32) -> (f32, f32) {
        if self.fade == 0 { return self.now.process(l, r, sr); }
        let t = (self.fade as f32 / (0.02 * sr)).min(1.0);
        let (a, b) = (self.now.process(l, r, sr), self.next.process(l, r, sr));
        self.fade += 1;
        if t >= 1.0 {
            std::mem::swap(&mut self.now, &mut self.next);
            self.fade = 0;
        }
        (a.0 + (b.0 - a.0) * t, a.1 + (b.1 - a.1) * t)
    }
}

static PLAN: ArcSwapOption<Plan> = ArcSwapOption::const_empty();
/// replaced plans stay here for a while: the audio thread must never be the one that frees them
static OLD: Mutex<Vec<Arc<Plan>>> = Mutex::new(Vec::new());
static UNSAVED: AtomicBool = AtomicBool::new(false);

/// Settings of the last session; call before the sound starts.
pub fn load() -> Settings {
    let settings = std::fs::read_to_string(FILE).ok().and_then(|text| serde_json::from_str(&text).ok()).unwrap_or_default();
    publish(&settings);
    settings
}

/// Hands new settings to the audio thread.
pub fn set(settings: &Settings) {
    publish(settings);
    UNSAVED.store(true, Ordering::Relaxed);
}

fn publish(settings: &Settings) {
    let old = PLAN.swap(Some(Arc::new(Plan::new(settings))));
    if let Ok(mut keep) = OLD.lock() {
        keep.extend(old);
        if keep.len() > 64 { keep.drain(..32); }
    }
}

/// Writes the settings down if they were changed since the last time.
pub fn save(settings: &Settings) {
    if UNSAVED.swap(false, Ordering::Relaxed) {
        if let Ok(text) = serde_json::to_string_pretty(settings) { let _ = std::fs::write(FILE, text); }
    }
}
