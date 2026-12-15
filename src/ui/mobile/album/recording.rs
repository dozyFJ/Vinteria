//! The record button of the PC workspace: what it records, and the window of a voice take.

use super::*;
use crate::ui::rec_session::RecTo;
use crate::arrangement::TrackKind;

const NAMES: [(RecTo, &str, &str, &str); 3] = [
    (RecTo::Playlist, "MIDI", "MIDI на дорожку", "Играй с клавиатуры или MIDI: на плейлисте появится клип"),
    (RecTo::Clip, "В клип", "Ноты в клип", "Выбранный MIDI-клип крутится по кругу, ноты добавляются в него"),
    (RecTo::Voice, "Голос", "Голос с микрофона", "Запись на аудио-дорожку, с окном и волной"),
];

impl VinteriaApp {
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
    }

    /// "Запись экрана": the window with the sound of the DAW goes into a video file.
    #[cfg(not(any(target_os = "android", target_arch = "wasm32")))]
    pub(super) fn album_screen_controls(&mut self, ui: &mut Ui) {
        let on = self.screen_rec.is_some();
        if studio_icon(ui, 40.0, Icon::Camera, on, if on { "Остановить запись экрана" } else { "Записать экран со звуком" }).clicked() {
            if on {
                self.screen_record_stop();
            } else {
                match crate::screen_rec::ScreenRecorder::start(&self.shared, self.audio.sample_rate) {
                    Ok(recorder) => { self.screen_rec = Some(recorder); self.status = "Идёт запись экрана".into(); }
                    Err(error) => self.status = error,
                }
            }
        }
        if studio_icon(ui, 34.0, Icon::Folder, false, "Папка с записями экрана").clicked() { crate::screen_rec::open_folder(); }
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
}
