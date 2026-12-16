//! VST2 detection: finds VST2 plugins (`.dll`) in the usual folders without loading them.
//! A DLL counts as a VST2 plugin when its export table has `VSTPluginMain` (or the old `main`); the PE header also
//! tells 64-bit from 32-bit, since a 64-bit program can only ever load the 64-bit ones.
//! Hosting VST2 (loading and playing) is not part of this module: it only lists what is installed.

use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

/// One VST2 plugin found on disk.
#[derive(Clone, Debug, PartialEq)]
pub struct Found {
    pub name: String,
    pub path: PathBuf,
    /// built for 64-bit Windows (the only kind this program could load)
    pub x64: bool,
}

/// The standard VST2 folders on Windows, the folder from the registry, `VST_PATH`, then the folders the user added
/// in the settings (shared with VST3: one list, both kinds are searched in it).
fn search_dirs() -> Vec<PathBuf> {
    let mut dirs: Vec<PathBuf> = [
        r"C:\Program Files\Vstplugins",
        r"C:\Program Files\Steinberg\VstPlugins",
        r"C:\Program Files\Common Files\VST2",
        r"C:\Program Files\Common Files\Steinberg\VST2",
        r"C:\Program Files\VST",
        r"C:\Program Files\VSTPlugins64",
    ]
    .into_iter()
    .map(PathBuf::from)
    .collect();
    dirs.extend(registry_dirs());
    if let Ok(extra) = std::env::var("VST_PATH") {
        dirs.extend(extra.split(';').filter(|s| !s.is_empty()).map(PathBuf::from));
    }
    #[cfg(not(target_os = "android"))]
    dirs.extend(crate::vst3::extra_dirs().into_iter().map(PathBuf::from));
    // "Vstplugins" and "VstPlugins" are the same folder on Windows: keep one
    let mut seen = Vec::new();
    dirs.retain(|d| {
        let key = d.to_string_lossy().to_lowercase().trim_end_matches('\\').to_owned();
        if seen.contains(&key) { false } else { seen.push(key); true }
    });
    dirs
}

/// `VSTPluginsPath` that installers write to the registry (`HKLM\SOFTWARE\VST`, also under WOW6432Node).
fn registry_dirs() -> Vec<PathBuf> {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        let mut out = Vec::new();
        for key in [r"HKLM\SOFTWARE\VST", r"HKLM\SOFTWARE\WOW6432Node\VST", r"HKCU\SOFTWARE\VST"] {
            let Ok(result) = std::process::Command::new("reg").args(["query", key, "/v", "VSTPluginsPath"]).creation_flags(CREATE_NO_WINDOW).output() else { continue };
            let text = String::from_utf8_lossy(&result.stdout);
            for line in text.lines() {
                if let Some(at) = line.find("REG_SZ").or_else(|| line.find("REG_EXPAND_SZ")) {
                    let value = line[at..].split_once(char::is_whitespace).map_or("", |(_, v)| v).trim();
                    if !value.is_empty() { out.push(PathBuf::from(value)); }
                }
            }
        }
        out
    }
    #[cfg(not(windows))]
    Vec::new()
}

/// What the PE header says about a DLL.
#[derive(Debug, PartialEq)]
struct Exports {
    x64: bool,
    vst2: bool,
    vst3: bool,
}

fn u16_at(b: &[u8], at: usize) -> Option<u16> { Some(u16::from_le_bytes(b.get(at..at + 2)?.try_into().ok()?)) }
fn u32_at(b: &[u8], at: usize) -> Option<u32> { Some(u32::from_le_bytes(b.get(at..at + 4)?.try_into().ok()?)) }

fn read_at(f: &mut File, off: u64, len: usize) -> Option<Vec<u8>> {
    f.seek(SeekFrom::Start(off)).ok()?;
    let mut buf = vec![0; len];
    f.read_exact(&mut buf).ok()?;
    Some(buf)
}

