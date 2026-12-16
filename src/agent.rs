//! Command line for an AI agent: `inspect` tells what a project holds, `apply` changes the arrangement with a list of JSON
//! operations, `render` writes the song to a WAV. Only what is already in the project can be used: its patterns, its audio
//! pool and its tracks; there is no operation that makes a new sound.
//!
//!   VinteriaDaw inspect project.vinteria [out.json]
//!   VinteriaDaw apply project.vinteria ops.json [new.vinteria]
//!   VinteriaDaw render project.vinteria out.wav [bars]
//!
//! Positions and lengths are in bars (0-based, fractions allowed: 0.25 is one beat).

use crate::arrangement::{Clip, TrackKind};
use crate::project::Project;
use crate::sequencer::TICKS_PER_BAR;
use serde_json::{json, Value};
use std::path::Path;

fn ticks(bars: f64) -> u32 { (bars * TICKS_PER_BAR as f64).round().max(0.0) as u32 }
fn bars(t: u32) -> f64 { t as f64 / TICKS_PER_BAR as f64 }

/// True when the command line asked for one of the agent commands (and it was carried out).
pub fn run(args: &[String]) -> Option<Result<String, String>> {
    let cmd = args.get(1)?.as_str();
    let arg = |i: usize| args.get(i).map(String::as_str);
    Some(match cmd {
        "inspect" => arg(2).ok_or("inspect: project file is missing".to_owned()).and_then(|p| inspect_file(p, arg(3))),
        "apply" => match (arg(2), arg(3)) {
            (Some(p), Some(o)) => apply_file(p, o, arg(4)),
            _ => Err("apply: project.vinteria ops.json [new.vinteria]".into()),
        },
        "render" => match (arg(2), arg(3)) {
            (Some(p), Some(o)) => render_file(p, o, arg(4).and_then(|b| b.parse().ok())),
            _ => Err("render: project.vinteria out.wav [bars]".into()),
        },
        _ => return None,
    })
}

fn open(path: &str) -> Result<Project, String> { Project::load(Path::new(path)).map(|(p, _)| p) }

pub fn inspect(p: &Project) -> Value {
    let a = &p.arrangement;
    let tracks: Vec<Value> = a.tracks.iter().enumerate().map(|(i, t)| json!({
        "lane": i, "name": t.name, "kind": if t.kind == TrackKind::Audio { "audio" } else { "midi" },
        "instrument": t.instrument.map(|x| x.name()), "mute": t.mute, "volume": t.volume, "transpose": t.transpose,
    })).collect();
    let patterns: Vec<Value> = p.patterns.iter().enumerate().filter(|(_, pt)| !pt.clip_only).map(|(i, pt)| {
        let pitches = pt.notes.iter().map(|n| n.pitch);
        let drums: usize = pt.drums.iter().map(|l| l.iter().filter(|s| s.on).count()).sum();
        json!({
            "pattern": i, "name": pt.name, "bars": pt.len_ticks() as f64 / TICKS_PER_BAR as f64,
            "notes": pt.notes.len(), "drumHits": drums,
            "lowestPitch": pitches.clone().min(), "highestPitch": pitches.max(),
            "instruments": pt.notes.iter().map(|n| n.track.name()).collect::<std::collections::BTreeSet<_>>(),
        })
    }).collect();
    let clips: Vec<Value> = a.clips.iter().enumerate().map(|(i, c)| json!({
        "clip": i, "lane": c.lane, "pattern": c.pattern, "audio": c.audio,
        "start": bars(c.start), "len": bars(c.len), "mute": c.mute, "pitch": c.pitch,
    })).collect();
    let pool: Vec<Value> = p.audio_pool.iter().enumerate().map(|(i, s)| json!({ "sample": i, "name": s.name })).collect();
    json!({
        "name": p.name, "bpm": p.bpm, "keyRoot": p.key_root, "keyScale": crate::theory::SCALES.get(p.key_scale).map(|s| s.0),
        "songEndBar": a.song_end_bar(), "tracks": tracks, "patterns": patterns, "clips": clips, "audioPool": pool,
        "rules": "Positions and lengths in bars. Use only the patterns, samples and tracks listed here; apply has no operation that creates a sound.",
        "operations": [
            {"op": "setBpm", "bpm": 140},
            {"op": "setTrack", "lane": 0, "volume": 0.8, "mute": false, "transpose": 0},
            {"op": "addTrack", "kind": "midi|audio", "name": "Hook", "like": 0},
            {"op": "putClip", "lane": 0, "pattern": 1, "start": 8, "len": 4},
            {"op": "removeClips", "lane": 0, "from": 0, "to": 4},
            {"op": "muteClips", "lane": 0, "from": 0, "to": 4, "mute": true},
            {"op": "copyClips", "from": 0, "to": 8, "at": 16, "times": 1, "lanes": [0, 1]},
            {"op": "clearArrangement"}
        ],
    })
}

