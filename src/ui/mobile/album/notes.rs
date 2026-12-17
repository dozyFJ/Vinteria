//! "Заметки": a notepad and sticky notes. Stickies lie in the dock menu or are glued to a track or a clip,
//! where they show as small colour widgets (hover = the text, click = open it in the menu).
use super::*;
use crate::project::{Sticky, STICKY_COLORS};

pub(super) const OPEN: &str = "m_notes_open";
const TAB: &str = "m_notes_tab";
const FOCUS: &str = "m_notes_focus";
const TARGET: &str = "m_notes_target";
const NEW_COLOR: &str = "m_notes_color";

fn sticky_color(index: u8) -> Color32 {
    let (r, g, b) = STICKY_COLORS[(index as usize) % STICKY_COLORS.len()];
    Color32::from_rgb(r, g, b)
}

/// Small sticky widgets of one place (a track, or a clip when `start` is set), drawn from `top_right` leftwards.
/// Hover shows the text, a click opens the Notes menu on that sticker.
pub(in crate::ui) fn sticky_badges(ui: &Ui, painter: &egui::Painter, project: &crate::project::Project, lane: usize, start: Option<u32>, top_right: Pos2) {
    let mut x = top_right.x;
    for (index, note) in project.stickies.iter().enumerate() {
        if note.lane != Some(lane) || note.start != start { continue; }
        let rect = Rect::from_min_size(pos2(x - 17.0, top_right.y), vec2(16.0, 14.0));
        if !painter.clip_rect().contains_rect(rect) { break; }
        let id = egui::Id::new(("sticky_badge", index));
        let response = ui.interact(rect, id, Sense::click());
        let lift = if response.hovered() { -1.5 } else { 0.0 };
        let rect = rect.translate(vec2(0.0, lift));
        let color = sticky_color(note.color);
        painter.rect_filled(rect.translate(vec2(1.0, 1.5)), 2.0, Color32::from_black_alpha(70));
        painter.rect_filled(rect, 2.0, color);
        for line in 0..3 {
            let y = rect.top() + 4.0 + line as f32 * 3.5;
            painter.line_segment([pos2(rect.left() + 3.0, y), pos2(rect.right() - 3.0 - if line == 2 { 4.0 } else { 0.0 }, y)], Stroke::new(1.0, Color32::from_black_alpha(110)));
        }
        let text = if note.text.trim().is_empty() { "Пустой стикер".to_string() } else { note.text.clone() };
        let response = response.on_hover_text(text);
        if response.clicked() {
            ui.data_mut(|d| { d.insert_temp(egui::Id::new(OPEN), true); d.insert_temp(egui::Id::new(FOCUS), index); });
        }
        x -= 19.0;
    }
}

