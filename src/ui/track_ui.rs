//! Detail panel pieces for the selected Playlist / Session track.
//! MIDI track: a one-line strip to pick the sound (synth) - or drop one from the Browser - above the piano roll.
//! Audio track: a sample view; audio tracks only ever hold WAV sounds.
use super::browser::DragItem;
use super::library::Library;
use super::theme::*;
use super::widgets::section_label;
use crate::arrangement::TrackKind;
use crate::audio_engine::device::Shared;
use crate::audio_engine::Cmd;
use crate::mixer::CH_AUDIO;
use crate::piano_roll::Track;
use crate::project::Project;
use crate::sequencer::{PPQ, TICKS_PER_BAR};
use egui::{pos2, vec2, Align2, FontId, Sense, Stroke, Ui};

/// One-line track strip. Returns the synth when the user (re)assigned the track's sound.
pub fn header(ui: &mut Ui, project: &mut Project, lane: usize) -> Option<Track> {
    let mut chosen = None;
    let kind = project.arrangement.tracks[lane].kind;
    let strip = ui.horizontal(|ui| {
        section_label(ui, "TRACK");
        ui.add(egui::TextEdit::singleline(&mut project.arrangement.tracks[lane].name).desired_width(120.0));
        ui.label(egui::RichText::new(if kind == TrackKind::Audio { "AUDIO" } else { "MIDI" }).strong().color(TEAL_HI()));
        ui.toggle_value(&mut project.arrangement.tracks[lane].mute, "Mute");
        ui.label(egui::RichText::new("TRANSPOSE").color(DIM()).size(11.0));
        ui.add(egui::DragValue::new(&mut project.arrangement.tracks[lane].transpose).range(-24..=24).suffix(" st")).on_hover_text("Semitones: shifts MIDI notes; on audio tracks it changes the sound's pitch (and speed)");
        ui.label(egui::RichText::new("OUT").color(DIM()).size(11.0));
        super::mixer_ui::output_picker(ui, ("trk_out", lane), &mut project.arrangement.tracks[lane].output);
        let clips = project.arrangement.clips.iter().filter(|c| c.lane == lane).count();
        ui.label(egui::RichText::new(format!("{clips} clip(s)")).color(DIM()).size(11.0));
        let _ = &mut chosen;
    });
    if kind == TrackKind::Midi {
        let r = strip.response;
        if let Some(pl) = r.dnd_hover_payload::<DragItem>() {
            let ok = matches!(&*pl, DragItem::Instrument(_));
            ui.painter().rect_stroke(r.rect.expand(2.0), corner(), Stroke::new(2.0, if ok { TEAL_HI() } else { RED }));
        }
        if let Some(pl) = r.dnd_release_payload::<DragItem>() {
            if let DragItem::Instrument(t) = &*pl {
                project.arrangement.tracks[lane].instrument = Some(*t);
                chosen = Some(*t);
            }
        }
    }
    chosen
}

fn strip_sliders(ui: &mut Ui, project: &mut Project, ch: usize, title: &str) {
    let Some(c) = project.channels.get_mut(ch) else { return };
    ui.label(egui::RichText::new(title).color(DIM()).size(11.0));
    egui::Grid::new(("strip", ch)).num_columns(2).spacing([10.0, 4.0]).show(ui, |ui| {
        ui.label("Volume");
        ui.add(egui::Slider::new(&mut c.volume, 0.0..=1.0).show_value(false));
        ui.end_row();
        ui.label("Pan");
        ui.add(egui::Slider::new(&mut c.pan, -1.0..=1.0).show_value(false));
        ui.end_row();
        ui.label("Delay send");
        ui.add(egui::Slider::new(&mut c.delay_send, 0.0..=1.0).show_value(false));
        ui.end_row();
    });
}

