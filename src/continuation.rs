//! Continue a bar: the last bar that holds something is repeated to the end of the pattern (Shift+Tab).
//! No AI and no guessing: the pattern's own material, moved forward bar by bar. A drum continuation ends
//! with a quiet pickup on its last sixteenth, the way a phrase leads into the next one.

use crate::piano_roll::Note;
use crate::sequencer::{Pattern, Step, MAX_STEPS, TICKS_PER_BAR, TICKS_PER_STEP};

const STEPS_PER_BAR: usize = (TICKS_PER_BAR / TICKS_PER_STEP) as usize;

/// What a continuation changed, for the status line.
#[derive(Debug, PartialEq)]
pub struct Continued {
    /// the bar that was copied (0-based)
    pub source_bar: usize,
    /// bars written after it
    pub bars: usize,
    /// the pattern had to grow to make room
    pub grew: bool,
}

/// The pattern's length in steps after making room behind `last_bar`: kept when bars follow it, doubled
/// (at most MAX_STEPS) when it is the last one. None when there is no room at all.
fn room(length_steps: u32, last_bar: usize) -> Option<(u32, bool)> {
    let bars = (length_steps as usize).div_ceil(STEPS_PER_BAR);
    if last_bar + 1 < bars {
        return Some((length_steps, false));
    }
    let grown = (length_steps.max(STEPS_PER_BAR as u32) * 2).min(MAX_STEPS as u32);
    (grown as usize > (last_bar + 1) * STEPS_PER_BAR).then_some((grown, true))
}

/// Notes of a MIDI clip or pattern: the last bar with notes repeats to the end; a note already there stays single.
pub fn continue_notes(pat: &mut Pattern) -> Option<Continued> {
    let last_bar = pat.notes.iter().filter(|n| !n.mute).map(|n| (n.start / TICKS_PER_BAR) as usize).max()?;
    let (length, grew) = room(pat.length_steps, last_bar)?;
    let end = length * TICKS_PER_STEP;
    let source: Vec<Note> = pat.notes.iter().filter(|n| (n.start / TICKS_PER_BAR) as usize == last_bar).copied().collect();
    let bars = (end as usize).div_ceil(TICKS_PER_BAR as usize) - last_bar - 1;
    for k in 1..=bars as u32 {
        for n in &source {
            let start = n.start + k * TICKS_PER_BAR;
            if start >= end || pat.notes.iter().any(|o| o.start == start && o.pitch == n.pitch) {
                continue;
            }
            pat.notes.push(Note { start, len: n.len.min(end - start), ..*n });
        }
    }
    pat.length_steps = length;
    Some(Continued { source_bar: last_bar, bars, grew })
}

/// Steps of a drum pattern: the last bar with hits repeats to the end, then a quiet pickup of its last hit
/// on the final sixteenth (when that step is free).
pub fn continue_drums(pat: &mut Pattern) -> Option<Continued> {
    let used = |s: usize| pat.drums.iter().any(|lane| lane.get(s).is_some_and(|step| step.on));
    let last_step = (0..(pat.length_steps as usize).min(MAX_STEPS)).rev().find(|&s| used(s))?;
    let last_bar = last_step / STEPS_PER_BAR;
    let (length, grew) = room(pat.length_steps, last_bar)?;
    let length = length as usize;
    let from = last_bar * STEPS_PER_BAR;
    let bars = length.div_ceil(STEPS_PER_BAR) - last_bar - 1;
    for lane in pat.drums.iter_mut() {
        if lane.len() < length { lane.resize(length, Step::default()); }
        for s in (from + STEPS_PER_BAR)..length {
            let copied = lane[from + (s - from) % STEPS_PER_BAR];
            if copied.on && !lane[s].on { lane[s] = copied; }
        }
    }
    // the pickup: the lane of the bar's last hit, softer, on the very last step
    let pickup = pat.drums.iter().enumerate()
        .filter_map(|(i, lane)| (from..from + STEPS_PER_BAR).rev().find(|&s| lane[s].on).map(|s| (s, i)))
        .max();
    if let Some((s, lane)) = pickup {
        let last = length - 1;
        if !pat.drums.iter().any(|l| l[last].on) {
            let vel = (u16::from(pat.drums[lane][s].vel) * 65 / 100).max(1) as u8;
            pat.drums[lane][last] = Step { vel, ..pat.drums[lane][s] };
        }
    }
    pat.length_steps = length as u32;
    Some(Continued { source_bar: last_bar, bars, grew })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::piano_roll::Track;

    fn note(start: u32, pitch: u8) -> Note {
        Note { start, len: TICKS_PER_STEP * 2, pitch, vel: 100, track: Track::Synth, slide: false, chance: 100, pan: 0, mute: false }
    }

    #[test]
    fn last_bar_of_notes_fills_the_rest() {
        let mut p = Pattern::new("m", 64); // 4 bars
        p.notes = vec![note(0, 60), note(TICKS_PER_BAR, 62), note(TICKS_PER_BAR + 96, 64)];
        let done = continue_notes(&mut p).unwrap();
        assert_eq!(done, Continued { source_bar: 1, bars: 2, grew: false });
        for bar in 2..4 {
            assert!(p.notes.iter().any(|n| n.start == bar * TICKS_PER_BAR && n.pitch == 62));
            assert!(p.notes.iter().any(|n| n.start == bar * TICKS_PER_BAR + 96 && n.pitch == 64));
        }
        assert_eq!(p.notes.len(), 7);
        // again: nothing is doubled, the pattern grows instead
        let again = continue_notes(&mut p).unwrap();
        assert!(again.grew);
        assert_eq!(p.length_steps, 128);
    }

    #[test]
    fn a_one_bar_pattern_doubles() {
        let mut p = Pattern::new("m", 16);
        p.notes = vec![note(0, 60)];
        let done = continue_notes(&mut p).unwrap();
        assert!(done.grew);
        assert_eq!(p.length_steps, 32);
        assert!(p.notes.iter().any(|n| n.start == TICKS_PER_BAR && n.pitch == 60));
    }

    #[test]
    fn empty_pattern_has_nothing_to_continue() {
        assert!(continue_notes(&mut Pattern::new("m", 64)).is_none());
        assert!(continue_drums(&mut Pattern::new("d", 64)).is_none());
    }

    #[test]
    fn drum_bar_repeats_and_ends_with_a_soft_pickup() {
        let mut p = Pattern::new("d", 32); // 2 bars
        p.set_steps(0, &[0, 4, 8, 12], 110); // kick
        p.set_steps(1, &[4, 12], 100); // snare: the bar's last hit is on step 12
        continue_drums(&mut p).unwrap();
        for s in [16, 20, 24, 28] { assert!(p.drums[0][s].on, "kick on {s}"); }
        for s in [20, 28] { assert!(p.drums[1][s].on, "snare on {s}"); }
        let last = &p.drums.iter().find(|l| l[31].on).expect("a pickup on the last step")[31];
        assert!(last.vel < 100);
    }
}
