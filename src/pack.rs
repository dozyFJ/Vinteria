//! A project packed into one `.wpack` file together with every sound it uses, so it opens with all its sounds on another
//! computer (a friend's PC, the user's Google Drive). The file is a plain list of named parts:
//! `WPACK1\n`, the number of parts (u32 LE), then for each part its name length (u32 LE), the UTF-8 name, its size
//! (u64 LE) and its bytes. One part is `project.wd`; sounds are `samples/<n>_<file name>`, and the project inside refers
//! to them by those relative paths.
use crate::project::{Project, SampleRef};
use std::collections::HashMap;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

pub const EXT: &str = "wpack";
const MAGIC: &[u8] = b"WPACK1\n";
const PROJECT_PART: &str = "project.wd";
/// A part larger than this is refused when reading: a broken or hostile file cannot make the program reserve gigabytes.
const MAX_PART: u64 = 2 << 30;

pub fn is_pack(path: &Path) -> bool {
    path.extension().and_then(|e| e.to_str()).is_some_and(|e| e.eq_ignore_ascii_case(EXT))
}

/// Every sound reference of the project, wherever it lives.
fn each_sample(p: &mut Project, mut f: impl FnMut(&mut SampleRef)) {
    for t in p.arrangement.tracks.iter_mut() {
        if let Some(r) = t.sampler.sample.as_mut() { f(r); }
    }
    for s in p.scenes.iter_mut() {
        for t in s.arrangement.tracks.iter_mut() {
            if let Some(r) = t.sampler.sample.as_mut() { f(r); }
        }
    }
    if let Some(r) = p.sampler.sample.as_mut() { f(r); }
    for r in p.drum_samples.iter_mut().flatten() { f(r); }
    for r in p.audio_pool.iter_mut() { f(r); }
}

/// A file name safe for the part list and for any file system.
fn clean_name(name: &str) -> String {
    let s: String = name.chars().map(|c| if c.is_alphanumeric() || matches!(c, '.' | '-' | '_' | ' ' | '(' | ')') { c } else { '_' }).collect();
    let s = s.trim().trim_matches('.').to_string();
    if s.is_empty() { "sound.wav".into() } else { s.chars().take(80).collect() }
}

/// The sound as a WAV file, written from the decoded audio (for sounds whose file is gone or was never on disk).
fn wav_bytes(data: &crate::project::SampleData) -> Result<Vec<u8>, String> {
    let channels = if data.side.is_some() { 2 } else { 1 };
    let spec = hound::WavSpec { channels, sample_rate: data.rate, bits_per_sample: 32, sample_format: hound::SampleFormat::Float };
    let mut out = std::io::Cursor::new(Vec::new());
    {
        let mut w = hound::WavWriter::new(&mut out, spec).map_err(|e| e.to_string())?;
        for (i, &m) in data.mono.iter().enumerate() {
            match &data.side {
                Some(side) => {
                    let s = side.get(i).copied().unwrap_or(0.0);
                    w.write_sample(m + s).map_err(|e| e.to_string())?;
                    w.write_sample(m - s).map_err(|e| e.to_string())?;
                }
                None => w.write_sample(m).map_err(|e| e.to_string())?,
            }
        }
        w.finalize().map_err(|e| e.to_string())?;
    }
    Ok(out.into_inner())
}