/// Audio-track view: waveform of the selected clip's sound, info and the audio channel strip.
pub fn sample_panel(ui: &mut Ui, project: &mut Project, lane: usize, sel_sample: Option<usize>, show_mixer: bool, shared: &Shared) {
    // the sound of the clicked clip, otherwise the first clip on this track
    let idx = sel_sample
        .filter(|i| project.arrangement.clips.iter().any(|c| c.audio && c.lane == lane && c.pattern == *i))
        .or_else(|| project.arrangement.clips.iter().find(|c| c.audio && c.lane == lane).map(|c| c.pattern));
    let Some(sample) = idx.and_then(|i| project.audio_pool.get(i).cloned()) else {
        ui.add_space(10.0);
        ui.label(egui::RichText::new("This audio track is empty.").color(DIM()));
        ui.label(egui::RichText::new("Drag a WAV sound from the Browser onto the track in the Playlist.").color(DIM()));
        return;
    };
    let stacked = ui.available_width() < 600.0;
    let bpm = project.bpm;
    let waveform = |ui: &mut Ui| sample_waveform(ui, &sample, bpm, shared);
    if !show_mixer {
        ui.vertical(waveform);
        return;
    }
    if stacked {
        ui.vertical(waveform);
        ui.add_space(8.0);
        ui.spacing_mut().slider_width = (ui.available_width() - 98.0).clamp(50.0, 120.0);
        strip_sliders(ui, project, CH_AUDIO, "Audio channel (shared by all audio tracks)");
    } else {
        ui.horizontal_top(|ui| {
            ui.vertical(|ui| {
                ui.set_width((ui.available_width() - 300.0).max(300.0));
                waveform(ui);
            });
            ui.add_space(20.0);
            ui.vertical(|ui| strip_sliders(ui, project, CH_AUDIO, "Audio channel (shared by all audio tracks)"));
        });
    }
}

pub(super) fn sample_waveform(ui: &mut Ui, sample: &crate::project::SampleRef, bpm: f32, shared: &Shared) {
    let album = landscape_ocean();
    if !album { ui.label(egui::RichText::new(&sample.name).size(18.0).strong().color(TEXT())); }
    let Some(d) = sample.data.clone() else {
        ui.label(egui::RichText::new(super::ru("sound data is not loaded")).color(RED));
        return;
    };
    let secs = d.mono.len() as f32 / d.rate as f32;
    let bars = secs * bpm / 60.0 / 4.0;
    if album {
        let file = std::path::Path::new(&sample.path).file_name().map_or_else(|| sample.name.clone(), |name| name.to_string_lossy().into_owned());
        ui.add(egui::Label::new(egui::RichText::new(file).color(DIM())).truncate()).on_hover_text(&sample.path);
        ui.label(egui::RichText::new(format!("{:.1} кГц  ·  {secs:.2} с  ·  тактов при {bpm:.0} BPM: {bars:.2}", d.rate as f32 / 1000.0)).color(DIM()).size(12.0));
    } else { ui.label(egui::RichText::new(format!("{:.1} kHz  -  {secs:.2} s  -  {bars:.2} bars at {:.0} BPM  -  {}", d.rate as f32 / 1000.0, bpm, sample.path)).color(DIM()).size(11.0)); }
    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), (ui.available_height() - 36.0).clamp(80.0, 180.0)), Sense::click());
    let p = ui.painter_at(rect);
    p.rect_filled(rect, corner(), INSET());
    let n = d.mono.len();
    let w = rect.width().max(1.0) as usize;
    let mid = rect.center().y;
    for x in 0..w {
        let a0 = x * n / w;
        let a1 = ((x + 1) * n / w).max(a0 + 1).min(n);
        let stride = ((a1 - a0) / 32).max(1);
        let (mut pk, mut i) = (0.0f32, a0);
        while i < a1 {
            pk = pk.max(d.mono[i].abs());
            i += stride;
        }
        let h = pk.min(1.0) * (rect.height() * 0.5 - 3.0);
        p.line_segment([pos2(rect.left() + x as f32, mid - h), pos2(rect.left() + x as f32, mid + h)], Stroke::new(1.0, TEAL()));
    }
    // bar lines at the project tempo
    let bar_px = 60.0 / bpm * 4.0 / secs * rect.width();
    let mut x = bar_px;
    while x < rect.width() && bar_px > 6.0 {
        p.line_segment([pos2(rect.left() + x, rect.top()), pos2(rect.left() + x, rect.bottom())], Stroke::new(1.0, LIGHT().linear_multiply(0.35)));
        x += bar_px;
    }
    p.text(rect.left_top() + vec2(8.0, 6.0), Align2::LEFT_TOP, super::ru("click to preview"), FontId::proportional(10.0), LIGHT());
    if resp.clicked() {
        shared.send(Cmd::Preview(d));
    }
    let _ = TICKS_PER_BAR;
}

