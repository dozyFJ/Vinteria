//! Projects synced with the user's own Google Drive, in a "Winteria" folder there. Each project goes up packed with its
//! sounds (`.wpack`), so it opens with all its sounds on another computer.
//!
//! Everything works without it: the projects stay on this computer first. With a Google account signed in, a background
//! thread looks every two minutes (and when asked):
//! - a project changed here goes up;
//! - a project changed on another computer comes down into "С Google Диска" in the projects folder;
//! - changed on both sides: the other computer's version comes down as "(с другого ПК)", this one goes up. Nothing is lost.
//! The project files of the user are never written over: what comes down lands in its own folder.
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Mutex;

const FOLDER: &str = "Winteria";
/// The folder inside the projects folder where what comes from Google Drive is unpacked.
pub const DOWN_DIR: &str = "С Google Диска";
/// A pack bigger than this is not sent (a project with a whole sample library inside); the card says so.
const MAX_UPLOAD: u64 = 300 << 20;

#[derive(Clone, Default, Serialize, Deserialize)]
struct Entry {
    /// the Drive file
    id: String,
    /// its modifiedTime on Drive when the two sides last agreed
    remote: String,
    /// the project file on this computer
    local: PathBuf,
    /// its modification time (seconds) when the two sides last agreed
    local_time: u64,
}

