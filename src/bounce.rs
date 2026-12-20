//! "Split by channel" for Playlist clips: a clip that holds the whole beat (everything written in the Channel Rack) becomes
//! one MIDI track per channel, or one audio track per channel (each channel is rendered to a WAV and placed as audio clips).
use crate::arrangement::{ArrTrack, Clip, TrackKind};
use crate::audio_engine::export::{self, BitDepth, ExportSettings};
use crate::piano_roll::Track;
use crate::project::{Project, SampleData};
use crate::sequencer::*;
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// every drum lane and every instrument that has something in the pattern, as a pattern of its own
fn channel_parts(src: &Pattern) -> Vec<(String, Pattern, Option<Track>)> {
    let mut parts = Vec::new();
    for lane in 0..NUM_DRUMS {
        if src.drums[lane].iter().any(|s| s.on) {
            let mut p = Pattern::new(&format!("{} - {}", src.name, DRUM_NAMES[lane]), src.length_steps);
            p.clip_only = true;
            p.drums[lane] = src.drums[lane].clone();
            parts.push((DRUM_NAMES[lane].to_string(), p, None));
        }
    }
    for t in Track::ALL {
        if src.notes.iter().any(|n| n.track == t) {
            let mut p = Pattern::new(&format!("{} - {}", src.name, t.name()), src.length_steps);
            p.clip_only = true;
            p.notes = src.notes.iter().filter(|n| n.track == t).copied().collect();
            parts.push((t.name().to_string(), p, Some(t)));
        }
    }
    parts
}

/// the track called `name` of that kind, created when missing
fn lane_named(project: &mut Project, name: &str, kind: TrackKind, inst: Option<Track>) -> usize {
    if let Some(l) = project.arrangement.tracks.iter().position(|t| t.kind == kind && t.name == name) {
        return l;
    }
    project.arrangement.add_track(kind);
    let l = project.arrangement.tracks.len() - 1;
    let t = &mut project.arrangement.tracks[l];
    t.name = name.to_string();
    t.instrument = inst;
    t.blank = false;
    l
}

/// drop the track the beat was sent to when nothing is left on it
fn drop_if_empty(project: &mut Project, lane: usize, beat_name: &str) {
    let empty = project.arrangement.tracks.get(lane).map_or(false, |t| t.kind == TrackKind::Midi && t.instrument.is_none() && t.name == beat_name)
        && !project.arrangement.clips.iter().any(|c| c.lane == lane);
    if empty && project.arrangement.tracks.len() > 1 {
        project.arrangement.remove_track(lane);
        project.session.remove_lane(lane);
    }
}

/// Split clip `ci` into one MIDI track per channel. Returns the number of channels.
pub fn split_clip_midi(project: &mut Project, ci: usize) -> usize {
    let Some(c) = project.arrangement.clips.get(ci).copied() else { return 0 };
    if c.audio || c.pattern >= project.patterns.len() {
        return 0;
    }
    let src = project.patterns[c.pattern].clone();
    let parts = channel_parts(&src);
    if parts.is_empty() {
        return 0;
    }
    project.arrangement.clips.remove(ci);
    let mut count = 0;
    for (name, pat, inst) in parts {
        project.patterns.push(pat);
        let pi = project.patterns.len() - 1;
        let lane = lane_named(project, &name, TrackKind::Midi, inst);
        let clip = Clip { pattern: pi, lane, start: c.start, len: c.len, audio: false, offset: c.offset, gain: 1.0, mute: false, reverse: false, fade_in: 0, fade_out: 0, pitch: 0, warp: 0.0, keep: false, marks: Default::default() };
        if project.arrangement.can_place(&clip, None) {
            project.arrangement.clips.push(clip);
            count += 1;
        }
    }
    drop_if_empty(project, c.lane, &src.name);
    project.order_tracks();
    count
}

/// Split clip `ci` into one audio track per channel: each channel is rendered (through the mixer and master chain) to a
/// WAV in the `bounces` folder and placed as audio clips. Returns the number of channels.
pub fn split_clip_audio(project: &mut Project, ci: usize) -> Result<usize, String> {
    split_clip_audio_in(project, ci, Path::new("bounces"))
}