/// Track strip stacked vertically (for the narrow column under the Playlist's track list).
pub fn header_vertical(ui: &mut Ui, project: &mut Project, lane: usize) {
    let kind = project.arrangement.tracks[lane].kind;
    ui.add(egui::TextEdit::singleline(&mut project.arrangement.tracks[lane].name).desired_width(f32::INFINITY));
    ui.add_space(4.0);
    ui.horizontal(|ui| {
        ui.label(egui::RichText::new(if kind == TrackKind::Audio { "AUDIO" } else { "MIDI" }).strong().color(TEAL_HI()));
        ui.toggle_value(&mut project.arrangement.tracks[lane].mute, "Mute");
    });
    ui.add_space(4.0);
    ui.horizontal(|ui| {
        ui.label(egui::RichText::new("TRANSPOSE").color(DIM()).size(11.0));
        ui.add(egui::DragValue::new(&mut project.arrangement.tracks[lane].transpose).range(-24..=24).suffix(" st"));
    });
    ui.add_space(4.0);
    ui.horizontal(|ui| {
        ui.label(egui::RichText::new("OUT").color(DIM()).size(11.0));
        super::mixer_ui::output_picker(ui, ("trk_out_v", lane), &mut project.arrangement.tracks[lane].output);
    });
    ui.add_space(4.0);
    let clips = project.arrangement.clips.iter().filter(|c| c.lane == lane).count();
    ui.label(egui::RichText::new(format!("{clips} clip(s)")).color(DIM()).size(11.0));
}

/// The Piano Roll page for an audio track: its clips with their waveforms (cutting and moving happens in the Playlist).
pub fn audio_clip_view(ui: &mut egui::Ui, project: &crate::project::Project, lane: usize) {
    let Some(track) = project.arrangement.tracks.get(lane) else { return };
    ui.label(egui::RichText::new(format!("AUDIO TRACK - {}", track.name)).strong().size(15.0));
    ui.label(egui::RichText::new("The audio clips of this track. Cut, move and stretch them in the Playlist.").color(DIM()));
    ui.add_space(6.0);
    let clips: Vec<_> = project.arrangement.clips.iter().filter(|c| c.lane == lane && c.audio).copied().collect();
    if clips.is_empty() {
        ui.label(egui::RichText::new("No clips on this track yet - drag a sound onto it in the Playlist.").color(DIM()));
        return;
    }
    egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
        for c in clips {
            let Some(sample) = project.audio_pool.get(c.pattern) else { continue };
            ui.label(egui::RichText::new(format!("{} - bar {}, {} bars", sample.name, c.start_bar() + 1, (c.len + crate::sequencer::TICKS_PER_BAR - 1) / crate::sequencer::TICKS_PER_BAR)).strong());
            let (rect, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 100.0), egui::Sense::hover());
            let p = ui.painter_at(rect);
            p.rect_filled(rect, corner(), INSET());
            if let Some(d) = &sample.data {
                let n = d.mono.len().max(1);
                let w = rect.width().max(1.0) as usize;
                let mid = rect.center().y;
                let col = TEAL_HI();
                for x in 0..w {
                    let a0 = x * n / w;
                    let a1 = (((x + 1) * n / w).max(a0 + 1)).min(n);
                    let stride = ((a1 - a0) / 32).max(1);
                    let (mut pk, mut i) = (0.0f32, a0);
                    while i < a1 {
                        pk = pk.max(d.mono[i].abs());
                        i += stride;
                    }
                    let h = pk.min(1.0) * (rect.height() * 0.5 - 4.0);
                    p.line_segment([egui::pos2(rect.left() + x as f32, mid - h), egui::pos2(rect.left() + x as f32, mid + h)], egui::Stroke::new(1.0, col));
                }
            }
            ui.add_space(8.0);
        }
    });
}