#[derive(Default, Serialize, Deserialize)]
struct Saved {
    folder: String,
    entries: Vec<Entry>,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Mark {
    /// the same here and on Google Drive
    Synced,
    /// going up or coming down now
    Busy,
    /// it could not be synced (too big, a network error); the reason is in `last_error`
    Failed,
}

#[derive(Default)]
struct Live {
    projects: Vec<PathBuf>,
    hub: PathBuf,
    marks: HashMap<PathBuf, Mark>,
    running: bool,
    asked: bool,
    last: Option<web_time::Instant>,
    message: String,
}

static LIVE: Mutex<Option<Live>> = Mutex::new(None);

fn live<R>(f: impl FnOnce(&mut Live) -> R) -> R {
    let mut g = LIVE.lock().unwrap_or_else(|e| e.into_inner());
    f(g.get_or_insert_with(Live::default))
}

fn state_path() -> PathBuf {
    crate::google_auth::winteria_dir().join("cloud_sync.json")
}

fn load_state() -> Saved {
    std::fs::read_to_string(state_path()).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default()
}

fn save_state(s: &Saved) {
    let _ = std::fs::create_dir_all(crate::google_auth::winteria_dir());
    let _ = std::fs::write(state_path(), serde_json::to_string_pretty(s).unwrap_or_default());
}

/// The gallery tells which projects there are and where the projects folder is; called every frame it is shown.
pub fn set_projects(projects: Vec<PathBuf>, hub: &Path) {
    live(|l| {
        l.projects = projects;
        l.hub = hub.to_path_buf();
    });
}

/// The sync state of one project for its card; None when it is not synced (signed out, never sent).
pub fn mark(path: &Path) -> Option<Mark> {
    live(|l| l.marks.get(path).copied())
}

/// What the last sync said ("Синхронизировано", an error), for the account menu.
pub fn message() -> String {
    live(|l| l.message.clone())
}

pub fn busy() -> bool {
    live(|l| l.running)
}

/// Sync now, without waiting for the next round.
pub fn sync_now() {
    live(|l| l.asked = true);
}

/// Called every frame: starts a round in the background when one is due (every two minutes, or when asked).
pub fn tick() {
    if !crate::google_auth::can_sync() {
        return;
    }
    let start = live(|l| {
        let due = l.last.map_or(true, |t| t.elapsed().as_secs() >= 120);
        if l.running || l.hub.as_os_str().is_empty() || !(due || l.asked) {
            return None;
        }
        l.running = true;
        l.asked = false;
        l.last = Some(web_time::Instant::now());
        Some((l.projects.clone(), l.hub.clone()))
    });
    let Some((projects, hub)) = start else { return };
    std::thread::spawn(move || {
        let result = std::panic::catch_unwind(|| round(&projects, &hub)).unwrap_or_else(|_| Err("ошибка синхронизации".into()));
        live(|l| {
            l.running = false;
            l.message = match result {
                Ok(n) if n == 0 => "Всё синхронизировано с Google Диском".into(),
                Ok(n) => format!("Синхронизировано проектов: {n}"),
                Err(e) => format!("Синхронизация не вышла: {e}"),
            };
        });
    });
}

/// The folder in the projects folder where empty projects and copies were put aside; nothing in it syncs.
pub const ASIDE_DIR: &str = "Дубли и пустые";

/// What the project holds, without its name: two files with the same key are copies of each other. None for an empty
/// project (no clips, notes or drum steps), which is not worth sending.
fn content_key(path: &Path) -> Option<u64> {
    use std::hash::{Hash, Hasher};
    let text = std::fs::read_to_string(path).ok()?;
    let mut v: serde_json::Value = serde_json::from_str(&text).ok()?;
    let p = v.get_mut("project")?;
    if let Some(o) = p.as_object_mut() { o.remove("name"); }
    let count = |v: &serde_json::Value| v.as_array().map_or(0, Vec::len);
    let clips = count(&p["arrangement"]["clips"]) + p["scenes"].as_array().map_or(0, |s| s.iter().map(|s| count(&s["arrangement"]["clips"])).sum());
    let patterns = p["patterns"].as_array().cloned().unwrap_or_default();
    let notes: usize = patterns.iter().map(|pt| count(&pt["notes"])).sum();
    let steps = patterns.iter().flat_map(|pt| pt["drums"].as_array().cloned().unwrap_or_default())
        .flat_map(|lane| lane.as_array().cloned().unwrap_or_default()).filter(|s| s["on"].as_bool() == Some(true)).count();
    if clips + notes + steps == 0 {
        return None;
    }
    let mut h = std::collections::hash_map::DefaultHasher::new();
    p.to_string().hash(&mut h);
    Some(h.finish())
}

fn mtime(path: &Path) -> Option<u64> {
    std::fs::metadata(path).ok()?.modified().ok()?.duration_since(std::time::UNIX_EPOCH).ok().map(|d| d.as_secs())
}

/// One Drive call through curl.exe; the reply as JSON (an "error" in it becomes Err).
fn drive(token: &str, args: &[&str]) -> Result<serde_json::Value, String> {
    let out = crate::updater::curl().args(["-sS", "-H"]).arg(format!("Authorization: Bearer {token}")).args(args)
        .output().map_err(|e| format!("curl.exe: {e}"))?;
    if !out.status.success() {
        return Err(String::from_utf8_lossy(&out.stderr).trim().to_string());
    }
    if out.stdout.is_empty() {
        return Ok(serde_json::Value::Null);
    }
    let v: serde_json::Value = serde_json::from_slice(&out.stdout).map_err(|e| format!("Google Диск: {e}"))?;
    if let Some(e) = v.get("error") {
        return Err(format!("Google Диск: {}", e["message"].as_str().unwrap_or("ошибка")));
    }
    Ok(v)
}

const API: &str = "https://www.googleapis.com/drive/v3/files";
const UPLOAD: &str = "https://www.googleapis.com/upload/drive/v3/files";

fn folder_id(token: &str, saved: &mut Saved) -> Result<String, String> {
    if !saved.folder.is_empty() {
        let v = drive(token, &[&format!("{API}/{}?fields=id,trashed", saved.folder)]);
        if matches!(&v, Ok(v) if v["trashed"].as_bool() == Some(false)) {
            return Ok(saved.folder.clone());
        }
    }
    let q = format!("name='{FOLDER}' and mimeType='application/vnd.google-apps.folder' and trashed=false");
    let found = drive(token, &["-G", API, "--data-urlencode", &format!("q={q}"), "--data-urlencode", "fields=files(id)"])?;
    let id = match found["files"].as_array().and_then(|f| f.first()).and_then(|f| f["id"].as_str()) {
        Some(id) => id.to_string(),
        None => {
            let made = drive(token, &["-X", "POST", API, "-H", "Content-Type: application/json",
                "--data", &format!("{{\"name\":\"{FOLDER}\",\"mimeType\":\"application/vnd.google-apps.folder\"}}")])?;
            made["id"].as_str().ok_or("папка на Диске не создалась")?.to_string()
        }
    };
    saved.folder = id.clone();
    Ok(id)
}

struct Remote {
    id: String,
    name: String,
    modified: String,
}

fn list(token: &str, folder: &str) -> Result<Vec<Remote>, String> {
    let q = format!("'{folder}' in parents and trashed=false");
    let v = drive(token, &["-G", API, "--data-urlencode", &format!("q={q}"), "--data-urlencode", "fields=files(id,name,modifiedTime)", "--data-urlencode", "pageSize=1000"])?;
    Ok(v["files"].as_array().map(|files| files.iter().filter_map(|f| Some(Remote {
        id: f["id"].as_str()?.to_string(),
        name: f["name"].as_str()?.to_string(),
        modified: f["modifiedTime"].as_str()?.to_string(),
    })).collect()).unwrap_or_default())
}

fn temp(name: &str) -> PathBuf {
    std::env::temp_dir().join(format!("winteria-cloud-{}-{name}", std::process::id()))
}

/// Packs the project and sends it: a new Drive file (no id) or a new version of one. Returns (id, modifiedTime).
fn upload(token: &str, folder: &str, project: &Path, id: Option<&str>) -> Result<(String, String), String> {
    let pack = temp("up.wpack");
    crate::pack::pack(project, &pack)?;
    let size = std::fs::metadata(&pack).map(|m| m.len()).unwrap_or(0);
    if size > MAX_UPLOAD {
        let _ = std::fs::remove_file(&pack);
        return Err(format!("{} больше {} МБ со звуками", project.display(), MAX_UPLOAD >> 20));
    }
    let body = format!("@{}", pack.display());
    let v = match id {
        Some(id) => drive(token, &["-X", "PATCH", &format!("{UPLOAD}/{id}?uploadType=media&fields=id,modifiedTime"),
            "-H", "Content-Type: application/octet-stream", "--data-binary", &body]),
        None => {
            let name = format!("{}.{}", project.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| "Проект".into()), crate::pack::EXT);
            let meta = temp("meta.json");
            let json = serde_json::json!({ "name": name, "parents": [folder] }).to_string();
            std::fs::write(&meta, json).map_err(|e| e.to_string())?;
            let r = drive(token, &["-X", "POST", &format!("{UPLOAD}?uploadType=multipart&fields=id,modifiedTime"),
                "-F", &format!("metadata=<{};type=application/json;charset=UTF-8", meta.display()),
                "-F", &format!("file=@{};type=application/octet-stream", pack.display())]);
            let _ = std::fs::remove_file(&meta);
            r
        }
    };
    let _ = std::fs::remove_file(&pack);
    let v = v?;
    Ok((v["id"].as_str().ok_or("Диск не вернул файл")?.to_string(), v["modifiedTime"].as_str().unwrap_or_default().to_string()))
}

