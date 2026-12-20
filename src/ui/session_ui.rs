//! Live Grid: clips, scenes and patterns launched in real time. One row per track, one column per scene.
//! A click queues a clip for the next quantization step (1/16 .. 2 bars); a scene launches its column and stops the
//! tracks that have nothing in it; the pattern pads play any pattern on the chosen track. Keys 1..9 launch scenes,
//! Backspace stops everything.
use super::browser::{dropped_wavs, pool_for, resolve_lane, DragItem};
use super::library::Library;
use super::theme::*;
use super::widgets::*;
use crate::audio_engine::device::Shared;
use crate::audio_engine::{Cmd, QUEUED_STOP};
use crate::arrangement::TrackKind;
use crate::project::Project;
use crate::sequencer::TICKS_PER_BAR;
use crate::session::{code, MAX_LANES, QUANTS};
use egui::{pos2, vec2, Align2, FontId, Rect, Sense, Shape, Stroke, Ui};
use std::sync::atomic::Ordering;

// pads like a hardware launcher: square, lit in the track's colour while they play
const CELL_MIN: f32 = 64.0;
/// The letter rows of the keyboard: each plays the pads of one track, the first ten scenes from the left.
pub const PAD_ROWS: [&str; 3] = ["QWERTYUIOP", "ASDFGHJKL", "ZXCVBNM"];
/// The first track of the three the letter rows play (the lit frame on the grid); the arrows move it.
pub const FOCUS: &str = "live_grid_focus";

/// The (row, column) of a letter key on the pads, if it is one.
pub fn pad_letter(key: egui::Key) -> Option<(usize, usize)> {
    let name = key.name();
    if name.len() != 1 { return None; }
    PAD_ROWS.iter().enumerate().find_map(|(row, keys)| keys.find(name).map(|col| (row, col)))
}
const GAP: f32 = 7.0;
const HEAD_H: f32 = 44.0;
const CARD_W: f32 = 190.0;
/// The column of round stop buttons at the end of every row.
const STOP_W: f32 = 40.0;
const PAD_R: f32 = 10.0;

/// A soft light around a lit pad or button.
fn glow(p: &egui::Painter, rect: Rect, radius: f32, col: egui::Color32, strength: f32) {
    for i in 1..=5 {
        let grow = i as f32 * 2.2;
        p.rect_filled(rect.expand(grow), radius + grow, col.gamma_multiply(0.10 * strength * (6 - i) as f32 / 5.0));
    }
}

/// A round button of the launcher: lit, hovered or dark.
fn round_button(p: &egui::Painter, centre: egui::Pos2, radius: f32, lit: Option<egui::Color32>, hovered: bool) {
    if let Some(col) = lit {
        for i in 1..=4 { p.circle_filled(centre, radius + i as f32 * 2.0, col.gamma_multiply(0.09 * (5 - i) as f32 / 4.0)); }
        p.circle_filled(centre, radius, col);
    } else {
        p.circle_filled(centre, radius, if hovered { PANEL3() } else { PANEL2() });
        p.circle_stroke(centre, radius, Stroke::new(1.0, if hovered { TEXT() } else { MID() }));
    }
}

/// Text cut to fit a width, with an ellipsis.
fn fit(p: &egui::Painter, text: &str, size: f32, width: f32) -> String {
    let font = FontId::proportional(size);
    if p.layout_no_wrap(text.to_owned(), font.clone(), TEXT()).size().x <= width { return text.to_owned(); }
    let mut cut: String = text.to_owned();
    while !cut.is_empty() && p.layout_no_wrap(format!("{cut}…"), font.clone(), TEXT()).size().x > width { cut.pop(); }
    format!("{cut}…")
}

fn play_icon(p: &egui::Painter, c: egui::Pos2, r: f32, col: egui::Color32) {
    p.add(Shape::convex_polygon(vec![pos2(c.x - r * 0.6, c.y - r), pos2(c.x + r, c.y), pos2(c.x - r * 0.6, c.y + r)], col, Stroke::NONE));
}