pub fn split_clip_audio_in(project: &mut Project, ci: usize, dir: &Path) -> Result<usize, String> {
    let Some(c) = project.arrangement.clips.get(ci).copied() else { return Ok(0) };
    if c.audio || c.pattern >= project.patterns.len() {
        return Ok(0);
    }
    let src = project.patterns[c.pattern].clone();
    let parts = channel_parts(&src);
    if parts.is_empty() {
        return Ok(0);
    }
    std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let bars = ((src.len_ticks() + TICKS_PER_BAR - 1) / TICKS_PER_BAR).max(1);
    let one = bars * TICKS_PER_BAR;
    let settings = ExportSettings { sample_rate: 48000, depth: BitDepth::Pcm16, bars, tail_secs: 0.0 };
    let clean = |s: &str| -> String { s.chars().map(|ch| if ch.is_alphanumeric() { ch } else { '_' }).collect() };
    let mut rendered: Vec<(String, usize)> = Vec::new();
    for (name, pat, _) in parts {
        // render this channel alone: the same project, but only this part of the pattern
        let mut q = project.clone();
        q.song_mode = false;
        q.metronome = false;
        q.patterns = vec![pat];
        q.current_pattern = 0;
        q.arrangement.clips.clear();
        let data = export::render(&q, &settings);
        if data.iter().fold(0.0f32, |m, v| m.max(v.abs())) < 1e-4 {
            continue;
        }
        let file: PathBuf = dir.join(format!("{}_{}_{}.wav", clean(&project.name), clean(&src.name), clean(&name)));
        export::write_wav(&file, &data, &settings)?;
        let idx = project.pool_index(&format!("{} - {}", src.name, name), &file.to_string_lossy(), Arc::new(SampleData::from_frames(settings.sample_rate, 2, &data)));
        rendered.push((name, idx));
    }
    if rendered.is_empty() {
        return Ok(0);
    }
    project.arrangement.clips.remove(ci);
    for (name, idx) in &rendered {
        let lane = lane_named(project, &format!("{name} (audio)"), TrackKind::Audio, None);
        let mut start = c.start;
        while start < c.end_tick() {
            let len = one.min(c.end_tick() - start);
            let clip = Clip::new(*idx, lane, start, len, true);
            if project.arrangement.can_place(&clip, None) {
                project.arrangement.clips.push(clip);
            }
            start += one;
        }
    }
    drop_if_empty(project, c.lane, &src.name);
    project.order_tracks();
    Ok(rendered.len())
}

/// Render one Playlist track (all its clips, its own synth settings, its insert effects) to a WAV and put it at once on a new
/// audio track under the others: "<name> (render)". The source track is muted so the render replaces it (unmute it to compare).
/// Returns the index of the new audio track, or Ok(None) when the track has nothing audible.
pub fn render_track_to_audio(project: &mut Project, lane: usize) -> Result<Option<usize>, String> {
    render_track_to_audio_in(project, lane, Path::new("bounces"))
}

pub fn render_track_to_audio_in(project: &mut Project, lane: usize, dir: &Path) -> Result<Option<usize>, String> {
    render_to_audio_in(project, Some(lane), dir)
}

pub fn render_mix_to_audio(project: &mut Project) -> Result<Option<usize>, String> {
    render_to_audio_in(project, None, Path::new("bounces"))
}

fn render_to_audio_in(project: &mut Project, lane: Option<usize>, dir: &Path) -> Result<Option<usize>, String> {
    let name = match lane {
        Some(lane) => match project.arrangement.tracks.get(lane) {
            Some(track) => track.name.clone(),
            None => return Ok(None),
        },
        None => "Сведение".to_owned(),
    };
    let mut q = project.clone();
    q.song_mode = true;
    q.metronome = false;
    q.loop_on = false;
    if let Some(lane) = lane {
        q.arrangement.clips.retain(|clip| clip.lane == lane);
        for track in &mut q.arrangement.tracks {
            track.solo = false;
        }
        q.arrangement.tracks[lane].mute = false;
    }
    if q.arrangement.clips.is_empty() {
        return Ok(None);
    }
    q.arrangement.clips.retain(|clip| !clip.mute && (lane.is_some() || !project.arrangement.muted(clip.lane)));
    if q.arrangement.clips.is_empty() {
        return Ok(None);
    }
    let bars = export::default_bars(&q).max(1);
    let settings = ExportSettings { sample_rate: 48000, depth: BitDepth::Pcm16, bars, tail_secs: 1.5 };
    // The imported track runs through the project's master chain on playback.
    q.master_fx = crate::project::MasterFx::default();
    q.master_volume = 1.0;
    q.master_chain.clear();
    q.master_auto.clear();
    let data = export::render(&q, &settings);
    if data.iter().fold(0.0f32, |m, v| m.max(v.abs())) < 1e-4 {
        return Ok(None);
    }
    let new_lane = store_render(project, dir, &name, &data, &settings, 0, None)?;
    if let Some(lane) = lane {
        project.arrangement.tracks[lane].mute = true;
        if project.arrangement.tracks[lane].solo {
            project.arrangement.tracks[lane].solo = false;
            project.arrangement.tracks[new_lane].solo = true;
        }
    } else {
        project.arrangement.tracks[new_lane].rendered_mix = true;
        for track in &mut project.arrangement.tracks[..new_lane] {
            track.mute = true;
            track.solo = false;
        }
    }
    project.song_mode = true;
    Ok(Some(new_lane))
}

