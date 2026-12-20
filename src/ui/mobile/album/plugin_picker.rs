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
        Track::Synth | Track::Wavetable | Track::Analog | Track::Prism => "Синты",
        Track::Sakura => "Этника",
        Track::Bass808 => "Басы",
        Track::Drums => "Ударные",
        Track::Sampler => "Сэмплеры",
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Pick {
    Instrument(Track),
    Effect(FxKind),
    /// an outside VST3 plugin: index in `vst3::cached()`
    Vst(usize),
    /// a VST2 plugin found on disk (listed only): index in `vst2::cached()`
    Vst2(usize),
    /// a VST3 / VST2 plugin as the instrument of a MIDI track: index in `vst3::cached()`, then `vst2::cached()`
    PluginInst(usize),
}

/// file of `Pick::PluginInst(i)`
fn plugin_path(i: usize) -> Option<std::path::PathBuf> {
    let vst3 = crate::vst3::cached();
    match vst3.get(i) {
        Some((path, _)) => Some(path.clone()),
        None => crate::vst2::cached().get(i - vst3.len()).map(|found| found.path.clone()),
    }
}

impl WinteriaApp {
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
        let mut dragged: Option<Pick> = None;
        let mut close = false;
        // typing anywhere starts the search, like in FL
        ctx.input(|input| {
            for event in &input.events {
                match event {
                    egui::Event::Text(text) if !text.chars().any(char::is_control) => query.push_str(text),
                    egui::Event::Key { key: egui::Key::Backspace, pressed: true, .. } => { query.pop(); }
                    egui::Event::Key { key: egui::Key::Escape, pressed: true, .. } => {
                        if query.is_empty() { close = true; } else { query.clear(); }
                    }
                    _ => {}
                }
            }
        });
        let needle = query.to_lowercase();
        let mut cats: Vec<&'static str> = vec!["Синты", "Басы", "Ударные", "Сэмплеры"];
        for kind in crate::fx::ALL { let c = category_ru(kind); if !cats.contains(&c) { cats.push(c); } }
        if !crate::vst3::cached().is_empty() { cats.push("VST3"); }
        if !crate::vst2::cached().is_empty() { cats.push("VST2"); }

        let screen = ctx.screen_rect();
        egui::Area::new(egui::Id::new("m_plugin_picker_area")).order(egui::Order::Foreground).fixed_pos(screen.min).show(ctx, |ui| {
            let (_, blocker) = ui.allocate_exact_size(screen.size(), egui::Sense::click_and_drag());
            ui.painter().rect_filled(screen, 0.0, Color32::from_rgba_unmultiplied(8, 13, 22, 238));
            if blocker.clicked() { close = true; }
            let pad = 28.0;
            let inner = screen.shrink2(vec2(pad * 1.6, pad));
            let mut ui = ui.new_child(egui::UiBuilder::new().max_rect(inner).layout(egui::Layout::top_down(egui::Align::Min)));
            let ui = &mut ui;
            ui.horizontal(|ui| {
                let hint = if query.is_empty() { "Печатай, чтобы искать, или выбери категорию внизу".to_owned() } else { format!("Поиск: {query}") };
                ui.label(RichText::new(hint).size(fs(18.0)).strong().color(if query.is_empty() { muted() } else { ink() }));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.add(state_button("Закрыть", false)).clicked() { close = true; }
                    let name = destination.map_or("Новая MIDI-дорожка".to_owned(), |lane| self.project.arrangement.tracks[lane].name.clone());
                    egui::ComboBox::from_id_salt("m_plugin_picker_track").selected_text(name).show_ui(ui, |ui| {
                        ui.selectable_value(&mut destination, None, "Новая MIDI-дорожка");
                        for (lane, track) in self.project.arrangement.tracks.iter().enumerate() {
                            ui.selectable_value(&mut destination, Some(lane), &track.name);
                        }
                    });
                    ui.label(RichText::new("Куда:").size(fs(12.0)).color(muted()));
                });
            });
            if !self.arr.msg.is_empty() { ui.label(RichText::new(&self.arr.msg).color(RED)); }
            ui.add_space(10.0);

