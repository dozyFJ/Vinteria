//! Optional, persistent widget cards inside the desktop Piano Roll.
use super::*;
use serde::{Deserialize, Serialize};

const PREFS: &str = "piano_widgets.json";
const STATE: &str = "album_piano_widgets";

#[derive(Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
enum Kind { Clip, Key, Notes, Activity, Velocity }

impl Kind {
    const ALL: [Self; 5] = [Self::Clip, Self::Key, Self::Notes, Self::Activity, Self::Velocity];
    fn title(self) -> &'static str {
        match self {
            Self::Clip => "MIDI-клип", Self::Key => "В тональности?", Self::Notes => "Ноты и аккорды",
            Self::Activity => "Сейчас звучит", Self::Velocity => "Динамика",
        }
    }
}

#[derive(Clone, PartialEq, Serialize, Deserialize)]
struct Card { kind: Kind, visible: bool, collapsed: bool }

#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct Widgets { shown: bool, cards: Vec<Card> }

impl Default for Widgets {
    fn default() -> Self { Self { shown: true, cards: Vec::new() } }
}

impl Widgets {
    fn load(ctx: &egui::Context) -> Self {
        if let Some(state) = ctx.data(|d| d.get_temp::<Self>(egui::Id::new(STATE))) { return state; }
        let mut state: Self = std::fs::read_to_string(PREFS).ok()
            .and_then(|text| serde_json::from_str(&text).ok()).unwrap_or_default();
        // Keep stable identities for drag/drop, including after hand-edited preferences.
        let mut seen = std::collections::HashSet::new();
        state.cards.retain(|card| seen.insert(card.kind));
        ctx.data_mut(|d| d.insert_temp(egui::Id::new(STATE), state.clone()));
        state
    }
    fn store(&self, ctx: &egui::Context) {
        ctx.data_mut(|d| d.insert_temp(egui::Id::new(STATE), self.clone()));
        if let Ok(text) = serde_json::to_string_pretty(self) {
            if let Err(error) = std::fs::write(PREFS, text) { eprintln!("Piano widget preferences: {error}"); }
        }
    }
}

#[derive(Clone, Copy)]
struct WidgetDrag(Kind);

