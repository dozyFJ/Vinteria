//! The mixer as a node graph: buses under the master, the tracks inside the bus they play into.
//! Tracks are dragged from the list on the left onto a bus or the master. Each track keeps a channel of its own
//! behind the scenes (its effects), which is not shown as a card.
use super::*;
use super::mixer_dock::{Card, SlotAction};
use crate::fx::{FxKind, FxSlot};
use crate::mixer::{ROLE_BUS, ROLE_CHANNEL, ROLE_FREE};

/// What is carried when a track is dragged from the list onto a channel.
#[derive(Clone, Copy)]
struct NodeLane(usize);

const NODE_W: f32 = 230.0;
const CH_W: f32 = 178.0;
const LIST_W: f32 = 184.0;
const CHIP: f32 = 22.0;
const GAP: f32 = 10.0;
const RISE: f32 = 46.0;
const HEAD: f32 = 34.0;
const ROW: f32 = 26.0;

fn wire_points(from: Pos2, to: Pos2) -> [Pos2; 25] {
    let reach = ((from.y - to.y).abs() * 0.5).max(40.0);
    let (a, b) = (from - vec2(0.0, reach), to + vec2(0.0, reach));
    std::array::from_fn(|step| {
        let t = step as f32 / 24.0;
        let u = 1.0 - t;
        pos2(u * u * u * from.x + 3.0 * u * u * t * a.x + 3.0 * u * t * t * b.x + t * t * t * to.x,
             u * u * u * from.y + 3.0 * u * u * t * a.y + 3.0 * u * t * t * b.y + t * t * t * to.y)
    })
}

fn crosses(a: Pos2, b: Pos2, c: Pos2, d: Pos2) -> bool {
    let side = |o: Pos2, p: Pos2, q: Pos2| (p.x - o.x) * (q.y - o.y) - (p.y - o.y) * (q.x - o.x);
    side(a, b, c) * side(a, b, d) < 0.0 && side(c, d, a) * side(c, d, b) < 0.0
}