/// Packs the project file at `project_path` with its sounds into `out`. Returns how many sounds went in and the names of
/// those that could not be found (they stay referenced, as in the project itself).
pub fn pack(project_path: &Path, out: &Path) -> Result<(usize, Vec<String>), String> {
    let (mut p, _) = Project::load(project_path)?;
    let dir = project_path.parent().map(Path::to_path_buf).unwrap_or_default();
    let mut parts: Vec<(String, Vec<u8>)> = Vec::new();
    let mut by_source: HashMap<String, String> = HashMap::new();
    let mut missing = Vec::new();
    each_sample(&mut p, |r| {
        if r.path.is_empty() && r.data.is_none() { return; }
        if let Some(part) = by_source.get(&r.path) {
            r.path = part.clone();
            return;
        }
        let source = crate::project::resolve_sample_path(&dir, &r.path);
        let file_name = Path::new(&r.path).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| format!("{}.wav", r.name));
        let bytes = match std::fs::read(&source) {
            Ok(b) => Some((b, clean_name(&file_name))),
            Err(_) => r.data.as_ref().and_then(|d| wav_bytes(d).ok()).map(|b| {
                let stem = Path::new(&file_name).file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| r.name.clone());
                (b, clean_name(&format!("{stem}.wav")))
            }),
        };
        match bytes {
            Some((b, name)) => {
                let part = format!("samples/{}_{}", parts.len() + 1, name);
                by_source.insert(r.path.clone(), part.clone());
                parts.push((part.clone(), b));
                r.path = part;
            }
            None => missing.push(r.name.clone()),
        }
    });
    let sounds = parts.len();
    // the project goes in through its own writer (plugin states, file version), by way of a temporary file
    let tmp = std::env::temp_dir().join(format!("winteria-pack-{}-{}.wd", std::process::id(), sounds));
    p.save(&tmp)?;
    let project = std::fs::read(&tmp).map_err(|e| e.to_string());
    let _ = std::fs::remove_file(&tmp);
    parts.insert(0, (PROJECT_PART.into(), project?));
    write_parts(out, &parts)?;
    Ok((sounds, missing))
}

fn write_parts(out: &Path, parts: &[(String, Vec<u8>)]) -> Result<(), String> {
    let mut tmp = out.as_os_str().to_owned();
    tmp.push(".tmp");
    let tmp = PathBuf::from(tmp);
    let write = || -> std::io::Result<()> {
        let mut f = std::io::BufWriter::new(std::fs::File::create(&tmp)?);
        f.write_all(MAGIC)?;
        f.write_all(&(parts.len() as u32).to_le_bytes())?;
        for (name, bytes) in parts {
            f.write_all(&(name.len() as u32).to_le_bytes())?;
            f.write_all(name.as_bytes())?;
            f.write_all(&(bytes.len() as u64).to_le_bytes())?;
            f.write_all(bytes)?;
        }
        f.flush()
    };
    write().map_err(|e| { let _ = std::fs::remove_file(&tmp); format!("{}: {e}", out.display()) })?;
    std::fs::rename(&tmp, out).map_err(|e| { let _ = std::fs::remove_file(&tmp); format!("{}: {e}", out.display()) })
}

fn read_parts(path: &Path) -> Result<Vec<(String, Vec<u8>)>, String> {
    let mut f = std::io::BufReader::new(std::fs::File::open(path).map_err(|e| format!("{}: {e}", path.display()))?);
    let bad = |what: &str| format!("{}: not a Winteria pack ({what})", path.display());
    let mut magic = [0u8; 7];
    f.read_exact(&mut magic).map_err(|_| bad("too short"))?;
    if magic != MAGIC { return Err(bad("wrong header")); }
    let mut u32b = [0u8; 4];
    let mut u64b = [0u8; 8];
    f.read_exact(&mut u32b).map_err(|_| bad("no part count"))?;
    let count = u32::from_le_bytes(u32b);
    if count > 100_000 { return Err(bad("too many parts")); }
    let mut parts = Vec::with_capacity(count as usize);
    for _ in 0..count {
        f.read_exact(&mut u32b).map_err(|_| bad("cut short"))?;
        let len = u32::from_le_bytes(u32b);
        if len > 4096 { return Err(bad("name too long")); }
        let mut name = vec![0u8; len as usize];
        f.read_exact(&mut name).map_err(|_| bad("cut short"))?;
        let name = String::from_utf8(name).map_err(|_| bad("bad name"))?;
        f.read_exact(&mut u64b).map_err(|_| bad("cut short"))?;
        let size = u64::from_le_bytes(u64b);
        if size > MAX_PART { return Err(bad("part too large")); }
        let mut bytes = Vec::new();
        (&mut f).take(size).read_to_end(&mut bytes).map_err(|_| bad("cut short"))?;
        if bytes.len() as u64 != size { return Err(bad("cut short")); }
        parts.push((name, bytes));
    }
    Ok(parts)
}

