//! Arrangement model: MIDI tracks (pattern clips) and Audio tracks (sample clips) on a bar timeline.
use crate::piano_roll::Track;
use crate::sequencer::TICKS_PER_BAR;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Debug)]
pub enum TrackKind {
    Midi,
    Audio,
}

/// The settings of the synths of one track. A track that has `own` set plays its instrument with these, so two tracks with
/// the same plugin are two independent plugins (before, every track of a kind shared one set of knobs).
#[derive(Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct LaneSynths {
    #[serde(default)]
    pub own: bool,
    #[serde(default)]
    pub synth: crate::instruments::SynthParams,
    #[serde(default)]
    pub bass: crate::instruments::Bass808Params,
    #[serde(default)]
    pub wt: crate::instruments::WavetableParams,
    #[serde(default)]
    pub analog: crate::instruments::AnalogParams,
    #[serde(default)]
    pub prism: crate::instruments::PrismParams,
    #[serde(default)]
    pub sakura: crate::instruments::SakuraParams,
}

/// One breakpoint of an automation curve: the value (a level multiplier, 1.0 = unchanged) at a tick of the song.
#[derive(Clone, Copy, PartialEq, Serialize, Deserialize, Debug)]
pub struct AutoPoint {
    pub tick: u32,
    pub v: f32,
    /// bend of the segment that starts at this point (-1..1): 0 straight, > 0 slow start / fast end, < 0 fast start / slow end
    #[serde(default)]
    pub curve: f32,
}

/// The shape of one segment: `t` 0..1 along it, `curve` -1..1 (0 = straight line).
pub fn bend(t: f32, curve: f32) -> f32 {
    if curve.abs() < 0.001 {
        t
    } else {
        t.clamp(0.0, 1.0).powf(2f32.powf(curve.clamp(-1.0, 1.0) * 2.0))
    }
}

/// The curve value a segment has at its middle (for drawing the bend handle).
pub fn curve_for_mid(v0: f32, v1: f32, mid: f32) -> f32 {
    let span = v1 - v0;
    if span.abs() < 1e-4 {
        return 0.0;
    }
    let f = ((mid - v0) / span).clamp(0.03, 0.97);
    // f = 0.5^p  ->  p = ln f / ln 0.5, curve = log2(p) / 2
    let p = f.ln() / 0.5f32.ln();
    (p.log2() / 2.0).clamp(-1.0, 1.0)
}

/// Value of the curve at `tick`: linear between points, held before the first and after the last. None without points.
pub fn auto_at(points: &[AutoPoint], tick: u32) -> Option<f32> {
    let first = points.first()?;
    if tick <= first.tick {
        return Some(first.v);
    }
    for w in points.windows(2) {
        if tick <= w[1].tick {
            let span = (w[1].tick - w[0].tick).max(1) as f32;
            let t = (tick - w[0].tick) as f32 / span;
            return Some(w[0].v + (w[1].v - w[0].v) * bend(t, w[0].curve));
        }
    }
    points.last().map(|p| p.v)
}

/// A time-bounded envelope for one parameter of a track's insert effect.
#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub struct FxAutomationClip {
    pub effect: u64,
    pub param: usize,
    pub label: String,
    pub start: u32,
    pub len: u32,
    pub min: f32,
    pub max: f32,
    pub points: Vec<AutoPoint>,
}

impl FxAutomationClip {
    pub fn end(&self) -> u32 {
        self.start.saturating_add(self.len)
    }

    pub fn value_at(&self, tick: u32) -> Option<f32> {
        if !(self.start..self.end()).contains(&tick) {
            return None;
        }
        let level = auto_at(&self.points, tick - self.start)?;
        level.is_finite().then(|| self.min + (self.max - self.min) * level.clamp(0.0, 1.0))
    }

    pub fn overlaps(&self, other: &Self) -> bool {
        self.effect == other.effect && self.param == other.param
            && self.start < other.end() && other.start < self.end()
    }
}

