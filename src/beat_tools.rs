//! One-click helpers for a beat: "Собрать трек из петли" turns a short loop into a whole song, "Автосведение" routes the
//! tracks into Drums / 808 / Melody buses with built-in effects and a kick sidechain.
use crate::arrangement::{Clip, TrackKind};
use crate::fx::{FxKind, FxSlot};
use crate::mixer::{NUM_CH, NUM_INSERTS, ROLE_BUS, ROLE_CHANNEL, ROLE_FREE};
use crate::piano_roll::Track;
use crate::project::Project;
use crate::sequencer::TICKS_PER_BAR;

/// What a track does in a beat, from its name, its sounds and its notes.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Role {
    Kick,
    Snare,
    Hat,
    OpenHat,
    Perc,
    Bass,
    Melody,
    /// a bounce of the mix or a track with nothing on it: left alone
    Skip,
}

impl Role {
    fn drums(self) -> bool {
        matches!(self, Role::Kick | Role::Snare | Role::Hat | Role::OpenHat | Role::Perc)
    }
}

fn has(words: &str, any: &[&str]) -> bool {
    any.iter().any(|w| words.contains(w))
}

/// The role of every track of the arrangement.
pub fn roles(p: &Project) -> Vec<Role> {
    let a = &p.arrangement;
    (0..a.tracks.len()).map(|lane| role_of(p, lane)).collect::<Vec<_>>().into_iter().enumerate()
        .map(|(lane, r)| if a.clips.iter().any(|c| c.lane == lane) { r } else { Role::Skip }).collect()
}

fn role_of(p: &Project, lane: usize) -> Role {
    let a = &p.arrangement;
    let t = &a.tracks[lane];
    if t.rendered_mix {
        return Role::Skip;
    }
    // every name that says what the track is: its own, its sampler's sound and the sounds and patterns of its clips
    let mut words = t.name.to_lowercase();
    if let Some(s) = t.sampler.sample.as_ref().filter(|_| t.instrument == Some(Track::Sampler)) {
        words.push(' ');
        words.push_str(&s.name.to_lowercase());
    }
    if let Some(pl) = &t.plugin {
        words.push(' ');
        words.push_str(&pl.name.to_lowercase());
    }
    let mut pitches = Vec::new();
    for c in a.clips.iter().filter(|c| c.lane == lane) {
        if c.audio {
            if let Some(s) = p.audio_pool.get(c.pattern) {
                words.push(' ');
                words.push_str(&s.name.to_lowercase());
            }
        } else if let Some(pat) = p.patterns.get(c.pattern) {
            if pat.drums.iter().flatten().any(|s| s.on) {
                return Role::Perc;
            }
            pitches.extend(pat.notes.iter().map(|n| n.pitch));
        }
    }
    if has(&words, &["render", "bounce", "playlist mix"]) {
        return Role::Skip;
    }
    if has(&words, &["open hat", "openhat", "open hh", "crash", "ride", "cymbal"]) {
        return Role::OpenHat;
    }
    if has(&words, &["hat", "hh", "хэт", "хет"]) {
        return Role::Hat;
    }
    if has(&words, &["kick", "кик", "бочк"]) {
        return Role::Kick;
    }
    if has(&words, &["snare", "clap", "снейр", "клэп", "клап", "rim"]) {
        return Role::Snare;
    }
    if has(&words, &["808", "bass", "sub", "бас"]) || t.instrument == Some(Track::Bass808) {
        return Role::Bass;
    }
    if t.instrument == Some(Track::Drums) || has(&words, &["perc", "tom", "shaker", "drum", "fx"]) {
        return Role::Perc;
    }
    if t.kind == TrackKind::Midi && !pitches.is_empty() {
        // a MIDI line that lives low is the bass
        let mut low = pitches.clone();
        low.sort_unstable();
        if low[low.len() / 2] < 48 {
            return Role::Bass;
        }
    }
    Role::Melody
}

/// Bars of content of the tracks that play.
fn content_bars(p: &Project, roles: &[Role]) -> Option<u32> {
    let end = p.arrangement.clips.iter().filter(|c| roles.get(c.lane).is_some_and(|r| *r != Role::Skip))
        .map(|c| c.start + c.len).max()?;
    Some(end.div_ceil(TICKS_PER_BAR).max(1))
}

/// Length of the loop in bars: the content of the tracks that play, rounded up to 1, 2, 4 or 8 bars.
fn loop_bars(p: &Project, roles: &[Role]) -> Option<u32> {
    let bars = content_bars(p, roles)?;
    [1, 2, 4, 8].into_iter().find(|&n| bars <= n)
}

/// What is in bars `0..n` sits again in bars `n..2n` (the same clips, the same places)?
fn repeats(p: &Project, roles: &[Role], n: u32) -> bool {
    let len = n * TICKS_PER_BAR;
    let key = |c: &Clip, shift: u32| (c.lane, c.start - shift, c.len, c.pattern, c.audio);
    let mut first: Vec<_> = p.arrangement.clips.iter().filter(|c| roles[c.lane] != Role::Skip && c.start < len).map(|c| key(c, 0)).collect();
    let mut second: Vec<_> = p.arrangement.clips.iter().filter(|c| roles[c.lane] != Role::Skip && c.start >= len && c.start < 2 * len).map(|c| key(c, len)).collect();
    first.sort_unstable_by_key(|k| (k.0, k.1, k.2, k.3));
    second.sort_unstable_by_key(|k| (k.0, k.1, k.2, k.3));
    !first.is_empty() && first == second
}

/// The kind of song a loop becomes.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Style {
    /// intro, hooks, a verse, a break: the usual trap song
    Classic,
    /// swung hats, an 808 that jumps an octave on the off-hits
    Bouncy,
    /// sparse: the 808 leads, few hats, long holes before the hooks
    Rage,
    /// long intro and break, the melody in a wide, washed space
    Space,
}

impl Style {
    pub const ALL: [Style; 4] = [Style::Classic, Style::Bouncy, Style::Rage, Style::Space];
    pub fn label(self) -> &'static str {
        match self {
            Style::Classic => "Классика",
            Style::Bouncy => "Качевый",
            Style::Rage => "Рейдж",
            Style::Space => "Космос",
        }
    }
    pub fn hint(self) -> &'static str {
        match self {
            Style::Classic => "Интро, хуки, куплет, брейк, аутро",
            Style::Bouncy => "Свинг на хэтах, 808 прыгает на октаву",
            Style::Rage => "Мало хэтов, 808 впереди, длинные дырки перед хуком",
            Style::Space => "Длинное интро и брейк, мелодия в широком пространстве",
        }
    }
}

/// What a part lets play: (role, bar inside the part, bars of the part) -> plays
type Plays = fn(Role, u32, u32) -> bool;

/// One part of the song: which roles play, and how it hands over to the next part.
struct Section {
    name: &'static str,
    bars: u32,
    plays: Plays,
    /// the drums and the 808 stop for the last half bar (a roll of the snare fills it in some variants)
    gap: bool,
}