/// Freezes track `lane` (Ableton's Freeze): its sound is rendered once — its synth or plugin, its own channel and effects,
/// up to the bus (or the master) it plays into — and from then on the player plays that render instead, so the track costs
/// no processor. The track keeps its clips and settings; `unfreeze_track` brings them back to life. The track's level and
/// mute stay live. Returns false when the track has nothing audible (nothing is frozen then).
pub fn freeze_track(project: &mut Project, lane: usize) -> Result<bool, String> {
    freeze_track_in(project, lane, Path::new("bounces"))
}

pub fn freeze_track_in(project: &mut Project, lane: usize, dir: &Path) -> Result<bool, String> {
    use crate::mixer::NUM_CH;
    let Some(track) = project.arrangement.tracks.get(lane) else { return Ok(false) };
    if track.frozen.is_some() { return Ok(true); }
    let name = track.name.clone();
    let to = project.track_bus(lane);
    let mut q = project.clone();
    q.song_mode = true;
    q.metronome = false;
    q.loop_on = false;
    q.arrangement.clips.retain(|clip| clip.lane == lane && !clip.mute);
    if q.arrangement.clips.is_empty() { return Ok(false); }
    for track in &mut q.arrangement.tracks { track.solo = false; }
    for channel in &mut q.channels { channel.solo = false; }
    // the live level of the track is applied on playback: rendered at unity, without its level curve
    let t = &mut q.arrangement.tracks[lane];
    t.mute = false;
    t.volume = 1.0;
    t.auto_vol.clear();
    // the bus it plays into stays live: in the render it lets the sound through untouched
    if let Some(bus) = to {
        if let Some(chain) = q.insert_fx.get_mut(bus) { chain.clear(); }
        let strip = &mut q.channels[NUM_CH + bus];
        (strip.volume, strip.pan, strip.mute, strip.solo, strip.output, strip.delay_send) = (1.0, 0.0, false, false, None, 0.0);
        if let Some(duck) = q.duck.get_mut(bus) { *duck = 0.0; }
    }
    q.master_fx = crate::project::MasterFx::default();
    q.master_volume = 1.0;
    q.master_chain.clear();
    q.master_auto.clear();
    q.punch = 0.0;
    let bars = export::default_bars(&q).max(1);
    let settings = ExportSettings { sample_rate: 48000, depth: BitDepth::Float32, bars, tail_secs: 2.0 };
    let data = export::render_raw(&q, &settings);
    if data.iter().fold(0.0f32, |m, v| m.max(v.abs())) < 1e-5 { return Ok(false); }
    let (file, writer) = reserve_wav(project, dir, &name, "freeze")?;
    if let Err(error) = export::write_wav_to(std::io::BufWriter::new(writer), &data, &settings) {
        let _ = std::fs::remove_file(&file);
        return Err(error);
    }
    let sound = SampleData::from_frames(settings.sample_rate, 2, &data);
    let secs = sound.mono.len() as f32 / settings.sample_rate as f32;
    let pool = project.pool_index(&format!("{name} · заморожено"), &file.to_string_lossy(), Arc::new(sound));
    let len = ((secs * project.bpm.max(20.0) / 60.0 * PPQ as f32).ceil() as u32).max(1);
    project.arrangement.tracks[lane].frozen = Some(crate::arrangement::Frozen { pool, to, len });
    Ok(true)
}

/// The track plays its own synths and effects again (the render stays in the pool and on disk).
pub fn unfreeze_track(project: &mut Project, lane: usize) {
    if let Some(track) = project.arrangement.tracks.get_mut(lane) { track.frozen = None; }
}