/// A part name that stays inside the folder it is unpacked into: relative, no `..`, no drive or root.
fn safe_part(name: &str) -> Option<PathBuf> {
    let p = Path::new(name);
    let mut out = PathBuf::new();
    for c in p.components() {
        match c {
            std::path::Component::Normal(s) => out.push(s),
            _ => return None,
        }
    }
    (!out.as_os_str().is_empty()).then_some(out)
}

/// Unpacks `pack` into a new folder inside `into` (named after the pack, never over an existing one) and returns the
/// path of the project file there.
pub fn unpack(pack: &Path, into: &Path) -> Result<PathBuf, String> {
    let parts = read_parts(pack)?;
    if !parts.iter().any(|(n, _)| n == PROJECT_PART) {
        return Err(format!("{}: no project inside", pack.display()));
    }
    let stem = pack.file_stem().map(|s| clean_name(&s.to_string_lossy())).unwrap_or_else(|| "Проект".into());
    let mut folder = into.join(&stem);
    let mut n = 2;
    while folder.exists() {
        folder = into.join(format!("{stem} ({n})"));
        n += 1;
    }
    std::fs::create_dir_all(&folder).map_err(|e| format!("{}: {e}", folder.display()))?;
    let mut project = None;
    for (name, bytes) in parts {
        let Some(rel) = safe_part(&name) else { continue };
        let target = if name == PROJECT_PART { folder.join(format!("{stem}.wd")) } else { folder.join(rel) };
        if let Some(parent) = target.parent() {
            std::fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
        }
        std::fs::write(&target, bytes).map_err(|e| format!("{}: {e}", target.display()))?;
        if name == PROJECT_PART { project = Some(target); }
    }
    project.ok_or_else(|| "no project inside".into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::project::SampleData;
    use std::sync::Arc;

    #[test]
    fn a_packed_project_opens_with_its_sounds_somewhere_else() {
        let root = std::env::temp_dir().join(format!("winteria-pack-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let (home, sounds, away) = (root.join("home"), root.join("sounds"), root.join("away"));
        for d in [&home, &sounds, &away] { std::fs::create_dir_all(d).unwrap(); }
        // a sound on disk, outside the project folder, and one that only lives in memory
        let kick = sounds.join("kick.wav");
        let tone = Arc::new(SampleData { rate: 48000, mono: (0..4800).map(|i| (i as f32 * 0.05).sin() * 0.5).collect(), side: None });
        std::fs::write(&kick, wav_bytes(&tone).unwrap()).unwrap();
        let mut p = Project::default();
        p.audio_pool.push(SampleRef { name: "kick".into(), path: kick.to_string_lossy().into_owned(), data: Some(tone.clone()) });
        p.audio_pool.push(SampleRef { name: "rec".into(), path: root.join("gone/rec.wav").to_string_lossy().into_owned(), data: Some(tone.clone()) });
        let file = home.join("beat.wd");
        p.save(&file).unwrap();
        let wpack = root.join("beat.wpack");
        let (count, missing) = pack(&file, &wpack).unwrap();
        // the recording's file is gone and the loaded project has no audio for it, so it is reported, not invented
        assert_eq!((count, missing), (1, vec!["rec".to_string()]));
        // the original sound is gone too: the pack must not need it
        std::fs::remove_file(&kick).unwrap();
        let opened = unpack(&wpack, &away).unwrap();
        assert!(opened.starts_with(&away));
        let (q, warnings) = Project::load(&opened).unwrap();
        assert!(q.audio_pool[0].data.is_some(), "the packed sound loads: {warnings:?}");
        assert_eq!(q.audio_pool[0].data.as_ref().unwrap().mono.len(), 4800);
        // unpacking again never writes over the first copy
        let again = unpack(&wpack, &away).unwrap();
        assert_ne!(again.parent(), opened.parent());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn part_names_cannot_leave_the_folder() {
        assert!(safe_part("../evil.wd").is_none());
        assert!(safe_part("C:\\Windows\\x.dll").is_none());
        assert!(safe_part("/etc/x").is_none());
        assert_eq!(safe_part("samples/1_kick.wav"), Some(PathBuf::from("samples/1_kick.wav")));
    }
}