fn all(_: Role, _: u32, _: u32) -> bool { true }
fn intro(r: Role, bar: u32, n: u32) -> bool { r == Role::Melody || (r == Role::Hat && bar + 1 == n) }
fn verse(r: Role, bar: u32, n: u32) -> bool { r != Role::OpenHat && (r != Role::Melody || bar >= n / 2) }
/// a lean verse: room for the voice, the kick and the 808 come in halfway
fn lean_verse(r: Role, bar: u32, n: u32) -> bool { r != Role::OpenHat && r != Role::Melody && (!matches!(r, Role::Kick | Role::Bass) || bar >= n / 2) }
fn brk(r: Role, _: u32, _: u32) -> bool { !r.drums() }
fn melody_only(r: Role, _: u32, _: u32) -> bool { r == Role::Melody }
fn rage_intro(r: Role, bar: u32, n: u32) -> bool { r == Role::Melody || (r == Role::Bass && bar >= n / 2) }
fn rage_verse(r: Role, _: u32, _: u32) -> bool { !matches!(r, Role::Hat | Role::OpenHat | Role::Melody) }

fn sec(name: &'static str, bars: u32, plays: Plays, gap: bool) -> Section { Section { name, bars, plays, gap } }

/// What one click of "Собрать трек из петли" chose. Packed into the variant number, so a variant builds the same song again.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Choice {
    /// the shape of the song: 0, 1 or 2
    pub shape: u32,
    /// snare rolls in the holes before the parts
    pub rolls: bool,
    /// the last hook twice as long (the end that most songs have)
    pub long_end: bool,
    /// which sounds of the browser the layers take
    pub sound: u32,
}

pub const SHAPES: u32 = 3;

impl Choice {
    pub fn of(variant: u32) -> Self {
        Choice { shape: variant % SHAPES, rolls: variant / SHAPES % 2 == 1, long_end: variant / (SHAPES * 2) % 2 == 1, sound: variant / (SHAPES * 4) }
    }
    pub fn variant(self) -> u32 {
        self.shape % SHAPES + SHAPES * (self.rolls as u32) + SHAPES * 2 * (self.long_end as u32) + SHAPES * 4 * self.sound
    }
}

/// The parts of a song in a style and shape; with `long_end` the last hook is doubled.
fn song(style: Style, choice: Choice) -> Vec<Section> {
    let mut parts = song_shape(style, choice.shape);
    if choice.long_end {
        if let Some(last) = parts.iter_mut().rev().find(|s| s.name == "Hook") { last.bars *= 2; }
    }
    parts
}

fn song_shape(style: Style, shape: u32) -> Vec<Section> {
    let b = shape == 1;
    if shape == 2 {
        // the third shape: straight into the hook, two verses, the second one lean, a short melody bridge
        return match style {
            Style::Space => vec![
                sec("Intro", 8, melody_only, true),
                sec("Verse", 8, lean_verse, true),
                sec("Hook", 8, all, true),
                sec("Break", 8, brk, true),
                sec("Hook", 8, all, true),
                sec("Outro", 4, melody_only, false),
            ],
            _ => vec![
                sec("Intro", 2, intro, true),
                sec("Hook", 8, all, true),
                sec("Verse", 8, verse, true),
                sec("Hook", 8, all, true),
                sec("Verse", 8, lean_verse, true),
                sec("Hook", 8, all, true),
                sec("Outro", 4, melody_only, false),
            ],
        };
    }
    match style {
        Style::Rage => vec![
            sec("Intro", 4, rage_intro, true),
            sec("Hook", 8, all, true),
            sec("Verse", 8, if b { lean_verse } else { rage_verse }, true),
            sec("Hook", 8, all, true),
            sec("Break", 4, melody_only, true),
            sec("Hook", 8, all, true),
            sec("Outro", 4, rage_intro, false),
        ],
        Style::Space => vec![
            sec("Intro", 8, intro, true),
            sec("Hook", 8, all, true),
            sec("Verse", 8, verse, true),
            sec("Hook", 8, all, true),
            sec("Break", 8, brk, true),
            sec("Hook", 8, all, true),
            sec("Outro", 8, melody_only, false),
        ],
        // the second shape opens with a verse and has two of them, the second one lean
        _ if b => vec![
            sec("Intro", 4, intro, true),
            sec("Verse", 8, verse, true),
            sec("Hook", 8, all, true),
            sec("Verse", 8, lean_verse, true),
            sec("Hook", 8, all, true),
            sec("Bridge", 4, brk, true),
            sec("Hook", 8, all, true),
            sec("Outro", 4, melody_only, false),
        ],
        _ => vec![
            sec("Intro", 4, intro, false),
            sec("Hook", 8, all, true),
            sec("Verse", 8, verse, true),
            sec("Hook", 8, all, true),
            sec("Break", 4, brk, true),
            sec("Hook", 8, all, true),
            sec("Outro", 4, melody_only, false),
        ],
    }
}

/// A new variant on every click: Undo and click again for another shape. The choice leans towards what was kept before
/// (see `learn`): a shape, rolls or a long end the user keeps comes up more often, one they always undo less often.
pub fn build_song(p: &mut Project, style: Style) -> Result<String, String> {
    let seed = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.subsec_nanos() / 1000);
    let before = p.arrangement.clips.len();
    learn::built_again();
    let choice = learn::pick(style, seed);
    let result = build_song_variant(p, style, choice.variant());
    if result.is_ok() { learn::built(style, choice, before, p.arrangement.clips.len()); }
    result
}

/// The history of "Собрать трек из петли": every built song and whether it was kept (file song_builder_history.jsonl,
/// next to the program). A song counts as kept when it is still there 3 minutes later or the project is saved; as
/// undone when the button is pressed again soon after, or the loop is back (Ctrl+Z) when the 3 minutes are up.
pub mod learn {
    use super::{Choice, Style, SHAPES};
    use std::sync::Mutex;
    use std::time::Instant;

    const FILE: &str = "song_builder_history.jsonl";
    const DECIDE_AFTER_SECS: u64 = 180;

    #[derive(serde::Serialize, serde::Deserialize, Clone)]
    struct Entry { style: String, shape: u32, rolls: bool, long_end: bool, kept: bool }

    struct Pending { style: Style, choice: Choice, at: Instant, before: usize }
    static PENDING: Mutex<Option<Pending>> = Mutex::new(None);

