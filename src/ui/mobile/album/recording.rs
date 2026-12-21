//! The record button of the PC workspace: what it records, and the window of a voice take.

use super::*;
use crate::ui::rec_session::RecTo;
use crate::arrangement::TrackKind;

const NAMES: [(RecTo, &str, &str, &str); 3] = [
    (RecTo::Playlist, "MIDI", "MIDI на дорожку", "Играй с клавиатуры или MIDI: на плейлисте появится клип"),
    (RecTo::Clip, "В клип", "Ноты в клип", "Выбранный MIDI-клип крутится по кругу, ноты добавляются в него"),
    (RecTo::Voice, "Голос", "Голос с микрофона", "Запись на аудио-дорожку, с окном и волной"),
];

impl WinteriaApp {
    pub(super) fn album_record_controls(&mut self, ui: &mut Ui, ctx: &egui::Context) {
        let (_, short, _, hint) = NAMES[NAMES.iter().position(|n| n.0 == self.rec.to).unwrap_or(0)];
        if studio_icon(ui, 40.0, Icon::Record, self.record, "Записать").clicked() { self.album_record(ctx); }
        let idle = !self.record;
        ui.add_enabled_ui(idle, |ui| {
            egui::ComboBox::from_id_salt("album_rec_to").width(84.0).selected_text(short).show_ui(ui, |ui| {
                for (to, _, long, hint) in NAMES {
                    ui.selectable_value(&mut self.rec.to, to, long).on_hover_text(hint);
                }
            }).response.on_hover_text(format!("Что записывать: {hint}"));
        });
        self.album_metronome(ui, ctx);
        // the engine learns when a recording (or its count-in) runs: a metronome "only while recording" clicks then
        let recording = self.record || ctx.data(|d| d.get_temp::<(u32, bool)>(egui::Id::new(super::COUNT_IN))).is_some();
        let sent_id = egui::Id::new("album_recording_sent");
        if ctx.data(|d| d.get_temp::<bool>(sent_id)) != Some(recording) {
            ctx.data_mut(|d| d.insert_temp(sent_id, recording));
            self.shared.send(crate::audio_engine::Cmd::Recording(recording));
        }
    }