/// A new file for a rendered sound: existing ones are never overwritten.
fn reserve_wav(project: &Project, dir: &Path, name: &str, suffix: &str) -> Result<(PathBuf, std::fs::File), String> {
    std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let clean = |s: &str| -> String { s.chars().map(|ch| if ch.is_alphanumeric() { ch } else { '_' }).collect() };
    let base = format!("{}_{}_{suffix}", clean(&project.name), clean(name));
    (1_u32..).find_map(|take| {
        let name = if take == 1 { base.clone() } else { format!("{base}_{take}") };
        let path = dir.join(format!("{name}.wav"));
        match std::fs::OpenOptions::new().write(true).create_new(true).open(&path) {
            Ok(writer) => Some(Ok((path, writer))),
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => None,
            Err(error) => Some(Err(format!("{}: {error}", path.display()))),
        }
    }).ok_or("Could not reserve a render file")?
}

/// The audio clips `indices` become one kit on a new MIDI track: every different sound gets its own key from C2 (36) up, and
/// every clip becomes a note in its place, with its level, pitch, direction and fades. The audio clips are muted, not removed.
/// Returns the new track and the number of notes.
pub fn audio_clips_to_midi(project: &mut Project, indices: &[usize]) -> Result<(usize, usize), String> {
    audio_clips_to_midi_in(project, indices, Path::new("bounces"))
}