#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub struct ArrTrack {
    pub name: String,
    pub kind: TrackKind,
    /// Sample pool entry used when tapping an empty cell on this audio track.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub audio_brush: Option<usize>,
    /// An imported Playlist mix already contains the audio-channel mix.
    #[serde(default)]
    pub rendered_mix: bool,
    pub mute: bool,
    /// MIDI tracks: every note plays this instrument (None = the instrument stored in each note)
    #[serde(default)]
    pub instrument: Option<Track>,
    /// Mixer insert this track plays through (None = the instrument's own mixer channel)
    #[serde(default)]
    pub output: Option<usize>,
    /// semitones (MIDI: shifts notes; audio: resamples the sound)
    #[serde(default)]
    pub transpose: i32,
    /// a freshly added MIDI track has no sound: silent until a synth is dropped on it
    #[serde(default)]
    pub blank: bool,
    /// the sound of this track when its instrument is the 808 Sampler (drop a WAV on a MIDI track)
    #[serde(default)]
    pub sampler: crate::instruments::sampler::SamplerParams,
    /// only soloed tracks are heard while any track is soloed
    #[serde(default)]
    pub solo: bool,
    /// record-armed: recorded notes go to this track
    #[serde(default)]
    pub arm: bool,
    /// input source, an index into `input_names`
    #[serde(default)]
    pub input: u8,
    /// track level (1.0 = unity): scales note velocity / clip volume
    #[serde(default = "unit_gain")]
    pub volume: f32,
    /// the track's own synth settings (see `LaneSynths`)
    #[serde(default)]
    pub snd: LaneSynths,
    /// the hits of this track (its notes / audio clips starting) duck the inserts that have a Duck amount: sidechain without a plugin
    #[serde(default)]
    pub sidechain_src: bool,
    /// level automation of this track (empty = none)
    #[serde(default)]
    pub auto_vol: Vec<AutoPoint>,
    /// folder this track belongs to (0 = none, otherwise a `TrackGroup::id`)
    #[serde(default)]
    pub group: u16,
    #[serde(default)]
    pub playlist_locked: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub fx_automation: Vec<FxAutomationClip>,
    /// a VST3 / VST2 / CLAP instrument that plays the notes of this MIDI track instead of the built-in synths
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub plugin: Option<crate::plugin_host::PluginRef>,
    /// a frozen track: its sound rendered to audio once; while frozen the player plays that instead of its synths and effects
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub frozen: Option<Frozen>,
}

/// The rendered sound of a frozen track (`ArrTrack::frozen`).
#[derive(Clone, Copy, PartialEq, Serialize, Deserialize, Debug)]
pub struct Frozen {
    /// the render in `Project::audio_pool`: the track from the start of the song, through its own channel, up to `to`
    pub pool: usize,
    /// where the render plays into: a bus insert, or None for the master
    pub to: Option<usize>,
    /// how long it lasts, in ticks from the start of the song
    pub len: u32,
}

/// A folder of tracks in the Playlist: collapsed, only its first track shows (the others are hidden but still play).
#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub struct TrackGroup {
    pub id: u16,
    pub name: String,
    #[serde(default)]
    pub collapsed: bool,
}

/// Input sources offered by a track's header.
pub fn input_names(kind: TrackKind) -> &'static [&'static str] {
    match kind {
        TrackKind::Midi => &["All Ins", "Keyboard", "MIDI device", "No Input"],
        TrackKind::Audio => &["No Input", "Ext. In 1/2"],
    }
}

/// A clip on a track. Positions are in ticks (96 per quarter note, 384 per bar), so clips can sit on any grid.
#[derive(Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Clip {
    /// pattern index (MIDI track) or index into `Project::audio_pool` (audio track, `audio == true`)
    pub pattern: usize,
    pub lane: usize,
    /// start in ticks (files from before sub-bar clips stored whole bars here under the name `start_bar`)
    #[serde(alias = "start_bar")]
    pub start: u32,
    /// length in ticks (formerly `bars`)
    #[serde(alias = "bars")]
    pub len: u32,
    #[serde(default)]
    pub audio: bool,
    /// ticks of the clip's content that are skipped at its start (a clip cut in two plays on where the first half stopped)
    #[serde(default)]
    pub offset: u32,
    /// the clip does not play (FL's clip mute); its look stays
    #[serde(default)]
    pub mute: bool,
    /// audio clips: play the sound backwards (Ableton's Rev)
    #[serde(default)]
    pub reverse: bool,
    /// audio clips: fade in / out in ticks
    #[serde(default)]
    pub fade_in: u32,
    #[serde(default)]
    pub fade_out: u32,
    /// semitones: audio clips are resampled (pitch and speed move together, like FL), MIDI clips transpose their notes
    #[serde(default)]
    pub pitch: i8,
    /// Volume multiplier for MIDI and audio clips.
    #[serde(default = "unit_gain")]
    pub gain: f32,
    /// audio clips: the project tempo the clip was laid out at, which is also the tempo of its sound (0 = not stamped yet)
    #[serde(default)]
    pub warp: f32,
    /// audio clips: the sound follows the tempo of the project and its pitch can change without changing its speed
    #[serde(default)]
    pub keep: bool,
    /// audio clips: warp markers (Ableton's): a moment of the sound pinned to a moment of the clip; between them the sound
    /// is stretched or squeezed with its pitch kept
    #[serde(default, skip_serializing_if = "WarpMarks::is_empty")]
    pub marks: WarpMarks,
}