/// The seconds of the file an audio clip plays: (first, last). The same numbers the engine and the Playlist use.
pub(super) fn clip_window(project: &Project, clip: &crate::arrangement::Clip) -> (f64, f64) {
    let bpm = project.bpm.max(20.0) as f64;
    let laid_out = if clip.warp > 0.0 { clip.warp as f64 } else { bpm };
    let first = clip.offset as f64 / PPQ as f64 * 60.0 / laid_out;
    (first, first + clip.len as f64 / PPQ as f64 * 60.0 / bpm * project.clip_speed(clip))
}

/// Peak columns of the file from second `from` to second `to` (backwards when `from > to`) across `rect`.
fn wave_columns(p: &egui::Painter, rect: egui::Rect, d: &crate::project::SampleData, from: f64, to: f64, gain: f32, color: egui::Color32) {
    let columns = rect.width().max(1.0) as usize;
    let per_column = (to - from) / columns as f64;
    let (mid, half) = (rect.center().y, rect.height() * 0.5 - 3.0);
    for x in 0..columns {
        let (a, b) = (from + per_column * x as f64, from + per_column * (x + 1) as f64);
        let a0 = (a.min(b).max(0.0) * d.rate as f64) as usize;
        if a0 >= d.mono.len() { continue; }
        let a1 = ((a.max(b).max(0.0) * d.rate as f64) as usize).min(d.mono.len()).max(a0 + 1);
        let peak = d.mono[a0..a1].iter().step_by(((a1 - a0) / 32).max(1)).fold(0.0f32, |peak, v| peak.max(v.abs()));
        let h = (peak * gain).min(1.0) * half;
        p.line_segment([pos2(rect.left() + x as f32, mid - h), pos2(rect.left() + x as f32, mid + h)], Stroke::new(1.0, color));
    }
}