pub fn audio_clips_to_midi_in(project: &mut Project, indices: &[usize], dir: &Path) -> Result<(usize, usize), String> {
    use crate::instruments::sampler::{SamplerParams, MAX_SLICES};
    use crate::mixer::{CH_AUDIO, CH_BASS};
    const RATE: u32 = 48000;
    const ROOT: u8 = 36;
    if project.arrangement.tracks.len() >= crate::session::MAX_LANES {
        return Err("Слишком много дорожек: новую добавить некуда".into());
    }
    let mut picked: Vec<(usize, Clip)> = Vec::new();
    for &index in indices {
        let Some(clip) = project.arrangement.clips.get(index).copied().filter(|clip| clip.audio && !clip.mute) else { continue };
        let Some(track) = project.arrangement.tracks.get(clip.lane) else { continue };
        if track.playlist_locked {
            return Err("Сначала разблокируй выбранные дорожки".into());
        }
        if project.audio_pool.get(clip.pattern).is_some_and(|sound| sound.data.is_some()) {
            picked.push((index, clip));
        }
    }
    picked.sort_by_key(|(_, clip)| (clip.start, clip.lane));
    if picked.is_empty() {
        return Err("Выдели аудиоклипы, которые звучат".into());
    }
    let bpm = project.bpm.max(20.0) as f64;
    let seconds = |ticks: u32, bpm: f64| ticks as f64 / PPQ as f64 * 60.0 / bpm;

    // one key per sound as it is heard: the same file pitched or reversed differently is another sound
    let shift = |project: &Project, clip: &Clip| project.arrangement.tracks[clip.lane].transpose + clip.pitch as i32;
    let mut keys: Vec<(Clip, i32)> = Vec::new();
    let mut key_of = Vec::new();
    for (_, clip) in &picked {
        let semis = shift(project, clip);
        let same = |(other, other_semis): &(Clip, i32)| {
            let whole = clip.reverse || clip.fade_out > 0; // these sound different when the length differs
            other.pattern == clip.pattern && *other_semis == semis && other.offset == clip.offset && other.reverse == clip.reverse
                && other.fade_in == clip.fade_in && other.fade_out == clip.fade_out
                && other.keep == clip.keep && ((clip.offset == 0 && !clip.keep) || other.warp == clip.warp) && (!whole || other.len == clip.len)
        };
        let key = match keys.iter().position(same) {
            Some(key) => key,
            None => { keys.push((*clip, semis)); keys.len() - 1 }
        };
        keys[key].0.len = keys[key].0.len.max(clip.len);
        key_of.push(key);
    }
    if keys.len() > MAX_SLICES {
        return Err(format!("Слишком много разных звуков: {}, можно до {MAX_SLICES}", keys.len()));
    }
    let mut mono: Vec<f32> = Vec::new();
    let mut slices = Vec::new();
    for (clip, semis) in &keys {
        slices.push(mono.len() as u32);
        let Some((data, longer)) = crate::audio_engine::stretch::sound_of(project, clip) else { continue };
        let length = seconds(clip.len, bpm);
        let offset = seconds(clip.offset, if clip.warp > 0.0 { clip.warp as f64 } else { bpm }) * data.rate as f64 * longer;
        let last = (data.mono.len() as f64 - 2.0).max(0.0);
        let start = if clip.reverse { (offset + length * 2f64.powf(*semis as f64 / 12.0) * data.rate as f64).min(last).max(offset) } else { offset };
        let step = data.rate as f64 / RATE as f64 * 2f64.powf(*semis as f64 / 12.0) * if clip.reverse { -1.0 } else { 1.0 };
        let (fade_in, fade_out) = (seconds(clip.fade_in, bpm), seconds(clip.fade_out, bpm));
        for frame in 0..(length * RATE as f64) as usize {
            let at = start + step * frame as f64;
            if at < offset || at < 0.0 || at > last { break; }
            let time = frame as f64 / RATE as f64;
            let mut gain = 1.0f64;
            if fade_in > 0.0 { gain = gain.min(time / fade_in); }
            if fade_out > 0.0 { gain = gain.min(((length - time) / fade_out).clamp(0.0, 1.0)); }
            mono.push(crate::audio_engine::dsp::hermite(&data.mono, at as usize, at.fract() as f32) * gain as f32);
        }
        mono.extend([0.0; 64]);
        if mono.len() > RATE as usize * 58 {
            return Err("Звуки слишком длинные: вместе должно быть меньше минуты".into());
        }
    }

    // the sampler has its own mixer channel: take its level out, so the kit is as loud as the clips were
    let level = |clip: &Clip| {
        let track = &project.arrangement.tracks[clip.lane];
        let channel = if track.rendered_mix && track.output.is_none() { 1.0 } else { project.channels[CH_AUDIO].volume };
        clip.gain * track.volume * channel / project.channels[CH_BASS].volume.max(0.05)
    };
    let loudest = picked.iter().map(|(_, clip)| level(clip)).fold(0.0f32, f32::max).max(0.001);
    let output = project.arrangement.tracks[picked[0].1.lane].output;
    let output = output.filter(|_| picked.iter().all(|(_, clip)| project.arrangement.tracks[clip.lane].output == output));
    let velocities: Vec<u8> = picked.iter().map(|(_, clip)| (level(clip) / loudest * 100.0).round().clamp(1.0, 100.0) as u8).collect();

    let (file, writer) = reserve_wav(project, dir, "kit", "midi")?;
    let spec = hound::WavSpec { channels: 1, sample_rate: RATE, bits_per_sample: 32, sample_format: hound::SampleFormat::Float };
    let written = (|| {
        let mut wav = hound::WavWriter::new(std::io::BufWriter::new(writer), spec)?;
        for value in &mono { wav.write_sample(*value)?; }
        wav.finalize()
    })();
    if let Err(error) = written {
        let _ = std::fs::remove_file(&file);
        return Err(format!("Не получилось записать звук: {error}"));
    }

    project.arrangement.add_track(TrackKind::Midi);
    let lane = project.arrangement.tracks.len() - 1;
    let solo = project.arrangement.tracks.iter().any(|track| track.solo);
    let name = format!("Набор {}", project.arrangement.tracks.iter().filter(|track| track.sampler.poly).count() + 1);
    {
        let track = &mut project.arrangement.tracks[lane];
        track.name.clone_from(&name);
        track.instrument = Some(Track::Sampler);
        track.blank = false;
        track.output = output;
        track.solo = solo;
        track.sampler = SamplerParams {
            sample: Some(crate::project::SampleRef { name: name.clone(), path: file.to_string_lossy().to_string(),
                data: Some(Arc::new(SampleData { rate: RATE, mono, side: None })) }),
            root: ROOT, volume: loudest * 1.27, release: 0.006, slice_mode: true, slices, poly: true,
        };
    }
    // one clip holds up to 16 bars; a longer selection continues in the next clip of the same track
    let most = MAX_STEPS as u32 * TICKS_PER_STEP;
    let mut next = 0;
    while next < picked.len() {
        let base = picked[next].1.start / TICKS_PER_BAR * TICKS_PER_BAR;
        let count = picked[next..].iter().take_while(|(_, clip)| clip.start < base + most).count();
        let end = picked[next..next + count].iter().map(|(_, clip)| clip.end_tick() - base).max().unwrap_or(TICKS_PER_BAR);
        let len = end.div_ceil(TICKS_PER_BAR).max(1).saturating_mul(TICKS_PER_BAR).min(most);
        let mut pattern = Pattern::new(&name, len / TICKS_PER_STEP);
        pattern.clip_only = true;
        for at in next..next + count {
            let clip = &picked[at].1;
            let start = clip.start - base;
            pattern.notes.push(crate::piano_roll::Note { start, len: clip.len.min(len - start).max(1), pitch: ROOT + key_of[at] as u8,
                vel: velocities[at], track: Track::Sampler, slide: false, chance: 100, pan: 0, mute: false });
        }
        project.patterns.push(pattern);
        project.arrangement.clips.push(Clip::new(project.patterns.len() - 1, lane, base, len, false));
        next += count;
    }
    for (index, _) in &picked {
        project.arrangement.clips[*index].mute = true;
    }
    project.song_mode = true;
    Ok((lane, picked.len()))
}