fn inspect_file(path: &str, out: Option<&str>) -> Result<String, String> {
    let text = serde_json::to_string_pretty(&inspect(&open(path)?)).map_err(|e| e.to_string())?;
    if let Some(out) = out { std::fs::write(out, &text).map_err(|e| e.to_string())?; }
    Ok(text)
}

fn num(op: &Value, key: &str) -> Option<f64> { op.get(key).and_then(Value::as_f64) }
fn lane_of(p: &Project, op: &Value) -> Result<usize, String> {
    let lane = num(op, "lane").ok_or("lane is missing")? as usize;
    if lane < p.arrangement.tracks.len() { Ok(lane) } else { Err(format!("there is no track {lane}")) }
}

/// Carry out the operations; the first one that is not allowed stops everything and nothing is saved.
pub fn apply(p: &mut Project, ops: &Value) -> Result<usize, String> {
    let list = ops.get("ops").and_then(Value::as_array).or_else(|| ops.as_array()).ok_or("ops: a list is expected")?;
    for (n, op) in list.iter().enumerate() {
        let name = op.get("op").and_then(Value::as_str).unwrap_or("");
        let at = |e: String| format!("operation {} ({name}): {e}", n + 1);
        match name {
            "setBpm" => p.bpm = num(op, "bpm").ok_or_else(|| at("bpm is missing".into()))?.clamp(40.0, 300.0) as f32,
            "setTrack" => {
                let lane = lane_of(p, op).map_err(at)?;
                let t = &mut p.arrangement.tracks[lane];
                if let Some(v) = num(op, "volume") { t.volume = v.clamp(0.0, 1.5) as f32; }
                if let Some(v) = op.get("mute").and_then(Value::as_bool) { t.mute = v; }
                if let Some(v) = num(op, "transpose") { t.transpose = (v as i32).clamp(-24, 24); }
            }
            "addTrack" => {
                let kind = if op.get("kind").and_then(Value::as_str) == Some("audio") { TrackKind::Audio } else { TrackKind::Midi };
                if p.arrangement.tracks.len() >= crate::session::MAX_LANES { return Err(at("too many tracks".into())); }
                p.arrangement.add_track(kind);
                let new = p.arrangement.tracks.len() - 1;
                // "like": the sound of an existing track of the same kind
                if let Some(src) = num(op, "like").map(|v| v as usize).filter(|&s| s < new && p.arrangement.tracks[s].kind == kind) {
                    let model = p.arrangement.tracks[src].clone();
                    let t = &mut p.arrangement.tracks[new];
                    t.instrument = model.instrument; t.output = model.output; t.sampler = model.sampler; t.blank = model.blank;
                }
                if let Some(s) = op.get("name").and_then(Value::as_str) { p.arrangement.tracks[new].name = s.to_owned(); }
            }
            "putClip" => {
                let lane = lane_of(p, op).map_err(at)?;
                let audio = p.arrangement.tracks[lane].kind == TrackKind::Audio;
                let pattern = num(op, "pattern").or_else(|| num(op, "sample")).ok_or_else(|| at("pattern is missing".into()))? as usize;
                if audio && pattern >= p.audio_pool.len() { return Err(at(format!("there is no sample {pattern}"))); }
                if !audio && p.patterns.get(pattern).map_or(true, |pt| pt.clip_only) { return Err(at(format!("there is no pattern {pattern}"))); }
                let (start, len) = (ticks(num(op, "start").unwrap_or(0.0)), ticks(num(op, "len").unwrap_or(1.0)).max(24));
                let clip = Clip::new(pattern, lane, start, len, audio);
                if !p.arrangement.can_place(&clip, None) { return Err(at("the place is taken by another clip".into())); }
                p.arrangement.clips.push(clip);
            }
            "removeClips" | "muteClips" => {
                let (from, to) = (ticks(num(op, "from").unwrap_or(0.0)), ticks(num(op, "to").unwrap_or(f64::MAX / 1e6)));
                let lane = op.get("lane").and_then(Value::as_u64).map(|l| l as usize);
                let hit = |c: &Clip| lane.map_or(true, |l| c.lane == l) && c.start >= from && c.start < to;
                if name == "removeClips" { p.arrangement.clips.retain(|c| !hit(c)); }
                else { let m = op.get("mute").and_then(Value::as_bool).unwrap_or(true); for c in p.arrangement.clips.iter_mut().filter(|c| hit(c)) { c.mute = m; } }
            }
            "copyClips" => {
                let (from, to, at_bar) = (ticks(num(op, "from").unwrap_or(0.0)), ticks(num(op, "to").ok_or_else(|| at("to is missing".into()))?), ticks(num(op, "at").ok_or_else(|| at("at is missing".into()))?));
                let times = num(op, "times").unwrap_or(1.0).clamp(1.0, 64.0) as u32;
                let lanes: Option<Vec<usize>> = op.get("lanes").and_then(Value::as_array).map(|l| l.iter().filter_map(|v| v.as_u64().map(|x| x as usize)).collect());
                if to <= from { return Err(at("`to` must be after `from`".into())); }
                let source: Vec<Clip> = p.arrangement.clips.iter().filter(|c| c.start >= from && c.start < to && lanes.as_ref().map_or(true, |l| l.contains(&c.lane))).cloned().collect();
                for k in 0..times {
                    for c in &source {
                        let mut copy = c.clone();
                        copy.start = at_bar + k * (to - from) + (c.start - from);
                        if !p.arrangement.can_place(&copy, None) { return Err(at(format!("the place at bar {:.2} is taken", bars(copy.start)))); }
                        p.arrangement.clips.push(copy);
                    }
                }
            }
            "clearArrangement" => p.arrangement.clips.clear(),
            other => return Err(at(format!("unknown operation \"{other}\""))),
        }
    }
    p.song_mode = true;
    Ok(list.len())
}

