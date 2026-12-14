//! "Визуал": the Playlist comes alive while it plays. The channels that sound light up behind their clips, a trail
//! follows the playhead and the playing clips glow with the level of the mix.
use super::*;

/// What "Визуал" has switched on.
#[derive(Clone, Copy)]
pub(in crate::ui::mobile) struct Visual {
    pub glow: bool,
    pub shake: bool,
    pub flash: bool,
    pub sparks: bool,
    /// how hard it shakes and flashes, 0..1
    pub strength: f32,
}

impl Visual {
    pub(in crate::ui::mobile) fn load(ctx: &egui::Context) -> Self {
        ctx.data(|d| d.get_temp(egui::Id::new("m_playlist_visual")))
            .unwrap_or(Self { glow: false, shake: false, flash: false, sparks: false, strength: 0.6 })
    }
    pub(in crate::ui::mobile) fn store(self, ctx: &egui::Context) {
        ctx.data_mut(|d| d.insert_temp(egui::Id::new("m_playlist_visual"), self));
    }
    pub(in crate::ui::mobile) fn any(self) -> bool { self.glow || self.shake || self.flash || self.sparks }
}

/// Where the Playlist is thrown to on this frame: hardest on the beat.
pub(in crate::ui::mobile) fn shake_offset(visual: Visual, pulse: Pulse) -> egui::Vec2 {
    let force = visual.strength * 9.0 * pulse.beat * (0.4 + 0.6 * pulse.level);
    vec2((pulse.time * 91.0).sin(), (pulse.time * 73.0).cos()) * force
}

/// How strong the picture is on this frame.
#[derive(Clone, Copy)]
pub(in crate::ui::mobile) struct Pulse {
    /// 0..1, the loudness of the mix: up at once, down slowly
    pub level: f32,
    /// 1 on the beat, fading to 0 before the next
    pub beat: f32,
    /// seconds, for what moves by itself
    pub time: f32,
    pub glow: bool,
    pub sparks: bool,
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
    if pulse.sparks {
        // sparks fly back from the playhead
        for i in 0..14 {
            let seed = ((i as f32 * 12.9898 + row.top() * 0.131).sin() * 43758.547).fract().abs();
            let age = (pulse.time * (1.1 + seed) + seed * 7.0).fract();
            let at = pos2(x - age * (50.0 + 140.0 * seed), row.center().y + (seed - 0.5) * row.height() * (0.3 + age));
            p.circle_filled(at, (1.0 - age) * (2.0 + 3.0 * pulse.beat), color.gamma_multiply(1.0 - age * 0.6));
        }
    }
    if !pulse.glow { return; }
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
    if !pulse.glow { return; }
    let strength = 0.55 + 0.45 * pulse.level.max(pulse.beat * 0.6);
    for ring in 0..3 {
        let out = 1.0 + ring as f32 * (1.6 + 2.0 * pulse.beat);
        p.rect_stroke(clip.expand(out), rr(6.0 + out), Stroke::new(2.0, color.gamma_multiply(strength * (0.85 - 0.25 * ring as f32))));
    }
}

impl VinteriaApp {
    /// None while the switch is off or nothing plays.
    pub(in crate::ui::mobile) fn playlist_pulse(&self, ctx: &egui::Context, tick: u32, playing: bool) -> Option<Pulse> {
        let visual = Visual::load(ctx);
        if !playing || !visual.any() { return None; }
        let peak = self.shared.peak(crate::mixer::NUM_STRIPS);
        let heard = peak[0].max(peak[1]).clamp(0.0, 1.0).sqrt();
        let id = egui::Id::new("m_playlist_fx_level");
        let fall = ctx.input(|i| i.stable_dt).min(0.1) * 2.5;
        let level = heard.max(ctx.data(|d| d.get_temp::<f32>(id)).unwrap_or(0.0) - fall);
        ctx.data_mut(|d| d.insert_temp(id, level));
        let beat = TICKS_PER_BAR / 4;
        let left = 1.0 - (tick % beat) as f32 / beat as f32;
        Some(Pulse { level, beat: left * left, time: ctx.input(|i| i.time % 1000.0) as f32, glow: visual.glow, sparks: visual.sparks })
    }

    /// The Playlist with what "Визуал" does to the whole of it: the shake and the flash on the beat.
    pub(in crate::ui::mobile) fn album_playlist_alive(&mut self, ui: &mut Ui) {
        let visual = Visual::load(ui.ctx());
        let layer = ui.layer_id();
        let start = ui.ctx().graphics_mut(|g| g.entry(layer).next_idx());
        self.m_playlist(ui);
        if !(visual.shake || visual.flash) { return; }
        let pos = self.playhead_tick(ui.ctx());
        let playing = self.playing() && self.project.song_mode;
        let Some(pulse) = self.playlist_pulse(ui.ctx(), pos, playing) else { return; };
        if visual.flash {
            ui.painter().rect_filled(ui.max_rect(), 0.0, p_accent().gamma_multiply(0.16 * visual.strength * pulse.beat * pulse.beat));
        }
        if visual.shake {
            let offset = shake_offset(visual, pulse);
            ui.ctx().graphics_mut(|g| {
                let list = g.entry(layer);
                let end = list.next_idx();
                list.transform_range(start, end, egui::emath::TSTransform::from_translation(offset));
            });
        }
    }

    /// The ticks under the "Визуал" button.
    pub(in crate::ui::mobile) fn album_visual_button(&mut self, ui: &mut Ui) {
        let mut visual = Visual::load(ui.ctx());
        let button = ui.add(state_button("Визуал", visual.any())).on_hover_text("Что происходит в плейлисте, пока играет трек");
        let menu = egui::Id::new("m_playlist_visual_menu");
        if button.clicked() { ui.memory_mut(|m| m.toggle_popup(menu)); }
        egui::popup::popup_below_widget(ui, menu, &button, egui::PopupCloseBehavior::CloseOnClickOutside, |ui| {
            ui.set_min_width(190.0);
            super::check(ui, &mut visual.glow, "Свет и волны");
            super::check(ui, &mut visual.shake, "Тряска");
            super::check(ui, &mut visual.flash, "Вспышки на долю");
            super::check(ui, &mut visual.sparks, "Искры");
            ui.add_space(4.0);
            ui.label(RichText::new("Сила").size(fs(11.0)).color(muted()));
            let width = ui.available_width().min(182.0);
            super::rail_slider(ui, &mut visual.strength, 0.0, 1.0, vec2(width, 20.0), p_accent(), false);
        });
        visual.store(ui.ctx());
    }
}