fn store_render(project: &mut Project, dir: &Path, name: &str, data: &[f32], settings: &ExportSettings,
    start: u32, duration: Option<u32>) -> Result<usize, String>
{
    let (file, writer) = reserve_wav(project, dir, name, "render")?;
    if let Err(error) = export::write_wav_to(std::io::BufWriter::new(writer), data, settings) {
        let _ = std::fs::remove_file(&file);
        return Err(error);
    }
    let sound = SampleData::from_frames(settings.sample_rate, 2, data);
    let secs = sound.mono.len() as f32 / settings.sample_rate as f32;
    // a whole-playlist render is just «Сведение»; a track's render says whose it is, short enough for a chip
    let title = if name == "Сведение" { name.to_owned() } else { format!("{name} · аудио") };
    let idx = project.pool_index(&title, &file.to_string_lossy(), Arc::new(sound));
    project.arrangement.add_track(TrackKind::Audio);
    let new_lane = project.arrangement.tracks.len() - 1;
    project.arrangement.tracks[new_lane].name = title;
    let len = duration.unwrap_or_else(|| ((secs * project.bpm / 60.0 * PPQ as f32).floor() as u32).max(24));
    project.arrangement.clips.push(Clip::new(idx, new_lane, start, len, true));
    project.arrangement.tracks[new_lane].audio_brush = Some(idx);
    Ok(new_lane)
}

pub fn render_selection_to_audio(project: &mut Project, indices: &[usize]) -> Result<Option<usize>, String> {
    let clips = &project.arrangement.clips;
    let mut audible = Vec::new();
    for &index in indices {
        let Some(clip) = clips.get(index) else { continue; };
        let Some(track) = project.arrangement.tracks.get(clip.lane) else { continue; };
        if track.playlist_locked {
            return Err("Unlock the selected tracks before rendering.".into());
        }
        if !clip.mute && (if clip.audio { !project.arrangement.muted(clip.lane) }
            else { !project.arrangement.silent(clip.lane) })
        {
            audible.push(index);
        }
    }
    let Some(start) = audible.iter().map(|&index| clips[index].start).min() else { return Ok(None); };
    let end = audible.iter().map(|&index| clips[index].end_tick()).max().unwrap_or(start);
    let mut source = project.clone();
    source.arrangement.clips = audible.iter().map(|&index| clips[index]).collect();
    source.master_fx = crate::project::MasterFx::default();
    source.master_volume = 1.0;
    source.master_chain.clear();
    source.master_auto.clear();
    let settings = ExportSettings { sample_rate: 48000, depth: BitDepth::Pcm16, bars: 1, tail_secs: 0.0 };
    let data = export::render_range(&source, &settings, start, end)?;
    if data.iter().all(|value| value.abs() < 1e-4) {
        return Ok(None);
    }
    let lane = store_render(project, Path::new("bounces"), "Rendered selection", &data, &settings, start, Some(end - start))?;
    // one track's clips keep its name on the audio
    let first = project.arrangement.clips[audible[0]].lane;
    let name = audible.iter().all(|&index| project.arrangement.clips[index].lane == first)
        .then(|| format!("{} аудио", project.arrangement.tracks[first].name));
    let solo = project.arrangement.tracks.iter().any(|track| track.solo);
    let rendered = &mut project.arrangement.tracks[lane];
    if let Some(name) = name { rendered.name = name; }
    rendered.rendered_mix = true;
    rendered.solo = solo;
    for index in audible {
        project.arrangement.clips[index].mute = true;
    }
    project.song_mode = true;
    Ok(Some(lane))
}