fn unit_gain() -> f32 {
    1.0
}

/// the most warp markers one clip has
pub const MAX_WARP: usize = 8;

/// Warp markers of an audio clip: (`src`, `dst`) pairs in ticks. `src` is a place in the sound (the clip's own ticks, counted
/// like `Clip::offset`), `dst` the place in the clip it plays at (from the clip's start). Sorted, both rising.
#[derive(Clone, Copy, PartialEq, Default, Debug)]
pub struct WarpMarks {
    n: u8,
    m: [(u32, u32); MAX_WARP],
}

impl WarpMarks {
    pub fn is_empty(&self) -> bool {
        self.n == 0
    }
    pub fn len(&self) -> usize {
        self.n as usize
    }
    pub fn as_slice(&self) -> &[(u32, u32)] {
        &self.m[..self.n as usize]
    }
    pub fn clear(&mut self) {
        self.n = 0;
    }
    /// adds a marker (false when there is no room or it would cross a neighbour)
    pub fn add(&mut self, src: u32, dst: u32) -> bool {
        if self.len() >= MAX_WARP || self.as_slice().iter().any(|&(s, d)| s == src || d == dst) {
            return false;
        }
        let at = self.as_slice().iter().position(|&(s, _)| s > src).unwrap_or(self.len());
        if (at > 0 && self.m[at - 1].1 >= dst) || (at < self.len() && self.m[at].1 <= dst) {
            return false;
        }
        let n = self.len();
        self.m.copy_within(at..n, at + 1);
        self.m[at] = (src, dst);
        self.n += 1;
        true
    }
    pub fn remove(&mut self, k: usize) {
        if k < self.len() {
            let n = self.len();
            self.m.copy_within(k + 1..n, k);
            self.n -= 1;
        }
    }
    /// moves marker `k` to `dst`, kept between its neighbours and inside `0..len`
    pub fn set_dst(&mut self, k: usize, dst: u32, len: u32) {
        if k >= self.len() {
            return;
        }
        let lo = if k > 0 { self.m[k - 1].1 + 1 } else { 1 };
        let hi = if k + 1 < self.len() { self.m[k + 1].1.saturating_sub(1) } else { len.saturating_sub(1) };
        if lo <= hi {
            self.m[k].1 = dst.clamp(lo, hi);
        }
    }
}

impl Serialize for WarpMarks {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        self.as_slice().serialize(s)
    }
}

impl<'de> Deserialize<'de> for WarpMarks {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let list = Vec::<(u32, u32)>::deserialize(d)?;
        let mut marks = WarpMarks::default();
        for (src, dst) in list {
            marks.add(src, dst);
        }
        Ok(marks)
    }
}

/// One stretch of an audio clip between two warp markers, played like a clip of its own.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct WarpSeg {
    /// song ticks
    pub start: u32,
    pub len: u32,
    /// like `Clip::offset`, at this stretch's tempo
    pub offset: u32,
    /// like `Clip::warp`
    pub warp: f32,
    pub keep: bool,
    pub first: bool,
    pub last: bool,
}

impl Clip {
    pub fn new(pattern: usize, lane: usize, start: u32, len: u32, audio: bool) -> Clip {
        Clip { pattern, lane, start, len: len.max(1), audio, offset: 0, gain: 1.0, mute: false, reverse: false, fade_in: 0, fade_out: 0, pitch: 0, warp: 0.0, keep: false, marks: WarpMarks::default() }
    }

