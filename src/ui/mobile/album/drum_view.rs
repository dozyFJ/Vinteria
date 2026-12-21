//! The Drum Rack on the PC: a left sidebar in the Browser's place, built like the Playlist inside: a card per drum,
//! a ruler on top, the steps as lanes and the step graph under them. The Playlist stays in the middle.
use super::*;
use super::drum_roll;
use crate::sequencer::{Step, MAX_PADS, MAX_STEPS};

/// The pad mode: a 4×4 grid to play with the mouse and the keys 1-4, Q-R, A-F, Z-V.
const PAD_MODE: &str = "album_drum_pad_mode";
/// Pads struck by the keyboard this frame (the key handler fills it, the pad grid plays them).
pub(in crate::ui) const PAD_QUEUE: &str = "album_drum_pad_queue";
/// The frame the pad grid was last drawn: the letter keys belong to the pads while it is on screen.
pub(in crate::ui) const PAD_KEYS: &str = "album_drum_pad_keys";

/// The pad a key plays in the 4×4 grid: rows 1 2 3 4 / Q W E R / A S D F / Z X C V, pad 1 at the top left.
pub(in crate::ui) fn pad_key(key: egui::Key) -> Option<usize> {
    use egui::Key::*;
    [Num1, Num2, Num3, Num4, Q, W, E, R, A, S, D, F, Z, X, C, V].iter().position(|k| *k == key)
}

/// The tool of the step lanes, as in the Playlist: 0 pencil, 1 brush, 2 eraser, 3 select.
const TOOL: &str = "album_drum_tool";
/// The grid of the brush and of moving steps, in steps: 1 = 1/16, 2 = 1/8, 4 = 1/4, 8 = 1/2.
const GRID: &str = "album_drum_grid";
/// The selected steps: (pattern, [(lane, step)]).
const SEL: &str = "album_drum_sel";
/// Copied steps: (lane, step) with their values.
const CLIPBOARD: &str = "album_drum_clipboard";
/// The frame the pointer was last over the Drum Rack: its keys (Ctrl+C/V/D/A, Delete) belong to it then.
const KEYS: &str = "album_drum_keys";

/// True while the Drum Rack has the editing keys, so the Playlist leaves them alone.
pub(in crate::ui) fn drum_has_keys(ctx: &egui::Context) -> bool {
    ctx.data(|d| d.get_temp::<u64>(egui::Id::new(KEYS))).is_some_and(|frame| frame + 2 >= ctx.cumulative_pass_nr())
}