/// The clip as it sounds: left edge is its start in the song, right edge its end, with its trim, pitch, reverse,
/// gain, fades and the playhead. A tap moves the playhead there. Under it, the whole file with the clip's part marked.
pub(super) fn clip_waveform(ui: &mut Ui, project: &mut Project, index: usize, playhead: Option<u32>, shared: &Shared) {
    let Some(clip) = project.arrangement.clips.get(index).copied() else { return };
    let Some(sample) = project.audio_pool.get(clip.pattern).cloned() else { return };
    let Some(d) = sample.data.clone() else {
        ui.label(egui::RichText::new(super::ru("sound data is not loaded")).color(RED));
        return;
    };
    let secs = d.mono.len() as f64 / d.rate.max(1) as f64;
    let (first, last) = clip_window(project, &clip);
    let file = std::path::Path::new(&sample.path).file_name().map_or_else(|| sample.name.clone(), |name| name.to_string_lossy().into_owned());
    ui.add(egui::Label::new(egui::RichText::new(file).color(DIM())).truncate()).on_hover_text(&sample.path);

    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 140.0), Sense::click());
    let p = ui.painter_at(rect);
    p.rect_filled(rect, corner(), INSET());
    let x_of = |tick: f64| rect.left() + (tick / clip.len.max(1) as f64) as f32 * rect.width();
    // the song's beats, numbered like the Playlist ruler
    let beat = (TICKS_PER_BAR / 4) as u32;
    let every = if clip.len > TICKS_PER_BAR as u32 * 8 { TICKS_PER_BAR as u32 } else { beat };
    let mut tick = clip.start.div_ceil(every) * every;
    while tick < clip.end_tick() {
        let x = x_of((tick - clip.start) as f64);
        let bar = tick % TICKS_PER_BAR as u32 == 0;
        p.line_segment([pos2(x, rect.top()), pos2(x, rect.bottom())], Stroke::new(1.0, LIGHT().linear_multiply(if bar { 0.45 } else { 0.18 })));
        if bar && clip.len <= TICKS_PER_BAR as u32 * 16 {
            p.text(pos2(x + 4.0, rect.top() + 3.0), Align2::LEFT_TOP, (tick / TICKS_PER_BAR as u32 + 1).to_string(), FontId::proportional(10.0), DIM());
        }
        tick += every;
    }
    let color = if clip.mute { DIM() } else { TEAL() };
    let (from, to) = if clip.reverse { (last.min(secs), first) } else { (first, last) };
    // a reversed clip longer than what is left of the file starts at the end of the file and falls silent early, like
    // the engine: the wave then fills only its share of the clip
    let share = if clip.reverse { ((from - to) / (last - first).max(1e-9)).clamp(0.0, 1.0) as f32 } else { 1.0 };
    wave_columns(&p, egui::Rect::from_min_size(rect.min, vec2(rect.width() * share, rect.height())), &d, from, to, clip.gain, color);
    for (ticks, at_end) in [(clip.fade_in, false), (clip.fade_out, true)] {
        if ticks == 0 { continue; }
        let width = ticks.min(clip.len) as f32 / clip.len.max(1) as f32 * rect.width();
        let (edge, inner) = if at_end { (rect.right(), rect.right() - width) } else { (rect.left(), rect.left() + width) };
        p.add(egui::Shape::convex_polygon(vec![pos2(edge, rect.top()), pos2(inner, rect.top()), pos2(edge, rect.bottom())],
            egui::Color32::from_black_alpha(120), Stroke::NONE));
        p.line_segment([pos2(edge, rect.bottom()), pos2(inner, rect.top())], Stroke::new(1.2, TEXT()));
    }
    let inside = playhead.filter(|at| (clip.start..clip.end_tick()).contains(at));
    if let Some(at) = inside {
        let x = x_of((at - clip.start) as f64);
        p.line_segment([pos2(x, rect.top()), pos2(x, rect.bottom())], Stroke::new(2.0, egui::Color32::from_rgb(255, 184, 32)));
    }
    // the chopper: marks are ticks from the start of the clip
    let chop_id = egui::Id::new("clip_chop");
    let mut chop = ui.data(|data| data.get_temp::<Chop>(chop_id)).unwrap_or_default();
    let key = (index, clip.start, clip.len, clip.offset, clip.reverse, clip.pitch, sample.path.clone());
    let span = (last - first).max(1e-9);
    // the second of the file that is heard `ticks` into the clip
    let file_at = |ticks: u32| {
        let gone = span * f64::from(ticks) / f64::from(clip.len.max(1));
        if clip.reverse { (from - gone).max(first) } else { first + gone }
    };
    let ticks_of = |sec: f64| {
        let gone = if clip.reverse { from - sec } else { sec - first };
        (gone / span * f64::from(clip.len)).round()
    };
    if chop.on && chop.key != Some(key.clone()) {
        chop.key = Some(key);
        chop.marks = match chop.mode {
            Cut::Grid(step) => (clip.start / step + 1..).map(|n| n * step).take_while(|&t| t < clip.end_tick()).map(|t| t - clip.start).collect(),
            Cut::Hits => crate::audio_engine::stretch::hit_starts(&d).iter()
                .map(|&at| ticks_of(at as f64 / d.rate.max(1) as f64))
                .filter(|&t| t >= 3.0 && t < f64::from(clip.len) - 2.0).map(|t| t as u32).collect(),
            Cut::Hand => Vec::new(),
        };
        chop.marks.sort_unstable();
        chop.marks.dedup();
    }
    if chop.on {
        for &mark in &chop.marks {
            let x = x_of(f64::from(mark));
            p.line_segment([pos2(x, rect.top()), pos2(x, rect.bottom())], Stroke::new(1.5, TEXT()));
            p.add(egui::Shape::convex_polygon(vec![pos2(x - 5.0, rect.top()), pos2(x + 5.0, rect.top()), pos2(x, rect.top() + 7.0)], TEXT(), Stroke::NONE));
        }
    }
    let hint = if !chop.on { "Нажми, чтобы поставить сюда курсор воспроизведения" }
        else if chop.mode == Cut::Hand { "Тап: поставить метку и послушать кусок. Тап по метке убирает её" }
        else { "Тап по куску: послушать" };
    let resp = resp.on_hover_text(hint);
    if let Some(point) = resp.interact_pointer_pos().filter(|_| resp.clicked()) {
        let frac = ((point.x - rect.left()) / rect.width()).clamp(0.0, 0.999);
        let tick = (frac * clip.len as f32) as u32;
        if !chop.on {
            shared.send(Cmd::Seek(clip.start + tick));
        } else {
            let near = chop.marks.iter().position(|&m| (x_of(f64::from(m)) - point.x).abs() < 7.0);
            match near {
                Some(found) if chop.mode == Cut::Hand => { chop.marks.remove(found); }
                _ => {
                    if chop.mode == Cut::Hand && tick > 0 {
                        chop.marks.push(tick);
                        chop.marks.sort_unstable();
                    }
                    let begin = chop.marks.iter().rev().find(|&&m| m <= tick).copied().unwrap_or(0);
                    let end = chop.marks.iter().find(|&&m| m > tick).copied().unwrap_or(clip.len);
                    shared.send(Cmd::Preview(std::sync::Arc::new(piece(&d, file_at(begin), file_at(end), project.clip_speed(&clip)))));
                    chop.lit = Some((begin, end));
                }
            }
        }
    }
    if let Some((begin, end)) = chop.lit.filter(|_| chop.on) {
        let lit = egui::Rect::from_min_max(pos2(x_of(f64::from(begin)), rect.top()), pos2(x_of(f64::from(end)), rect.bottom()));
        p.rect_filled(lit, 0.0, TEAL().linear_multiply(0.16));
    }

    let mut cut = false;
    ui.add_space(4.0);
    ui.horizontal(|ui| {
        if super::toggle_button(ui, &mut chop.on, "Нарезка").on_hover_text("Разделить клип на куски, как чоппер").changed() {
            chop.key = None;
            chop.lit = None;
        }
        if chop.on {
            cut = ui.add_enabled(!chop.marks.is_empty(), egui::Button::new(format!("Нарезать клип · кусков: {}", chop.marks.len() + 1)))
                .on_disabled_hover_text("Нет ни одной метки").clicked();
        }
    });
    if chop.on {
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            for (mode, label) in [(Cut::Hits, "Удары"), (Cut::Grid(PPQ), "1/4"), (Cut::Grid(PPQ / 2), "1/8"), (Cut::Grid(PPQ / 4), "1/16"), (Cut::Hand, "Вручную")] {
                if ui.selectable_label(chop.mode == mode, label).clicked() {
                    chop.mode = mode;
                    chop.key = None;
                    chop.lit = None;
                }
            }
        });
    }
    let marks = chop.marks.clone();
    if cut {
        chop.on = false;
        chop.lit = None;
    }
    // the markers follow a clip that changed on the next frame
    ui.data_mut(|data| data.insert_temp(chop_id, chop));

    // the whole file: the lit part is what the clip plays
    ui.add_space(4.0);
    let (over, hit) = ui.allocate_exact_size(vec2(ui.available_width(), 42.0), Sense::click());
    let p = ui.painter_at(over);
    p.rect_filled(over, corner(), INSET());
    let at = |sec: f64| over.left() + (sec / secs.max(1e-9)).clamp(0.0, 1.0) as f32 * over.width();
    let part = egui::Rect::from_min_max(pos2(at(first), over.top()), pos2(at(last).max(at(first) + 2.0), over.bottom()));
    p.rect_filled(part, 2.0, TEAL().linear_multiply(0.22));
    wave_columns(&p, over, &d, 0.0, secs, 1.0, DIM());
    p.rect_stroke(part, 2.0, Stroke::new(1.2, TEAL()));
    if let Some(tick) = inside {
        let frac = (tick - clip.start) as f64 / clip.len.max(1) as f64;
        let sec = if clip.reverse { (from - (last - first) * frac).max(first) } else { first + (last - first) * frac };
        p.line_segment([pos2(at(sec), over.top()), pos2(at(sec), over.bottom())], Stroke::new(1.5, egui::Color32::from_rgb(255, 184, 32)));
    }
    if hit.on_hover_text(super::ru("click to preview")).clicked() { shared.send(Cmd::Preview(d.clone())); }
    ui.label(egui::RichText::new(format!("В клипе {:.2}–{:.2} с из {secs:.2} с{}", first, last.min(secs),
        if clip.reverse { " · задом наперёд" } else { "" })).color(DIM()).size(12.0));
    if cut {
        // a reversed clip longer than its sound has a silent tail: it is trimmed off first, so each piece finds its part
        if clip.reverse && share < 1.0 {
            project.arrangement.clips[index].len = ((clip.len as f32 * share).round() as u32).max(1);
        }
        cut_at(project, index, &marks);
    }
}

