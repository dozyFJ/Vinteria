//! The "Plugins" window: the VST3 / VST2 / CLAP plugins found on the computer, the ones the song uses, their editors.
use super::{Format, Found, PluginRef};
use crate::arrangement::TrackKind;
use crate::piano_roll::Track;
use crate::project::Project;
use egui::{Color32, RichText};

const OPEN: &str = "plugin_rack_open";

/// show the window (from a button anywhere in the program)
pub fn open(ctx: &egui::Context) {
    ctx.data_mut(|d| d.insert_temp(egui::Id::new(OPEN), true));
}

pub fn is_open(ctx: &egui::Context) -> bool {
    ctx.data(|d| d.get_temp::<bool>(egui::Id::new(OPEN))).unwrap_or(false)
}

#[derive(Clone, Default)]
struct St {
    search: String,
    list: Option<Vec<FoundRow>>,
    /// open the editor as soon as this plugin runs
    pending_editor: Option<u64>,
    msg: String,
}

#[derive(Clone)]
struct FoundRow {
    path: std::path::PathBuf,
    format: Format,
    name: String,
}

impl From<Found> for FoundRow {
    fn from(f: Found) -> Self {
        FoundRow { path: f.path, format: f.format, name: f.name }
    }
}

fn fmt_color(f: Format) -> Color32 {
    match f {
        Format::Vst3 => Color32::from_rgb(90, 170, 255),
        Format::Vst2 => Color32::from_rgb(255, 170, 80),
        Format::Clap => Color32::from_rgb(120, 220, 140),
    }
}

/// Put a plugin on a MIDI track: the selected one, or a new track when the selected one is not MIDI.
/// Returns the lane.
pub fn put_on_track(project: &mut Project, sel_lane: usize, r: PluginRef) -> usize {
    let lane = match project.arrangement.tracks.get(sel_lane) {
        Some(t) if t.kind == TrackKind::Midi => sel_lane,
        _ => {
            project.arrangement.add_track(TrackKind::Midi);
            project.arrangement.tracks.len() - 1
        }
    };
    let t = &mut project.arrangement.tracks[lane];
    t.name = r.name.clone();
    // the keyboard and the piano roll send notes to tracks that have an instrument
    if t.instrument.is_none() {
        t.instrument = Some(Track::Synth);
    }
    t.blank = false;
    t.plugin = Some(r);
    lane
}

