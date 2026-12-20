//! Automation lanes folded into a track: the card on the left has "+" (what to automate) and a fold triangle.
use super::*;
use crate::arrangement::{AutoPoint, FxAutomationClip};
use crate::fx::{FxKind, FxSlot};

/// What the "+" menu of a track card asked for.
#[derive(Clone, Copy)]
pub(in crate::ui::mobile) enum LaneAction {
    Volume,
    Pan,
    Param(usize, usize),
    AddFx(FxKind),
    Fold,
}

pub(in crate::ui::mobile) fn lanes_folded(ui: &Ui, lane: usize) -> bool {
    ui.data(|d| d.get_temp::<bool>(egui::Id::new(("track_lanes_folded", lane)))).unwrap_or(false)
}

/// Indices of the clips that share a lane with clip `first`: one parameter of one effect.
pub(in crate::ui::mobile) fn lane_clips(clips: &[FxAutomationClip], first: usize) -> Vec<usize> {
    let Some(head) = clips.get(first) else { return Vec::new(); };
    clips.iter().enumerate().filter(|(_, c)| c.effect == head.effect && c.param == head.param).map(|(i, _)| i).collect()
}

/// The clip that opens each parameter's lane, in the order the lanes appear.
pub(in crate::ui::mobile) fn lane_heads(clips: &[FxAutomationClip]) -> impl Iterator<Item = usize> + '_ {
    (0..clips.len()).filter(|&i| !clips[..i].iter().any(|c| c.effect == clips[i].effect && c.param == clips[i].param))
}

fn triangle(painter: &egui::Painter, c: Pos2, open: bool, color: Color32) {
    let points = if open {
        vec![c + vec2(-5.0, -3.0), c + vec2(5.0, -3.0), c + vec2(0.0, 4.0)]
    } else {
        vec![c + vec2(-3.0, -5.0), c + vec2(4.0, 0.0), c + vec2(-3.0, 5.0)]
    };
    painter.add(Shape::convex_polygon(points, color, Stroke::NONE));
}