/// Brings a Drive file down and unpacks it into "С Google Диска" (a new folder, never over a project of the user).
/// `replace`: an earlier copy that came down from Drive, removed first (only inside "С Google Диска").
fn download(token: &str, remote: &Remote, hub: &Path, suffix: &str, replace: Option<&Path>) -> Result<PathBuf, String> {
    let file = temp("down.wpack");
    let out = crate::updater::curl().args(["-sS", "-f", "-L", "-H"]).arg(format!("Authorization: Bearer {token}"))
        .arg(format!("{API}/{}?alt=media", remote.id)).arg("-o").arg(&file).output().map_err(|e| format!("curl.exe: {e}"))?;
    if !out.status.success() {
        return Err(format!("не скачалось «{}»", remote.name));
    }
    let down = hub.join(DOWN_DIR);
    if let Some(old) = replace.and_then(Path::parent).filter(|dir| dir.starts_with(&down) && *dir != down.as_path()) {
        let _ = std::fs::remove_dir_all(old);
    }
    std::fs::create_dir_all(&down).map_err(|e| e.to_string())?;
    let stem = Path::new(&remote.name).file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| "Проект".into());
    let named = temp(&format!("{stem}{suffix}.{}", crate::pack::EXT));
    std::fs::rename(&file, &named).or_else(|_| std::fs::copy(&file, &named).map(|_| ())).map_err(|e| e.to_string())?;
    let r = crate::pack::unpack(&named, &down);
    let _ = std::fs::remove_file(&named);
    let _ = std::fs::remove_file(&file);
    r
}