            let mut instruments: Vec<(Pick, &'static str, &'static str)> = Track::ALL.into_iter()
                .map(|track| (Pick::Instrument(track), track.name(), instrument_category(track))).collect();
            // VST instruments (Xpand, Serum...): any found plugin can be put on a MIDI track as its instrument
            let vst3_count = crate::vst3::cached().len();
            instruments.extend(crate::vst3::cached().iter().enumerate().map(|(i, (_, name))| (Pick::PluginInst(i), *name, "VST3")));
            instruments.extend(crate::vst2::cached().iter().enumerate().map(|(i, found)| (Pick::PluginInst(vst3_count + i), found.name.as_str(), "VST2")));
            let mut effects: Vec<(Pick, &'static str, &'static str)> = crate::fx::ALL.into_iter()
                .map(|kind| (Pick::Effect(kind), kind.name(), category_ru(kind))).collect();
            effects.extend(crate::vst3::cached().iter().enumerate().map(|(i, (_, name))| (Pick::Vst(i), *name, "VST3")));
            effects.extend(crate::vst2::cached().iter().enumerate().map(|(i, found)| (Pick::Vst2(i), found.name.as_str(), "VST2")));
            for list in [&mut instruments, &mut effects] {
                list.retain(|(_, name, cat)| (needle.is_empty() || name.to_lowercase().contains(&needle) || cat.to_lowercase().contains(&needle))
                    && (filter == "Все" || *cat == filter));
            }
            let (tile_w, tile_h, gap) = (176.0, 62.0, 8.0);
            let columns_h = (inner.height() - 120.0).max(200.0);
            let column_w = (ui.available_width() - 24.0) * 0.4;
            ui.horizontal_top(|ui| {
                for (title, list, wide) in [("Инструменты", &instruments, column_w), ("Эффекты", &effects, ui.available_width() - column_w - 24.0)] {
                    ui.allocate_ui_with_layout(vec2(wide, columns_h), egui::Layout::top_down(egui::Align::Min), |ui| {
                        ui.set_width(wide);
                        ui.label(RichText::new(format!("{title} · {}", list.len())).size(fs(13.0)).color(muted()));
                        ui.add_space(4.0);
                        egui::ScrollArea::vertical().id_salt(title).auto_shrink([false, false]).show(ui, |ui| {
                            if list.is_empty() { ui.label(RichText::new("Ничего нет").color(muted())); }
                            let per_row = ((wide + gap) / (tile_w + gap)).floor().max(1.0) as usize;
                            for (row, group) in list.chunks(per_row).enumerate() {
                                ui.horizontal(|ui| {
                                    ui.spacing_mut().item_spacing.x = gap;
                                    for (index, (pick, name, cat)) in group.iter().enumerate() {
                                        let (rect, response) = ui.allocate_exact_size(vec2(tile_w, tile_h), egui::Sense::click_and_drag());
                                        let color = lane_col(row * per_row + index + usize::from(matches!(pick, Pick::Effect(_) | Pick::Vst(_) | Pick::Vst2(_) | Pick::PluginInst(_))) * 3);
                                        let hot = response.hovered();
                                        let p = ui.painter();
                                        p.rect_filled(rect, 8.0, color.gamma_multiply(if hot { 0.30 } else { 0.14 }));
                                        p.rect_stroke(rect, 8.0, Stroke::new(if hot { 1.8 } else { 1.0 }, color.gamma_multiply(if hot { 1.0 } else { 0.45 })));
                                        let dot = rect.left_center() + vec2(26.0, 0.0);
                                        p.circle_filled(dot, 17.0, color);
                                        p.text(dot, egui::Align2::CENTER_CENTER, initials(name), egui::FontId::proportional(fs(12.0)), on_accent());
                                        p.text(rect.left_center() + vec2(52.0, -9.0), egui::Align2::LEFT_CENTER, name, egui::FontId::proportional(fs(13.0)), ink());
                                        p.text(rect.left_center() + vec2(52.0, 10.0), egui::Align2::LEFT_CENTER, *cat, egui::FontId::proportional(fs(11.0)), muted());
                                        if response.drag_started() { dragged = Some(*pick); }
                                        else if response.clicked() { chosen = Some(*pick); }
                                    }
                                });
                                ui.add_space(gap);
                            }
                        });
                    });
                    ui.add_space(24.0);
                }
            });
            ui.add_space(6.0);
            ui.vertical_centered(|ui| {
                ui.label(RichText::new("Нажми на плагин, чтобы добавить, или потяни его на дорожку").size(fs(12.0)).color(muted()));
            });
            ui.add_space(6.0);
            ui.horizontal_wrapped(|ui| {
                for name in ["Все"].into_iter().chain(cats.iter().copied()) {
                    if ui.add(state_button(name, filter == name)).clicked() { filter = name.into(); }
                }
            });
        });

        // the picker steps aside while a plugin is carried, then the track under the pointer takes it
        // a VST3 plugin is added with a click; dragging it counts as one
        if let Some(Pick::Vst(i)) = dragged { chosen = Some(Pick::Vst(i)); dragged = None; }
        if let Some(Pick::Vst2(i)) = dragged { chosen = Some(Pick::Vst2(i)); dragged = None; }
        if let Some(Pick::PluginInst(i)) = dragged { chosen = Some(Pick::PluginInst(i)); dragged = None; }
        if let Some(pick) = dragged {
            match pick {
                Pick::Instrument(track) => egui::DragAndDrop::set_payload(ctx, crate::ui::browser::DragItem::Instrument(track)),
                Pick::Effect(kind) => egui::DragAndDrop::set_payload(ctx, kind),
                Pick::Vst(_) | Pick::Vst2(_) | Pick::PluginInst(_) => {}
            }
            close = true;
        }

        ctx.data_mut(|d| d.insert_temp(state_id, (query, filter, destination)));
        if let Some(Pick::PluginInst(i)) = chosen {
            if let Some(reference) = plugin_path(i).and_then(|path| crate::plugin_host::PluginRef::new(&path)) {
                let id = reference.id;
                let name = reference.name.clone();
                // the selected or chosen MIDI track; another kind of track gets a new MIDI track
                let lane = crate::plugin_host::rack_ui::put_on_track(&mut self.project, destination.unwrap_or(usize::MAX), reference);
                self.arr.sel_lane = lane;
                self.arr.msg.clear();
                self.status = format!("{name}: инструмент дорожки «{}», окно плагина откроется само", self.project.arrangement.tracks[lane].name);
                crate::plugin_host::open_when_running(ctx, id);
                close = true;
            }
        } else if let Some(Pick::Vst2(i)) = chosen {
            // VST2 is detected but not hosted yet: say what was found and where
            if let Some(found) = crate::vst2::cached().get(i) {
                let bits = if found.x64 { "64-бит" } else { "32-бит, в 64-битной программе не откроется" };
                self.arr.msg = format!("VST2 «{}» найден ({bits}): {}. Загрузка VST2 пока не поддерживается, работают VST3.", found.name, found.path.display());
            }
        } else if let Some(Pick::Vst(i)) = chosen {
            let lane = destination.or(Some(self.arr.sel_lane).filter(|&lane| lane < tracks));
            match (lane, crate::vst3::cached().get(i)) {
                (Some(lane), Some((path, _))) => {
                    let slot = crate::fx::FxSlot::vst3(&path.to_string_lossy());
                    match crate::ui::plugins_ui::add_to_track(&mut self.project, lane, &slot) {
                        Ok(_) => { self.arr.sel_lane = lane; self.arr.msg.clear(); close = true; }
                        Err(error) => self.arr.msg = error.into(),
                    }
                }
                _ => self.arr.msg = "Выбери дорожку для плагина".into(),
            }
        } else if let Some(pick) = chosen {
            let (track, kind) = match pick { Pick::Instrument(t) => (Some(t), None), Pick::Effect(k) => (None, Some(k)), Pick::Vst(_) | Pick::Vst2(_) | Pick::PluginInst(_) => (None, None) };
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