/// The "+" chip and, when the track has lanes, the triangle that folds them. Returns what was picked.
pub(in crate::ui::mobile) fn lane_controls(ui: &mut Ui, project: &crate::project::Project, lane: usize, plus: Rect,
    fold: Option<Rect>, clip_rect: Rect) -> Option<LaneAction>
{
    let mut action = None;
    let track = &project.arrangement.tracks[lane];
    if let Some(rect) = fold {
        let folded = lanes_folded(ui, lane);
        let hit = ui.interact(rect.intersect(clip_rect), egui::Id::new(("track_lanes_fold", lane)), Sense::click())
            .on_hover_text(if folded { "Показать автоматизацию" } else { "Свернуть автоматизацию" });
        triangle(&ui.painter().with_clip_rect(clip_rect), rect.center(), !folded, if hit.hovered() { ink() } else { muted() });
        if hit.clicked() { action = Some(LaneAction::Fold); }
    }
    if !plus.intersects(clip_rect) { return action; }
    let mut child = ui.new_child(egui::UiBuilder::new().id_salt(("track_lane_add", lane)).max_rect(plus));
    child.set_clip_rect(plus.intersect(clip_rect));
    let button = egui::Button::new("").frame(false).min_size(plus.size());
    let menu = egui::menu::menu_custom_button(&mut child, button, |ui| {
        ui.set_min_width(190.0);
        ui.label(RichText::new("Автоматизация дорожки").color(muted()));
        let mut pick = |ui: &mut Ui, text: &str, what: LaneAction| {
            if ui.button(text).clicked() { action = Some(what); ui.close_menu(); }
        };
        pick(ui, "Громкость", LaneAction::Volume);
        pick(ui, "Панорама", LaneAction::Pan);
        let chain = track.output.and_then(|insert| project.insert_fx.get(insert));
        for (index, slot) in chain.into_iter().flatten().enumerate().filter(|(_, slot)| !slot.empty) {
            ui.push_id(index, |ui| {
                ui.menu_button(slot.title(), |ui| {
                    for (param, spec) in slot.kind.specs_full().into_iter().enumerate().take(crate::fx::MAX_PARAMS) {
                        pick(ui, spec.0, LaneAction::Param(index, param));
                    }
                });
            });
        }
        ui.separator();
        // the same folders as the Browser's effects: a short menu instead of one list of every effect
        ui.menu_button("Добавить эффект", |ui| {
            for (category, title) in [("EQ / Filter", "Эквалайзеры и фильтры"), ("Dynamics", "Динамика"), ("Space", "Пространство"),
                ("Modulation", "Модуляция"), ("Colour", "Перегруз и окраска"), ("Utility", "Утилиты"), ("", "Время и громкость")] {
                let known = ["EQ / Filter", "Dynamics", "Space", "Modulation", "Colour", "Utility"];
                let members: Vec<_> = crate::fx::ALL.into_iter()
                    .filter(|kind| if category.is_empty() { !known.contains(&kind.category()) } else { kind.category() == category }).collect();
                if members.is_empty() { continue; }
                ui.menu_button(format!("{title} · {}", members.len()), |ui| {
                    for kind in members { pick(ui, kind.name(), LaneAction::AddFx(kind)); }
                });
            }
        });
        ui.separator();
        // Freeze (as in Ableton): the track is rendered once and plays that, its synths and effects rest
        let frozen = track.frozen.is_some();
        let (text, hint) = if frozen { ("Разморозить", "Дорожка снова играет своими синтами и эффектами") }
            else { ("❄ Заморозить", "Один раз свести дорожку в аудио: её синты и эффекты перестанут нагружать процессор. Громкость и mute работают") };
        if ui.button(text).on_hover_text(hint).clicked() {
            ui.ctx().data_mut(|d| d.insert_temp(egui::Id::new(FREEZE_REQUEST), (lane, !frozen)));
            ui.close_menu();
        }
    });
    let painter = ui.painter().with_clip_rect(clip_rect);
    let color = if menu.response.hovered() { ink() } else { muted() };
    painter.rect_stroke(plus.shrink(1.0), rr(5.0), Stroke::new(1.0, color));
    let c = plus.center();
    painter.line_segment([c - vec2(4.0, 0.0), c + vec2(4.0, 0.0)], Stroke::new(1.6, color));
    painter.line_segment([c - vec2(0.0, 4.0), c + vec2(0.0, 4.0)], Stroke::new(1.6, color));
    menu.response.on_hover_text("Добавить автоматизацию");
    action
}

const FREEZE_REQUEST: &str = "track_freeze_request";

/// What a freeze in the background brings back: the track (and its name, to find it again), the render, the sound.
type FreezeDone = (usize, String, Result<Option<(crate::arrangement::Frozen, crate::project::SampleRef)>, String>);

impl WinteriaApp {
    /// Freezing and thawing tracks asked for in the "+" menu. A freeze renders in the background; the result lands
    /// in the project when it is ready (the track is found again by its place and name).
    pub(in crate::ui::mobile) fn track_freeze_jobs(&mut self, ctx: &egui::Context) {
        let job = egui::Id::new("track_freeze_job");
        if let Some((lane, freeze)) = ctx.data_mut(|d| d.remove_temp::<(usize, bool)>(egui::Id::new(FREEZE_REQUEST))) {
            if lane < self.project.arrangement.tracks.len() && !freeze {
                self.m_playlist_undo_step();
                crate::bounce::unfreeze_track(&mut self.project, lane);
                self.arr.msg = format!("{}: разморожена", self.project.arrangement.tracks[lane].name);
                self.publish_edits();
            } else if lane < self.project.arrangement.tracks.len()
                && ctx.data(|d| d.get_temp::<crossbeam_channel::Receiver<FreezeDone>>(job)).is_none()
            {
                let mut project = self.project.clone();
                let name = project.arrangement.tracks[lane].name.clone();
                let (tx, rx) = crossbeam_channel::bounded::<FreezeDone>(1);
                let spawned = std::thread::Builder::new().name("winteria-freeze".into()).spawn(move || {
                    let result = crate::bounce::freeze_track(&mut project, lane).map(|done| done.then(|| {
                        let frozen = project.arrangement.tracks[lane].frozen.expect("frozen");
                        (frozen, project.audio_pool[frozen.pool].clone())
                    }));
                    let _ = tx.send((lane, name.clone(), result));
                });
                if spawned.is_ok() {
                    ctx.data_mut(|d| d.insert_temp(job, rx));
                    self.arr.msg = format!("Замораживаю {}…", self.project.arrangement.tracks[lane].name);
                }
            }
        }
        let Some(rx) = ctx.data(|d| d.get_temp::<crossbeam_channel::Receiver<FreezeDone>>(job)) else { return };
        let Ok((lane, name, result)) = rx.try_recv() else {
            ctx.request_repaint_after(std::time::Duration::from_millis(120));
            return;
        };
        ctx.data_mut(|d| d.remove::<crossbeam_channel::Receiver<FreezeDone>>(job));
        self.arr.msg = match result {
            Ok(Some((mut frozen, sound))) if self.project.arrangement.tracks.get(lane).is_some_and(|t| t.name == name) => {
                self.m_playlist_undo_step();
                let Some(data) = sound.data.clone() else { return };
                frozen.pool = self.project.pool_index(&sound.name, &sound.path, data);
                self.project.arrangement.tracks[lane].frozen = Some(frozen);
                self.publish_edits();
                format!("{name}: заморожена ❄ — играет готовое аудио")
            }
            Ok(Some(_)) => "Дорожки поменялись, пока шла заморозка: заморозь ещё раз".into(),
            Ok(None) => format!("{name}: нечего замораживать, дорожка молчит"),
            Err(error) => format!("Не получилось заморозить: {error}"),
        };
    }

