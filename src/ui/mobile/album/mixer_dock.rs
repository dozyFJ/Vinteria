//! The channel block at the bottom of the right sidebar, and the FX actions shared with the node mixer.
use super::*;
use crate::arrangement::TrackKind;
use crate::fx::{FxKind, FxSlot};
use crate::piano_roll::Track;

/// Whose chain an action is for: the master, or a track by lane.
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Card { Master, Lane(usize) }

pub(super) enum SlotAction { Add(FxKind), Remove(usize, usize), Toggle(usize, usize), Edit(usize, usize) }

impl VinteriaApp {
    /// The instrument channel a track sounds on when it has no insert of its own.
    fn track_channel(&self, lane: usize) -> Option<usize> {
        let track = &self.project.arrangement.tracks[lane];
        if track.kind == TrackKind::Audio { return Some(crate::mixer::CH_AUDIO); }
        match track.instrument {
            // a drum track is named after its drum
            Some(Track::Drums) | None => crate::mixer::CH_NAMES.iter().position(|name| *name == track.name),
            Some(instrument) => Some(instrument.channel()),
        }
    }

    /// The insert a track is heard through: its own, or the one its instrument channel is sent to.
    pub(super) fn track_insert(&self, lane: usize) -> Option<usize> {
        self.project.arrangement.tracks[lane].output
            .or_else(|| self.track_channel(lane).and_then(|ch| self.project.channels[ch].output))
            .filter(|&insert| insert < NUM_INSERTS)
    }

    /// The bottom of the right sidebar, like the foot of an FL mixer strip: a three band equalizer, input and output.
    pub(in crate::ui::mobile) fn album_mixer_dock(&mut self, ui: &mut Ui) {
        egui::TopBottomPanel::bottom("album_mixer_dock").resizable(false).exact_height(296.0)
            .show_separator_line(false).frame(Frame::none()).show_inside(ui, |ui| {
                let top = ui.cursor().top();
                ui.painter().hline(ui.clip_rect().x_range(), top, Stroke::new(1.0, surface_edge()));
                ui.add_space(8.0);
                self.album_channel_block(ui);
            });
    }