fn stop_icon(p: &egui::Painter, c: egui::Pos2, r: f32, col: egui::Color32) {
    p.rect_filled(Rect::from_center_size(c, vec2(r * 1.6, r * 1.6)), 0.0, col);
}

pub fn show(ui: &mut Ui, project: &mut Project, shared: &Shared, lib: &mut Library, arr: &mut super::arrangement_ui::ArrState) {
    let lanes = project.arrangement.tracks.len().min(MAX_LANES);
    let project_patterns = project.patterns.len();
    let playing = shared.playing.load(Ordering::Relaxed);
    let bar_pos = shared.position.load(Ordering::Relaxed) as f32 / TICKS_PER_BAR as f32;
    let blink = ((ui.input(|i| i.time) * 4.0) as i64 % 2) == 0;

    // keys: 1..9 launch a scene, Backspace stops every clip (not while a text field has the keyboard)
    if !ui.ctx().wants_keyboard_input() {
        let keys = [egui::Key::Num1, egui::Key::Num2, egui::Key::Num3, egui::Key::Num4, egui::Key::Num5, egui::Key::Num6, egui::Key::Num7, egui::Key::Num8, egui::Key::Num9];
        let pressed = ui.input(|i| if i.modifiers.any() { None } else { keys.iter().position(|k| i.key_pressed(*k)) });
        if let Some(scene) = pressed.filter(|&s| s < project.session.scenes) {
            launch_scene(project, shared, scene);
        }
        if ui.input(|i| i.key_pressed(egui::Key::Backspace) && !i.modifiers.any()) {
            shared.send(Cmd::StopAllClips);
        }
    }
    ui.horizontal(|ui| {
        section_label(ui, "LIVE GRID");
        ui.label(egui::RichText::new("Запуск клипов, сцен и паттернов вживую").color(DIM()).size(12.0))
            .on_hover_text("Буквы Q…P, A…L, Z…M запускают пэды в рамке · ↑ ↓ двигают рамку · 1…9 сцены · Backspace стоп");
        ui.separator();
        ui.label(egui::RichText::new("Запуск по").color(DIM()).size(12.0));
        for (ticks, label) in QUANTS {
            if ui.selectable_label(project.session.quant == ticks, label).on_hover_text("Клип и сцена стартуют ровно на этой доле").clicked() {
                project.session.quant = ticks;
            }
        }
        ui.separator();
        if ui.button("■ Стоп все").on_hover_text("Остановить все клипы · Backspace").clicked() {
            shared.send(Cmd::StopAllClips);
        }
        if ui.button("+ Сцена").clicked() {
            project.session.add_scene();
        }
        if ui.button("− Сцена").clicked() {
            project.session.remove_scene();
        }
        if ui.button("+ MIDI дорожка").clicked() && lanes < MAX_LANES {
            project.arrangement.add_track(TrackKind::Midi);
        }
        if ui.button("+ Аудио дорожка").clicked() && lanes < MAX_LANES {
            project.arrangement.add_track(TrackKind::Audio);
        }
    });
    ui.add_space(4.0);
    pattern_pads(ui, project, shared, arr, playing);
    ui.add_space(4.0);
    let files = dropped_wavs(ui.ctx());
    let pointer = ui.ctx().input(|i| i.pointer.hover_pos().or(i.pointer.latest_pos()));
    let dnd_active = egui::DragAndDrop::has_payload_of_type::<DragItem>(ui.ctx()) || ui.ctx().input(|i| !i.raw.hovered_files.is_empty());

    // the pads fill the width of the window: wider pads rather than an empty right half
    let scenes = project.session.scenes.max(1) as f32;
    let free = ui.available_width() - CARD_W - GAP - STOP_W - 40.0;
    let cell_w = (free / scenes - GAP).clamp(CELL_MIN, 150.0);
    let cell_h = (cell_w * 0.78).clamp(CELL_MIN, 88.0);
    // the letter keys: three tracks from the focus, the arrows move the frame
    let focus_id = egui::Id::new(FOCUS);
    let mut focus = ui.ctx().data(|d| d.get_temp::<usize>(focus_id)).unwrap_or(0).min(lanes.saturating_sub(1));
    let typing = ui.ctx().wants_keyboard_input();
    if !typing {
        let (up, down, hits) = ui.input(|i| {
            let hits: Vec<(usize, usize)> = i.events.iter().filter_map(|e| match e {
                egui::Event::Key { key, pressed: true, repeat: false, modifiers, .. } if !modifiers.any() => pad_letter(*key),
                _ => None,
            }).collect();
            (i.key_pressed(egui::Key::ArrowUp), i.key_pressed(egui::Key::ArrowDown), hits)
        });
        if up { focus = focus.saturating_sub(1); }
        if down { focus = (focus + 1).min(lanes.saturating_sub(1)); }
        for (row, scene) in hits {
            let lane = focus + row;
            if lane >= lanes || scene >= project.session.scenes { continue; }
            if let Some(c) = project.session.get(lane, scene).copied() {
                arr.sel_lane = lane;
                arr.pad_sel = Some((lane, scene));
                if !c.audio && c.pattern < project_patterns { project.current_pattern = c.pattern; }
                shared.send(Cmd::LaunchClip { lane, pattern: c.pattern, audio: c.audio });
            }
        }
    }
    let mut pad_rects: Vec<(usize, Rect)> = Vec::new();
    egui::ScrollArea::both().auto_shrink([false, false]).id_salt("session_scroll").show(ui, |ui| {
        ui.spacing_mut().item_spacing = vec2(GAP, GAP);
        // the body of the launcher: one dark plate under the pads, like the case of a pad controller
        {
            let rows = if lanes < MAX_LANES { lanes + 1 } else { lanes };
            let size = vec2(CARD_W + GAP + project.session.scenes as f32 * (cell_w + GAP) + STOP_W + 14.0,
                40.0 + GAP + rows as f32 * (cell_h + GAP) + 10.0);
            let body = Rect::from_min_size(ui.cursor().min + vec2(CARD_W + GAP * 0.5 - 10.0, -8.0), size - vec2(CARD_W - 10.0, 0.0));
            let p = ui.painter();
            p.rect_filled(body.translate(vec2(0.0, 4.0)), 16.0, egui::Color32::from_black_alpha(70));
            p.rect_filled(body, 16.0, if is_dark() { egui::Color32::from_rgb(14, 16, 20) } else { egui::Color32::from_rgb(38, 41, 48) });
            p.rect_stroke(body, 16.0, Stroke::new(1.0, egui::Color32::from_white_alpha(18)));
        }
        // ---- the round scene buttons across the top: a scene is a column of pads ----
        ui.horizontal(|ui| {
            ui.add_space(CARD_W + GAP);
            for scene in 0..project.session.scenes {
                let (srect, sresp) = ui.allocate_exact_size(vec2(cell_w, 40.0), Sense::click());
                let p = ui.painter();
                // a scene is lit while every one of its clips plays
                let live = playing && {
                    let mut it = project.session.clips.iter().filter(|c| c.scene == scene && c.lane < MAX_LANES).peekable();
                    it.peek().is_some() && it.all(|c| shared.session_run[c.lane].load(Ordering::Relaxed) == c.code())
                };
                let centre = srect.center();
                round_button(p, centre, 14.0, live.then(TEAL), sresp.hovered());
                if live {
                    play_icon(p, centre + vec2(1.0, 0.0), 5.5, ON_ACCENT());
                } else {
                    p.text(centre, Align2::CENTER_CENTER, format!("{}", scene + 1), FontId::proportional(12.0), if sresp.hovered() { TEXT() } else { DIM() });
                }
                let hint = if scene < 9 { format!("Сцена {} · клавиша {}: её клипы играют, остальные дорожки замолкают", scene + 1, scene + 1) }
                    else { format!("Сцена {}: её клипы играют, остальные дорожки замолкают", scene + 1) };
                if sresp.on_hover_text(hint).clicked() {
                    launch_scene(project, shared, scene);
                }
            }
            // the stop of everything sits above the stops of the rows
            let (srect, sresp) = ui.allocate_exact_size(vec2(STOP_W, 40.0), Sense::click());
            round_button(ui.painter(), srect.center(), 14.0, sresp.hovered().then_some(RED), false);
            stop_icon(ui.painter(), srect.center(), 4.5, if sresp.hovered() { egui::Color32::WHITE } else { TEXT() });
            if sresp.on_hover_text("Остановить все клипы · Backspace").clicked() { shared.send(Cmd::StopAllClips); }
        });
        // ---- one row per track: a card (name, mute, stop, volume slider) and the clip slots of every scene ----
        let rows = if lanes < MAX_LANES { lanes + 1 } else { lanes };
        for lane in 0..rows {
            ui.horizontal(|ui| {
                let new_col = lane >= lanes;
                if new_col {
                    let (rect, _) = ui.allocate_exact_size(vec2(CARD_W, cell_h), Sense::hover());
                    let p = ui.painter();
                    p.rect_filled(rect, 10.0, if dnd_active { TEAL().linear_multiply(0.18) } else { PANEL2().linear_multiply(0.5) });
                    p.rect_stroke(rect, 10.0, Stroke::new(1.0, if dnd_active { TEAL() } else { MID() }));
                    p.text(rect.center() - vec2(0.0, 8.0), Align2::CENTER_CENTER, "+ Новая дорожка", FontId::proportional(13.0), if dnd_active { TEAL() } else { DIM() });
                    p.text(rect.center() + vec2(0.0, 10.0), Align2::CENTER_CENTER, "перетащи сюда звук или паттерн", FontId::proportional(10.0), MID());
                } else {
                    if session_card(ui, project, shared, arr, lane, cell_h) {
                        // the frame of the letter keys follows the chosen track
                        if lane < focus { focus = lane; } else if lane >= focus + 3 { focus = lane - 2; }
                    }
                }
                for scene in 0..project.session.scenes {
                    let new_col = lane >= lanes;
                    let clip = if new_col { None } else { project.session.get(lane, scene).copied() };
                    let (rect, resp) = ui.allocate_exact_size(vec2(cell_w, cell_h), Sense::click());
                    pad_rects.push((lane, rect));
                    let letter = (lane >= focus && lane < focus + 3 && lane < lanes)
                        .then(|| PAD_ROWS[lane - focus].chars().nth(scene)).flatten();
                    let run = shared.session_run[lane].load(Ordering::Relaxed);
                    let queued = shared.session_queue[lane].load(Ordering::Relaxed);
                    let p = ui.painter();
                    let col = lane_col(lane);
                    match clip {
                        Some(c) => {
                            let is_run = playing && run == c.code();
                            let is_q = queued == c.code();
                            let missing = if c.audio { c.pattern >= project.audio_pool.len() } else { c.pattern >= project.patterns.len() };
                            let name = if missing {
                                "(missing)".to_string()
                            } else if c.audio {
                                project.audio_pool[c.pattern].name.clone()
                            } else {
                                project.patterns[c.pattern].name.clone()
                            };
                            // a pad of the track's colour: dim while it waits, lit and glowing while it plays, blinking when queued
                            let lit = is_run || (is_q && blink);
                            if is_run { glow(p, rect, PAD_R, col, 1.0); }
                            let fill = if lit { col } else if resp.hovered() { col.gamma_multiply(0.62) } else { col.gamma_multiply(0.38) };
                            p.rect_filled(rect, PAD_R, fill);
                            // a light on the top half, as on a lit rubber pad
                            let shine = Rect::from_min_max(rect.min + vec2(3.0, 3.0), pos2(rect.right() - 3.0, rect.center().y));
                            p.rect_filled(shine, PAD_R - 3.0, egui::Color32::from_white_alpha(if lit { 38 } else { 12 }));
                            p.rect_stroke(rect, PAD_R, Stroke::new(if is_q { 2.0 } else { 1.0 },
                                if is_q { egui::Color32::WHITE } else if lit { col.gamma_multiply(1.3) } else { col.gamma_multiply(0.7) }));
                            let fg = if lit { egui::Color32::WHITE } else { egui::Color32::from_white_alpha(210) };
                            let icon = rect.left_top() + vec2(14.0, 15.0);
                            if is_run && (queued != QUEUED_STOP || blink) {
                                stop_icon(p, icon, 4.5, fg);
                            } else {
                                play_icon(p, icon, 5.5, fg);
                            }
                            let label = fit(p, &name, 10.5, rect.width() - 12.0);
                            p.text(rect.left_bottom() + vec2(6.0, -16.0), Align2::LEFT_CENTER, label, FontId::proportional(10.5), fg);
                            if is_run {
                                // the place in the bar: a thin line along the bottom of the pad
                                let track = Rect::from_min_max(pos2(rect.left() + 6.0, rect.bottom() - 6.0), pos2(rect.right() - 6.0, rect.bottom() - 4.0));
                                p.rect_filled(track, 1.0, egui::Color32::from_black_alpha(70));
                                p.rect_filled(track.with_max_x(track.left() + track.width() * bar_pos.fract().clamp(0.0, 1.0)), 1.0, egui::Color32::WHITE);
                            }
                            if resp.double_clicked() {
                                arr.sel_lane = lane;
                                arr.open_detail = true;
                            }
                            if resp.clicked() {
                                arr.sel_lane = lane;
                                arr.pad_sel = Some((lane, scene));
                                if c.audio {
                                    arr.sel_sample = Some(c.pattern);
                                } else if c.pattern < project_patterns {
                                    project.current_pattern = c.pattern;
                                }
                                shared.send(Cmd::LaunchClip { lane, pattern: c.pattern, audio: c.audio });
                            }
                        }
                        None if new_col => {
                            p.rect_filled(rect, PAD_R, if dnd_active { TEAL().linear_multiply(0.12) } else { egui::Color32::from_white_alpha(4) });
                            p.rect_stroke(rect, PAD_R, Stroke::new(1.0, if dnd_active { TEAL() } else { egui::Color32::from_white_alpha(14) }));
                        }
                        None => {
                            // an empty pad: unlit rubber, a faint edge of the track's colour, a plus on hover
                            p.rect_filled(rect, PAD_R, egui::Color32::from_white_alpha(if resp.hovered() { 16 } else { 8 }));
                            p.rect_stroke(rect, PAD_R, Stroke::new(1.0, if resp.hovered() { col.gamma_multiply(0.8) } else { egui::Color32::from_white_alpha(20) }));
                            if resp.hovered() { p.text(rect.center(), Align2::CENTER_CENTER, "+", FontId::proportional(20.0), col); }
                        }
                    }
                    // the key that plays the pad, in the top right corner
                    if let Some(letter) = letter {
                        let at = rect.right_top() + vec2(-8.0, 8.0);
                        let ink = if clip.is_some() { egui::Color32::from_white_alpha(230) } else { DIM() };
                        ui.painter().text(at, Align2::RIGHT_TOP, letter.to_string(), FontId::monospace(11.0), ink);
                    }
                    // drag & drop from the Browser (patterns -> MIDI tracks, samples -> audio tracks)
                    if let Some(pl) = resp.dnd_hover_payload::<DragItem>() {
                        let ok = new_col || project.arrangement.kind(lane) == pl.kind();
                        ui.painter().rect_stroke(rect, PAD_R, Stroke::new(2.5, if ok { TEAL() } else { RED }));
                    }
                    if let Some(pl) = resp.dnd_release_payload::<DragItem>() {
                        if new_col || project.arrangement.kind(lane) == pl.kind() {
                            let name = pl.label(project);
                            if let Some(l) = resolve_lane(project, if new_col { usize::MAX } else { lane }, pl.kind(), &name) {
                                match &*pl {
                                    DragItem::Pattern(i) if *i < project.patterns.len() => project.session.set(l, scene, *i, false),
                                    DragItem::Instrument(t) => project.arrangement.tracks[l].instrument = Some(*t),
                                    DragItem::Sample(path) => {
                                        if let Some(idx) = pool_for(project, lib, path) {
                                            project.session.set(l, scene, idx, true);
                                        }
                                    }
                                    _ => {}
                                }
                            }
                        }
                    }
                    // WAV files dragged in from the OS file manager (several files fill consecutive scenes)
                    if !files.is_empty() && pointer.map_or(false, |p| rect.contains(p)) {
                        if let Some(l) = resolve_lane(project, if new_col { usize::MAX } else { lane }, TrackKind::Audio, &files[0].file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default()) {
                            for (k, f) in files.iter().enumerate() {
                                if scene + k < project.session.scenes {
                                    if let Some(idx) = pool_for(project, lib, f) {
                                        project.session.set(l, scene + k, idx, true);
                                    }
                                }
                            }
                        }
                    }
                    if new_col {
                        continue;
                    }
                    let is_audio = project.arrangement.kind(lane) == TrackKind::Audio;
                    let popup_id = ui.id().with(("assign", lane, scene));
                    if clip.is_none() && resp.clicked() {
                        ui.memory_mut(|m| m.toggle_popup(popup_id));
                    }
                    let mut chosen: Option<(usize, bool)> = None;
                    let mut delete = false;
                    egui::popup_below_widget(ui, popup_id, &resp, egui::PopupCloseBehavior::CloseOnClick, |ui| {
                        ui.set_min_width(170.0);
                        pick_list(ui, project, is_audio, &mut chosen);
                    });
                    resp.context_menu(|ui| {
                        ui.set_min_width(170.0);
                        pick_list(ui, project, is_audio, &mut chosen);
                        if clip.is_some() {
                            ui.separator();
                            if ui.button("Delete clip").clicked() {
                                delete = true;
                                ui.close_menu();
                            }
                        }
                    });
                    if let Some((pat, audio)) = chosen {
                        project.session.set(lane, scene, pat, audio);
                    }
                    if delete {
                        project.session.clear(lane, scene);
                    }
                }
                // the round stop of the row, lit while the track plays something
                if lane < lanes {
                    let (srect, sresp) = ui.allocate_exact_size(vec2(STOP_W, cell_h), Sense::click());
                    let busy = playing && shared.session_run[lane].load(Ordering::Relaxed) != 0;
                    let p = ui.painter();
                    round_button(p, srect.center(), 13.0, busy.then(|| lane_col(lane)), sresp.hovered());
                    stop_icon(p, srect.center(), 4.0, if busy { egui::Color32::WHITE } else if sresp.hovered() { TEXT() } else { DIM() });
                    if sresp.on_hover_text("Остановить дорожку на следующей доле").clicked() {
                        shared.send(Cmd::StopLane { lane });
                    }
                }
            });
        }
        // the frame of the three tracks the letter keys play
        let framed: Vec<Rect> = pad_rects.iter().filter(|(lane, _)| *lane >= focus && *lane < focus + 3 && *lane < lanes).map(|(_, r)| *r).collect();
        if let Some(first) = framed.first() {
            let frame = framed.iter().fold(*first, |a, b| a.union(*b)).expand(GAP * 0.5 + 1.0);
            ui.painter().rect_stroke(frame, PAD_R + 3.0, Stroke::new(1.5, TEAL().gamma_multiply(0.85)));
        }
    });
    ui.ctx().data_mut(|d| d.insert_temp(focus_id, focus));
    let _ = code;
}

