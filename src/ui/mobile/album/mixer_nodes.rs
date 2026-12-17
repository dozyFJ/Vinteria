//! The mixer as a node graph: mixer channels at the bottom, buses above them, the master on top.
//! Tracks are dragged from the list on the left onto a channel; a wire is pulled from a channel's dot
//! onto a bus or the master; a stroke across wires cuts them.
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
    pub(super) fn album_node_sheet(&mut self, ctx: &egui::Context) {
        let id = egui::Id::new(MIXER_SHEET);
        let open = ctx.data(|d| d.get_temp::<bool>(id)).unwrap_or(false);
        let t = slide_progress(ctx, id.with("album_animation"), open, 0.12);
        if t <= 0.0 { return; }
        let screen = ctx.screen_rect();
        let floor = ctx.data(|d| d.get_temp::<f32>(egui::Id::new("album_work_bottom"))).unwrap_or(screen.bottom());
        let height = ((floor - screen.top()) * 0.66).max(440.0).min(floor - screen.top() - 50.0);
        let size = vec2(screen.width(), height);
        let mut close = open && esc_layer(ctx, id);
        self.project.insert_fx.resize_with(NUM_INSERTS, Vec::new);
        egui::Area::new(id.with("album_nodes")).order(egui::Order::Middle).constrain(false).movable(false)
            .fixed_pos(pos2(screen.left(), floor - height * t)).show(ctx, |ui| {
            let shown = Rect::from_min_max(screen.min, pos2(screen.right(), floor));
            ui.set_clip_rect(shown);
            let (rect, _) = ui.allocate_exact_size(size, Sense::click());
            ui.painter().rect_filled(rect, 0.0, p_bg());
            ui.painter().rect_filled(Rect::from_min_size(rect.min, vec2(rect.width(), 50.0)), 0.0, surface_fill());
            ui.painter().hline(rect.x_range(), rect.top() + 50.0, Stroke::new(1.0, surface_edge()));
            ui.painter().line_segment([rect.left_top(), rect.right_top()], Stroke::new(1.0, outline()));
            let inner = rect.shrink2(vec2(10.0, 8.0));
            let head = Rect::from_min_size(inner.min, vec2(inner.width(), 34.0));
            let body = Rect::from_min_max(pos2(inner.left(), head.bottom() + 16.0), inner.max);
            let mut top = ui.new_child(egui::UiBuilder::new().id_salt("nodes_head").max_rect(head)
                .layout(egui::Layout::left_to_right(egui::Align::Center)));
            mobile_visuals(&mut top);
            top.add_space(4.0);
            top.label(RichText::new("Микшер · Ноды").size(fs(17.0)).strong().color(ink()));
            top.add_space(12.0);
            top.add(egui::Label::new(RichText::new("перетащи дорожку на канал · тяни от точки канала на шину или мастер · чиркни по проводу, чтобы разорвать").size(fs(11.0)).color(muted())).selectable(false));
            top.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| { close |= close_button(ui); });
            let mut canvas = ui.new_child(egui::UiBuilder::new().id_salt("nodes_body").max_rect(body));
            canvas.set_clip_rect(body.intersect(shown));
            mobile_visuals(&mut canvas);
            self.album_node_board(&mut canvas, "album_node_scroll");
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
        egui::ScrollArea::both().id_salt(salt).auto_shrink([false, false]).drag_to_scroll(false)
            .show(&mut right, |ui| self.album_node_graph(ui));
    }

    /// Name of an insert as the node mixer shows it: "Канал 2", "Шина 1", counted among its own kind.
    pub(in crate::ui::mobile) fn node_insert_name(&self, insert: usize) -> String {
        let role = self.project.insert_role(insert);
        let n = (0..insert).filter(|&k| self.project.insert_role(k) == role).count() + 1;
        if role == ROLE_BUS { format!("Шина {n}") } else { format!("Канал {n}") }
    }

    /// Takes a free insert for a new channel or bus.
    fn node_insert_create(&mut self, role: u8) -> Option<usize> {
        let insert = (0..NUM_INSERTS).find(|&k| self.project.insert_role(k) == ROLE_FREE)?;
        self.m_playlist_undo_step();
        let bus = if role == ROLE_CHANNEL { self.project.default_bus() } else { None };
        self.project.insert_roles[insert] = role;
        let strip = &mut self.project.channels[NUM_CH + insert];
        strip.output = bus;
        strip.volume = 1.0;
        Some(insert)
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
        ui.painter().text(rect.left_top() + vec2(12.0, 34.0), Align2::LEFT_CENTER, "тащи на канал", FontId::proportional(fs(10.0)), muted());
        let lanes = self.project.arrangement.tracks.len();
        // the tracks that still go straight to the master, each onto a channel of its own
        let spread = Rect::from_min_size(rect.min + vec2(6.0, 46.0), vec2(rect.width() - 12.0, 26.0));
        let homeless = (0..lanes).any(|lane| self.track_insert(lane).is_none() && !self.project.arrangement.tracks[lane].rendered_mix);
        let hit = ui.interact(spread, egui::Id::new((salt, "node_spread")), if homeless { Sense::click() } else { Sense::hover() })
            .on_hover_text("Каждую дорожку, что играет прямо в мастер, — на свой канал");
        ui.painter().rect_filled(spread, rr(6.0), if hit.hovered() && homeless { selected_fill() } else { theme::INSET().gamma_multiply(0.8) });
        ui.painter().text(spread.center(), Align2::CENTER_CENTER, "Разложить по каналам", FontId::proportional(fs(11.0)), if homeless { ink() } else { muted() });
        if hit.clicked() {
            self.m_playlist_undo_step();
            if self.project.auto_channels() > 0 { self.publish_edits(); }
        }
        let mut inner = ui.new_child(egui::UiBuilder::new().max_rect(Rect::from_min_max(rect.min + vec2(6.0, 78.0), rect.max - vec2(6.0, 6.0))));
        egui::ScrollArea::vertical().id_salt((salt, "tracks")).auto_shrink([false, false]).show(&mut inner, |ui| {
            for lane in 0..lanes {
                let (row, _) = ui.allocate_exact_size(vec2(ui.available_width(), 28.0), Sense::hover());
                let hit = ui.interact(row, egui::Id::new((salt, "node_list", lane)), Sense::drag()).on_hover_cursor(egui::CursorIcon::Grab);
                hit.dnd_set_drag_payload(NodeLane(lane));
                let color = lane_col(lane);
                let p = ui.painter();
                p.rect_filled(row.shrink2(vec2(0.0, 2.0)), rr(5.0), if hit.hovered() || hit.dragged() { lane_card(color, 0.34) } else { lane_card(color, 0.14) });
                p.rect_filled(Rect::from_min_size(row.min + vec2(3.0, 6.0), vec2(4.0, row.height() - 12.0)), 2.0, color);
                let target = match self.track_insert(lane) {
                    Some(insert) if self.project.insert_role(insert) != ROLE_FREE => self.node_insert_name(insert),
                    _ => "мастер".to_owned(),
                };
                let name = self.project.arrangement.tracks[lane].name.clone();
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

    pub(in crate::ui::mobile) fn album_node_graph(&mut self, ui: &mut Ui) {
        let lanes = self.project.arrangement.tracks.len();
        let routes: Vec<Option<usize>> = (0..lanes).map(|lane| self.track_insert(lane)).collect();
        let chain_len = |chain: &[FxSlot]| chain.iter().filter(|slot| !slot.empty).count();
        let roles: Vec<u8> = (0..NUM_INSERTS).map(|k| self.project.insert_role(k)).collect();
        let channels: Vec<usize> = (0..NUM_INSERTS).filter(|&k| roles[k] == ROLE_CHANNEL).collect();
        let buses: Vec<usize> = (0..NUM_INSERTS).filter(|&k| roles[k] == ROLE_BUS).collect();
        let names: Vec<String> = (0..NUM_INSERTS).map(|k| self.node_insert_name(k)).collect();
        let free = roles.iter().any(|&role| role == ROLE_FREE);
        let members = |insert: usize| (0..lanes).filter(|&lane| routes[lane] == Some(insert)).collect::<Vec<_>>();
        let outs: Vec<Option<usize>> = (0..NUM_INSERTS).map(|k| crate::mixer::insert_target(&self.project.channels, k)).collect();
        let bus_h = |insert: usize| HEAD + 28.0 + ROW * (chain_len(&self.project.insert_fx[insert]) as f32 + 1.0) + 8.0;
        let ch_h = |insert: usize| HEAD + 28.0 + CHIP * members(insert).len().max(1) as f32 + 6.0
            + ROW * chain_len(&self.project.insert_fx[insert]) as f32 + 6.0;
        let master_h = HEAD + 28.0 + ROW * (chain_len(&self.project.master_chain) as f32 + 1.0) + 8.0;
        let add_h = 44.0;
        let row_w = |count: usize, w: f32| count as f32 * (w + GAP) - GAP;
        let bus_row = buses.iter().map(|&insert| bus_h(insert)).fold(add_h, f32::max);
        let ch_row = channels.iter().map(|&insert| ch_h(insert)).fold(add_h, f32::max);
        let ch_count = channels.len() + free as usize;
        let bus_count = buses.len() + free as usize;
        let width = ui.available_width().max(row_w(ch_count, CH_W) + 16.0).max(row_w(bus_count, NODE_W) + 16.0);
        let needed = master_h + RISE + bus_row + RISE + ch_row + 8.0;
        let height = needed.max(ui.available_height() - 12.0);
        let (area, background) = ui.allocate_exact_size(vec2(width, height), Sense::drag());
        let painter = ui.painter().clone();
        // the middle of what is seen, not of a row wider than the window
        let middle = area.left() + width.min(ui.clip_rect().width()) * 0.5;
        let ease = |salt: (&str, usize), value: f32| ui.ctx().animate_value_with_time(egui::Id::new(salt), value, 0.16);
        let spare_h = (height - needed).max(0.0);
        let master = Rect::from_min_size(pos2(middle - NODE_W * 0.5, area.top() + 4.0),
            vec2(NODE_W, ease(("node_master_h", 0), master_h)));
        let bus_y = area.top() + 4.0 + master_h + RISE + spare_h * 0.4;
        let ch_y = area.bottom() - ch_row - 4.0;
        let row_left = |count: usize, w: f32| (middle - area.left() - row_w(count, w) * 0.5).max(8.0);
        let bus_left = row_left(bus_count, NODE_W);
        let ch_left = row_left(ch_count, CH_W);
        let bus_rects: Vec<(usize, Rect)> = buses.iter().enumerate().map(|(n, &insert)| {
            (insert, Rect::from_min_size(pos2(area.left() + ease(("node_bus_x", insert), bus_left + n as f32 * (NODE_W + GAP)), bus_y),
                vec2(NODE_W, ease(("node_bus_h", insert), bus_h(insert)))))
        }).collect();
        let ch_rects: Vec<(usize, Rect)> = channels.iter().enumerate().map(|(n, &insert)| {
            (insert, Rect::from_min_size(pos2(area.left() + ease(("node_ch_x", insert), ch_left + n as f32 * (CH_W + GAP)), ch_y),
                vec2(CH_W, ease(("node_ch_h", insert), ch_h(insert)))))
        }).collect();
        let add_bus = Rect::from_min_size(pos2(area.left() + bus_left + buses.len() as f32 * (NODE_W + GAP), bus_y), vec2(NODE_W, add_h));
        let add_ch = Rect::from_min_size(pos2(area.left() + ch_left + channels.len() as f32 * (CH_W + GAP), ch_y), vec2(CH_W, add_h));
        let port_out = |r: Rect| pos2(r.center().x, r.top());
        let port_in = |r: Rect| pos2(r.center().x, r.bottom());
        let target_of = |insert: Option<usize>| insert.and_then(|i| bus_rects.iter().find(|(n, _)| *n == i)).map_or(master, |(_, r)| *r);

        // the cutting stroke starts on the empty board
        let cut_id = background.id.with("cut");
        if background.drag_started() {
            if let Some(origin) = ui.input(|i| i.pointer.press_origin()) { ui.data_mut(|d| d.insert_temp(cut_id, vec![origin])); }
        }
        let mut cut: Vec<Pos2> = ui.data(|d| d.get_temp(cut_id)).unwrap_or_default();
        if background.dragged() && !cut.is_empty() {
            if let Some(point) = background.interact_pointer_pos() {
                if cut.last().is_some_and(|last| last.distance(point) > 4.0) { cut.push(point); ui.data_mut(|d| d.insert_temp(cut_id, cut.clone())); }
            }
        }
        let mut severed = Vec::new();
        for &(insert, r) in &ch_rects {
            let points = wire_points(port_out(r), port_in(target_of(outs[insert])));
            let hit = outs[insert].is_some() && cut.windows(2).any(|s| points.windows(2).any(|w| crosses(s[0], s[1], w[0], w[1])));
            if hit { severed.push(insert); }
            let color = members(insert).first().map_or(p_accent(), |&lane| lane_col(lane));
            let over = ui.ctx().animate_bool_with_time(egui::Id::new(("node_wire", insert)), ui.rect_contains_pointer(r), 0.12);
            painter.add(Shape::line(points.to_vec(), Stroke::new(1.5 + over * 1.5,
                if hit { RED } else { theme::tint(color.gamma_multiply(0.85), color, over) })));
        }
        for &(_, r) in &bus_rects {
            painter.add(Shape::line(wire_points(port_out(r), port_in(master)).to_vec(), Stroke::new(1.5, muted())));
        }
        if cut.len() > 1 { painter.add(Shape::line(cut.clone(), Stroke::new(1.5, RED))); }
        let mut reroute: Vec<(usize, Option<usize>)> = Vec::new();
        if background.drag_stopped() {
            reroute.extend(severed.iter().map(|&insert| (insert, None)));
            ui.data_mut(|d| d.remove::<Vec<Pos2>>(cut_id));
        }

        // the same card as a track header of the playlist: tinted, a stripe of its colour, the name on top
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
        // a small cross in the corner of a card that frees it
        let remove = |ui: &mut Ui, r: Rect, salt: egui::Id, hint: &str| -> bool {
            let x = Rect::from_center_size(pos2(r.right() - 16.0, r.top() + HEAD * 0.5), vec2(20.0, 20.0));
            let hit = ui.interact(x, salt, Sense::click()).on_hover_text(hint);
            ui.painter().text(x.center(), Align2::CENTER_CENTER, "×", FontId::proportional(fs(15.0)), if hit.hovered() { RED } else { muted() });
            hit.clicked()
        };
        // a dashed card that makes a new channel or bus
        let adder = |ui: &mut Ui, r: Rect, salt: &str, label: &str, glow: bool| -> Response {
            let hit = ui.interact(r, egui::Id::new(salt), Sense::click());
            let edge = if hit.hovered() || glow { p_accent() } else { surface_edge() };
            ui.painter().rect_filled(r, rr(7.0), if hit.hovered() || glow { selected_fill() } else { Color32::TRANSPARENT });
            let rim = r.shrink(0.5);
            let corners = [rim.left_top(), rim.right_top(), rim.right_bottom(), rim.left_bottom(), rim.left_top()];
            for side in corners.windows(2) {
                ui.painter().extend(Shape::dashed_line(&[side[0], side[1]], Stroke::new(1.0, edge), 6.0, 4.0));
            }
            ui.painter().text(r.center(), Align2::CENTER_CENTER, label, FontId::proportional(fs(12.0)), if hit.hovered() || glow { ink() } else { muted() });
            hit
        };
        let carrying = egui::DragAndDrop::has_payload_of_type::<NodeLane>(ui.ctx());
        let pointer = ui.ctx().pointer_hover_pos();
        let mut assign: Vec<(usize, Option<usize>)> = Vec::new();
        let mut deleted = None;
        let mut created = None;

        // buses, channels and the master: effect rows like the old buses
        let mut action = None;
        let slots = |ui: &mut Ui, r: Rect, top: f32, insert: usize, chain: &[FxSlot], action: &mut Option<(usize, SlotAction)>, adds: bool| {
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
            // effects go on the buses and the master; a channel only shows the ones it had from before
            if !adds { return; }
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

        // channels: the tracks in them, then their effects; the dot on top goes to a bus or the master
        for &(insert, r) in &ch_rects {
            let salt = egui::Id::new(("node_ch", insert));
            let inside = members(insert);
            let tint = inside.first().map_or(p_accent(), |&lane| lane_col(lane));
            let landing = carrying && pointer.is_some_and(|at| r.contains(at));
            node(r, &names[insert], if landing { selected_fill() } else { card_fill() }, tint);
            if landing { painter.rect_stroke(r, rr(7.0), Stroke::new(1.5, p_accent())); }
            if remove(ui, r, salt.with("del"), "Удалить канал: его дорожки пойдут в мастер") { deleted = Some(insert); }
            let channel = &mut self.project.channels[NUM_CH + insert];
            toggle(ui, button(r, 0.0), salt.with("m"), "M", RED, &mut channel.mute);
            toggle(ui, button(r, 1.0), salt.with("s"), "S", AMBER, &mut channel.solo);
            slider(ui, beside(r), salt.with("v"), &mut channel.volume, tint);
            let mut y = r.top() + HEAD + 28.0;
            if inside.is_empty() {
                painter.text(pos2(r.left() + 16.0, y + CHIP * 0.5), Align2::LEFT_CENTER, "сюда MIDI или аудиодорожку", FontId::proportional(fs(10.0)), muted());
                y += CHIP;
            }
            for &lane in &inside {
                let chip = Rect::from_min_size(pos2(r.left() + 12.0, y), vec2(r.width() - 20.0, CHIP - 3.0));
                y += CHIP;
                let color = lane_col(lane);
                painter.rect_filled(chip, rr(5.0), lane_card(color, 0.22));
                painter.circle_filled(pos2(chip.left() + 9.0, chip.center().y), 3.5, color);
                fit_label(&painter, Rect::from_min_max(chip.min + vec2(18.0, 0.0), pos2(chip.right() - 22.0, chip.bottom())), chip.center().y,
                    &self.project.arrangement.tracks[lane].name, ink(), fs(11.0));
                let x = Rect::from_min_size(pos2(chip.right() - 20.0, chip.top()), vec2(20.0, chip.height()));
                let out = ui.interact(x, salt.with(("out", lane)), Sense::click()).on_hover_text("Убрать из канала (в мастер)");
                painter.text(x.center(), Align2::CENTER_CENTER, "×", FontId::proportional(fs(13.0)), if out.hovered() { ink() } else { muted() });
                if out.clicked() { assign.push((lane, None)); }
            }
            let chain = self.project.insert_fx[insert].clone();
            slots(ui, r, y + 6.0, insert, &chain, &mut action, false);
            if let Some(lane) = ui.interact(r, salt.with("drop"), Sense::hover()).dnd_release_payload::<NodeLane>() {
                assign.push((lane.0, Some(insert)));
            }
            let dot = port_out(r);
            let pull = ui.interact(Rect::from_center_size(dot, vec2(22.0, 22.0)), salt.with("pull"), Sense::drag()).on_hover_cursor(egui::CursorIcon::Grab);
            port(dot, tint);
            if let Some(point) = pull.interact_pointer_pos() {
                let over = if master.contains(point) { Some(None) } else { bus_rects.iter().find(|(_, b)| b.contains(point)).map(|(i, _)| Some(*i)) };
                let end = match over { Some(to) => port_in(target_of(to)), None => point };
                ui.painter().add(Shape::line(wire_points(dot, end).to_vec(), Stroke::new(2.5, ink())));
                if pull.drag_stopped() { if let Some(to) = over { reroute.push((insert, to)); } }
            }
        }
        if free {
            let glow = carrying && pointer.is_some_and(|at| add_ch.contains(at));
            let hit = adder(ui, add_ch, "node_add_ch", "+ Канал", glow);
            if hit.clicked() { created = Some((ROLE_CHANNEL, None)); }
            if let Some(lane) = hit.dnd_release_payload::<NodeLane>() { created = Some((ROLE_CHANNEL, Some(lane.0))); }
            if adder(ui, add_bus, "node_add_bus", "+ Шина", false).clicked() { created = Some((ROLE_BUS, None)); }
        }
        for &(insert, r) in &bus_rects {
            let salt = egui::Id::new(("node_bus", insert));
            node(r, &names[insert], card_fill(), p_accent());
            if remove(ui, r, salt.with("del"), "Удалить шину: каналы из неё пойдут в мастер") { deleted = Some(insert); }
            let channel = &mut self.project.channels[NUM_CH + insert];
            toggle(ui, button(r, 0.0), salt.with("m"), "M", RED, &mut channel.mute);
            toggle(ui, button(r, 1.0), salt.with("s"), "S", AMBER, &mut channel.solo);
            slider(ui, beside(r), salt.with("v"), &mut channel.volume, p_accent());
            let chain = self.project.insert_fx[insert].clone();
            slots(ui, r, r.top() + HEAD + 28.0, insert, &chain, &mut action, true);
            port(port_in(r), muted());
            port(port_out(r), muted());
        }
        let landing = carrying && pointer.is_some_and(|at| master.contains(at));
        node(master, "Мастер", if landing { selected_fill() } else { card_fill() }, p_accent());
        painter.rect_stroke(master, rr(7.0), Stroke::new(1.0, if landing { p_accent() } else { surface_edge() }));
        slider(ui, Rect::from_min_size(pos2(master.left() + 10.0, master.top() + HEAD), vec2(master.width() - 18.0, 22.0)), egui::Id::new("node_master_v"), &mut self.project.master_volume, p_accent());
        let chain = self.project.master_chain.clone();
        slots(ui, master, master.top() + HEAD + 28.0, NUM_INSERTS, &chain, &mut action, true);
        port(port_in(master), muted());
        if let Some(lane) = ui.interact(master, egui::Id::new("node_master_drop"), Sense::hover()).dnd_release_payload::<NodeLane>() {
            assign.push((lane.0, None));
        }

        let mut moved = false;
        for (insert, to) in reroute {
            if self.project.channels[NUM_CH + insert].output == to { continue; }
            if !moved { self.m_playlist_undo_step(); moved = true; }
            self.project.channels[NUM_CH + insert].output = to;
        }
        for (lane, to) in assign {
            if lane >= self.project.arrangement.tracks.len() || self.project.arrangement.tracks[lane].output == to { continue; }
            if !moved { self.m_playlist_undo_step(); moved = true; }
            self.project.arrangement.tracks[lane].output = to;
        }
        if let Some(insert) = deleted { self.node_insert_delete(insert); moved = true; }
        if let Some((role, lane)) = created {
            if let Some(insert) = self.node_insert_create(role) {
                if let Some(lane) = lane.filter(|&lane| lane < self.project.arrangement.tracks.len()) {
                    self.project.arrangement.tracks[lane].output = Some(insert);
                }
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
