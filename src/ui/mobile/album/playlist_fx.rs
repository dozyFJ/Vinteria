//! "Визуал": the Playlist comes alive while it plays. The channels that sound light up behind their clips, a trail
//! follows the playhead and the playing clips glow with the level of the mix.
use super::*;

/// The toolbar switch.
pub(in crate::ui::mobile) const PLAYLIST_FX: &str = "m_playlist_fx";

/// How strong the picture is on this frame.
#[derive(Clone, Copy)]
pub(in crate::ui::mobile) struct Pulse {
    /// 0..1, the loudness of the mix: up at once, down slowly
    pub level: f32,
    /// 1 on the beat, fading to 0 before the next
    pub beat: f32,
}

fn fade_quad(p: &egui::Painter, rect: Rect, left: Color32, right: Color32) {
    let mut mesh = egui::Mesh::default();
    for (at, color) in [(rect.left_top(), left), (rect.right_top(), right), (rect.right_bottom(), right), (rect.left_bottom(), left)] {
        mesh.colored_vertex(at, color);
    }
    mesh.add_triangle(0, 1, 2);
    mesh.add_triangle(0, 2, 3);
    p.add(Shape::mesh(mesh));
}

/// The background of a channel that is sounding: a wash over the row, brightest where the playhead is.
pub(in crate::ui::mobile) fn lane_glow(p: &egui::Painter, row: Rect, x: f32, color: Color32, pulse: Pulse) {
    let strength = 0.6 + 0.4 * pulse.level;
    p.rect_filled(row, 0.0, color.gamma_multiply((0.08 + 0.10 * pulse.beat) * strength));
    let clear = Color32::TRANSPARENT;
    let tail = 160.0 + 260.0 * pulse.level;
    fade_quad(p, Rect::from_min_max(pos2(x - tail, row.top()), pos2(x, row.bottom())), clear,
        color.gamma_multiply((0.34 + 0.22 * pulse.beat) * strength));
    fade_quad(p, Rect::from_min_max(pos2(x, row.top()), pos2(x + 46.0, row.bottom())), color.gamma_multiply(0.34 * strength), clear);
}

/// A halo around a playing clip.
pub(in crate::ui::mobile) fn clip_glow(p: &egui::Painter, clip: Rect, color: Color32, pulse: Pulse) {
    let strength = 0.55 + 0.45 * pulse.level.max(pulse.beat * 0.6);
    for ring in 0..3 {
        let out = 1.0 + ring as f32 * (1.6 + 2.0 * pulse.beat);
        p.rect_stroke(clip.expand(out), rr(6.0 + out), Stroke::new(2.0, color.gamma_multiply(strength * (0.85 - 0.25 * ring as f32))));
    }
}

impl VinteriaApp {
    /// None while the switch is off or nothing plays.
    pub(in crate::ui::mobile) fn playlist_pulse(&self, ctx: &egui::Context, tick: u32, playing: bool) -> Option<Pulse> {
        if !playing || !ctx.data(|d| d.get_temp::<bool>(egui::Id::new(PLAYLIST_FX))).unwrap_or(false) { return None; }
        let peak = self.shared.peak(crate::mixer::NUM_STRIPS);
        let heard = peak[0].max(peak[1]).clamp(0.0, 1.0).sqrt();
        let id = egui::Id::new("m_playlist_fx_level");
        let fall = ctx.input(|i| i.stable_dt).min(0.1) * 2.5;
        let level = heard.max(ctx.data(|d| d.get_temp::<f32>(id)).unwrap_or(0.0) - fall);
        ctx.data_mut(|d| d.insert_temp(id, level));
        let beat = TICKS_PER_BAR / 4;
        let left = 1.0 - (tick % beat) as f32 / beat as f32;
        Some(Pulse { level, beat: left * left })
    }
}
