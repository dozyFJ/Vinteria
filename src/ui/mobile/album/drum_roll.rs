//! The mini Piano Roll under an opened pad of the Drum Rack: the pad's steps written by pitch, one hit per step.
//! It looks like the Piano Roll of a MIDI clip: a keyboard on the left, the same rows and lines.
use super::*;
use crate::ui::theme;

const ROW_H: f32 = 15.0;
const KEYS_W: f32 = 60.0;
const RANGE: i32 = 24;

/// What the press in the mini roll started: writing hits, or taking them away.
#[derive(Clone, Copy)]
struct Stroke_ { draw: bool, step: usize }

fn black(pitch: i32) -> bool { matches!(pitch.rem_euclid(12), 1 | 3 | 6 | 8 | 10) }

/// The sound as it is (0) is called C5, like the root note of a sample.
fn note_name(pitch: i32) -> String {
    const NAMES: [&str; 12] = ["C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B"];
    format!("{}{}", NAMES[pitch.rem_euclid(12) as usize], 5 + pitch.div_euclid(12))
}

/// Where the steps of the rack are on the screen.
pub(super) struct RollSpace {
    pub area: Rect,
    pub steps_left: f32,
    pub step_w: f32,
    pub offset: f32,
    pub len: usize,
}

impl WinteriaApp {
    /// Puts a hit of `lane` on `step` at `pitch`, or takes the step's hit away.
    fn drum_set_note(&mut self, lane: usize, step: usize, pitch: Option<i32>) {
        let Some(pitch) = pitch else {
            self.drum_set_step(lane, step, false);
            // the step keys above start again from the plain sound
            let pattern = self.project.current_pattern;
            let cell = &mut self.project.patterns[pattern].drums[lane][step];
            if !cell.on && cell.pitch != 0 { cell.pitch = 0; self.publish_edits(); }
            return;
        };
        self.drum_set_step(lane, step, true);
        let pattern = self.project.current_pattern;
        let cell = &mut self.project.patterns[pattern].drums[lane][step];
        if cell.on && i32::from(cell.pitch) != pitch {
            cell.pitch = pitch as i8;
            self.publish_edits();
        }
    }

