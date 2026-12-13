//! "Прослушивание" in "Звук и MIDI": the correction of what is heard. The mix and its exports stay as they are.
use super::*;
use crate::audio_engine::monitor::{self, BAND_DB, BASS_DB, FREQUENCIES, PRESETS};

impl VinteriaApp {
    pub(super) fn album_listening(&mut self, ui: &mut Ui, wide: f32) {
        let before = self.listening.clone();
        let set = &mut self.listening;
        panel_title(ui, "Прослушивание");
        ui.label(RichText::new("Подстраивает звук под твои уши и наушники. В экспорт не попадает.").color(muted()));
        ui.horizontal(|ui| {
            let size = vec2((wide - 8.0) / 2.0, 32.0);
            for (on, label) in [(false, "Выкл"), (true, "Вкл")] {
                if ui.add_sized(size, state_button(label, set.on == on)).clicked() { set.on = on; }
            }
        });
        ui.add_enabled_ui(set.on, |ui| {
            let name = PRESETS.iter().find(|(_, eq, bass)| *eq == set.eq && *bass == set.bass).map_or("Свой", |preset| preset.0);
            egui::ComboBox::from_id_salt("album_listening_preset").width(wide).height(340.0).selected_text(name).show_ui(ui, |ui| {
                for (label, eq, bass) in PRESETS {
                    if ui.selectable_label(label == name, label).clicked() { set.eq = eq; set.bass = bass; }
                }
            });
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 4.0;
                let width = (wide - 36.0) / 10.0;
                for (i, value) in set.eq.iter_mut().enumerate() { eq_band(ui, width, FREQUENCIES[i], value); }
            });
            ui.label(RichText::new("Бас-буст, 80 Гц").color(muted()));
            ui.horizontal(|ui| {
                ui.spacing_mut().slider_width = (wide - 84.0).max(60.0);
                ui.add(egui::Slider::new(&mut set.bass, 0.0..=BASS_DB).step_by(0.5).show_value(false));
                ui.label(format!("+{:.1} дБ", set.bass));
            });
            ui.checkbox(&mut set.auto_level, "Автоуровень").on_hover_text("Держит запас под усиление полос, чтобы звук не хрипел и не становился громче");
            ui.label(RichText::new("Наушники").color(muted()));
            let mut remove = false;
            if let Some(profile) = &mut set.headphones {
                ui.horizontal(|ui| {
                    remove = ui.button("Убрать").clicked();
                    let bands = profile.bands.len();
                    ui.checkbox(&mut profile.on, RichText::new(&profile.name)).on_hover_text(format!("Коррекция наушников, фильтров: {bands}"));
                });
            } else {
                if ui.button("Загрузить профиль…").on_hover_text("Файл «ParametricEQ.txt» для твоей модели наушников, такие есть на autoeq.app").clicked() {
                    if let Some(path) = rfd::FileDialog::new().add_filter("Профиль AutoEQ", &["txt"]).set_title("Профиль наушников AutoEQ").pick_file() {
                        let name = path.file_stem().unwrap_or_default().to_string_lossy().trim_end_matches("ParametricEQ").trim().to_owned();
                        let name = if name.is_empty() { "Наушники".to_owned() } else { name };
                        // a profile is a few lines: anything big is another file
                        let text = std::fs::metadata(&path).ok().filter(|meta| meta.len() < 100_000)
                            .and_then(|_| std::fs::read(&path).ok()).map(|bytes| String::from_utf8_lossy(&bytes).into_owned());
                        match text.ok_or_else(|| "файл не читается".to_owned()).and_then(|text| monitor::Profile::parse(&name, &text)) {
                            Ok(profile) => { set.headphones = Some(profile); self.status = format!("Профиль наушников загружен: {name}"); }
                            Err(error) => self.status = format!("Профиль не загружен: {error}"),
                        }
                    }
                }
            }
            if remove { set.headphones = None; }
        });
        if self.listening != before { monitor::set(&self.listening); }
        if !ui.input(|input| input.pointer.any_down()) { monitor::save(&self.listening); }
    }
}

/// One band of the EQ: drag up or down, double click = 0.
fn eq_band(ui: &mut Ui, width: f32, hz: f32, value: &mut f32) {
    let (rect, hit) = ui.allocate_exact_size(vec2(width, 132.0), Sense::click_and_drag());
    let track = Rect::from_center_size(pos2(rect.center().x, rect.top() + 66.0), vec2(6.0, 92.0));
    if hit.double_clicked() {
        *value = 0.0;
    } else if hit.dragged() || hit.clicked() {
        if let Some(at) = hit.interact_pointer_pos() {
            let level = ((track.center().y - at.y) / (track.height() * 0.5)).clamp(-1.0, 1.0) * BAND_DB;
            *value = (level * 2.0).round() / 2.0;
        }
    }
    let (p, live) = (ui.painter(), ui.is_enabled());
    let dim = |color: Color32| if live { color } else { color.gamma_multiply(0.45) };
    let y = track.center().y - *value / BAND_DB * track.height() * 0.5;
    p.rect_filled(track, 3.0, dim(theme::INSET()));
    p.rect_filled(Rect::from_two_pos(pos2(track.left(), track.center().y), pos2(track.right(), y)), 3.0, dim(p_accent()));
    p.circle_filled(pos2(track.center().x, y), if hit.hovered() || hit.dragged() { 8.0 } else { 7.0 }, dim(ink()));
    let font = FontId::proportional(fs(10.0));
    p.text(pos2(rect.center().x, rect.top() + 7.0), Align2::CENTER_CENTER, if *value == 0.0 { "0".to_owned() } else { format!("{value:+.1}") }, font.clone(), dim(ink()));
    let name = if hz >= 1000.0 { format!("{:.0}к", hz / 1000.0) } else { format!("{hz:.0}") };
    p.text(pos2(rect.center().x, rect.bottom() - 7.0), Align2::CENTER_CENTER, name, font, dim(muted()));
}
