//! Start screen of the PC album workspace: the projects as pictures of their playlists, templates and backups.
use super::*;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};

const SEC_TEMPLATES: usize = 2;
const SEC_BACKUPS: usize = 4;

/// What a card shows of a project without loading it: the clips as (row, start, end), both times as a part of the song.
struct Thumb {
    clips: Vec<(u16, f32, f32)>,
    rows: u16,
    bars: u32,
    bpm: f32,
}

#[derive(Default)]
struct Thumbs {
    ready: HashMap<PathBuf, (std::time::SystemTime, Option<Arc<Thumb>>)>,
    busy: bool,
}

fn thumbs() -> &'static Mutex<Thumbs> {
    static THUMBS: OnceLock<Mutex<Thumbs>> = OnceLock::new();
    THUMBS.get_or_init(Default::default)
}

/// Reads only the bars of the playlist out of the file; sounds, patterns and notes are skipped.
fn read_thumb(path: &Path) -> Option<Thumb> {
    #[derive(serde::Deserialize)]
    struct File {
        #[serde(default)]
        version: u32,
        project: Song,
    }
    #[derive(serde::Deserialize)]
    struct Song {
        #[serde(default)]
        bpm: f32,
        #[serde(default)]
        arrangement: Lanes,
    }
    #[derive(Default, serde::Deserialize)]
    #[serde(default)]
    struct Lanes { clips: Vec<Bar> }
    #[derive(serde::Deserialize)]
    struct Bar {
        lane: usize,
        #[serde(alias = "start_bar")]
        start: u32,
        #[serde(alias = "bars")]
        len: u32,
    }
    let file: File = serde_json::from_str(&std::fs::read_to_string(path).ok()?).ok()?;
    // version 1 kept whole bars
    let unit = if file.version < 2 { TICKS_PER_BAR } else { 1 };
    let clips = &file.project.arrangement.clips;
    let end = clips.iter().map(|clip| clip.start.saturating_add(clip.len).saturating_mul(unit)).max().unwrap_or(0);
    let bars = end.div_ceil(TICKS_PER_BAR);
    let whole = (bars.max(4) * TICKS_PER_BAR) as f32;
    // only the tracks with clips take a row
    let mut lanes: Vec<usize> = clips.iter().map(|clip| clip.lane).collect();
    lanes.sort_unstable();
    lanes.dedup();
    Some(Thumb {
        rows: lanes.len() as u16,
        clips: clips.iter().take(800).map(|clip| {
            let start = clip.start.saturating_mul(unit) as f32;
            (lanes.binary_search(&clip.lane).unwrap_or(0) as u16, start / whole, (start + clip.len.saturating_mul(unit) as f32) / whole)
        }).collect(),
        bars,
        bpm: file.project.bpm,
    })
}

/// Reads the pictures that are missing or older than their file, one after another, beside the program.
fn request_thumbs(ctx: &egui::Context, items: &[(PathBuf, std::time::SystemTime)]) {
    let Ok(mut state) = thumbs().lock() else { return };
    if state.busy { return; }
    let missing: Vec<_> = items.iter().filter(|(path, time)| state.ready.get(path).map_or(true, |ready| ready.0 != *time)).cloned().collect();
    if missing.is_empty() { return; }
    state.busy = true;
    let ctx = ctx.clone();
    std::thread::spawn(move || {
        for (path, time) in missing {
            let thumb = read_thumb(&path).map(Arc::new);
            if let Ok(mut state) = thumbs().lock() { state.ready.insert(path, (time, thumb)); }
            ctx.request_repaint();
        }
        if let Ok(mut state) = thumbs().lock() { state.busy = false; }
    });
}

fn ago(time: std::time::SystemTime) -> String {
    let minutes = time.elapsed().map_or(0, |passed| passed.as_secs() / 60);
    match minutes {
        0 => "только что".into(),
        1..=59 => format!("{minutes} мин назад"),
        60..=1439 => format!("{} ч назад", minutes / 60),
        1440..=43199 => format!("{} дн. назад", minutes / 1440),
        _ => format!("{} мес. назад", minutes / 43200),
    }
}

/// The section of the gallery a project belongs to, by the day it was saved. `today` is the moment the day began.
fn day_section(time: std::time::SystemTime, today: std::time::SystemTime) -> &'static str {
    let back = |days: u64| today - std::time::Duration::from_secs(days * 86_400);
    if time >= today { "Сегодня" }
    else if time >= back(1) { "Вчера" }
    else if time >= back(6) { "На этой неделе" }
    else if time >= back(29) { "В этом месяце" }
    else { "Раньше" }
}

/// How the gallery cuts the recent projects into groups: by the day (0), by tempo (1), by length (2) or by how many tracks are used (3).
const GROUPINGS: [&str; 4] = ["Дни", "Темп", "Длина", "Размер"];

/// The group of a project from what its picture knows of it: (order, title). Not read yet: the last group.
fn group_of(mode: u8, path: &Path) -> (usize, &'static str) {
    let thumb = thumbs().lock().ok().and_then(|state| state.ready.get(path).and_then(|entry| entry.1.clone()));
    let Some(thumb) = thumb else { return (9, "Читаю проекты…") };
    match mode {
        1 => match thumb.bpm {
            bpm if bpm < 90.0 => (0, "Медленные · до 90 BPM"),
            bpm if bpm < 120.0 => (1, "Спокойные · 90–119 BPM"),
            bpm if bpm < 150.0 => (2, "Бодрые · 120–149 BPM"),
            _ => (3, "Быстрые · 150+ BPM"),
        },
        2 => match thumb.bars {
            0 => (0, "Пустые"),
            1..=2 => (1, "Лупы · 1–2 такта"),
            3..=8 => (2, "Зарисовки · 3–8 тактов"),
            9..=32 => (3, "Треки · 9–32 такта"),
            _ => (4, "Длинные · больше 32 тактов"),
        },
        _ => match thumb.rows {
            0 => (0, "Пустые"),
            1..=2 => (1, "Наброски · 1–2 дорожки"),
            3..=5 => (2, "Малые · 3–5 дорожек"),
            6..=10 => (3, "Средние · 6–10 дорожек"),
            _ => (4, "Большие · 11+ дорожек"),
        },
    }
}

/// The line over one section of the gallery: its name, how many projects, a hairline to the edge.
fn day_header(ui: &mut Ui, width: f32, title: &str, count: usize) {
    let (rect, _) = ui.allocate_exact_size(vec2(width, 26.0), Sense::hover());
    let p = ui.painter();
    p.rect_filled(Rect::from_min_size(rect.left_center() - vec2(0.0, 8.0), vec2(3.0, 16.0)), 1.0, p_accent());
    let name = p.text(rect.left_center() + vec2(11.0, 0.0), Align2::LEFT_CENTER, title, FontId::proportional(fs(15.0)), ink());
    let number = p.text(pos2(name.right() + 8.0, rect.center().y), Align2::LEFT_CENTER, count.to_string(), FontId::proportional(fs(12.0)), muted());
    p.hline(number.right() + 12.0..=rect.right(), rect.center().y, Stroke::new(1.0, surface_edge()));
}

// ── pinned and liked projects, albums ──

/// Projects the user pinned or liked and the albums, kept beside the list of recent projects.
#[derive(Default, Clone)]
struct Marks { pins: Vec<PathBuf>, likes: Vec<PathBuf>, albums: Vec<Album>, folders: Vec<Folder> }

/// A folder of the gallery: it holds projects and other folders; a project lies in one folder at most.
#[derive(Clone, Default)]
struct Folder { name: String, parent: Option<usize>, projects: Vec<PathBuf> }

/// A project card on its way to a folder.
#[derive(Clone)]
struct ProjectDrag(PathBuf);

/// A named set of tracks; a track lies in one album at most.
#[derive(Clone, Default)]
struct Album { name: String, tracks: Vec<PathBuf> }

impl Marks {
    fn album_of(&self, path: &Path) -> Option<usize> {
        self.albums.iter().position(|album| album.tracks.iter().any(|track| track == path))
    }

    /// Puts the track into an album (`None` makes a new one); choosing its own album takes it out.
    fn send_to_album(&mut self, path: &Path, album: Option<usize>) {
        let from = self.album_of(path);
        for album in &mut self.albums { album.tracks.retain(|track| track != path); }
        let to = match album {
            Some(index) if from == Some(index) => return,
            Some(index) => index,
            None => {
                let name = (1..).map(|number| format!("Альбом {number}"))
                    .find(|name| !self.albums.iter().any(|album| &album.name == name)).unwrap_or_default();
                self.albums.push(Album { name, tracks: Vec::new() });
                self.albums.len() - 1
            }
        };
        if let Some(album) = self.albums.get_mut(to) { album.tracks.push(path.to_path_buf()); }
    }

    fn folder_of(&self, path: &Path) -> Option<usize> {
        self.folders.iter().position(|folder| folder.projects.iter().any(|project| project == path))
    }

    fn children(&self, parent: Option<usize>) -> Vec<usize> {
        (0..self.folders.len()).filter(|&index| self.folders[index].parent == parent).collect()
    }

    /// The folder and everything inside it.
    fn subtree(&self, root: usize) -> Vec<usize> {
        let mut found = vec![root];
        let mut at = 0;
        while at < found.len() {
            let next = self.children(Some(found[at]));
            for child in next { if !found.contains(&child) { found.push(child); } }
            at += 1;
        }
        found
    }