/// Every frame. `sel_lane` = the selected Playlist track. Returns a message for the status line.
pub fn show(ctx: &egui::Context, project: &mut Project, sel_lane: usize) -> Option<String> {
    let id = egui::Id::new("plugin_rack_state");
    let mut st = ctx.data(|d| d.get_temp::<St>(id)).unwrap_or_default();
    let mut status = None;
    // a freshly added plugin opens its editor once it runs
    if let Some(pid) = st.pending_editor {
        if super::running().iter().any(|i| i.id == pid) {
            st.pending_editor = None;
            if let Err(e) = super::open_editor(pid) {
                st.msg = e;
            }
        } else if super::failure(pid).is_some() {
            st.pending_editor = None;
        }
    }
    let mut open = is_open(ctx);
    if !open {
        ctx.data_mut(|d| d.insert_temp(id, st));
        return None;
    }
    egui::Window::new("Плагины VST3 / VST2 / CLAP")
        .id(egui::Id::new("plugin_rack_window"))
        .open(&mut open)
        .default_size([520.0, 560.0])
        .resizable(true)
        .collapsible(true)
        .show(ctx, |ui| {
            // ---- in the song
            ui.label(RichText::new("В ПРОЕКТЕ").small().strong());
            let mut remove_track: Option<usize> = None;
            let mut remove_master: Option<usize> = None;
            let mut to_master: Option<usize> = None;
            let mut any = false;
            let lanes = project.arrangement.tracks.len().min(crate::session::MAX_LANES);
            for lane in 0..lanes {
                let Some(r) = project.arrangement.tracks[lane].plugin.clone() else { continue };
                any = true;
                let track = project.arrangement.tracks[lane].name.clone();
                ui.horizontal(|ui| {
                    plugin_row(ui, &r, &format!("дорожка {}: {track}", lane + 1), &mut st);
                    if ui.small_button("✕").on_hover_text("Убрать плагин с дорожки").clicked() {
                        remove_track = Some(lane);
                    }
                    let mut on = r.on;
                    if ui.checkbox(&mut on, "").on_hover_text("Включён").changed() {
                        if let Some(p) = project.arrangement.tracks[lane].plugin.as_mut() {
                            p.on = on;
                        }
                    }
                });
                if !r.instrument && super::running().iter().any(|i| i.id == r.id) {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new("   Это эффект, а не инструмент:").small().color(Color32::from_rgb(255, 190, 90)));
                        if ui.small_button("перенести на мастер").clicked() {
                            to_master = Some(lane);
                        }
                    });
                }
            }
            for (k, r) in project.master_plugins.clone().iter().enumerate() {
                any = true;
                ui.horizontal(|ui| {
                    plugin_row(ui, r, "мастер", &mut st);
                    if ui.small_button("✕").on_hover_text("Убрать эффект с мастера").clicked() {
                        remove_master = Some(k);
                    }
                    let mut on = r.on;
                    if ui.checkbox(&mut on, "").on_hover_text("Включён").changed() {
                        project.master_plugins[k].on = on;
                    }
                });
            }
            if !any {
                ui.label(RichText::new("Пока ни одного. Выберите плагин ниже: инструмент встанет на выбранную MIDI-дорожку, эффект — на мастер.").small().weak());
            }
            if let Some(lane) = remove_track {
                if let Some(r) = project.arrangement.tracks[lane].plugin.take() {
                    super::close_editor(r.id);
                    st.msg = format!("«{}» убран с дорожки", r.name);
                }
            }
            if let Some(k) = remove_master {
                let r = project.master_plugins.remove(k);
                super::close_editor(r.id);
                st.msg = format!("«{}» убран с мастера", r.name);
            }
            if let Some(lane) = to_master {
                if let Some(r) = project.arrangement.tracks[lane].plugin.take() {
                    st.msg = format!("«{}» теперь на мастере", r.name);
                    project.master_plugins.push(r);
                }
            }
            ui.separator();
            // ---- on the computer
            ui.horizontal(|ui| {
                ui.label(RichText::new("НА КОМПЬЮТЕРЕ").small().strong());
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.small_button("Обновить").clicked() {
                        st.list = None;
                    }
                    #[cfg(windows)]
                    {
                        if ui.small_button("+ Папка").on_hover_text("Добавить папку, где лежат плагины").clicked() {
                            if let Some(d) = rfd::FileDialog::new().set_title("Папка с плагинами").pick_folder() {
                                super::add_user_place(&d);
                                st.list = None;
                            }
                        }
                        if ui.small_button("+ Файл").on_hover_text("Открыть файл плагина (.vst3, .dll, .clap)").clicked() {
                            if let Some(f) = rfd::FileDialog::new().set_title("Файл плагина").add_filter("Плагины", &["vst3", "dll", "clap"]).pick_file() {
                                super::add_user_place(&f);
                                st.list = None;
                            }
                        }
                    }
                });
            });
            ui.add(egui::TextEdit::singleline(&mut st.search).hint_text("Поиск...").desired_width(f32::INFINITY));
            let list = st.list.get_or_insert_with(|| super::scan().into_iter().map(FoundRow::from).collect()).clone();
            let target = match project.arrangement.tracks.get(sel_lane) {
                Some(t) if t.kind == TrackKind::Midi => format!("дорожку {} ({})", sel_lane + 1, t.name),
                _ => "новую MIDI-дорожку".to_string(),
            };
            ui.label(RichText::new(format!("Найдено: {}. Двойной щелчок — на {target}.", list.len())).small().weak());
            let q = st.search.trim().to_lowercase();
            let mut pick: Option<(FoundRow, bool)> = None;
            egui::ScrollArea::vertical().id_salt("plugin_rack_found").auto_shrink([false, false]).max_height(ui.available_height() - 40.0).show(ui, |ui| {
                if list.is_empty() {
                    ui.label(RichText::new("Плагинов не найдено. Установите плагин (VST3 обычно ставится в C:\\Program Files\\Common Files\\VST3) или добавьте его папку кнопкой «+ Папка».").small());
                }
                for f in list.iter().filter(|f| q.is_empty() || f.name.to_lowercase().contains(&q)) {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(f.format.label()).small().strong().color(fmt_color(f.format)));
                        let r = ui.add(egui::Label::new(&f.name).sense(egui::Sense::click())).on_hover_text(f.path.to_string_lossy());
                        if r.double_clicked() {
                            pick = Some((f.clone(), false));
                        }
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui.small_button("на мастер").on_hover_text("Эффект на весь микс").clicked() {
                                pick = Some((f.clone(), true));
                            }
                            if ui.small_button("на дорожку").on_hover_text(format!("Инструмент на {target}")).clicked() {
                                pick = Some((f.clone(), false));
                            }
                        });
                    });
                }
            });
            if let Some((f, master)) = pick {
                if let Some(r) = PluginRef::new(&f.path) {
                    st.pending_editor = Some(r.id);
                    if master {
                        st.msg = format!("«{}» добавлен на мастер", r.name);
                        project.master_plugins.push(r);
                    } else {
                        let name = r.name.clone();
                        let lane = put_on_track(project, sel_lane, r);
                        st.msg = format!("«{name}» на дорожке {}", lane + 1);
                    }
                    status = Some(st.msg.clone());
                }
            }
            if !st.msg.is_empty() {
                ui.separator();
                ui.label(RichText::new(&st.msg).small());
            }
            ui.label(RichText::new("Плагин работает внутри программы: если он упадёт, упадёт и программа (проект восстановится при запуске).").small().weak());
        });
    if !open {
        ctx.data_mut(|d| d.insert_temp(egui::Id::new(OPEN), false));
    }
    ctx.data_mut(|d| d.insert_temp(id, st));
    status
}

fn plugin_row(ui: &mut egui::Ui, r: &PluginRef, place: &str, st: &mut St) {
    ui.label(RichText::new(r.format.label()).small().strong().color(fmt_color(r.format)));
    let running = super::running().iter().any(|i| i.id == r.id);
    ui.label(RichText::new(&r.name).strong());
    ui.label(RichText::new(place).small().weak());
    if let Some(err) = super::failure(r.id) {
        ui.label(RichText::new("не загрузился").small().color(Color32::from_rgb(255, 110, 110))).on_hover_text(&err);
        if ui.small_button("ещё раз").clicked() {
            super::retry(r.id);
        }
        return;
    }
    if !running {
        ui.label(RichText::new(if r.on { "запуск…" } else { "выключен" }).small().weak());
        return;
    }
    let open = super::editor_open(r.id);
    if ui.small_button(if open { "Окно ✓" } else { "Окно" }).on_hover_text("Открыть окно плагина").clicked() {
        if let Err(e) = super::open_editor(r.id) {
            st.msg = e;
        }
    }
}
