//! "Сохранить проект": our own save window instead of the one of Windows. It opens as a modal in the middle of the window:
//! the name, the folder, the projects already in it, and Save.
use super::*;
use std::path::{Path, PathBuf};

/// What the save window holds while it is open.
pub(in crate::ui) struct SaveSheet {
    pub name: String,
    pub dir: PathBuf,
    /// the projects in the folder: file stem, newest first
    pub files: Vec<String>,
    pub focus: bool,
}

impl SaveSheet {
    pub(in crate::ui) fn new(name: &str, dir: PathBuf) -> Self {
        let mut sheet = SaveSheet { name: name.to_owned(), dir, files: Vec::new(), focus: true };
        sheet.rescan();
        sheet
    }

    fn rescan(&mut self) {
        let mut found: Vec<(std::time::SystemTime, String)> = std::fs::read_dir(&self.dir).into_iter().flatten().flatten()
            .filter_map(|entry| {
                let path = entry.path();
                let ext = path.extension()?.to_string_lossy().to_lowercase();
                if !crate::project::PROJECT_EXTS.contains(&ext.as_str()) { return None; }
                let when = entry.metadata().and_then(|m| m.modified()).unwrap_or(std::time::UNIX_EPOCH);
                Some((when, path.file_stem()?.to_string_lossy().to_string()))
            }).collect();
        found.sort_by(|a, b| b.0.cmp(&a.0));
        found.dedup_by(|a, b| a.1 == b.1);
        self.files = found.into_iter().map(|(_, name)| name).collect();
    }

    /// The name with what Windows does not allow in a file name taken out.
    fn clean_name(&self) -> String {
        self.name.chars().filter(|c| !matches!(c, '\\' | '/' | ':' | '*' | '?' | '"' | '<' | '>' | '|')).collect::<String>().trim().trim_end_matches('.').to_owned()
    }

    fn target(&self) -> Option<PathBuf> {
        let name = self.clean_name();
        (!name.is_empty()).then(|| self.dir.join(format!("{name}.w3d")))
    }
}

fn short_dir(dir: &Path) -> String {
    let full = dir.display().to_string();
    let parts: Vec<&str> = full.split(['\\', '/']).filter(|p| !p.is_empty()).collect();
    if parts.len() <= 3 { full } else { format!("…\\{}", parts[parts.len() - 2..].join("\\")) }
}