    fn key(style: Style) -> &'static str {
        match style { Style::Classic => "classic", Style::Bouncy => "bouncy", Style::Rage => "rage", Style::Space => "space" }
    }

    /// read once, then kept (the menu asks every frame while it is open)
    static CACHE: Mutex<Option<Vec<Entry>>> = Mutex::new(None);
    fn history() -> Vec<Entry> {
        let Ok(mut c) = CACHE.lock() else { return Vec::new() };
        c.get_or_insert_with(|| std::fs::read_to_string(FILE).unwrap_or_default().lines().filter_map(|l| serde_json::from_str(l).ok()).collect()).clone()
    }

    fn write(style: Style, choice: Choice, kept: bool) {
        let e = Entry { style: key(style).into(), shape: choice.shape, rolls: choice.rolls, long_end: choice.long_end, kept };
        let Ok(line) = serde_json::to_string(&e) else { return };
        use std::io::Write;
        if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(FILE) { let _ = writeln!(f, "{line}"); }
        if let Ok(mut c) = CACHE.lock() { if let Some(list) = c.as_mut() { list.push(e); } }
    }

    /// The button was pressed again: a song built a moment ago was not what the user wanted.
    pub fn built_again() {
        let Ok(mut p) = PENDING.lock() else { return };
        if let Some(old) = p.take() {
            write(old.style, old.choice, old.at.elapsed().as_secs() >= DECIDE_AFTER_SECS);
        }
    }

    pub fn built(style: Style, choice: Choice, before: usize, _after: usize) {
        if let Ok(mut p) = PENDING.lock() { *p = Some(Pending { style, choice, at: Instant::now(), before }); }
    }

    /// Every frame (cheap): 3 minutes after a build, decide; `saved` decides at once (the user saved the song).
    pub fn tick(clips_now: usize, saved: bool) {
        let Ok(mut p) = PENDING.try_lock() else { return };
        let due = p.as_ref().is_some_and(|x| saved || x.at.elapsed().as_secs() >= DECIDE_AFTER_SECS);
        if !due { return; }
        let Some(x) = p.take() else { return };
        // back to the loop (Ctrl+Z): not kept
        let kept = clips_now != x.before;
        write(x.style, x.choice, kept);
    }

    /// (kept + 1) / (tried + 2) for every option of every part of the choice, in this style.
    fn odds(style: Style) -> ([f32; SHAPES as usize], [f32; 2], [f32; 2], usize) {
        let mut shape = [[1.0f32, 2.0]; SHAPES as usize];
        let (mut rolls, mut long_end) = ([[1.0f32, 2.0]; 2], [[1.0f32, 2.0]; 2]);
        let all = history();
        let mine: Vec<_> = all.iter().filter(|e| e.style == key(style)).collect();
        // too few in this style: every style teaches the others a little
        let use_all = mine.len() < 6;
        let mut n = 0;
        for e in all.iter().filter(|e| use_all || e.style == key(style)) {
            let w = if e.style == key(style) { 1.0 } else { 0.4 };
            let k = if e.kept { w } else { 0.0 };
            let s = (e.shape % SHAPES) as usize;
            shape[s][0] += k; shape[s][1] += w;
            rolls[e.rolls as usize][0] += k; rolls[e.rolls as usize][1] += w;
            long_end[e.long_end as usize][0] += k; long_end[e.long_end as usize][1] += w;
            if e.style == key(style) { n += 1; }
        }
        let rate = |x: [f32; 2]| x[0] / x[1];
        (shape.map(rate), rolls.map(rate), long_end.map(rate), n)
    }

    /// One option by its odds; a little chance for every option stays, so nothing is ruled out for good.
    fn draw(odds: &[f32], r: f32) -> usize {
        let w: Vec<f32> = odds.iter().map(|o| 0.1 + o * o).collect();
        let total: f32 = w.iter().sum();
        let mut x = r * total;
        for (i, v) in w.iter().enumerate() {
            if x < *v { return i; }
            x -= v;
        }
        w.len() - 1
    }

    pub fn pick(style: Style, seed: u32) -> Choice {
        let (shape, rolls, long_end, _) = odds(style);
        let r = |salt: u32| {
            let mut x = seed.wrapping_mul(0x9E37_79B9) ^ salt.wrapping_mul(0x85EB_CA6B);
            x ^= x >> 15; x = x.wrapping_mul(0x2C1B_3C6D); x ^= x >> 12;
            (x & 0xFFFF) as f32 / 65536.0
        };
        Choice { shape: draw(&shape, r(1)) as u32, rolls: draw(&rolls, r(2)) == 1, long_end: draw(&long_end, r(3)) == 1, sound: seed % 97 }
    }

    /// One line for the menu: how much was learned and what is liked, in this style.
    pub fn summary(style: Style) -> String {
        let (shape, rolls, long_end, n) = odds(style);
        if n == 0 { return "ещё не учился: оставляй то, что нравится".into(); }
        let best = (0..SHAPES as usize).max_by(|a, b| shape[*a].total_cmp(&shape[*b])).unwrap_or(0);
        let mut likes = vec![format!("форма {}", best + 1)];
        if rolls[1] > rolls[0] + 0.1 { likes.push("роллы".into()); } else if rolls[0] > rolls[1] + 0.1 { likes.push("без роллов".into()); }
        if long_end[1] > long_end[0] + 0.1 { likes.push("длинный финал".into()); }
        format!("учтено {n}: чаще оставляешь {}", likes.join(", "))
    }
}

/// Turns the loop at the start of the arrangement into a whole song in `style`, with a short hole of the drums and the
/// 808 (or a snare roll) before every new part. Bounces of the mix are kept but muted.
pub fn build_song_variant(p: &mut Project, style: Style, variant: u32) -> Result<String, String> {
    let roles = roles(p);
    if !roles.iter().any(|r| *r != Role::Skip) {
        return Err("Нет петли: положи клипы в начало аранжировки".into());
    }
    // a longer arrangement (a song already, or a long loop): its first 8 bars are the loop, 4 if those repeat
    let long = loop_bars(p, &roles).is_none();
    let lb = match loop_bars(p, &roles) {
        Some(n) => n,
        None if repeats(p, &roles, 4) => 4,
        None => 8,
    };
    let loop_len = lb * TICKS_PER_BAR;
    fix_clicks(p, &roles);
    match style {
        Style::Bouncy => bounce(p, &roles, loop_len),
        Style::Rage => sparse_hats(p, &roles, loop_len),
        _ => {}
    }
    let a = &p.arrangement;
    // the loop itself; a clip of 1 tick is a slip of the mouse and gives a flam, so it goes
    let source: Vec<Clip> = a.clips.iter().filter(|c| roles[c.lane] != Role::Skip && c.start < loop_len && c.len > 1)
        .map(|c| Clip { len: c.len.min(loop_len - c.start), ..*c }).collect();
    let kept: Vec<Clip> = a.clips.iter().filter(|c| roles[c.lane] == Role::Skip).copied().collect();
    // a snare one-shot for the rolls (an audio clip only: a MIDI snare would need its own pattern)
    let choice = Choice::of(variant);
    let roll_with = choice.rolls.then(|| source.iter().find(|c| c.audio && roles[c.lane] == Role::Snare).copied()).flatten();
    let scale = if p.bpm >= 130.0 { 2 } else { 1 };
    // rage leaves the 808 out for a whole bar before a hook, the others for half a bar
    let hole = if style == Style::Rage { TICKS_PER_BAR } else { TICKS_PER_BAR / 2 };
    let a = &mut p.arrangement;
    let mut out = Vec::new();
    let mut bar = 0;
    let mut names = Vec::new();
    let mut rolls = 0;
    let mut hooks = Vec::new();
    let mut parts = Vec::new();
    for s in song(style, choice) {
        if s.name == "Hook" {
            hooks.push((bar, bar + s.bars * scale));
        }
        parts.push((s.name, bar, bar + s.bars * scale));
        let bars = s.bars * scale;
        let end = (bar + bars) * TICKS_PER_BAR;
        let mut rep = 0;
        while (bar + rep) * TICKS_PER_BAR < end {
            let base = (bar + rep) * TICKS_PER_BAR;
            for c in &source {
                let role = roles[c.lane];
                let start = base + c.start;
                if start >= end || !(s.plays)(role, (start / TICKS_PER_BAR - bar) / scale, s.bars) {
                    continue;
                }
                if s.gap {
                    let cut = if role == Role::Bass { hole } else { TICKS_PER_BAR / 2 };
                    if (role.drums() || role == Role::Bass) && start >= end - cut {
                        continue;
                    }
                }
                out.push(Clip { start, len: c.len.min(end - start), ..*c });
            }
            rep += lb;
        }
        // the hole before the next part filled with a snare roll that gets faster and louder
        if let (true, Some(snare)) = (s.gap && (s.plays)(Role::Snare, s.bars - 1, s.bars), roll_with) {
            let from = end - TICKS_PER_BAR / 2;
            let step = TICKS_PER_BAR / 16;
            let mut t = from;
            while t < end {
                let k = (t - from) as f32 / (end - from) as f32;
                out.push(Clip { start: t, len: (step / 2).max(1), gain: snare.gain * (0.35 + 0.65 * k), offset: 0, ..snare });
                t += if k < 0.5 { step } else { step / 2 };
            }
            rolls += 1;
        }
        names.push(s.name);
        bar += bars;
    }
    // a bounce that was playing stood in for the tracks: now the tracks play and the bounce goes quiet
    let bounce_played = a.tracks.iter().any(|t| t.rendered_mix && !t.mute);
    for (lane, t) in a.tracks.iter_mut().enumerate() {
        if t.rendered_mix {
            t.mute = true;
        } else if bounce_played && roles[lane] != Role::Skip {
            t.mute = false;
        }
    }
    out.extend(kept);
    a.clips = out;
    p.song_mode = true;
    let mut edits = vary_parts(p, &roles, &parts, scale);
    if let Some(&("Intro", _, to)) = parts.first() {
        if intro_filter(p, &roles, to) {
            edits.push_str(", в интро фильтр открывается к хуку");
        }
    }
    if style == Style::Space {
        space_melody(p, &roles);
    }
    let added = add_layers(p, &roles, &source, &hooks, scale, choice.sound);
    let roll = if rolls > 0 { ", роллы снейра перед частями" } else { "" };
    let roll = format!("{roll}{edits}");
    let roll = if long { format!("{roll}. Петлёй взяты первые {lb} такт.") } else { roll };
    let added = if added.is_empty() { String::new() } else { format!(", в хуки добавлено из браузера: {}", added.join(", ")) };
    Ok(format!("{}: {bar} тактов ({}){roll}{added}. Ctrl+Z и ещё раз — другой вариант", style.label(), names.join(" → ")))
}