/// Launch a scene the Ableton way: its clips start, tracks with an empty slot in it stop.
fn launch_scene(project: &Project, shared: &Shared, scene: usize) {
    let lanes = project.arrangement.tracks.len().min(MAX_LANES);
    for lane in 0..lanes {
        match project.session.get(lane, scene) {
            Some(c) => shared.send(Cmd::LaunchClip { lane, pattern: c.pattern, audio: c.audio }),
            None => shared.send(Cmd::StopLane { lane }),
        }
    }
}

/// The pattern pads: every pattern of the Channel Rack as a pad that plays it live on the chosen MIDI track (the
/// selected one, else the first MIDI track). Shift+click also puts it into that track's first empty slot.
fn pattern_pads(ui: &mut Ui, project: &mut Project, shared: &Shared, arr: &mut super::arrangement_ui::ArrState, playing: bool) {
    let lanes = project.arrangement.tracks.len().min(MAX_LANES);
    let target = if arr.sel_lane < lanes && project.arrangement.kind(arr.sel_lane) == TrackKind::Midi {
        Some(arr.sel_lane)
    } else {
        (0..lanes).find(|&l| project.arrangement.kind(l) == TrackKind::Midi)
    };
    let pads: Vec<usize> = (0..project.patterns.len()).filter(|&i| !project.patterns[i].clip_only).collect();
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = vec2(GAP, GAP);
        let title = match target {
            Some(l) => format!("ПАТТЕРНЫ → {}", project.arrangement.tracks[l].name),
            None => "ПАТТЕРНЫ (нужна MIDI-дорожка)".to_string(),
        };
        ui.add_sized(vec2(CARD_W, 28.0), egui::Label::new(egui::RichText::new(title).color(DIM()).size(11.0)).truncate());
        let blink = ((ui.input(|i| i.time) * 4.0) as i64 % 2) == 0;
        for &pi in &pads {
            let (rect, resp) = ui.allocate_exact_size(vec2(96.0, 28.0), Sense::click());
            let (run, queued) = target.map_or((0, 0), |l| (shared.session_run[l].load(Ordering::Relaxed), shared.session_queue[l].load(Ordering::Relaxed)));
            let on = playing && run == code(pi, false);
            let q = queued == code(pi, false);
            let p = ui.painter();
            let col = target.map_or(TEAL(), lane_col);
            if on { glow(p, rect, 8.0, col, 0.8); }
            let fill = if on || (q && blink) { col } else if resp.hovered() { col.gamma_multiply(0.5) } else { col.gamma_multiply(0.28) };
            p.rect_filled(rect, 8.0, fill);
            p.rect_stroke(rect, 8.0, Stroke::new(if q { 2.0 } else { 1.0 }, if q { egui::Color32::WHITE } else { col.gamma_multiply(0.6) }));
            // the old English default name reads in Russian (the file keeps it as it is)
            let raw = &project.patterns[pi].name;
            let shown = raw.strip_prefix("Pattern ").filter(|n| n.starts_with(|c: char| c.is_ascii_digit())).map_or_else(|| raw.clone(), |n| format!("Паттерн {n}"));
            let label = fit(p, &shown, 12.0, rect.width() - 10.0);
            p.text(rect.center(), Align2::CENTER_CENTER, label, FontId::proportional(12.0), egui::Color32::WHITE);
            let resp = resp.on_hover_text("Играть на дорожке · Shift+клик: ещё и положить в свободную ячейку");
            if let (true, Some(lane)) = (resp.clicked(), target) {
                arr.sel_lane = lane;
                project.current_pattern = pi;
                if on {
                    shared.send(Cmd::StopLane { lane });
                } else {
                    shared.send(Cmd::LaunchClip { lane, pattern: pi, audio: false });
                }
                if ui.input(|i| i.modifiers.shift) {
                    if let Some(scene) = (0..project.session.scenes).find(|&s| project.session.get(lane, s).is_none()) {
                        project.session.set(lane, scene, pi, false);
                    }
                }
            }
        }
        if ui.add_sized(vec2(96.0, 28.0), egui::Button::new("+ Паттерн")).on_hover_text("Новый пустой паттерн").clicked() {
            project.new_pattern();
        }
    });
}