fn apply_file(path: &str, ops: &str, out: Option<&str>) -> Result<String, String> {
    let mut p = open(path)?;
    let ops: Value = serde_json::from_str(&std::fs::read_to_string(ops).map_err(|e| e.to_string())?).map_err(|e| format!("ops.json: {e}"))?;
    let n = apply(&mut p, &ops)?;
    let target = out.unwrap_or(path);
    p.save(Path::new(target))?;
    Ok(format!("{n} operation(s) done, saved to {target}; the song is {} bars long", p.arrangement.song_end_bar()))
}

fn render_file(path: &str, out: &str, length: Option<u32>) -> Result<String, String> {
    let p = open(path)?;
    let mut p = p;
    p.song_mode = true;
    let settings = crate::audio_engine::export::ExportSettings {
        sample_rate: 44100, depth: crate::audio_engine::export::BitDepth::Pcm16,
        bars: length.unwrap_or_else(|| crate::audio_engine::export::default_bars(&p)), tail_secs: 2.0,
    };
    crate::audio_engine::export::export(&p, &settings, Path::new(out))?;
    Ok(format!("{} bars written to {out}", settings.bars))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn agent_roundtrip() {
        let dir = std::env::temp_dir().join("vinteria_agent_test");
        let _ = std::fs::create_dir_all(&dir);
        let proj = dir.join("demo.vinteria");
        Project::demo().save(&proj).unwrap();
        let p = proj.to_string_lossy().to_string();
        let info = inspect_file(&p, None).unwrap();
        println!("{info}");
        let v = open(&p).unwrap();
        let first = v.patterns.iter().position(|pt| !pt.clip_only).unwrap();
        let ops = dir.join("ops.json");
        std::fs::write(&ops, format!(r#"{{"ops":[{{"op":"setBpm","bpm":120}},{{"op":"addTrack","kind":"midi","name":"Hook"}},{{"op":"putClip","lane":{lane},"pattern":{first},"start":0,"len":2}},{{"op":"copyClips","from":0,"to":2,"at":2,"times":3,"lanes":[{lane}]}}]}}"#,
            lane = v.arrangement.tracks.len())).unwrap();
        let out = dir.join("new.vinteria");
        println!("{}", apply_file(&p, &ops.to_string_lossy(), Some(&out.to_string_lossy())).unwrap());
        let wav = dir.join("out.wav");
        println!("{}", render_file(&out.to_string_lossy(), &wav.to_string_lossy(), Some(4)).unwrap());
        assert!(std::fs::metadata(&wav).unwrap().len() > 1000);
        // a pattern that does not exist is refused and nothing changes
        let mut q = open(&p).unwrap();
        assert!(apply(&mut q, &serde_json::json!({"ops":[{"op":"putClip","lane":0,"pattern":9999,"start":0,"len":1}]})).is_err());
    }
}