/// Every sound of the sample browser (the samples folder and the folders added with "+ Папка") whose file name has one of
/// `words`; the ones of the pack the beat already uses come first.
fn browser_sounds(words: &[&str], pack: &str) -> Vec<std::path::PathBuf> {
    let mut dirs = vec![std::path::PathBuf::from("samples")];
    if let Ok(t) = std::fs::read_to_string("library_dirs.txt") {
        dirs.extend(t.lines().map(str::trim).filter(|l| !l.is_empty()).map(std::path::PathBuf::from));
    }
    let mut found = Vec::new();
    let mut seen = 0;
    while let Some(dir) = dirs.pop() {
        let Ok(rd) = std::fs::read_dir(&dir) else { continue };
        for e in rd.flatten() {
            seen += 1;
            if seen > 50_000 {
                break;
            }
            let path = e.path();
            if path.is_dir() {
                dirs.push(path);
            } else if crate::project::is_audio(&path) {
                let name = path.file_stem().map(|n| n.to_string_lossy().to_lowercase()).unwrap_or_default();
                if words.iter().any(|w| name.contains(w)) {
                    found.push(path);
                }
            }
        }
    }
    found.sort();
    let pack = pack.to_lowercase();
    found.sort_by_key(|p| pack.is_empty() || !p.to_string_lossy().to_lowercase().contains(&pack));
    found
}

/// The hooks get what the loop does not have: a clap on the snare hits and an open hat at the end of every second bar,
/// on new audio tracks with sounds from the sample browser (another sound for every variant).
fn add_layers(p: &mut Project, roles: &[Role], source: &[Clip], hooks: &[(u32, u32)], scale: u32, variant: u32) -> Vec<String> {
    let names = |lane: usize| p.arrangement.tracks.get(lane).map(|t| t.name.to_lowercase()).unwrap_or_default();
    let pool_words: String = source.iter().filter(|c| c.audio).filter_map(|c| p.audio_pool.get(c.pattern)).map(|s| s.name.to_lowercase() + " ").collect();
    let has_clap = pool_words.contains("clap") || (0..roles.len()).any(|l| names(l).contains("clap"));
    let has_open = roles.contains(&Role::OpenHat);
    // the pack of the kick, so the new sounds fit it
    let pack = source.iter().filter(|c| c.audio && roles[c.lane] == Role::Kick).filter_map(|c| p.audio_pool.get(c.pattern))
        .find_map(|s| std::path::Path::new(&s.path.replace('\\', "/")).parent()?.parent()?.file_name().map(|n| n.to_string_lossy().into_owned()))
        .unwrap_or_default();
    let bar = TICKS_PER_BAR;
    // where the snare hits in a bar of the loop; a beat without one gets the backbeat (half time on fast beats)
    let mut snare: Vec<u32> = source.iter().filter(|c| roles[c.lane] == Role::Snare && c.start < bar * scale).map(|c| c.start % bar).collect();
    snare.sort_unstable();
    snare.dedup();
    if snare.is_empty() {
        snare = if scale == 2 { vec![bar / 2] } else { vec![bar / 4, bar * 3 / 4] };
    }
    let mut added = Vec::new();
    let layers: [(bool, &str, &[&str], f32); 2] = [(!has_clap, "Clap", &["clap"], 0.7), (!has_open, "Open Hat", &["open hat", "openhat", "open"], 0.55)];
    for (want, name, words, gain) in layers {
        if !want || hooks.is_empty() {
            continue;
        }
        let found = browser_sounds(words, &pack);
        let Some(path) = found.get(variant as usize % found.len().max(1)) else { continue };
        let Ok(data) = crate::project::load_wav(path) else { continue };
        let sound = path.file_stem().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| name.into());
        let pool = p.pool_index(&sound, &path.to_string_lossy(), std::sync::Arc::new(data));
        let template = p.arrangement.tracks.iter().find(|t| t.kind == TrackKind::Audio && !t.rendered_mix).cloned()
            .or_else(|| crate::arrangement::Arrangement::starter_tracks().into_iter().find(|t| t.kind == TrackKind::Audio));
        let Some(mut track) = template else { continue };
        track.name = name.into();
        track.mute = false;
        track.solo = false;
        track.output = None;
        track.sidechain_src = false;
        track.auto_vol.clear();
        track.fx_automation.clear();
        track.volume = 1.0;
        track.group = 0;
        track.playlist_locked = false;
        let lane = p.arrangement.tracks.len();
        p.arrangement.tracks.push(track);
        let step = bar / 16;
        for &(from, to) in hooks {
            for b in from..to {
                let hits: Vec<u32> = if name == "Clap" { snare.clone() } else if b % 2 == 1 { vec![bar - 2 * step] } else { vec![] };
                for t in hits {
                    let mut c = Clip::new(pool, lane, b * bar + t, 2 * step, true);
                    c.gain = gain;
                    p.arrangement.clips.push(c);
                }
            }
        }
        added.push(sound);
    }
    added
}

/// A copy of pattern `i` changed by `edit`, added to the project (as a clip's own content): its index.
fn pattern_copy(p: &mut Project, i: usize, tag: &str, edit: impl FnOnce(&mut Vec<crate::piano_roll::Note>)) -> usize {
    let mut pat = p.patterns[i].clone();
    pat.name = format!("{} {tag}", pat.name);
    pat.clip_only = true;
    edit(&mut pat.notes);
    p.patterns.push(pat);
    p.patterns.len() - 1
}