    /// The pinned points of a clip with warp markers, its two ends included: (place in the sound, place in the clip).
    /// None (0 points) when it plays as it is.
    fn warp_points(&self) -> ([(u32, u32); MAX_WARP + 2], usize) {
        // the clip's ends are pinned: its start to `offset`, its end to where the sound would be without markers
        let mut pts = [(0u32, 0u32); MAX_WARP + 2];
        let mut n = 0;
        if self.audio && !self.reverse && !self.marks.is_empty() {
            pts[0] = (self.offset, 0);
            n = 1;
            for &(src, dst) in self.marks.as_slice() {
                if dst > pts[n - 1].1 && dst < self.len && src > pts[n - 1].0 {
                    pts[n] = (src, dst);
                    n += 1;
                }
            }
            let end = (self.offset.saturating_add(self.len), self.len);
            if end.0 > pts[n - 1].0 {
                pts[n] = end;
                n += 1;
            } else {
                n = 0;
            }
        }
        (pts, n)
    }

    /// The place in the sound (ticks, like `offset`) heard `dst` ticks into the clip.
    pub fn warp_src_at(&self, dst: u32) -> u32 {
        let (pts, n) = self.warp_points();
        if n < 2 {
            return self.offset + dst;
        }
        let k = (0..n - 1).find(|&k| dst < pts[k + 1].1).unwrap_or(n - 2);
        let ((s0, d0), (s1, d1)) = (pts[k], pts[k + 1]);
        s0 + ((dst.saturating_sub(d0)) as f64 * (s1 - s0) as f64 / (d1 - d0).max(1) as f64).round() as u32
    }

    /// The stretches the clip plays: one (the clip itself) without warp markers, else one between each two markers.
    /// `bpm` stands for the clip's tempo when it has none yet. No allocation (the audio thread calls it).
    pub fn warp_segments(&self, bpm: f32) -> impl Iterator<Item = WarpSeg> + '_ {
        let plain = WarpSeg { start: self.start, len: self.len, offset: self.offset, warp: self.warp, keep: self.keep, first: true, last: true };
        let (pts, n) = self.warp_points();
        let warp = if self.warp > 0.0 { self.warp } else { bpm.max(20.0) };
        let start = self.start;
        let count = if n >= 2 { n - 1 } else { 0 };
        let one = (count == 0).then_some(plain);
        one.into_iter().chain((0..count).map(move |k| {
            let ((s0, d0), (s1, d1)) = (pts[k], pts[k + 1]);
            // this stretch plays (s1 - s0) ticks of sound in (d1 - d0) ticks of song: so much longer
            let longer = (d1 - d0) as f64 / (s1 - s0).max(1) as f64;
            WarpSeg {
                start: start + d0,
                len: d1 - d0,
                offset: (s0 as f64 * longer).round() as u32,
                warp: (warp as f64 * longer) as f32,
                keep: true,
                first: k == 0,
                last: k + 1 == count,
            }
        }))
    }

    /// a clip `bars` bars long that starts on bar `start_bar`
    pub fn bars(pattern: usize, lane: usize, start_bar: u32, bars: u32, audio: bool) -> Clip {
        Clip::new(pattern, lane, start_bar * TICKS_PER_BAR, bars.max(1) * TICKS_PER_BAR, audio)
    }
    pub fn start_tick(&self) -> u32 {
        self.start
    }
    pub fn end_tick(&self) -> u32 {
        self.start + self.len
    }
    pub fn start_bar(&self) -> u32 {
        self.start / TICKS_PER_BAR
    }
    /// the bar in which the clip ends (rounded up)
    pub fn end_bar(&self) -> u32 {
        (self.end_tick() + TICKS_PER_BAR - 1) / TICKS_PER_BAR
    }
    pub fn overlaps(&self, other: &Clip) -> bool {
        self.lane == other.lane && self.start < other.end_tick() && other.start < self.end_tick()
    }
}

#[derive(Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Arrangement {
    pub clips: Vec<Clip>,
    pub tracks: Vec<ArrTrack>,
    pub groups: Vec<TrackGroup>,
}