/// The quick patterns of a pad's menu.
#[derive(Clone, Copy)]
enum Fill { Every(usize), Offbeat, Random, Shift(i32), Copy, Paste, Clear }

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
        self.album_drum_roll_sidebar(ctx);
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
                    ui.add_space(8.0);
                    // the tools of the Playlist's bar, for the steps
                    let ctx = ui.ctx().clone();
                    let tool = ctx.data(|d| d.get_temp::<u8>(egui::Id::new(TOOL))).unwrap_or(0);
                    for (n, symbol, label, hint) in [(0u8, Icon::Pencil, "Карандаш", "Карандаш: клик ставит или убирает шаг, тянуть — рисовать"),
                        (1, Icon::Brush, "Кисть", "Кисть: ставит удары по сетке, пока тянешь"),
                        (2, Icon::Eraser, "Ластик", "Ластик: стирает шаги"),
                        (3, Icon::SelectBox, "Выделение", "Выделение: рамкой, потом тянуть, Ctrl+C / V / D, Delete")] {
                        if header_tool(ui, symbol, label, hint, tool == n, false) { ctx.data_mut(|d| d.insert_temp(egui::Id::new(TOOL), n)); }
                    }
                    let mut snap = ctx.data(|d| d.get_temp::<usize>(egui::Id::new(GRID))).unwrap_or(1);
                    let name = |n: usize| match n { 2 => "1/8", 4 => "1/4", 8 => "1/2", _ => "1/16" };
                    egui::ComboBox::from_id_salt("album_drum_grid_box").width(64.0).selected_text(format!("Сетка {}", name(snap)))
                        .show_ui(ui, |ui| { for n in [1usize, 2, 4, 8] { ui.selectable_value(&mut snap, n, name(n)); } })
                        .response.on_hover_text("Сетка кисти и перетаскивания шагов");
                    ctx.data_mut(|d| d.insert_temp(egui::Id::new(GRID), snap));
                    let mut visual = super::playlist_fx::Visual::load(&ctx);
                    if ui.add(state_button("Следовать", visual.follow)).on_hover_text("Шаги прокручиваются вслед за песней").clicked() {
                        visual.follow = !visual.follow;
                        visual.store(&ctx);
                    }
                    let mut beats = 0i32;
                    let steps = self.drum_steps_now();
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        close = close_button(ui);
                        ui.add_space(6.0);
                        // the length of the pattern by beats: 4 steps each; the lanes scroll sideways
                        if ui.button("+ Бит").on_hover_text("Добавить бит (4 шага) в конец").clicked() { beats = 1; }
                        if ui.add_enabled(steps > 16, egui::Button::new("− Бит")).on_hover_text("Убрать последний бит").clicked() { beats = -1; }
                        // only where there is room: on a narrow rack it must not run under "Следовать"
                        let text = RichText::new(format!("{} шагов · {} бит", steps, steps / 4)).size(fs(11.0)).color(muted());
                        if ui.available_width() > 110.0 { ui.add(egui::Label::new(text).truncate()); }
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
        let count = self.project.pad_count.clamp(NUM_DRUMS, MAX_PADS);
        let mut selected = ctx.data(|d| d.get_temp::<usize>(egui::Id::new("m_steps_selected"))).unwrap_or(0).min(count - 1);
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
        let mut open = ctx.data(|d| d.get_temp::<usize>(open_id)).filter(|lane| *lane < count);
        // room for one more row: the "+ Пэд" card under the last pad
        let rows = (count + usize::from(count < MAX_PADS)) as f32;
        let plot_h = if count > 8 { 90.0 } else { PLOT_H };
        let lane_h = ((view.height() - RULER_H - plot_h - STRIP_H) / rows).clamp(28.0, 84.0);
        // the pad's piano roll opens as a sidebar on the right of the window, the lanes keep their place
        let roll_h = 0.0;
        let compact = lane_h < 50.0;
        let grid = Rect::from_min_max(pos2(view.left() + NAMES_W, view.top() + RULER_H),
            pos2(view.right(), view.top() + RULER_H + lane_h * count as f32 + roll_h));
        let shown: Option<usize> = None;
        let row_top = move |lane: usize| grid.top() + lane as f32 * lane_h + if shown.is_some_and(|o| lane > o) { roll_h } else { 0.0 };
        // the "+ Пэд" card has its own row under the lanes, the graph starts below it
        let add_row = if count < MAX_PADS { lane_h.min(36.0) } else { 0.0 };
        let plot = Rect::from_min_max(pos2(grid.left(), grid.bottom() + add_row + 6.0),
            pos2(grid.right(), (strip.top() - 4.0).max(grid.bottom() + add_row + 30.0)));
        // a bar fills the width; longer patterns scroll sideways
        let whole = Rect::from_min_max(pos2(grid.left(), view.top()), view.max);
        let base_w = (grid.width() / 16.0).max(MIN_STEP_W * 1.5);
        let offset_id = id.with("offset");
        let zoom_id = id.with("zoom");
        let mut offset = ctx.data(|d| d.get_temp::<f32>(offset_id)).unwrap_or(0.0).max(0.0);
        let mut zoom = ctx.data(|d| d.get_temp::<f32>(zoom_id)).unwrap_or(1.0);
        // Ctrl + wheel zooms the steps around the pointer, as in the Playlist
        if let Some(at) = ctx.pointer_hover_pos().filter(|at| whole.contains(*at) && ui.rect_contains_pointer(whole)) {
            let factor = ui.input(|i| i.zoom_delta());
            if factor != 1.0 {
                let anchor = at.x - grid.left();
                let step_pos = (anchor + offset.min(len as f32 * base_w * zoom)) / (base_w * zoom);
                zoom = (zoom * factor).clamp(0.35, 4.0);
                offset = (step_pos * base_w * zoom - anchor).max(0.0);
            }
        }
        let step_w = (base_w * zoom).max(MIN_STEP_W * 0.6);
        let max_offset = (len as f32 * step_w - grid.width()).max(0.0);
        offset = offset.clamp(0.0, max_offset);
        let roll_area = open.map(|lane| Rect::from_min_size(pos2(view.left(), row_top(lane) + lane_h), vec2(view.width(), roll_h)));
        // over the mini roll the wheel moves through the pitches, Shift + wheel still goes sideways
        if ui.rect_contains_pointer(whole) && !roll_area.is_some_and(|area| ui.rect_contains_pointer(area) && !ui.input(|input| input.modifiers.shift)) {
            let wheel = ui.input_mut(|input| std::mem::take(&mut input.smooth_scroll_delta));
            offset = (offset - wheel.x - wheel.y).clamp(0.0, max_offset);
        }
        let ruler = Rect::from_min_max(pos2(grid.left(), view.top()), pos2(grid.right(), grid.top()));
        let ruler_hit = ui.interact(ruler, id.with("ruler"), Sense::click_and_drag())
            .on_hover_text("Клик — перейти сюда · тянуть — петля · двойной клик — петлю убрать");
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
        // the pad mode: the lanes give their place to a 4×4 grid of pads
        let mode_id = egui::Id::new(PAD_MODE);
        let mut pad_mode = ctx.data(|d| d.get_temp::<bool>(mode_id)).unwrap_or(false);
        let switch = Rect::from_center_size(pos2(corner.right() - 34.0, corner.center().y), vec2(56.0, 24.0));
        let switch_hit = ui.interact(switch, id.with("pad_mode"), Sense::click())
            .on_hover_text(if pad_mode { "Назад к шагам" } else { "Пэды 4×4: играть мышкой и клавишами 1-4, Q-R, A-F, Z-V" });
        p.rect_filled(switch, rr(6.0), if pad_mode { p_accent() } else if switch_hit.hovered() { selected_fill() } else { card_fill() });
        p.text(switch.center(), Align2::CENTER_CENTER, if pad_mode { "Шаги" } else { "4×4" }, FontId::proportional(fs(11.0)), if pad_mode { theme::DARK_INK() } else { ink() });
        if switch_hit.clicked() {
            pad_mode = !pad_mode;
            ctx.data_mut(|d| d.insert_temp(mode_id, pad_mode));
        }
        if pad_mode {
            let area = Rect::from_min_max(pos2(view.left(), view.top() + RULER_H + 4.0), pos2(view.right(), view.bottom()));
            self.album_drum_pads(ui, area, pi, len, count, &mut selected);
            ctx.data_mut(|d| d.insert_temp(egui::Id::new("m_steps_selected"), selected));
            return;
        }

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

        // the loop and the place of the song, as on the Playlist's ruler: steps of this clip <-> ticks of the song
        let clip = active.map(|index| self.project.arrangement.clips[index]);
        let tick_of = |step: usize| {
            let local = step as u32 * TICKS_PER_STEP;
            clip.map_or(local, |c| c.start + local.saturating_sub(c.offset))
        };
        let step_of = |tick: u32| -> f32 {
            let local = clip.map_or(tick as f32, |c| tick as f32 - c.start as f32 + c.offset as f32);
            local / TICKS_PER_STEP as f32
        };
        let snap = ctx.data(|d| d.get_temp::<usize>(egui::Id::new(GRID))).unwrap_or(1).max(1);
        let ruler_step = |x: f32| (((x - grid.left() + offset) / step_w).floor().max(0.0) as usize).min(len.saturating_sub(1));
        if self.project.loop_on {
            let (a, b) = self.project.loop_range();
            let (x0, x1) = (grid.left() + step_of(a) * step_w - offset, grid.left() + step_of(b) * step_w - offset);
            if x1 > ruler.left() && x0 < ruler.right() {
                let band = Rect::from_min_max(pos2(x0.max(ruler.left()), ruler.top() + 2.0), pos2(x1.min(ruler.right()), ruler.top() + 9.0));
                rp.rect_filled(band, rr(3.0), p_accent().gamma_multiply(0.8));
            }
        }
        if ruler_hit.double_clicked() {
            self.project.loop_on = false;
            self.publish_edits();
        } else if ruler_hit.clicked() {
            if let Some(at) = ruler_hit.interact_pointer_pos() { self.shared.send(Cmd::Seek(tick_of(ruler_step(at.x)))); }
        }
        // where the drag began is kept by hand: the pointer forgets it on the frame the button comes up
        let loop_from = id.with("loop_from");
        if ruler_hit.drag_started() {
            if let Some(origin) = ui.input(|i| i.pointer.press_origin()) { ui.data_mut(|d| d.insert_temp(loop_from, origin.x)); }
        }
        let to = ruler_hit.interact_pointer_pos().or_else(|| ctx.pointer_latest_pos());
        if let (Some(from), Some(to)) = (ui.data(|d| d.get_temp::<f32>(loop_from)).map(|x| pos2(x, 0.0)), to) {
            if ruler_hit.drag_stopped() { ui.data_mut(|d| d.remove::<f32>(loop_from)); }
            if ruler_hit.dragged() || ruler_hit.drag_stopped() {
                let (a, b) = (ruler_step(from.x.min(to.x)), ruler_step(from.x.max(to.x)));
                let a = a / snap * snap;
                let b = ((b + 1).div_ceil(snap) * snap).min(len.max(a + 1));
                let (x0, x1) = (x_of(a), x_of(b));
                rp.rect_filled(Rect::from_min_max(pos2(x0, ruler.top() + 2.0), pos2(x1, ruler.top() + 9.0)), rr(3.0), p_accent());
                if ruler_hit.drag_stopped() && b > a {
                    self.m_playlist_undo_step();
                    self.project.set_loop_range(tick_of(a), tick_of(b));
                    self.publish_edits();
                }
            }
        }

        // the lanes: every step is a key, the beats alternate like on a hardware sequencer
        let gp = p.with_clip_rect(grid);
        let light = theme::ocean_light();
        let pointer_at = ui.ctx().pointer_hover_pos().filter(|point| grid.contains(*point) && ui.rect_contains_pointer(grid));
        for lane in 0..count {
            let row = Rect::from_min_size(pos2(grid.left(), row_top(lane)), vec2(grid.width(), lane_h));
            let color = lane_col(lane);
            gp.rect_filled(row, 0.0, if lane == selected { tint(p_bg(), color, 0.09) } else { p_bg() });
            let muted_pad = self.project.pad_mix(lane).0;
            for step in 0..len {
                let x = x_of(step);
                if x + step_w < grid.left() || x > grid.right() { continue; }
                let key = step_key(x, step, step_w, row);
                let odd_beat = (step / 4) % 2 == 1;
                let hovered = pointer_at.is_some_and(|point| row.contains(point) && point.x >= x && point.x < x + step_w);
                let st = self.project.patterns[pi].drums[lane][step];
                // the steps as flat tiles (Synkopa), in the colours of the theme: a lit one is the pad's colour, bright,
                // quieter by velocity; the off ones are the theme's surface tinted with the accent, beat by beat
                let base = if light { card_fill() } else { p_bg() };
                let lit = if light { color } else { tint(color, Color32::WHITE, 0.18) };
                let accent = p_accent();
                let off = |odd: bool| tint(base, accent, match (odd, light) { (false, false) => 0.20, (true, false) => 0.11, (false, true) => 0.24, (true, true) => 0.13 });
                if st.on {
                    let strength = 0.55 + 0.45 * f32::from(st.vel) / 127.0;
                    let body = if muted_pad { muted().gamma_multiply(0.6) } else { tint(off(odd_beat), lit, strength) };
                    gp.rect_filled(key, rr(3.0), body);
                    if st.is_smart() { gp.circle_filled(key.center_bottom() - vec2(0.0, 7.0), 2.5, if light { Color32::WHITE } else { theme::DARK_INK() }); }
                } else {
                    gp.rect_filled(key, rr(3.0), off(odd_beat));
                }
                // a hit written by pitch says how far from the plain sound it is
                if st.on && st.pitch != 0 && step_w >= 22.0 {
                    gp.text(key.center(), Align2::CENTER_CENTER, format!("{:+}", st.pitch), FontId::proportional(fs(9.0)), if light { Color32::WHITE } else { theme::DARK_INK() });
                }
                if hovered { gp.rect_stroke(key, rr(3.0), Stroke::new(1.4, color)); }
            }
            // past the end of the pattern the steps go on faint and do not play, so the length can be seen
            {
                let base = if light { card_fill() } else { p_bg() };
                let ghost = tint(base, p_accent(), if light { 0.07 } else { 0.06 });
                let mut step = len;
                while step < MAX_STEPS {
                    let x = x_of(step);
                    if x > grid.right() { break; }
                    if x + step_w >= grid.left() { gp.rect_filled(step_key(x, step, step_w, row), rr(3.0), ghost); }
                    step += 1;
                }
            }
            gp.hline(row.x_range(), row.bottom(), Stroke::new(1.0, surface_edge()));
        }
        // bars are marked through all lanes, inside the gap between two beats
        for step in (0..=len).step_by(16) {
            let x = x_of(step);
            if x < grid.left() || x > grid.right() { continue; }
            gp.vline(x, grid.y_range(), Stroke::new(1.0, outline().gamma_multiply(0.7)));
        }

        // the tools: the pencil switches a step and paints the same way along the lane, the brush puts hits on the grid,
        // the eraser and the right button take them away, the select tool (or Ctrl with any tool) takes a box of steps
        let tool = ctx.data(|d| d.get_temp::<u8>(egui::Id::new(TOOL))).unwrap_or(0);
        let sel_id = egui::Id::new(SEL);
        let mut sel: Vec<(usize, usize)> = ctx.data(|d| d.get_temp::<(usize, Vec<(usize, usize)>)>(sel_id))
            .filter(|(pattern, _)| *pattern == pi).map(|(_, cells)| cells).unwrap_or_default();
        sel.retain(|&(lane, step)| lane < count && step < len && self.project.patterns[pi].drums[lane][step].on);
        let cells = grid.with_max_x((grid.left() + len as f32 * step_w - offset).min(grid.right()));
        let hit = ui.interact(cells, id.with("cells"), Sense::click_and_drag());
        let paint_id = id.with("paint");
        let box_id = id.with("box");
        let move_id = id.with("move");
        let pointer = hit.interact_pointer_pos();
        let lane_at = |y: f32| (0..count).find(|&lane| y >= row_top(lane) && y < row_top(lane) + lane_h);
        let (pressed, primary, command, shift) = ui.input(|i| (i.pointer.primary_pressed(), i.pointer.primary_down(), i.modifiers.command, i.modifiers.shift));
        let selecting = tool == 3 || command;
        let is_on = |app: &Self, lane: usize, step: usize| app.project.patterns[pi].drums[lane][step].on;
        // a quick tap can press and let go within one frame: it still counts as a press
        let tap = pressed && hit.clicked();
        if let Some(point) = pointer.filter(|_| (hit.is_pointer_button_down_on() && primary) || tap) {
            let at = lane_at(point.y).zip(step_at(point.x));
            if pressed {
                if selecting {
                    match at {
                        // a press on a selected step (or, with the select tool, on any hit) starts moving the selection
                        Some(cell) if sel.contains(&cell) => ui.data_mut(|d| d.insert_temp(move_id, cell)),
                        Some(cell) if tool == 3 && is_on(self, cell.0, cell.1) => {
                            if !shift { sel.clear(); }
                            sel.push(cell);
                            ui.data_mut(|d| d.insert_temp(move_id, cell));
                        }
                        _ => {
                            if !shift { sel.clear(); }
                            ui.data_mut(|d| d.insert_temp(box_id, point));
                        }
                    }
                } else if let Some((lane, step)) = at {
                    selected = lane;
                    sel.clear();
                    let on = match tool { 2 => false, 1 => true, _ => !is_on(self, lane, step) };
                    let step = if tool == 1 { step / snap * snap } else { step };
                    self.m_playlist_undo_step();
                    if tool != 1 || step % snap == 0 { self.drum_set_step(lane, step, on); }
                    ui.data_mut(|d| d.insert_temp(paint_id, (lane, on, step)));
                    if on && !self.playing() { self.shared.send(Cmd::DrumHit { lane, vel: 100 }); }
                }
            } else if let Some((lane, on, last)) = ui.data(|d| d.get_temp::<(usize, bool, usize)>(paint_id)) {
                // a fast drag jumps over cells: fill everything between the last one and this one
                if let Some(step) = step_at(point.x) {
                    for between in last.min(step)..=last.max(step) {
                        if tool == 1 && between % snap != 0 { continue; }
                        self.drum_set_step(lane, between, on);
                    }
                    ui.data_mut(|d| d.insert_temp(paint_id, (lane, on, step)));
                }
            }
        }
        if !primary { ui.data_mut(|d| d.remove::<(usize, bool, usize)>(paint_id)); }
        // the box being drawn, and what it takes when the button comes up
        if let Some(origin) = ui.data(|d| d.get_temp::<Pos2>(box_id)) {
            let now = ctx.pointer_interact_pos().unwrap_or(origin);
            let area = Rect::from_two_pos(origin, now);
            if primary {
                p.rect_filled(area.intersect(grid), 0.0, p_accent().gamma_multiply(0.12));
                p.rect_stroke(area.intersect(grid), 0.0, Stroke::new(1.2, p_accent()));
            } else {
                for lane in 0..count {
                    let row = Rect::from_min_size(pos2(grid.left(), row_top(lane)), vec2(grid.width(), lane_h));
                    for step in 0..len {
                        if is_on(self, lane, step) && step_key(x_of(step), step, step_w, row).intersects(area) && !sel.contains(&(lane, step)) {
                            sel.push((lane, step));
                        }
                    }
                }
                ui.data_mut(|d| d.remove::<Pos2>(box_id));
            }
        }
        // moving the selection: by whole grid cells sideways, by pads up and down
        if let Some((from_lane, from_step)) = ui.data(|d| d.get_temp::<(usize, usize)>(move_id)) {
            let now = ctx.pointer_interact_pos();
            let target = now.and_then(|at| lane_at(at.y.clamp(grid.top(), grid.bottom() - 1.0)).zip(Some(((at.x - grid.left() + offset) / step_w).floor() as i64)));
            let (dl, ds) = target.map_or((0, 0), |(lane, step)| {
                let ds = step - from_step as i64;
                (lane as i64 - from_lane as i64, (ds as f64 / snap as f64).round() as i64 * snap as i64)
            });
            let lo_lane = sel.iter().map(|c| c.0).min().unwrap_or(0) as i64;
            let hi_lane = sel.iter().map(|c| c.0).max().unwrap_or(0) as i64;
            let lo_step = sel.iter().map(|c| c.1).min().unwrap_or(0) as i64;
            let hi_step = sel.iter().map(|c| c.1).max().unwrap_or(0) as i64;
            let dl = dl.clamp(-lo_lane, count as i64 - 1 - hi_lane);
            let ds = ds.clamp(-lo_step, len as i64 - 1 - hi_step);
            if primary {
                for &(lane, step) in &sel {
                    let (lane, step) = ((lane as i64 + dl) as usize, (step as i64 + ds) as usize);
                    let row = Rect::from_min_size(pos2(grid.left(), row_top(lane)), vec2(grid.width(), lane_h));
                    let key = step_key(x_of(step), step, step_w, row);
                    p.rect_stroke(key, rr(5.0), Stroke::new(2.0, ink()));
                }
            } else {
                if dl != 0 || ds != 0 {
                    let moved: Vec<(usize, usize, Step)> = sel.iter().map(|&(lane, step)| {
                        ((lane as i64 + dl) as usize, (step as i64 + ds) as usize, self.project.patterns[pi].drums[lane][step])
                    }).collect();
                    let mut writes: Vec<(usize, usize, Option<Step>)> = sel.iter().map(|&(lane, step)| (lane, step, None)).collect();
                    writes.extend(moved.iter().map(|&(lane, step, cell)| (lane, step, Some(cell))));
                    self.drum_write(&ctx, &writes);
                    sel = moved.iter().map(|&(lane, step, _)| (lane, step)).collect();
                }
                ui.data_mut(|d| d.remove::<(usize, usize)>(move_id));
            }
        }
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

        // the editing keys of the Playlist, while the pointer is over the Drum Rack
        if ui.rect_contains_pointer(full) {
            // the frame number is read before the data is locked: reading the context inside its own lock hangs
            let frame = ctx.cumulative_pass_nr();
            ctx.data_mut(|d| d.insert_temp(egui::Id::new(KEYS), frame));
        }
        if drum_has_keys(&ctx) && !ctx.wants_keyboard_input() {
            let (copy, cut, paste) = ui.input(|i| (i.events.iter().any(|e| matches!(e, egui::Event::Copy)),
                i.events.iter().any(|e| matches!(e, egui::Event::Cut)), i.events.iter().any(|e| matches!(e, egui::Event::Paste(_)))));
            let (dup, all, del) = ui.input_mut(|i| (i.consume_key(egui::Modifiers::COMMAND, egui::Key::D),
                i.consume_key(egui::Modifiers::COMMAND, egui::Key::A),
                i.consume_key(egui::Modifiers::NONE, egui::Key::Delete) | i.consume_key(egui::Modifiers::NONE, egui::Key::Backspace)));
            if !sel.is_empty() && ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape)) { sel.clear(); }
            // Shift+Tab: the last bar with hits repeats to the end, with a soft pickup on the last sixteenth
            if ui.input_mut(|i| i.consume_key(egui::Modifiers::SHIFT, egui::Key::Tab)) {
                if let Some(done) = self.project.patterns.get_mut(pi).and_then(crate::continuation::continue_drums) {
                    self.project.fit_clips_to_pattern(pi);
                    self.m_playlist_undo_step();
                    self.arr.msg = format!("Такт {} продолжен ещё на {} со сбивкой{}", done.source_bar + 1, done.bars,
                        if done.grew { " (паттерн удлинён)" } else { "" });
                } else {
                    self.arr.msg = "Нечего продолжать: в рэке нет ударов".into();
                }
            }
            let values = |app: &Self, cells: &[(usize, usize)]| -> Vec<(usize, usize, Step)> {
                cells.iter().map(|&(lane, step)| (lane, step, app.project.patterns[pi].drums[lane][step])).collect()
            };
            if (copy || cut) && !sel.is_empty() {
                ctx.data_mut(|d| d.insert_temp(egui::Id::new(CLIPBOARD), values(self, &sel)));
                self.arr.msg = format!("Скопировано шагов: {} · Ctrl+V вставит под курсором", sel.len());
            }
            if (cut || del) && !sel.is_empty() {
                let writes: Vec<_> = sel.iter().map(|&(lane, step)| (lane, step, None)).collect();
                self.drum_write(&ctx, &writes);
                sel.clear();
            }
            if all {
                sel = (0..count).flat_map(|lane| (0..len).map(move |step| (lane, step))).filter(|&(lane, step)| is_on(self, lane, step)).collect();
            }
            if paste {
                let copied: Vec<(usize, usize, Step)> = ctx.data(|d| d.get_temp(egui::Id::new(CLIPBOARD))).unwrap_or_default();
                if let Some(first) = copied.iter().map(|c| c.1).min() {
                    // under the pointer if it is over the steps, else where the steps were copied from
                    let at = ctx.pointer_hover_pos().filter(|at| cells.contains(*at)).and_then(|at| step_at(at.x)).map(|step| step / snap * snap).unwrap_or(first);
                    let placed: Vec<(usize, usize, Option<Step>)> = copied.iter().filter(|c| c.0 < count)
                        .map(|&(lane, step, cell)| (lane, step - first + at, Some(cell))).filter(|c| c.1 < MAX_STEPS).collect();
                    self.drum_write(&ctx, &placed);
                    sel = placed.iter().map(|c| (c.0, c.1)).collect();
                }
            }
            if dup && !sel.is_empty() {
                // right after the selection, by its own length rounded up to the grid
                let (lo, hi) = (sel.iter().map(|c| c.1).min().unwrap_or(0), sel.iter().map(|c| c.1).max().unwrap_or(0));
                let span = (hi - lo + 1).div_ceil(snap) * snap;
                let placed: Vec<(usize, usize, Option<Step>)> = values(self, &sel).into_iter()
                    .map(|(lane, step, cell)| (lane, step + span, Some(cell))).filter(|c| c.1 < MAX_STEPS).collect();
                self.drum_write(&ctx, &placed);
                sel = placed.iter().map(|c| (c.0, c.1)).collect();
            }
        }
        // the selected steps carry a frame
        for &(lane, step) in &sel {
            if lane >= count { continue; }
            let row = Rect::from_min_size(pos2(grid.left(), row_top(lane)), vec2(grid.width(), lane_h));
            let key = step_key(x_of(step), step, step_w, row);
            if key.intersects(grid) { p.with_clip_rect(grid).rect_stroke(key.expand(1.0), rr(6.0), Stroke::new(2.0, p_accent())); }
        }
        ctx.data_mut(|d| d.insert_temp(sel_id, (self.project.patterns.len().min(pi), sel)));

        // the cards, drawn like the track cards of the Playlist
        let mut fill = None;
        let mut remove = None;
        for lane in 0..count {
            let row = Rect::from_min_size(pos2(view.left(), row_top(lane)), vec2(NAMES_W, lane_h));
            let card = row.shrink2(vec2(3.0, 2.0));
            let color = lane_col(lane);
            p.rect_filled(card, rr(7.0), lane_card(color, if lane == selected { 0.34 } else { 0.16 }));
            p.rect_filled(Rect::from_min_size(row.min + vec2(2.0, 3.0), vec2(4.0, lane_h - 6.0)), 2.0, color);
            let sample = self.project.drum_samples.get(lane).and_then(Option::as_ref).map_or("Встроенный".to_owned(), |s| s.name.clone());
            let name = self.project.pad_name(lane);
            let head_y = if compact { card.center().y } else { card.top() + 14.0 };
            let text = Rect::from_min_max(card.min + vec2(12.0, 0.0), card.max - vec2(if compact { 112.0 } else { 56.0 }, 0.0));
            playlist_label(&p, text, if compact { card.center().y } else { card.top() + 12.0 }, &name, if self.project.pad_mix(lane).0 { muted() } else { ink() });
            if lane_h >= 68.0 { fit_label(&p, text, card.top() + 29.0, &sample, muted(), fs(10.0)); }

            let body = ui.interact(card, id.with(("card", lane)), Sense::click()).on_hover_text(format!("{name} · {sample} · правый клик — меню пэда"));
            if body.clicked() {
                selected = lane;
                self.shared.send(Cmd::DrumHit { lane, vel: 112 });
            }
            let mut own_sound = None;
            body.context_menu(|ui| {
                selected = lane;
                // any sound file from the disk, not only the library
                if ui.button("Загрузить свой звук…").clicked() {
                    ui.close_menu();
                    own_sound = rfd::FileDialog::new().set_title("Звук для пэда")
                        .add_filter("Звук", &crate::project::AUDIO_EXTS).pick_file();
                }
                if let Some(op) = self.album_pad_menu(ui, lane, count) { fill = Some((lane, op)); }
                if lane >= NUM_DRUMS {
                    ui.separator();
                    if ui.button(RichText::new("Удалить пэд").color(RED)).clicked() { remove = Some(lane); ui.close_menu(); }
                }
            });
            let dots = Rect::from_center_size(pos2(card.right() - 15.0, head_y), vec2(26.0, 22.0));
            let dots_hit = ui.interact(dots, id.with(("sound", lane)), Sense::click()).on_hover_text("Звук пэда");
            for dx in [-5.0, 0.0, 5.0] { p.circle_filled(dots.center() + vec2(dx, 0.0), 1.4, if dots_hit.hovered() { ink() } else { muted() }); }
            if dots_hit.clicked() {
                selected = lane;
                ctx.data_mut(|d| d.insert_temp(egui::Id::new("m_drum_sound_sheet"), lane));
            }
            let notes = Rect::from_center_size(pos2(card.right() - 42.0, head_y), vec2(26.0, 22.0));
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
            // a file dragged from the Windows file manager lands on the pad under the pointer
            if own_sound.is_none() && ui.rect_contains_pointer(card) {
                own_sound = browser::dropped_wavs(&ctx).into_iter().next();
            }
            if ui.rect_contains_pointer(card) && ctx.input(|i| !i.raw.hovered_files.is_empty()) {
                p.rect_stroke(card, rr(7.0), Stroke::new(2.0, p_accent()));
            }
            if let Some(path) = own_sound {
                selected = lane;
                if self.lib.assign(&mut self.project, lane, &path) {
                    self.m_playlist_undo_step();
                    self.publish_edits();
                }
                self.arr.msg.clone_from(&self.lib.message);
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

            let before = self.project.pad_mix(lane);
            let (mut mute, mut solo, mut volume, pan) = before;
            let controls = if compact { Rect::from_min_max(pos2(card.right() - 110.0, card.center().y - 11.0), pos2(card.right() - 56.0, card.center().y + 11.0)) }
                else { Rect::from_min_max(pos2(row.left() + 14.0, card.bottom() - 25.0), pos2(card.right() - 6.0, card.bottom() - 3.0)) };
            for (index, label, state, on_color, hint) in [(0, "M", &mut mute, RED, "Выключить пэд"), (1, "S", &mut solo, AMBER, "Соло")] {
                let r = Rect::from_min_size(pos2(controls.left() + index as f32 * 27.0, controls.center().y - 10.0), vec2(24.0, 20.0));
                let button = ui.interact(r, id.with((label, lane)), Sense::click()).on_hover_text(hint);
                if button.clicked() { *state = !*state; }
                p.rect_filled(r, rr(5.0), if *state { on_color } else { theme::INSET().gamma_multiply(0.75) });
                p.rect_stroke(r, rr(5.0), Stroke::new(1.0, if button.hovered() { ink() } else { theme::MID() }));
                p.text(r.center(), Align2::CENTER_CENTER, label, FontId::proportional(fs(11.0)), if *state { theme::DARK_INK() } else { ink() });
            }
            if !compact {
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
            }
            if (mute, solo, volume, pan) != before {
                self.project.set_pad_mix(lane, (mute, solo, volume, pan));
                self.publish_edits();
            }
        }
        // a new pad under the last one
        if count < MAX_PADS {
            let row = Rect::from_min_size(pos2(view.left(), row_top(count - 1) + lane_h + if shown.is_some_and(|o| o == count - 1) { roll_h } else { 0.0 }), vec2(NAMES_W, lane_h.min(36.0)));
            let card = row.shrink2(vec2(3.0, 2.0));
            let add = ui.interact(card, id.with("add_pad"), Sense::click()).on_hover_text("Новый пэд: потом перетащи на него сэмпл из браузера");
            p.rect_filled(card, rr(7.0), if add.hovered() { selected_fill() } else { Color32::TRANSPARENT });
            p.rect_stroke(card, rr(7.0), Stroke::new(1.0, if add.hovered() { p_accent() } else { surface_edge() }));
            p.text(card.center(), Align2::CENTER_CENTER, "+ Пэд", FontId::proportional(fs(12.0)), if add.hovered() { ink() } else { muted() });
            if add.clicked() {
                self.m_playlist_undo_step();
                if let Some(lane) = self.project.add_pad() { selected = lane; }
                self.publish_edits();
            }
        }
        if let Some((lane, op)) = fill { self.drum_fill(&ctx, lane, op, len); }
        if let Some(lane) = remove {
            self.m_playlist_undo_step();
            self.project.remove_pad(lane);
            selected = selected.min(self.project.pad_count - 1);
            if open.is_some_and(|o| o >= lane) { open = None; }
            self.publish_edits();
        }

        let _ = roll_area;

        // the bottom panel, built like the mixer's: the pad's own settings and the graph's tabs as cards
        p.rect_filled(strip, 0.0, bar_fill());
        p.hline(strip.x_range(), strip.top(), Stroke::new(2.0, p_accent()));
        let labels = ["Velocity", "Pan", "Pitch", "Chance"].map(ru);
        let selected = selected.min(self.project.pad_count.max(1) - 1);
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
        p.text(name.left_center() + vec2(12.0, 0.0), Align2::LEFT_CENTER, self.project.pad_name(selected), FontId::proportional(fs(13.0)), ink());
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
        let cells = 4 + if has_sample { 3 } else { 0 } + usize::from(active.is_some());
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
        let mix = self.project.pad_mix(selected);
        let (mut volume, mut pan) = (mix.2, mix.3);
        knob(ui, &mut slot, "volume", "Громк", &mut volume, 0.0, 1.0, 0.8);
        knob(ui, &mut slot, "pan", "Пан", &mut pan, -1.0, 1.0, 0.0);
        if (volume, pan) != (mix.2, mix.3) {
            self.project.set_pad_mix(selected, (mix.0, mix.1, volume, pan));
            self.publish_edits();
        }
        // where the pad plays: the master or a channel of the node mixer
        let r = cell(1, slot, cells, 1);
        slot += 1;
        let out = self.project.pad_out(selected);
        let out_name = out.map_or_else(|| "Мастер".to_owned(), |insert| self.node_insert_name(insert));
        let hit = ui.interact(r, id.with("pad_out"), Sense::click()).on_hover_text("Куда играет пэд: мастер или канал микшера");
        p.rect_filled(r, rr(7.0), if hit.hovered() { selected_fill() } else { card_fill() });
        fit_label(&p, r.shrink2(vec2(8.0, 0.0)), r.center().y, &format!("→ {out_name}"), ink(), fs(11.0));
        let menu = hit.id.with("menu");
        if hit.clicked() { ui.memory_mut(|m| m.toggle_popup(menu)); }
        egui::popup::popup_below_widget(ui, menu, &hit, egui::PopupCloseBehavior::CloseOnClick, |ui| {
            ui.set_min_width(160.0);
            self.album_pad_out_menu(ui, selected);
        });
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
        p.text(label.min + vec2(12.0, 8.0), Align2::LEFT_TOP, self.project.pad_name(selected), FontId::proportional(fs(13.0)), ink());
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
                for lane in 0..count.min(self.project.patterns[pi].drums.len()) {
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
            // the right sidebar's piano roll draws as many steps as the lanes have
            d.insert_temp(egui::Id::new("album_drum_len"), len);
        });
    }

    /// The piano roll of the opened pad, as a right sidebar like the clip editor: the hits of the pad by pitch.
    fn album_drum_roll_sidebar(&mut self, ctx: &egui::Context) {
        let open_id = egui::Id::new("m_drum_roll_lane");
        let Some(lane) = ctx.data(|d| d.get_temp::<usize>(open_id)).filter(|&lane| lane < self.project.pad_count) else { return };
        let len = ctx.data(|d| d.get_temp::<usize>(egui::Id::new("album_drum_len"))).unwrap_or(16).max(1);
        if self.project.current_pattern >= self.project.patterns.len() { return; }
        let width = (ctx.screen_rect().width() * 0.30).clamp(400.0, 620.0);
        let mut close = false;
        egui::SidePanel::right("album_drum_roll_panel").exact_width(width).resizable(false)
            .frame(Frame::none().fill(bar_fill()).inner_margin(10.0)).show(ctx, |ui| {
                mobile_visuals(ui);
                let top = ui.cursor().top();
                ui.allocate_ui_with_layout(vec2(ui.available_width(), 30.0), egui::Layout::left_to_right(egui::Align::Center), |ui| {
                    let (mark, _) = ui.allocate_exact_size(vec2(4.0, 18.0), Sense::hover());
                    ui.painter().rect_filled(mark, 2.0, lane_col(lane));
                    ui.label(RichText::new(format!("Пиано-ролл · {}", self.project.pad_name(lane))).size(fs(14.0)).strong().color(ink()));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| { close = close_button(ui); });
                });
                ui.painter().hline(ui.clip_rect().x_range(), top + 39.5, Stroke::new(1.0, surface_edge()));
                ui.add_space(12.0);
                ui.label(RichText::new("клик — удар на этой высоте · правая кнопка стирает · колесо — высота, Shift + колесо — по шагам")
                    .size(fs(10.0)).color(muted()));
                ui.add_space(4.0);
                let (full, _) = ui.allocate_exact_size(ui.available_size(), Sense::hover());
                // a ruler of bars and beats over the roll; dragging it moves through the steps
                let keys_w = 60.0;
                let ruler = Rect::from_min_max(pos2(full.left() + keys_w, full.top()), pos2(full.right(), full.top() + 24.0));
                let area = Rect::from_min_max(pos2(full.left(), ruler.bottom()), full.max);
                let step_w = ((area.width() - keys_w) / 16.0).max(14.0);
                let offset_id = egui::Id::new(("album_drum_roll_offset", lane));
                let max_offset = (len as f32 * step_w - (area.width() - keys_w)).max(0.0);
                let mut offset = ctx.data(|d| d.get_temp::<f32>(offset_id)).unwrap_or(0.0).clamp(0.0, max_offset);
                if ui.rect_contains_pointer(full) {
                    let sideways = ui.input_mut(|i| std::mem::take(&mut i.smooth_scroll_delta.x));
                    offset = (offset - sideways).clamp(0.0, max_offset);
                }
                let ruler_hit = ui.interact(ruler, egui::Id::new("album_drum_roll_ruler"), Sense::drag());
                if ruler_hit.dragged() { offset = (offset - ruler_hit.drag_delta().x).clamp(0.0, max_offset); }
                let p = ui.painter_at(ruler);
                p.rect_filled(ruler, 0.0, card_fill());
                for step in (0..len).step_by(4) {
                    let x = ruler.left() + step as f32 * step_w - offset;
                    let bar = step % 16 == 0;
                    p.vline(x, egui::Rangef::new(ruler.bottom() - if bar { 12.0 } else { 6.0 }, ruler.bottom()), Stroke::new(1.0, outline()));
                    let label = if bar { format!("{}", step / 16 + 1) } else { format!("{}.{}", step / 16 + 1, step % 16 / 4 + 1) };
                    p.text(pos2(x + 4.0, ruler.center().y), Align2::LEFT_CENTER, label, FontId::proportional(fs(if bar { 12.0 } else { 9.0 })), if bar { ink() } else { muted() });
                }
                self.album_drum_roll(ui, lane, drum_roll::RollSpace { area, steps_left: area.left() + keys_w, step_w, offset, len });
                ctx.data_mut(|d| d.insert_temp(offset_id, offset));
            });
        if close { ctx.data_mut(|d| d.remove::<usize>(open_id)); }
    }

    /// The menu of a pad (right click on its card): quick patterns, sound, output, name.
    fn album_pad_menu(&mut self, ui: &mut Ui, lane: usize, _count: usize) -> Option<Fill> {
        let mut op = None;
        ui.set_min_width(190.0);
        ui.label(RichText::new(self.project.pad_name(lane)).strong());
        let mut name = self.project.pads[lane].name.clone();
        ui.horizontal(|ui| {
            ui.label("Имя");
            if ui.add(egui::TextEdit::singleline(&mut name).desired_width(120.0).hint_text(self.project.pad_name(lane))).changed() {
                self.project.pads[lane].name = name.chars().take(24).collect();
            }
        });
        ui.separator();
        ui.menu_button("Быстрый паттерн", |ui| {
            for (label, fill) in [("Каждая доля (1/4)", Fill::Every(4)), ("Каждая восьмая (1/8)", Fill::Every(2)), ("Каждая шестнадцатая", Fill::Every(1)),
                ("Через такт (1/2)", Fill::Every(8)), ("Офбиты", Fill::Offbeat), ("Случайно", Fill::Random)] {
                if ui.button(label).clicked() { op = Some(fill); ui.close_menu(); }
            }
            ui.separator();
            if ui.button("Сдвиг на шаг влево").clicked() { op = Some(Fill::Shift(-1)); ui.close_menu(); }
            if ui.button("Сдвиг на шаг вправо").clicked() { op = Some(Fill::Shift(1)); ui.close_menu(); }
        });
        if ui.button("Копировать шаги").clicked() { op = Some(Fill::Copy); ui.close_menu(); }
        let has_copy = ui.ctx().data(|d| d.get_temp::<Vec<Step>>(egui::Id::new("album_pad_clipboard")).is_some());
        if ui.add_enabled(has_copy, egui::Button::new("Вставить шаги")).clicked() { op = Some(Fill::Paste); ui.close_menu(); }
        if ui.button("Очистить шаги").clicked() { op = Some(Fill::Clear); ui.close_menu(); }
        ui.separator();
        ui.menu_button("Выход", |ui| self.album_pad_out_menu(ui, lane));
        if lane >= NUM_DRUMS {
            ui.menu_button("Встроенный звук", |ui| {
                for (kind, label) in DRUM_NAMES.iter().enumerate() {
                    if ui.selectable_label(self.project.pads[lane].kind as usize == kind, *label).clicked() {
                        self.project.pads[lane].kind = kind as u8;
                        self.publish_edits();
                        self.shared.send(Cmd::DrumHit { lane, vel: 112 });
                        ui.close_menu();
                    }
                }
            });
        }
        if ui.button("Звук пэда…").clicked() {
            ui.ctx().data_mut(|d| d.insert_temp(egui::Id::new("m_drum_sound_sheet"), lane));
            ui.close_menu();
        }
        op
    }

    /// The master and the channels of the node mixer, to send a pad to.
    fn album_pad_out_menu(&mut self, ui: &mut Ui, lane: usize) {
        self.project.ensure_insert_roles();
        let now = self.project.pad_out(lane);
        let mut choice = None;
        if ui.selectable_label(now.is_none(), "Мастер").clicked() { choice = Some(None); }
        for insert in 0..NUM_INSERTS {
            if self.project.insert_role(insert) != crate::mixer::ROLE_CHANNEL { continue; }
            if ui.selectable_label(now == Some(insert), self.node_insert_name(insert)).clicked() { choice = Some(Some(insert)); }
        }
        if let Some(out) = choice.filter(|out| *out != now) {
            self.m_playlist_undo_step();
            self.project.set_pad_out(lane, out);
            self.publish_edits();
            ui.close_menu();
        }
    }

    /// Writes steps of the open Drum Rack clip (`None` empties the step) as one undo step; a step past the end
    /// lengthens the pattern and its clip by whole beats.
    fn drum_write(&mut self, ctx: &egui::Context, writes: &[(usize, usize, Option<Step>)]) {
        if writes.is_empty() { return; }
        let source = self.project.current_pattern;
        let Some(index) = self.m_drum_rack_clip().or_else(|| self.m_create_drum_rack_clip(source)) else { return };
        let pi = self.project.arrangement.clips[index].pattern;
        let last = writes.iter().filter(|w| w.2.is_some()).map(|w| w.1).max().unwrap_or(0);
        let now = self.drum_steps_now();
        if last >= now {
            // drum_change_beats keeps its own undo step
            self.drum_change_beats(ctx, (last + 1 - now).div_ceil(4) as i32);
        } else {
            self.m_playlist_undo_step();
        }
        let Some(pattern) = self.project.patterns.get_mut(pi) else { return };
        for &(lane, step, cell) in writes {
            if let Some(slot) = pattern.drums.get_mut(lane).and_then(|lane| lane.get_mut(step)) {
                *slot = cell.unwrap_or_default();
            }
        }
        self.project.current_pattern = pi;
        self.publish_edits();
    }

    /// Writes a quick pattern into a pad's steps of the open Drum Rack clip.
    fn drum_fill(&mut self, ctx: &egui::Context, lane: usize, op: Fill, len: usize) {
        let clip_id = egui::Id::new("album_pad_clipboard");
        let source = self.project.current_pattern;
        let index = self.m_drum_rack_clip().or_else(|| self.m_create_drum_rack_clip(source));
        let Some(index) = index else { return };
        let pi = self.project.arrangement.clips[index].pattern;
        let Some(steps) = self.project.patterns.get(pi).and_then(|p| p.drums.get(lane)).cloned() else { return };
        let len = len.min(steps.len()).max(1);
        if let Fill::Copy = op {
            ctx.data_mut(|d| d.insert_temp(clip_id, steps[..len].to_vec()));
            return;
        }
        let copied: Vec<Step> = ctx.data(|d| d.get_temp(clip_id)).unwrap_or_default();
        self.m_playlist_undo_step();
        let hit = |on: bool| Step { on, vel: 100, ..Step::default() };
        let mut seed = (self.shared.position.load(Ordering::Relaxed) as u64 ^ 0x9E37_79B9_7F4A_7C15).wrapping_add(lane as u64 * 7919) | 1;
        let mut next = Vec::with_capacity(len);
        for step in 0..len {
            next.push(match op {
                Fill::Every(n) => hit(step % n == 0),
                Fill::Offbeat => hit(step % 4 == 2),
                Fill::Random => {
                    seed ^= seed << 13; seed ^= seed >> 7; seed ^= seed << 17;
                    // the downbeats a little more often, as a drummer would
                    let chance = if step % 4 == 0 { 45 } else { 22 };
                    hit(seed % 100 < chance)
                }
                Fill::Shift(by) => steps[(step as i64 - by as i64).rem_euclid(len as i64) as usize],
                Fill::Clear => Step::default(),
                Fill::Paste => copied.get(step).copied().unwrap_or_default(),
                Fill::Copy => steps[step],
            });
        }
        if let Some(cells) = self.project.patterns.get_mut(pi).and_then(|p| p.drums.get_mut(lane)) {
            cells[..len].copy_from_slice(&next);
        }
        self.project.current_pattern = pi;
        self.publish_edits();
    }

    /// The pad mode: up to 16 pads in a 4×4 grid. A click or a key plays the pad; with "Запись" on and the
    /// song playing, the hit is written into the step under the playhead.
    fn album_drum_pads(&mut self, ui: &mut Ui, area: Rect, pi: usize, len: usize, count: usize, selected: &mut usize) {
        let ctx = ui.ctx().clone();
        let frame = ctx.cumulative_pass_nr();
        ctx.data_mut(|d| d.insert_temp(egui::Id::new(PAD_KEYS), frame));
        let rec_id = egui::Id::new("album_drum_pad_rec");
        let mut rec = ctx.data(|d| d.get_temp::<bool>(rec_id)).unwrap_or(false);
        let p = ui.painter_at(area);
        p.rect_filled(area, 0.0, p_bg());
        let bar = Rect::from_min_size(area.min, vec2(area.width(), 30.0));
        let rec_r = Rect::from_min_size(bar.min + vec2(4.0, 2.0), vec2(150.0, 26.0));
        let rec_hit = ui.interact(rec_r, rec_id, Sense::click()).on_hover_text("Пока играет песня, удары пишутся в шаги под курсором");
        p.rect_filled(rec_r, rr(6.0), if rec { RED } else if rec_hit.hovered() { selected_fill() } else { card_fill() });
        p.text(rec_r.center(), Align2::CENTER_CENTER, if rec { "● Запись в шаги" } else { "○ Запись в шаги" }, FontId::proportional(fs(11.0)), if rec { theme::DARK_INK() } else { ink() });
        if rec_hit.clicked() { rec = !rec; ctx.data_mut(|d| d.insert_temp(rec_id, rec)); }
        p.text(pos2(rec_r.right() + 12.0, bar.center().y), Align2::LEFT_CENTER, "клавиши 1-4 · Q-R · A-F · Z-V", FontId::proportional(fs(11.0)), muted());
        let board = Rect::from_min_max(pos2(area.left() + 4.0, bar.bottom() + 8.0), pos2(area.right() - 4.0, area.bottom() - STRIP_H - 8.0));
        let side = ((board.width() - 30.0) / 4.0).min((board.height() - 30.0) / 4.0).max(40.0);
        let left = board.center().x - (side * 4.0 + 30.0) * 0.5;
        let mut struck: Vec<usize> = ctx.data_mut(|d| d.remove_temp::<Vec<usize>>(egui::Id::new(PAD_QUEUE))).unwrap_or_default();
        struck.retain(|&lane| lane < count);
        let flash_id = egui::Id::new("album_drum_pad_flash");
        let mut flash: Vec<f64> = ctx.data(|d| d.get_temp(flash_id)).unwrap_or_else(|| vec![0.0; MAX_PADS]);
        let now = ctx.input(|i| i.time);
        let keys = ["1", "2", "3", "4", "Q", "W", "E", "R", "A", "S", "D", "F", "Z", "X", "C", "V"];
        for n in 0..MAX_PADS {
            let r = Rect::from_min_size(pos2(left + (n % 4) as f32 * (side + 10.0), board.top() + (n / 4) as f32 * (side + 10.0)), vec2(side, side));
            if n >= count {
                if n == count {
                    let add = ui.interact(r, egui::Id::new(("album_pad_add", n)), Sense::click());
                    p.rect_stroke(r, rr(10.0), Stroke::new(1.0, if add.hovered() { p_accent() } else { surface_edge() }));
                    p.text(r.center(), Align2::CENTER_CENTER, "+ Пэд", FontId::proportional(fs(13.0)), muted());
                    if add.clicked() {
                        self.m_playlist_undo_step();
                        self.project.add_pad();
                        self.publish_edits();
                    }
                } else {
                    p.rect_filled(r, rr(10.0), card_fill().gamma_multiply(0.35));
                }
                continue;
            }
            let hit = ui.interact(r, egui::Id::new(("album_pad", n)), Sense::click());
            if hit.is_pointer_button_down_on() && ui.input(|i| i.pointer.primary_pressed()) { struck.push(n); }
            hit.context_menu(|ui| {
                if let Some(op) = self.album_pad_menu(ui, n, count) { self.drum_fill(&ctx, n, op, len); }
            });
            let color = lane_col(n);
            let lit = ((now - flash.get(n).copied().unwrap_or(0.0)) / 0.18).clamp(0.0, 1.0) as f32;
            let glow = 1.0 - lit;
            let fill = tint(lane_card(color, 0.25), color, 0.25 + glow * 0.6);
            p.rect_filled(r, rr(10.0), fill);
            p.rect_stroke(r, rr(10.0), Stroke::new(if n == *selected { 2.0 } else { 1.0 }, if n == *selected { ink() } else { color.gamma_multiply(0.7) }));
            fit_label(&p, Rect::from_min_max(r.min + vec2(10.0, 0.0), pos2(r.right() - 10.0, r.top() + 28.0)), r.top() + 16.0, &self.project.pad_name(n), ink(), fs(13.0));
            p.text(r.right_bottom() - vec2(10.0, 10.0), Align2::RIGHT_BOTTOM, keys[n], FontId::proportional(fs(12.0)), muted());
            if glow > 0.0 { ctx.request_repaint(); }
        }
        for &lane in &struck {
            *selected = lane;
            if let Some(at) = flash.get_mut(lane) { *at = now; }
            self.shared.send(Cmd::DrumHit { lane, vel: 112 });
            if rec {
                if let Some(step) = self.drum_play_step(pi, len) {
                    self.m_playlist_undo_step();
                    self.drum_set_step(lane, step, true);
                }
            }
        }
        ctx.data_mut(|d| d.insert_temp(flash_id, flash));
    }
}

/// The key of one step: a wider gap opens before every beat, so fours can be counted at a glance.
fn step_key(x: f32, step: usize, step_w: f32, row: Rect) -> Rect {
    // tiles with a small gap between them and a wider one between beats
    let gap = (step_w * 0.12).clamp(1.5, 3.0);
    let beat = if step % 4 == 0 { gap + 1.5 } else { gap };
    let end = if step % 4 == 3 { gap + 1.5 } else { gap };
    // a tile at most about half again as tall as it is wide, in the middle of the row (tall rows made long bars)
    let inset = (row.height() * 0.16).clamp(5.0, 12.0);
    let width = (step_w - beat - end).max(1.0);
    let height = (row.height() - inset * 2.0).min((width * 1.45).max(18.0));
    let top = row.center().y - height * 0.5;
    Rect::from_min_max(pos2(x + beat, top), pos2(x + step_w - end, top + height))
}