/// Inside the notes and clips, part by part: the verse melody thinned out to its strong eighths (room for a voice),
/// a hat roll in 32nds in the middle of every hook, and the last audio melody clip of a break played backwards into the
/// hook. Returns what it did, for the message.
fn vary_parts(p: &mut Project, roles: &[Role], parts: &[(&str, u32, u32)], scale: u32) -> String {
    let bar = TICKS_PER_BAR;
    let in_part = |name: &str, t: u32| parts.iter().any(|(n, a, b)| *n == name && t >= a * bar && t < b * bar);
    let mut did = Vec::new();
    // verse: every melody note off the eighth grid goes, and of the rest every second one
    let mut thinned = std::collections::HashMap::new();
    let mut count = 0;
    for k in 0..p.arrangement.clips.len() {
        let c = p.arrangement.clips[k];
        if c.audio || roles.get(c.lane) != Some(&Role::Melody) || !in_part("Verse", c.start) || c.pattern >= p.patterns.len() {
            continue;
        }
        let copy = *thinned.entry(c.pattern).or_insert_with(|| pattern_copy(p, c.pattern, "verse", |notes| {
            let eighth = bar / 8;
            let mut starts: Vec<u32> = notes.iter().map(|n| n.start).filter(|s| s % eighth == 0).collect();
            starts.sort_unstable();
            starts.dedup();
            let keep: Vec<u32> = starts.iter().copied().step_by(2).collect();
            notes.retain(|n| keep.contains(&n.start));
        }));
        if !p.patterns[copy].notes.is_empty() {
            p.arrangement.clips[k].pattern = copy;
            count += 1;
        }
    }
    if count > 0 {
        did.push("мелодия в куплете прорежена");
    }
    // hooks: a hat roll on the last beat of the bar in the middle of the hook
    let step = bar / 32;
    let mut rolled = false;
    for &(name, from, to) in parts {
        if name != "Hook" {
            continue;
        }
        let at = (from + (to - from) / 2) * bar - bar / 4;
        let end = at + bar / 4;
        let hats: Vec<usize> = (0..p.arrangement.clips.len()).filter(|&k| {
            let c = &p.arrangement.clips[k];
            roles.get(c.lane) == Some(&Role::Hat) && c.start < end && c.start + c.len > at
        }).collect();
        let Some(&first) = hats.first() else { continue };
        let first = p.arrangement.clips[first];
        if first.audio {
            // audio hats: the hits of that beat give way to the roll
            p.arrangement.clips.retain(|c| !(roles.get(c.lane) == Some(&Role::Hat) && c.audio && c.start >= at && c.start < end));
            let mut t = at;
            while t < end {
                let k = (t - at) as f32 / (end - at) as f32;
                p.arrangement.clips.push(Clip { start: t, len: step, gain: first.gain * (0.45 + 0.55 * k), offset: 0, ..first });
                t += step;
            }
            rolled = true;
        } else if first.pattern < p.patterns.len() {
            let rel = at.saturating_sub(first.start) + first.offset;
            let Some(proto) = p.patterns[first.pattern].notes.first().cloned() else { continue };
            let idx = hats[0];
            // a clip longer than its pattern plays it round and round: the copy is unrolled over the whole clip, so the
            // roll lands in this bar only
            let plen = p.patterns[first.pattern].len_ticks().max(1);
            let span = first.len.div_ceil(TICKS_PER_BAR / 16) * (TICKS_PER_BAR / 16);
            let unroll = span > plen && span <= 64 * (TICKS_PER_BAR / 16);
            let copy = pattern_copy(p, first.pattern, "roll", |notes| {
                if unroll {
                    let one = notes.clone();
                    for k in 1..span.div_ceil(plen) {
                        notes.extend(one.iter().map(|n| crate::piano_roll::Note { start: n.start + k * plen, ..n.clone() }));
                    }
                    notes.retain(|n| n.start < span);
                }
                notes.retain(|n| n.start < rel || n.start >= rel + bar / 4);
                let mut t = rel;
                while t < rel + bar / 4 {
                    let k = (t - rel) as f32 / (bar / 4) as f32;
                    notes.push(crate::piano_roll::Note { start: t, len: step, vel: (60.0 + 60.0 * k) as u8, ..proto.clone() });
                    t += step;
                }
            });
            if unroll {
                p.patterns[copy].length_steps = span / (TICKS_PER_BAR / 16);
            }
            if p.patterns[copy].len_ticks() >= rel + bar / 4 {
                p.arrangement.clips[idx].pattern = copy;
                rolled = true;
            } else {
                p.patterns.pop();
            }
        }
    }
    if rolled {
        did.push("роллы хэтов в хуках");
    }
    // break: the last audio melody clip runs backwards into the hook
    let _ = scale;
    let mut reversed = false;
    for &(name, _, to) in parts {
        if name != "Break" && name != "Bridge" {
            continue;
        }
        let last = (0..p.arrangement.clips.len()).filter(|&k| {
            let c = &p.arrangement.clips[k];
            c.audio && roles.get(c.lane) == Some(&Role::Melody) && c.start < to * bar && c.start + c.len >= to * bar - bar
        }).max_by_key(|&k| p.arrangement.clips[k].start);
        if let Some(k) = last {
            p.arrangement.clips[k].reverse = true;
            reversed = true;
        }
    }
    if reversed {
        did.push("мелодия задом наперёд перед хуком");
    }
    if did.is_empty() { String::new() } else { format!(", {}", did.join(", ")) }
}

/// The intro heard through a low-pass that opens up to the first hook: a Filter first on every melody track's channel,
/// automated from 300 Hz to fully open over the intro, open for the rest of the song.
fn intro_filter(p: &mut Project, roles: &[Role], intro_end_bar: u32) -> bool {
    if intro_end_bar == 0 {
        return false;
    }
    p.auto_channels();
    p.insert_fx.resize_with(NUM_INSERTS, Vec::new);
    let mut key = p.insert_fx.iter().flatten().chain(&p.master_chain).map(|s| s.automation_key).max().unwrap_or(0);
    let len = intro_end_bar * TICKS_PER_BAR;
    let mut done = false;
    for lane in 0..p.arrangement.tracks.len() {
        if roles.get(lane) != Some(&Role::Melody) {
            continue;
        }
        let Some(insert) = p.arrangement.tracks[lane].output.filter(|&i| i < NUM_INSERTS) else { continue };
        // one track per insert: the engine follows the automation of the track that owns the insert
        if p.arrangement.tracks.iter().enumerate().any(|(l, t)| l < lane && t.output == Some(insert)) {
            continue;
        }
        let chain = &mut p.insert_fx[insert];
        if chain.iter().any(|s| s.kind == FxKind::Filter && !s.empty) || chain.len() >= 10 {
            continue;
        }
        key += 1;
        let mut filter = fx(FxKind::Filter, &[0.0, 16000.0, 0.15, 1.0]);
        filter.automation_key = key;
        chain.insert(0, filter);
        let track = &mut p.arrangement.tracks[lane];
        track.fx_automation.retain(|c| !(c.param == 1 && c.start < len));
        track.fx_automation.push(crate::arrangement::FxAutomationClip {
            effect: key,
            param: 1,
            label: "Filter · Cutoff".into(),
            start: 0,
            len,
            min: 300.0,
            max: 16000.0,
            points: vec![
                crate::arrangement::AutoPoint { tick: 0, v: 0.0, curve: 0.6 },
                crate::arrangement::AutoPoint { tick: len - TICKS_PER_BAR / 4, v: 1.0, curve: 0.0 },
            ],
        });
        done = true;
    }
    done
}