/// Reads only the headers and the export names: the plugin's code is never run.
fn exports_of(path: &Path) -> Option<Exports> {
    let mut f = File::open(path).ok()?;
    let dos = read_at(&mut f, 0, 64)?;
    if dos.get(0..2)? != b"MZ" { return None; }
    let pe = u32_at(&dos, 0x3C)? as u64;
    let head = read_at(&mut f, pe, 24 + 240)?;
    if head.get(0..4)? != b"PE\0\0" { return None; }
    let machine = u16_at(&head, 4)?;
    let sections = u16_at(&head, 6)? as usize;
    let opt_size = u16_at(&head, 20)? as u64;
    let opt = 24usize;
    let magic = u16_at(&head, opt)?;
    let dir = match magic { 0x20b => opt + 112, 0x10b => opt + 96, _ => return None };
    let export_rva = u32_at(&head, dir)?;
    let x64 = machine == 0x8664;
    let none = Exports { x64, vst2: false, vst3: false };
    if export_rva == 0 { return Some(none); }
    let table = read_at(&mut f, pe + 24 + opt_size, sections.min(96) * 40)?;
    // (virtual address, virtual size, file offset) of each section, to turn an RVA into a place in the file
    let spans: Vec<(u32, u32, u32)> = (0..sections.min(96))
        .filter_map(|i| {
            let s = i * 40;
            let size = u32_at(&table, s + 8)?.max(u32_at(&table, s + 16)?);
            Some((u32_at(&table, s + 12)?, size, u32_at(&table, s + 20)?))
        })
        .collect();
    let to_off = |rva: u32| spans.iter().find(|(va, size, _)| rva >= *va && rva < va + size).map(|(va, _, raw)| (rva - va + raw) as u64);
    let ed = read_at(&mut f, to_off(export_rva)?, 40)?;
    let count = (u32_at(&ed, 24)? as usize).min(20_000);
    let names = read_at(&mut f, to_off(u32_at(&ed, 32)?)?, count * 4)?;
    let mut found = none;
    for i in 0..count {
        let Some(off) = u32_at(&names, i * 4).and_then(|rva| to_off(rva)) else { continue };
        let Some(name) = read_at(&mut f, off, 24) else { continue };
        let name = &name[..name.iter().position(|&c| c == 0).unwrap_or(name.len())];
        match name {
            b"VSTPluginMain" | b"main" | b"VstPluginMain" => found.vst2 = true,
            b"GetPluginFactory" => found.vst3 = true,
            _ => {}
        }
    }
    Some(found)
}

fn collect(dir: &Path, depth: u32, out: &mut Vec<Found>) {
    let Ok(read) = std::fs::read_dir(dir) else { return };
    for entry in read.flatten() {
        let path = entry.path();
        if path.is_dir() {
            // a `.vst3` bundle is VST3's business
            let bundle = path.extension().is_some_and(|e| e.eq_ignore_ascii_case("vst3"));
            if depth > 0 && !bundle { collect(&path, depth - 1, out); }
            continue;
        }
        if !path.extension().is_some_and(|e| e.eq_ignore_ascii_case("dll")) { continue; }
        let Some(ex) = exports_of(&path) else { continue };
        // a DLL that is only a VST3 factory (renamed .vst3) is not a VST2 plugin
        if !ex.vst2 { continue; }
        let mut name = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
        // "Xpand!2_x64" -> "Xpand!2"
        for tail in [" (x64)", "(x64)", "_x64", "-x64", " x64", "_64"] {
            if name.len() > tail.len() + 2 && name.to_lowercase().ends_with(tail) {
                name.truncate(name.len() - tail.len());
                break;
            }
        }
        out.push(Found { name: name.trim().to_owned(), path, x64: ex.x64 });
    }
}

/// All VST2 plugins in the VST2 folders, sorted by name. Only reads file headers, so it is safe and fast.
pub fn scan() -> Vec<Found> {
    let mut out = Vec::new();
    for dir in search_dirs() { collect(&dir, 3, &mut out); }
    out.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
    out.dedup_by(|a, b| a.path == b.path);
    out
}

static LIST: std::sync::Mutex<Option<&'static [Found]>> = std::sync::Mutex::new(None);

/// The scan is kept until `rescan()`.
pub fn cached() -> &'static [Found] {
    let mut list = LIST.lock().unwrap();
    *list.get_or_insert_with(|| Box::leak(scan().into_boxed_slice()))
}

/// Look at the folders again (after the user added or removed one).
pub fn rescan() {
    *LIST.lock().unwrap() = Some(Box::leak(scan().into_boxed_slice()));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scan_never_panics() {
        let _ = scan();
    }

    #[test]
    fn not_a_dll_is_ignored() {
        assert_eq!(exports_of(Path::new("Cargo.toml")), None);
    }
}

// ---------------------------------------------------------------- "Обнаружить плагины": the whole computer

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