    fn album_channel_block(&mut self, ui: &mut Ui) {
        let master_id = egui::Id::new("album_channel_master");
        let mut master = ui.data(|d| d.get_temp::<bool>(master_id)).unwrap_or(false);
        let lane = self.arr.sel_lane.min(self.project.arrangement.tracks.len().saturating_sub(1));
        let Some(track) = self.project.arrangement.tracks.get(lane) else { return; };
        let (name, kind, input) = (track.name.clone(), track.kind, track.input);
        let color = if master { p_accent() } else { lane_col(lane) };
        ui.horizontal(|ui| {
            let (mark, _) = ui.allocate_exact_size(vec2(4.0, 18.0), Sense::hover());
            ui.painter().rect_filled(mark, 2.0, color);
            ui.label(RichText::new("Эквалайзер").size(fs(14.0)).strong().color(ink()));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.add(state_button("Мастер", master)).on_hover_text("Эквалайзер всего трека").clicked() { master = !master; }
            });
        });
        ui.data_mut(|d| d.insert_temp(master_id, master));
        ui.label(RichText::new(if master { "Мастер" } else { name.as_str() }).size(fs(11.0)).color(muted()));

        let insert = if master { Some(NUM_INSERTS) } else { self.track_insert(lane) };
        let chain = |project: &crate::project::Project, insert: usize| -> Option<usize> {
            let chain = if insert == NUM_INSERTS { Some(&project.master_chain) } else { project.insert_fx.get(insert) };
            chain.and_then(|chain| chain.iter().position(|slot| !slot.empty && slot.kind == FxKind::Eq3))
        };
        let slot = insert.and_then(|insert| chain(&self.project, insert).map(|index| {
            let list = if insert == NUM_INSERTS { &self.project.master_chain } else { &self.project.insert_fx[insert] };
            list[index].clone()
        }));
        let (mut gains, mid_hz, on) = slot.as_ref().map_or(([0.0; 3], 1000.0, true), |s| ([s.p[0], s.p[1], s.p[2]], s.p[3], s.on));

        // the curve on the left, one upright slider per band on the right
        let (area, _) = ui.allocate_exact_size(vec2(ui.available_width(), 128.0), Sense::hover());
        let graph = Rect::from_min_max(area.min, pos2(area.right() - 84.0, area.bottom() - 14.0));
        let p = ui.painter();
        p.rect_filled(graph, rr(7.0), theme::INSET());
        for step in 1..4 {
            let x = graph.left() + graph.width() * step as f32 / 4.0;
            p.vline(x, graph.y_range(), Stroke::new(1.0, surface_edge().gamma_multiply(0.45)));
        }
        p.hline(graph.x_range(), graph.center().y, Stroke::new(1.0, surface_edge()));
        let sr = 48_000.0;
        let mut bands = [crate::effects::Biquad::default(); 3];
        bands[0].low_shelf(200.0, gains[0], sr);
        bands[1].peak(mid_hz, gains[1], 0.9, sr);
        bands[2].high_shelf(5000.0, gains[2], sr);
        let curve: Vec<Pos2> = (0..=64).map(|i| {
            let t = i as f32 / 64.0;
            let db: f32 = bands.iter().map(|band| band.gain_at(30.0 * 600f32.powf(t), sr)).sum();
            pos2(graph.left() + 2.0 + t * (graph.width() - 4.0), graph.center().y - (db / 18.0).clamp(-1.0, 1.0) * (graph.height() * 0.5 - 4.0))
        }).collect();
        p.add(Shape::line(curve, Stroke::new(2.0, if on { color } else { muted() })));

        let mut touched = false;
        let mut changed = false;
        for (band, label) in ["Низ", "Сер", "Верх"].into_iter().enumerate() {
            let column = Rect::from_min_size(pos2(graph.right() + 6.0 + band as f32 * 26.0, area.top()), vec2(26.0, graph.height()));
            let mut child = ui.new_child(egui::UiBuilder::new().id_salt(("eq_band", band)).max_rect(column));
            let mut value = gains[band];
            let hit = rail_slider(&mut child, &mut value, -15.0, 15.0, column.size(), color, true)
                .on_hover_text(format!("{label}: {:+.1} дБ · двойной клик: ноль", gains[band]));
            let reset = hit.double_clicked();
            if reset { value = 0.0; }
            touched |= hit.drag_started() || hit.clicked() || reset;
            if value != gains[band] { gains[band] = value; changed = true; }
            ui.painter().text(pos2(column.center().x, area.bottom() - 6.0), Align2::CENTER_CENTER, label, FontId::proportional(fs(10.0)), muted());
        }
        if touched || (changed && slot.is_none()) { self.m_playlist_undo_step(); }
        if changed {
            // the equalizer appears on the channel with the first move of a slider
            let mut at = insert;
            if slot.is_none() {
                let new = FxSlot::new(FxKind::Eq3);
                let result = match at {
                    Some(insert) => plugins_ui::add_to_insert(&mut self.project, insert, &new).then_some(()).ok_or("На канале нет свободного слота"),
                    None => plugins_ui::add_to_track(&mut self.project, lane, &new).map(|out| at = Some(out)).map_err(|_| "Нет свободного канала в микшере"),
                };
                if let Err(error) = result { self.status = error.into(); at = None; }
            }
            if let Some((insert, index)) = at.and_then(|insert| chain(&self.project, insert).map(|index| (insert, index))) {
                let list = if insert == NUM_INSERTS { &mut self.project.master_chain } else { &mut self.project.insert_fx[insert] };
                list[index].p[..3].copy_from_slice(&gains);
                self.publish_edits();
            }
        }

        ui.add_space(6.0);
        let names = crate::arrangement::input_names(kind);
        let mut chosen_input = input;
        let shown = self.project.arrangement.tracks[lane].output;
        let mut out = shown;
        let bus_name = |out: Option<usize>| out.map_or_else(|| "Мастер".to_owned(), |i| format!("Шина {}", i + 1));
        // buses that are in use, and the first free one
        let used = |i: usize| self.project.arrangement.tracks.iter().any(|t| t.output == Some(i))
            || self.project.insert_fx.get(i).is_some_and(|c| c.iter().any(|s| !s.empty));
        let spare = (0..NUM_INSERTS).find(|&i| !used(i));
        let buses: Vec<usize> = (0..NUM_INSERTS).filter(|&i| used(i) || spare == Some(i)).collect();
        let row = |ui: &mut Ui, label: &str, add: &mut dyn FnMut(&mut Ui)| {
            ui.horizontal(|ui| {
                ui.add_sized(vec2(44.0, 24.0), egui::Label::new(RichText::new(label).size(fs(11.0)).color(muted())));
                add(ui);
            });
        };
        ui.add_enabled_ui(!master, |ui| {
            row(ui, "Вход", &mut |ui| {
                let text = if master { "—" } else { ru(names.get(chosen_input as usize).copied().unwrap_or("No Input")) };
                egui::ComboBox::from_id_salt("album_channel_in").width(ui.available_width() - 8.0).selected_text(text).show_ui(ui, |ui| {
                    for (index, name) in names.iter().enumerate() { ui.selectable_value(&mut chosen_input, index as u8, ru(name)); }
                });
            });
            row(ui, "Выход", &mut |ui| {
                let text = if master { "Колонки".to_owned() } else { bus_name(out) };
                egui::ComboBox::from_id_salt("album_channel_out").width(ui.available_width() - 8.0).selected_text(text).show_ui(ui, |ui| {
                    ui.selectable_value(&mut out, None, bus_name(None));
                    for &i in &buses { ui.selectable_value(&mut out, Some(i), bus_name(Some(i))); }
                });
            });
        });
        if !master && (chosen_input != input || out != shown) {
            self.m_playlist_undo_step();
            let track = &mut self.project.arrangement.tracks[lane];
            track.input = chosen_input;
            track.output = out;
            self.publish_edits();
        }
    }

    pub(super) fn album_mixer_dock_action(&mut self, ctx: &egui::Context, card: Card, insert: Option<usize>, action: SlotAction) {
        fn chain_of(project: &mut crate::project::Project, insert: usize) -> Option<&mut Vec<FxSlot>> {
            if insert == NUM_INSERTS { Some(&mut project.master_chain) } else { project.insert_fx.get_mut(insert) }
        }
        match action {
            SlotAction::Add(kind) => {
                self.m_playlist_undo_step();
                let slot = FxSlot::new(kind);
                let result = match (insert, card) {
                    (Some(insert), _) => plugins_ui::add_to_insert(&mut self.project, insert, &slot)
                        .then_some(()).ok_or("На канале нет свободного слота"),
                    // no insert yet: the track takes a free one
                    (None, Card::Lane(lane)) => plugins_ui::add_to_track(&mut self.project, lane, &slot)
                        .map(|_| ()).map_err(|_| "Нет свободного канала в микшере"),
                    (None, Card::Master) => Ok(()),
                };
                if let Err(error) = result { self.arr.msg = error.into(); }
            }
            SlotAction::Toggle(insert, index) => {
                if let Some(slot) = chain_of(&mut self.project, insert).and_then(|chain| chain.get_mut(index)) { slot.on = !slot.on; }
            }
            SlotAction::Remove(insert, index) => {
                self.m_playlist_undo_step();
                if let Some(chain) = chain_of(&mut self.project, insert) {
                    if let Some(slot) = chain.get_mut(index) { *slot = FxSlot::empty(); }
                    while chain.last().is_some_and(|slot| slot.empty) { chain.pop(); }
                }
            }
            SlotAction::Edit(insert, index) => ctx.data_mut(|d| d.insert_temp(egui::Id::new("album_fx_modal"), (insert, index))),
        }
        ctx.request_repaint();
    }
}