impl Arrangement {
    /// What a new empty project starts with: 3 MIDI tracks (silent until a plugin is dropped on them) and 3 audio tracks.
    pub fn starter_tracks() -> Vec<ArrTrack> {
        let mut t = vec![];
        for i in 1..=3 {
            t.push(ArrTrack { name: format!("MIDI {i}"), kind: TrackKind::Midi, mute: false, instrument: None, output: None, transpose: 0, blank: true, sampler: Default::default(), snd: Default::default(), auto_vol: Vec::new(), sidechain_src: false, audio_brush: None, rendered_mix: false, solo: false, arm: false, input: 0, volume: 1.0, group: 0, playlist_locked: false, fx_automation: Vec::new(), plugin: None, frozen: None });
        }
        for i in 1..=3 {
            t.push(ArrTrack { name: format!("Audio {i}"), kind: TrackKind::Audio, mute: false, instrument: None, output: None, transpose: 0, blank: false, sampler: Default::default(), snd: Default::default(), auto_vol: Vec::new(), sidechain_src: false, audio_brush: None, rendered_mix: false, solo: false, arm: false, input: 0, volume: 1.0, group: 0, playlist_locked: false, fx_automation: Vec::new(), plugin: None, frozen: None });
        }
        t
    }

    pub fn default_tracks() -> Vec<ArrTrack> {
        let mut t = vec![];
        for i in 1..=4 {
            t.push(ArrTrack { name: format!("MIDI {i}"), kind: TrackKind::Midi, mute: false, instrument: None, output: None, transpose: 0, blank: false, sampler: Default::default(), snd: Default::default(), auto_vol: Vec::new(), sidechain_src: false, audio_brush: None, rendered_mix: false, solo: false, arm: false, input: 0, volume: 1.0, group: 0, playlist_locked: false, fx_automation: Vec::new(), plugin: None, frozen: None });
        }
        for i in 1..=4 {
            t.push(ArrTrack { name: format!("Audio {i}"), kind: TrackKind::Audio, mute: false, instrument: None, output: None, transpose: 0, blank: false, sampler: Default::default(), snd: Default::default(), auto_vol: Vec::new(), sidechain_src: false, audio_brush: None, rendered_mix: false, solo: false, arm: false, input: 0, volume: 1.0, group: 0, playlist_locked: false, fx_automation: Vec::new(), plugin: None, frozen: None });
        }
        t
    }

    /// A new project starts without tracks. Only files / tests that have clips but no track list get the
    /// tracks those clips refer to.
    pub fn ensure_tracks(&mut self) {
        if self.tracks.is_empty() && !self.clips.is_empty() {
            let n = self.clips.iter().map(|c| c.lane + 1).max().unwrap_or(0);
            for l in 0..n {
                let audio = self.clips.iter().any(|c| c.lane == l && c.audio);
                self.add_track(if audio { TrackKind::Audio } else { TrackKind::Midi });
            }
        }
    }

    pub fn add_track(&mut self, kind: TrackKind) {
        let n = self.tracks.iter().filter(|t| t.kind == kind).count() + 1;
        let name = match kind {
            TrackKind::Midi => format!("MIDI {n}"),
            TrackKind::Audio => format!("Audio {n}"),
        };
        self.tracks.push(ArrTrack { name, kind, mute: false, instrument: None, output: None, transpose: 0, blank: kind == TrackKind::Midi, sampler: Default::default(), snd: Default::default(), auto_vol: Vec::new(), sidechain_src: false, audio_brush: None, rendered_mix: false, solo: false, arm: false, input: 0, volume: 1.0, group: 0, playlist_locked: false, fx_automation: Vec::new(), plugin: None, frozen: None });
    }

    /// a track inside a collapsed folder that is not the folder's first track: not drawn in the Playlist
    pub fn hidden(&self, lane: usize) -> bool {
        let g = self.tracks.get(lane).map_or(0, |t| t.group);
        g != 0 && self.groups.iter().any(|x| x.id == g && x.collapsed) && self.tracks.iter().position(|t| t.group == g) != Some(lane)
    }

    /// how many tracks a folder holds
    pub fn group_size(&self, g: u16) -> usize {
        self.tracks.iter().filter(|t| t.group == g).count()
    }

    pub fn group_playlist_track(&mut self, source: usize, target: Option<usize>, folder: Option<u16>) {
        if source >= self.tracks.len() || target == Some(source) {
            return;
        }
        let id = if let Some(target) = target.filter(|&lane| lane < self.tracks.len()) {
            let existing = self.tracks[target].group;
            if existing != 0 && self.groups.iter().any(|group| group.id == existing) {
                existing
            } else {
                let Some(id) = (1..=u16::MAX).find(|id| !self.groups.iter().any(|group| group.id == *id)) else { return; };
                self.groups.push(TrackGroup { id, name: format!("Group {id}"), collapsed: false });
                self.tracks[target].group = id;
                id
            }
        } else if let Some(id) = folder.filter(|id| *id != 0 && self.groups.iter().any(|group| group.id == *id)) {
            id
        } else {
            return;
        };
        self.tracks[source].group = id;
        self.prune_empty_groups();
    }

