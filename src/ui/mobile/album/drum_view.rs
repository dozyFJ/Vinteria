//! The Drum Rack on the PC: a left sidebar in the Browser's place, built like the Playlist inside: a card per drum,
//! a ruler on top, the steps as lanes and the step graph under them. The Playlist stays in the middle.
use super::*;
use super::drum_roll;
use crate::sequencer::MAX_STEPS;

const NAMES_W: f32 = 156.0;
const RULER_H: f32 = 40.0;
/// The left column: the pad's settings beside the lanes, the graph's tabs beside the graph.
const STRIP_ROW: f32 = 30.0;
const STRIP_H: f32 = STRIP_ROW * 2.0 + 12.0;
#[allow(dead_code)]
const SIDE_W: f32 = 104.0;
const PLOT_H: f32 = 150.0;
const MIN_STEP_W: f32 = 15.0;

impl WinteriaApp {
    /// The left sidebar while the Drum Rack is open; false when it is closed and the Browser belongs there.
    pub(in crate::ui::mobile) fn album_drum_sidebar(&mut self, ctx: &egui::Context) -> bool {
        let id = egui::Id::new(DRUM_OPEN);
        if !ctx.data(|d| d.get_temp::<bool>(id)).unwrap_or(false) { return false; }
        // wide enough for two bars of steps beside the left column
        let width = (ctx.screen_rect().width() * 0.355 + SIDE_W).clamp(560.0 + SIDE_W, 860.0);
        egui::SidePanel::left("album_drum_docked").resizable(true)
            .default_width(width).min_width(560.0).max_width(960.0)
            .frame(Frame::none().fill(bar_fill()).inner_margin(10.0))
            .show(ctx, |ui| {
                mobile_visuals(ui);
                self.album_history_block(ui);
                let top = ui.cursor().top();
                let mut close = false;
                ui.allocate_ui_with_layout(vec2(ui.available_width(), 30.0), egui::Layout::left_to_right(egui::Align::Center), |ui| {
                    ui.label(RichText::new("Драм-рак").size(fs(18.0)).strong().color(ink()));
                    let mut beats = 0i32;
                    let steps = self.drum_steps_now();
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        close = close_button(ui);
                        ui.add_space(6.0);
                        // the length of the pattern by beats: 4 steps each; the lanes scroll sideways
                        if ui.button("+ Бит").on_hover_text("Добавить бит (4 шага) в конец").clicked() { beats = 1; }
                        if ui.add_enabled(steps > 16, egui::Button::new("− Бит")).on_hover_text("Убрать последний бит").clicked() { beats = -1; }
                        ui.label(RichText::new(format!("{} шагов · {} бит", steps, steps / 4)).size(fs(11.0)).color(muted()));
                    });
                    if beats != 0 { self.drum_change_beats(ui.ctx(), beats); }
                });
                ui.painter().hline(ui.clip_rect().x_range(), top + 39.5, Stroke::new(1.0, surface_edge()));
                ui.add_space(12.0);
                self.album_drum_view(ui);
                if close || esc_layer(ui.ctx(), id) { ui.ctx().data_mut(|d| d.insert_temp(id, false)); }
            });
        true
    }

    /// How many steps the open drum pattern has now (what the lanes show).
    fn drum_steps_now(&self) -> usize {
        let active = self.m_drum_rack_clip();
        let pi = active.map_or(self.project.current_pattern, |index| self.project.arrangement.clips[index].pattern);
        let Some(pattern) = self.project.patterns.get(pi) else { return 16 };
        let pattern_len = pattern.length_steps.max(16);
        active.map_or(pattern_len, |index| {
            let clip = self.project.arrangement.clips[index];
            (clip.offset + clip.len).div_ceil(TICKS_PER_STEP).min(pattern_len)
        }).clamp(1, MAX_STEPS as u32) as usize
    }

    /// "+ Бит" / "− Бит": one beat (4 steps) more or less at the end of the pattern and of the clip that shows it.
    fn drum_change_beats(&mut self, ctx: &egui::Context, beats: i32) {
        let active = self.m_drum_rack_clip();
        let pi = active.map_or(self.project.current_pattern, |index| self.project.arrangement.clips[index].pattern);
        if pi >= self.project.patterns.len() { return; }
        let now = self.drum_steps_now() as i32;
        let target = (now + beats * 4).clamp(16, MAX_STEPS as i32) as u32;
        if target as i32 == now { return; }
        self.m_playlist_undo_step();
        if self.project.patterns[pi].length_steps < target { self.project.patterns[pi].length_steps = target; }
        if let Some(index) = active {
            let clip = self.project.arrangement.clips[index];
            let len = (target * TICKS_PER_STEP).saturating_sub(clip.offset).max(TICKS_PER_STEP);
            if self.album_clip_fits(index, len) { self.album_clip_resize(index, len); }
        }
        // after adding, the lanes scroll to the new end
        if beats > 0 { ctx.data_mut(|d| d.insert_temp(egui::Id::new("album_drum_view").with("offset"), f32::MAX)); }
    }

    /// A MIDI clip that plays pads and no notes: the Drum Rack is its editor.
    pub(in crate::ui::mobile) fn is_drum_clip(&self, index: usize) -> bool {
        let Some(clip) = self.project.arrangement.clips.get(index).filter(|clip| !clip.audio) else { return false };
        self.project.patterns.get(clip.pattern).is_some_and(|pattern| pattern.notes.is_empty()
            && (pattern.name == "Drum Rack" || pattern.drums.iter().flatten().any(|step| step.on)))
    }

    /// The pads that are heard in this clip: a cut piece plays only its own steps of the pattern.
    pub(super) fn drum_clip_pads(&self, index: usize) -> Vec<usize> {
        let Some(clip) = self.project.arrangement.clips.get(index) else { return Vec::new() };
        let Some(pattern) = self.project.patterns.get(clip.pattern) else { return Vec::new() };
        let length = (pattern.length_steps as usize).clamp(1, MAX_STEPS);
        let first = (clip.offset / TICKS_PER_STEP) as usize;
        let end = (clip.offset + clip.len).div_ceil(TICKS_PER_STEP) as usize;
        (0..NUM_DRUMS).filter(|&lane| (first..end.min(first + length)).any(|step| pattern.drums[lane][step % length].on)).collect()
    }

    /// Ableton's "extract chains": every pad of the clip gets its own MIDI track under the rack's, with a clip of only its hits.
    /// It sounds the same; the rack's track goes away when nothing is left on it.
    pub(super) fn drum_split_pads(&mut self, index: usize) {
        let pads = self.drum_clip_pads(index);
        if pads.len() < 2 { return; }
        self.m_playlist_undo_step();
        let clip = self.project.arrangement.clips[index];
        let source = clip.lane;
        let template = self.project.arrangement.tracks[source].clone();
        for other in &mut self.project.arrangement.clips {
            if other.lane > source { other.lane += pads.len(); }
        }
        let mut first = None;
        for (at, &pad) in pads.iter().enumerate() {
            let lane = source + 1 + at;
            let mut track = template.clone();
            track.name = DRUM_NAMES[pad].into();
            track.instrument = Some(Track::Drums);
            track.blank = false;
            self.project.arrangement.tracks.insert(lane, track);
            let mut pattern = self.project.patterns[clip.pattern].clone();
            pattern.name = DRUM_NAMES[pad].into();
            pattern.clip_only = true;
            for (row, steps) in pattern.drums.iter_mut().enumerate() {
                if row != pad { steps.iter_mut().for_each(|step| step.on = false); }
            }
            let mut part = clip;
            part.lane = lane;
            part.pattern = self.project.patterns.len();
            self.project.patterns.push(pattern);
            first.get_or_insert((self.project.arrangement.clips.len(), part.pattern, lane));
            self.project.arrangement.clips.push(part);
        }
        self.project.arrangement.clips.remove(index);
        let emptied = !self.project.arrangement.clips.iter().any(|other| other.lane == source);
        if emptied { self.project.arrangement.remove_track(source); }
        self.arr.sel.clear();
        if let Some((added, pattern, lane)) = first {
            // the removed clip stood before the new ones, and so may the rack's track
            self.arr.sel_clip = Some(added - 1);
            self.arr.sel_lane = lane - usize::from(emptied);
            self.project.current_pattern = pattern;
        }
        self.arr.msg = format!("Разложено по дорожкам: {}", pads.len());
        self.action_sound(crate::Chime::Done);
        self.publish_edits();
    }

    /// The step under the playhead, if the edited pattern is being heard.
    fn drum_play_step(&self, pattern: usize, len: usize) -> Option<usize> {
        if !self.playing() { return None; }
        let pos = self.shared.position.load(Ordering::Relaxed);
        if !self.project.song_mode {
            return Some((pos / TICKS_PER_STEP) as usize % len);
        }
        self.project.arrangement.clips.iter()
            .filter(|clip| !clip.audio && clip.pattern == pattern)
            .find(|clip| pos >= clip.start && pos < clip.start + clip.len)
            .map(|clip| ((pos - clip.start + clip.offset) / TICKS_PER_STEP) as usize % len)
    }

    /// Writes one step. The first step of an empty rack puts a Drum Rack clip into the Playlist.
    pub(super) fn drum_set_step(&mut self, lane: usize, step: usize, on: bool) {
        let active = self.m_drum_rack_clip();
        let source = self.project.current_pattern;
        if !on && active.is_none() { return; }
        let Some(index) = active.or_else(|| self.m_create_drum_rack_clip(source)) else { return };
        let clip = self.project.arrangement.clips[index];
        let cell = &mut self.project.patterns[clip.pattern].drums[lane][step];
        if cell.on == on { return; }
        cell.on = on;
        if on && cell.vel == 0 { cell.vel = 100; }
        self.arr.sel_lane = clip.lane;
        self.arr.sel_clip = Some(index);
        self.project.current_pattern = clip.pattern;
        self.publish_edits();
    }

    fn album_drum_view(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        let active = self.m_drum_rack_clip();
        let pi = active.map_or(self.project.current_pattern, |index| self.project.arrangement.clips[index].pattern);
        if pi >= self.project.patterns.len() { return; }
        self.project.current_pattern = pi;
        let id = egui::Id::new("album_drum_view");
        let mut selected = ctx.data(|d| d.get_temp::<usize>(egui::Id::new("m_steps_selected"))).unwrap_or(0).min(NUM_DRUMS - 1);
        let mut graph = ctx.data(|d| d.get_temp::<u8>(egui::Id::new("m_steps_graph"))).unwrap_or(0).min(3);
        let pattern_len = self.project.patterns[pi].length_steps.max(16);
        let len = active.map_or(pattern_len, |index| {
            let clip = self.project.arrangement.clips[index];
            (clip.offset + clip.len).div_ceil(TICKS_PER_STEP).min(pattern_len)
        }).clamp(1, MAX_STEPS as u32) as usize;

        let (full, _) = ui.allocate_exact_size(ui.available_size(), Sense::hover());
        // everything else stands to the right of the column with the pad's settings
        let view = full;
        let strip = Rect::from_min_max(pos2(view.left(), view.bottom() - STRIP_H), view.max);
        // one pad can be opened: its mini Piano Roll stands under its lane and takes the place of the graph
        let open_id = egui::Id::new("m_drum_roll_lane");
        let mut open = ctx.data(|d| d.get_temp::<usize>(open_id)).filter(|lane| *lane < NUM_DRUMS);
        let lane_h = if open.is_some() { 52.0 } else { ((view.height() - RULER_H - PLOT_H - STRIP_H) / NUM_DRUMS as f32).clamp(52.0, 84.0) };
        let roll_h = if open.is_some() { (view.height() - RULER_H - STRIP_H - lane_h * NUM_DRUMS as f32 - 4.0).clamp(110.0, 600.0) } else { 0.0 };
        let grid = Rect::from_min_max(pos2(view.left() + NAMES_W, view.top() + RULER_H),
            pos2(view.right(), view.top() + RULER_H + lane_h * NUM_DRUMS as f32 + roll_h));
        let shown = open;
        let row_top = move |lane: usize| grid.top() + lane as f32 * lane_h + if shown.is_some_and(|o| lane > o) { roll_h } else { 0.0 };
        let plot = Rect::from_min_max(pos2(grid.left(), grid.bottom() + 6.0),
            pos2(grid.right(), (strip.top() - 4.0).max(grid.bottom() + 30.0)));
        // a bar fills the width; longer patterns scroll sideways
        let step_w = (grid.width() / 16.0).max(MIN_STEP_W * 1.5);
        let max_offset = (len as f32 * step_w - grid.width()).max(0.0);
        let offset_id = id.with("offset");
        let mut offset = ctx.data(|d| d.get_temp::<f32>(offset_id)).unwrap_or(0.0).clamp(0.0, max_offset);
        let whole = Rect::from_min_max(pos2(grid.left(), view.top()), view.max);
        let roll_area = open.map(|lane| Rect::from_min_size(pos2(view.left(), row_top(lane) + lane_h), vec2(view.width(), roll_h)));
        // over the mini roll the wheel moves through the pitches, Shift + wheel still goes sideways
        if ui.rect_contains_pointer(whole) && !roll_area.is_some_and(|area| ui.rect_contains_pointer(area) && !ui.input(|input| input.modifiers.shift)) {
            let wheel = ui.input_mut(|input| std::mem::take(&mut input.smooth_scroll_delta));
            offset = (offset - wheel.x - wheel.y).clamp(0.0, max_offset);
        }
        let ruler = Rect::from_min_max(pos2(grid.left(), view.top()), pos2(grid.right(), grid.top()));
        let ruler_hit = ui.interact(ruler, id.with("ruler"), Sense::drag());
        if ruler_hit.dragged() { offset = (offset - ruler_hit.drag_delta().x).clamp(0.0, max_offset); }
        let play = self.drum_play_step(pi, len);
        if let Some(step) = play.filter(|_| super::playlist_fx::Visual::load(&ctx).follow && !ui.input(|input| input.pointer.any_down())) {
            let x = step as f32 * step_w;
            if x < offset || x > offset + grid.width() * 0.5 { offset = (x - grid.width() * 0.5).clamp(0.0, max_offset); }
        }
        let x_of = |step: usize| grid.left() + step as f32 * step_w - offset;
        let step_at = |x: f32| {
            let step = ((x - grid.left() + offset) / step_w).floor();
            (step >= 0.0 && (step as usize) < len).then_some(step as usize)
        };
        let p = ui.painter_at(full);
        p.rect_filled(full, 0.0, p_bg());

        let corner = Rect::from_min_size(view.min, vec2(NAMES_W, RULER_H));
        p.rect_filled(corner, 0.0, bar_fill());
        p.text(pos2(corner.left() + 8.0, corner.center().y), Align2::LEFT_CENTER, "Пэды", FontId::proportional(fs(12.0)), muted());

        // ruler: bars and beats, like above the Playlist
        p.rect_filled(ruler, 0.0, bar_fill());
        let rp = p.with_clip_rect(ruler);
        for step in (0..len).step_by(4) {
            let x = x_of(step);
            let bar = step % 16 == 0;
            let label = if bar { format!("{}", step / 16 + 1) } else { format!("{}.{}", step / 16 + 1, step % 16 / 4 + 1) };
            rp.vline(x, egui::Rangef::new(ruler.bottom() - if bar { 14.0 } else { 7.0 }, ruler.bottom()), Stroke::new(1.0, outline()));
            rp.text(pos2(x + 4.0, ruler.center().y), Align2::LEFT_CENTER, label,
                FontId::proportional(fs(if bar { 14.0 } else { 10.0 })), if bar { ink() } else { muted() });
        }

        // the lanes: every step is a key, the beats alternate like on a hardware sequencer
        let gp = p.with_clip_rect(grid);
        let light = theme::ocean_light();
        let pointer_at = ui.ctx().pointer_hover_pos().filter(|point| grid.contains(*point) && ui.rect_contains_pointer(grid));
        for lane in 0..NUM_DRUMS {
            let row = Rect::from_min_size(pos2(grid.left(), row_top(lane)), vec2(grid.width(), lane_h));
            let color = lane_col(lane);
            gp.rect_filled(row, 0.0, if lane == selected { tint(p_bg(), color, 0.09) } else { p_bg() });
            let muted_pad = self.project.channels[lane].mute;
            for step in 0..len {
                let x = x_of(step);
                if x + step_w < grid.left() || x > grid.right() { continue; }
                let key = step_key(x, step, step_w, row);
                let odd_beat = (step / 4) % 2 == 1;
                let hovered = pointer_at.is_some_and(|point| row.contains(point) && point.x >= x && point.x < x + step_w);
                let st = self.project.patterns[pi].drums[lane][step];
                if st.on {
                    let strength = 0.6 + 0.4 * f32::from(st.vel) / 127.0;
                    let body = if muted_pad { muted().gamma_multiply(0.6) } else { tint(p_bg(), color, strength) };
                    gp.rect_filled(key, rr(5.0), body);
                    // a lit top edge and a darker foot make the key look pressed in
                    gp.hline(key.shrink2(vec2(4.0, 0.0)).x_range(), key.top() + 3.0, Stroke::new(2.0, Color32::from_white_alpha(110)));
                    gp.hline(key.shrink2(vec2(4.0, 0.0)).x_range(), key.bottom() - 3.0, Stroke::new(2.0, Color32::from_black_alpha(70)));
                    if st.is_smart() { gp.circle_filled(key.center_bottom() - vec2(0.0, 9.0), 2.5, Color32::WHITE); }
                } else {
                    let shade = match (odd_beat, light) { (false, false) => 0.32, (true, false) => 0.20, (false, true) => 0.42, (true, true) => 0.16 };
                    let base = if light { card_fill() } else { p_bg() };
                    let neutral = if odd_beat { muted() } else { color };
                    gp.rect_filled(key, rr(5.0), tint(base, neutral, shade));
                    gp.rect_stroke(key, rr(5.0), Stroke::new(1.0, neutral.gamma_multiply(if light { 0.60 } else { 0.45 })));
                }
                // a hit written by pitch says how far from the plain sound it is
                if st.on && st.pitch != 0 && step_w >= 22.0 {
                    gp.text(key.center(), Align2::CENTER_CENTER, format!("{:+}", st.pitch), FontId::proportional(fs(9.0)), theme::DARK_INK());
                }
                if hovered { gp.rect_stroke(key, rr(5.0), Stroke::new(1.6, ink())); }
            }
            gp.hline(row.x_range(), row.bottom(), Stroke::new(1.0, surface_edge()));
        }
        // bars are marked through all lanes, inside the gap between two beats
        for step in (0..=len).step_by(16) {
            let x = x_of(step);
            if x < grid.left() || x > grid.right() { continue; }
            gp.vline(x, grid.y_range(), Stroke::new(1.6, outline()));
        }

        // a press switches a step, a drag along the lane paints the same way; the right button erases
        let cells = grid.with_max_x((grid.left() + len as f32 * step_w - offset).min(grid.right()));
        let hit = ui.interact(cells, id.with("cells"), Sense::click_and_drag());
        let paint_id = id.with("paint");
        let pointer = hit.interact_pointer_pos();
        let lane_at = |y: f32| (0..NUM_DRUMS).find(|&lane| y >= row_top(lane) && y < row_top(lane) + lane_h);
        let pressed = ui.input(|input| input.pointer.primary_pressed());
        if let Some(point) = pointer.filter(|_| hit.is_pointer_button_down_on() && ui.input(|input| input.pointer.primary_down())) {
            if pressed {
                if let Some((lane, step)) = lane_at(point.y).zip(step_at(point.x)) {
                    let on = !self.project.patterns[pi].drums[lane][step].on;
                    ui.data_mut(|d| d.insert_temp(paint_id, (lane, on, step)));
                    selected = lane;
                    self.m_playlist_undo_step();
                    self.drum_set_step(lane, step, on);
                    if on && !self.playing() { self.shared.send(Cmd::DrumHit { lane, vel: 100 }); }
                }
            } else if let Some((lane, on, last)) = ui.data(|d| d.get_temp::<(usize, bool, usize)>(paint_id)) {
                // a fast drag jumps over cells: fill everything between the last one and this one
                if let Some(step) = step_at(point.x) {
                    for between in last.min(step)..=last.max(step) { self.drum_set_step(lane, between, on); }
                    ui.data_mut(|d| d.insert_temp(paint_id, (lane, on, step)));
                }
            }
        }
        if !ui.input(|input| input.pointer.primary_down()) { ui.data_mut(|d| d.remove::<(usize, bool, usize)>(paint_id)); }
        // the right button erases, one step or a whole stroke; a step's values are set on the graph below
        let erase_id = id.with("erase");
        if let Some(point) = pointer.filter(|_| hit.is_pointer_button_down_on() && ui.input(|input| input.pointer.secondary_down())) {
            if let Some((lane, step)) = lane_at(point.y).zip(step_at(point.x)) {
                selected = lane;
                // one undo step for the whole stroke, taken before the first hit goes
                let mut stroke = ui.data(|d| d.get_temp::<(usize, usize, bool)>(erase_id)).unwrap_or((lane, step, false));
                if stroke.0 != lane { stroke = (lane, step, stroke.2); }
                for between in stroke.1.min(step)..=stroke.1.max(step) {
                    if !self.project.patterns[pi].drums[lane][between].on { continue; }
                    if !stroke.2 { self.m_playlist_undo_step(); stroke.2 = true; }
                    self.drum_set_step(lane, between, false);
                }
                ui.data_mut(|d| d.insert_temp(erase_id, (lane, step, stroke.2)));
            }
        }
        if !ui.input(|input| input.pointer.secondary_down()) { ui.data_mut(|d| d.remove::<(usize, usize, bool)>(erase_id)); }

        // the cards, drawn like the track cards of the Playlist
        for lane in 0..NUM_DRUMS {
            let row = Rect::from_min_size(pos2(view.left(), row_top(lane)), vec2(NAMES_W, lane_h));
            let card = row.shrink2(vec2(3.0, 2.0));
            let color = lane_col(lane);
            p.rect_filled(card, rr(7.0), lane_card(color, if lane == selected { 0.34 } else { 0.16 }));
            p.rect_filled(Rect::from_min_size(row.min + vec2(2.0, 3.0), vec2(4.0, lane_h - 6.0)), 2.0, color);
            let sample = self.project.drum_samples.get(lane).and_then(Option::as_ref).map_or("Встроенный".to_owned(), |s| s.name.clone());
            let text = Rect::from_min_max(card.min + vec2(12.0, 0.0), card.max - vec2(56.0, 0.0));
            playlist_label(&p, text, card.top() + 12.0, DRUM_NAMES[lane], if self.project.channels[lane].mute { muted() } else { ink() });
            if lane_h >= 68.0 { fit_label(&p, text, card.top() + 29.0, &sample, muted(), fs(10.0)); }

            let body = ui.interact(card, id.with(("card", lane)), Sense::click()).on_hover_text(format!("{} · {sample}", DRUM_NAMES[lane]));
            if body.clicked() {
                selected = lane;
                self.shared.send(Cmd::DrumHit { lane, vel: 112 });
            }
            if body.secondary_clicked() { ctx.data_mut(|d| d.insert_temp(egui::Id::new("m_drum_sound_sheet"), lane)); }
            let dots = Rect::from_center_size(pos2(card.right() - 15.0, card.top() + 14.0), vec2(26.0, 22.0));
            let dots_hit = ui.interact(dots, id.with(("sound", lane)), Sense::click()).on_hover_text("Звук пэда");
            for dx in [-5.0, 0.0, 5.0] { p.circle_filled(dots.center() + vec2(dx, 0.0), 1.4, if dots_hit.hovered() { ink() } else { muted() }); }
            if dots_hit.clicked() {
                selected = lane;
                ctx.data_mut(|d| d.insert_temp(egui::Id::new("m_drum_sound_sheet"), lane));
            }
            let notes = Rect::from_center_size(pos2(card.right() - 42.0, card.top() + 14.0), vec2(26.0, 22.0));
            let opened = open == Some(lane);
            let notes_hit = ui.interact(notes, id.with(("notes", lane)), Sense::click())
                .on_hover_text(if opened { "Свернуть пиано-ролл" } else { "Пиано-ролл пэда" });
            if opened { p.rect_filled(notes, rr(6.0), selected_fill()); }
            icon(&p, Icon::Keys, notes.center(), if opened || notes_hit.hovered() { ink() } else { muted() });
            if notes_hit.clicked() || body.double_clicked() {
                open = if opened { None } else { Some(lane) };
                selected = lane;
                ctx.request_repaint();
            }
            // a sound dragged from the browser lands on the pad
            if body.contains_pointer() || ui.rect_contains_pointer(card) {
                let dragged = egui::DragAndDrop::payload::<browser::DragItem>(&ctx)
                    .filter(|item| matches!(item.as_ref(), browser::DragItem::Sample(_)));
                if dragged.is_some() {
                    p.rect_stroke(card, rr(7.0), Stroke::new(2.0, p_accent()));
                    if ui.input(|input| input.pointer.any_released()) {
                        if let Some(item) = egui::DragAndDrop::take_payload::<browser::DragItem>(&ctx) {
                            if let browser::DragItem::Sample(path) = item.as_ref() {
                                if self.lib.assign(&mut self.project, lane, path) {
                                    self.m_playlist_undo_step();
                                    self.publish_edits();
                                }
                                self.arr.msg.clone_from(&self.lib.message);
                            }
                        }
                    }
                }
            }

            let channel = &self.project.channels[lane];
            let (mut mute, mut solo, mut volume) = (channel.mute, channel.solo, channel.volume);
            let controls = Rect::from_min_max(pos2(row.left() + 14.0, card.bottom() - 25.0), pos2(card.right() - 6.0, card.bottom() - 3.0));
            for (index, label, state, on_color, hint) in [(0, "M", &mut mute, RED, "Выключить пэд"), (1, "S", &mut solo, AMBER, "Соло")] {
                let r = Rect::from_min_size(pos2(controls.left() + index as f32 * 27.0, controls.center().y - 10.0), vec2(24.0, 20.0));
                let button = ui.interact(r, id.with((label, lane)), Sense::click()).on_hover_text(hint);
                if button.clicked() { *state = !*state; }
                p.rect_filled(r, rr(5.0), if *state { on_color } else { theme::INSET().gamma_multiply(0.75) });
                p.rect_stroke(r, rr(5.0), Stroke::new(1.0, if button.hovered() { ink() } else { theme::MID() }));
                p.text(r.center(), Align2::CENTER_CENTER, label, FontId::proportional(fs(11.0)), if *state { theme::DARK_INK() } else { ink() });
            }
            let area = Rect::from_min_max(pos2(controls.left() + 58.0, controls.center().y - 10.0), pos2(controls.right() - 2.0, controls.center().y + 10.0));
            let slider = ui.interact(area, id.with(("volume", lane)), Sense::click_and_drag()).on_hover_text("Громкость пэда");
            let rail = Rect::from_center_size(area.center(), vec2(area.width() - 10.0, 6.0));
            if let Some(point) = slider.interact_pointer_pos().filter(|_| slider.dragged() || slider.clicked()) {
                volume = ((point.x - rail.left()) / rail.width()).clamp(0.0, 1.0);
            }
            let knob = pos2(rail.left() + rail.width() * volume.clamp(0.0, 1.0), rail.center().y);
            p.rect_filled(rail, 3.0, theme::INSET());
            p.rect_stroke(rail, 3.0, Stroke::new(1.0, theme::MID()));
            p.rect_filled(Rect::from_min_max(rail.min, pos2(knob.x, rail.bottom())), 3.0, color);
            p.circle_filled(knob, 6.0, ink());
            let channel = &mut self.project.channels[lane];
            if (mute, solo, volume) != (channel.mute, channel.solo, channel.volume) {
                (channel.mute, channel.solo, channel.volume) = (mute, solo, volume);
                self.publish_edits();
            }
        }

        if let (Some(lane), Some(area)) = (shown, roll_area) {
            self.album_drum_roll(ui, lane, drum_roll::RollSpace { area, steps_left: grid.left(), step_w, offset, len });
        }

        // the bottom panel, built like the mixer's: the pad's own settings and the graph's tabs as cards
        p.rect_filled(strip, 0.0, bar_fill());
        p.hline(strip.x_range(), strip.top(), Stroke::new(2.0, p_accent()));
        let labels = ["Velocity", "Pan", "Pitch", "Chance"].map(ru);
        let gap = 4.0;
        let cell = |row: usize, index: usize, count: usize, span: usize| {
            let width = (strip.width() - gap * (count as f32 + 1.0)) / count as f32;
            Rect::from_min_size(pos2(strip.left() + gap + index as f32 * (width + gap), strip.top() + gap + row as f32 * (STRIP_ROW + gap)),
                vec2(width * span as f32 + gap * (span as f32 - 1.0), STRIP_ROW))
        };
        // first row: the selected pad and the tabs of the graph
        let name = cell(0, 0, 6, 2);
        p.rect_filled(name, rr(7.0), tint(bar_fill(), p_accent(), 0.24));
        p.rect_filled(Rect::from_min_size(name.min, vec2(3.0, name.height())), rr(1.5), lane_col(selected));
        p.text(name.left_center() + vec2(12.0, 0.0), Align2::LEFT_CENTER, DRUM_NAMES[selected], FontId::proportional(fs(13.0)), ink());
        if shown.is_none() {
            for (index, label) in labels.iter().enumerate() {
                let r = cell(0, 2 + index, 6, 1);
                let hit = ui.interact(r, id.with(("graph_tab", index)), Sense::click());
                let on = graph == index as u8;
                p.rect_filled(r, rr(7.0), if on { selected_fill() } else if hit.hovered() { tint(card_fill(), p_accent(), 0.12) } else { card_fill() });
                if on { p.rect_filled(Rect::from_min_size(r.left_bottom() + vec2(6.0, -3.0), vec2(r.width() - 12.0, 2.0)), 1.0, p_accent()); }
                p.text(r.center(), Align2::CENTER_CENTER, *label, FontId::proportional(fs(12.0)), if on { ink() } else { muted() });
                if hit.clicked() { graph = index as u8; }
            }
        }
        // second row: drag a value sideways, a double click resets it
        let has_sample = self.project.drum_samples[selected].is_some();
        let cells = 2 + if has_sample { 3 } else { 0 } + usize::from(active.is_some());
        let mut slot = 0usize;
        let knob = |ui: &mut Ui, slot: &mut usize, key: &str, title: &str, value: &mut f32, low: f32, high: f32, rest: f32| {
            let r = cell(1, *slot, cells, 1);
            *slot += 1;
            let hit = ui.interact(r, id.with(("pad", key)), Sense::click_and_drag());
            if hit.dragged() { *value = (*value + hit.drag_delta().x * (high - low) / 200.0).clamp(low, high); }
            if hit.double_clicked() { *value = rest; }
            p.rect_filled(r, rr(7.0), card_fill());
            let t = (*value - low) / (high - low);
            p.rect_filled(Rect::from_min_size(r.left_bottom() + vec2(5.0, -5.0), vec2((r.width() - 10.0) * t, 3.0)), 1.5, lane_col(selected));
            p.text(r.center() - vec2(0.0, 2.0), Align2::CENTER_CENTER, format!("{title} {:.0}%", *value * 100.0), FontId::proportional(fs(11.0)), ink());
        };
        let mut pan = self.project.channels[selected].pan;
        knob(ui, &mut slot, "pan", "Пан", &mut pan, -1.0, 1.0, 0.0);
        if pan != self.project.channels[selected].pan {
            self.project.channels[selected].pan = pan;
            self.publish_edits();
        }
        let mut swing = self.project.swing;
        knob(ui, &mut slot, "swing", "Свинг", &mut swing, 0.0, 1.0, 0.0);
        if swing != self.project.swing {
            self.project.swing = swing;
            self.publish_edits();
        }
        if has_sample {
            let before = self.project.drum_fx[selected];
            let mut fx = before;
            knob(ui, &mut slot, "start", "Старт", &mut fx.start, 0.0, 0.9, 0.0);
            knob(ui, &mut slot, "fade", "Фейд", &mut fx.fade_out, 0.0, 1.0, 0.0);
            let r = cell(1, slot, cells, 1);
            slot += 1;
            if ui.interact(r, id.with("reverse"), Sense::click()).on_hover_text("Проиграть сэмпл задом наперёд").clicked() { fx.reverse = !fx.reverse; }
            p.rect_filled(r, rr(7.0), if fx.reverse { selected_fill() } else { card_fill() });
            p.text(r.center(), Align2::CENTER_CENTER, "Реверс", FontId::proportional(fs(11.0)), ink());
            if fx.start >= fx.end - 0.01 { fx.start = (fx.end - 0.02).max(0.0); }
            if fx != before {
                self.project.drum_fx[selected] = fx;
                let original = self.project.drum_samples[selected].as_ref()
                    .and_then(|sample| self.lib.get(std::path::Path::new(&sample.path)).ok());
                if let (Some(original), Some(sample)) = (original, self.project.drum_samples[selected].as_mut()) {
                    sample.data = Some(std::sync::Arc::new(fx.apply(&original)));
                }
                self.publish_edits();
            }
        }
        if let Some(index) = active {
            let r = cell(1, slot, cells, 1);
            let hit = ui.interact(r, id.with("to_audio"), Sense::click()).on_hover_text("Свести клип в аудио");
            p.rect_filled(r, rr(7.0), if hit.hovered() { selected_fill() } else { card_fill() });
            p.text(r.center(), Align2::CENTER_CENTER, "В аудио", FontId::proportional(fs(11.0)), ink());
            if hit.clicked() {
                self.m_stop(&ctx);
                ctx.data_mut(|d| d.insert_temp(egui::Id::new("render_selection_job"), vec![index]));
                ctx.data_mut(|d| d.insert_temp(egui::Id::new(DRUM_OPEN), false));
            }
        }

        // the graph of the selected pad, one bar per step; the opened mini roll takes its place
        if shown.is_none() {
        let color = lane_col(selected);
        let label = Rect::from_min_max(pos2(view.left() + 3.0, plot.top()), pos2(view.left() + NAMES_W - 3.0, plot.bottom()));
        p.rect_filled(Rect::from_min_size(label.min, vec2(3.0, label.height())), rr(1.5), color);
        p.text(label.min + vec2(12.0, 8.0), Align2::LEFT_TOP, DRUM_NAMES[selected], FontId::proportional(fs(13.0)), ink());
        p.text(label.min + vec2(12.0, 28.0), Align2::LEFT_TOP, labels[graph as usize], FontId::proportional(fs(11.0)), muted());
        let pp = p.with_clip_rect(plot);
        pp.rect_filled(plot, 0.0, bar_fill());
        for step in (0..=len).step_by(4) { pp.vline(x_of(step), plot.y_range(), Stroke::new(1.0, grid_line())); }
        let plot_hit = ui.interact(plot, id.with("graph"), Sense::click_and_drag());
        for step in 0..len {
            let st = &self.project.patterns[pi].drums[selected][step];
            if !st.on { continue; }
            let (t, middle) = drum_step_graph_value(st, graph);
            let (x0, x1) = (x_of(step) + 4.0, x_of(step) + step_w - 4.0);
            let y = plot.bottom() - t.clamp(0.0, 1.0) * (plot.height() - 4.0);
            let base = if middle { plot.center().y } else { plot.bottom() };
            pp.rect_filled(Rect::from_min_max(pos2(x0, y.min(base)), pos2(x1, y.max(base) + 1.0)), 2.0, color);
        }
        if let Some(point) = plot_hit.interact_pointer_pos().filter(|_| plot_hit.dragged() || plot_hit.clicked()) {
            if let Some(step) = step_at(point.x) {
                let st = &mut self.project.patterns[pi].drums[selected][step];
                if st.on {
                    set_drum_step_graph_value(st, graph, ((plot.bottom() - point.y) / (plot.height() - 4.0)).clamp(0.0, 1.0));
                    self.publish_edits();
                }
            }
        }

        }

        if let Some(step) = play {
            let x = x_of(step);
            if x >= grid.left() && x <= grid.right() {
                // the keys being played flash
                for lane in 0..NUM_DRUMS {
                    if !self.project.patterns[pi].drums[lane][step].on { continue; }
                    let row = Rect::from_min_size(pos2(grid.left(), row_top(lane)), vec2(grid.width(), lane_h));
                    let key = step_key(x, step, step_w, row);
                    p.rect_filled(key, rr(5.0), Color32::from_white_alpha(80));
                    p.rect_stroke(key.expand(1.5), rr(6.0), Stroke::new(2.0, Color32::WHITE));
                }
                p.rect_filled(Rect::from_min_size(pos2(x, grid.top()), vec2(step_w, grid.height())), 0.0, p_accent().gamma_multiply(0.14));
                p.vline(x, egui::Rangef::new(view.top(), grid.bottom()), Stroke::new(2.0, AMBER));
            }
        }

        ctx.data_mut(|d| {
            d.insert_temp(offset_id, offset);
            match open { Some(lane) => d.insert_temp(open_id, lane), None => d.remove::<usize>(open_id) }
            d.insert_temp(egui::Id::new("m_steps_selected"), selected);
            d.insert_temp(egui::Id::new("m_steps_graph"), graph);
        });
    }
}

/// The key of one step: a wider gap opens before every beat, so fours can be counted at a glance.
fn step_key(x: f32, step: usize, step_w: f32, row: Rect) -> Rect {
    let beat = if step % 4 == 0 { 3.0 } else { 1.5 };
    let end = if step % 4 == 3 { 3.0 } else { 1.5 };
    let inset = (row.height() * 0.14).clamp(6.0, 11.0);
    Rect::from_min_max(pos2(x + beat, row.top() + inset), pos2(x + step_w - end, row.bottom() - inset))
}