    /// Projects of the folder and of the folders inside it.
    fn folder_projects(&self, root: usize) -> Vec<PathBuf> {
        self.subtree(root).into_iter().flat_map(|index| self.folders[index].projects.clone()).collect()
    }

    /// Puts a project into a folder (`None` takes it out of every folder).
    fn move_to_folder(&mut self, path: &Path, folder: Option<usize>) {
        for folder in &mut self.folders { folder.projects.retain(|project| project != path); }
        if let Some(folder) = folder.and_then(|index| self.folders.get_mut(index)) { folder.projects.push(path.to_path_buf()); }
    }

    fn add_folder(&mut self, parent: Option<usize>) -> usize {
        let name = (1..).map(|number| format!("Папка {number}")).find(|name| !self.folders.iter().any(|folder| &folder.name == name)).unwrap_or_default();
        self.folders.push(Folder { name, parent: parent.filter(|&index| index < self.folders.len()), projects: Vec::new() });
        self.folders.len() - 1
    }

    /// Removes the folder and the folders inside it; their projects go back to the gallery.
    fn delete_folder(&mut self, index: usize) {
        if index >= self.folders.len() { return; }
        let gone = self.subtree(index);
        let remap: Vec<Option<usize>> = (0..self.folders.len()).scan(0usize, |kept, old| {
            Some(if gone.contains(&old) { None } else { *kept += 1; Some(*kept - 1) })
        }).collect();
        let old = std::mem::take(&mut self.folders);
        self.folders = old.into_iter().enumerate().filter(|(at, _)| remap[*at].is_some())
            .map(|(_, mut folder)| { folder.parent = folder.parent.and_then(|parent| remap[parent]); folder }).collect();
    }

    fn parse(text: &str) -> Marks {
        let mut marks = Marks::default();
        for line in text.lines() {
            match line.split_once('\t') {
                Some(("pin", path)) => marks.pins.push(path.into()),
                Some(("like", path)) => marks.likes.push(path.into()),
                Some(("album", name)) => marks.albums.push(Album { name: name.to_owned(), tracks: Vec::new() }),
                Some(("track", path)) => if let Some(album) = marks.albums.last_mut() { album.tracks.push(path.into()); },
                Some(("folder", rest)) => {
                    let (name, parent) = rest.rsplit_once('\t').unwrap_or((rest, "-"));
                    marks.folders.push(Folder { name: name.to_owned(), parent: parent.parse().ok(), projects: Vec::new() });
                }
                Some(("fproj", path)) => if let Some(folder) = marks.folders.last_mut() { folder.projects.push(path.into()); },
                _ => {}
            }
        }
        let count = marks.folders.len();
        for (at, folder) in marks.folders.iter_mut().enumerate() { folder.parent = folder.parent.filter(|&parent| parent < count && parent != at); }
        // the gallery always offers one album to send a track to
        if marks.albums.is_empty() { marks.albums.push(Album { name: "Альбом".into(), tracks: Vec::new() }); }
        marks
    }

    fn text(&self) -> String {
        let lines = |kind: &str, list: &[PathBuf]| list.iter().map(|path| format!("{kind}\t{}\n", path.display())).collect::<String>();
        let albums = self.albums.iter().map(|album| format!("album\t{}\n{}", album.name, lines("track", &album.tracks))).collect::<String>();
        let folders = self.folders.iter().map(|folder| format!("folder\t{}\t{}\n{}", folder.name, folder.parent.map_or("-".to_owned(), |parent| parent.to_string()), lines("fproj", &folder.projects))).collect::<String>();
        lines("pin", &self.pins) + &lines("like", &self.likes) + &albums + &folders
    }

    fn save(&self) { let _ = std::fs::write(MARKS_FILE, self.text()); }
}

/// The folders on the left of the gallery (off: the gallery keeps one wide grid).
const SHOW_FOLDERS: bool = false;

const ACCOUNT_DRAWER: &str = "album_account_drawer";

const MARKS_FILE: &str = "gallery_marks.txt";

fn marks() -> &'static Mutex<Marks> {
    static MARKS: OnceLock<Mutex<Marks>> = OnceLock::new();
    MARKS.get_or_init(|| Mutex::new(Marks::parse(&std::fs::read_to_string(MARKS_FILE).unwrap_or_default())))
}

fn toggle_mark(path: &Path, pin: bool) {
    let Ok(mut marks) = marks().lock() else { return };
    let list = if pin { &mut marks.pins } else { &mut marks.likes };
    match list.iter().position(|other| other == path) {
        Some(at) => { list.remove(at); }
        None => list.push(path.to_path_buf()),
    }
    marks.save();
}

// ── listening to a project on its card ──

/// Rate and longest length of the sound rendered for a card.
const PLAYER_RATE: u32 = 22050;
const PLAYER_SECONDS: f32 = 120.0;

#[derive(Default)]
struct Player {
    path: Option<PathBuf>,
    /// grows with every start and stop, so that a late render is dropped
    ticket: u64,
    rendered: Option<Result<Arc<crate::project::SampleData>, String>>,
    /// set once the sound is handed to the audio engine
    sent: Option<std::time::Instant>,
    heard: bool,
    seconds: f32,
    progress: f32,
}

fn player() -> &'static Mutex<Player> {
    static PLAYER: OnceLock<Mutex<Player>> = OnceLock::new();
    PLAYER.get_or_init(Default::default)
}

/// Renders the song of a project file without opening it.
fn render_preview(path: &Path) -> Result<crate::project::SampleData, String> {
    let (mut project, _) = crate::project::Project::load(path)?;
    project.song_mode = true;
    project.metronome = false;
    // a song built in the main arrangement is what the card plays
    if let Some(main) = project.main_scene() {
        if !project.scenes[main].arrangement.clips.is_empty() { project.switch_scene(main); }
    }
    let bars = project.arrangement.song_end_bar();
    if bars == 0 { return Err("в проекте нет клипов".into()); }
    let bpm = project.bpm.clamp(20.0, 400.0);
    let longest = (PLAYER_SECONDS * bpm / 240.0) as u32;
    let settings = crate::audio_engine::export::ExportSettings {
        sample_rate: PLAYER_RATE, depth: crate::audio_engine::export::BitDepth::Pcm16, bars: bars.min(longest.max(1)), tail_secs: 0.0,
    };
    let sound = crate::audio_engine::export::render(&project, &settings);
    Ok(crate::project::SampleData::from_frames(PLAYER_RATE, 2, &sound))
}

enum Pick { Project(PathBuf), Backup(PathBuf), Template(usize) }

struct Card { name: String, time: Option<std::time::SystemTime>, pick: Pick, accent: usize }

impl WinteriaApp {
    /// Silences the card that is playing.
    pub(super) fn album_stop_preview(&mut self) {
        let Ok(mut player) = player().lock() else { return };
        if player.path.is_none() { return; }
        if player.sent.is_some() { self.shared.send(Cmd::PreviewStop); }
        let ticket = player.ticket + 1;
        *player = Player { ticket, ..Default::default() };
    }

    fn album_toggle_preview(&mut self, ctx: &egui::Context, path: &Path) {
        let same = player().lock().is_ok_and(|player| player.path.as_deref() == Some(path));
        self.album_stop_preview();
        if same { return; }
        let Ok(mut state) = player().lock() else { return };
        state.path = Some(path.to_path_buf());
        let (ticket, path, ctx) = (state.ticket, path.to_path_buf(), ctx.clone());
        std::thread::spawn(move || {
            let result = std::panic::catch_unwind(|| render_preview(&path))
                .unwrap_or_else(|_| Err("не получилось отрендерить".into())).map(Arc::new);
            if let Ok(mut state) = player().lock() {
                if state.ticket == ticket { state.rendered = Some(result); }
            }
            ctx.request_repaint();
        });
    }

    /// Hands a finished render to the audio engine and follows it to its end.
    fn album_follow_preview(&mut self, ctx: &egui::Context) {
        let mut stop = false;
        if let Ok(mut state) = player().lock() {
            match state.rendered.take() {
                Some(Ok(sound)) => {
                    state.seconds = sound.mono.len() as f32 / sound.rate as f32;
                    state.sent = Some(std::time::Instant::now());
                    self.shared.send(Cmd::Preview(sound));
                }
                Some(Err(error)) => { self.status = format!("Не играет: {error}"); stop = true; }
                None => {}
            }
            if let Some(sent) = state.sent {
                let progress = f32::from_bits(self.shared.preview_pos.load(Ordering::Relaxed));
                if (0.0..=1.0).contains(&progress) {
                    state.heard = true;
                    state.progress = progress;
                } else if state.heard || sent.elapsed().as_secs() >= 2 {
                    // the end of the song, or no sound card to play it
                    stop = true;
                }
            }
            if state.path.is_some() { ctx.request_repaint_after(std::time::Duration::from_millis(50)); }
        }
        if stop { self.album_stop_preview(); }
    }