impl WinteriaApp {
    /// The node mixer as a panel docked along the bottom, under the Playlist: its top edge is dragged for the height.
    pub(super) fn album_node_sheet(&mut self, ctx: &egui::Context) {
        let id = egui::Id::new(MIXER_SHEET);
        if !ctx.data(|d| d.get_temp::<bool>(id)).unwrap_or(false) { return; }
        let mut close = esc_layer(ctx, id);
        self.project.insert_fx.resize_with(NUM_INSERTS, Vec::new);
        // under the Playlist, as wide as the window, like the Piano Roll: the top edge is dragged for the height
        let screen = ctx.screen_rect();
        egui::TopBottomPanel::bottom("album_mixer_docked").resizable(true)
            .default_height(screen.height() * 0.5).height_range(240.0..=(screen.height() - 160.0).max(260.0))
            .frame(Frame::none().fill(bar_fill()).inner_margin(10.0))
            .show(ctx, |ui| {
                mobile_visuals(ui);
                ui.allocate_ui_with_layout(vec2(ui.available_width(), 30.0), egui::Layout::left_to_right(egui::Align::Center), |ui| {
                    ui.label(RichText::new("Микшер").size(fs(18.0)).strong().color(ink()));
                    ui.add_space(8.0);
                    ui.add(egui::Label::new(RichText::new("?").size(fs(12.0)).color(muted())).selectable(false).sense(Sense::hover()))
                        .on_hover_text("Перетащи дорожку из списка слева на шину или на мастер.\n× у дорожки в шине — вернуть её в мастер.\n«+ Шина» — новая шина, на неё тоже можно бросить дорожку.");
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| { close |= close_button(ui); });
                });
                ui.add_space(6.0);
                self.album_node_board(ui, "album_node_scroll");
            });
        if close { ctx.data_mut(|d| d.insert_temp(id, false)); }
    }

    /// The track list on the left and the graph beside it.
    pub(in crate::ui::mobile) fn album_node_board(&mut self, ui: &mut Ui, salt: &str) {
        self.project.insert_fx.resize_with(NUM_INSERTS, Vec::new);
        self.project.ensure_insert_roles();
        let full = ui.available_rect_before_wrap();
        let list = Rect::from_min_size(full.min, vec2(LIST_W, full.height()));
        let graph = Rect::from_min_max(pos2(list.right() + 10.0, full.top()), full.max);
        ui.allocate_rect(full, Sense::hover());
        let mut left = ui.new_child(egui::UiBuilder::new().id_salt((salt, "list")).max_rect(list));
        left.set_clip_rect(list.intersect(ui.clip_rect()));
        self.album_node_tracks(&mut left, salt);
        let mut right = ui.new_child(egui::UiBuilder::new().id_salt((salt, "graph")).max_rect(graph));
        right.set_clip_rect(graph.intersect(ui.clip_rect()));
        egui::ScrollArea::vertical().id_salt(salt).auto_shrink([false, false]).drag_to_scroll(false)
            .show(&mut right, |ui| self.album_node_graph(ui));
    }

    /// Name of an insert as the node mixer shows it: "Канал 2", "Шина 1", counted among its own kind.
    pub(in crate::ui::mobile) fn node_insert_name(&self, insert: usize) -> String { self.project.insert_name(insert) }

    /// Takes a free insert for a new channel or bus.
    pub(super) fn node_insert_create(&mut self, role: u8) -> Option<usize> {
        self.m_playlist_undo_step();
        self.project.insert_create(role)
    }

    /// Frees an insert: whatever played into it goes to the master, its effects go away.
    fn node_insert_delete(&mut self, insert: usize) {
        self.m_playlist_undo_step();
        for track in &mut self.project.arrangement.tracks {
            if track.output == Some(insert) { track.output = None; }
        }
        for channel in self.project.channels.iter_mut() {
            if channel.output == Some(insert) { channel.output = None; }
        }
        self.project.channels[NUM_CH + insert].output = None;
        self.project.insert_fx[insert].clear();
        self.project.insert_roles[insert] = ROLE_FREE;
    }

    /// Every track as a row to drag onto a channel, with where it plays now.
    fn album_node_tracks(&mut self, ui: &mut Ui, salt: &str) {
        let rect = ui.max_rect();
        ui.painter().rect_filled(rect, rr(8.0), surface_fill());
        ui.painter().text(rect.left_top() + vec2(12.0, 16.0), Align2::LEFT_CENTER, "Дорожки", FontId::proportional(fs(12.0)), ink());
        ui.painter().text(rect.left_top() + vec2(12.0, 34.0), Align2::LEFT_CENTER, "тащи на шину или мастер", FontId::proportional(fs(10.0)), muted());
        let lanes = self.project.arrangement.tracks.len();
        let mut inner = ui.new_child(egui::UiBuilder::new().max_rect(Rect::from_min_max(rect.min + vec2(6.0, 48.0), rect.max - vec2(6.0, 6.0))));
        egui::ScrollArea::vertical().id_salt((salt, "tracks")).auto_shrink([false, false]).show(&mut inner, |ui| {
            for lane in 0..lanes {
                let (row, _) = ui.allocate_exact_size(vec2(ui.available_width(), 28.0), Sense::hover());
                let hit = ui.interact(row, egui::Id::new((salt, "node_list", lane)), Sense::drag()).on_hover_cursor(egui::CursorIcon::Grab);
                hit.dnd_set_drag_payload(NodeLane(lane));
                let color = lane_col(lane);
                let p = ui.painter();
                p.rect_filled(row.shrink2(vec2(0.0, 2.0)), rr(5.0), if hit.hovered() || hit.dragged() { lane_card(color, 0.34) } else { lane_card(color, 0.14) });
                p.rect_filled(Rect::from_min_size(row.min + vec2(3.0, 6.0), vec2(4.0, row.height() - 12.0)), 2.0, color);
                let target = self.node_track_bus(lane).map_or_else(|| "мастер".to_owned(), |bus| self.node_insert_name(bus));
                let name = self.project.track_title(lane);
                fit_label(p, Rect::from_min_max(row.min + vec2(12.0, 0.0), pos2(row.right() - 66.0, row.bottom())), row.center().y, &name, ink(), fs(11.0));
                fit_label(p, Rect::from_min_max(pos2(row.right() - 64.0, row.top()), pos2(row.right() - 4.0, row.bottom())), row.center().y, &target, muted(), fs(10.0));
                if hit.dragged() {
                    if let Some(at) = ui.ctx().pointer_interact_pos() {
                        let layer = egui::LayerId::new(egui::Order::Tooltip, egui::Id::new("node_lane_drag"));
                        let ghost = Rect::from_min_size(at + vec2(10.0, -12.0), vec2(150.0, 24.0));
                        let painter = ui.ctx().layer_painter(layer);
                        painter.rect_filled(ghost, rr(5.0), lane_card(color, 0.5));
                        painter.rect_filled(Rect::from_min_size(ghost.min + vec2(3.0, 5.0), vec2(4.0, 14.0)), 2.0, color);
                        fit_label(&painter, ghost.shrink2(vec2(12.0, 0.0)), ghost.center().y, &name, ink(), fs(11.0));
                    }
                }
            }
        });
    }

    /// Where a track's sound ends up: a bus, or None for the master. Its own (hidden) channel is passed through.
    pub(super) fn node_track_bus(&self, lane: usize) -> Option<usize> { self.project.track_bus(lane) }

    /// The effects a track has on its own channel (shown as a mark on its chip).
    fn node_track_fx(&self, lane: usize) -> usize {
        self.track_insert(lane).filter(|&i| self.project.insert_role(i) == ROLE_CHANNEL)
            .map_or(0, |i| self.project.insert_fx[i].iter().filter(|s| !s.empty).count())
    }

    /// Sends a track into a bus (or the master). The track keeps a channel of its own behind the scenes, so the
    /// effects put on the track stay the track's and do not land on the whole bus.
    fn node_route_track(&mut self, lane: usize, to: Option<usize>) {
        if self.project.track_bus(lane) == to { return; }
        self.m_playlist_undo_step();
        self.project.route_track(lane, to);
    }

    /// The board: the master on top, the buses under it; the tracks sit inside the bus (or the master) they play into.
    pub(in crate::ui::mobile) fn album_node_graph(&mut self, ui: &mut Ui) {
        let lanes = self.project.arrangement.tracks.len();
        let chain_len = |chain: &[FxSlot]| chain.iter().filter(|slot| !slot.empty).count();
        let roles: Vec<u8> = (0..NUM_INSERTS).map(|k| self.project.insert_role(k)).collect();
        let buses: Vec<usize> = (0..NUM_INSERTS).filter(|&k| roles[k] == ROLE_BUS).collect();
        let names: Vec<String> = (0..NUM_INSERTS).map(|k| self.node_insert_name(k)).collect();
        let free = roles.iter().any(|&role| role == ROLE_FREE);
        let dest: Vec<Option<usize>> = (0..lanes).map(|lane| self.node_track_bus(lane)).collect();
        let fx: Vec<usize> = (0..lanes).map(|lane| self.node_track_fx(lane)).collect();
        let titles: Vec<String> = (0..lanes).map(|lane| self.project.track_title(lane)).collect();
        let members = |bus: Option<usize>| (0..lanes).filter(|&lane| dest[lane] == bus).collect::<Vec<_>>();
        let card_h = |chips: usize, effects: usize| HEAD + 28.0 + CHIP * chips.max(1) as f32 + 6.0 + ROW * (effects as f32 + 1.0) + 8.0;
        let bus_h = |insert: usize| card_h(members(Some(insert)).len(), chain_len(&self.project.insert_fx[insert]));
        let master_h = card_h(members(None).len(), chain_len(&self.project.master_chain));
        let add_h = 44.0;
        let row_w = |count: usize, w: f32| count as f32 * (w + GAP) - GAP;
        let bus_row = buses.iter().map(|&insert| bus_h(insert)).fold(add_h, f32::max);
        let bus_count = buses.len() + free as usize;
        // no sideways scrolling: the cards wrap into rows as wide as the panel, and the board scrolls down
        let width = ui.available_width().max(NODE_W + 16.0);
        let bus_per = (((width - 16.0 + GAP) / (NODE_W + GAP)).floor() as usize).max(1);
        let bus_block = bus_count.div_ceil(bus_per).max(1) as f32 * (bus_row + GAP) - GAP;
        let needed = master_h + RISE + bus_block + 8.0;
        let height = needed.max(ui.available_height() - 12.0);
        let (area, _) = ui.allocate_exact_size(vec2(width, height), Sense::hover());
        let painter = ui.painter().clone();
        let middle = area.left() + width.min(ui.clip_rect().width()) * 0.5;
        let ease = |salt: (&str, usize), value: f32| ui.ctx().animate_value_with_time(egui::Id::new(salt), value, 0.16);
        let master = Rect::from_min_size(pos2(middle - NODE_W * 0.5, area.top() + 4.0), vec2(NODE_W, ease(("node_master_h", 0), master_h)));
        let bus_y = area.top() + 4.0 + master_h + RISE;
        let row_left = (middle - area.left() - row_w(bus_count.min(bus_per), NODE_W) * 0.5).max(8.0);
        let place = |n: usize| (row_left + (n % bus_per) as f32 * (NODE_W + GAP), (n / bus_per) as f32 * (bus_row + GAP));
        let bus_rects: Vec<(usize, Rect)> = buses.iter().enumerate().map(|(n, &insert)| {
            let (x, y) = place(n);
            (insert, Rect::from_min_size(pos2(area.left() + ease(("node_bus_x", insert), x), bus_y + ease(("node_bus_y", insert), y)),
                vec2(NODE_W, ease(("node_bus_h", insert), bus_h(insert)))))
        }).collect();
        let (bx, by) = place(buses.len());
        let add_bus = Rect::from_min_size(pos2(area.left() + bx, bus_y + by), vec2(NODE_W, add_h));
        let port_out = |r: Rect| pos2(r.center().x, r.top());
        let port_in = |r: Rect| pos2(r.center().x, r.bottom());
        for &(_, r) in &bus_rects {
            painter.add(Shape::line(wire_points(port_out(r), port_in(master)).to_vec(), Stroke::new(1.5, muted())));
        }

        let node = |r: Rect, title: &str, fill: Color32, stripe: Color32| {
            painter.rect_filled(r, rr(7.0), fill);
            painter.rect_filled(Rect::from_min_size(r.min + vec2(2.0, 3.0), vec2(4.0, r.height() - 6.0)), 2.0, stripe);
            fit_label(&painter, Rect::from_min_max(r.min + vec2(16.0, 0.0), pos2(r.right() - 30.0, r.top() + HEAD)), r.top() + HEAD * 0.5, title, ink(), fs(12.0));
        };
        let port = |centre: Pos2, color: Color32| {
            painter.circle_filled(centre, 5.5, color);
            painter.circle_stroke(centre, 5.5, Stroke::new(1.2, p_bg()));
        };
        let toggle = |ui: &mut Ui, r: Rect, salt: egui::Id, label: &str, on_color: Color32, state: &mut bool| {
            let hit = ui.interact(r, salt, Sense::click());
            if hit.clicked() { *state = !*state; }
            ui.painter().rect_filled(r, rr(5.0), if *state { on_color } else { theme::INSET().gamma_multiply(0.75) });
            ui.painter().rect_stroke(r, rr(5.0), Stroke::new(1.0, if hit.hovered() { ink() } else { theme::MID() }));
            ui.painter().text(r.center(), Align2::CENTER_CENTER, label, FontId::proportional(fs(11.0)), if *state { theme::DARK_INK() } else { ink() });
        };
        let slider = |ui: &mut Ui, r: Rect, salt: egui::Id, value: &mut f32, color: Color32| {
            let mut child = ui.new_child(egui::UiBuilder::new().id_salt(salt).max_rect(r));
            rail_slider(&mut child, value, 0.0, 1.5, vec2(r.width(), r.height()), color, false).on_hover_text("Громкость");
        };
        let remove = |ui: &mut Ui, r: Rect, salt: egui::Id, hint: &str| -> bool {
            let x = Rect::from_center_size(pos2(r.right() - 16.0, r.top() + HEAD * 0.5), vec2(20.0, 20.0));
            let hit = ui.interact(x, salt, Sense::click()).on_hover_text(hint);
            ui.painter().text(x.center(), Align2::CENTER_CENTER, "×", FontId::proportional(fs(15.0)), if hit.hovered() { RED } else { muted() });
            hit.clicked()
        };
        let carrying = egui::DragAndDrop::has_payload_of_type::<NodeLane>(ui.ctx());
        let pointer = ui.ctx().pointer_hover_pos();
        let mut assign: Vec<(usize, Option<usize>)> = Vec::new();
        let mut deleted = None;
        let mut created: Option<Option<usize>> = None;
        // the tracks inside a card: a chip each; × sends it to the master, a mark tells it has effects of its own
        let chips = |ui: &mut Ui, r: Rect, top: f32, inside: &[usize], salt: egui::Id, movable: bool, assign: &mut Vec<(usize, Option<usize>)>| -> f32 {
            let mut y = top;
            if inside.is_empty() {
                painter.text(pos2(r.left() + 16.0, y + CHIP * 0.5), Align2::LEFT_CENTER, "сюда дорожку из списка", FontId::proportional(fs(10.0)), muted());
                return y + CHIP;
            }
            for &lane in inside {
                let chip = Rect::from_min_size(pos2(r.left() + 12.0, y), vec2(r.width() - 20.0, CHIP - 3.0));
                y += CHIP;
                let color = lane_col(lane);
                painter.rect_filled(chip, rr(5.0), lane_card(color, 0.22));
                painter.circle_filled(pos2(chip.left() + 9.0, chip.center().y), 3.5, color);
                let right = if movable { chip.right() - 22.0 } else { chip.right() - 4.0 };
                let mark = if fx[lane] > 0 { 34.0 } else { 0.0 };
                fit_label(&painter, Rect::from_min_max(chip.min + vec2(18.0, 0.0), pos2(right - mark, chip.bottom())), chip.center().y,
                    &titles[lane], ink(), fs(11.0));
                if fx[lane] > 0 {
                    painter.text(pos2(right - 2.0, chip.center().y), Align2::RIGHT_CENTER, format!("эф {}", fx[lane]), FontId::proportional(fs(9.5)), muted());
                }
                if movable {
                    let x = Rect::from_min_size(pos2(chip.right() - 20.0, chip.top()), vec2(20.0, chip.height()));
                    let out = ui.interact(x, salt.with(("out", lane)), Sense::click()).on_hover_text("Убрать из шины (в мастер)");
                    painter.text(x.center(), Align2::CENTER_CENTER, "×", FontId::proportional(fs(13.0)), if out.hovered() { ink() } else { muted() });
                    if out.clicked() { assign.push((lane, None)); }
                }
            }
            y
        };

        let mut action = None;
        let slots = |ui: &mut Ui, r: Rect, top: f32, insert: usize, chain: &[FxSlot], action: &mut Option<(usize, SlotAction)>| {
            let mut y = top;
            let row_at = |y: f32| Rect::from_min_size(pos2(r.left() + 12.0, y), vec2(r.width() - 20.0, ROW - 3.0));
            for (index, slot) in chain.iter().enumerate().filter(|(_, slot)| !slot.empty) {
                let row = row_at(y);
                y += ROW;
                let salt = egui::Id::new(("node_fx", insert, index));
                let led = Rect::from_min_size(row.min, vec2(22.0, row.height()));
                let remove = Rect::from_min_size(pos2(row.right() - 22.0, row.top()), vec2(22.0, row.height()));
                let body = ui.interact(row, salt, Sense::click());
                let power = ui.interact(led, salt.with("on"), Sense::click());
                let cross = ui.interact(remove, salt.with("x"), Sense::click());
                ui.painter().rect_filled(row, rr(5.0), theme::INSET().gamma_multiply(0.8));
                ui.painter().circle_filled(led.center(), 4.0, if slot.on { light_on() } else { light_off() });
                ui.painter().text(pos2(led.right() + 2.0, row.center().y), Align2::LEFT_CENTER, slot.title(), FontId::proportional(fs(11.0)), if slot.on { ink() } else { muted() });
                ui.painter().text(remove.center(), Align2::CENTER_CENTER, "×", FontId::proportional(fs(14.0)), if cross.hovered() { ink() } else { muted() });
                if power.clicked() { *action = Some((insert, SlotAction::Toggle(insert, index))); }
                else if cross.clicked() { *action = Some((insert, SlotAction::Remove(insert, index))); }
                else if body.clicked() { *action = Some((insert, SlotAction::Edit(insert, index))); }
            }
            let row = row_at(y);
            let add = ui.interact(row, egui::Id::new(("node_fx_add", insert)), Sense::click());
            ui.painter().rect_filled(row, rr(6.0), if add.hovered() { selected_fill() } else { surface_fill() });
            ui.painter().text(row.left_center() + vec2(8.0, 0.0), Align2::LEFT_CENTER, "Эффект", FontId::proportional(fs(11.0)), ink());
            ui.painter().text(row.right_center() - vec2(12.0, 0.0), Align2::CENTER_CENTER, "+", FontId::proportional(fs(14.0)), p_accent());
            let menu = add.id.with("menu");
            if add.clicked() { ui.memory_mut(|m| m.toggle_popup(menu)); }
            egui::popup::popup_below_widget(ui, menu, &add, egui::PopupCloseBehavior::CloseOnClick, |ui| {
                ui.set_min_width(180.0);
                egui::ScrollArea::vertical().max_height(260.0).show(ui, |ui| {
                    for kind in crate::fx::ALL {
                        if ui.button(kind.name()).clicked() { *action = Some((insert, SlotAction::Add(kind))); }
                    }
                });
            });
            if let Some(kind) = ui.interact(r, egui::Id::new(("node_drop", insert)), Sense::hover()).dnd_release_payload::<FxKind>() {
                *action = Some((insert, SlotAction::Add(*kind)));
            }
        };
        let button = |r: Rect, n: f32| Rect::from_min_size(pos2(r.left() + 14.0 + n * 27.0, r.top() + HEAD + 1.0), vec2(24.0, 20.0));
        let beside = |r: Rect| Rect::from_min_size(pos2(r.left() + 70.0, r.top() + HEAD), vec2(r.width() - 78.0, 22.0));
        // a stereo level bar under the fader, as FL's mixer meters: green, amber near the top, red at 0 dB; it falls slowly
        let now = ui.input(|i| i.time);
        let meter = |ui: &mut Ui, r: Rect, salt: egui::Id, level: [f32; 2]| {
            let bar = Rect::from_min_max(pos2(r.left() + 14.0, r.top() + HEAD + 22.5), pos2(r.right() - 8.0, r.top() + HEAD + 27.5));
            let fall = |id: egui::Id, peak: f32| -> f32 {
                // -60 dB .. 0 dB over the width; the shown value drops ~20 dB a second
                let db = if peak > 1e-6 { 20.0 * peak.log10() } else { -60.0 };
                let target = ((db + 60.0) / 60.0).clamp(0.0, 1.0);
                let (shown, at) = ui.ctx().data(|d| d.get_temp::<(f32, f64)>(id)).unwrap_or((0.0, now));
                let dropped = (shown - (now - at) as f32 / 3.0).max(0.0);
                let value = target.max(dropped);
                ui.ctx().data_mut(|d| d.insert_temp(id, (value, now)));
                value
            };
            let half = (bar.height() - 1.0) / 2.0;
            for (side, peak) in level.iter().enumerate() {
                let row = Rect::from_min_size(pos2(bar.left(), bar.top() + side as f32 * (half + 1.0)), vec2(bar.width(), half));
                ui.painter().rect_filled(row, 1.0, theme::INSET().gamma_multiply(0.9));
                let v = fall(salt.with(("meter", side)), *peak);
                if v <= 0.0 { continue; }
                // the bar in three colours by level (FL: green up to -12 dB, amber to -3, red above)
                for (from, to, colour) in [(0.0, 0.8, GREEN), (0.8, 0.95, AMBER), (0.95, 1.0, RED)] {
                    if v <= from { break; }
                    let seg = Rect::from_min_max(pos2(row.left() + row.width() * from, row.top()), pos2(row.left() + row.width() * v.min(to), row.bottom()));
                    ui.painter().rect_filled(seg, 0.0, colour);
                }
            }
            if level.iter().any(|p| *p > 0.0) { ui.ctx().request_repaint(); }
        };

        if free {
            // a dashed card that makes a new bus; a track dropped on it goes straight into the new bus
            let hit = ui.interact(add_bus, egui::Id::new("node_add_bus"), Sense::click());
            let glow = carrying && pointer.is_some_and(|at| add_bus.contains(at));
            let lit = hit.hovered() || glow;
            ui.painter().rect_filled(add_bus, rr(7.0), if lit { selected_fill() } else { Color32::TRANSPARENT });
            let rim = add_bus.shrink(0.5);
            let corners = [rim.left_top(), rim.right_top(), rim.right_bottom(), rim.left_bottom(), rim.left_top()];
            for side in corners.windows(2) {
                ui.painter().extend(Shape::dashed_line(&[side[0], side[1]], Stroke::new(1.0, if lit { p_accent() } else { surface_edge() }), 6.0, 4.0));
            }
            ui.painter().text(add_bus.center(), Align2::CENTER_CENTER, "+ Шина", FontId::proportional(fs(12.0)), if lit { ink() } else { muted() });
            if hit.clicked() { created = Some(None); }
            if let Some(lane) = hit.dnd_release_payload::<NodeLane>() { created = Some(Some(lane.0)); }
        }
        for &(insert, r) in &bus_rects {
            let salt = egui::Id::new(("node_bus", insert));
            let landing = carrying && pointer.is_some_and(|at| r.contains(at));
            node(r, &names[insert], if landing { selected_fill() } else { card_fill() }, p_accent());
            if landing { painter.rect_stroke(r, rr(7.0), Stroke::new(1.5, p_accent())); }
            if remove(ui, r, salt.with("del"), "Удалить шину: её дорожки пойдут в мастер") { deleted = Some(insert); }
            let channel = &mut self.project.channels[NUM_CH + insert];
            toggle(ui, button(r, 0.0), salt.with("m"), "M", RED, &mut channel.mute);
            toggle(ui, button(r, 1.0), salt.with("s"), "S", AMBER, &mut channel.solo);
            slider(ui, beside(r), salt.with("v"), &mut channel.volume, p_accent());
            meter(ui, r, salt, self.shared.insert_peak(insert));
            let inside = members(Some(insert));
            let y = chips(ui, r, r.top() + HEAD + 28.0, &inside, salt, true, &mut assign);
            let chain = self.project.insert_fx[insert].clone();
            slots(ui, r, y + 6.0, insert, &chain, &mut action);
            if let Some(lane) = ui.interact(r, salt.with("drop"), Sense::hover()).dnd_release_payload::<NodeLane>() {
                assign.push((lane.0, Some(insert)));
            }
            port(port_out(r), muted());
        }
        let landing = carrying && pointer.is_some_and(|at| master.contains(at));
        node(master, "Мастер", if landing { selected_fill() } else { card_fill() }, p_accent());
        painter.rect_stroke(master, rr(7.0), Stroke::new(1.0, if landing { p_accent() } else { surface_edge() }));
        slider(ui, Rect::from_min_size(pos2(master.left() + 10.0, master.top() + HEAD), vec2(master.width() - 18.0, 22.0)), egui::Id::new("node_master_v"), &mut self.project.master_volume, p_accent());
        meter(ui, master, egui::Id::new("node_master"), self.shared.peak(crate::mixer::NUM_STRIPS));
        let inside = members(None);
        let y = chips(ui, master, master.top() + HEAD + 28.0, &inside, egui::Id::new("node_master"), false, &mut assign);
        let chain = self.project.master_chain.clone();
        slots(ui, master, y + 6.0, NUM_INSERTS, &chain, &mut action);
        port(port_in(master), muted());
        if let Some(lane) = ui.interact(master, egui::Id::new("node_master_drop"), Sense::hover()).dnd_release_payload::<NodeLane>() {
            assign.push((lane.0, None));
        }

        let mut moved = !assign.is_empty();
        for (lane, to) in assign { self.node_route_track(lane, to); }
        if let Some(insert) = deleted {
            // the tracks of the bus go on to the master, each keeping its own channel and effects
            for lane in 0..lanes { if dest[lane] == Some(insert) { self.node_route_track(lane, None); } }
            self.node_insert_delete(insert);
            moved = true;
        }
        if let Some(lane) = created {
            if let Some(insert) = self.node_insert_create(ROLE_BUS) {
                if let Some(lane) = lane { self.node_route_track(lane, Some(insert)); }
                moved = true;
            }
        }
        if moved { self.publish_edits(); }
        if let Some((insert, action)) = action {
            self.album_mixer_dock_action(ui.ctx(), Card::Master, Some(insert), action);
            self.publish_edits();
        }
    }
}