/// A fresh Beat track for a pattern: first in the list, plays whatever the pattern holds (drums and per-note instruments).
pub fn beat_track(name: &str) -> ArrTrack {
    ArrTrack { name: name.to_string(), kind: TrackKind::Midi, mute: false, instrument: None, output: None, transpose: 0, blank: false, sampler: Default::default(), snd: Default::default(), auto_vol: Vec::new(), sidechain_src: false, audio_brush: None, rendered_mix: false, solo: false, arm: false, input: 0, volume: 1.0, group: 0, playlist_locked: false, fx_automation: Vec::new(), plugin: None, frozen: None }
}

#[cfg(test)]
mod render_tests {
    use super::*;
    use crate::arrangement::Arrangement;
    use crate::piano_roll::Note;

    #[test]
    fn rendering_a_track_puts_audio_on_a_new_track_at_once() {
        let mut p = Project::default();
        p.arrangement.tracks = Arrangement::default_tracks();
        p.arrangement.tracks[0].instrument = Some(Track::Wavetable);
        let mut pat = Pattern::new("x", 16);
        pat.clip_only = true;
        pat.notes.push(Note { start: 0, len: 96, pitch: 60, vel: 110, track: Track::Wavetable, slide: false, mute: false, pan: 0, chance: 100 });
        p.patterns = vec![pat];
        p.arrangement.clips.push(Clip::bars(0, 0, 0, 1, false));
        p.adopt_track_params();
        let before = p.arrangement.tracks.len();
        let dir = std::env::temp_dir().join("wynteria_render_test");
        let lane = render_track_to_audio_in(&mut p, 0, &dir).unwrap().expect("something audible");
        assert_eq!(p.arrangement.tracks.len(), before + 1);
        assert_eq!(p.arrangement.tracks[lane].kind, TrackKind::Audio);
        assert!(p.arrangement.clips.iter().any(|c| c.audio && c.lane == lane && c.len > 0), "no audio clip on the new track");
        assert!(p.arrangement.tracks[0].mute, "the source is muted so the render replaces it");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A project with a synth track through its own channel (with an effect) into a bus (with an effect), and a second
    /// track straight to the master.
    fn freeze_project() -> Project {
        use crate::mixer::{NUM_CH, ROLE_BUS, ROLE_CHANNEL};
        let mut p = Project::default();
        p.arrangement.tracks = Arrangement::default_tracks();
        p.arrangement.tracks[0].instrument = Some(Track::Wavetable);
        p.arrangement.tracks[1].instrument = Some(Track::Bass808);
        let mut a = Pattern::new("a", 16);
        a.clip_only = true;
        for (i, pitch) in [60u8, 64, 67, 72].into_iter().enumerate() {
            a.notes.push(Note { start: i as u32 * 96, len: 80, pitch, vel: 110, track: Track::Wavetable, slide: false, mute: false, pan: 0, chance: 100 });
        }
        let mut b = Pattern::new("b", 16);
        b.clip_only = true;
        b.notes.push(Note { start: 0, len: 300, pitch: 36, vel: 100, track: Track::Bass808, slide: false, mute: false, pan: 0, chance: 100 });
        p.patterns = vec![a, b];
        p.arrangement.clips.push(Clip::bars(0, 0, 0, 2, false));
        p.arrangement.clips.push(Clip::bars(1, 1, 0, 2, false));
        p.adopt_track_params();
        p.insert_roles.resize(crate::mixer::NUM_INSERTS, 0);
        p.insert_roles[0] = ROLE_CHANNEL;
        p.insert_roles[1] = ROLE_BUS;
        p.channels[NUM_CH].output = Some(1);
        p.channels[NUM_CH + 1].output = None;
        p.insert_fx.resize_with(crate::mixer::NUM_INSERTS, Vec::new);
        p.insert_fx[0].push(crate::fx::FxSlot::new(crate::fx::FxKind::Filter));
        p.insert_fx[1].push(crate::fx::FxSlot::new(crate::fx::FxKind::Compressor));
        p.arrangement.tracks[0].output = Some(0);
        p.arrangement.tracks[0].volume = 0.8;
        p.song_mode = true;
        p
    }

    /// The own synths of tracks render a piece ahead (on other cores): the sound must be the same, bit for bit,
    /// as one sample at a time.
    #[test]
    fn own_synths_in_pieces_sound_exactly_as_sample_by_sample() {
        let mut p = freeze_project();
        for track in p.arrangement.tracks.iter_mut().take(2) {
            track.snd.own = true;
        }
        let p = std::sync::Arc::new(p);
        let play = |block: usize| {
            let mut e = crate::audio_engine::Engine::new(48000.0);
            e.set_project(p.clone());
            e.play();
            let mut out = vec![0.0f32; 48000 * 3 * 2];
            for c in out.chunks_mut(block * 2) {
                e.render(c);
            }
            out
        };
        let one = play(1);
        assert!(one.iter().any(|v| v.abs() > 0.05), "the tracks play");
        for block in [64, 512, 4096] {
            assert!(play(block) == one, "blocks of {block} sound the same");
        }
    }

    #[test]
    fn a_frozen_track_sounds_as_before_and_thaws() {
        let mut p = freeze_project();
        let settings = ExportSettings { sample_rate: 48000, depth: BitDepth::Float32, bars: 2, tail_secs: 0.5 };
        let before = export::render(&p, &settings);
        let dir = std::env::temp_dir().join("wynteria_freeze_test");
        assert!(freeze_track_in(&mut p, 0, &dir).unwrap(), "the track has sound");
        let frozen = p.arrangement.tracks[0].frozen.expect("frozen");
        assert_eq!(frozen.to, Some(1), "the render plays into the bus the track's channel went to");
        let after = export::render(&p, &settings);
        let loud = before.iter().fold(0.0f32, |m, v| m.max(v.abs()));
        // up to the end of the song (there the player stops and cuts audio, frozen or not, while synths ring out)
        let song = (settings.bars as f32 * 4.0 * 60.0 / p.bpm * 48000.0) as usize * 2;
        // and after the first 50 ms, while the mixer's level smoothing settles from the start
        let diff = before[4800..song].iter().zip(&after[4800..song]).fold(0.0f32, |m, (a, b)| m.max((a - b).abs()));
        assert!(loud > 0.05, "the project is audible ({loud})");
        assert!(diff < loud * 0.02, "frozen sounds like the live track: difference {diff} of {loud}");
        // the level of a frozen track stays live
        p.arrangement.tracks[0].volume = 0.0;
        p.arrangement.tracks[1].mute = true;
        let silent = export::render(&p, &settings).iter().fold(0.0f32, |m, v| m.max(v.abs()));
        assert!(silent < 1e-3, "level 0 silences the frozen render ({silent})");
        unfreeze_track(&mut p, 0);
        assert!(p.arrangement.tracks[0].frozen.is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::arrangement::Arrangement;
    use crate::piano_roll::Note;

    fn beat() -> Project {
        let mut p = Project::default();
        p.arrangement.tracks = Arrangement::starter_tracks();
        let pat = &mut p.patterns[0];
        pat.length_steps = 32;
        pat.set_steps(0, &[0, 8, 16, 24], 120);
        pat.set_steps(3, &[2, 6, 10, 14], 90);
        pat.notes.push(Note { start: 0, len: 96, pitch: 60, vel: 100, track: Track::Synth, slide: false, mute: false, pan: 0, chance: 100 });
        p.send_pattern_to_playlist(0, 2);
        p
    }

    #[test]
    fn whole_beat_goes_to_the_playlist_then_splits_into_midi_tracks() {
        let mut p = beat();
        assert_eq!(p.arrangement.tracks[0].name, "Pattern 1");
        assert_eq!(p.arrangement.clips.len(), 2, "the whole pattern, twice, on one track");
        let n = split_clip_midi(&mut p, 0);
        assert_eq!(n, 3);
        assert!(p.arrangement.tracks.iter().any(|t| t.name == "Kick"));
        // one whole-beat clip is left (the second repeat) on the Beat track, the first one became channel clips
        assert!(p.arrangement.clips.len() >= 4);
        let whole = p.arrangement.clips.iter().position(|c| p.patterns[c.pattern].name == "Pattern 1").unwrap();
        let n2 = split_clip_midi(&mut p, whole);
        assert_eq!(n2, 3);
        assert!(!p.arrangement.tracks.iter().any(|t| t.name == "Pattern 1"), "the empty Beat track disappears");
    }

    #[test]
    fn whole_beat_splits_into_audio_tracks() {
        let mut p = beat();
        let dir = std::env::temp_dir().join("synthesia_bounce_test");
        let n = split_clip_audio_in(&mut p, 0, &dir).unwrap();
        assert!(n >= 2, "at least kick and hats are audible: {n}");
        let audio: Vec<_> = p.arrangement.tracks.iter().filter(|t| t.name.ends_with("(audio)")).collect();
        assert_eq!(audio.len(), n);
        assert!(p.arrangement.clips.iter().any(|c| c.audio));
        assert!(std::fs::read_dir(&dir).unwrap().count() >= n);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