    /// The account sidebar of the gallery: slides in from the left with the picture, the name and what the program offers.
    #[cfg(not(any(target_os = "android", target_arch = "wasm32")))]
    fn album_account_drawer(&mut self, ctx: &egui::Context) {
        let id = egui::Id::new(ACCOUNT_DRAWER);
        let open = ctx.data(|d| d.get_temp::<bool>(id)).unwrap_or(false);
        let shown = slide_progress(ctx, id.with("slide"), open, 0.16);
        if shown <= 0.0 { return; }
        let Some(p) = crate::google_auth::profile() else {
            ctx.data_mut(|d| d.insert_temp(id, false));
            return;
        };
        let screen = ctx.screen_rect();
        let width = (screen.width() * 0.8).min(320.0);
        let mut close = open && esc_layer(ctx, id);
        egui::Area::new(id.with("scrim")).order(egui::Order::Middle).fixed_pos(screen.min).movable(false).show(ctx, |ui| {
            let (rect, hit) = ui.allocate_exact_size(screen.size(), Sense::click());
            ui.painter().rect_filled(rect, 0.0, Color32::from_black_alpha((145.0 * shown) as u8));
            close |= hit.clicked();
        });
        egui::Area::new(id.with("area")).order(egui::Order::Foreground).movable(false).constrain(false)
            .fixed_pos(pos2(screen.left() - (1.0 - shown) * width, screen.top())).show(ctx, |ui| {
                let corners = egui::Rounding { ne: 18.0, se: 18.0, ..Default::default() };
                Frame::none().fill(surface_fill()).stroke(Stroke::new(1.0, surface_edge())).rounding(corners)
                    .inner_margin(Margin::symmetric(12.0, 14.0)).show(ui, |ui| {
                        mobile_visuals(ui);
                        let content = (width - 26.0).max(1.0);
                        ui.set_width(content);
                        ui.set_min_height((screen.height() - 28.0).max(1.0));
                        ui.horizontal(|ui| {
                            crate::ui::mobile::account_avatar(ui, &p, 52.0);
                            ui.add_space(8.0);
                            ui.vertical(|ui| {
                                ui.add_space(4.0);
                                let name = if p.name.is_empty() { p.email.clone() } else { p.name.clone() };
                                ui.add(egui::Label::new(RichText::new(name).size(fs(17.0)).strong().color(ink())).truncate());
                                let sub = if p.email.is_empty() { "Локальная запись".to_string() } else { p.email.clone() };
                                ui.add(egui::Label::new(RichText::new(sub).size(fs(12.0)).color(muted())).truncate());
                            });
                        });
                        ui.add_space(10.0);
                        ui.separator();
                        if drawer_row(ui, Icon::Wave, "Звук и MIDI", false).clicked() { self.show_audio = true; close = true; }
                        let light = theme::ocean_light();
                        if drawer_row(ui, Icon::Settings, if light { "Тёмная тема" } else { "Светлая тема" }, false).clicked() {
                            theme::set_ocean_light(!light);
                            theme::apply_visuals(ctx);
                        }
                        if drawer_row(ui, Icon::Repeat, &self.album_update_label(ctx), false).clicked() { self.album_update_click(); }
                        let auto = crate::updater::auto_enabled();
                        if drawer_row(ui, Icon::Settings, if auto { "Автообновление: вкл · выключить" } else { "Автообновление: выкл · включить" }, !auto).clicked() {
                            crate::updater::set_auto(!auto);
                        }
                        ui.separator();
                        if !p.email.is_empty() {
                            if crate::google_auth::can_sync() {
                                let busy = crate::cloud::busy();
                                if drawer_row(ui, Icon::Repeat, if busy { "Синхронизирую с Google Диском…" } else { "Синхронизировать с Google Диском" }, busy).clicked() && !busy {
                                    crate::cloud::sync_now();
                                    self.hub_cache = None;
                                }
                                let said = crate::cloud::message();
                                if !said.is_empty() {
                                    ui.label(RichText::new(said).size(fs(11.5)).color(muted()));
                                }
                            } else if drawer_row(ui, Icon::Repeat, "Включить синхронизацию с Диском (войти заново)", false).clicked() {
                                crate::google_auth::sign_out();
                                crate::google_auth::sign_in();
                                close = true;
                            }
                            ui.separator();
                        }
                        if drawer_row(ui, Icon::Exit, "Выйти из аккаунта", false).clicked() {
                            crate::google_auth::sign_out();
                            close = true;
                        }
                    });
            });
        if close {
            ctx.data_mut(|d| d.insert_temp(id, false));
            ctx.request_repaint();
        }
    }

