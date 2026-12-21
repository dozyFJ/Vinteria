//! "История действий" under the browser: every undo step as a readable row, a click returns to that moment.
use super::*;
use crate::project::Project;

/// What turned `before` into `after`, in a few words. Undo keeps only snapshots, so the name comes from comparing them.
fn describe(before: &Project, after: &Project) -> String {
    let scene_name = |project: &Project, index: usize| project.scenes.get(index).map(|s| s.name.clone()).unwrap_or_default();
    if after.scenes.len() > before.scenes.len() {
        // the first pattern sent to the arrangement makes the arrangement itself
        if after.scenes.last().is_some_and(|scene| scene.main) { return "Паттерн отправлен в аранжировку".into(); }
        return format!("Новый паттерн «{}»", scene_name(after, after.scenes.len() - 1));
    }
    if after.scenes.len() < before.scenes.len() { return "Паттерн удалён".into(); }
    if after.active_scene != before.active_scene { return format!("Открыт «{}»", scene_name(after, after.active_scene)); }
    for (old, new) in before.scenes.iter().zip(&after.scenes) {
        if old.name != new.name { return format!("Переименован в «{}»", new.name); }
        if new.arrangement.clips.len() > old.arrangement.clips.len() { return "Паттерн отправлен в аранжировку".into(); }
    }
    let (a, b) = (&before.arrangement, &after.arrangement);
    let track = |lane: usize| b.tracks.get(lane).or_else(|| a.tracks.get(lane)).map_or("", |t| t.name.as_str()).to_owned();
    if b.tracks.len() > a.tracks.len() { return format!("Новая дорожка «{}»", track(b.tracks.len() - 1)); }
    if b.tracks.len() < a.tracks.len() { return "Дорожка удалена".into(); }
    for (lane, (old, new)) in a.tracks.iter().zip(&b.tracks).enumerate() {
        if old.mute != new.mute { return format!("{}: {}", if new.mute { "Выключен" } else { "Включён" }, track(lane)); }
        if old.solo != new.solo { return format!("{}: {}", if new.solo { "Соло" } else { "Соло снято" }, track(lane)); }
        if old.volume != new.volume { return format!("Громкость {}: {:.0}%", track(lane), new.volume * 100.0); }
        if old.name != new.name { return format!("Дорожка «{}»", new.name); }
        if old.auto_vol != new.auto_vol { return format!("Автоматизация громкости · {}", track(lane)); }
        if old.fx_automation != new.fx_automation { return format!("Автоматизация эффекта · {}", track(lane)); }
    }
    let count = b.clips.len() as i64 - a.clips.len() as i64;
    if count != 0 {
        // the first clip that the other side does not have names the track
        let (more, less) = if count > 0 { (b, a) } else { (a, b) };
        let lane = more.clips.iter().find(|clip| !less.clips.contains(clip)).map_or(0, |clip| clip.lane);
        return match count {
            1 => format!("Добавлен клип · {}", track(lane)),
            -1 => format!("Удалён клип · {}", track(lane)),
            n if n > 0 => format!("Добавлено клипов: {n}"),
            n => format!("Удалено клипов: {}", -n),
        };
    }
    if let Some((old, new)) = a.clips.iter().zip(&b.clips).find(|(old, new)| old != new) {
        let what = if old.start != new.start || old.lane != new.lane { "Клип перемещён" }
            else if old.len != new.len { "Длина клипа" } else { "Клип изменён" };
        return format!("{what} · {}", track(new.lane));
    }
    for (old, new) in before.channels.iter().zip(&after.channels) {
        if old.mute != new.mute { return format!("{}: {}", if new.mute { "Выключен канал" } else { "Включён канал" }, new.name); }
        if old.solo != new.solo { return format!("{}: {}", if new.solo { "Соло" } else { "Соло снято" }, new.name); }
        if old.volume != new.volume { return format!("Фейдер {}: {:.0}%", new.name, new.volume * 100.0); }
        if old.pan != new.pan { return format!("Панорама {}", new.name); }
    }
    for (old, new) in before.patterns.iter().zip(&after.patterns) {
        if old.notes != new.notes {
            let what = if new.notes.len() > old.notes.len() { "Ноты добавлены" }
                else if new.notes.len() < old.notes.len() { "Ноты удалены" } else { "Ноты изменены" };
            return format!("{what} · {}", new.name);
        }
        if old.drums != new.drums { return format!("Ударные · {}", new.name); }
    }
    if before.insert_fx != after.insert_fx || before.master_chain != after.master_chain { return "Эффекты".into(); }
    if before.bpm != after.bpm { return format!("Темп {:.0} → {:.0}", before.bpm, after.bpm); }
    if before.master_volume != after.master_volume { return "Громкость мастера".into(); }
    if (before.loop_on, before.loop_start, before.loop_bars, before.loop_ticks)
        != (after.loop_on, after.loop_start, after.loop_bars, after.loop_ticks) { return "Петля".into(); }
    if a.tracks != b.tracks { return "Настройки дорожки".into(); }
    "Изменение проекта".into()
}