impl WinteriaApp {
    pub(super) fn album_piano_widget_button(&mut self, ui: &mut Ui) {
        let mut state = Widgets::load(ui.ctx());
        let before = state.clone();
        ui.menu_button("Виджеты", |ui| {
            ui.set_min_width(245.0);
            ui.label(RichText::new("Правая панель Piano Roll").strong());
            ui.checkbox(&mut state.shown, "Показывать панель");
            ui.label(RichText::new("Добавьте нужные карточки").small().color(muted()));
            ui.separator();
            for kind in Kind::ALL {
                ui.horizontal(|ui| {
                    ui.label(kind.title());
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if let Some(index) = state.cards.iter().position(|card| card.kind == kind) {
                            if ui.small_button("×").on_hover_text("Удалить виджет").clicked() { state.cards.remove(index); }
                            else {
                                let visible = &mut state.cards[index].visible;
                                if ui.checkbox(visible, "").on_hover_text("Показать / скрыть").changed() && *visible { state.shown = true; }
                            }
                        } else if ui.small_button("+ Добавить").clicked() {
                            state.cards.push(Card { kind, visible: true, collapsed: false });
                            state.shown = true;
                        }
                    });
                });
            }
            ui.separator();
            ui.label(RichText::new("Перетаскивайте карточки за ⋮⋮.\nСкрытые виджеты остаются в этом списке.").small().color(muted()));
        }).response.on_hover_text("Добавить, показать или скрыть виджеты внутри Piano Roll");
        if state != before { state.store(ui.ctx()); }
    }

    pub(super) fn album_piano_with_widgets(&mut self, ui: &mut Ui, pattern: usize) {
        let ctx = ui.ctx().clone();
        let mut state = Widgets::load(&ctx);
        let before = state.clone();
        let available = ui.available_rect_before_wrap();
        let open = state.shown && state.cards.iter().any(|card| card.visible);
        let shown = ctx.animate_bool_with_time(egui::Id::new("album_piano_widget_slide"), open, 0.12);
        let width = (available.width() * 0.27).clamp(240.0, 320.0).min((available.width() - 300.0).max(0.0)) * shown;
        let gap = 8.0 * shown;
        let editor_rect = Rect::from_min_max(available.min, pos2(available.right() - width - gap, available.bottom()));
        let mut editor = ui.new_child(egui::UiBuilder::new().id_salt("album_piano_editor").max_rect(editor_rect));
        editor.set_clip_rect(editor_rect.intersect(ui.clip_rect()));
        roll_ui::show(&mut editor, &mut self.project, &mut self.roll, &self.shared);
        if width > 1.0 {
            let rect = Rect::from_min_max(pos2(available.right() - width, available.top()), available.max);
            let mut sidebar = ui.new_child(egui::UiBuilder::new().id_salt("album_piano_widgets").max_rect(rect));
            sidebar.set_clip_rect(rect.intersect(ui.clip_rect()));
            sidebar.set_opacity(shown);
            mobile_visuals(&mut sidebar);
            // the same head as the other right-hand sections: a colour mark and a 14 pt title
            sidebar.horizontal(|ui| {
                let (mark, _) = ui.allocate_exact_size(vec2(4.0, 18.0), Sense::hover());
                ui.painter().rect_filled(mark, 2.0, p_accent());
                ui.label(RichText::new("Виджеты").size(fs(14.0)).strong().color(ink()));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.add(egui::Button::new(RichText::new("›").size(fs(16.0))).min_size(vec2(26.0, 24.0)))
                        .on_hover_text("Скрыть панель").clicked() { state.shown = false; }
                });
            });
            sidebar.add_space(4.0);
            let mut reorder = None;
            let mut drop_move = None;
            let mut remove = None;
            let count = state.cards.len();
            mobile_scroll(egui::ScrollArea::vertical()).id_salt("album_piano_widget_cards")
                .auto_shrink([false, false]).show(&mut sidebar, |ui| {
                    for (index, card) in state.cards.iter_mut().enumerate().filter(|(_, card)| card.visible) {
                        let frame = Frame::none().fill(theme::PANEL()).rounding(rr(8.0))
                            .stroke(Stroke::new(1.0, surface_edge())).inner_margin(10.0);
                        let response = ui.push_id(card.kind, |ui| frame.show(ui, |ui| {
                            ui.set_width((width - 24.0).max(1.0));
                            ui.spacing_mut().item_spacing.y = 4.0;
                            ui.horizontal(|ui| {
                                // a grip drawn as dots, the title like the other sections, a fold arrow and a cross on the right
                                let (grip, drag) = ui.allocate_exact_size(vec2(14.0, 18.0), Sense::drag());
                                for (dx, dy) in [(-2.5, -5.0), (2.5, -5.0), (-2.5, 0.0), (2.5, 0.0), (-2.5, 5.0), (2.5, 5.0)] {
                                    ui.painter().circle_filled(grip.center() + vec2(dx, dy), 1.3, if drag.hovered() { ink() } else { muted() });
                                }
                                let drag = drag.on_hover_text("Перетащите, чтобы изменить порядок").on_hover_cursor(egui::CursorIcon::Grab);
                                drag.dnd_set_drag_payload(WidgetDrag(card.kind));
                                ui.label(RichText::new(card.kind.title()).size(fs(12.0)).strong().color(muted()));
                                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                    let (cross, hit) = ui.allocate_exact_size(vec2(22.0, 22.0), Sense::click());
                                    let c = cross.center();
                                    let stroke = Stroke::new(1.4, if hit.hovered() { ink() } else { muted() });
                                    ui.painter().line_segment([c + vec2(-4.0, -4.0), c + vec2(4.0, 4.0)], stroke);
                                    ui.painter().line_segment([c + vec2(-4.0, 4.0), c + vec2(4.0, -4.0)], stroke);
                                    if hit.on_hover_text("Скрыть виджет").clicked() { card.visible = false; }
                                    let (fold, hit) = ui.allocate_exact_size(vec2(22.0, 22.0), Sense::click());
                                    let c = fold.center();
                                    let tri = if card.collapsed { [vec2(-3.0, -5.0), vec2(4.0, 0.0), vec2(-3.0, 5.0)] } else { [vec2(-5.0, -3.0), vec2(5.0, -3.0), vec2(0.0, 4.0)] };
                                    ui.painter().add(Shape::convex_polygon(tri.map(|o| c + o).to_vec(), if hit.hovered() { ink() } else { muted() }, Stroke::NONE));
                                    if hit.on_hover_text(if card.collapsed { "Развернуть" } else { "Свернуть" }).clicked() { card.collapsed = !card.collapsed; }
                                });
                            });
                            if !card.collapsed {
                                ui.add_space(2.0);
                                // smaller type, like the section bodies of the other sidebars
                                ui.style_mut().text_styles.insert(egui::TextStyle::Body, egui::FontId::proportional(fs(12.5)));
                                ui.style_mut().text_styles.insert(egui::TextStyle::Button, egui::FontId::proportional(fs(12.5)));
                                self.album_piano_widget_body(ui, card.kind, pattern);
                            }
                        })).inner.response;
                        if response.dnd_hover_payload::<WidgetDrag>().is_some() {
                            ui.painter().rect_stroke(response.rect, 8.0, Stroke::new(1.5, p_accent()));
                        }
                        if let Some(drag) = response.dnd_release_payload::<WidgetDrag>() { drop_move = Some((drag.0, index)); }
                        ui.add_space(8.0);
                    }
                });
            if let Some(index) = remove { state.cards.remove(index); }
            else {
                let reorder = drop_move.and_then(|(kind, target)| state.cards.iter().position(|card| card.kind == kind).map(|source| (source, target))).or(reorder);
                if let Some((source, target)) = reorder {
                    if source != target && source < state.cards.len() {
                        let card = state.cards.remove(source);
                        state.cards.insert(target.min(state.cards.len()), card);
                    }
                }
            }
        }
        ui.advance_cursor_after_rect(available);
        if state != before { state.store(&ctx); }
    }

    fn album_piano_widget_body(&mut self, ui: &mut Ui, kind: Kind, pattern: usize) {
        use crate::theory;
        let Some(pat) = self.project.patterns.get(pattern) else { return; };
        let root = self.project.key_root;
        let scale = self.project.key_scale.min(theory::CHROMATIC);
        let notes: Vec<_> = pat.notes.iter().filter(|note| note.track == self.roll.track && !note.mute).collect();
        let name = |pitch: u8| format!("{}{}", theory::pc_name(root, scale, pitch), pitch as i32 / 12 - 1);
        let clip = self.arr.sel_clip.and_then(|index| self.project.arrangement.clips.get(index))
            .filter(|clip| !clip.audio && clip.pattern == pattern && clip.lane == self.arr.sel_lane);
        let position = self.shared.position.load(Ordering::Relaxed);
        let local = if self.project.song_mode {
            clip.filter(|clip| (clip.start..clip.end_tick()).contains(&position))
                .map(|clip| position.saturating_sub(clip.start).saturating_add(clip.offset) % pat.len_ticks().max(1))
        } else { Some(position % pat.len_ticks().max(1)) };
        let sounding: Vec<u8> = if self.playing() && (!self.project.song_mode || clip.is_some_and(|clip|
            !clip.mute && !self.project.arrangement.silent(clip.lane))) {
            notes.iter().filter(|note| note.vel > 0 && note.chance > 0 && local.is_some_and(|tick|
                (note.start..note.start.saturating_add(note.len)).contains(&tick))).map(|note| note.pitch).collect()
        } else { Vec::new() };
        match kind {
            Kind::Clip => {
                ui.label(RichText::new(&pat.name).size(fs(14.0)).strong().color(ink()));
                if let Some(track) = self.project.arrangement.tracks.get(self.arr.sel_lane) { ui.label(&track.name); }
                ui.label(format!("{} · {} нот", self.roll.track.name(), notes.len()));
                ui.label(format!("{:.1} такта · {:.0} BPM", pat.len_ticks() as f32 / TICKS_PER_BAR as f32, self.project.bpm));
                if let Some(clip) = clip { ui.label(format!("Клип: такт {} · длина {:.1}", clip.start / TICKS_PER_BAR + 1, clip.len as f32 / TICKS_PER_BAR as f32)); }
                let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 60.0), Sense::hover());
                ui.painter().rect_filled(rect, 7.0, p_bg());
                playlist_midi_preview(ui.painter(), rect.shrink(5.0), pat, 0, pat.len_ticks().max(1), None);
            }
            Kind::Key => {
                ui.horizontal_wrapped(|ui| {
                    egui::ComboBox::from_id_salt("widget_key_root").selected_text(theory::pc_name(root, scale, root))
                        .show_ui(ui, |ui| { for key in 0..12u8 { ui.selectable_value(&mut self.project.key_root, key, theory::pc_name(key, scale, key)); } });
                    egui::ComboBox::from_id_salt("widget_key_scale").selected_text(ru(theory::SCALES[scale].0))
                        .show_ui(ui, |ui| { for (index, (label, _)) in theory::SCALES.iter().enumerate() { ui.selectable_value(&mut self.project.key_scale, index, ru(label)); } });
                });
                let foreign: Vec<_> = notes.iter().filter(|note| !theory::in_scale(root, scale, note.pitch)).collect();
                if scale == theory::CHROMATIC { ui.label("Выберите лад: в хроматике разрешены все ноты."); }
                else if notes.is_empty() { ui.label("Добавьте ноты для проверки."); }
                else {
                    ui.colored_label(if foreign.is_empty() { p_accent() } else { theme::WARN() },
                        if foreign.is_empty() { "Все ноты в тональности".to_owned() } else { format!("Вне тональности: {} из {}", foreign.len(), notes.len()) });
                    let mut pitches: Vec<_> = foreign.iter().map(|note| note.pitch).collect(); pitches.sort_unstable(); pitches.dedup();
                    ui.label(pitches.iter().map(|&pitch| name(pitch)).collect::<Vec<_>>().join(" · "));
                }
                ui.checkbox(&mut self.roll.highlight, "Подсветка тональности");
                ui.checkbox(&mut self.roll.snap_scale, "Привязка новых нот к ладу");
            }
            Kind::Notes => {
                if notes.is_empty() { ui.label("В MIDI-клипе пока нет нот."); }
                else {
                    let low = notes.iter().map(|note| note.pitch).min().unwrap_or(0);
                    let high = notes.iter().map(|note| note.pitch).max().unwrap_or(0);
                    ui.label(format!("Диапазон: {} — {}", name(low), name(high)));
                    let mut pitches: Vec<_> = notes.iter().map(|note| note.pitch).collect(); pitches.sort_unstable(); pitches.dedup();
                    ui.label(pitches.iter().take(24).map(|&pitch| name(pitch)).collect::<Vec<_>>().join(" · "));
                    let at = local.unwrap_or(0);
                    let chord: Vec<_> = notes.iter().filter(|note| (note.start..note.start.saturating_add(note.len)).contains(&at)).map(|note| note.pitch).collect();
                    ui.label(format!("Аккорд у курсора: {}", theory::chord_name(&chord, root, scale).unwrap_or_else(|| "—".into())));
                }
            }
            Kind::Activity => {
                ui.label(RichText::new(if sounding.is_empty() { "—".into() } else { sounding.iter().map(|&pitch| name(pitch)).collect::<Vec<_>>().join(" · ") }).size(fs(16.0)).color(p_accent()));
                ui.label(if self.playing() { "Ноты на позиции воспроизведения" } else { "Запустите воспроизведение" });
                if self.playing() { ui.ctx().request_repaint_after(std::time::Duration::from_millis(33)); }
                ui.label(RichText::new("По MIDI-событиям; вероятность и FX могут менять звук.").small().color(muted()));
            }
            Kind::Velocity => {
                if notes.is_empty() { ui.label("Динамика появится вместе с нотами."); }
                else {
                    let average = notes.iter().map(|note| note.vel as f32).sum::<f32>() / notes.len() as f32;
                    ui.label(format!("Средняя velocity: {:.0} / 127", average));
                    ui.add(egui::ProgressBar::new(average / 127.0).fill(p_accent()));
                    ui.label(format!("Тихая: {} · громкая: {}", notes.iter().map(|note| note.vel).min().unwrap_or(0), notes.iter().map(|note| note.vel).max().unwrap_or(0)));
                }
            }
        }
    }
}