    pub(in crate::ui) fn album_home(&mut self, ctx: &egui::Context) {
        let error_id = egui::Id::new("m_project_save_error");
        let search_id = egui::Id::new("album_home_search");
        let mut search = ctx.data(|d| d.get_temp::<String>(search_id)).unwrap_or_default();
        let mut create = false;
        egui::TopBottomPanel::top("album_home_header").exact_height(58.0)
            .frame(Frame::none().fill(surface_fill()).inner_margin(Margin::symmetric(16.0, 12.0))).show(ctx, |ui| {
                mobile_visuals(ui);
                ui.horizontal(|ui| {
                    for (section, label) in [(0, "Проекты"), (SEC_TEMPLATES, "Шаблоны"), (SEC_BACKUPS, "Копии")] {
                        let on = self.m_sec == section || (section == 0 && !matches!(self.m_sec, SEC_TEMPLATES | SEC_BACKUPS));
                        if ui.add(state_button(label, on)).clicked() { self.m_sec = section; }
                    }
                    ui.add_space(8.0);
                    ui.add(egui::TextEdit::singleline(&mut search).hint_text("Поиск").desired_width(240.0).margin(Margin::symmetric(10.0, 7.0)));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let new = egui::Button::new(RichText::new("+  Новый проект").color(on_accent())).fill(p_accent());
                        create = ui.add(new).clicked();
                        #[cfg(not(any(target_os = "android", target_arch = "wasm32")))]
                        if account_button(ui) { ctx.data_mut(|d| d.insert_temp(egui::Id::new(ACCOUNT_DRAWER), true)); }
                        if ui.button("Открыть файл…").on_hover_text("Ctrl+O").clicked() {
                            let before = self.path.clone();
                            self.open_project();
                            if self.path.is_some() && self.path != before { self.m_open_studio(SEC_PLAYLIST); }
                        }
                        // signed in, sound and the theme are in the account menu (the pill on the left)
                        #[cfg(not(any(target_os = "android", target_arch = "wasm32")))]
                        let in_menu = crate::google_auth::profile().is_some();
                        #[cfg(any(target_os = "android", target_arch = "wasm32"))]
                        let in_menu = false;
                        if !in_menu {
                            if ui.button("Звук и MIDI").clicked() { self.show_audio = true; }
                            let light = theme::ocean_light();
                            if ui.button(if light { "🌙" } else { "☀" }).on_hover_text(if light { "Тёмный океан" } else { "Светлый океан" }).clicked() {
                                theme::set_ocean_light(!light);
                                theme::apply_visuals(ctx);
                            }
                        }
                        // the project that is still open
                        if self.path.is_some() || !self.project.arrangement.clips.is_empty() {
                            let label = format!("‹ {}", self.project.name);
                            if ui.add(egui::Button::new(label).truncate()).on_hover_text("Вернуться в открытый проект").clicked() {
                                self.album_stop_preview();
                                self.m_open_studio(SEC_PLAYLIST);
                            }
                        }
                    });
                });
            });
        ctx.data_mut(|d| d.insert_temp(search_id, search.clone()));
        #[cfg(not(any(target_os = "android", target_arch = "wasm32")))]
        self.album_account_drawer(ctx);

        self.album_follow_preview(ctx);
        let projects = !matches!(self.m_sec, SEC_TEMPLATES | SEC_BACKUPS);
        let folder_id = egui::Id::new(FOLDER_SELECTED);
        let selected_folder = if projects { ctx.data(|d| d.get_temp::<usize>(folder_id)).filter(|&index| index != usize::MAX) } else { None };
        let selected_folder = selected_folder.filter(|&index| marks().lock().is_ok_and(|marks| index < marks.folders.len()));
        // the folder sidebar is gone from the gallery: every project shows in the tabs again
        let selected_folder = selected_folder.filter(|_| SHOW_FOLDERS);
        let group_id = egui::Id::new("album_home_grouping");
        let mut grouping = ctx.data(|d| d.get_temp::<u8>(group_id)).unwrap_or(0).min(3);
        let tab_id = egui::Id::new("album_home_tab");
        let mut tab = ctx.data(|d| d.get_temp::<u8>(tab_id)).unwrap_or(0);
        if projects {
            egui::TopBottomPanel::top("album_home_tabs").exact_height(52.0).show_separator_line(false)
                .frame(Frame::none().fill(p_bg()).inner_margin(Margin { left: 16.0, right: 16.0, top: 12.0, bottom: 0.0 })).show(ctx, |ui| {
                    mobile_visuals(ui);
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 4.0;
                        if let Some(folder) = selected_folder {
                            let name = marks().lock().ok().and_then(|marks| marks.folders.get(folder).map(|folder| folder.name.clone())).unwrap_or_default();
                            draw_folder(ui.painter(), ui.cursor().left_center() + vec2(10.0, 0.0), p_accent());
                            ui.add_space(26.0);
                            ui.label(RichText::new(name).size(fs(18.0)).strong().color(ink()));
                        } else {
                            for (index, label) in [(0, "Недавние"), (1, "Закреплённые"), (2, "Избранные")] {
                                if ui.add(state_button(label, tab == index).min_size(vec2(160.0, 36.0))).clicked() { tab = index; }
                            }
                        }
                        if selected_folder.is_none() && tab == 0 {
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                ui.add_space(8.0);
                                // the gallery reads the projects and sorts them into groups on its own
                                for (index, label) in GROUPINGS.iter().enumerate().rev() {
                                    if ui.add(state_button(*label, grouping as usize == index).min_size(vec2(74.0, 32.0)))
                                        .on_hover_text(match index { 0 => "Группы по дням", 1 => "Группы по темпу: узнаётся из проекта", 2 => "Группы по длине: лупы, зарисовки, треки", _ => "Группы по размеру: сколько дорожек занято" }).clicked() {
                                        grouping = index as u8;
                                    }
                                }
                                ui.label(RichText::new("Группы").size(fs(12.0)).color(muted()));
                            });
                        }
                    });
                });
            ctx.data_mut(|d| d.insert_temp(tab_id, tab));
            ctx.data_mut(|d| d.insert_temp(group_id, grouping));
        }

        // the folders stand on the left of the projects
        let folder_acts = if projects && SHOW_FOLDERS { folder_panel(ctx, selected_folder) } else { Vec::new() };
        if let Some(pl) = egui::DragAndDrop::payload::<ProjectDrag>(ctx) {
            if let Some(point) = ctx.pointer_interact_pos() {
                let painter = ctx.layer_painter(egui::LayerId::new(egui::Order::Tooltip, egui::Id::new("album_project_drag")));
                let label: String = pl.0.file_stem().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default().chars().take(18).collect();
                let rect = Rect::from_min_size(point + vec2(12.0, -22.0), vec2(150.0, 28.0));
                panel(&painter, rect, 9.0);
                painter.text(rect.center(), Align2::CENTER_CENTER, label, FontId::proportional(fs(12.0)), ink());
            }
        }

        // Google Drive: the gallery's projects are what syncs; a round starts in the background when one is due
        #[cfg(not(any(target_os = "android", target_arch = "wasm32")))]
        if crate::google_auth::can_sync() {
            let list: Vec<PathBuf> = self.hub_cache.get_or_insert_with(|| hub_projects(&self.recent)).iter().map(|(path, ..)| path.clone()).collect();
            crate::cloud::set_projects(list, &crate::ui::hub_dir());
            crate::cloud::tick();
            if crate::cloud::busy() { ctx.request_repaint_after(std::time::Duration::from_millis(500)); }
        }
        let wanted = search.trim().to_lowercase();
        let name_of = |path: &Path| path.file_stem().map_or_else(|| "Проект".to_owned(), |name| name.to_string_lossy().into_owned());
        let mut cards: Vec<Card> = match self.m_sec {
            SEC_TEMPLATES => crate::templates::TEMPLATES.iter().enumerate().filter(|(_, template)| !template.0.starts_with("Empty"))
                .map(|(index, template)| Card { name: template.0.to_string(), time: None, pick: Pick::Template(index), accent: index }).collect(),
            SEC_BACKUPS => {
                let mut files: Vec<_> = std::fs::read_dir(backup_dir()).into_iter().flatten().flatten().filter_map(|entry| {
                    let path = entry.path();
                    let time = entry.metadata().ok()?.modified().ok()?;
                    crate::project::is_project_file(&path).then_some((path, time))
                }).collect();
                files.sort_by_key(|(_, time)| std::cmp::Reverse(*time));
                files.into_iter().enumerate().map(|(index, (path, time))| {
                    let name = name_of(&path);
                    Card { name: if name == "_autosave" { "Автосохранение".into() } else { name }, time: Some(time), pick: Pick::Backup(path), accent: index }
                }).collect()
            }
            _ => self.hub_cache.get_or_insert_with(|| hub_projects(&self.recent)).iter().enumerate()
                .map(|(index, (path, time, _))| Card { name: name_of(path), time: Some(*time), pick: Pick::Project(path.clone()), accent: index }).collect(),
        };
        // a search looks through every project; without one each tab shows its own
        if let Some(folder) = selected_folder.filter(|_| projects && wanted.is_empty()) {
            let inside = marks().lock().map_or_else(|_| Vec::new(), |marks| marks.folder_projects(folder));
            cards.retain(|card| matches!(&card.pick, Pick::Project(path) if inside.contains(path)));
        } else if projects && (wanted.is_empty() || tab != 0) {
            if let Ok(marks) = marks().lock() {
                cards.retain(|card| match &card.pick {
                    Pick::Project(path) => match tab { 1 => marks.pins.contains(path), 2 => marks.likes.contains(path), _ => !marks.pins.contains(path) && marks.album_of(path).is_none() && (!SHOW_FOLDERS || marks.folder_of(path).is_none()) },
                    _ => true,
                });
            }
        }
        if !wanted.is_empty() { cards.retain(|card| card.name.to_lowercase().contains(&wanted)); }
        // the albums stand under the tabs, above the projects; a search looks through them as through everything else
        let albums: Vec<(String, Vec<Card>)> = if projects && wanted.is_empty() && selected_folder.is_none() {
            let list = marks().lock().map_or_else(|_| Vec::new(), |marks| marks.albums.clone());
            list.into_iter().enumerate().map(|(album, entry)| {
                let tracks = entry.tracks.into_iter().enumerate().filter_map(|(index, path)| {
                    let time = std::fs::metadata(&path).ok()?.modified().ok()?;
                    Some(Card { name: name_of(&path), time: Some(time), pick: Pick::Project(path), accent: 1000 * (album + 1) + index })
                }).collect();
                (entry.name, tracks)
            }).collect()
        } else {
            Vec::new()
        };
        let files: Vec<_> = cards.iter().chain(albums.iter().flat_map(|album| &album.1)).filter_map(|card| match &card.pick {
            Pick::Project(path) | Pick::Backup(path) => card.time.map(|time| (path.clone(), time)),
            Pick::Template(_) => None,
        }).collect();
        request_thumbs(ctx, &files);

        let mut picked = None;
        let mut action = None;
        let mut album_edit = None;
        egui::CentralPanel::default().frame(Frame::none().fill(p_bg()).inner_margin(Margin { left: 16.0, right: 8.0, top: 14.0, bottom: 0.0 })).show(ctx, |ui| {
            mobile_visuals(ui);
            if let Some(error) = ui.data(|d| d.get_temp::<String>(error_id)) {
                ui.colored_label(RED, lang::ru_message(&error));
            }
            if !self.status.is_empty() && self.status.starts_with("Не играет") {
                ui.colored_label(RED, &self.status);
            }
            let nothing = if !wanted.is_empty() { "Ничего не найдено" }
                else if selected_folder.is_some() { "Папка пуста. Перетащи проект с карточки на неё слева" }
                else if self.m_sec == SEC_BACKUPS { "Резервных копий пока нет" }
                else if projects && tab == 1 { "Пока ничего не закреплено. Нажми на булавку на карточке" }
                else if projects && tab == 2 { "Пока нет избранного. Нажми на сердечко на карточке" }
                else { "Проектов пока нет. Нажми «Новый проект»" };
            if cards.is_empty() && albums.is_empty() {
                ui.add_space(40.0);
                ui.vertical_centered(|ui| ui.label(RichText::new(nothing).size(fs(16.0)).color(muted())));
                return;
            }
            const GAP: f32 = 14.0;
            let full = ui.available_width() - 16.0;
            let columns = ((full + GAP) / (250.0 + GAP)).floor().max(1.0) as usize;
            let width = ((full - GAP * (columns - 1) as f32) / columns as f32).floor();
            let height = (width * 0.80).round();
            // the recent ones are cut into sections by day; elsewhere the cards are one block
            let mut sections: Vec<(Option<&str>, Vec<&Card>)> = Vec::new();
            if projects && tab == 0 && wanted.is_empty() && selected_folder.is_none() {
                let now = std::time::SystemTime::now();
                let today = now - std::time::Duration::from_secs(theme::since_midnight());
                let mut newest: Vec<&Card> = cards.iter().collect();
                newest.sort_by_key(|card| std::cmp::Reverse(card.time));
                if grouping > 0 {
                    let mut keyed: Vec<((usize, &'static str), &Card)> = newest.into_iter().map(|card| {
                        (match &card.pick { Pick::Project(path) => group_of(grouping, path), _ => (9, "Читаю проекты…") }, card)
                    }).collect();
                    keyed.sort_by_key(|(key, _)| key.0);
                    for (key, card) in keyed {
                        match sections.last_mut() {
                            Some(section) if section.0 == Some(key.1) => section.1.push(card),
                            _ => sections.push((Some(key.1), vec![card])),
                        }
                    }
                    newest = Vec::new();
                }
                for card in newest {
                    let title = Some(day_section(card.time.unwrap_or(now), today));
                    match sections.last_mut() {
                        Some(section) if section.0 == title => section.1.push(card),
                        _ => sections.push((title, vec![card])),
                    }
                }
            } else {
                sections.push((None, cards.iter().collect()));
            }
            egui::ScrollArea::vertical().id_salt(("album_home_grid", self.m_sec, tab)).auto_shrink([false, false]).show(ui, |ui| {
                let mut show = |ui: &mut Ui, rect: Rect, card| {
                    if !ui.is_rect_visible(rect) { return; }
                    match project_card(ui, rect, card) {
                        Some(Act::Open) => picked = Some(card),
                        Some(other) => if let Pick::Project(path) | Pick::Backup(path) = &card.pick { action = Some((other, path.clone())); },
                        None => {}
                    }
                };
                let cell = |area: Rect, (column, row): (usize, usize), (wide, tall): (usize, usize)| {
                    Rect::from_min_size(area.min + vec2(column as f32 * (width + GAP), row as f32 * (height + GAP)),
                        vec2(wide as f32 * (width + GAP) - GAP, tall as f32 * (height + GAP) - GAP))
                };
                for (index, (name, tracks)) in albums.iter().enumerate() {
                    let (open, edit) = album_header(ui, full, index, name, tracks.len(), albums.len() > 1);
                    if edit.is_some() { album_edit = edit; }
                    ui.add_space(GAP - ui.spacing().item_spacing.y);
                    if !open { continue; }
                    if tracks.is_empty() {
                        ui.label(RichText::new("Пусто. Нажми на пластинку на карточке трека").color(muted()));
                        ui.add_space(GAP);
                        continue;
                    }
                    let lines = tracks.len().div_ceil(columns);
                    let (area, _) = ui.allocate_exact_size(vec2(full, lines as f32 * (height + GAP)), Sense::hover());
                    for (at, card) in tracks.iter().enumerate() {
                        show(ui, cell(area, (at % columns, at / columns), (1, 1)), card);
                    }
                }
                if cards.is_empty() {
                    ui.add_space(26.0);
                    ui.vertical_centered(|ui| ui.label(RichText::new(nothing).size(fs(16.0)).color(muted())));
                }
                for (section, (title, cards)) in sections.iter().enumerate() {
                    if let Some(title) = title {
                        day_header(ui, full, title, cards.len());
                        ui.add_space(GAP - ui.spacing().item_spacing.y);
                    }
                    // bento: in the first section the newest project is big, two more are wide
                    let lead = section == 0 && (grouping == 0 || selected_folder.is_some() || tab != 0 || !wanted.is_empty());
                    let spans: Vec<(usize, usize)> = (0..cards.len()).map(|index| match index {
                        0 if lead && projects && columns >= 3 => (2, 2),
                        1 | 7 if lead && projects && columns >= 4 => (2, 1),
                        _ => (1, 1),
                    }).collect();
                    let (places, rows) = bento(&spans, columns);
                    let (area, _) = ui.allocate_exact_size(vec2(full, rows as f32 * (height + GAP)), Sense::hover());
                    for ((&card, &place), &span) in cards.iter().zip(&places).zip(&spans) {
                        show(ui, cell(area, place, span), card);
                    }
                }
            });
        });
        if let Some((index, edit)) = album_edit {
            if let Ok(mut marks) = marks().lock() {
                match edit {
                    AlbumEdit::Rename(name) => if let Some(album) = marks.albums.get_mut(index) { album.name = name; },
                    // its tracks go back to the recent ones
                    AlbumEdit::Delete => if index < marks.albums.len() && marks.albums.len() > 1 { marks.albums.remove(index); },
                }
                marks.save();
            }
        }
        for act in folder_acts {
            ctx.request_repaint();
            match act {
                FolderAct::Select(index) => ctx.data_mut(|d| d.insert_temp(folder_id, index.unwrap_or(usize::MAX))),
                FolderAct::Add(parent) => if let Ok(mut marks) = marks().lock() {
                    let index = marks.add_folder(parent);
                    let name = marks.folders[index].name.clone();
                    marks.save();
                    ctx.data_mut(|d| { d.insert_temp(egui::Id::new("album_folder_rename"), (index, name)); });
                },
                FolderAct::Rename(index, name) => if let Ok(mut marks) = marks().lock() {
                    if let Some(folder) = marks.folders.get_mut(index).filter(|_| !name.trim().is_empty()) { folder.name = name.trim().to_owned(); }
                    marks.save();
                },
                FolderAct::Delete(index) => if let Ok(mut marks) = marks().lock() {
                    marks.delete_folder(index);
                    marks.save();
                    ctx.data_mut(|d| d.insert_temp(folder_id, usize::MAX));
                },
                FolderAct::Drop(path, folder) => if let Ok(mut marks) = marks().lock() {
                    marks.move_to_folder(&path, folder);
                    marks.save();
                },
            }
        }
        match action {
            Some((Act::Pin, path)) => toggle_mark(&path, true),
            Some((Act::Like, path)) => toggle_mark(&path, false),
            Some((Act::Album(album), path)) => if let Ok(mut marks) = marks().lock() {
                marks.send_to_album(&path, album);
                marks.save();
            },
            Some((Act::Listen, path)) => { self.status.clear(); self.album_toggle_preview(ctx, &path); }
            #[cfg(not(any(target_os = "android", target_arch = "wasm32")))]
            Some((Act::Pack, path)) => {
                let stem = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| "Проект".into());
                if let Some(out) = rfd::FileDialog::new().add_filter("Winteria: проект со звуками (*.wpack)", &[crate::pack::EXT])
                    .set_file_name(format!("{stem}.{}", crate::pack::EXT)).save_file() {
                    self.status = match crate::pack::pack(&path, &out) {
                        Ok((n, missing)) if missing.is_empty() => format!("Упаковано со звуками ({n}): {}", out.display()),
                        Ok((n, missing)) => format!("Упаковано ({n} звуков), не найдены: {}", missing.join(", ")),
                        Err(e) => format!("Не удалось упаковать: {e}"),
                    };
                }
            }
            _ => {}
        }

        if create && self.m_save_pending_project(ctx) {
            self.new_project();
            if self.m_save_project_to_list(ctx) { self.m_open_studio(SEC_PLAYLIST); }
        }
        let Some(card) = picked else { return };
        if !self.m_save_pending_project(ctx) { return; }
        let ready = match &card.pick {
            Pick::Project(path) => self.m_open_project_file(ctx, path.clone(), false),
            Pick::Backup(path) => self.m_open_project_file(ctx, path.clone(), true),
            Pick::Template(index) => { self.load_template(*index); self.m_save_project_to_list(ctx) }
        };
        if ready { self.m_open_studio(SEC_PLAYLIST); }
    }
}

