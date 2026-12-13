//! Right sidebar of the PC workspace: the main arrangement and the patterns inside it.
use super::*;

const PANEL_OPEN: &str = "album_patterns_open";

#[derive(Clone, Copy)]
enum Action { Open(usize), New, Duplicate(usize), Delete(usize), Rename(usize) }

/// Opens the sidebar, or closes it when it is already open.
pub(super) fn toggle_patterns(ctx: &egui::Context) {
    let id = egui::Id::new(PANEL_OPEN);
    let open = ctx.data(|d| d.get_temp::<bool>(id)).unwrap_or(false);
    ctx.data_mut(|d| d.insert_temp(id, !open));
}

pub(super) fn patterns_open(ctx: &egui::Context) -> bool {
    ctx.data(|d| d.get_temp::<bool>(egui::Id::new(PANEL_OPEN))).unwrap_or(false)
}

impl VinteriaApp {
    pub(super) fn album_patterns_panel(&mut self, ctx: &egui::Context) {
        if !patterns_open(ctx) { return; }
        let folded_id = egui::Id::new("album_patterns_folded");
        let rename_id = egui::Id::new("album_patterns_rename");
        let mut folded = ctx.data(|d| d.get_temp::<bool>(folded_id)).unwrap_or(false);
        let mut renaming = ctx.data(|d| d.get_temp::<usize>(rename_id));
        let mut action = None;
        let mut close = false;
        egui::SidePanel::right("album_patterns_panel").exact_width(280.0).resizable(false)
            .frame(Frame::none().fill(surface_fill()).inner_margin(10.0)).show(ctx, |ui| {
                mobile_visuals(ui);
                // the title line is as high as the top bar beside it
                let top = ui.cursor().top();
                ui.allocate_ui_with_layout(vec2(ui.available_width(), 30.0), egui::Layout::left_to_right(egui::Align::Center), |ui| {
                    ui.label(RichText::new("Паттерны").size(fs(18.0)).strong().color(ink()));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| close = close_button(ui));
                });
                ui.painter().hline(ui.clip_rect().x_range(), top + 39.5, Stroke::new(1.0, surface_edge()));
                ui.add_space(12.0);
                let count = self.project.scenes.len();
                // the main arrangement: everything else lives inside it
                let (rect, hit) = ui.allocate_exact_size(vec2(ui.available_width(), 40.0), Sense::click());
                let p = ui.painter();
                p.rect_filled(rect, rr(8.0), card_fill());
                p.rect_stroke(rect, rr(8.0), Stroke::new(1.0, surface_edge()));
                let c = pos2(rect.left() + 16.0, rect.center().y);
                let arrow = if folded { [vec2(-3.0, -5.0), vec2(4.0, 0.0), vec2(-3.0, 5.0)] } else { [vec2(-5.0, -3.0), vec2(5.0, -3.0), vec2(0.0, 4.0)] };
                p.add(Shape::convex_polygon(arrow.map(|offset| c + offset).to_vec(), muted(), Stroke::NONE));
                p.text(pos2(rect.left() + 30.0, rect.center().y), Align2::LEFT_CENTER, "Основная аранжировка", FontId::proportional(fs(13.0)), ink());
                p.text(pos2(rect.right() - 10.0, rect.center().y), Align2::RIGHT_CENTER, count.to_string(), FontId::proportional(fs(12.0)), muted());
                if hit.clicked() { folded = !folded; }
                ui.add_space(4.0);
                egui::ScrollArea::vertical().id_salt("album_patterns_list").auto_shrink([false, true])
                    .max_height((ui.available_height() - 48.0).max(60.0)).show(ui, |ui| {
                        if folded { return; }
                        ui.spacing_mut().item_spacing.y = 4.0;
                        let mut guide = None::<(f32, f32)>;
                        for index in 0..count {
                            let current = index == self.project.active_scene;
                            let (row, hit) = ui.allocate_exact_size(vec2(ui.available_width(), 48.0), Sense::click());
                            let card = Rect::from_min_max(pos2(row.left() + 22.0, row.top()), row.max);
                            let color = lane_col(index);
                            let p = ui.painter();
                            p.hline(row.left() + 10.0..=card.left(), card.center().y, Stroke::new(1.0, surface_edge()));
                            guide = Some((guide.map_or(row.top() - 4.0, |g| g.0), card.center().y));
                            let strength = if current { 0.34 } else if hit.hovered() { 0.24 } else { 0.14 };
                            p.rect_filled(card, rr(7.0), tint(card_fill(), color, strength));
                            p.rect_filled(Rect::from_min_size(card.min, vec2(4.0, card.height())), 2.0, color);
                            if current { p.rect_stroke(card, rr(7.0), Stroke::new(1.5, p_accent())); }
                            // the live arrangement belongs to the open pattern, its slot in the list is empty
                            let arrangement = if current { &self.project.arrangement } else { &self.project.scenes[index].arrangement };
                            let bars = arrangement.clips.iter().map(|clip| clip.end_tick()).max().unwrap_or(0).div_ceil(TICKS_PER_BAR);
                            let info = format!("дорожек: {} · клипов: {} · тактов: {bars}", arrangement.tracks.len(), arrangement.clips.len());
                            let text = Rect::from_min_max(card.min + vec2(12.0, 0.0), card.max - vec2(34.0, 0.0));
                            if renaming == Some(index) {
                                let field = Rect::from_min_max(card.min + vec2(10.0, 4.0), pos2(text.right(), card.top() + 26.0));
                                // a child Ui: the field must not move the rows below it
                                let mut child = ui.new_child(egui::UiBuilder::new().id_salt("album_pattern_name").max_rect(field));
                                let edit = child.add(egui::TextEdit::singleline(&mut self.project.scenes[index].name)
                                    .id(egui::Id::new("album_pattern_name_field")).desired_width(field.width()));
                                if edit.lost_focus() {
                                    renaming = None;
                                } else if !edit.has_focus() {
                                    edit.request_focus();
                                }
                            } else {
                                fit_label(ui.painter(), text, card.top() + 16.0, &self.project.scenes[index].name, ink(), fs(13.0));
                            }
                            fit_label(ui.painter(), text, card.top() + 34.0, &info, muted(), fs(10.0));
                            let more = Rect::from_min_size(pos2(card.right() - 32.0, card.top() + 8.0), vec2(28.0, 32.0));
                            let button = ui.interact(more, hit.id.with("more"), Sense::click()).on_hover_text("Опции паттерна");
                            for offset in [-5.0, 0.0, 5.0] {
                                ui.painter().circle_filled(more.center() + vec2(offset, 0.0), 1.5, if button.hovered() { ink() } else { muted() });
                            }
                            let menu_id = hit.id.with("menu");
                            if button.clicked() || hit.secondary_clicked() { ui.memory_mut(|m| m.toggle_popup(menu_id)); }
                            egui::popup::popup_below_widget(ui, menu_id, &button, egui::PopupCloseBehavior::CloseOnClick, |ui| {
                                ui.set_min_width(170.0);
                                if ui.button("Переименовать").clicked() { action = Some(Action::Rename(index)); }
                                if ui.button("Дублировать").clicked() { action = Some(Action::Duplicate(index)); }
                                if ui.add_enabled(count > 1, egui::Button::new("Удалить")).clicked() { action = Some(Action::Delete(index)); }
                            });
                            if hit.double_clicked() {
                                action = Some(Action::Rename(index));
                            } else if hit.clicked() && !current && !button.clicked() {
                                action = Some(Action::Open(index));
                            }
                        }
                        if let Some((from, to)) = guide {
                            ui.painter().vline(ui.min_rect().left() + 10.0, from..=to, Stroke::new(1.0, surface_edge()));
                        }
                    });
                ui.add_space(8.0);
                let new = egui::Button::new(RichText::new("+  Новый паттерн").color(on_accent())).fill(p_accent())
                    .min_size(vec2(ui.available_width(), 34.0));
                if ui.add(new).clicked() { action = Some(Action::New); folded = false; }
            });
        if let Some(Action::Rename(index)) = action {
            self.m_playlist_undo_step();
            renaming = Some(index);
        } else if let Some(action) = action {
            renaming = None;
            self.album_pattern_action(ctx, action);
        }
        ctx.data_mut(|d| {
            d.insert_temp(folded_id, folded);
            match renaming { Some(index) => d.insert_temp(rename_id, index), None => d.remove::<usize>(rename_id) }
            if close { d.insert_temp(egui::Id::new(PANEL_OPEN), false); }
        });
    }

    fn album_pattern_action(&mut self, ctx: &egui::Context, action: Action) {
        self.m_playlist_undo_step();
        // deleting another pattern leaves the open one alone, and it keeps playing
        if let Action::Delete(index) = action {
            if index != self.project.active_scene && index < self.project.scenes.len() {
                self.project.scenes.remove(index);
                if index < self.project.active_scene { self.project.active_scene -= 1; }
                self.publish_edits();
                return;
            }
        }
        self.m_stop(ctx);
        match action {
            Action::Open(index) => self.project.switch_scene(index),
            Action::New => {
                self.project.new_scene();
                let number = self.project.scenes.len();
                self.project.scenes[self.project.active_scene].name = format!("Паттерн {number}");
            }
            Action::Duplicate(index) => { self.project.switch_scene(index); self.project.duplicate_scene(); }
            Action::Delete(_) => self.project.delete_scene(),
            Action::Rename(_) => {}
        }
        self.arr.sel_lane = 0;
        self.arr.sel_clip = None;
        self.arr.sel.clear();
        self.m_sec = SEC_PLAYLIST;
        ctx.data_mut(|d| {
            d.remove::<usize>(egui::Id::new("m_clip_sheet_selection"));
            d.remove::<bool>(egui::Id::new("m_track_sheet_open"));
            d.insert_temp(egui::Id::new("playlist_return_to_start"), true);
        });
        self.publish_edits();
    }
}