    /// a new folder holding this one track; others are added to it afterwards
    pub fn folder_around(&mut self, lane: usize) {
        if lane >= self.tracks.len() {
            return;
        }
        let Some(id) = (1..=u16::MAX).find(|id| !self.groups.iter().any(|group| group.id == *id)) else { return; };
        self.groups.push(TrackGroup { id, name: format!("Group {id}"), collapsed: false });
        self.tracks[lane].group = id;
        self.prune_empty_groups();
    }

    pub fn ungroup_playlist_track(&mut self, lane: usize) {
        if let Some(track) = self.tracks.get_mut(lane) {
            track.group = 0;
        }
        self.prune_empty_groups();
    }

    fn prune_empty_groups(&mut self) {
        self.groups.retain(|group| self.tracks.iter().any(|track| track.group == group.id));
    }

    pub fn remove_track(&mut self, lane: usize) {
        if lane >= self.tracks.len() || self.tracks.len() <= 1 {
            return;
        }
        self.tracks.remove(lane);
        self.prune_empty_groups();
        self.clips.retain(|c| c.lane != lane);
        for c in self.clips.iter_mut() {
            if c.lane > lane {
                c.lane -= 1;
            }
        }
    }

    /// muted, or a MIDI track that has no sound yet
    pub fn silent(&self, lane: usize) -> bool {
        self.tracks.get(lane).map(|t| t.mute || self.solo_blocks(lane) || (t.blank && t.instrument.is_none() && t.plugin.is_none())).unwrap_or(false)
    }

    pub fn muted(&self, lane: usize) -> bool {
        self.tracks.get(lane).map(|t| t.mute || self.solo_blocks(lane)).unwrap_or(false)
    }

    /// another track is soloed and this one is not
    fn solo_blocks(&self, lane: usize) -> bool {
        self.tracks.iter().any(|t| t.solo) && !self.tracks.get(lane).map_or(false, |t| t.solo)
    }

    pub fn kind(&self, lane: usize) -> TrackKind {
        self.tracks.get(lane).map(|t| t.kind).unwrap_or(TrackKind::Midi)
    }

    pub fn song_end_bar(&self) -> u32 {
        self.clips.iter().map(|c| c.end_bar()).max().unwrap_or(0)
    }

    pub fn can_place(&self, c: &Clip, ignore: Option<usize>) -> bool {
        self.clips.iter().enumerate().all(|(i, o)| Some(i) == ignore || !c.overlaps(o))
    }
}

#[cfg(test)]
mod warp_tests {
    use super::*;

    #[test]
    fn warp_markers_split_a_clip_into_stretches() {
        let mut clip = Clip::new(0, 0, 384, 384, true);
        clip.keep = true;
        clip.warp = 120.0;
        assert_eq!(clip.warp_segments(120.0).count(), 1);
        // the sound's middle (192) now plays a quarter into the clip: the first half twice as fast, the rest slower
        assert!(clip.marks.add(192, 96));
        let segs: Vec<WarpSeg> = clip.warp_segments(120.0).collect();
        assert_eq!(segs.len(), 2);
        assert_eq!((segs[0].start, segs[0].len, segs[0].offset), (384, 96, 0));
        assert!((segs[0].warp - 60.0).abs() < 1e-3);
        assert_eq!((segs[1].start, segs[1].len), (480, 288));
        assert!((segs[1].warp - 180.0).abs() < 1e-3);
        assert_eq!(segs[1].offset, 288);
        assert!(segs[0].first && !segs[0].last && segs[1].last);
        assert_eq!(clip.warp_src_at(96), 192);
        assert_eq!(clip.warp_src_at(48), 96);
        // markers that would cross are refused, moves stay between neighbours
        assert!(!clip.marks.add(100, 200));
        clip.marks.set_dst(0, 1000, clip.len);
        assert_eq!(clip.marks.as_slice()[0].1, 383);
        let text = serde_json::to_string(&clip).unwrap();
        let back: Clip = serde_json::from_str(&text).unwrap();
        assert_eq!(back.marks, clip.marks);
    }
}