/// Cuts the clip at every mark (ticks from its start). From the last one back, so `index` stays the piece still to be cut.
pub(super) fn cut_at(project: &mut Project, index: usize, marks: &[u32]) {
    let Some(start) = project.arrangement.clips.get(index).map(|c| c.start) else { return };
    for &mark in marks.iter().rev() {
        super::arrangement_ui::slice_at(project, &[index], start + mark);
    }
}

#[derive(Clone, Copy, PartialEq, Default)]
enum Cut { #[default] Hits, Grid(u32), Hand }

#[derive(Clone, Default)]
struct Chop {
    on: bool,
    mode: Cut,
    marks: Vec<u32>,
    /// what the marks were made for; another clip or another trim makes new ones
    key: Option<(usize, u32, u32, u32, bool, i8, String)>,
    /// the piece that was last listened to
    lit: Option<(u32, u32)>,
}

/// A piece of a sound from second `from` to second `to` (backwards when `from > to`), at the clip's speed.
fn piece(d: &crate::project::SampleData, from: f64, to: f64, speed: f64) -> crate::project::SampleData {
    let at = |sec: f64| ((sec.max(0.0) * d.rate as f64) as usize).min(d.mono.len());
    let (a, b) = (at(from.min(to)), at(from.max(to)));
    let take = |data: &[f32]| {
        let mut part = data[a.min(data.len())..b.min(data.len())].to_vec();
        if from > to { part.reverse(); }
        part
    };
    crate::project::SampleData { rate: (d.rate as f64 * speed).round().max(1000.0) as u32, mono: take(&d.mono), side: d.side.as_deref().map(take) }
}

#[cfg(test)]
mod clip_window_tests {
    use super::clip_window;
    use crate::arrangement::Clip;