static DISCOVER_RUNNING: AtomicBool = AtomicBool::new(false);
static DISCOVER_FILES: AtomicUsize = AtomicUsize::new(0);
static DISCOVER_FOUND: AtomicUsize = AtomicUsize::new(0);
static DISCOVER_RESULT: std::sync::Mutex<Option<String>> = std::sync::Mutex::new(None);

/// where the whole-computer search is: running, files looked at, plugins found, the last result
pub fn discover_state() -> (bool, usize, usize, Option<String>) {
    (
        DISCOVER_RUNNING.load(Ordering::Relaxed),
        DISCOVER_FILES.load(Ordering::Relaxed),
        DISCOVER_FOUND.load(Ordering::Relaxed),
        DISCOVER_RESULT.lock().ok().and_then(|r| r.clone()),
    )
}

/// folders that never hold plugins and take long to walk
fn skip_dir(path: &Path) -> bool {
    let name = path.file_name().map(|n| n.to_string_lossy().to_lowercase()).unwrap_or_default();
    if name.starts_with('$') || name.starts_with('.') {
        return true;
    }
    matches!(
        name.as_str(),
        "windows" | "system volume information" | "recovery" | "perflogs" | "winsxs" | "node_modules" | "__pycache__"
            | "target" | "package cache" | "windowsapps" | "temp" | "cache" | "caches" | "msys64" | "cygwin64" | "site-packages"
    )
}

fn walk(dir: &Path, depth: u32, dirs: &mut Vec<PathBuf>) {
    if depth > 12 {
        return;
    }
    let Ok(read) = std::fs::read_dir(dir) else { return };
    for entry in read.flatten() {
        let Ok(kind) = entry.file_type() else { continue };
        if kind.is_symlink() {
            continue;
        }
        let path = entry.path();
        let ext = path.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
        if ext == "vst3" {
            // a VST3 file or bundle: its folder goes on the list
            DISCOVER_FOUND.fetch_add(1, Ordering::Relaxed);
            dirs.push(dir.to_path_buf());
            continue;
        }
        if kind.is_dir() {
            if !skip_dir(&path) {
                walk(&path, depth + 1, dirs);
            }
            continue;
        }
        if ext != "dll" {
            continue;
        }
        DISCOVER_FILES.fetch_add(1, Ordering::Relaxed);
        if exports_of(&path).is_some_and(|e| e.vst2) {
            DISCOVER_FOUND.fetch_add(1, Ordering::Relaxed);
            dirs.push(dir.to_path_buf());
        }
    }
}

/// Look for VST2 and VST3 plugins on every drive of the computer, in the background. The folders where they are
/// join the plugin folders of the settings, so the browser and the picker list them.
pub fn discover() {
    if DISCOVER_RUNNING.swap(true, Ordering::SeqCst) {
        return;
    }
    DISCOVER_FILES.store(0, Ordering::Relaxed);
    DISCOVER_FOUND.store(0, Ordering::Relaxed);
    if let Ok(mut r) = DISCOVER_RESULT.lock() {
        *r = None;
    }
    std::thread::spawn(|| {
        let before = (crate::vst3::cached().len(), cached().len());
        let mut dirs = Vec::new();
        for letter in b'C'..=b'Z' {
            let root = PathBuf::from(format!("{}:\\", letter as char));
            if root.is_dir() {
                walk(&root, 0, &mut dirs);
            }
        }
        // only the folders the usual places do not cover already
        let standard: Vec<String> = search_dirs().iter().map(|d| d.to_string_lossy().to_lowercase()).collect();
        let mut list = crate::vst3::extra_dirs();
        for dir in dirs {
            let text = dir.to_string_lossy().into_owned();
            let low = text.to_lowercase();
            let covered = standard.iter().any(|s| low.starts_with(s.as_str())) || list.iter().any(|l| low.starts_with(&l.to_lowercase()));
            if !covered {
                list.push(text);
            }
        }
        crate::vst3::set_extra_dirs(&list);
        let after = (crate::vst3::cached().len(), cached().len());
        let text = format!(
            "Готово: VST3 {} (новых {}), VST2 {} (новых {})",
            after.0,
            after.0.saturating_sub(before.0),
            after.1,
            after.1.saturating_sub(before.1)
        );
        if let Ok(mut r) = DISCOVER_RESULT.lock() {
            *r = Some(text);
        }
        DISCOVER_RUNNING.store(false, Ordering::SeqCst);
    });
}