// ── folders ──

enum FolderAct { Select(Option<usize>), Add(Option<usize>), Rename(usize, String), Delete(usize), Drop(PathBuf, Option<usize>) }

const FOLDER_SELECTED: &str = "album_home_folder";

fn folder_open(ctx: &egui::Context, index: usize) -> bool { ctx.data(|d| d.get_temp::<bool>(egui::Id::new(("album_folder_open", index)))).unwrap_or(false) }

fn visible_folders(marks: &Marks, ctx: &egui::Context, parent: Option<usize>, depth: usize, out: &mut Vec<(usize, usize)>) {
    for index in marks.children(parent) {
        out.push((index, depth));
        if folder_open(ctx, index) && depth < 8 { visible_folders(marks, ctx, Some(index), depth + 1, out); }
    }
}

/// A triangle: points right when closed, down when open.
fn chevron(p: &egui::Painter, c: Pos2, open: bool, color: Color32) {
    let points = if open { vec![c + vec2(-4.0, -2.0), c + vec2(4.0, -2.0), c + vec2(0.0, 3.0)] } else { vec![c + vec2(-2.0, -4.0), c + vec2(3.0, 0.0), c + vec2(-2.0, 4.0)] };
    p.add(Shape::convex_polygon(points, color, Stroke::NONE));
}

fn draw_folder(p: &egui::Painter, c: Pos2, color: Color32) {
    let body = Rect::from_center_size(c + vec2(0.0, 1.0), vec2(16.0, 11.0));
    p.rect_filled(Rect::from_min_size(body.min - vec2(0.0, 2.5), vec2(7.0, 4.0)), rr(1.5), color);
    p.rect_filled(body, rr(2.5), color);
}