    fn song_ticks(&self) -> u32 {
        self.project.arrangement.song_end_bar().max(4).saturating_mul(TICKS_PER_BAR)
    }

    /// The track's own mixer insert, taking a free one when it has none.
    fn automation_insert(&mut self, lane: usize) -> Result<usize, &'static str> {
        if let Some(insert) = self.project.track_automation_insert(lane) { return Ok(insert); }
        if self.project.arrangement.tracks[lane].output.is_some() {
            return Err("Канал микшера этой дорожки общий с другими: выбери ей свой");
        }
        self.project.insert_fx.resize_with(NUM_INSERTS, Vec::new);
        let arrangements = std::iter::once(&self.project.arrangement).chain(self.project.scenes.iter().map(|s| &s.arrangement));
        let used: Vec<usize> = arrangements.flat_map(|a| a.tracks.iter().filter_map(|t| t.output))
            .chain(self.project.channels.iter().take(NUM_CH).filter_map(|c| c.output))
            .collect();
        let free = (0..NUM_INSERTS).find(|i| !used.contains(i) && self.project.insert_fx[*i].iter().all(|s| s.empty))
            .ok_or("Нет свободного канала в микшере")?;
        self.project.arrangement.tracks[lane].output = Some(free);
        Ok(free)
    }

    /// Put a new effect on the track's insert and say which slot it took.
    fn add_lane_effect(&mut self, lane: usize, kind: FxKind) -> Result<(usize, usize), &'static str> {
        let insert = self.automation_insert(lane)?;
        let before: Vec<bool> = self.project.insert_fx[insert].iter().map(|s| !s.empty).collect();
        plugins_ui::add_to_track(&mut self.project, lane, &FxSlot::new(kind)).map_err(|_| "На канале нет свободного слота")?;
        let slot = self.project.insert_fx[insert].iter().enumerate()
            .position(|(i, s)| !s.empty && !before.get(i).copied().unwrap_or(false))
            .ok_or("Эффект не добавился")?;
        Ok((insert, slot))
    }

    /// Open the lane of one effect parameter, making it over the selected clip (or the whole song).
    fn open_param_lane(&mut self, ctx: &egui::Context, lane: usize, insert: usize, slot: usize, param: usize) {
        let effect = &self.project.insert_fx[insert][slot];
        let Some(spec) = effect.kind.specs_full().get(param).copied() else { return; };
        let existing = self.project.arrangement.tracks[lane].fx_automation.iter()
            .position(|c| effect.automation_key != 0 && c.effect == effect.automation_key && c.param == param);
        if let Some(index) = existing {
            ctx.data_mut(|d| {
                d.insert_temp(egui::Id::new(("m_fx_automation_draw", lane, index)), true);
                d.insert_temp(egui::Id::new("m_playlist_reveal_track"), lane);
            });
            return;
        }
        let range = self.arr.sel_clip.and_then(|i| self.project.arrangement.clips.get(i)).filter(|c| c.lane == lane)
            .map_or_else(|| (0, self.song_ticks()), |c| (c.start, c.len));
        self.m_create_fx_automation(ctx, lane, insert, slot, param, spec.0, spec.1, spec.2, Some(range));
    }

    pub(in crate::ui::mobile) fn m_lane_action(&mut self, ctx: &egui::Context, lane: usize, action: LaneAction) {
        let fold_id = egui::Id::new(("track_lanes_folded", lane));
        if let LaneAction::Fold = action {
            ctx.data_mut(|d| {
                let folded = d.get_temp::<bool>(fold_id).unwrap_or(false);
                d.insert_temp(fold_id, !folded);
            });
            return;
        }
        ctx.data_mut(|d| {
            d.insert_temp(fold_id, false);
            d.insert_temp(egui::Id::new("m_playlist_reveal_track"), lane);
        });
        self.arr.msg.clear();
        self.m_playlist_undo_step();
        let result = match action {
            LaneAction::Volume => {
                let end = self.song_ticks();
                let track = &mut self.project.arrangement.tracks[lane];
                if track.auto_vol.is_empty() {
                    track.auto_vol = [0, end].map(|tick| AutoPoint { tick, v: 1.0, curve: 0.0 }).to_vec();
                }
                Ok(())
            }
            LaneAction::Pan => self.automation_insert(lane).and_then(|insert| {
                let found = self.project.insert_fx[insert].iter().position(|s| !s.empty && s.kind == FxKind::Utility);
                let slot = match found {
                    Some(slot) => slot,
                    None => self.add_lane_effect(lane, FxKind::Utility)?.1,
                };
                self.open_param_lane(ctx, lane, insert, slot, 1);
                Ok(())
            }),
            LaneAction::Param(slot, param) => self.automation_insert(lane).map(|insert| {
                if self.project.insert_fx[insert].get(slot).is_some_and(|s| !s.empty) {
                    self.open_param_lane(ctx, lane, insert, slot, param);
                }
            }),
            LaneAction::AddFx(kind) => self.add_lane_effect(lane, kind).map(|(insert, slot)| {
                let param = kind.specs_full().iter().position(|spec| spec.0 == "Mix").unwrap_or(0);
                self.open_param_lane(ctx, lane, insert, slot, param);
            }),
            LaneAction::Fold => Ok(()),
        };
        if let Err(error) = result { self.arr.msg = error.into(); }
        self.publish_edits();
        ctx.request_repaint();
    }

    /// Double click on an empty part of a parameter lane: one more bar of automation there.
    pub(in crate::ui::mobile) fn lane_new_clip(&mut self, lane: usize, head: usize, tick: u32) {
        let clips = &self.project.arrangement.tracks[lane].fx_automation;
        let Some(source) = clips.get(head) else { return; };
        let start = tick / TICKS_PER_BAR * TICKS_PER_BAR;
        let mut clip = FxAutomationClip { start, len: TICKS_PER_BAR, points: Vec::new(), ..source.clone() };
        if clips.iter().any(|other| other.overlaps(&clip)) { return; }
        let level = crate::arrangement::auto_at(&source.points, 0).unwrap_or(0.5);
        clip.points = [0, TICKS_PER_BAR].map(|tick| AutoPoint { tick, v: level, curve: 0.0 }).to_vec();
        self.m_playlist_undo_step();
        self.project.arrangement.tracks[lane].fx_automation.push(clip);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clips_of_one_parameter_share_a_lane() {
        let clip = |effect, param, start| FxAutomationClip { effect, param, label: String::new(), start, len: 4, min: 0.0, max: 1.0, points: Vec::new() };
        let clips = [clip(1, 0, 0), clip(1, 1, 0), clip(1, 0, 8), clip(2, 0, 0)];
        assert_eq!(lane_heads(&clips).collect::<Vec<_>>(), [0, 1, 3]);
        assert_eq!(lane_clips(&clips, 0), [0, 2]);
        assert_eq!(lane_clips(&clips, 3), [3]);
        assert!(lane_clips(&clips, 9).is_empty());
    }
}
