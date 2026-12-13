//! Right sidebar of the PC workspace: the main arrangement and the patterns inside it.
use super::*;

#[derive(Clone, Copy)]
enum Action { Open(usize), OpenMain, Send(usize), New, Duplicate(usize), Delete(usize), Rename(usize) }

/// A list row drawn like the browser's: a tint of its colour and a stripe on the left.
fn row_card(p: &egui::Painter, row: Rect, color: Color32, current: bool, hovered: bool) -> Rect {
    let body = row.shrink2(vec2(0.0, 2.0));
    let strength = if current { 0.34 } else if hovered { 0.25 } else { 0.16 };
    p.rect_filled(body, rr(7.0), tint(card_fill(), color, strength));
    p.rect_filled(Rect::from_min_size(body.min, vec2(4.0, body.height())), 2.0, color);
    if current { p.rect_stroke(body, rr(7.0), Stroke::new(1.0, p_accent())); }
    body
}

impl VinteriaApp {
    pub(super) fn album_patterns_panel(&mut self, ctx: &egui::Context) {
        let folded_id = egui::Id::new("album_patterns_folded");
        let rename_id = egui::Id::new("album_patterns_rename");
        let mut folded = ctx.data(|d| d.get_temp::<bool>(folded_id)).unwrap_or(false);
        let mut renaming = ctx.data(|d| d.get_temp::<usize>(rename_id));
        let mut action = None;
        // until it is chosen by hand, a narrow window starts with the sidebar folded so the top bar keeps its tools
        let hidden_id = egui::Id::new("album_patterns_hidden");
        let hidden = ctx.data(|d| d.get_temp::<bool>(hidden_id)).unwrap_or(ctx.screen_rect().width() < 1400.0);
        if hidden {
            egui::SidePanel::right("album_patterns_strip").exact_width(34.0).resizable(false)
                .frame(Frame::none().fill(bar_fill()).inner_margin(Margin::symmetric(3.0, 10.0))).show(ctx, |ui| {
                    mobile_visuals(ui);
                    if ui.add(egui::Button::new(RichText::new("‹").size(fs(18.0))).min_size(vec2(28.0, 30.0)))
                        .on_hover_text("Показать паттерны").clicked() {
                        ctx.data_mut(|d| d.insert_temp(hidden_id, false));
                    }
                });
            return;
        }
        egui::SidePanel::right("album_patterns_panel").exact_width(250.0).resizable(false)
            .frame(Frame::none().fill(bar_fill()).inner_margin(10.0)).show(ctx, |ui| {
                mobile_visuals(ui);
                // first, so the patterns get what is left above it
                self.album_mixer_dock(ui);
                // the title line is as high as the top bar beside it
                let top = ui.cursor().top();
                ui.allocate_ui_with_layout(vec2(ui.available_width(), 30.0), egui::Layout::left_to_right(egui::Align::Center), |ui| {
                    ui.label(RichText::new("Паттерны").size(fs(18.0)).strong().color(ink()));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.add(egui::Button::new(RichText::new("›").size(fs(18.0))).min_size(vec2(28.0, 28.0)))
                            .on_hover_text("Свернуть панель").clicked() {
                            ctx.data_mut(|d| d.insert_temp(hidden_id, true));
                        }
                    });
                });
                ui.painter().hline(ui.clip_rect().x_range(), top + 39.5, Stroke::new(1.0, surface_edge()));
                ui.add_space(12.0);
                let count = self.project.pattern_count();
                let main_open = self.project.scenes.get(self.project.active_scene).is_some_and(|scene| scene.main);
                // the same list head as in the browser
                ui.horizontal(|ui| {
                    ui.label(RichText::new(ru("Name")).size(fs(11.0)).color(muted()));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.label(RichText::new(count.to_string()).size(fs(11.0)).color(muted()));
                    });
                });
                ui.spacing_mut().item_spacing.y = 0.0;
                // the main arrangement: everything else lives inside it
                let (rect, hit) = ui.allocate_exact_size(vec2(ui.available_width(), 40.0), Sense::click());
                let p = ui.painter();
                let body = row_card(p, rect, p_accent(), main_open, hit.hovered());
                let c = pos2(body.left() + 17.0, body.center().y);
                let arrow = if folded { [vec2(-3.0, -5.0), vec2(4.0, 0.0), vec2(-3.0, 5.0)] } else { [vec2(-5.0, -3.0), vec2(5.0, -3.0), vec2(0.0, 4.0)] };
                p.add(Shape::convex_polygon(arrow.map(|offset| c + offset).to_vec(), muted(), Stroke::NONE));
                playlist_label(p, Rect::from_min_max(pos2(body.left() + 30.0, body.top()), body.max), body.center().y,
                    "Основная аранжировка", ink());
                // the arrow folds the list, the rest of the row opens the arrangement
                if hit.clicked() {
                    if hit.interact_pointer_pos().is_some_and(|at| at.x < rect.left() + 30.0) { folded = !folded; }
                    else if !main_open { action = Some(Action::OpenMain); }
                }
                egui::ScrollArea::vertical().id_salt("album_patterns_list").auto_shrink([false, true])
                    .max_height((ui.available_height() - 48.0).max(60.0)).show(ui, |ui| {
                        if folded { return; }
                        ui.spacing_mut().item_spacing.y = 0.0;
                        let mut number = 0;
                        for index in 0..self.project.scenes.len() {
                            if self.project.scenes[index].main { continue; }
                            let current = index == self.project.active_scene;
                            let (row, hit) = ui.allocate_exact_size(vec2(ui.available_width(), 44.0), Sense::click());
                            let color = lane_col(number);
                            number += 1;
                            // indented: the patterns live inside the arrangement above
                            let inset = Rect::from_min_max(pos2(row.left() + 14.0, row.top()), row.max);
                            let card = row_card(ui.painter(), inset, color, current, hit.hovered());
                            // the live arrangement belongs to the open pattern, its slot in the list is empty
                            let arrangement = if current { &self.project.arrangement } else { &self.project.scenes[index].arrangement };
                            let bars = arrangement.clips.iter().map(|clip| clip.end_tick()).max().unwrap_or(0).div_ceil(TICKS_PER_BAR);
                            let info = format!("{} дор. · {} кл. · {bars} такт.", arrangement.tracks.len(), arrangement.clips.len());
                            let text = Rect::from_min_max(card.min + vec2(12.0, 0.0), card.max - vec2(62.0, 0.0));
                            if renaming == Some(index) {
                                let field = Rect::from_min_max(card.min + vec2(10.0, 4.0), pos2(text.right(), card.top() + 22.0));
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
                                fit_label(ui.painter(), text, card.top() + 13.0, &self.project.scenes[index].name, ink(), fs(12.0));
                            }
                            fit_label(ui.painter(), text, card.top() + 29.0, &info, muted(), fs(10.0));
                            let more = Rect::from_min_size(pos2(card.right() - 30.0, card.top() + 4.0), vec2(28.0, 32.0));
                            let button = ui.interact(more, hit.id.with("more"), Sense::click()).on_hover_text("Опции паттерна");
                            for offset in [-5.0, 0.0, 5.0] {
                                ui.painter().circle_filled(more.center() + vec2(offset, 0.0), 1.5, if button.hovered() { ink() } else { muted() });
                            }
                            let send = more.translate(vec2(-28.0, 0.0));
                            let send_hit = ui.interact(send, hit.id.with("send"), Sense::click()).on_hover_text("Отправить в аранжировку");
                            let (c, stroke) = (send.center(), Stroke::new(1.8, if send_hit.hovered() { p_accent() } else { ink() }));
                            // an arrow up and to the right
                            ui.painter().line_segment([c + vec2(-5.0, 5.0), c + vec2(5.0, -5.0)], stroke);
                            ui.painter().line_segment([c + vec2(-2.0, -5.0), c + vec2(5.0, -5.0)], stroke);
                            ui.painter().line_segment([c + vec2(5.0, -5.0), c + vec2(5.0, 2.0)], stroke);
                            if send_hit.clicked() { action = Some(Action::Send(index)); }
                            let menu_id = hit.id.with("menu");
                            if button.clicked() || hit.secondary_clicked() { ui.memory_mut(|m| m.toggle_popup(menu_id)); }
                            egui::popup::popup_below_widget(ui, menu_id, &button, egui::PopupCloseBehavior::CloseOnClick, |ui| {
                                ui.set_min_width(210.0);
                                if ui.button("Отправить в аранжировку").clicked() { action = Some(Action::Send(index)); }
                                if ui.button("Переименовать").clicked() { action = Some(Action::Rename(index)); }
                                if ui.button("Дублировать").clicked() { action = Some(Action::Duplicate(index)); }
                                if ui.add_enabled(count > 1, egui::Button::new("Удалить")).clicked() { action = Some(Action::Delete(index)); }
                            });
                            if hit.double_clicked() {
                                action = Some(Action::Rename(index));
                            } else if hit.clicked() && !current && !button.clicked() && !send_hit.clicked() {
                                action = Some(Action::Open(index));
                            }
                        }
                    });
                ui.add_space(8.0);
                // shaped like the browser's category chips
                let new = egui::Button::new(RichText::new("+  Новый паттерн").size(fs(12.0)).color(ink()))
                    .fill(Color32::TRANSPARENT).stroke(Stroke::new(1.0, outline())).rounding(rr(13.0))
                    .min_size(vec2(ui.available_width(), 28.0));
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
        });
    }

    fn album_pattern_action(&mut self, ctx: &egui::Context, action: Action) {
        self.m_playlist_undo_step();
        if let Action::Send(index) = action {
            let name = self.project.scenes.get(index).map(|scene| scene.name.clone()).unwrap_or_default();
            match self.project.send_to_arrangement(index) {
                Ok(bar) => {
                    self.arr.msg = format!("«{name}» в аранжировке с такта {}", bar + 1);
                    self.publish_edits();
                }
                Err(error) => self.arr.msg = error,
            }
            return;
        }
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
            Action::OpenMain => self.project.open_main(),
            Action::Send(_) => {}
            Action::New => {
                self.project.new_scene();
                let number = self.project.pattern_count();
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