    #[test]
    fn chopping_keeps_every_piece_on_its_part_of_the_sound() {
        for reverse in [false, true] {
            let mut project = crate::project::Project { bpm: 120.0, ..Default::default() };
            project.arrangement.clips.clear();
            let mut clip: Clip = serde_json::from_str(r#"{"pattern":0,"lane":0,"start":96,"len":384,"audio":true}"#).unwrap();
            clip.reverse = reverse;
            project.arrangement.clips.push(clip);
            super::cut_at(&mut project, 0, &[96, 288]);
            let mut pieces: Vec<(u32, u32, u32)> = project.arrangement.clips.iter().map(|c| (c.start, c.len, c.offset)).collect();
            pieces.sort_unstable();
            let offsets = if reverse { [288, 96, 0] } else { [0, 96, 288] };
            assert_eq!(pieces, vec![(96, 96, offsets[0]), (192, 192, offsets[1]), (384, 96, offsets[2])]);
        }
    }

    #[test]
    fn finds_hits_in_a_loop() {
        let rate = 44_100;
        let mut mono = vec![0.0f32; rate * 2];
        for beat in 0..4 {
            for i in 0..3000 {
                let fade = 1.0 - i as f32 / 3000.0;
                mono[beat * rate / 2 + i] = fade * if (i / 7) % 2 == 0 { 0.8 } else { -0.8 };
            }
        }
        let found = crate::audio_engine::stretch::hit_starts(&crate::project::SampleData { rate: rate as u32, mono, side: None });
        for beat in 1..4 {
            assert!(found.iter().any(|&at| at.abs_diff(beat * rate / 2) < rate / 50), "beat {beat}: {found:?}");
        }
        assert!(found.len() <= 4, "{found:?}");
    }

    #[test]
    fn follows_trim_and_pitch() {
        let project = crate::project::Project { bpm: 120.0, ..Default::default() };
        let mut clip: Clip = serde_json::from_str(r#"{"pattern":0,"lane":0,"start":0,"len":384,"audio":true,"offset":96}"#).unwrap();
        let near = |a: (f64, f64), b: (f64, f64)| (a.0 - b.0).abs() < 1e-9 && (a.1 - b.1).abs() < 1e-9;
        assert!(near(clip_window(&project, &clip), (0.5, 2.5)), "a bar at 120 BPM, a beat in");
        clip.pitch = 12;
        assert!(near(clip_window(&project, &clip), (0.5, 4.5)), "an octave up runs twice as far into the file");
    }
}
