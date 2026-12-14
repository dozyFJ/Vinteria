//! The mixer as a node graph: tracks on the left, buses in the middle, the master on the right.
//! A wire is pulled from a track's dot onto a bus or the master; a stroke across wires cuts them.
use super::*;
use super::mixer_dock::{Card, SlotAction};
use crate::fx::{FxKind, FxSlot};

const NODE_W: f32 = 230.0;
const TRACK_H: f32 = 66.0;
const GAP: f32 = 10.0;
const HEAD: f32 = 26.0;
const ROW: f32 = 24.0;

fn wire_points(from: Pos2, to: Pos2) -> [Pos2; 25] {
    let reach = ((to.x - from.x).abs() * 0.5).max(40.0);
    let (a, b) = (from + vec2(reach, 0.0), to - vec2(reach, 0.0));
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

impl VinteriaApp {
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
            ui.painter().line_segment([rect.left_top(), rect.right_top()], Stroke::new(1.0, outline()));
            let inner = rect.shrink2(vec2(10.0, 8.0));
            let head = Rect::from_min_size(inner.min, vec2(inner.width(), 34.0));
            let body = Rect::from_min_max(pos2(inner.left(), head.bottom() + 8.0), inner.max);
            let mut top = ui.new_child(egui::UiBuilder::new().id_salt("nodes_head").max_rect(head)
                .layout(egui::Layout::left_to_right(egui::Align::Center)));
            mobile_visuals(&mut top);
            panel_title(&mut top, "Микшер · Ноды");
            top.add_space(12.0);
            top.add(egui::Label::new(RichText::new("тяни от точки дорожки на шину или мастер · чиркни по проводу, чтобы разорвать").size(fs(11.0)).color(muted())).selectable(false));
            top.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| { close |= close_button(ui); });
            let mut canvas = ui.new_child(egui::UiBuilder::new().id_salt("nodes_body").max_rect(body));
            canvas.set_clip_rect(body.intersect(shown));
            mobile_visuals(&mut canvas);
            egui::ScrollArea::both().id_salt("album_node_scroll").auto_shrink([false, false]).drag_to_scroll(false)
                .show(&mut canvas, |ui| self.album_node_graph(ui));
        });
        if close { ctx.data_mut(|d| d.insert_temp(id, false)); }
    }

    fn album_node_graph(&mut self, ui: &mut Ui) {
        let lanes = self.project.arrangement.tracks.len();
        let routes: Vec<Option<usize>> = (0..lanes).map(|lane| self.track_insert(lane)).collect();
        let chain_len = |chain: &[FxSlot]| chain.iter().filter(|slot| !slot.empty).count();
        // buses that carry something, and one empty one to patch into
        let used = |insert: usize| routes.contains(&Some(insert))
            || self.project.channels.iter().take(NUM_CH).any(|c| c.output == Some(insert))
            || self.project.insert_fx.get(insert).is_some_and(|chain| chain_len(chain) > 0);
        let spare = (0..NUM_INSERTS).find(|&insert| !used(insert));
        let buses: Vec<usize> = (0..NUM_INSERTS).filter(|&insert| used(insert) || spare == Some(insert)).collect();
        let bus_h = |insert: usize| HEAD + 26.0 + ROW * (chain_len(&self.project.insert_fx[insert]) as f32 + 1.0) + 8.0;
        let master_h = HEAD + 26.0 + ROW * (chain_len(&self.project.master_chain) as f32 + 1.0) + 8.0;
        let tracks_h = lanes as f32 * (TRACK_H + GAP);
        let buses_h: f32 = buses.iter().map(|&insert| bus_h(insert) + GAP).sum();
        let width = ui.available_width().max(NODE_W * 3.0 + 220.0);
        let height = tracks_h.max(buses_h).max(master_h).max(ui.available_height() - 12.0);
        let (area, background) = ui.allocate_exact_size(vec2(width, height), Sense::drag());
        let painter = ui.painter().clone();
        // a dotted board, like any node editor
        let mut y = area.top() + 12.0;
        while y < area.bottom() {
            let mut x = area.left() + 12.0;
            while x < area.right() { painter.rect_filled(Rect::from_center_size(pos2(x, y), vec2(1.6, 1.6)), 0.0, surface_edge()); x += 24.0; }
            y += 24.0;
        }
        let column = |n: f32| area.left() + 8.0 + n * ((width - NODE_W - 16.0) / 2.0).min(440.0);
        let track_rect = |lane: usize| Rect::from_min_size(pos2(column(0.0), area.top() + lane as f32 * (TRACK_H + GAP)), vec2(NODE_W, TRACK_H));
        let ease = |salt: (&str, usize), value: f32| ui.ctx().animate_value_with_time(egui::Id::new(salt), value, 0.16);
        let mut bus_rects = Vec::new();
        let mut at = 0.0;
        for &insert in &buses {
            let h = bus_h(insert);
            bus_rects.push((insert, Rect::from_min_size(pos2(column(1.0), area.top() + ease(("node_bus_y", insert), at)),
                vec2(NODE_W, ease(("node_bus_h", insert), h)))));
            at += h + GAP;
        }
        // the master sits level with the middle of the tracks, so straight wires pass under the buses
        let visible_h = tracks_h.min(ui.clip_rect().height());
        let master = Rect::from_min_size(pos2(column(2.0), area.top() + ease(("node_master_y", 0), ((visible_h - master_h) * 0.5).max(0.0))),
            vec2(NODE_W, ease(("node_master_h", 0), master_h)));
        let port_out = |r: Rect| pos2(r.right(), r.top() + HEAD * 0.5);
        let port_in = |r: Rect| pos2(r.left(), r.top() + HEAD * 0.5);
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
        for lane in 0..lanes {
            let points = wire_points(port_out(track_rect(lane)), port_in(target_of(routes[lane])));
            let hit = routes[lane].is_some() && cut.windows(2).any(|s| points.windows(2).any(|w| crosses(s[0], s[1], w[0], w[1])));
            if hit { severed.push(lane); }
            let over = ui.ctx().animate_bool_with_time(egui::Id::new(("node_wire", lane)), ui.rect_contains_pointer(track_rect(lane)), 0.12);
            painter.add(Shape::line(points.to_vec(), Stroke::new(2.0 + over * 1.8,
                if hit { RED } else { theme::tint(lane_col(lane).gamma_multiply(0.85), lane_col(lane), over) })));
        }
        for &(_, r) in &bus_rects {
            painter.add(Shape::line(wire_points(port_out(r), port_in(master)).to_vec(), Stroke::new(2.0, muted())));
        }
        if cut.len() > 1 { painter.add(Shape::line(cut.clone(), Stroke::new(1.5, RED))); }
        let mut reroute: Vec<(usize, Option<usize>)> = Vec::new();
        if background.drag_stopped() {
            reroute.extend(severed.iter().map(|&lane| (lane, None)));
            ui.data_mut(|d| d.remove::<Vec<Pos2>>(cut_id));
        }

        let node = |r: Rect, title: &str, color: Color32| {
            painter.rect_filled(r, rr(9.0), card_fill());
            painter.rect_filled(Rect::from_min_size(r.min, vec2(r.width(), HEAD)), rr(9.0), lane_card(color, 0.55));
            painter.rect_stroke(r, rr(9.0), Stroke::new(1.0, surface_edge()));
            fit_label(&painter, Rect::from_min_max(r.min + vec2(12.0, 0.0), pos2(r.right() - 62.0, r.top() + HEAD)), r.top() + HEAD * 0.5, title, ink(), fs(12.0));
        };
        let port = |centre: Pos2, color: Color32| {
            painter.circle_filled(centre, 5.5, color);
            painter.circle_stroke(centre, 5.5, Stroke::new(1.2, p_bg()));
        };
        let toggle = |ui: &mut Ui, r: Rect, salt: egui::Id, label: &str, on_color: Color32, state: &mut bool| {
            let hit = ui.interact(r, salt, Sense::click());
            if hit.clicked() { *state = !*state; }
            ui.painter().rect_filled(r, rr(5.0), if *state { on_color } else { theme::INSET().gamma_multiply(0.75) });
            ui.painter().text(r.center(), Align2::CENTER_CENTER, label, FontId::proportional(fs(11.0)), if *state { theme::DARK_INK() } else { ink() });
        };
        let slider = |ui: &mut Ui, r: Rect, salt: egui::Id, value: &mut f32, color: Color32| {
            let mut child = ui.new_child(egui::UiBuilder::new().id_salt(salt).max_rect(r));
            rail_slider(&mut child, value, 0.0, 1.5, vec2(r.width(), r.height()), color, false).on_hover_text("Громкость");
        };

        // tracks
        for lane in 0..lanes {
            let r = track_rect(lane);
            let color = lane_col(lane);
            let salt = egui::Id::new(("node_track", lane));
            let name = self.project.arrangement.tracks[lane].name.clone();
            node(r, &name, color);
            let track = &mut self.project.arrangement.tracks[lane];
            let button = |n: f32| Rect::from_min_size(pos2(r.right() - 12.0 - n * 27.0 - 24.0, r.top() + 3.0), vec2(24.0, 20.0));
            toggle(ui, button(1.0), salt.with("m"), "M", RED, &mut track.mute);
            toggle(ui, button(0.0), salt.with("s"), "S", AMBER, &mut track.solo);
            slider(ui, Rect::from_min_size(pos2(r.left() + 12.0, r.top() + HEAD + 9.0), vec2(r.width() - 24.0, 22.0)), salt.with("v"), &mut track.volume, color);
            let dot = port_out(r);
            let pull = ui.interact(Rect::from_center_size(dot, vec2(22.0, 22.0)), salt.with("out"), Sense::drag()).on_hover_cursor(egui::CursorIcon::Grab);
            port(dot, color);
            if let Some(point) = pull.interact_pointer_pos() {
                let over = if master.contains(point) { Some(None) } else { bus_rects.iter().find(|(_, b)| b.contains(point)).map(|(i, _)| Some(*i)) };
                let end = match over { Some(to) => port_in(target_of(to)), None => point };
                ui.painter().add(Shape::line(wire_points(dot, end).to_vec(), Stroke::new(2.5, ink())));
                if pull.drag_stopped() { if let Some(to) = over { reroute.push((lane, to)); } }
            }
        }

        // buses and the master
        let mut action = None;
        let slots = |ui: &mut Ui, r: Rect, insert: usize, chain: &[FxSlot], action: &mut Option<(usize, SlotAction)>| {
            let mut y = r.top() + HEAD + 30.0;
            let row_at = |y: f32| Rect::from_min_size(pos2(r.left() + 8.0, y), vec2(r.width() - 16.0, ROW - 3.0));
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
                ui.painter().text(pos2(led.right() + 2.0, row.center().y), Align2::LEFT_CENTER, slot.kind.name(), FontId::proportional(fs(11.0)), if slot.on { ink() } else { muted() });
                ui.painter().text(remove.center(), Align2::CENTER_CENTER, "×", FontId::proportional(fs(14.0)), if cross.hovered() { ink() } else { muted() });
                if power.clicked() { *action = Some((insert, SlotAction::Toggle(insert, index))); }
                else if cross.clicked() { *action = Some((insert, SlotAction::Remove(insert, index))); }
                else if body.clicked() { *action = Some((insert, SlotAction::Edit(insert, index))); }
            }
            let row = row_at(y);
            let add = ui.interact(row, egui::Id::new(("node_fx_add", insert)), Sense::click());
            ui.painter().text(row.center(), Align2::CENTER_CENTER, "+ эффект", FontId::proportional(fs(11.0)), if add.hovered() { ink() } else { muted() });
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
        for &(insert, r) in &bus_rects {
            let salt = egui::Id::new(("node_bus", insert));
            let title = if spare == Some(insert) { "Новая шина".to_owned() } else { format!("Шина {}", insert + 1) };
            node(r, &title, p_accent());
            let channel = &mut self.project.channels[NUM_CH + insert];
            let button = |n: f32| Rect::from_min_size(pos2(r.right() - 12.0 - n * 27.0 - 24.0, r.top() + 3.0), vec2(24.0, 20.0));
            toggle(ui, button(1.0), salt.with("m"), "M", RED, &mut channel.mute);
            toggle(ui, button(0.0), salt.with("s"), "S", AMBER, &mut channel.solo);
            slider(ui, Rect::from_min_size(pos2(r.left() + 12.0, r.top() + HEAD + 3.0), vec2(r.width() - 24.0, 22.0)), salt.with("v"), &mut channel.volume, p_accent());
            let chain = self.project.insert_fx[insert].clone();
            slots(ui, r, insert, &chain, &mut action);
            port(port_in(r), muted());
            port(port_out(r), muted());
        }
        node(master, "Мастер", p_accent());
        slider(ui, Rect::from_min_size(pos2(master.left() + 12.0, master.top() + HEAD + 3.0), vec2(master.width() - 24.0, 22.0)), egui::Id::new("node_master_v"), &mut self.project.master_volume, p_accent());
        let chain = self.project.master_chain.clone();
        slots(ui, master, NUM_INSERTS, &chain, &mut action);
        port(port_in(master), muted());

        let mut moved = false;
        for (lane, to) in reroute {
            if self.project.arrangement.tracks[lane].output == to { continue; }
            if !moved { self.m_playlist_undo_step(); moved = true; }
            self.project.arrangement.tracks[lane].output = to;
        }
        if moved { self.publish_edits(); }
        if let Some((insert, action)) = action {
            self.album_mixer_dock_action(ui.ctx(), Card::Master, Some(insert), action);
            self.publish_edits();
        }
    }
}