/// The patterns played on the lanes of a role inside the loop (each once).
fn patterns_of(p: &Project, roles: &[Role], role: Role, loop_len: u32) -> Vec<usize> {
    let mut v: Vec<usize> = p.arrangement.clips.iter().filter(|c| !c.audio && c.start < loop_len && roles.get(c.lane) == Some(&role)).map(|c| c.pattern).collect();
    v.sort_unstable();
    v.dedup();
    v
}

/// Swung hats (every second 16th a third of a step late) and an 808 that jumps an octave on its off-beat notes.
fn bounce(p: &mut Project, roles: &[Role], loop_len: u32) {
    let sixteenth = TICKS_PER_BAR / 16;
    let late = sixteenth / 3;
    for c in p.arrangement.clips.iter_mut().filter(|c| c.audio && c.start < loop_len && roles.get(c.lane) == Some(&Role::Hat)) {
        if c.start % (2 * sixteenth) == sixteenth {
            c.start += late;
        }
    }
    for i in patterns_of(p, roles, Role::Hat, loop_len) {
        for n in p.patterns[i].notes.iter_mut().filter(|n| n.start % (2 * sixteenth) == sixteenth) {
            n.start += late;
        }
    }
    for i in patterns_of(p, roles, Role::Bass, loop_len) {
        for n in p.patterns[i].notes.iter_mut().filter(|n| n.start % (4 * sixteenth) != 0 && n.len <= 2 * sixteenth && n.pitch < 100) {
            n.pitch += 12;
        }
    }
    // an audio 808 on the off-hits: the clip itself an octave up
    for c in p.arrangement.clips.iter_mut().filter(|c| c.audio && c.start < loop_len && roles.get(c.lane) == Some(&Role::Bass)) {
        if c.start % (4 * sixteenth) != 0 {
            c.pitch = c.pitch.saturating_add(12);
        }
    }
}

/// Rage: the hats only on the eighths.
fn sparse_hats(p: &mut Project, roles: &[Role], loop_len: u32) {
    let eighth = TICKS_PER_BAR / 8;
    p.arrangement.clips.retain(|c| !(c.audio && c.start < loop_len && roles.get(c.lane) == Some(&Role::Hat) && c.start % eighth != 0));
    for i in patterns_of(p, roles, Role::Hat, loop_len) {
        p.patterns[i].notes.retain(|n| n.start % eighth == 0);
    }
}

/// Space: every melody track gets a channel of its own with a slow flanger and a big, long reverb.
fn space_melody(p: &mut Project, roles: &[Role]) {
    p.auto_channels();
    p.insert_fx.resize_with(NUM_INSERTS, Vec::new);
    for (lane, t) in p.arrangement.tracks.iter().enumerate() {
        if roles.get(lane) != Some(&Role::Melody) {
            continue;
        }
        let Some(i) = t.output.filter(|&i| i < NUM_INSERTS) else { continue };
        if p.insert_fx[i].iter().all(|s| s.empty) {
            let mut flanger = FxSlot::new(FxKind::Flanger);
            flanger.wet = 0.35;
            p.insert_fx[i] = vec![flanger, fx(FxKind::Reverb, &[0.85, 0.45, 0.32, 1.0])];
        }
    }
}

/// A synth note of a tick or two is a click, not a note: it gets up to the next note (an eighth at most, a 16th at least).
/// Samplers and drums keep theirs: a one-shot plays whole anyway.
fn fix_clicks(p: &mut Project, roles: &[Role]) {
    let a = &p.arrangement;
    let mut synth_patterns: Vec<usize> = a.clips.iter()
        .filter(|c| !c.audio && matches!(roles.get(c.lane), Some(Role::Melody | Role::Bass)))
        .filter(|c| !matches!(a.tracks[c.lane].instrument, Some(Track::Sampler | Track::Drums)) && a.tracks[c.lane].plugin.is_none())
        .map(|c| c.pattern).collect();
    synth_patterns.sort_unstable();
    synth_patterns.dedup();
    for i in synth_patterns {
        let Some(pat) = p.patterns.get_mut(i) else { continue };
        let starts: Vec<u32> = pat.notes.iter().map(|n| n.start).collect();
        for n in pat.notes.iter_mut().filter(|n| n.len < 6) {
            let next = starts.iter().filter(|&&s| s > n.start).min().map_or(48, |s| s - n.start);
            n.len = next.clamp(24, 48);
        }
    }
}

/// A look at the beat in a few lines: tempo, key, loop, what every track does, what is missing and what is wrong.
pub fn analyze(p: &Project) -> Vec<String> {
    let roles = roles(p);
    let a = &p.arrangement;
    let mut out = Vec::new();
    let end = a.song_end_bar();
    let lb = loop_bars(p, &roles);
    out.push(format!("Темп {:.0} BPM · {} тактов в аранжировке{}", p.bpm, end, match lb {
        Some(n) => format!(" · петля {n} такт."),
        None => format!(" · длиннее петли: сборка возьмёт первые {} такт.", if repeats(p, &roles, 4) { 4 } else { 8 }),
    }));
    // key: the scale whose notes cover most of the played notes (weighted by length), tonic by the most played note
    let mut hist = [0f32; 12];
    for c in a.clips.iter().filter(|c| !c.audio && roles.get(c.lane).is_some_and(|r| matches!(r, Role::Melody | Role::Bass))) {
        if let Some(pat) = p.patterns.get(c.pattern) {
            for n in &pat.notes {
                hist[(n.pitch % 12) as usize] += n.len.max(12) as f32;
            }
        }
    }
    const NAMES: [&str; 12] = ["C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B"];
    if hist.iter().sum::<f32>() > 0.0 {
        let minor = [0, 2, 3, 5, 7, 8, 10];
        let score = |root: usize| minor.iter().map(|i| hist[(root + i) % 12]).sum::<f32>() + hist[root] * 0.5 + hist[(root + 7) % 12] * 0.25;
        let root = (0..12).max_by(|&x, &y| score(x).total_cmp(&score(y))).unwrap_or(0);
        out.push(format!("Тональность: {} минор (или {} мажор)", NAMES[root], NAMES[(root + 3) % 12]));
    }
    for (lane, t) in a.tracks.iter().enumerate() {
        let role = roles[lane];
        let clips = a.clips.iter().filter(|c| c.lane == lane).count();
        if clips == 0 {
            continue;
        }
        let what = match role {
            Role::Kick => "кик",
            Role::Snare => "снейр/клэп",
            Role::Hat => "хэты",
            Role::OpenHat => "открытый хэт",
            Role::Perc => "перкуссия",
            Role::Bass => "808/бас",
            Role::Melody => "мелодия",
            Role::Skip => if t.rendered_mix { "рендер микса" } else { "—" },
        };
        let sound = t.plugin.as_ref().map(|pl| pl.name.clone())
            .or_else(|| t.instrument.filter(|i| *i != Track::Sampler).map(|i| i.name().to_string()))
            .or_else(|| t.sampler.sample.as_ref().map(|s| s.name.clone()))
            .or_else(|| a.clips.iter().find(|c| c.lane == lane && c.audio).and_then(|c| p.audio_pool.get(c.pattern)).map(|s| s.name.clone()))
            .unwrap_or_default();
        out.push(format!("  {} — {what}{}{}", t.name, if sound.is_empty() { String::new() } else { format!(" ({sound})") }, if t.mute { " · выключена" } else { "" }));
    }
    let mut miss = Vec::new();
    for (role, name) in [(Role::Kick, "кика"), (Role::Snare, "снейра/клэпа"), (Role::Hat, "хэтов"), (Role::Bass, "808"), (Role::Melody, "мелодии")] {
        if !roles.contains(&role) {
            miss.push(name);
        }
    }
    if !miss.is_empty() {
        out.push(format!("Нет: {}", miss.join(", ")));
    }
    // problems
    let mut issues = Vec::new();
    if a.tracks.iter().any(|t| t.rendered_mix && !t.mute) && a.tracks.iter().enumerate().any(|(l, t)| t.mute && roles[l] != Role::Skip) {
        issues.push("играет рендер микса, а сами дорожки выключены: правки дорожек не слышно".to_string());
    }
    let clicks: usize = a.clips.iter().filter(|c| !c.audio && matches!(roles.get(c.lane), Some(Role::Melody | Role::Bass)) && !matches!(a.tracks[c.lane].instrument, Some(Track::Sampler | Track::Drums)))
        .filter_map(|c| p.patterns.get(c.pattern)).map(|pat| pat.notes.iter().filter(|n| n.len < 6).count()).sum();
    if clicks > 0 {
        issues.push(format!("{clicks} нот длиной в пару тиков на синтах: звучат щелчком (сборка трека их растянет)"));
    }
    let slips = a.clips.iter().filter(|c| c.len <= 1).count();
    if slips > 0 {
        issues.push(format!("{slips} клипов длиной в 1 тик: удар двоится (сборка трека их уберёт)"));
    }
    if p.insert_fx.iter().flatten().chain(&p.master_chain).all(|s| s.empty) {
        issues.push("ни одного эффекта в микшере: попробуй Автосведение".into());
    }
    if issues.is_empty() {
        out.push("Проблем не нашёл".into());
    } else {
        out.push("Проблемы:".into());
        out.extend(issues.into_iter().map(|i| format!("  • {i}")));
    }
    out
}

