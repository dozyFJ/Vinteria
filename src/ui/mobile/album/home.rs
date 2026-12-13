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

enum Pick { Project(PathBuf), Backup(PathBuf), Template(usize) }

struct Card { name: String, time: Option<std::time::SystemTime>, pick: Pick, accent: usize }

impl VinteriaApp {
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
                        if ui.button("Открыть файл…").on_hover_text("Ctrl+O").clicked() {
                            let before = self.path.clone();
                            self.open_project();
                            if self.path.is_some() && self.path != before { self.m_open_studio(SEC_PLAYLIST); }
                        }
                        if ui.button("Звук и MIDI").clicked() { self.show_audio = true; }
                        let light = theme::ocean_light();
                        if ui.button(if light { "🌙" } else { "☀" }).on_hover_text(if light { "Тёмный океан" } else { "Светлый океан" }).clicked() {
                            theme::set_ocean_light(!light);
                            theme::apply_visuals(ctx);
                        }
                        // the project that is still open
                        if self.path.is_some() || !self.project.arrangement.clips.is_empty() {
                            let label = format!("← {}", self.project.name);
                            if ui.add(egui::Button::new(label).truncate()).on_hover_text("Вернуться в открытый проект").clicked() {
                                self.m_open_studio(SEC_PLAYLIST);
                            }
                        }
                    });
                });
            });
        ctx.data_mut(|d| d.insert_temp(search_id, search.clone()));

        let wanted = search.trim().to_lowercase();
        let name_of = |path: &Path| path.file_stem().map_or_else(|| "Проект".to_owned(), |name| name.to_string_lossy().into_owned());
        let mut cards: Vec<Card> = match self.m_sec {
            SEC_TEMPLATES => crate::templates::TEMPLATES.iter().enumerate().filter(|(_, template)| !template.0.starts_with("Empty"))
                .map(|(index, template)| Card { name: template.0.to_string(), time: None, pick: Pick::Template(index), accent: index }).collect(),
            SEC_BACKUPS => {
                let mut files: Vec<_> = std::fs::read_dir(backup_dir()).into_iter().flatten().flatten().filter_map(|entry| {
                    let path = entry.path();
                    let time = entry.metadata().ok()?.modified().ok()?;
                    (path.extension().and_then(|ext| ext.to_str()) == Some("wd")).then_some((path, time))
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
        if !wanted.is_empty() { cards.retain(|card| card.name.to_lowercase().contains(&wanted)); }
        let files: Vec<_> = cards.iter().filter_map(|card| match &card.pick {
            Pick::Project(path) | Pick::Backup(path) => card.time.map(|time| (path.clone(), time)),
            Pick::Template(_) => None,
        }).collect();
        request_thumbs(ctx, &files);

        let mut picked = None;
        egui::CentralPanel::default().frame(Frame::none().fill(p_bg()).inner_margin(Margin { left: 16.0, right: 8.0, top: 14.0, bottom: 0.0 })).show(ctx, |ui| {
            mobile_visuals(ui);
            if let Some(error) = ui.data(|d| d.get_temp::<String>(error_id)) {
                ui.colored_label(RED, lang::ru_message(&error));
            }
            if cards.is_empty() {
                ui.add_space(40.0);
                ui.vertical_centered(|ui| ui.label(RichText::new(if !wanted.is_empty() { "Ничего не найдено" }
                    else if self.m_sec == SEC_BACKUPS { "Резервных копий пока нет" } else { "Проектов пока нет. Нажми «Новый проект»" }).size(fs(16.0)).color(muted())));
                return;
            }
            const GAP: f32 = 14.0;
            let full = ui.available_width() - 16.0;
            let columns = ((full + GAP) / (250.0 + GAP)).floor().max(1.0) as usize;
            let width = ((full - GAP * (columns - 1) as f32) / columns as f32).floor();
            let height = (width * 0.46).round() + 56.0;
            ui.spacing_mut().item_spacing = vec2(GAP, GAP);
            egui::ScrollArea::vertical().id_salt(("album_home_grid", self.m_sec)).auto_shrink([false, false])
                .show_rows(ui, height, cards.len().div_ceil(columns), |ui, rows| {
                    for row in rows {
                        ui.horizontal(|ui| {
                            for card in cards.iter().skip(row * columns).take(columns) {
                                if project_card(ui, vec2(width, height), card).clicked() { picked = Some(card); }
                            }
                        });
                    }
                });
        });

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

fn project_card(ui: &mut Ui, size: egui::Vec2, card: &Card) -> Response {
    let (rect, hit) = ui.allocate_exact_size(size, Sense::click());
    let hover = ui.ctx().animate_bool_with_time(hit.id.with("hover"), hit.hovered(), 0.10);
    let p = ui.painter_at(rect.expand(1.0));
    p.rect_filled(rect, rr(11.0), tint(card_fill(), selected_fill(), hover * 0.6));
    let picture = Rect::from_min_max(rect.min + vec2(6.0, 6.0), pos2(rect.right() - 6.0, rect.bottom() - 50.0));
    p.rect_filled(picture, rr(8.0), theme::ROLL_BLACK());
    let file = match &card.pick { Pick::Project(path) | Pick::Backup(path) => Some(path), Pick::Template(_) => None };
    let ready = file.and_then(|path| thumbs().lock().ok().and_then(|state| state.ready.get(path).map(|entry| entry.1.clone())));
    let mut info = String::new();
    match &ready {
        Some(Some(thumb)) if thumb.rows > 0 => {
            // few tracks keep a normal height instead of filling the picture
            let area = picture.shrink(7.0);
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
    let text = Rect::from_min_max(pos2(rect.left() + 12.0, picture.bottom()), pos2(rect.right() - 10.0, rect.bottom()));
    fit_label(&p, text, picture.bottom() + 16.0, &card.name, ink(), fs(14.0));
    info.push_str(&card.time.map_or_else(|| "Шаблон".to_owned(), ago));
    fit_label(&p, text, picture.bottom() + 35.0, &info, muted(), fs(12.0));
    hit.on_hover_text(&card.name)
}