impl WinteriaApp {
    /// The block at the bottom of the left sidebar.
    pub(in crate::ui::mobile) fn album_history_block(&mut self, ui: &mut Ui) {
        // a click on the title folds the history away and leaves the room to the browser
        let fold_id = egui::Id::new("album_history_folded");
        // Ctrl+H opens and closes the history with its restore points (in the Piano Roll Ctrl+H stays humanize)
        if !roll_ui::roll_has_focus(ui.ctx()) && !ui.ctx().wants_keyboard_input()
            && ui.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::H)) {
            let was = ui.data(|d| d.get_temp::<bool>(fold_id)).unwrap_or(true);
            ui.data_mut(|d| d.insert_temp(fold_id, !was));
        }
        let folded = ui.data(|d| d.get_temp::<bool>(fold_id)).unwrap_or(true);
        // restore points read from disk at most every 2 seconds, and only while the history is open
        let points_id = egui::Id::new("album_history_points");
        let now_s = ui.input(|i| i.time);
        let mut points: Vec<(u64, std::path::PathBuf)> = Vec::new();
        if !folded {
            let cached = ui.data(|d| d.get_temp::<(f64, Vec<(u64, std::path::PathBuf)>)>(points_id));
            points = match cached {
                Some((at, list)) if now_s - at < 2.0 => list,
                _ => { let list = self.checkpoints(); ui.data_mut(|d| d.insert_temp(points_id, (now_s, list.clone()))); list }
            };
        }
        let mut restore = None;
        let mut point_now = false;
        let height = if folded { 34.0 } else { (ui.ctx().screen_rect().height() * 0.28).clamp(150.0, 300.0) };
        let mut jump = None;
        egui::TopBottomPanel::bottom("album_history").exact_height(height).resizable(false)
            .show_separator_line(false).frame(Frame::none()).show_inside(ui, |ui| {
                let top = ui.cursor().top();
                ui.painter().hline(ui.clip_rect().x_range(), top, Stroke::new(1.0, surface_edge()));
                ui.add_space(8.0);
                let (title, hit) = ui.allocate_exact_size(vec2(ui.available_width(), 20.0), Sense::click());
                ui.painter().rect_filled(Rect::from_center_size(title.left_center() + vec2(2.0, 0.0), vec2(4.0, 16.0)), 2.0, p_accent());
                ui.painter().text(title.left_center() + vec2(12.0, 0.0), Align2::LEFT_CENTER, "История действий", FontId::proportional(fs(14.0)), ink());
                let c = pos2(title.right() - 10.0, title.center().y);
                let arrow = if folded { [vec2(-5.0, 2.5), vec2(0.0, -3.5), vec2(5.0, 2.5)] } else { [vec2(-5.0, -2.5), vec2(5.0, -2.5), vec2(0.0, 3.5)] };
                ui.painter().add(Shape::convex_polygon(arrow.iter().map(|&d| c + d).collect(),
                    if hit.hovered() { ink() } else { muted() }, Stroke::NONE));
                if hit.on_hover_text(if folded { "Показать историю" } else { "Свернуть историю" }).clicked() {
                    ui.data_mut(|d| d.insert_temp(fold_id, !folded));
                }
                if folded { return; }
                ui.add_space(4.0);
                // states in the order they happened: the undo steps, now, then what has been undone
                let (done, undone) = (self.undo.len(), self.redo.len());
                let state = |index: usize| -> &Project {
                    if index < done { &self.undo[index] }
                    else if index == done { &self.project }
                    else { &self.redo[done + undone - index] }
                };
                let total = done + undone + 1;
                // below the steps: the restore points kept on disk (they outlive a restart), with a row to make one now
                let rows_all = total + 2 + points.len();
                egui::ScrollArea::vertical().id_salt("album_history_rows").auto_shrink([false, false])
                    .show_rows(ui, 24.0, rows_all, |ui, rows| {
                        // the newest is on top
                        for row in rows {
                            if row >= total {
                                let (rect, hit) = ui.allocate_exact_size(vec2(ui.available_width(), 24.0), Sense::click());
                                let text = Rect::from_min_max(rect.min + vec2(20.0, 0.0), rect.max - vec2(4.0, 0.0));
                                if row == total {
                                    ui.painter().text(rect.left_center() + vec2(4.0, 2.0), Align2::LEFT_CENTER, "Точки возврата · Ctrl+H",
                                        FontId::proportional(fs(11.0)), muted());
                                    continue;
                                }
                                if hit.hovered() { ui.painter().rect_filled(rect, rr(6.0), card_fill()); }
                                let dot = pos2(rect.left() + 10.0, rect.center().y);
                                if row == total + 1 {
                                    ui.painter().text(dot, Align2::CENTER_CENTER, "+", FontId::proportional(fs(13.0)), p_accent());
                                    fit_label(ui.painter(), text, rect.center().y, "Сделать точку сейчас", ink(), fs(11.5));
                                    if hit.clicked() { point_now = true; }
                                    continue;
                                }
                                let (age, path) = &points[row - total - 2];
                                ui.painter().rect_filled(Rect::from_center_size(dot, vec2(6.0, 6.0)), 1.0, muted());
                                let when = match *age {
                                    a if a < 60 => "Только что".to_owned(),
                                    a if a < 3600 => format!("{} мин назад", a / 60),
                                    a if a < 86_400 => format!("{} ч {} мин назад", a / 3600, a % 3600 / 60),
                                    a => format!("{} дн назад", a / 86_400),
                                };
                                fit_label(ui.painter(), text, rect.center().y, &when, ink(), fs(11.5));
                                if hit.on_hover_text("Вернуть проект к этой точке (Ctrl+Z — обратно)").clicked() { restore = Some(path.clone()); }
                                continue;
                            }
                            let index = total - 1 - row;
                            let (rect, hit) = ui.allocate_exact_size(vec2(ui.available_width(), 24.0), Sense::click());
                            let (now, later) = (index == done, index > done);
                            if now || hit.hovered() {
                                ui.painter().rect_filled(rect, rr(6.0), if now { selected_fill() } else { card_fill() });
                            }
                            let dot = pos2(rect.left() + 10.0, rect.center().y);
                            if later { ui.painter().circle_stroke(dot, 3.0, Stroke::new(1.0, muted())); }
                            else { ui.painter().circle_filled(dot, 3.0, if now { p_accent() } else { muted() }); }
                            let label = if index == 0 { "Начало".to_owned() } else { describe(state(index - 1), state(index)) };
                            let text = Rect::from_min_max(rect.min + vec2(20.0, 0.0), rect.max - vec2(4.0, 0.0));
                            fit_label(ui.painter(), text, rect.center().y, &label, if later { muted() } else { ink() }, fs(11.5));
                            if hit.clicked() && !now { jump = Some(index); }
                        }
                    });
            });
        if point_now {
            self.arr.msg = if self.save_checkpoint() { "Точка возврата сохранена".into() } else { "Точка ещё пишется, попробуйте через секунду".into() };
            ui.data_mut(|d| d.remove::<(f64, Vec<(u64, std::path::PathBuf)>)>(points_id));
        }
        if let Some(path) = restore { self.restore_checkpoint(&path); }
        if let Some(index) = jump {
            while self.undo.len() > index { self.undo(); }
            while self.undo.len() < index && !self.redo.is_empty() { self.redo(); }
            self.arr.sel_clip = None;
            self.arr.sel.clear();
            self.arr.msg.clear();
        }
    }
}