/// How the 808 sounds after the mix.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum MixStyle {
    /// weight and a little tube, it stays round
    Clean,
    /// drive, fold and a clipper: loud, dirty and flat
    Torn,
}

fn fx(kind: FxKind, vals: &[f32]) -> FxSlot {
    let mut s = FxSlot::new(kind);
    for (i, v) in vals.iter().enumerate() {
        s.set(i, *v);
    }
    s
}

fn chain(bus: Role, style: MixStyle) -> Vec<FxSlot> {
    match bus {
        Role::Bass => match style {
            MixStyle::Clean => vec![
                fx(FxKind::ParaEq, &[55.0, 2.0, 300.0, -3.0, 8000.0, 0.0, 1.0]),
                fx(FxKind::Saturator, &[8.0, 1.0, 6000.0, 0.5, -2.0]),
                fx(FxKind::Utility, &[0.0, 0.0, 0.0, 1.0]),
            ],
            MixStyle::Torn => vec![
                fx(FxKind::ParaEq, &[55.0, 3.0, 300.0, -4.0, 8000.0, 0.0, 1.0]),
                fx(FxKind::Distortion, &[0.65, 3500.0, 1.0, -5.0]),
                fx(FxKind::Saturator, &[14.0, 2.0, 5000.0, 0.35, -3.0]),
                fx(FxKind::Clipper, &[-9.0, 0.15, 2.0, 1.0]),
                fx(FxKind::Utility, &[0.0, 0.0, 0.0, 1.0]),
            ],
        },
        Role::Melody => vec![
            fx(FxKind::Filter, &[1.0, 180.0, 0.1, 1.0]),
            fx(FxKind::Reverb, &[0.55, 0.5, 0.18, 1.0]),
            fx(FxKind::Delay, &[0.75, 0.3, 0.14, 1.0]),
            fx(FxKind::Widener, &[1.3, 0.0, 0.0, 150.0]),
        ],
        _ => vec![fx(FxKind::Compressor, &[-14.0, 3.0, 2.0, 0.65]), fx(FxKind::Saturator, &[4.0, 0.0, 12000.0, 0.45, -1.0])],
    }
}