/// One round: returns how many projects went up or came down.
fn round(projects: &[PathBuf], hub: &Path) -> Result<usize, String> {
    let token = crate::google_auth::access_token()?;
    let mut saved = load_state();
    let folder = folder_id(&token, &mut saved)?;
    let remotes = list(&token, &folder)?;
    let mut moved = 0;
    let mut errors = Vec::new();
    let set = |path: &Path, m: Mark| live(|l| { l.marks.insert(path.to_path_buf(), m); });

    // what is on Drive
    for remote in &remotes {
        let known = saved.entries.iter().position(|e| e.id == remote.id);
        match known {
            None => {
                // from another computer, or sent earlier and forgotten here: it comes down
                match download(&token, remote, hub, "", None) {
                    Ok(local) => {
                        let local_time = mtime(&local).unwrap_or(0);
                        set(&local, Mark::Synced);
                        saved.entries.push(Entry { id: remote.id.clone(), remote: remote.modified.clone(), local, local_time });
                        moved += 1;
                    }
                    Err(e) => errors.push(e),
                }
            }
            Some(i) => {
                let entry = saved.entries[i].clone();
                let here = mtime(&entry.local);
                let local_changed = here.is_some_and(|t| t != entry.local_time);
                let remote_changed = remote.modified != entry.remote;
                if here.is_none() {
                    // the project was deleted or moved here: Drive keeps it, it is not sent again
                    continue;
                }
                if remote_changed {
                    set(&entry.local, Mark::Busy);
                    let ours = entry.local.starts_with(hub.join(DOWN_DIR));
                    let result = if local_changed {
                        // changed on both sides: the other version comes down beside, this one goes up below
                        download(&token, remote, hub, " (с другого ПК)", None).map(|_| None)
                    } else if ours {
                        download(&token, remote, hub, "", Some(&entry.local)).map(Some)
                    } else {
                        // the user's own project stays as it is; the newer version lands in "С Google Диска" and is the
                        // one that syncs from now on
                        download(&token, remote, hub, "", None).map(Some)
                    };
                    match result {
                        Ok(Some(local)) => {
                            set(&entry.local, Mark::Synced);
                            let e = &mut saved.entries[i];
                            e.local_time = mtime(&local).unwrap_or(0);
                            e.local = local.clone();
                            e.remote = remote.modified.clone();
                            set(&local, Mark::Synced);
                            moved += 1;
                        }
                        Ok(None) => {
                            saved.entries[i].remote = remote.modified.clone();
                            moved += 1;
                        }
                        Err(e) => {
                            set(&entry.local, Mark::Failed);
                            errors.push(e);
                        }
                    }
                }
            }
        }
    }
    save_state(&saved);

    // what changed here; empty projects, copies of another project and what was put aside stay on this computer
    let mut seen = std::collections::HashSet::new();
    for project in projects {
        if !crate::project::is_project_file(project) || project.starts_with(hub.join(ASIDE_DIR)) {
            continue;
        }
        match content_key(project) {
            Some(key) if seen.insert(key) => {}
            _ => continue,
        }
        let Some(now) = mtime(project) else { continue };
        let entry = saved.entries.iter().position(|e| e.local == *project);
        if let Some(i) = entry {
            if saved.entries[i].local_time == now {
                set(project, Mark::Synced);
                continue;
            }
        }
        set(project, Mark::Busy);
        let id = entry.map(|i| saved.entries[i].id.clone());
        match upload(&token, &folder, project, id.as_deref()) {
            Ok((id, remote)) => {
                match entry {
                    Some(i) => {
                        saved.entries[i].remote = remote;
                        saved.entries[i].local_time = now;
                    }
                    None => saved.entries.push(Entry { id, remote, local: project.clone(), local_time: now }),
                }
                set(project, Mark::Synced);
                moved += 1;
                save_state(&saved);
            }
            Err(e) => {
                set(project, Mark::Failed);
                errors.push(e);
            }
        }
    }
    save_state(&saved);
    match errors.first() {
        Some(e) if moved == 0 => Err(e.clone()),
        Some(e) => Err(format!("{moved} синхронизировано, но: {e}")),
        None => Ok(moved),
    }
}