/// Sticky widgets INSIDE a clip (audio or MIDI). A chip is a button and an accordion: a tap unfolds the text
/// right in the clip, a tap on the header of the card folds it back, the pencil opens it in the Notes menu.
pub(in crate::ui) fn clip_widgets(ui: &Ui, painter: &egui::Painter, project: &crate::project::Project, lane: usize, start: u32, clip: Rect) {
    let top = clip.top() + 18.0;
    let room = clip.bottom() - top - 3.0;
    if room < 14.0 || clip.width() < 40.0 { return; }
    let painter = painter.with_clip_rect(clip.shrink(1.0).intersect(painter.clip_rect()));
    let mut x = clip.left() + 4.0;
    for (index, note) in project.stickies.iter().enumerate() {
        if note.lane != Some(lane) || note.start != Some(start) { continue; }
        if x > clip.right() - 14.0 { break; }
        let color = sticky_color(note.color);
        let open_id = egui::Id::new(("sticky_open", index));
        let open = ui.data(|d| d.get_temp::<bool>(open_id)).unwrap_or(false) && room >= 30.0;
        let text = if note.text.trim().is_empty() { "Пустой стикер".to_string() } else { note.text.clone() };
        let ink = Color32::from_rgb(40, 34, 20);
        if open {
            let width = (clip.right() - 4.0 - x).min(190.0).max(60.0);
            let height = room.min(84.0);
            let card = Rect::from_min_size(pos2(x, top), vec2(width, height));
            painter.rect_filled(card.translate(vec2(1.0, 2.0)), 5.0, Color32::from_black_alpha(80));
            painter.rect_filled(card, 5.0, color);
            let galley = painter.layout(text, FontId::proportional(11.5), ink, width - 10.0);
            painter.with_clip_rect(card.shrink2(vec2(0.0, 1.0)).intersect(painter.clip_rect()))
                .galley(card.min + vec2(5.0, 15.0), galley, ink);
            let head = Rect::from_min_size(card.min, vec2(width - 28.0, 14.0));
            let pencil = Rect::from_min_size(pos2(card.right() - 26.0, card.top()), vec2(26.0, 14.0));
            painter.add(egui::Shape::convex_polygon(vec![card.min + vec2(5.0, 10.0), card.min + vec2(11.0, 10.0), card.min + vec2(8.0, 5.0)], ink.gamma_multiply(0.7), Stroke::NONE));
            if width > 100.0 { painter.text(card.min + vec2(15.0, 2.0), Align2::LEFT_TOP, "свернуть", FontId::proportional(9.5), ink.gamma_multiply(0.7)); }
            painter.text(pencil.center(), Align2::CENTER_CENTER, "ред.", FontId::proportional(9.5), ink);
            if ui.interact(head, open_id.with("fold"), Sense::click()).clicked() { ui.data_mut(|d| d.insert_temp(open_id, false)); }
            if ui.interact(pencil, open_id.with("edit"), Sense::click()).on_hover_text("Править в «Заметках»").clicked() {
                ui.data_mut(|d| { d.insert_temp(egui::Id::new(OPEN), true); d.insert_temp(egui::Id::new(FOCUS), index); });
            }
            x += width + 4.0;
        } else {
            let label: String = text.lines().next().unwrap_or("").chars().take(14).collect();
            let galley = painter.layout_no_wrap(label, FontId::proportional(10.5), ink);
            let width = (galley.size().x + 22.0).min(clip.right() - 4.0 - x).max(22.0);
            let chip = Rect::from_min_size(pos2(x, top), vec2(width, 16.0));
            let response = ui.interact(chip, open_id.with("chip"), Sense::click());
            let lift = if response.hovered() { -1.0 } else { 0.0 };
            let chip = chip.translate(vec2(0.0, lift));
            painter.rect_filled(chip.translate(vec2(0.0, 1.5)), 8.0, Color32::from_black_alpha(70));
            painter.rect_filled(chip, 8.0, color);
            painter.add(egui::Shape::convex_polygon(vec![chip.left_center() + vec2(5.0, -2.5), chip.left_center() + vec2(11.0, -2.5), chip.left_center() + vec2(8.0, 2.5)], ink.gamma_multiply(0.7), Stroke::NONE));
            painter.galley(pos2(chip.left() + 16.0, chip.center().y - galley.size().y / 2.0), galley, ink);
            if response.clicked() { ui.data_mut(|d| d.insert_temp(open_id, true)); }
            response.on_hover_text("Нажми, чтобы раскрыть");
            x += width + 4.0;
        }
    }
}

impl WinteriaApp {
    /// The dock button.
    pub(super) fn album_notes_button(&mut self, ui: &mut Ui) {
        let id = egui::Id::new(OPEN);
        let open = ui.data(|d| d.get_temp::<bool>(id)).unwrap_or(false);
        let count = self.project.stickies.len();
        let tip = if count > 0 { format!("Заметки и стикеры · {count}") } else { "Заметки и стикеры".to_string() };
        if studio_icon(ui, 34.0, Icon::Note, open, &tip).clicked() {
            ui.data_mut(|d| d.insert_temp(id, !open));
        }
    }