/// The card of one track in the turned-over session: colour stripe, name, kind, mute, stop and the track's volume slider inside it.
fn session_card(ui: &mut Ui, project: &mut Project, shared: &Shared, arr: &mut super::arrangement_ui::ArrState, lane: usize, cell_h: f32) -> bool {
    let (rect, resp) = ui.allocate_exact_size(vec2(CARD_W, cell_h), Sense::click());
    let col = lane_col(lane);
    {
        let p = ui.painter();
        // flat: a calm card, a mark of the track colour, a thin accent edge when it is the chosen one
        p.rect_filled(rect, 10.0, if arr.sel_lane == lane { lerp_color(PANEL(), col, 0.12) } else { PANEL() });
        if arr.sel_lane == lane { p.rect_stroke(rect, 10.0, Stroke::new(1.0, col.gamma_multiply(0.8))); }
        p.rect_filled(Rect::from_min_size(rect.min + vec2(0.0, 8.0), vec2(4.0, rect.height() - 16.0)), 2.0, col);
        let tr = &project.arrangement.tracks[lane];
        let kind = if tr.kind == TrackKind::Audio { "AUDIO" } else { "MIDI" };
        let inst = tr.instrument.map(|t| format!("{kind}  {}", t.name())).unwrap_or_else(|| kind.to_string());
        let name = fit(p, &tr.name, 13.0, rect.width() - 50.0);
        p.text(rect.left_top() + vec2(14.0, 10.0), Align2::LEFT_TOP, name, FontId::proportional(13.0), if tr.mute { DIM() } else { TEXT() });
        let inst = fit(p, &inst, 10.0, rect.width() - 24.0);
        p.text(rect.left_top() + vec2(14.0, 30.0), Align2::LEFT_TOP, inst, FontId::proportional(10.0), DIM());
    }
    let picked = resp.clicked();
    if picked {
        arr.sel_lane = lane;
    }
    // mute in the corner; the stop is the round button at the end of the row
    let muted = project.arrangement.tracks[lane].mute;
    let mrect = Rect::from_center_size(rect.right_top() + vec2(-16.0, 16.0), vec2(22.0, 20.0));
    let mresp = ui.interact(mrect, ui.id().with(("smute", lane)), Sense::click());
    ui.painter().rect_filled(mrect, corner(), if muted { AMBER } else if mresp.hovered() { MID() } else { PANEL3() });
    ui.painter().text(mrect.center(), Align2::CENTER_CENTER, "M", FontId::proportional(11.0), if muted { egui::Color32::WHITE } else { TEXT() });
    if mresp.on_hover_text("Mute / unmute the track").clicked() {
        project.arrangement.tracks[lane].mute = !muted;
    }
    picked
}

fn pick_list(ui: &mut Ui, project: &mut Project, audio: bool, chosen: &mut Option<(usize, bool)>) {
    if audio {
        if project.audio_pool.is_empty() {
            ui.label("No audio files yet - add one in the Playlist.");
        }
        for (i, s) in project.audio_pool.iter().enumerate() {
            if ui.button(&s.name).clicked() {
                *chosen = Some((i, true));
                ui.close_menu();
            }
        }
    } else {
        for i in 0..project.patterns.len() {
            if project.patterns[i].clip_only {
                continue;
            }
            let name = project.patterns[i].name.clone();
            if ui.button(name).clicked() {
                *chosen = Some((i, false));
                ui.close_menu();
            }
        }
        ui.separator();
        if ui.button("+ New pattern").clicked() {
            project.new_pattern();
            *chosen = Some((project.patterns.len() - 1, false));
            ui.close_menu();
        }
    }
}