/// Routes every track into its own channel and the channels into three buses (Drums, 808, Melody) with built-in
/// effects; the kicks duck the 808 and, a little, the melody. Inserts with the user's own effects are kept.
pub fn auto_mix(p: &mut Project, style: MixStyle) -> Result<String, String> {
    let roles = roles(p);
    if !roles.iter().any(|r| *r != Role::Skip) {
        return Err("Нечего сводить: нет дорожек с клипами".into());
    }
    p.insert_roles.resize(NUM_INSERTS, ROLE_FREE);
    p.insert_fx.resize_with(NUM_INSERTS, Vec::new);
    p.duck.resize(NUM_INSERTS, 0.0);
    let ch = |i: usize| NUM_CH + i;
    // an insert we may take: no effects of the user, nothing playing into it and not one of the buses of a previous run
    let used: Vec<usize> = p.arrangement.tracks.iter().filter_map(|t| t.output)
        .chain((0..NUM_INSERTS).filter_map(|i| p.channels[ch(i)].output)).collect();
    let ours = |p: &Project, i: usize| p.insert_roles[i] == ROLE_BUS && ["Drums", "808", "Melody"].contains(&p.channels[ch(i)].name.as_str());
    let mut free: Vec<usize> = (0..NUM_INSERTS)
        .filter(|&i| p.insert_fx[i].iter().all(|s| s.empty) && !used.contains(&i) && !ours(p, i)).collect();
    // the buses: the ones a previous run made, else free inserts from the end
    let bus_of = |name: &str, p: &mut Project, free: &mut Vec<usize>| -> Result<usize, String> {
        if let Some(i) = (0..NUM_INSERTS).find(|&i| p.insert_roles[i] == ROLE_BUS && p.channels[ch(i)].name == name) {
            return Ok(i);
        }
        let i = free.pop().ok_or("Нет свободных инсертов в микшере")?;
        p.insert_roles[i] = ROLE_BUS;
        p.channels[ch(i)].name = name.into();
        p.channels[ch(i)].output = None;
        Ok(i)
    };
    let drums = bus_of("Drums", p, &mut free)?;
    let bass = bus_of("808", p, &mut free)?;
    let melody = bus_of("Melody", p, &mut free)?;
    free.reverse();
    let mut free = free.into_iter();
    let mut pan_side = -1.0;
    let mut routed = 0;
    let mut shared: Vec<(Role, usize)> = Vec::new();
    for lane in 0..p.arrangement.tracks.len() {
        let role = roles[lane];
        if role == Role::Skip {
            continue;
        }
        let bus = match role {
            Role::Bass => bass,
            Role::Melody => melody,
            _ => drums,
        };
        // the channel the track already plays into stays its channel (with its effects); else a free one
        // out of inserts: the track shares the channel of the last track of its kind
        let own = p.arrangement.tracks[lane].output.filter(|&i| i < NUM_INSERTS && p.insert_roles[i] != ROLE_BUS);
        let Some(insert) = own.or_else(|| free.next()).or_else(|| shared.iter().rev().find(|(r, _)| *r == role).map(|(_, i)| *i)) else {
            continue;
        };
        shared.push((role, insert));
        p.insert_roles[insert] = ROLE_CHANNEL;
        let (vol, pan) = match role {
            Role::Kick => (0.95, 0.0),
            Role::Snare => (0.8, 0.0),
            Role::Hat => (0.55, 0.12),
            Role::OpenHat => (0.5, -0.12),
            Role::Perc => (0.6, -0.2),
            Role::Bass => (0.9, 0.0),
            _ => {
                pan_side = -pan_side;
                (1.0, 0.15 * pan_side)
            }
        };
        let c = &mut p.channels[ch(insert)];
        c.name = p.arrangement.tracks[lane].name.clone();
        c.volume = vol;
        c.pan = pan;
        c.output = Some(bus);
        let t = &mut p.arrangement.tracks[lane];
        t.output = Some(insert);
        t.sidechain_src = role == Role::Kick;
        routed += 1;
    }
    for (bus, role, vol) in [(drums, Role::Kick, 0.75), (bass, Role::Bass, 0.8), (melody, Role::Melody, 1.0)] {
        p.insert_fx[bus] = chain(role, style);
        p.channels[ch(bus)].volume = vol;
        p.channels[ch(bus)].pan = 0.0;
    }
    let kicks = roles.contains(&Role::Kick);
    p.duck[bass] = if kicks { 0.55 } else { 0.0 };
    p.duck[melody] = if kicks { 0.12 } else { 0.0 };
    // the master: a little air and glue, only when the user has no chain of their own there
    if p.master_chain.iter().all(|s| s.empty) {
        p.master_chain = vec![fx(FxKind::ParaEq, &[40.0, 0.0, 1200.0, 0.0, 10000.0, 1.5, 0.8]), fx(FxKind::Compressor, &[-10.0, 2.0, 1.0, 1.0])];
    }
    let side = if kicks { ", кик качает 808" } else { "" };
    let dirt = if style == MixStyle::Torn { "рваный 808" } else { "чистый 808" };
    Ok(format!("Сведено: {routed} дорожек → Drums, 808, Melody · {dirt}{side}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::arrangement::Arrangement;

    /// a 4-bar loop like a real beat: a kick, an 808 and a melody on MIDI tracks named the way people name them
    fn beat() -> Project {
        let mut p = Project::default();
        p.bpm = 90.0;
        p.arrangement = Arrangement { tracks: Arrangement::starter_tracks(), ..Default::default() };
        let names = ["Kick", "808", "Keys"];
        for (lane, name) in names.iter().enumerate() {
            p.arrangement.tracks[lane].name = (*name).into();
            p.arrangement.clips.push(Clip::bars(0, lane, 0, 4, false));
        }
        p
    }

    #[test]
    fn a_loop_becomes_a_song_with_a_quiet_intro() {
        let mut p = beat();
        let msg = build_song_variant(&mut p, Style::Classic, 0).unwrap();
        assert!(msg.contains("44"), "{msg}");
        let at = |lane: usize, bar: u32| p.arrangement.clips.iter().any(|c| c.lane == lane && c.start == bar * TICKS_PER_BAR);
        assert!(at(2, 0) && !at(0, 0) && !at(1, 0), "the intro is the melody alone");
        assert!(at(0, 4) && at(1, 4) && at(2, 4), "everything in the hook");
        assert!(!at(0, 28) && at(1, 28), "no drums in the break");
        assert!(p.arrangement.song_end_bar() <= 44);
        // the hook loop stops before the gap
        assert!(p.arrangement.clips.iter().all(|c| c.start + c.len <= 44 * TICKS_PER_BAR));
    }

    #[test]
    fn every_style_and_variant_builds() {
        for style in Style::ALL {
            for v in 0..12 {
                let mut p = beat();
                let msg = build_song_variant(&mut p, style, v).unwrap();
                let end = p.arrangement.song_end_bar();
                assert!((40..=76).contains(&end), "{style:?} {v}: {end} bars, {msg}");
                // the kick never plays in the intro (the shortest one, of the third shape, is 2 bars)
                assert!(!p.arrangement.clips.iter().any(|c| c.lane == 0 && c.start < 2 * TICKS_PER_BAR), "{style:?} {v}");
            }
        }
    }

    #[test]
    fn a_built_song_is_built_again_from_its_first_bars() {
        let mut p = beat();
        build_song_variant(&mut p, Style::Classic, 0).unwrap();
        let msg = build_song_variant(&mut p, Style::Rage, 1).unwrap();
        assert!(msg.contains("первые"), "{msg}");
        assert!(p.arrangement.song_end_bar() <= 60);
    }

    #[test]
    fn the_analysis_names_the_tracks() {
        let p = beat();
        let text = analyze(&p).join("\n");
        assert!(text.contains("Kick — кик") && text.contains("808 — 808/бас") && text.contains("Keys — мелодия"), "{text}");
    }

    #[test]
    fn the_mix_routes_into_three_buses_and_the_kick_ducks_the_808() {
        let mut p = beat();
        auto_mix(&mut p, MixStyle::Torn).unwrap();
        let out = |lane: usize| p.arrangement.tracks[lane].output.unwrap();
        let bus = |lane: usize| p.channels[NUM_CH + out(lane)].output.unwrap();
        assert_eq!(p.channels[NUM_CH + bus(0)].name, "Drums");
        assert_eq!(p.channels[NUM_CH + bus(1)].name, "808");
        assert_eq!(p.channels[NUM_CH + bus(2)].name, "Melody");
        assert!(p.arrangement.tracks[0].sidechain_src && p.duck[bus(1)] > 0.5);
        assert!(p.insert_fx[bus(1)].iter().any(|s| s.kind == FxKind::Clipper));
        // a second run reuses everything instead of taking new inserts
        let (before, bass) = (p.insert_roles.clone(), bus(1));
        auto_mix(&mut p, MixStyle::Clean).unwrap();
        assert_eq!(before, p.insert_roles);
        assert!(!p.insert_fx[bass].iter().any(|s| s.kind == FxKind::Clipper));
    }
}

/// Runs both tools on a real project: WINTERIA_PROJ in, WINTERIA_OUT (a new .w3d) out, WINTERIA_STYLE=clean for a clean 808.
#[cfg(test)]
mod project_check {
    use super::*;

    #[test]
    #[ignore]
    fn builds_and_mixes_a_project_file() {
        let src = std::env::var("WINTERIA_PROJ").expect("WINTERIA_PROJ");
        let dst = std::env::var("WINTERIA_OUT").expect("WINTERIA_OUT");
        let (mut p, _) = Project::load(std::path::Path::new(&src)).unwrap();
        println!("{}", analyze(&p).join("\n"));
        let style = match std::env::var("WINTERIA_SONG").as_deref() { Ok("bouncy") => Style::Bouncy, Ok("rage") => Style::Rage, Ok("space") => Style::Space, _ => Style::Classic };
        let variant = std::env::var("WINTERIA_VARIANT").ok().and_then(|v| v.parse().ok()).unwrap_or(0);
        println!("{}", build_song_variant(&mut p, style, variant).unwrap());
        let style = if std::env::var("WINTERIA_STYLE").is_ok_and(|s| s == "clean") { MixStyle::Clean } else { MixStyle::Torn };
        println!("{}", auto_mix(&mut p, style).unwrap_or_else(|e| panic!("{e}")));
        p.save(std::path::Path::new(&dst)).unwrap();
    }
}