    /// The notepad + stickers menu over the dock.
    pub(super) fn album_notes_panel(&mut self, ctx: &egui::Context) {
        let open_id = egui::Id::new(OPEN);
        if !ctx.data(|d| d.get_temp::<bool>(open_id)).unwrap_or(false) { return; }
        let tab: u8 = ctx.data(|d| d.get_temp(egui::Id::new(TAB))).unwrap_or(0);
        let focus: Option<usize> = ctx.data(|d| d.get_temp(egui::Id::new(FOCUS)));
        let target: u8 = ctx.data(|d| d.get_temp(egui::Id::new(TARGET))).unwrap_or(1);
        let new_color: u8 = ctx.data(|d| d.get_temp(egui::Id::new(NEW_COLOR))).unwrap_or(0);
        let lane = self.arr.sel_lane.min(self.project.arrangement.tracks.len().saturating_sub(1));
        let lane_name = self.project.arrangement.tracks.get(lane).map(|t| t.name.clone()).unwrap_or_default();
        let clip = self.arr.sel_clip.and_then(|i| self.project.arrangement.clips.get(i)).map(|c| (c.lane, c.start));
        let (mut set_tab, mut set_target, mut set_color) = (tab, target, new_color);
        let (mut add, mut remove, mut glue, mut close) = (false, None::<usize>, None::<(usize, u8)>, false);
        let mut cycle = None::<usize>;
        let names: Vec<String> = self.project.arrangement.tracks.iter().map(|t| t.name.clone()).collect();
        let mut clear_focus = false;

        ctx.request_repaint();
        // a modal in the middle of the window: the rest is dimmed, a click on it (or Esc) closes the notes
        let screen = ctx.screen_rect();
        let backdrop = egui::Area::new(egui::Id::new("album_notes_backdrop")).order(egui::Order::Foreground)
            .fixed_pos(screen.min).show(ctx, |ui| {
                let (rect, response) = ui.allocate_exact_size(screen.size(), Sense::click());
                ui.painter().rect_filled(rect, 0.0, Color32::from_black_alpha(110));
                response.clicked()
            }).inner;
        if backdrop || ctx.input(|i| i.key_pressed(egui::Key::Escape)) { close = true; }
        // the window stays above its backdrop (a click on the backdrop last time would raise the backdrop)
        ctx.move_to_top(egui::LayerId::new(egui::Order::Foreground, egui::Id::new("album_notes_area")));
        // the sticker list scrolls so the window always fits the screen
        let list_height = (screen.height() - 330.0).clamp(120.0, 420.0);
        egui::Area::new(egui::Id::new("album_notes_area")).order(egui::Order::Foreground)
            .anchor(Align2::CENTER_CENTER, vec2(0.0, 0.0)).show(ctx, |ui| {
            Frame::none().fill(surface_fill()).stroke(Stroke::new(1.0, Color32::from_white_alpha(28))).rounding(12.0)
                .inner_margin(Margin::same(12.0)).shadow(egui::epaint::Shadow { offset: vec2(0.0, 6.0), blur: 24.0, spread: 0.0, color: Color32::from_black_alpha(120) }).show(ui, |ui| {
                ui.set_width(340.0);
                mobile_visuals(ui);
                ui.horizontal(|ui| {
                    ui.label(RichText::new("Заметки").size(fs(17.0)).strong().color(ink()));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.button("Закрыть").clicked() { close = true; }
                    });
                });
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    for (index, name) in ["Стикеры", "Блокнот"].into_iter().enumerate() {
                        if ui.selectable_label(tab == index as u8, name).clicked() { set_tab = index as u8; }
                    }
                });
                ui.add_space(6.0);
                if tab == 1 {
                    ui.add(egui::TextEdit::multiline(&mut self.project.notepad).desired_width(f32::INFINITY).desired_rows(14)
                        .hint_text("Блокнот проекта: идеи, текст, список дел…"));
                    return;
                }
                // new sticker: colour and where it gets glued
                ui.horizontal(|ui| {
                    for (index, _) in STICKY_COLORS.iter().enumerate() {
                        let (rect, response) = ui.allocate_exact_size(vec2(22.0, 22.0), Sense::click());
                        ui.painter().circle_filled(rect.center(), 8.0, sticky_color(index as u8));
                        if new_color == index as u8 { ui.painter().circle_stroke(rect.center(), 10.5, Stroke::new(1.6, ink())); }
                        if response.clicked() { set_color = index as u8; }
                    }
                });
                ui.horizontal_wrapped(|ui| {
                    if ui.selectable_label(target == 0, "Свободный").clicked() { set_target = 0; }
                    if ui.selectable_label(target == 1, format!("На дорожку · {lane_name}")).clicked() { set_target = 1; }
                    if clip.is_some() && ui.selectable_label(target == 2, "На выбранный клип").clicked() { set_target = 2; }
                });
                if ui.add_sized([ui.available_width(), 34.0], egui::Button::new("+ Новый стикер")).clicked() { add = true; }
                ui.add_space(6.0);
                if self.project.stickies.is_empty() {
                    ui.label(RichText::new("Стикеров нет. Создай и приклей к дорожке или клипу, он засветится там маленьким виджетом.").color(muted()).size(fs(12.0)));
                }
                egui::ScrollArea::vertical().max_height(list_height).show(ui, |ui| {
                    ui.set_width(316.0);
                    for index in 0..self.project.stickies.len() {
                        let color = sticky_color(self.project.stickies[index].color);
                        let (lane_of, start_of) = (self.project.stickies[index].lane, self.project.stickies[index].start);
                        let place = match (lane_of, start_of) {
                            (None, _) => "свободный".to_string(),
                            (Some(l), None) => format!("на дорожке {}", names.get(l).cloned().unwrap_or_default()),
                            (Some(l), Some(_)) => format!("на клипе · {}", names.get(l).cloned().unwrap_or_default()),
                        };
                        let frame = Frame::none().fill(color.gamma_multiply(0.92)).rounding(8.0).inner_margin(Margin::same(8.0))
                            .stroke(if focus == Some(index) { Stroke::new(2.0, Color32::WHITE) } else { Stroke::NONE });
                        let shown = frame.show(ui, |ui| {
                            ui.visuals_mut().override_text_color = Some(Color32::from_rgb(40, 34, 20));
                            let edit = ui.add(egui::TextEdit::multiline(&mut self.project.stickies[index].text).desired_width(290.0)
                                .desired_rows(2).frame(false).hint_text("Текст стикера"));
                            if focus == Some(index) { edit.request_focus(); clear_focus = true; }
                            ui.label(RichText::new(place).small());
                            ui.horizontal_wrapped(|ui| {
                                if ui.small_button("Цвет").clicked() { cycle = Some(index); }
                                if ui.small_button("На дорожку").clicked() { glue = Some((index, 1)); }
                                if clip.is_some() && ui.small_button("На клип").clicked() { glue = Some((index, 2)); }
                                if lane_of.is_some() && ui.small_button("Снять").clicked() { glue = Some((index, 0)); }
                                if ui.small_button("Удалить").clicked() { remove = Some(index); }
                            });
                        });
                        let _ = shown;
                        ui.add_space(6.0);
                    }
                });
            });
        });

        ctx.data_mut(|d| {
            d.insert_temp(egui::Id::new(TAB), set_tab);
            d.insert_temp(egui::Id::new(TARGET), set_target);
            d.insert_temp(egui::Id::new(NEW_COLOR), set_color);
            if clear_focus { d.remove::<usize>(egui::Id::new(FOCUS)); }
            if close { d.insert_temp(open_id, false); }
        });
        let stickies = &mut self.project.stickies;
        if add {
            let (lane_to, start_to) = match set_target {
                1 => (Some(lane), None),
                2 => clip.map_or((Some(lane), None), |(l, s)| (Some(l), Some(s))),
                _ => (None, None),
            };
            stickies.push(Sticky { text: String::new(), color: set_color, lane: lane_to, start: start_to });
            let index = stickies.len() - 1;
            ctx.data_mut(|d| d.insert_temp(egui::Id::new(FOCUS), index));
        }
        if let Some(index) = cycle { if let Some(n) = stickies.get_mut(index) { n.color = (n.color + 1) % STICKY_COLORS.len() as u8; } }
        if let Some((index, to)) = glue {
            if let Some(n) = stickies.get_mut(index) {
                match to {
                    1 => { n.lane = Some(lane); n.start = None; }
                    2 => if let Some((l, s)) = clip { n.lane = Some(l); n.start = Some(s); },
                    _ => { n.lane = None; n.start = None; }
                }
            }
        }
        if let Some(index) = remove { if index < stickies.len() { stickies.remove(index); } }
    }
}