/// The folders on the left of the gallery: drop a project on one, press it to see what is inside, right-click for more.
#[allow(dead_code)]
fn folder_panel(ctx: &egui::Context, selected: Option<usize>) -> Vec<FolderAct> {
    let snapshot = marks().lock().map(|marks| marks.clone()).unwrap_or_default();
    let mut acts = Vec::new();
    let rename_id = egui::Id::new("album_folder_rename");
    egui::SidePanel::left("album_home_folders").exact_width(252.0).resizable(false).show_separator_line(false)
        .frame(Frame::none().fill(bar_fill()).inner_margin(Margin { left: 12.0, right: 8.0, top: 14.0, bottom: 8.0 })).show(ctx, |ui| {
            mobile_visuals(ui);
            ui.horizontal(|ui| {
                let (mark, _) = ui.allocate_exact_size(vec2(4.0, 16.0), Sense::hover());
                ui.painter().rect_filled(mark, 2.0, p_accent());
                ui.label(RichText::new("Папки").size(fs(15.0)).strong().color(ink()));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.add(egui::Button::new("+  Папка")).on_hover_text("Новая папка. Правая кнопка на папке: подпапка, имя, удалить").clicked() {
                        acts.push(FolderAct::Add(selected));
                    }
                });
            });
            ui.add_space(8.0);
            let width = ui.available_width();
            let drag = egui::DragAndDrop::has_payload_of_type::<ProjectDrag>(ui.ctx());
            let mut row = |ui: &mut Ui, index: Option<usize>, depth: usize, label: &str, count: usize, has_children: bool| {
                let (rect, resp) = ui.allocate_exact_size(vec2(width, 34.0), Sense::click());
                let on = selected == index;
                let over = resp.dnd_hover_payload::<ProjectDrag>().is_some();
                let hover = ui.ctx().animate_bool_with_time(resp.id.with("hover"), resp.hovered() || over, 0.10);
                let p = ui.painter();
                p.rect_filled(rect, rr(8.0), tint(if on { tint(bar_fill(), p_accent(), 0.22) } else { bar_fill() }, selected_fill(), hover * 0.6));
                if over { p.rect_stroke(rect, rr(8.0), Stroke::new(1.6, p_accent())); }
                else if drag && index.is_some() { p.rect_stroke(rect, rr(8.0), Stroke::new(1.0, p_accent().gamma_multiply(0.35))); }
                let left = rect.left() + 8.0 + depth as f32 * 14.0;
                if has_children { chevron(p, pos2(left + 4.0, rect.center().y), index.is_some_and(|i| folder_open(ui.ctx(), i)), muted()); }
                let color = if on { p_accent() } else { index.map_or(muted(), |i| tint(muted(), lane_col(i), 0.7)) };
                match index { Some(_) => draw_folder(p, pos2(left + 20.0, rect.center().y), color), None => icon(p, Icon::Layout, pos2(left + 20.0, rect.center().y), color) }
                let text = Rect::from_min_max(pos2(left + 36.0, rect.top()), pos2(rect.right() - 34.0, rect.bottom()));
                let renaming = index.and_then(|i| ui.data(|d| d.get_temp::<(usize, String)>(rename_id)).filter(|(at, _)| *at == i));
                if let (Some(i), Some((_, mut name))) = (index, renaming) {
                    let edit = ui.put(text.shrink2(vec2(0.0, 3.0)), egui::TextEdit::singleline(&mut name).margin(Margin::symmetric(6.0, 3.0)));
                    // the focus goes to the field once; pressing anywhere else (or Enter) keeps the name, Esc drops it
                    let focus_id = egui::Id::new(("album_folder_rename_focus", i));
                    if !ui.data(|d| d.get_temp::<bool>(focus_id)).unwrap_or(false) {
                        edit.request_focus();
                        ui.data_mut(|d| d.insert_temp(focus_id, true));
                    }
                    if edit.lost_focus() {
                        if !ui.input(|input| input.key_pressed(egui::Key::Escape)) { acts.push(FolderAct::Rename(i, name.clone())); }
                        ui.data_mut(|d| { d.remove::<(usize, String)>(rename_id); d.remove::<bool>(focus_id); });
                    } else {
                        ui.data_mut(|d| d.insert_temp(rename_id, (i, name)));
                    }
                } else {
                    fit_label(&ui.painter().clone(), text, rect.center().y, label, if on { ink() } else { ink().gamma_multiply(0.9) }, fs(13.0));
                    if index.is_some() { ui.painter().text(pos2(rect.right() - 10.0, rect.center().y), Align2::RIGHT_CENTER, count.to_string(), FontId::proportional(fs(11.0)), muted()); }
                }
                if let Some(dropped) = resp.dnd_release_payload::<ProjectDrag>() { acts.push(FolderAct::Drop(dropped.0.clone(), index)); }
                if resp.clicked() {
                    let chevron_hit = has_children && resp.interact_pointer_pos().is_some_and(|point| point.x < left + 14.0);
                    if let Some(i) = index {
                        let open = folder_open(ui.ctx(), i);
                        // pressing a folder opens it; pressing the opened one folds it back
                        ui.data_mut(|d| d.insert_temp(egui::Id::new(("album_folder_open", i)), if chevron_hit || on { !open } else { true }));
                    }
                    if !chevron_hit { acts.push(FolderAct::Select(index)); }
                }
                if let Some(i) = index {
                    if resp.double_clicked() { ui.data_mut(|d| d.insert_temp(rename_id, (i, label.to_owned()))); }
                    resp.context_menu(|ui| {
                        if ui.button("Новая подпапка").clicked() {
                            ui.data_mut(|d| d.insert_temp(egui::Id::new(("album_folder_open", i)), true));
                            acts.push(FolderAct::Add(Some(i)));
                            ui.close_menu();
                        }
                        if ui.button("Переименовать").clicked() { ui.data_mut(|d| d.insert_temp(rename_id, (i, label.to_owned()))); ui.close_menu(); }
                        if ui.button("Удалить папку").on_hover_text("Проекты вернутся в галерею").clicked() { acts.push(FolderAct::Delete(i)); ui.close_menu(); }
                    });
                }
            };
            egui::ScrollArea::vertical().id_salt("album_folder_list").auto_shrink([false, false]).show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 3.0;
                row(ui, None, 0, "Все проекты", 0, false);
                let mut list = Vec::new();
                visible_folders(&snapshot, ui.ctx(), None, 0, &mut list);
                if snapshot.folders.is_empty() {
                    ui.add_space(10.0);
                    ui.label(RichText::new("Папок пока нет. Нажми «+ Папка», потом перетащи на неё проект с карточки").size(fs(12.0)).color(muted()));
                }
                for (index, depth) in list {
                    let folder = &snapshot.folders[index];
                    row(ui, Some(index), depth, &folder.name, snapshot.folder_projects(index).len(), !snapshot.children(Some(index)).is_empty());
                    // the opened folder lists its projects right under it
                    if folder_open(ui.ctx(), index) {
                        let inset = 22.0 + depth as f32 * 14.0;
                        let items = snapshot.folders[index].projects.clone();
                        if items.is_empty() {
                            ui.horizontal(|ui| {
                                ui.add_space(inset + 6.0);
                                ui.label(RichText::new("Пусто. Перетащи сюда проект").size(fs(11.0)).color(muted()));
                            });
                        }
                        for path in items {
                            let name = path.file_stem().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                            let (rect, _) = ui.allocate_exact_size(vec2(width - inset - 4.0, 24.0), Sense::hover());
                            let rect = rect.translate(vec2(inset, 0.0));
                            let p = ui.painter_at(rect.intersect(ui.clip_rect()));
                            p.circle_filled(pos2(rect.left() + 6.0, rect.center().y), 3.0, lane_col(index));
                            fit_label(&p, Rect::from_min_max(pos2(rect.left() + 16.0, rect.top()), rect.max), rect.center().y, &name, ink(), fs(12.0));
                        }
                        ui.add_space(4.0);
                    }
                }
            });
        });
    acts
}

/// A little bento of the projects in a folder: one big tile and up to two small ones.
fn folder_bento(ui: &mut Ui, area: Rect, items: &[PathBuf], folder: usize) {
    let p = ui.painter_at(area);
    if items.is_empty() {
        p.rect_stroke(area, rr(8.0), Stroke::new(1.0, surface_edge()));
        p.text(area.center(), Align2::CENTER_CENTER, "Перетащи сюда проект", FontId::proportional(fs(11.0)), muted());
        return;
    }
    let gap = 4.0;
    let big = if items.len() == 1 { area } else { Rect::from_min_max(area.min, pos2(area.left() + area.width() * 0.56, area.bottom())) };
    let mut tiles = vec![big];
    if items.len() >= 2 {
        let right = Rect::from_min_max(pos2(big.right() + gap, area.top()), area.max);
        if items.len() == 2 { tiles.push(right); } else {
            let half = (right.height() - gap) / 2.0;
            tiles.push(Rect::from_min_size(right.min, vec2(right.width(), half)));
            tiles.push(Rect::from_min_size(right.min + vec2(0.0, half + gap), vec2(right.width(), half)));
        }
    }
    for (at, (tile, path)) in tiles.iter().zip(items).enumerate() {
        p.rect_filled(*tile, rr(7.0), tint(card_fill(), lane_col(folder + at * 2), 0.5));
        let name = path.file_stem().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
        if tile.width() > 50.0 { fit_label(&p, tile.shrink2(vec2(6.0, 0.0)), tile.center().y, &name, ink(), fs(11.0)); }
    }
    if items.len() > 3 {
        p.text(area.right_bottom() - vec2(5.0, 4.0), Align2::RIGHT_BOTTOM, format!("+{}", items.len() - 3), FontId::proportional(fs(10.0)), ink());
    }
}

/// What was pressed on a card.
enum Act { Open, Pin, Like, Listen, Album(Option<usize>), Pack }

enum AlbumEdit { Rename(String), Delete }

/// The accordion bar of an album: a click opens it, the pencil renames it. Returns whether it is open and what to change.
fn album_header(ui: &mut Ui, width: f32, index: usize, name: &str, count: usize, removable: bool) -> (bool, Option<(usize, AlbumEdit)>) {
    let id = egui::Id::new(("album_home_album", index));
    let name_id = id.with("name");
    let mut open = ui.data(|d| d.get_temp::<bool>(id)).unwrap_or(false);
    let mut typed = ui.data(|d| d.get_temp::<String>(name_id));
    let mut edit = None;
    let (rect, hit) = ui.allocate_exact_size(vec2(width, 46.0), Sense::click());
    let p = ui.painter().clone();
    p.rect_filled(rect, rr(11.0), if hit.hovered() { selected_fill() } else { card_fill() });
    p.rect_filled(Rect::from_min_size(rect.min, vec2(5.0, rect.height())), rr(3.0), lane_col(index));
    let c = pos2(rect.left() + 24.0, rect.center().y);
    let corners = if open { [vec2(-6.0, -3.0), vec2(6.0, -3.0), vec2(0.0, 5.0)] } else { [vec2(-3.0, -6.0), vec2(5.0, 0.0), vec2(-3.0, 6.0)] };
    p.add(Shape::convex_polygon(corners.iter().map(|&d| c + d).collect(), ink(), Stroke::NONE));
    if hit.clicked() && typed.is_none() { open = !open; }

    let mut right = rect.right() - 8.0;
    if removable {
        let r = Rect::from_min_size(pos2(right - 32.0, rect.top() + 7.0), vec2(32.0, 32.0));
        let (button, p) = card_button(ui, id.with("delete"), r, "Удалить альбом. Треки вернутся в недавние");
        p.text(r.center(), Align2::CENTER_CENTER, "×", FontId::proportional(fs(16.0)), muted());
        if button.clicked() { edit = Some((index, AlbumEdit::Delete)); open = false; typed = None; }
        right -= 40.0;
    }
    let r = Rect::from_min_size(pos2(right - 32.0, rect.top() + 7.0), vec2(32.0, 32.0));
    let (button, painter) = card_button(ui, id.with("rename"), r, "Переименовать");
    icon(&painter, Icon::Pencil, r.center(), muted());

    let text_left = rect.left() + 42.0;
    if let Some(mut text) = typed.take() {
        let field = Rect::from_min_size(pos2(text_left, rect.top() + 8.0), vec2(280.0, 30.0));
        let response = ui.put(field, egui::TextEdit::singleline(&mut text).id(id.with("field")).char_limit(60).margin(Margin::symmetric(8.0, 5.0)));
        // Enter, Escape, the pencil or a click elsewhere finishes the name
        if response.lost_focus() || button.clicked() {
            let text = text.trim().replace(['\t', '\n', '\r'], " ");
            if !text.is_empty() { edit = Some((index, AlbumEdit::Rename(text))); }
        } else {
            response.request_focus();
            typed = Some(text);
        }
    } else {
        let shown = p.text(pos2(text_left, rect.center().y), Align2::LEFT_CENTER, name, FontId::proportional(fs(15.0)), ink());
        p.text(pos2(shown.right() + 12.0, rect.center().y), Align2::LEFT_CENTER, format!("треков: {count}"), FontId::proportional(fs(12.0)), muted());
        if button.clicked() { typed = Some(name.to_owned()); }
    }
    ui.data_mut(|d| {
        d.insert_temp(id, open);
        match typed {
            Some(text) => d.insert_temp(name_id, text),
            None => d.remove::<String>(name_id),
        }
    });
    (open, edit)
}

