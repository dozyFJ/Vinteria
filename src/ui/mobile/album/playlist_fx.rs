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
    pub pixels: bool,
    /// layered translucent waves rise from the bottom with the loudness
    pub waves: bool,
    /// the Playlist scrolls along with the song
    pub follow: bool,
    /// how hard it shakes and flashes, 0..1
    pub strength: f32,
}

impl Visual {
    pub(in crate::ui::mobile) fn load(ctx: &egui::Context) -> Self {
        ctx.data(|d| d.get_temp(egui::Id::new("m_playlist_visual")))
            .unwrap_or(Self { glow: false, shake: false, flash: false, sparks: false, pixels: false, waves: false, follow: true, strength: 0.6 })
    }
    pub(in crate::ui::mobile) fn store(self, ctx: &egui::Context) {
        ctx.data_mut(|d| {
            d.insert_temp(egui::Id::new("m_playlist_visual"), self);
            // the note editor lives outside this module and reads just this one
            d.insert_temp(egui::Id::new("m_playlist_follow"), self.follow);
        });
    }
    pub(in crate::ui::mobile) fn any(self) -> bool { self.glow || self.shake || self.flash || self.sparks || self.pixels || self.waves }
}

/// Where the Playlist is thrown to on this frame: hardest on a hit.
pub(in crate::ui::mobile) fn shake_offset(visual: Visual, pulse: Pulse) -> egui::Vec2 {
    let force = visual.strength * 9.0 * pulse.beat * (0.4 + 0.6 * pulse.level);
    vec2((pulse.time * 91.0).sin(), (pulse.time * 73.0).cos()) * force
}

/// How strong the picture is on this frame.
#[derive(Clone, Copy)]
pub(in crate::ui::mobile) struct Pulse {
    /// 0..1, the loudness of the mix: up at once, down slowly
    pub level: f32,
    /// 1 on a hit in the sound, fading after it
    pub beat: f32,
    /// counts the hits
    pub hits: u32,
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

/// Square pixels that burst over the Playlist on every hit in the sound and fade after it.
/// Layered translucent waves in the accent colour: they rise with the loudness of the mix and swell on a hit.
pub(in crate::ui::mobile) fn rising_waves(p: &egui::Painter, area: Rect, color: Color32, pulse: Pulse, strength: f32) {
    let p = p.with_clip_rect(area);
    let heights = [0.55, 0.42, 0.30, 0.20];
    let height = area.height() * (0.10 + 0.34 * pulse.level + 0.10 * pulse.beat);
    for (layer, share) in heights.into_iter().enumerate() {
        let layer_f = layer as f32;
        let tint = if layer % 2 == 0 { color } else { color.lerp_to_gamma(Color32::WHITE, 0.35) };
        let alpha = (0.10 + 0.07 * layer_f) * (0.5 + 0.5 * strength);
        let mut mesh = egui::Mesh::default();
        let steps = (area.width() / 14.0).ceil().max(2.0) as usize;
        for step in 0..=steps {
            let x = area.left() + area.width() * step as f32 / steps as f32;
            let phase = x * (0.006 + 0.002 * layer_f) + pulse.time * (0.7 + 0.35 * layer_f) * if layer % 2 == 0 { 1.0 } else { -1.0 };
            let top = area.bottom() - height * share * 2.0 - phase.sin() * (6.0 + 10.0 * pulse.level) - (phase * 0.5 + layer_f).sin() * 4.0;
            mesh.colored_vertex(pos2(x, top), tint.gamma_multiply(alpha));
            mesh.colored_vertex(pos2(x, area.bottom()), tint.gamma_multiply(alpha * 0.25));
        }
        for step in 0..steps as u32 {
            let i = step * 2;
            mesh.add_triangle(i, i + 1, i + 2);
            mesh.add_triangle(i + 1, i + 3, i + 2);
        }
        p.add(Shape::mesh(mesh));
    }
}

fn pixel_burst(p: &egui::Painter, area: Rect, colors: &[Color32], pulse: Pulse, strength: f32) {
    let cell = 16.0;
    let columns = (area.width() / cell).max(1.0) as u32;
    let rows = (area.height() / cell).max(1.0) as u32;
    let count = (60.0 + 340.0 * strength * (0.4 + 0.6 * pulse.level)) as u32;
    let fade = pulse.beat.sqrt();
    for i in 0..count {
        // the same pixels until the next hit, then new ones
        let mut n = (pulse.hits.wrapping_mul(0x9E37_79B9) ^ i.wrapping_mul(0x85EB_CA6B)).wrapping_add(0x1656_67B1);
        n = (n ^ (n >> 15)).wrapping_mul(0x2C1B_3C6D);
        n ^= n >> 13;
        let size = cell * if n % 9 == 0 { 2.0 } else { 1.0 };
        let at = area.min + vec2((n % columns) as f32 * cell, ((n >> 9) % rows) as f32 * cell);
        let color = colors[(n >> 20) as usize % colors.len()];
        p.rect_filled(Rect::from_min_size(at, vec2(size - 1.0, size - 1.0)), 0.0,
            color.gamma_multiply(fade * (0.25 + 0.65 * ((n >> 4) % 100) as f32 / 100.0)));
    }
}

impl VinteriaApp {
    /// None while the switch is off or nothing plays.
    pub(in crate::ui::mobile) fn playlist_pulse(&mut self, ctx: &egui::Context, playing: bool) -> Option<Pulse> {
        let visual = Visual::load(ctx);
        if !playing || !visual.any() { return None; }
        let peak = self.shared.peak(crate::mixer::NUM_STRIPS);
        let heard = peak[0].max(peak[1]).clamp(0.0, 1.0).sqrt();
        let id = egui::Id::new("m_playlist_fx_level");
        let fall = ctx.input(|i| i.stable_dt).min(0.1) * 2.5;
        let level = heard.max(ctx.data(|d| d.get_temp::<f32>(id)).unwrap_or(0.0) - fall);
        ctx.data_mut(|d| d.insert_temp(id, level));
        // the beat comes from what is actually heard, not from the tempo: a break stays calm, a drop hits hard
        let heard = super::super::visualizer::hear(ctx, &mut self.viz, &self.shared, self.audio.sample_rate as f32);
        let beat = heard.punch * heard.punch * (0.55 + 0.45 * heard.bass);
        Some(Pulse { level, beat, hits: heard.hits, time: ctx.input(|i| i.time % 1000.0) as f32, glow: visual.glow, sparks: visual.sparks })
    }

