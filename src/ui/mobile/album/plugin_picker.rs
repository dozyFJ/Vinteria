//! "Плагины" in the header: a window like the plugin picker of FL Studio. Instruments and effects as a grid of tiles,
//! with search and categories; a click puts the plugin on a track.
use super::*;
use crate::fx::FxKind;

const OPEN: &str = "m_plugin_picker_open";

fn category_ru(kind: FxKind) -> &'static str {
    match kind.category() {
        "EQ / Filter" => "Эквалайзеры",
        "Dynamics" => "Динамика",
        "Space" => "Пространство",
        "Modulation" => "Модуляция",
        "Colour" => "Цвет",
        "Utility" => "Утилиты",
        _ => "Время и громкость",
    }
}

fn instrument_category(track: Track) -> &'static str {
    match track {
        Track::Synth | Track::Wavetable | Track::Analog => "Синты",
        Track::Bass808 => "Басы",
        Track::Drums => "Ударные",
        Track::Sampler => "Сэмплеры",
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Pick {
    Instrument(Track),
    Effect(FxKind),
}

impl VinteriaApp {
    /// The header button that opens the picker.
    pub(in crate::ui::mobile) fn album_plugin_button(&mut self, ui: &mut Ui) {
        let open = ui.data(|d| d.get_temp::<bool>(egui::Id::new(OPEN))) == Some(true);
        if ui.add(state_button("Плагины", open)).on_hover_text("Инструменты и эффекты: выбрать и добавить на дорожку").clicked() {
            ui.data_mut(|d| d.insert_temp(egui::Id::new(OPEN), !open));
        }
    }

    pub(in crate::ui::mobile) fn album_plugin_picker(&mut self, ctx: &egui::Context) {
        let open_id = egui::Id::new(OPEN);
        if ctx.data(|d| d.get_temp::<bool>(open_id)) != Some(true) { return; }
        let state_id = egui::Id::new("m_plugin_picker_state");
        let (mut query, mut filter, mut destination): (String, String, Option<usize>) =
            ctx.data(|d| d.get_temp(state_id)).unwrap_or_else(|| (String::new(), "Все".into(), None));
        let tracks = self.project.arrangement.tracks.len();
        if destination.is_some_and(|lane| lane >= tracks) { destination = None; }
        if destination.is_none() && self.arr.sel_lane < tracks { destination = Some(self.arr.sel_lane); }

        let mut chosen: Option<Pick> = None;
        let mut close = ctx.input(|i| i.key_pressed(egui::Key::Escape));
        let needle = query.to_lowercase();
        let mut cats: Vec<&'static str> = vec!["Синты", "Басы", "Ударные", "Сэмплеры"];
        for kind in crate::fx::ALL { let c = category_ru(kind); if !cats.contains(&c) { cats.push(c); } }

        egui::Window::new("Плагины").title_bar(false).collapsible(false).resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, vec2(0.0, 0.0)).fixed_size(vec2(780.0, 560.0))
            .frame(egui::Frame::window(&ctx.style()).inner_margin(egui::Margin::same(16.0)).rounding(14.0))
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new("Плагины").size(fs(20.0)).strong().color(ink()));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.add(state_button("Закрыть", false)).clicked() { close = true; }
                    });
                });
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    ui.add(egui::TextEdit::singleline(&mut query).hint_text("Поиск плагина").desired_width(300.0));
                    ui.label(RichText::new("Куда:").size(fs(12.0)).color(muted()));
                    let name = destination.map_or("Новая MIDI-дорожка".to_owned(), |lane| self.project.arrangement.tracks[lane].name.clone());
                    egui::ComboBox::from_id_salt("m_plugin_picker_track").selected_text(name).show_ui(ui, |ui| {
                        ui.selectable_value(&mut destination, None, "Новая MIDI-дорожка");
                        for (lane, track) in self.project.arrangement.tracks.iter().enumerate() {
                            ui.selectable_value(&mut destination, Some(lane), &track.name);
                        }
                    });
                });
                ui.add_space(8.0);
                ui.horizontal_wrapped(|ui| {
                    for name in ["Все", "Инструменты", "Эффекты"].into_iter().chain(cats.iter().copied()) {
                        if ui.add(state_button(name, filter == name)).clicked() { filter = name.into(); }
                    }
                });
                ui.add_space(6.0);
                if !self.arr.msg.is_empty() { ui.label(RichText::new(&self.arr.msg).color(RED)); }

                let mut items: Vec<(Pick, &'static str, &'static str)> = Vec::new();
                for track in Track::ALL { items.push((Pick::Instrument(track), track.name(), instrument_category(track))); }
                for kind in crate::fx::ALL { items.push((Pick::Effect(kind), kind.name(), category_ru(kind))); }
                items.retain(|(pick, name, cat)| {
                    let is_instrument = matches!(pick, Pick::Instrument(_));
                    (needle.is_empty() || name.to_lowercase().contains(&needle) || cat.to_lowercase().contains(&needle))
                        && match filter.as_str() {
                            "Все" => true,
                            "Инструменты" => is_instrument,
                            "Эффекты" => !is_instrument,
                            other => *cat == other,
                        }
                });
                let (tile_w, tile_h, gap) = (170.0, 84.0, 10.0);
                egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                    if items.is_empty() { ui.label(RichText::new("Ничего не найдено").color(muted())); }
                    let per_row = ((ui.available_width() + gap) / (tile_w + gap)).floor().max(1.0) as usize;
                    for (row, group) in items.chunks(per_row).enumerate() {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = gap;
                            for (index, (pick, name, cat)) in group.iter().enumerate() {
                                let (rect, response) = ui.allocate_exact_size(vec2(tile_w, tile_h), egui::Sense::click());
                                let color = lane_col(row * per_row + index);
                                let hot = response.hovered();
                                let p = ui.painter();
                                p.rect_filled(rect, 10.0, if hot { color.gamma_multiply(0.28) } else { color.gamma_multiply(0.14) });
                                p.rect_stroke(rect, 10.0, Stroke::new(if hot { 1.6 } else { 1.0 }, color.gamma_multiply(if hot { 1.0 } else { 0.5 })));
                                p.circle_filled(rect.left_top() + vec2(26.0, 28.0), 16.0, color);
                                p.text(rect.left_top() + vec2(26.0, 28.0), egui::Align2::CENTER_CENTER, initials(name), egui::FontId::proportional(fs(12.0)), on_accent());
                                p.text(rect.left_top() + vec2(50.0, 20.0), egui::Align2::LEFT_CENTER, name, egui::FontId::proportional(fs(13.0)), ink());
                                p.text(rect.left_top() + vec2(50.0, 40.0), egui::Align2::LEFT_CENTER, *cat, egui::FontId::proportional(fs(11.0)), muted());
                                let kind = if matches!(pick, Pick::Instrument(_)) { "Инструмент" } else { "Эффект" };
                                p.text(rect.left_bottom() + vec2(12.0, -12.0), egui::Align2::LEFT_CENTER, kind, egui::FontId::proportional(fs(10.5)), muted());
                                if response.clicked() { chosen = Some(*pick); }
                            }
                        });
                        ui.add_space(gap);
                    }
                });
            });

        ctx.data_mut(|d| d.insert_temp(state_id, (query, filter, destination)));
        if let Some(pick) = chosen {
            let (track, kind) = match pick { Pick::Instrument(t) => (Some(t), None), Pick::Effect(k) => (None, Some(k)) };
            // an effect needs a track that exists: the selected one when nothing else is chosen
            let lane = destination.or_else(|| kind.map(|_| self.arr.sel_lane).filter(|&lane| lane < tracks));
            if kind.is_some() && lane.is_none() {
                self.arr.msg = "Выбери дорожку для эффекта".into();
            } else {
                self.arr.msg.clear();
                let mut ui = egui::Ui::new(ctx.clone(), egui::LayerId::background(), egui::Id::new("m_plugin_picker_apply"), egui::UiBuilder::new().max_rect(ctx.screen_rect()));
                self.m_plugin_apply(&mut ui, lane, track, kind);
                if self.arr.msg.is_empty() { close = true; }
            }
        }
        if close { ctx.data_mut(|d| d.insert_temp(open_id, false)); }
    }
}