/// A record: the button that sends a track to an album.
fn draw_disc(p: &egui::Painter, c: Pos2, color: Color32) {
    p.circle_stroke(c, 8.0, Stroke::new(2.0_f32, color));
    p.circle_filled(c, 2.5, color);
}

/// Where each card goes: every one takes the first free place from the top. Returns the places and the rows used.
fn bento(spans: &[(usize, usize)], columns: usize) -> (Vec<(usize, usize)>, usize) {
    let mut taken: Vec<Vec<bool>> = Vec::new();
    let mut places = Vec::with_capacity(spans.len());
    let mut first_free_row = 0;
    for &(wide, tall) in spans {
        let wide = wide.min(columns);
        let mut row = first_free_row;
        let column = loop {
            while taken.len() < row + tall { taken.push(vec![false; columns]); }
            let free = (0..=columns - wide).find(|&column| (row..row + tall).all(|y| (column..column + wide).all(|x| !taken[y][x])));
            match free { Some(column) => break column, None => row += 1 }
        };
        for line in &mut taken[row..row + tall] { line[column..column + wide].fill(true); }
        places.push((column, row));
        while taken.get(first_free_row).is_some_and(|line| line.iter().all(|&cell| cell)) { first_free_row += 1; }
    }
    (places, taken.len())
}

fn card_button(ui: &mut Ui, id: egui::Id, rect: Rect, hint: &str) -> (Response, egui::Painter) {
    let hit = ui.interact(rect, id, Sense::click()).on_hover_text(hint);
    let p = ui.painter().clone();
    p.rect_filled(rect, rr(8.0), if hit.hovered() { selected_fill() } else { card_fill() });
    (hit, p)
}

fn draw_heart(p: &egui::Painter, c: Pos2, color: Color32) {
    for x in [-3.6, 3.6] { p.circle_filled(c + vec2(x, -2.2), 4.2, color); }
    p.add(Shape::convex_polygon(vec![c + vec2(-7.4, -0.4), c + vec2(7.4, -0.4), c + vec2(0.0, 7.6)], color, Stroke::NONE));
}

fn draw_pin(p: &egui::Painter, c: Pos2, color: Color32) {
    p.rect_filled(Rect::from_center_size(c + vec2(0.0, -4.0), vec2(8.0, 9.0)), 1.5, color);
    p.rect_filled(Rect::from_center_size(c + vec2(0.0, 1.5), vec2(14.0, 3.0)), 1.0, color);
    p.line_segment([c + vec2(0.0, 2.0), c + vec2(0.0, 9.0)], Stroke::new(2.0_f32, color));
}

fn clock(seconds: f32) -> String {
    let seconds = seconds.max(0.0) as u32;
    format!("{}:{:02}", seconds / 60, seconds % 60)
}

fn project_card(ui: &mut Ui, rect: Rect, card: &Card) -> Option<Act> {
    let id = ui.id().with(("card", &card.name, card.accent));
    let hit = ui.interact(rect, id, Sense::click_and_drag());
    if let Pick::Project(path) = &card.pick { hit.dnd_set_drag_payload(ProjectDrag(path.clone())); }
    let mut act = None;
    let project = matches!(card.pick, Pick::Project(_));
    let listen = !matches!(card.pick, Pick::Template(_));
    let hover = ui.ctx().animate_bool_with_time(hit.id.with("hover"), hit.hovered(), 0.10);
    let p = ui.painter_at(rect.expand(1.0));
    p.rect_filled(rect, rr(11.0), tint(card_fill(), selected_fill(), hover * 0.6));
    let picture = Rect::from_min_max(rect.min + vec2(6.0, 6.0), pos2(rect.right() - 6.0, rect.bottom() - if listen { 94.0 } else { 50.0 }));
    p.rect_filled(picture, rr(8.0), theme::ROLL_BLACK());
    let file = match &card.pick { Pick::Project(path) | Pick::Backup(path) => Some(path), Pick::Template(_) => None };
    let ready = file.and_then(|path| thumbs().lock().ok().and_then(|state| state.ready.get(path).map(|entry| entry.1.clone())));
    let mut info = String::new();
    match &ready {
        Some(Some(thumb)) if thumb.rows > 0 => {
            // few tracks keep a normal height instead of filling the picture
            let mut area = picture.shrink(7.0);
            area.min.y += 36.0;
            let step = area.height() / f32::from(thumb.rows.max(5));
            for &(row, start, end) in &thumb.clips {
                let top = area.top() + f32::from(row) * step;
                let left = area.left() + start * area.width();
                let right = (area.left() + end * area.width() - 1.0).max(left + 1.0);
                p.rect_filled(Rect::from_min_max(pos2(left, top), pos2(right, top + (step - 2.0).max(1.0))), 1.5, tint(p_bg(), lane_col(usize::from(row)), 0.85));
            }
            info = format!("{:.0} BPM · {} такт. · ", thumb.bpm, thumb.bars);
        }
        Some(Some(thumb)) => {
            p.text(picture.center(), Align2::CENTER_CENTER, "Пусто", FontId::proportional(fs(12.0)), muted());
            info = format!("{:.0} BPM · ", thumb.bpm);
        }
        Some(None) => { p.text(picture.center(), Align2::CENTER_CENTER, "Нет картинки", FontId::proportional(fs(12.0)), muted()); }
        None if file.is_none() => {
            p.rect_filled(picture, rr(8.0), tint(card_fill(), lane_col(card.accent), 0.30));
            icon(&p, Icon::Layout, picture.center(), ink());
        }
        None => {}
    }
    if hover > 0.0 { p.rect_stroke(rect, rr(11.0), Stroke::new(1.5, p_accent().gamma_multiply(hover))); }
    // a synced project carries a small cloud in the corner of its picture: done, busy or failed
    #[cfg(not(any(target_os = "android", target_arch = "wasm32")))]
    if let Some(mark) = file.and_then(|path| crate::cloud::mark(path)) {
        let c = pos2(picture.left() + 58.0, picture.top() + 23.0);
        let color = match mark { crate::cloud::Mark::Synced => p_accent(), crate::cloud::Mark::Busy => muted(), crate::cloud::Mark::Failed => RED };
        for (dx, dy, r) in [(-5.0, 1.5, 4.5), (0.0, -1.5, 6.0), (5.5, 1.5, 4.5)] { p.circle_filled(c + vec2(dx, dy), r, color); }
        p.rect_filled(Rect::from_min_max(c + vec2(-9.5, 1.5), c + vec2(10.0, 6.0)), 2.0, color);
        let _ = ui.interact(Rect::from_center_size(c, vec2(22.0, 16.0)), egui::Id::new(("cloud_mark", &card.name, card.accent)), Sense::hover())
            .on_hover_text(match mark { crate::cloud::Mark::Synced => "На Google Диске", crate::cloud::Mark::Busy => "Синхронизирую…", crate::cloud::Mark::Failed => "Не синхронизировалось: см. меню аккаунта" });
    }
    let text = Rect::from_min_max(pos2(rect.left() + 12.0, rect.bottom() - 50.0), pos2(rect.right() - 10.0, rect.bottom()));
    fit_label(&p, text, text.top() + 16.0, &card.name, ink(), fs(14.0));
    info.push_str(&card.time.map_or_else(|| "Шаблон".to_owned(), ago));
    fit_label(&p, text, text.top() + 35.0, &info, muted(), fs(12.0));
    if project {
        hit.clone().context_menu(|ui| {
            if ui.button("Упаковать со звуками…").on_hover_text("Один файл .wpack: проект и все его звуки. Откроется на любом ПК").clicked() {
                act = Some(Act::Pack);
                ui.close_menu();
            }
        });
    }
    let clicked = hit.on_hover_text(&card.name).clicked();
    if let Some(path) = file {
        let size = vec2(34.0, 34.0);
        let edit = Rect::from_min_size(picture.min + vec2(6.0, 6.0), size);
        let (button, p) = card_button(ui, id.with("edit"), edit, "Редактировать");
        icon(&p, Icon::Pencil, edit.center(), p_accent());
        if button.clicked() { act = Some(Act::Open); }
        if project {
            let (pinned, liked) = marks().lock().map_or((false, false), |marks| (marks.pins.contains(path), marks.likes.contains(path)));
            let pin = Rect::from_min_size(pos2(picture.right() - 40.0, picture.top() + 6.0), size);
            let (button, p) = card_button(ui, id.with("pin"), pin, if pinned { "Открепить" } else { "Закрепить" });
            draw_pin(&p, pin.center(), if pinned { theme::lane_col(1) } else { muted() });
            if button.clicked() { act = Some(Act::Pin); }
            let like = pin.translate(vec2(-40.0, 0.0));
            let (button, p) = card_button(ui, id.with("like"), like, if liked { "Убрать из избранного" } else { "В избранное" });
            draw_heart(&p, like.center(), if liked { theme::lane_col(0) } else { muted() });
            if button.clicked() { act = Some(Act::Like); }
            let disc = like.translate(vec2(-40.0, 0.0));
            let (albums, inside) = marks().lock().map_or((Vec::new(), None), |marks|
                (marks.albums.iter().map(|album| album.name.clone()).collect(), marks.album_of(path)));
            let (button, p) = card_button(ui, id.with("album"), disc, "В альбом");
            draw_disc(&p, disc.center(), if inside.is_some() { p_accent() } else { muted() });
            let menu = id.with("album_menu");
            if button.clicked() { ui.memory_mut(|memory| memory.toggle_popup(menu)); }
            egui::popup::popup_below_widget(ui, menu, &button, egui::PopupCloseBehavior::CloseOnClick, |ui| {
                ui.set_min_width(200.0);
                for (index, name) in albums.iter().enumerate() {
                    let here = inside == Some(index);
                    let label = if here { format!("Убрать из «{name}»") } else { format!("В «{name}»") };
                    if ui.selectable_label(here, label).clicked() { act = Some(Act::Album(Some(index))); }
                }
                ui.separator();
                if ui.selectable_label(false, "+ Новый альбом").clicked() { act = Some(Act::Album(None)); }
            });
        }
        // the player row
        let (playing, loading, seconds, progress) = player().lock().map_or((false, false, 0.0, 0.0), |player| {
            let this = player.path.as_ref() == Some(path);
            (this, this && player.sent.is_none(), if this { player.seconds } else { 0.0 }, if this { player.progress } else { 0.0 })
        });
        let total = if seconds > 0.0 { seconds } else {
            ready.as_ref().and_then(|thumb| thumb.as_ref()).map_or(0.0, |thumb| thumb.bars as f32 * 240.0 / thumb.bpm.max(20.0))
        };
        let row = Rect::from_min_max(pos2(rect.left() + 8.0, picture.bottom() + 6.0), pos2(rect.right() - 10.0, picture.bottom() + 40.0));
        let play = Rect::from_min_size(row.min, size);
        let button = ui.interact(play, id.with("listen"), Sense::click()).on_hover_text(if playing { "Остановить" } else { "Слушать" });
        let p = ui.painter();
        p.circle_filled(play.center(), if button.hovered() { 17.0 } else { 16.0 }, p_accent());
        icon(p, if playing { Icon::Pause } else { Icon::Play }, play.center(), on_accent());
        if button.clicked() { act = Some(Act::Listen); }
        let label = if loading { "готовлю…".to_owned() } else { format!("{} / {}", clock(progress * total), clock(total)) };
        let shown = p.text(pos2(row.right(), play.center().y), Align2::RIGHT_CENTER, label, FontId::proportional(fs(11.0)), muted());
        let bar = Rect::from_min_max(pos2(play.right() + 10.0, play.center().y - 2.0), pos2((shown.left() - 10.0).max(play.right() + 11.0), play.center().y + 2.0));
        p.rect_filled(bar, 2.0, theme::INSET());
        p.rect_filled(Rect::from_min_size(bar.min, vec2(bar.width() * progress, bar.height())), 2.0, p_accent());
    }
    if clicked && act.is_none() { act = Some(Act::Open); }
    act
}