    /// The metronome beside Record: a click turns it on and off, the arrow opens its settings.
    fn album_metronome(&mut self, ui: &mut Ui, ctx: &egui::Context) {
        let on = self.project.metronome;
        ui.add_space(4.0);
        let (rect, hit) = ui.allocate_exact_size(vec2(64.0, 40.0), Sense::click());
        let main = Rect::from_min_max(rect.min, pos2(rect.right() - 20.0, rect.bottom()));
        let arrow = Rect::from_min_max(pos2(rect.right() - 20.0, rect.top()), rect.max);
        let pointer = ui.input(|i| i.pointer.interact_pos());
        let on_arrow = pointer.is_some_and(|p| arrow.contains(p));
        let p = ui.painter();
        p.rect_filled(rect, rr(10.0), if on { p_accent() } else { theme::INSET().gamma_multiply(0.8) });
        p.rect_stroke(rect, rr(10.0), Stroke::new(1.0, surface_edge()));
        if hit.hovered() { p.rect_filled(if on_arrow { arrow } else { main }, rr(10.0), ink().gamma_multiply(0.07)); }
        let fg = if on { on_accent() } else { ink() };
        // a small pyramid metronome with its arm
        let c = main.center();
        let body = [c + vec2(-8.0, 10.0), c + vec2(8.0, 10.0), c + vec2(4.0, -10.0), c + vec2(-4.0, -10.0)];
        p.add(Shape::closed_line(body.to_vec(), Stroke::new(1.6, fg)));
        p.line_segment([c + vec2(-8.0, 5.0), c + vec2(8.0, 5.0)], Stroke::new(1.2, fg));
        p.line_segment([c + vec2(0.0, 5.0), c + vec2(6.0, -11.0)], Stroke::new(1.8, fg));
        p.line_segment([pos2(arrow.left(), arrow.top() + 8.0), pos2(arrow.left(), arrow.bottom() - 8.0)], Stroke::new(1.0, fg.gamma_multiply(0.35)));
        let a = arrow.center();
        p.add(Shape::convex_polygon(vec![a + vec2(-4.0, -2.0), a + vec2(4.0, -2.0), a + vec2(0.0, 3.0)], fg, Stroke::NONE));
        let popup = egui::Id::new("album_metronome_menu");
        let hint = if on { "Метроном включён · стрелка: громкость, звук, отсчёт" } else { "Метроном · стрелка: громкость, звук, отсчёт" };
        let hit = hit.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(hint);
        if hit.clicked() {
            if on_arrow { ui.memory_mut(|m| m.toggle_popup(popup)); }
            else { self.project.metronome = !on; self.publish_edits(); }
        }
        if hit.secondary_clicked() { ui.memory_mut(|m| m.toggle_popup(popup)); }
        let mut changed = false;
        egui::popup_above_or_below_widget(ui, popup, &hit, egui::AboveOrBelow::Above, egui::PopupCloseBehavior::CloseOnClickOutside, |ui| {
            mobile_visuals(ui);
            ui.set_min_width(230.0);
            ui.label(RichText::new("Метроном").size(fs(14.0)).strong());
            ui.add_space(4.0);
            changed |= ui.checkbox(&mut self.project.metronome, "Включён").changed();
            changed |= ui.checkbox(&mut self.project.metronome_rec_only, "Только во время записи").changed();
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.label("Громкость");
                changed |= ui.add(egui::Slider::new(&mut self.project.metronome_vol, 0.0..=1.0).show_value(false)).changed();
            });
            ui.horizontal(|ui| {
                ui.label("Звук");
                for (k, name) in ["Клик", "Вудблок", "Хэт"].into_iter().enumerate() {
                    changed |= ui.selectable_value(&mut self.project.metronome_sound, k as u8, name).changed();
                }
            });
            ui.separator();
            ui.label(RichText::new("Отсчёт перед записью").size(fs(12.0)).color(muted()));
            ui.horizontal(|ui| {
                let bars = super::count_in_bars();
                for (b, name) in [(0u8, "Нет"), (1, "1 такт"), (2, "2 такта")] {
                    if ui.selectable_label(bars == u32::from(b), name).clicked() { super::set_count_in_bars(b); }
                }
            });
        });
        if changed { self.publish_edits(); }
        let _ = ctx;
    }

    /// Screen recording, the recordings folder and the notes: one slider pill; its thumb slides to the one that is on.
    #[cfg(not(any(target_os = "android", target_arch = "wasm32")))]
    pub(super) fn album_screen_controls(&mut self, ui: &mut Ui) {
        let on = self.screen_rec.is_some();
        let notes_id = egui::Id::new(super::notes::OPEN);
        let notes_open = ui.data(|d| d.get_temp::<bool>(notes_id)).unwrap_or(false);
        let count = self.project.stickies.len();
        let (w, h) = (36.0, 40.0);
        // one quiet "···" button; the three tools open from it
        let (rect, button) = ui.allocate_exact_size(vec2(w + 6.0, 44.0), Sense::click());
        let body = Rect::from_center_size(rect.center(), vec2(w + 4.0, h));
        let lit_any = on || notes_open;
        let popup_id = egui::Id::new("album_media_popup");
        let open = ui.memory(|m| m.is_popup_open(popup_id));
        let p = ui.painter();
        p.rect_filled(body, rr(10.0), if lit_any { p_accent() } else { theme::INSET().gamma_multiply(0.8) });
        p.rect_stroke(body, rr(10.0), Stroke::new(1.0, surface_edge()));
        if button.hovered() && !lit_any { p.rect_filled(body, rr(10.0), ink().gamma_multiply(0.06)); }
        let dots = if lit_any { on_accent() } else if open { p_accent() } else { ink() };
        for k in [-1.0f32, 0.0, 1.0] { p.circle_filled(body.center() + vec2(k * 7.0, 0.0), 2.2, dots); }
        let button = button.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(toolbar_hint(ui, "Запись экрана, папка, заметки"));
        if button.clicked() { ui.memory_mut(|m| m.toggle_popup(popup_id)); }
        let tips = [
            if on { "Остановить запись экрана" } else { "Записать экран со звуком" }.to_owned(),
            "Папка с записями экрана".to_owned(),
            if count > 0 { format!("Заметки и стикеры · {count}") } else { "Заметки и стикеры".to_owned() },
        ];
        let symbols = [Icon::Camera, Icon::Folder, Icon::Note];
        let mut clicked = None;
        egui::popup_above_or_below_widget(ui, popup_id, &button, egui::AboveOrBelow::Above, egui::PopupCloseBehavior::CloseOnClickOutside, |ui| {
            mobile_visuals(ui);
            ui.set_min_width(w * 3.0 + 12.0);
            let (area, _) = ui.allocate_exact_size(vec2(w * 3.0 + 6.0, h), Sense::hover());
            for i in 0..3 {
                let cell = Rect::from_min_size(area.min + vec2(3.0 + w * i as f32, 0.0), vec2(w, h));
                let hit = ui.interact(cell, egui::Id::new(("album_media", i)), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
                let lit = (i == 0 && on) || (i == 2 && notes_open);
                if lit { ui.painter().rect_filled(cell.shrink(2.0), rr(8.0), p_accent()); }
                else if hit.hovered() { ui.painter().rect_filled(cell.shrink(2.0), rr(8.0), ink().gamma_multiply(0.08)); }
                icon(ui.painter(), symbols[i], cell.center(), if lit { on_accent() } else { ink() });
                if hit.on_hover_text(toolbar_hint(ui, &tips[i])).clicked() { clicked = Some(i); }
            }
        });
        if clicked.is_some() { ui.memory_mut(|m| m.close_popup()); }
        match clicked {
            Some(0) => if on {
                self.screen_record_stop();
            } else {
                match crate::screen_rec::ScreenRecorder::start(&self.shared, self.audio.sample_rate) {
                    Ok(recorder) => { self.screen_rec = Some(recorder); self.status = "Идёт запись экрана".into(); }
                    Err(error) => self.status = error,
                }
            },
            Some(1) => crate::screen_rec::open_folder(),
            Some(2) => ui.data_mut(|d| d.insert_temp(notes_id, !notes_open)),
            _ => {}
        }
        if let Some(recorder) = &self.screen_rec {
            let seconds = recorder.seconds();
            ui.label(RichText::new(format!("● {:02}:{:02}", seconds / 60, seconds % 60)).monospace().size(fs(13.0)).color(RED));
        }
    }

    #[cfg(not(any(target_os = "android", target_arch = "wasm32")))]
    fn screen_record_stop(&mut self) {
        let Some(recorder) = self.screen_rec.take() else { return; };
        self.status = match recorder.stop() {
            Ok(path) => format!("Видео сохранено: {}", path.display()),
            Err(error) => error,
        };
    }

    #[cfg(not(any(target_os = "android", target_arch = "wasm32")))]
    pub(in crate::ui) fn screen_record_tick(&mut self, ctx: &egui::Context) {
        if self.screen_rec.as_ref().is_some_and(|recorder| recorder.failed()) { self.screen_record_stop(); }
        if let Some(recorder) = &mut self.screen_rec { recorder.tick(ctx, &self.shared); }
    }

    /// Start recording what was chosen, or stop it.
    fn album_record(&mut self, ctx: &egui::Context) {
        if ctx.data(|d| d.get_temp::<(u32, bool)>(egui::Id::new(super::COUNT_IN))).is_some() {
            self.m_pause(ctx);
            self.album_count_in_tick(ctx);
            return;
        }
        if self.record {
            self.record = false;
            if self.rec_mode == 1 && self.m_transport_playing(ctx) { self.m_pause(ctx); }
            return;
        }
        match self.rec.to {
            RecTo::Playlist => {
                let tracks = &self.project.arrangement.tracks;
                let midi = |lane: &usize| tracks.get(*lane).is_some_and(|t| t.kind == TrackKind::Midi);
                let lane = tracks.iter().position(|t| t.arm && t.kind == TrackKind::Midi)
                    .or_else(|| Some(self.arr.sel_lane).filter(midi))
                    .or_else(|| tracks.iter().position(|t| t.kind == TrackKind::Midi));
                let lane = lane.unwrap_or_else(|| {
                    self.project.arrangement.add_track(TrackKind::Midi);
                    self.project.arrangement.tracks.len() - 1
                });
                self.arr.sel_lane = lane;
                self.rec.take = None;
                self.rec_mode = 0;
                self.m_playlist_undo_step();
                // a count-in from a stop: one bar of metronome, then the recording (at the start of the song the
                // first bar is the count-in and the notes go from the second)
                if !self.m_transport_playing(ctx) && super::count_in_on() && self.m_sec == SEC_PLAYLIST {
                    let count = super::count_in_bars() * TICKS_PER_BAR;
                    let at = self.playhead_tick(ctx);
                    let target = at.max(count);
                    let before = self.project.metronome;
                    self.project.metronome = true;
                    self.m_seek(ctx, target - count);
                    self.m_toggle_play(ctx);
                    ctx.data_mut(|d| d.insert_temp(egui::Id::new(super::COUNT_IN), (target, before)));
                    self.status = "Отсчёт… 4".into();
                    return;
                }
                if !self.m_transport_playing(ctx) { self.m_toggle_play(ctx); }
                self.record = true;
                self.status = format!("Пишу MIDI на «{}»: играй", self.project.arrangement.tracks[lane].name);
            }
            RecTo::Clip => {
                let chosen = self.arr.sel_clip.and_then(|i| self.project.arrangement.clips.get(i).copied())
                    .filter(|c| !c.audio && c.pattern < self.project.patterns.len());
                let Some(clip) = chosen else {
                    self.status = "Сначала выдели MIDI-клип, в который писать".into();
                    return;
                };
                let p = &mut self.project;
                self.rec.loop_before = Some((p.loop_on, p.loop_start, p.loop_bars, p.loop_ticks));
                p.set_loop_range(clip.start, clip.start + clip.len);
                p.song_mode = true;
                p.current_pattern = clip.pattern;
                self.rec.clip = Some(clip);
                self.arr.sel_lane = clip.lane;
                self.rec_mode = 0;
                self.m_playlist_undo_step();
                if self.m_transport_playing(ctx) {
                    self.publish_edits();
                    self.shared.send(Cmd::Seek(clip.start));
                } else {
                    ctx.data_mut(|d| d.remove::<(bool, usize)>(egui::Id::new(Self::M_PAUSED_AT)));
                    self.m_toggle_play(ctx);
                }
                self.record = true;
                self.status = "Пишу ноты в клип: он крутится по кругу".into();
            }
            RecTo::Voice => {
                self.m_voice_record();
                if self.record && !self.m_transport_playing(ctx) { self.m_toggle_play(ctx); }
            }
        }
    }

    /// Once a frame: when recording has ended (the button, Stop, anything), put the loop back.
    pub(super) fn album_record_end(&mut self) {
        if self.record { return; }
        self.rec.take = None;
        self.rec.clip = None;
        if let Some((on, start, bars, exact)) = self.rec.loop_before.take() {
            self.project.loop_on = on;
            self.project.loop_start = start;
            self.project.loop_bars = bars;
            self.project.loop_ticks = exact;
        }
    }

    /// The window of a voice take: time, the sound as it comes in, stop or throw away.
    pub(super) fn album_voice_window(&mut self, ctx: &egui::Context) {
        if !(self.record && self.rec_mode == 1) { return; }
        const SECONDS: f32 = 6.0;
        const COLUMNS: usize = 150;
        let (taken, peaks) = self.recorder.live(SECONDS, COLUMNS);
        let tracks = &self.project.arrangement.tracks;
        // the same choice the take gets when it is put down
        let lane = tracks.iter().find(|t| t.kind == TrackKind::Audio && t.arm)
            .or_else(|| tracks.get(self.arr.sel_lane).filter(|t| t.kind == TrackKind::Audio))
            .map_or_else(|| "новую аудио-дорожку".to_string(), |t| format!("«{}»", t.name));
        let screen = ctx.screen_rect();
        let (mut stop, mut discard) = (false, false);
        egui::Area::new(egui::Id::new("album_voice_window")).order(egui::Order::Foreground).fixed_pos(screen.min).movable(false).show(ctx, |ui| {
            let (all, _) = ui.allocate_exact_size(screen.size(), Sense::click_and_drag());
            ui.painter().rect_filled(all, 0.0, Color32::from_black_alpha(150));
            // layered waves in the accent colour rise with the voice (the idea of the AOS voice waves)
            let heard = peaks.iter().rev().take(8).fold(0.0f32, |m, v| m.max(*v)).min(1.0).sqrt();
            let id = egui::Id::new("album_voice_wave_level");
            let level = heard.max(ui.ctx().data(|d| d.get_temp::<f32>(id)).unwrap_or(0.0) - ui.input(|i| i.stable_dt).min(0.1) * 1.6);
            ui.ctx().data_mut(|d| d.insert_temp(id, level));
            super::playlist_fx::rising_waves(ui.painter(), all, p_accent(), super::playlist_fx::Pulse {
                level, beat: level * level, hits: 0, time: ui.input(|i| (i.time % 1000.0) as f32), glow: false, sparks: false,
            }, 1.0);
            let size = vec2(640.0f32.min(screen.width() - 32.0), 330.0);
            let card = Rect::from_center_size(screen.center(), size);
            ui.painter().rect_filled(card, rr(14.0), surface_fill());
            ui.painter().rect_stroke(card, rr(14.0), Stroke::new(1.0, surface_edge()));
            let mut inner = ui.new_child(egui::UiBuilder::new().id_salt("card").max_rect(card.shrink(18.0)));
            mobile_visuals(&mut inner);
            inner.horizontal(|ui| {
                let (dot, _) = ui.allocate_exact_size(vec2(16.0, 24.0), Sense::hover());
                let blink = 0.55 + 0.45 * (ui.input(|i| i.time) * 4.0).sin() as f32;
                ui.painter().circle_filled(dot.center(), 6.0, RED.gamma_multiply(blink.clamp(0.3, 1.0)));
                ui.label(RichText::new("Запись голоса").size(fs(17.0)).strong().color(ink()));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let clock = format!("{:02}:{:04.1}", taken as u32 / 60, taken % 60.0);
                    ui.label(RichText::new(clock).monospace().size(fs(20.0)).color(ink()));
                });
            });
            inner.add_space(10.0);
            let (wave, _) = inner.allocate_exact_size(vec2(inner.available_width(), 170.0), Sense::hover());
            let p = inner.painter();
            p.rect_filled(wave, rr(8.0), p_bg());
            p.hline(wave.x_range(), wave.center().y, Stroke::new(1.0, surface_edge()));
            let step = wave.width() / COLUMNS as f32;
            for (i, peak) in peaks.iter().enumerate() {
                let half = (peak.min(1.0).sqrt() * (wave.height() * 0.5 - 6.0)).max(0.5);
                let x = wave.left() + (i as f32 + 0.5) * step;
                let color = if *peak > 0.97 { RED } else { p_accent() };
                p.line_segment([pos2(x, wave.center().y - half), pos2(x, wave.center().y + half)], Stroke::new((step * 0.6).max(1.0), color));
            }
            inner.add_space(8.0);
            inner.label(RichText::new(format!("Пойдёт на {lane}")).size(fs(12.0)).color(muted()));
            inner.add_space(6.0);
            inner.horizontal(|ui| {
                let half = vec2((ui.available_width() - 8.0) / 2.0, 40.0);
                stop = ui.add_sized(half, state_button("Стоп, положить в дорожку", true)).clicked();
                discard = ui.add_sized(half, egui::Button::new("Отменить запись")).clicked();
            });
        });
        if discard {
            let _ = self.recorder.stop();
            self.status = "Запись отменена".into();
        }
        if stop || discard {
            self.record = false;
            if self.m_transport_playing(ctx) { self.m_pause(ctx); }
        }
        ctx.request_repaint();
    }

    /// The take that is being recorded, drawn on its track while it grows: a red block from where it began to the playhead,
    /// with the sound as it comes in.
    pub(in crate::ui::mobile) fn album_live_take(&self, p: &egui::Painter, lane_rect: Rect, gx: f32, bar_w: f32, position: u32, time: f64) {
        if !(self.record && self.rec_mode == 1 && self.recorder.active()) { return; }
        let x = |tick: u32| gx + tick as f32 / TICKS_PER_BAR as f32 * bar_w;
        let (from, to) = (x(self.rec_from), x(position.max(self.rec_from)));
        let block = Rect::from_min_max(pos2(from, lane_rect.top() + 3.0), pos2(to.max(from + 6.0), lane_rect.bottom() - 3.0))
            .intersect(lane_rect);
        if !block.is_positive() { return; }
        let pulse = 0.5 + 0.5 * (time * 5.0).sin() as f32;
        let p = p.with_clip_rect(block.expand(3.0));
        p.rect_filled(block, 5.0, RED.gamma_multiply(0.20 + 0.08 * pulse));
        p.rect_stroke(block, 5.0, Stroke::new(1.5, RED.gamma_multiply(0.65 + 0.35 * pulse)));
        let columns = (block.width() / 3.0).clamp(2.0, 600.0) as usize;
        let (taken, peaks) = self.recorder.live(taken_window(&self.recorder), columns);
        let _ = taken;
        let step = block.width() / columns as f32;
        for (i, peak) in peaks.iter().enumerate() {
            let half = (peak.min(1.0).sqrt() * (block.height() * 0.5 - 4.0)).max(0.5);
            let cx = block.left() + (i as f32 + 0.5) * step;
            p.line_segment([pos2(cx, block.center().y - half), pos2(cx, block.center().y + half)], Stroke::new((step * 0.7).max(1.0), RED.gamma_multiply(0.95)));
        }
        p.circle_filled(block.left_top() + vec2(10.0, 11.0), 4.0, RED.gamma_multiply(0.4 + 0.6 * pulse));
        p.text(block.left_top() + vec2(18.0, 11.0), Align2::LEFT_CENTER, "REC", FontId::proportional(fs(10.0)), RED);
    }
}

/// How many seconds the live picture spans: all of the take so far, so the block shows the whole of it.
fn taken_window(recorder: &crate::audio_rec::AudioRecorder) -> f32 {
    recorder.live(1.0, 1).0.max(0.1)
}