    pub(super) fn album_drum_roll(&mut self, ui: &mut Ui, lane: usize, space: RollSpace) {
        let RollSpace { area, steps_left, step_w, offset, len } = space;
        let id = egui::Id::new("album_drum_roll");
        let rows = (area.height() / ROW_H).floor().max(1.0);
        let row_h = area.height() / rows;
        let rows = rows as i32;
        // the highest pitch in sight; a pad opens with the plain sound in the middle
        let top_id = id.with(("top", lane));
        let highest = RANGE as f32;
        let lowest = (-RANGE + rows - 1).min(RANGE) as f32;
        let mut top = ui.data(|d| d.get_temp::<f32>(top_id)).unwrap_or((rows / 2) as f32).clamp(lowest, highest);
        if ui.rect_contains_pointer(area) {
            let wheel = ui.input_mut(|input| {
                let delta = input.smooth_scroll_delta.y;
                input.smooth_scroll_delta.y = 0.0;
                delta
            });
            top = (top + wheel / row_h).clamp(lowest, highest);
            ui.data_mut(|d| d.insert_temp(top_id, top));
        }
        let top = top.round() as i32;
        let row_of = |pitch: i32| Rect::from_min_size(pos2(area.left(), area.top() + (top - pitch) as f32 * row_h), vec2(area.width(), row_h));
        let x_of = |step: usize| steps_left + step as f32 * step_w - offset;
        let color = lane_col(lane);
        let p = ui.painter_at(area);
        p.rect_filled(area, 0.0, theme::ROLL_WHITE());

        let keys = Rect::from_min_max(pos2(steps_left - KEYS_W, area.top()), pos2(steps_left, area.bottom()));
        let grid = Rect::from_min_max(pos2(steps_left, area.top()), area.max);
        let gp = p.with_clip_rect(grid);
        for pitch in (top - rows + 1)..=top {
            let row = row_of(pitch);
            if black(pitch) { gp.rect_filled(row, 0.0, theme::ROLL_BLACK()); }
            gp.hline(grid.x_range(), row.bottom(), Stroke::new(1.0, theme::ROLL_LINE().gamma_multiply(if pitch.rem_euclid(12) == 0 { 1.0 } else { 0.55 })));
            // the key of this row
            let key = Rect::from_min_max(pos2(keys.left(), row.top()), pos2(keys.right(), row.bottom()));
            p.rect_filled(key, 0.0, if black(pitch) { theme::KEY_BLACK() } else { theme::KEY_WHITE() });
            p.hline(key.x_range(), key.bottom(), Stroke::new(1.0, theme::MID().gamma_multiply(0.6)));
            if !black(pitch) {
                p.text(pos2(key.right() - 6.0, key.center().y), Align2::RIGHT_CENTER, note_name(pitch),
                    FontId::monospace(fs(10.0)), theme::DARK_INK());
            }
            if pitch == 0 { p.rect_filled(Rect::from_min_size(key.min, vec2(4.0, key.height())), 0.0, color); }
        }
        // the sound as it is: its row carries a tint of the pad
        gp.rect_filled(row_of(0), 0.0, color.gamma_multiply(0.10));
        let steps_end = x_of(len).min(grid.right());
        for step in 0..=len {
            let x = x_of(step);
            let beat = step % 4 == 0;
            gp.vline(x, grid.y_range(), Stroke::new(if step % 16 == 0 { 1.8 } else { 1.0 },
                theme::ROLL_LINE().gamma_multiply(if beat { 1.0 } else { 0.5 })));
        }

        // a name card left of the keys, when there is room for one
        let title = Rect::from_min_max(pos2(area.left() + 3.0, area.top() + 3.0), pos2(keys.left() - 4.0, area.bottom() - 3.0));
        if title.width() > 40.0 {
            p.rect_filled(title, rr(7.0), lane_card(color, 0.16));
            p.text(title.center() - vec2(0.0, 9.0), Align2::CENTER_CENTER, self.project.pad_name(lane), FontId::proportional(fs(12.0)), ink());
            p.text(title.center() + vec2(0.0, 9.0), Align2::CENTER_CENTER, "по нотам", FontId::proportional(fs(10.0)), muted());
        }

        // the hits
        let pattern = self.project.current_pattern;
        for step in 0..len {
            let st = self.project.patterns[pattern].drums[lane][step];
            if !st.on { continue; }
            let pitch = i32::from(st.pitch);
            let strength = 0.6 + 0.4 * f32::from(st.vel) / 127.0;
            let (x0, x1) = (x_of(step) + 1.5, x_of(step + 1) - 1.5);
            if pitch > top || pitch <= top - rows {
                // out of sight: a mark on the edge it went past
                let y = if pitch > top { grid.top() + 2.0 } else { grid.bottom() - 2.0 };
                gp.hline(x0..=x1, y, Stroke::new(3.0, color));
                continue;
            }
            let note = Rect::from_min_max(pos2(x0, row_of(pitch).top() + 1.0), pos2(x1, row_of(pitch).bottom() - 1.0));
            gp.rect_filled(note, rr(3.0), tint(theme::ROLL_WHITE(), color, strength));
            gp.hline(note.shrink2(vec2(2.0, 0.0)).x_range(), note.top() + 2.0, Stroke::new(1.0, Color32::from_white_alpha(120)));
        }

        // the keyboard plays the pad at that pitch
        let keys_hit = ui.interact(keys, id.with("keys"), Sense::click());
        let pitch_at = |y: f32| (top - ((y - area.top()) / row_h).floor() as i32).clamp(-RANGE, RANGE);
        if keys_hit.is_pointer_button_down_on() && ui.input(|input| input.pointer.any_pressed()) {
            if let Some(point) = keys_hit.interact_pointer_pos() {
                self.shared.send(Cmd::DrumPreview { lane, vel: 110, pitch: pitch_at(point.y) as i8 });
            }
        }

        let cells = grid.with_max_x(steps_end.max(grid.left()));
        let hit = ui.interact(cells, id.with("cells"), Sense::click_and_drag());
        let stroke_id = id.with("stroke");
        let (pressed, primary, secondary) = ui.input(|input| {
            (input.pointer.any_pressed(), input.pointer.primary_down(), input.pointer.secondary_down())
        });
        if let Some(point) = hit.interact_pointer_pos().filter(|_| hit.is_pointer_button_down_on() && (primary || secondary)) {
            let step = (((point.x - steps_left + offset) / step_w).floor().max(0.0) as usize).min(len - 1);
            let pitch = pitch_at(point.y);
            let here = self.project.patterns[pattern].drums[lane][step];
            if pressed {
                // the right button always erases; the left one erases when it lands on a note
                let draw = !secondary && !(here.on && i32::from(here.pitch) == pitch);
                self.m_playlist_undo_step();
                self.drum_set_note(lane, step, draw.then_some(pitch));
                if draw && !self.playing() { self.shared.send(Cmd::DrumPreview { lane, vel: 100, pitch: pitch as i8 }); }
                ui.data_mut(|d| d.insert_temp(stroke_id, Stroke_ { draw, step }));
            } else if let Some(stroke) = ui.data(|d| d.get_temp::<Stroke_>(stroke_id)) {
                for between in stroke.step.min(step)..=stroke.step.max(step) {
                    // the step the drag just left keeps the note it got there
                    if between == stroke.step && step != stroke.step { continue; }
                    self.drum_set_note(lane, between, stroke.draw.then_some(pitch));
                }
                ui.data_mut(|d| d.insert_temp(stroke_id, Stroke_ { draw: stroke.draw, step }));
            }
        }
        if !primary && !secondary { ui.data_mut(|d| d.remove::<Stroke_>(stroke_id)); }
        p.hline(area.x_range(), area.bottom(), Stroke::new(1.0, surface_edge()));
    }
}