impl WinteriaApp {
    pub(in crate::ui) fn save_sheet_ui(&mut self, ctx: &egui::Context) {
        let open = self.save_sheet.is_some();
        let t = ctx.animate_bool_with_time(egui::Id::new("save_sheet_slide"), open, 0.14);
        if t <= 0.0 { return; }
        let Some(mut sheet) = self.save_sheet.take() else { ctx.request_repaint(); return; };
        let screen = ctx.screen_rect();
        let width = 440.0;
        let (mut save, mut close, mut pick) = (false, false, false);
        if ctx.input(|i| i.key_pressed(egui::Key::Escape)) { close = true; }
        // a modal in the middle of the window, as the notes: the rest is dimmed, a click on it closes the window
        let backdrop = egui::Area::new(egui::Id::new("save_sheet_backdrop")).order(egui::Order::Foreground)
            .fixed_pos(screen.min).show(ctx, |ui| {
                let (rect, response) = ui.allocate_exact_size(screen.size(), Sense::click());
                ui.painter().rect_filled(rect, 0.0, Color32::from_black_alpha((110.0 * t) as u8));
                response.clicked()
            }).inner;
        if backdrop { close = true; }
        ctx.move_to_top(egui::LayerId::new(egui::Order::Foreground, egui::Id::new("save_sheet_area")));
        egui::Area::new(egui::Id::new("save_sheet_area")).order(egui::Order::Foreground).movable(false)
            .anchor(Align2::CENTER_CENTER, vec2(0.0, 24.0 * (1.0 - t))).show(ctx, |ui| {
            ui.set_opacity(t);
            Frame::none().fill(surface_fill()).stroke(Stroke::new(1.0, Color32::from_white_alpha(28))).rounding(12.0)
                .inner_margin(Margin::same(16.0))
                .shadow(egui::epaint::Shadow { offset: vec2(0.0, 6.0), blur: 24.0, spread: 0.0, color: Color32::from_black_alpha(120) })
                .show(ui, |ui| {
                ui.set_width(width - 32.0);
                mobile_visuals(ui);
                // the same head as the sidebar sections: a colour mark and a 14 pt title
                ui.allocate_ui_with_layout(vec2(ui.available_width(), 30.0), egui::Layout::left_to_right(egui::Align::Center), |ui| {
                    let (mark, _) = ui.allocate_exact_size(vec2(4.0, 18.0), Sense::hover());
                    ui.painter().rect_filled(mark, 2.0, p_accent());
                    ui.label(RichText::new("Сохранить проект").size(fs(14.0)).strong().color(ink()));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.add(egui::Button::new(RichText::new("×").size(fs(16.0))).min_size(vec2(28.0, 28.0))).on_hover_text("Закрыть  ·  Esc").clicked() { close = true; }
                    });
                });
                ui.add_space(10.0);
                ui.label(RichText::new("Название").size(fs(11.0)).color(muted()));
                let edit = ui.add(egui::TextEdit::singleline(&mut sheet.name).desired_width(f32::INFINITY).hint_text("Название бита")
                    .font(FontId::proportional(fs(14.0))).margin(vec2(8.0, 6.0)));
                if sheet.focus { edit.request_focus(); sheet.focus = false; }
                if edit.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) { save = true; }
                ui.add_space(10.0);
                ui.label(RichText::new("Папка").size(fs(11.0)).color(muted()));
                ui.horizontal(|ui| {
                    ui.label(RichText::new(short_dir(&sheet.dir)).size(fs(12.0)).color(ink())).on_hover_text(sheet.dir.display().to_string());
                });
                ui.horizontal(|ui| {
                    if ui.button("Другая папка…").clicked() { pick = true; }
                    if sheet.dir != hub_dir() && ui.button("Мои проекты").clicked() {
                        sheet.dir = hub_dir();
                        sheet.rescan();
                    }
                });
                ui.add_space(10.0);
                let clean = sheet.clean_name();
                let exists = sheet.files.iter().any(|f| f.eq_ignore_ascii_case(&clean));
                ui.label(RichText::new(format!("В этой папке · {}", sheet.files.len())).size(fs(11.0)).color(muted()));
                ui.add_space(2.0);
                let list_h = (screen.height() - 420.0).clamp(80.0, 260.0);
                egui::ScrollArea::vertical().max_height(list_h).auto_shrink([false, true]).show(ui, |ui| {
                    if sheet.files.is_empty() {
                        ui.label(RichText::new("здесь пока нет проектов").size(fs(11.0)).color(muted()));
                    }
                    for file in sheet.files.clone() {
                        let chosen = file.eq_ignore_ascii_case(&clean);
                        let (row, hit) = ui.allocate_exact_size(vec2(ui.available_width(), 26.0), Sense::click());
                        let fill = if chosen { selected_fill() } else if hit.hovered() { surface_fill() } else { Color32::TRANSPARENT };
                        ui.painter().rect_filled(row, rr(5.0), fill);
                        fit_label(ui.painter(), row.shrink2(vec2(10.0, 0.0)), row.center().y, &file, if chosen { ink() } else { muted() }, fs(12.0));
                        if hit.clicked() { sheet.name = file.clone(); }
                        if hit.double_clicked() { save = true; }
                    }
                });
                ui.add_space(10.0);
                if exists {
                    ui.label(RichText::new("Такой проект уже есть: сохранение заменит его").size(fs(11.0)).color(AMBER));
                    ui.add_space(4.0);
                }
                ui.horizontal(|ui| {
                    let ready = !clean.is_empty();
                    let label = if exists { "Заменить" } else { "Сохранить" };
                    let button = egui::Button::new(RichText::new(label).size(fs(13.0)).color(if ready { theme::DARK_INK() } else { muted() }))
                        .fill(if ready { p_accent() } else { theme::INSET() }).min_size(vec2(130.0, 32.0));
                    if ui.add_enabled(ready, button).on_hover_text("Enter").clicked() { save = true; }
                    if ui.add(egui::Button::new(RichText::new("Отмена").size(fs(13.0))).min_size(vec2(90.0, 32.0))).clicked() { close = true; }
                });
            });
        });
        if pick {
            if let Some(dir) = rfd::FileDialog::new().set_title("Папка для проекта").set_directory(&sheet.dir).pick_folder() {
                sheet.dir = dir;
                sheet.rescan();
            }
        }
        if save {
            if let Some(path) = sheet.target() {
                self.save_to(path);
                return;
            }
        }
        if !close { self.save_sheet = Some(sheet); }
        ctx.request_repaint();
    }
}