    /// The Playlist with what "Визуал" does to the whole of it: the shake and the flash on a hit.
    pub(in crate::ui::mobile) fn album_playlist_alive(&mut self, ui: &mut Ui) {
        let visual = Visual::load(ui.ctx());
        let layer = ui.layer_id();
        let start = ui.ctx().graphics_mut(|g| g.entry(layer).next_idx());
        self.m_playlist(ui);
        if !(visual.shake || visual.flash || visual.pixels || visual.waves) { return; }
        let pos = self.playhead_tick(ui.ctx());
        let playing = self.playing() && self.project.song_mode;
        let Some(pulse) = self.playlist_pulse(ui.ctx(), playing) else { return; };
        if visual.flash {
            ui.painter().rect_filled(ui.max_rect(), 0.0, p_accent().gamma_multiply(0.16 * visual.strength * pulse.beat * pulse.beat));
        }
        if visual.waves {
            rising_waves(ui.painter(), ui.max_rect(), p_accent(), pulse, visual.strength);
        }
        if visual.pixels {
            let mut colors: Vec<Color32> = self.project.arrangement.clips.iter()
                .filter(|c| !c.mute && (c.start..c.end_tick()).contains(&pos) && !self.project.arrangement.silent(c.lane))
                .map(|c| lane_col(c.lane)).collect();
            if colors.is_empty() { colors.push(p_accent()); }
            pixel_burst(ui.painter(), ui.max_rect(), &colors, pulse, visual.strength);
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
            super::check(ui, &mut visual.flash, "Вспышки в удар");
            super::check(ui, &mut visual.sparks, "Искры");
            super::check(ui, &mut visual.pixels, "Пиксели в бит");
            super::check(ui, &mut visual.waves, "Волны снизу");
            ui.separator();
            super::check(ui, &mut visual.follow, "Ехать за курсором");
            ui.add_space(4.0);
            ui.label(RichText::new("Сила").size(fs(11.0)).color(muted()));
            let width = ui.available_width().min(182.0);
            super::rail_slider(ui, &mut visual.strength, 0.0, 1.0, vec2(width, 20.0), p_accent(), false);
        });
        visual.store(ui.ctx());
    }
}