/// "Войти" left of "Новый проект": a Google account or a local one (only a name, kept on this computer).
/// Signed in, it shows the round picture and the name, with "Выйти" in its menu.
#[cfg(not(any(target_os = "android", target_arch = "wasm32")))]
fn account_button(ui: &mut Ui) -> bool {
    use crate::google_auth::{self as auth, Status};
    if let Some(p) = auth::profile() {
        // a pill: the round picture in a ring and the name; it opens the account sidebar on the left
        let name = if p.name.is_empty() { p.email.clone() } else { p.name.clone() };
        let font = FontId::proportional(fs(13.5));
        let text_w = ui.fonts(|f| f.layout_no_wrap(name.clone(), font.clone(), ink()).size().x).min(160.0);
        let size = vec2(6.0 + 28.0 + 8.0 + text_w + 14.0, 36.0);
        let (rect, response) = ui.allocate_exact_size(size, Sense::click());
        let hover = response.hovered();
        let painter = ui.painter().clone();
        painter.rect(rect, rect.height() / 2.0, if hover { ink().gamma_multiply(0.10) } else { ink().gamma_multiply(0.06) }, Stroke::new(1.0, ink().gamma_multiply(0.18)));
        let c = rect.left_center() + vec2(6.0 + 14.0, 0.0);
        let mut avatar = ui.new_child(egui::UiBuilder::new().max_rect(Rect::from_center_size(c, vec2(26.0, 26.0))));
        crate::ui::mobile::account_avatar(&mut avatar, &p, 26.0);
        painter.circle_stroke(c, 14.5, Stroke::new(1.5, p_accent()));
        let galley = ui.fonts(|f| f.layout_no_wrap(name.clone(), font.clone(), ink()));
        let clip = Rect::from_min_max(pos2(c.x + 22.0, rect.top()), pos2(rect.right() - 10.0, rect.bottom()));
        painter.with_clip_rect(clip).galley(pos2(clip.left(), rect.center().y - galley.size().y / 2.0), galley, ink());
        return response.on_hover_text("Аккаунт").clicked();
    }
    let name_id = egui::Id::new("album_local_account_name");
    let waiting = auth::status() == Status::Waiting;
    if waiting { ui.ctx().request_repaint_after(std::time::Duration::from_millis(300)); }
    ui.menu_button(if waiting { "Жду Google…" } else { "Войти ▾" }, |ui| {
        ui.set_min_width(240.0);
        let google = auth::configured();
        if ui.add_enabled(google && !waiting, egui::Button::new("Аккаунт Google")).on_disabled_hover_text(if google { "Уже жду ответа от Google" } else { "В этой сборке нет ключа Google" }).clicked() {
            auth::sign_in();
            ui.close_menu();
        }
        if let Status::Failed(e) = auth::status() {
            ui.label(RichText::new(format!("Не вышло: {e}")).size(fs(11.5)).color(RED));
        }
        ui.separator();
        ui.label(RichText::new("Локальная запись: только имя, без интернета").size(fs(12.0)).color(muted()));
        let mut name = ui.data(|d| d.get_temp::<String>(name_id)).unwrap_or_default();
        let field = ui.add(egui::TextEdit::singleline(&mut name).hint_text("Твоё имя").desired_width(220.0));
        let enter = field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
        ui.data_mut(|d| d.insert_temp(name_id, name.clone()));
        if (ui.add_enabled(!name.trim().is_empty(), egui::Button::new("Создать локальную запись")).clicked() || enter) && !name.trim().is_empty() {
            auth::sign_in_local(name.trim());
            ui.data_mut(|d| d.remove::<String>(name_id));
            ui.close_menu();
        }
    });
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn folders_hold_projects_and_survive_deleting_one() {
        let mut marks = Marks::default();
        let (a, b) = (marks.add_folder(None), marks.add_folder(None));
        let sub = marks.add_folder(Some(a));
        let (one, two) = (PathBuf::from("one.wd"), PathBuf::from("two.wd"));
        marks.move_to_folder(&one, Some(sub));
        marks.move_to_folder(&two, Some(b));
        assert_eq!(marks.folder_projects(a), vec![one.clone()]);
        marks.move_to_folder(&one, Some(b));
        assert!(marks.folder_projects(a).is_empty());
        let again = Marks::parse(&marks.text());
        assert_eq!(again.folders.len(), 3);
        assert_eq!(again.folders[sub].parent, Some(a));
        marks.delete_folder(a);
        assert_eq!(marks.folders.len(), 1);
        assert_eq!(marks.folders[0].projects.len(), 2);
        assert_eq!(marks.folder_of(&one), Some(0));
    }

    #[test]
    fn a_track_lies_in_one_album_and_survives_the_file() {
        let (a, b) = (Path::new("a.wd"), Path::new("b.wd"));
        let mut marks = Marks::parse("pin\ta.wd\n");
        assert_eq!(marks.albums.len(), 1);
        marks.send_to_album(a, Some(0));
        marks.send_to_album(b, None);
        marks.send_to_album(a, Some(1));
        assert_eq!((marks.album_of(a), marks.album_of(b)), (Some(1), Some(1)));
        let read = Marks::parse(&marks.text());
        assert_eq!(read.album_of(a), Some(1));
        assert_eq!(read.pins, vec![a.to_path_buf()]);
        marks.send_to_album(a, Some(1));
        assert_eq!(marks.album_of(a), None);
    }
}
