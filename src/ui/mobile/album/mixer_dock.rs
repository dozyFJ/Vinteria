//! The mixer at the bottom of the right sidebar: master first, then one folding card per track with its FX slots.
use super::*;
use crate::arrangement::TrackKind;
use crate::fx::{FxKind, FxSlot};
use crate::piano_roll::Track;

/// The card that is open: the master, or a track by lane.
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

    pub(in crate::ui::mobile) fn album_mixer_dock(&mut self, ui: &mut Ui) {
        let screen = ui.ctx().screen_rect().height();
        egui::TopBottomPanel::bottom("album_mixer_dock").resizable(true)
            .default_height(screen * 0.6).height_range(160.0..=(screen - 230.0).max(161.0))
            .show_separator_line(false).frame(Frame::none()).show_inside(ui, |ui| {
                let top = ui.cursor().top();
                ui.painter().hline(ui.clip_rect().x_range(), top, Stroke::new(1.0, surface_edge()));
                ui.add_space(8.0);
                ui.label(RichText::new("Микшер").size(fs(14.0)).strong().color(ink()));
                ui.add_space(4.0);
                let open_id = egui::Id::new("album_mixer_dock_open");
                // nothing chosen yet: the master is open
                let mut open = ui.data(|d| d.get_temp::<Option<Card>>(open_id)).unwrap_or(Some(Card::Master));
                egui::ScrollArea::vertical().id_salt("album_mixer_cards").auto_shrink([false, false]).show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = 4.0;
                    self.album_mixer_dock_card(ui, Card::Master, &mut open);
                    for lane in 0..self.project.arrangement.tracks.len() {
                        ui.push_id(("mixer_card", lane), |ui| self.album_mixer_dock_card(ui, Card::Lane(lane), &mut open));
                    }
                });
                ui.data_mut(|d| d.insert_temp(open_id, open));
            });
    }

    fn album_mixer_dock_card(&mut self, ui: &mut Ui, card: Card, open: &mut Option<Card>) {
        let expanded = *open == Some(card);
        let (name, color, insert) = match card {
            Card::Master => ("Мастер".to_owned(), p_accent(), Some(NUM_INSERTS)),
            Card::Lane(lane) => (self.project.arrangement.tracks[lane].name.clone(), lane_col(lane), self.track_insert(lane)),
        };
        let effects = insert.map_or(0, |insert| {
            let chain = if insert == NUM_INSERTS { Some(&self.project.master_chain) } else { self.project.insert_fx.get(insert) };
            chain.map_or(0, |chain| chain.iter().filter(|slot| !slot.empty).count())
        });

        // the header: a tap folds or unfolds the card
        let (rect, hit) = ui.allocate_exact_size(vec2(ui.available_width(), 34.0), Sense::click());
        let strength = if expanded { 0.34 } else if hit.hovered() { 0.25 } else { 0.16 };
        ui.painter().rect_filled(rect, rr(7.0), lane_card(color, strength));
        ui.painter().rect_filled(Rect::from_min_size(rect.min, vec2(4.0, rect.height())), 2.0, color);
        let c = pos2(rect.left() + 15.0, rect.center().y);
        let arrow = if expanded { [vec2(-5.0, -3.0), vec2(5.0, -3.0), vec2(0.0, 4.0)] } else { [vec2(-3.0, -5.0), vec2(4.0, 0.0), vec2(-3.0, 5.0)] };
        ui.painter().add(Shape::convex_polygon(arrow.map(|offset| c + offset).to_vec(), muted(), Stroke::NONE));
        let mut right = rect.right() - 6.0;
        let mut on_button = false;
        if let Card::Lane(lane) = card {
            for (label, hint, on_color) in [("S", "Соло", AMBER), ("M", "Выключить дорожку", RED)] {
                let r = Rect::from_min_size(pos2(right - 24.0, rect.center().y - 10.0), vec2(24.0, 20.0));
                right -= 27.0;
                let button = ui.interact(r, hit.id.with(label), Sense::click()).on_hover_text(hint);
                let track = &mut self.project.arrangement.tracks[lane];
                let state = if label == "M" { &mut track.mute } else { &mut track.solo };
                if button.clicked() { *state = !*state; on_button = true; }
                ui.painter().rect_filled(r, rr(5.0), if *state { on_color } else { theme::INSET().gamma_multiply(0.75) });
                ui.painter().rect_stroke(r, rr(5.0), Stroke::new(1.0, if button.hovered() { ink() } else { theme::MID() }));
                ui.painter().text(r.center(), Align2::CENTER_CENTER, label, FontId::proportional(fs(11.0)), if *state { theme::DARK_INK() } else { ink() });
            }
        }
        if effects > 0 {
            ui.painter().text(pos2(right - 4.0, rect.center().y), Align2::RIGHT_CENTER, format!("FX {effects}"), FontId::proportional(fs(10.0)), muted());
            right -= 32.0;
        }
        fit_label(ui.painter(), Rect::from_min_max(pos2(rect.left() + 26.0, rect.top()), pos2(right - 4.0, rect.bottom())),
            rect.center().y, &name, ink(), fs(12.0));
        if hit.clicked() && !on_button { *open = if expanded { None } else { Some(card) }; }

        let mut action = None;
        // an effect dragged from the browser can be dropped on the card, open or not
        if let Some(kind) = hit.dnd_release_payload::<FxKind>() { action = Some(SlotAction::Add(*kind)); }
        if hit.dnd_hover_payload::<FxKind>().is_some() { ui.painter().rect_stroke(rect, rr(7.0), Stroke::new(1.5, p_accent())); }

        if expanded {
            Frame::none().inner_margin(Margin { left: 10.0, right: 2.0, top: 2.0, bottom: 6.0 }).show(ui, |ui| {
                let value = match card {
                    Card::Master => &mut self.project.master_volume,
                    Card::Lane(lane) => &mut self.project.arrangement.tracks[lane].volume,
                };
                ui.horizontal(|ui| {
                    rail_slider(ui, value, 0.0, 1.5, vec2((ui.available_width() - 58.0).max(60.0), 22.0), color, false)
                        .on_hover_text("Громкость");
                    ui.label(RichText::new(format!("{:+.1} dB", widgets::db(*value))).size(fs(10.0)).color(muted()));
                });
                let chain: &[FxSlot] = match insert {
                    Some(NUM_INSERTS) => &self.project.master_chain,
                    Some(insert) => self.project.insert_fx.get(insert).map_or(&[], Vec::as_slice),
                    None => &[],
                };
                let used = chain.iter().rposition(|slot| !slot.empty).map_or(0, |last| last + 1);
                for index in 0..(used + 1).max(3).min(plugins_ui::MAX_SLOTS) {
                    let (row, pick) = ui.allocate_exact_size(vec2(ui.available_width(), 26.0), Sense::click());
                    let filled = chain.get(index).filter(|slot| !slot.empty);
                    ui.painter().rect_filled(row, rr(6.0), if filled.is_some() { card_fill() } else { theme::INSET().gamma_multiply(0.6) });
                    if let Some(slot) = filled {
                        let insert = insert.unwrap_or(NUM_INSERTS);
                        let led = Rect::from_min_size(row.min, vec2(22.0, row.height()));
                        let remove = Rect::from_min_size(pos2(row.right() - 24.0, row.top()), vec2(24.0, row.height()));
                        let power = ui.interact(led, pick.id.with("on"), Sense::click()).on_hover_text("Включить или выключить эффект");
                        let cross = ui.interact(remove, pick.id.with("remove"), Sense::click()).on_hover_text("Убрать эффект");
                        ui.painter().circle_filled(led.center(), 4.0, if slot.on { light_on() } else { light_off() });
                        ui.painter().text(pos2(led.right() + 2.0, row.center().y), Align2::LEFT_CENTER, slot.kind.name(),
                            FontId::proportional(fs(11.0)), if slot.on { ink() } else { muted() });
                        ui.painter().text(remove.center(), Align2::CENTER_CENTER, "×", FontId::proportional(fs(14.0)),
                            if cross.hovered() { ink() } else { muted() });
                        if power.clicked() { action = Some(SlotAction::Toggle(insert, index)); }
                        else if cross.clicked() { action = Some(SlotAction::Remove(insert, index)); }
                        else if pick.clicked() { action = Some(SlotAction::Edit(insert, index)); }
                    } else {
                        ui.painter().text(pos2(row.left() + 10.0, row.center().y), Align2::LEFT_CENTER, format!("Слот {}", index + 1),
                            FontId::proportional(fs(11.0)), muted());
                        ui.painter().text(pos2(row.right() - 12.0, row.center().y), Align2::CENTER_CENTER, "+",
                            FontId::proportional(fs(14.0)), if pick.hovered() { ink() } else { muted() });
                        let menu = pick.id.with("menu");
                        if pick.clicked() { ui.memory_mut(|m| m.toggle_popup(menu)); }
                        egui::popup::popup_below_widget(ui, menu, &pick, egui::PopupCloseBehavior::CloseOnClick, |ui| {
                            ui.set_min_width(170.0);
                            egui::ScrollArea::vertical().max_height(260.0).show(ui, |ui| {
                                for kind in crate::fx::ALL {
                                    if ui.button(kind.name()).clicked() { action = Some(SlotAction::Add(kind)); }
                                }
                            });
                        });
                    }
                    if let Some(kind) = pick.dnd_release_payload::<FxKind>() { action = Some(SlotAction::Add(*kind)); }
                }
            });
        }
        if let Some(action) = action { self.album_mixer_dock_action(ui.ctx(), card, insert, action); }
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
