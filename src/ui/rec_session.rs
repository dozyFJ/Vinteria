//! Where the record button puts what is recorded: a take on the Playlist, the notes of one clip, or the voice.

use crate::arrangement::Clip;
use crate::project::Project;
use crate::sequencer::{Pattern, MAX_STEPS, TICKS_PER_BAR, TICKS_PER_STEP};

#[derive(Clone, Copy, PartialEq, Default, Debug)]
pub(super) enum RecTo {
    /// keyboard / MIDI notes become clips of the Playlist
    #[default]
    Playlist,
    /// keyboard / MIDI notes go into the selected MIDI clip, which plays round
    Clip,
    /// the microphone, to an audio track
    Voice,
}

#[derive(Default)]
pub(super) struct RecSession {
    pub to: RecTo,
    /// the MIDI take that is growing on the Playlist: (lane, its own pattern)
    pub take: Option<(usize, usize)>,
    /// the clip that is being recorded into
    pub clip: Option<Clip>,
    /// the loop as it was before a clip was recorded into: (on, first bar, bars, exact range)
    pub loop_before: Option<(bool, u32, u32, (u32, u32))>,
}

/// A note at song tick `pos` recorded into `clip`: its pattern and the tick inside it. None outside the clip.
pub(super) fn clip_target(project: &Project, clip: &Clip, pos: u32) -> Option<(usize, u32)> {
    let len = project.patterns.get(clip.pattern)?.len_ticks().max(1);
    (pos >= clip.start && pos < clip.start + clip.len).then(|| (clip.pattern, (pos - clip.start + clip.offset) % len))
}

/// A note at song tick `pos` recorded on the Playlist: over a clip it is added to that clip, on free space a take of its own
/// starts and grows bar by bar as long as it is played into.
pub(super) fn take_target(project: &mut Project, lane: usize, take: &mut Option<(usize, usize)>, pos: u32) -> Option<(usize, u32)> {
    // the note is rounded to a step: the take has to reach past the step it lands on
    let reach = ((pos + TICKS_PER_STEP / 2) / TICKS_PER_BAR + 1) * TICKS_PER_BAR;
    let on_lane = |c: &Clip| c.lane == lane && !c.audio;
    if let Some((at, pattern)) = *take {
        let found = project.arrangement.clips.iter().position(|c| at == lane && on_lane(c) && c.pattern == pattern);
        if let Some(i) = found {
            let start = project.arrangement.clips[i].start;
            let next = project.arrangement.clips.iter().filter(|c| c.lane == lane && c.start > start).map(|c| c.start).min().unwrap_or(u32::MAX);
            if pos >= start && pos < next && pos - start < MAX_STEPS as u32 * TICKS_PER_STEP {
                let end = reach.min(next).min(start + MAX_STEPS as u32 * TICKS_PER_STEP);
                let c = &mut project.arrangement.clips[i];
                c.len = c.len.max(end - start);
                let steps = c.len.div_ceil(TICKS_PER_STEP);
                project.patterns.get_mut(pattern)?.length_steps = steps;
                return Some((pattern, pos - start));
            }
        }
    }
    if let Some(c) = project.arrangement.clips.iter().find(|c| on_lane(c) && c.start <= pos && pos < c.end_tick()) {
        return clip_target(project, c, pos);
    }
    let before = project.arrangement.clips.iter().filter(|c| c.lane == lane && c.start <= pos).map(|c| c.end_tick()).max().unwrap_or(0);
    let next = project.arrangement.clips.iter().filter(|c| c.lane == lane && c.start > pos).map(|c| c.start).min().unwrap_or(u32::MAX);
    let start = (pos / TICKS_PER_BAR * TICKS_PER_BAR).max(before);
    let pattern = project.patterns.len();
    let clip = Clip::new(pattern, lane, start, reach.min(next).saturating_sub(start), false);
    if clip.len == 0 || !project.arrangement.can_place(&clip, None) {
        return None;
    }
    let n = project.patterns.iter().filter(|p| p.clip_only).count() + 1;
    let mut own = Pattern::new(&format!("MIDI clip {n}"), clip.len.div_ceil(TICKS_PER_STEP));
    own.clip_only = true;
    project.patterns.push(own);
    project.arrangement.clips.push(clip);
    *take = Some((lane, pattern));
    Some((pattern, pos - start))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn empty() -> Project {
        let mut project = Project::default();
        project.arrangement.clips.clear();
        project
    }

    #[test]
    fn a_take_grows_while_it_is_played_into() {
        let mut project = empty();
        let mut take = None;
        let (pattern, at) = take_target(&mut project, 0, &mut take, TICKS_PER_BAR + 48).unwrap();
        assert_eq!(at, 48);
        assert_eq!((project.arrangement.clips[0].start, project.arrangement.clips[0].len), (TICKS_PER_BAR, TICKS_PER_BAR));
        // just before a bar line the step rounds up into the next bar
        assert_eq!(take_target(&mut project, 0, &mut take, 3 * TICKS_PER_BAR - 2).unwrap(), (pattern, 2 * TICKS_PER_BAR - 2));
        assert_eq!(project.arrangement.clips.len(), 1);
        assert_eq!(project.arrangement.clips[0].len, 3 * TICKS_PER_BAR);
        assert_eq!(project.patterns[pattern].len_ticks(), 3 * TICKS_PER_BAR);
    }

    #[test]
    fn a_take_stops_at_the_next_clip_and_overdubs_it() {
        let mut project = empty();
        let mut take = None;
        let (first, _) = take_target(&mut project, 0, &mut take, 2 * TICKS_PER_BAR).unwrap();
        let mut take2 = None;
        let (second, _) = take_target(&mut project, 0, &mut take2, 0).unwrap();
        assert_ne!(first, second);
        // played on into the older clip: added to it, not over it
        assert_eq!(take_target(&mut project, 0, &mut take2, 2 * TICKS_PER_BAR + 24).unwrap(), (first, 24));
        assert_eq!(project.arrangement.clips.len(), 2);
    }

    #[test]
    fn a_clip_takes_notes_only_inside_itself() {
        let mut project = empty();
        let mut take = None;
        take_target(&mut project, 0, &mut take, TICKS_PER_BAR).unwrap();
        let clip = project.arrangement.clips[0];
        assert_eq!(clip_target(&project, &clip, TICKS_PER_BAR + 96), Some((clip.pattern, 96)));
        assert_eq!(clip_target(&project, &clip, 0), None);
        assert_eq!(clip_target(&project, &clip, 2 * TICKS_PER_BAR), None);
    }
}
