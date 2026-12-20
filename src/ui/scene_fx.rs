//! Live scenes, as AOS's `SceneAnimator`: the moving parts of a theme (stars, waves, embers, snow, fireflies, bokeh,
//! clouds, rain, petals, code rain) drawn over its still scene behind the Playlist. Everything is placed by the time and a
//! fixed hash, so nothing is kept between frames; only the visible rectangle is drawn.

use egui::{pos2, vec2, Color32, Painter, Rect, Stroke};

/// The live scene is on unless switched off in the settings (file scene_live_off.txt).
static LIVE: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0); // 0 not read, 1 on, 2 off
pub fn live_on() -> bool {
    use std::sync::atomic::Ordering::Relaxed;
    if LIVE.load(Relaxed) == 0 { LIVE.store(if std::path::Path::new("scene_live_off.txt").exists() { 2 } else { 1 }, Relaxed); }
    LIVE.load(Relaxed) == 1
}
pub fn set_live(on: bool) {
    LIVE.store(if on { 1 } else { 2 }, std::sync::atomic::Ordering::Relaxed);
    if on { let _ = std::fs::remove_file("scene_live_off.txt"); } else { let _ = std::fs::write("scene_live_off.txt", "off"); }
}

/// 0..1 from an index and a salt, the same every frame.
fn h(i: u32, salt: u32) -> f32 {
    let mut x = i.wrapping_mul(0x9E37_79B9) ^ salt.wrapping_mul(0x85EB_CA6B);
    x ^= x >> 15;
    x = x.wrapping_mul(0x2C1B_3C6D);
    x ^= x >> 12;
    (x & 0xFFFF) as f32 / 65535.0
}

fn a(c: Color32, k: f32) -> Color32 {
    c.gamma_multiply(k.clamp(0.0, 1.0))
}

/// What moves in a theme, by its AOS id and family.
#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Sea,
    Nature,
    Embers,
    Snow,
    Bokeh,
    Clouds,
    Rain,
    Petals,
    Code,
    Neon,
    Desert,
    Calm,
}

/// The scene of palette `n`. Winteria's own five get one each (they all were the plain gradient with the same glows).
fn kind_of(n: u8) -> Kind {
    if super::theme::palette_family(n) == "own" {
        return [Kind::Sea, Kind::Embers, Kind::Desert, Kind::Nature, Kind::Neon][(n as usize).min(4)];
    }
    kind(super::theme::palette_id(n), super::theme::palette_family(n))
}

fn kind(id: &str, family: &str) -> Kind {
    match id {
        "ocean" | "lagoon" | "sunrise" | "blue" => Kind::Sea,
        "ember" | "volcano" | "inferno" | "hornet" | "royal" => Kind::Embers,
        "snow" | "glacier" | "alps" => Kind::Snow,
        "storm" => Kind::Rain,
        "fog" => Kind::Clouds,
        "sakura" | "rose" | "dawn" => Kind::Petals,
        "desert" => Kind::Desert,
        "matrix" | "circuit" | "x_blocks" => Kind::Code,
        "neon" | "synth" | "space" => Kind::Neon,
        _ if id.starts_with("bokeh_") || id == "aurora" || id == "twilight" => Kind::Bokeh,
        _ => match family {
            "nature" => Kind::Nature,
            "calm" => Kind::Clouds,
            "energy" => Kind::Embers,
            "cyber" => Kind::Neon,
            "dreamy" => Kind::Bokeh,
            _ => Kind::Calm,
        },
    }
}

/// True when the live scene of palette `n` is busy (many moving marks): the rows over it need denser glass.
pub fn busy(n: u8) -> bool {
    matches!(kind_of(n), Kind::Code | Kind::Neon | Kind::Snow | Kind::Rain)
}

/// Draw the moving parts of palette `n` over its scene in `r` at time `t` (seconds). `calm` scales how strong they are.
pub fn paint(p: &Painter, r: Rect, n: u8, light: bool, t: f64, calm: f32) {
    if r.width() < 8.0 || r.height() < 8.0 { return; }
    let id = super::theme::palette_id(n);
    let family = super::theme::palette_family(n);
    let [_, _, shine] = super::theme::palette_scene(n, light);
    let accent = super::theme::palette_accent(n, light);
    let t = (t % 100_000.0) as f32;
    let at = |x: f32, y: f32| pos2(r.left() + x * r.width(), r.top() + y * r.height());
    // by night every theme has its stars (AOS twinkles them over the whole sky)
    if !light {
        let white = Color32::WHITE;
        for i in 0..60 {
            let (x, y) = (h(i, 1), h(i, 2) * 0.7);
            let tw = 0.5 + 0.5 * (t * (1.0 + h(i, 3) * 1.8) + h(i, 4) * 6.28).sin();
            p.circle_filled(at(x, y), 1.1 + h(i, 5) * 0.9, a(white, (0.10 + 0.35 * tw) * calm));
        }
        // a shooting star every 9 s
        let k = (t / 9.0).fract();
        if k < 0.12 {
            let s = (t / 9.0).floor() as u32;
            let from = at(0.2 + h(s, 6) * 0.6, 0.05 + h(s, 7) * 0.2);
            let len = r.width() * 0.12;
            let head = from + vec2(len * 1.6 * k / 0.12, len * 0.5 * k / 0.12);
            let fade = 1.0 - k / 0.12;
            p.line_segment([head - vec2(len * 0.5, len * 0.16), head], Stroke::new(1.5, a(Color32::WHITE, 0.5 * fade * calm)));
        }
    }
    let strength = if light { 0.55 * calm } else { calm };
    let _ = (id, family);
    match kind_of(n) {
        Kind::Desert => {
            // heat haze: faint grains drifting along the dunes
            for i in 0..30 {
                let x = (h(i, 60) + t * (0.01 + h(i, 61) * 0.02)).fract();
                let y = 0.6 + h(i, 62) * 0.35 + 0.01 * (t * 1.3 + i as f32).sin();
                p.circle_filled(at(x, y), 1.0 + h(i, 63), a(shine, 0.25 * strength));
            }
        }
        Kind::Sea => {
            // slow wave lines along the bottom, and a few fish by day
            for line in 0..4 {
                let y0 = 0.62 + line as f32 * 0.09;
                let amp = r.height() * (0.012 + line as f32 * 0.004);
                let speed = 0.25 + line as f32 * 0.08;
                let steps = 48;
                let pts: Vec<_> = (0..=steps).map(|s| {
                    let x = s as f32 / steps as f32;
                    let y = at(x, y0).y + amp * ((x * 7.0 + t * speed + line as f32).sin() + 0.4 * (x * 13.0 - t * speed * 1.7).sin());
                    pos2(at(x, 0.0).x, y)
                }).collect();
                p.add(egui::Shape::line(pts, Stroke::new(1.4, a(shine, (0.22 - line as f32 * 0.03) * strength))));
            }
            if light {
                for i in 0..4 {
                    let x = ((h(i, 8) + t * (0.015 + h(i, 9) * 0.02)) % 1.2) - 0.1;
                    let y = 0.7 + h(i, 10) * 0.25 + 0.01 * (t * 1.5 + i as f32).sin();
                    let c = at(x, y);
                    let col = a(accent, 0.25 * strength);
                    p.add(egui::Shape::ellipse_filled(c, vec2(7.0, 3.2), col));
                    p.add(egui::Shape::convex_polygon(vec![c - vec2(6.0, 0.0), c - vec2(11.0, 3.5), c - vec2(11.0, -3.5)], col, Stroke::NONE));
                }
            }
        }
        Kind::Nature => {
            if light {
                // birds: little V shapes crossing the sky
                for i in 0..5 {
                    let x = ((h(i, 11) + t * (0.02 + h(i, 12) * 0.015)) % 1.3) - 0.15;
                    let y = 0.1 + h(i, 13) * 0.3 + 0.015 * (t * 0.8 + i as f32).sin();
                    let c = at(x, y);
                    let flap = 3.0 + 2.0 * (t * 6.0 + i as f32 * 1.3).sin();
                    let col = Stroke::new(1.3, a(Color32::from_rgb(40, 48, 56), 0.35 * strength));
                    p.line_segment([c - vec2(6.0, flap), c], col);
                    p.line_segment([c, c + vec2(6.0, -flap)], col);
                }
            } else {
                // fireflies
                for i in 0..22 {
                    let x = h(i, 14) + 0.04 * (t * (0.3 + h(i, 15) * 0.4) + i as f32).sin();
                    let y = 0.45 + h(i, 16) * 0.5 + 0.04 * (t * (0.25 + h(i, 17) * 0.3) + i as f32 * 2.0).cos();
                    let glow = 0.5 + 0.5 * (t * (1.5 + h(i, 18)) + i as f32).sin();
                    let c = at(x, y);
                    p.circle_filled(c, 7.0, a(Color32::from_rgb(220, 255, 120), 0.06 * glow * strength));
                    p.circle_filled(c, 1.8, a(Color32::from_rgb(230, 255, 150), 0.65 * glow * strength));
                }
            }
        }
        Kind::Embers => {
            for i in 0..36 {
                let speed = 0.05 + h(i, 19) * 0.08;
                let k = (h(i, 20) + t * speed).fract();
                let x = h(i, 21) + 0.03 * (t * 1.3 + i as f32).sin();
                let c = at(x, 1.02 - k * 1.05);
                let col = if light { accent } else { Color32::from_rgb(255, 150, 60) };
                p.circle_filled(c, 1.3 + h(i, 22) * 1.4, a(col, (1.0 - k) * 0.6 * strength));
            }
        }
        Kind::Snow => {
            for i in 0..70 {
                let speed = 0.03 + h(i, 23) * 0.05;
                let k = (h(i, 24) + t * speed).fract();
                let x = h(i, 25) + 0.02 * (t * 0.9 + i as f32).sin();
                let col = if light { Color32::from_rgb(150, 175, 200) } else { Color32::WHITE };
                p.circle_filled(at(x, k), 1.0 + h(i, 26) * 1.6, a(col, 0.45 * strength));
            }
        }
        Kind::Rain => {
            for i in 0..60 {
                let k = (h(i, 27) + t * (0.5 + h(i, 28) * 0.3)).fract();
                let c = at(h(i, 29), k);
                let col = if light { Color32::from_rgb(90, 110, 140) } else { Color32::from_rgb(170, 190, 220) };
                p.line_segment([c, c + vec2(-2.0, 12.0)], Stroke::new(1.0, a(col, 0.3 * strength)));
            }
            // a lightning flash now and then
            let k = (t / 13.0).fract();
            if k < 0.03 && !light {
                p.rect_filled(r, 0.0, a(Color32::WHITE, 0.05 * (1.0 - k / 0.03) * calm));
            }
        }
        Kind::Clouds => {
            for i in 0..5 {
                let x = ((h(i, 30) + t * (0.006 + h(i, 31) * 0.006)) % 1.5) - 0.25;
                let c = at(x, 0.1 + h(i, 32) * 0.45);
                let w = r.width() * (0.12 + h(i, 33) * 0.1);
                let col = if light { Color32::WHITE } else { Color32::from_rgb(150, 165, 180) };
                for k in 0..3 {
                    let off = vec2((k as f32 - 1.0) * w * 0.35, (k % 2) as f32 * -w * 0.06);
                    p.add(egui::Shape::ellipse_filled(c + off, vec2(w * 0.4, w * 0.16), a(col, 0.10 * strength)));
                }
            }
        }
        Kind::Petals => {
            for i in 0..26 {
                let k = (h(i, 34) + t * (0.025 + h(i, 35) * 0.03)).fract();
                let x = h(i, 36) + 0.06 * (t * 0.7 + i as f32).sin() + k * 0.1;
                let c = at(x, k);
                let turn = t * (1.0 + h(i, 37)) + i as f32;
                let col = a(if light { accent } else { Color32::from_rgb(255, 170, 200) }, 0.4 * strength);
                p.add(egui::Shape::ellipse_filled(c, vec2(3.5 + 1.5 * turn.sin().abs(), 2.0), col));
            }
        }
        Kind::Code => {
            // falling columns of light, as code rain
            let cols = 26;
            for i in 0..cols {
                let k = (h(i, 38) + t * (0.08 + h(i, 39) * 0.1)).fract();
                let x = (i as f32 + 0.5) / cols as f32;
                for s in 0..8 {
                    let y = k - s as f32 * 0.03;
                    if !(0.0..=1.0).contains(&y) { continue; }
                    let c = at(x, y);
                    p.rect_filled(Rect::from_center_size(c, vec2(3.0, 6.0)), 0.0, a(accent, (0.45 - s as f32 * 0.05) * strength));
                }
            }
        }
        Kind::Neon => {
            // a slow scan line and blinking lights
            let y = (t * 0.06).fract();
            p.rect_filled(Rect::from_min_size(at(0.0, y), vec2(r.width(), 2.0)), 0.0, a(accent, 0.18 * strength));
            for i in 0..24 {
                let on = (t * (0.6 + h(i, 40)) + h(i, 41) * 6.0).sin() > 0.6;
                if on { p.circle_filled(at(h(i, 42), 0.5 + h(i, 43) * 0.5), 1.6, a(if i % 2 == 0 { accent } else { shine }, 0.6 * strength)); }
            }
        }
        Kind::Bokeh => {
            for i in 0..12 {
                let x = h(i, 44) + 0.05 * (t * (0.08 + h(i, 45) * 0.08) + i as f32).sin();
                let y = h(i, 46) + 0.05 * (t * (0.06 + h(i, 47) * 0.06) + i as f32 * 1.7).cos();
                let rad = r.height() * (0.04 + h(i, 48) * 0.07);
                let breathe = 0.6 + 0.4 * (t * 0.5 + i as f32).sin();
                let col = if i % 3 == 0 { accent } else { shine };
                p.circle_filled(at(x, y), rad, a(col, 0.09 * breathe * strength));
            }
        }
        Kind::Calm => {
            // minimal themes: two soft shapes that drift
            for i in 0..2 {
                let c = at(0.3 + 0.4 * i as f32 + 0.05 * (t * 0.05 + i as f32).sin(), 0.4 + 0.1 * (t * 0.04 + i as f32 * 2.0).cos());
                p.circle_filled(c, r.height() * 0.25, a(accent, 0.05 * strength));
            }
        }
    }
}

fn lerp(x: Color32, y: Color32, t: f32) -> Color32 {
    let t = t.clamp(0.0, 1.0);
    let ch = |u: u8, v: u8| (u as f32 + (v as f32 - u as f32) * t).round() as u8;
    Color32::from_rgba_unmultiplied(ch(x.r(), y.r()), ch(x.g(), y.g()), ch(x.b(), y.b()), ch(x.a(), y.a()))
}

/// A silhouette: everything under the line `top(x)` (x and the result 0..1 of `r`), down to the bottom of `r`, in one
/// colour fading to `low` at the bottom. One triangle strip: any shape of hills, peaks or dunes, at a few hundred vertices.
fn land(p: &Painter, r: Rect, color: Color32, low: Color32, top: impl Fn(f32) -> f32) {
    const N: usize = 96;
    let mut mesh = egui::epaint::Mesh::default();
    for k in 0..=N {
        let x = k as f32 / N as f32;
        let px = r.left() + x * r.width();
        mesh.colored_vertex(pos2(px, r.top() + top(x).clamp(0.0, 1.0) * r.height()), color);
        mesh.colored_vertex(pos2(px, r.bottom()), low);
        if k > 0 {
            let i = (2 * k) as u32;
            mesh.add_triangle(i - 2, i - 1, i);
            mesh.add_triangle(i - 1, i + 1, i);
        }
    }
    p.add(mesh);
}

/// A ridge line: the sum of a few waves, the same every frame.
fn ridge(x: f32, base: f32, height: f32, seed: u32) -> f32 {
    let mut y = 0.0;
    for k in 0..4 {
        let f = 1.5 + k as f32 * 2.3 + h(seed, k) * 2.0;
        y += (x * f * std::f32::consts::TAU + h(seed, k + 9) * 6.28).sin() / (1.0 + k as f32);
    }
    base - height * (0.5 + 0.25 * y)
}

/// The still landscape of palette `n` under its sky: what tells the themes apart at a glance, as AOS's wallpapers do —
/// the sea with its horizon, mountains with pines, snowy peaks, a volcano, dunes, a neon sun over a grid. Drawn after the
/// sky gradient and before the moving parts. `calm` < 1 keeps it soft (the light look).
pub fn scenery(p: &Painter, r: Rect, n: u8, light: bool, calm: f32) {
    if r.width() < 8.0 || r.height() < 8.0 { return; }
    let [top, bottom, shine] = super::theme::palette_scene(n, light);
    let accent = super::theme::palette_accent(n, light);
    let at = |x: f32, y: f32| pos2(r.left() + x * r.width(), r.top() + y * r.height());
    let soft = if light { 0.55 } else { 1.0 } * calm.min(1.0);
    // a far layer is close to the sky, a near one is deep (dark) or, by day, a stronger tint of the theme
    let layer = |depth: f32| {
        let deep = if light { lerp(bottom, accent, 0.5) } else { lerp(bottom, Color32::BLACK, 0.72) };
        a(lerp(lerp(top, bottom, 0.85), deep, 0.25 + 0.75 * depth), soft)
    };
    let fade = |c: Color32| lerp(c, bottom, 0.4);
    let size = r.width().max(r.height());
    match kind_of(n) {
        Kind::Sea => {
            let horizon = 0.58;
            super::theme::paint_glow(p, at(0.72, horizon - 0.04), size * 0.22, shine, 1.4 * calm);
            p.circle_filled(at(0.72, horizon - 0.05), r.height() * 0.07, a(lerp(shine, Color32::WHITE, 0.5), 0.55 * soft));
            land(p, r, layer(0.35), layer(0.35), |x| if (0.05..0.35).contains(&x) {
                // an island on the left of the horizon
                let k = (x - 0.05) / 0.3;
                horizon - 0.07 * (k * std::f32::consts::PI).sin().powf(0.7) * (0.8 + 0.2 * (x * 40.0).sin())
            } else { horizon });
            land(p, r, a(lerp(bottom, accent, 0.25), 0.8 * soft), a(lerp(bottom, Color32::BLACK, 0.3), soft), |_| horizon);
            for i in 0..7 {
                let y = horizon + 0.03 + i as f32 * 0.055;
                let w = 0.05 + i as f32 * 0.03;
                p.line_segment([at(0.72 - w, y), at(0.72 + w, y)], Stroke::new(1.5 + i as f32 * 0.3, a(shine, (0.35 - i as f32 * 0.04) * soft)));
            }
        }
        Kind::Nature => {
            super::theme::paint_glow(p, at(0.25, 0.3), size * 0.3, shine, calm);
            land(p, r, layer(0.15), fade(layer(0.15)), |x| ridge(x, 0.5, 0.22, 11));
            land(p, r, layer(0.45), fade(layer(0.45)), |x| ridge(x, 0.66, 0.16, 12));
            let near = |x: f32| ridge(x, 0.84, 0.1, 13);
            land(p, r, layer(0.8), layer(0.9), near);
            // pines along the near hills
            for i in 0..26 {
                let x = h(i, 20);
                let base = near(x) + 0.02;
                let tall = r.height() * (0.06 + h(i, 21) * 0.07);
                let half = tall * 0.32;
                let foot = at(x, base);
                p.add(egui::Shape::convex_polygon(vec![foot + vec2(0.0, -tall), foot + vec2(half, 0.0), foot + vec2(-half, 0.0)], layer(0.95), Stroke::NONE));
            }
        }
        Kind::Snow => {
            super::theme::paint_glow(p, at(0.7, 0.25), size * 0.3, shine, calm);
            for (k, (base, height, depth)) in [(0.66f32, 0.4f32, 0.35f32), (0.82, 0.3, 0.7)].into_iter().enumerate() {
                let k = k as u32;
                // peaks of different heights and widths: the lowest of a few cones at each x
                let peaks = move |x: f32| {
                    let mut y = base;
                    for i in 0..7u32 {
                        let px = (i as f32 + 0.2 + 0.6 * h(i, 30 + k)) / 7.0 * 1.2 - 0.1;
                        let top = base - height * (0.45 + 0.55 * h(i, 40 + k));
                        let slope = 1.1 + h(i, 50 + k) * 1.2;
                        y = y.min(top + slope * (x - px).abs());
                    }
                    y
                };
                land(p, r, layer(depth), layer(depth + 0.15), peaks);
                // the caps: the same peaks, white down to a line under each summit
                let snow = a(Color32::from_gray(if light { 255 } else { 220 }), 0.8 * soft);
                let line = base - height * 0.5;
                land(p, Rect::from_min_max(r.min, pos2(r.right(), r.top() + line * r.height())), snow, a(snow, 0.15), move |x| {
                    let y = peaks(x);
                    if y < line { y / line } else { 1.0 }
                });
            }
            let field = Color32::from_gray(if light { 245 } else { 150 });
            land(p, r, a(field, 0.3 * soft), a(field, 0.4 * soft), |x| ridge(x, 0.93, 0.04, 32));
        }
        Kind::Embers => {
            let crater = at(0.62, 0.42);
            super::theme::paint_glow(p, crater, size * 0.25, accent, 1.8 * calm);
            let cone = |x: f32| {
                let d = (x - 0.62).abs();
                if d < 0.05 { 0.44 } else { (0.44 + (d - 0.05) * 1.1).min(0.9) }
            };
            land(p, r, layer(0.15), fade(layer(0.15)), |x| ridge(x, 0.72, 0.12, 40));
            land(p, r, layer(0.55), layer(0.7), cone);
            // lava down the slope
            for side in [-1.0f32, 1.0] {
                let pts: Vec<_> = (0..12).map(|k| {
                    let f = k as f32 / 11.0;
                    let x = 0.62 + side * (0.02 + f * 0.12) + 0.01 * (f * 9.0).sin();
                    at(x, cone(x) + 0.01)
                }).collect();
                p.add(egui::Shape::line(pts, Stroke::new(2.0, a(accent, 0.6 * soft))));
            }
            land(p, r, layer(0.9), layer(1.0), |x| ridge(x, 0.9, 0.06, 41));
        }
        Kind::Desert => {
            super::theme::paint_glow(p, at(0.3, 0.38), size * 0.28, shine, 1.4 * calm);
            p.circle_filled(at(0.3, 0.4), r.height() * 0.09, a(lerp(shine, Color32::WHITE, 0.3), 0.5 * soft));
            let dune = |x: f32, base: f32, amp: f32, f: f32, ph: f32| base - amp * (0.5 + 0.5 * (x * f + ph).sin()).powf(1.6);
            land(p, r, layer(0.2), fade(layer(0.2)), |x| dune(x, 0.62, 0.1, 9.0, 1.0));
            land(p, r, a(lerp(layer(0.45), accent, 0.15), soft), fade(layer(0.5)), |x| dune(x, 0.76, 0.12, 6.0, 2.5));
            land(p, r, layer(0.75), layer(0.85), |x| dune(x, 0.92, 0.1, 4.0, 0.3));
        }
        Kind::Neon | Kind::Code => {
            let horizon = 0.6;
            let sun = at(0.5, horizon - 0.12);
            let rad = r.height() * 0.2;
            super::theme::paint_glow(p, sun, rad * 2.2, accent, 1.6 * calm);
            // the sun: warm at the top, the theme's colour below, as the synthwave sun is
            let upper = lerp(lerp(shine, Color32::WHITE, 0.35), Color32::from_rgb(255, 200, 120), 0.35);
            let lower = lerp(accent, Color32::from_rgb(255, 60, 160), 0.3);
            let mut disc = egui::epaint::Mesh::default();
            disc.colored_vertex(sun, a(lerp(upper, lower, 0.5), 0.95 * soft));
            for k in 0..=64 {
                let ang = k as f32 / 64.0 * std::f32::consts::TAU;
                let pt = sun + vec2(ang.cos(), ang.sin()) * rad;
                disc.colored_vertex(pt, a(lerp(upper, lower, (pt.y - (sun.y - rad)) / (2.0 * rad)), 0.95 * soft));
                if k > 0 { disc.add_triangle(0, k, k + 1); }
            }
            p.add(disc);
            // the bands cut out of its lower half, each as wide as the disc there
            let sky = lerp(top, bottom, horizon - 0.12);
            for k in 0..5 {
                let dy = rad * (0.12 + k as f32 * 0.18);
                let hgt = 2.0 + k as f32 * 1.6;
                let half = (rad * rad - dy * dy).max(0.0).sqrt();
                p.rect_filled(Rect::from_min_max(pos2(sun.x - half, sun.y + dy), pos2(sun.x + half, sun.y + dy + hgt)), 0.0, sky);
            }
            land(p, r, a(lerp(bottom, Color32::BLACK, if light { 0.1 } else { 0.5 }), soft), a(lerp(bottom, Color32::BLACK, if light { 0.2 } else { 0.7 }), soft), |_| horizon);
            let grid = a(accent, 0.45 * soft);
            for k in 0..9 {
                let f = (k as f32 / 8.0).powf(2.0);
                let y = horizon + f * (1.0 - horizon);
                p.line_segment([at(0.0, y), at(1.0, y)], Stroke::new(1.0, grid));
            }
            for k in -10..=10 {
                let x = 0.5 + k as f32 * 0.03;
                p.line_segment([at(x, horizon), at(0.5 + (x - 0.5) * 6.0, 1.0)], Stroke::new(1.0, grid));
            }
        }
        Kind::Petals => {
            super::theme::paint_glow(p, at(0.75, 0.3), size * 0.25, shine, calm);
            p.circle_filled(at(0.75, 0.3), r.height() * 0.1, a(lerp(shine, Color32::WHITE, 0.6), 0.45 * soft));
            land(p, r, layer(0.2), fade(layer(0.2)), |x| ridge(x, 0.7, 0.12, 50));
            land(p, r, layer(0.6), layer(0.7), |x| ridge(x, 0.86, 0.08, 51));
            // a blossoming tree on the near hill
            let foot = at(0.22, ridge(0.22, 0.86, 0.08, 51) + 0.01);
            let trunk = a(lerp(bottom, Color32::BLACK, if light { 0.45 } else { 0.75 }), soft);
            let hgt = r.height();
            let fork = foot + vec2(0.0, -hgt * 0.16);
            p.line_segment([foot, fork], Stroke::new(7.0, trunk));
            let mut tips = Vec::new();
            for (dx, dy) in [(-0.13, -0.1), (-0.05, -0.16), (0.06, -0.15), (0.14, -0.08)] {
                let tip = fork + vec2(dx * hgt, dy * hgt);
                p.line_segment([fork, tip], Stroke::new(3.5, trunk));
                tips.push(tip);
            }
            // the blossom: clusters at the branch tips, faint enough that they do not pile up into a cloud
            let bloom = lerp(accent, Color32::WHITE, 0.45);
            for i in 0..24 {
                let tip = tips[i as usize % tips.len()];
                let c = tip + vec2((h(i, 52) - 0.5) * hgt * 0.12, (h(i, 53) - 0.6) * hgt * 0.08);
                p.circle_filled(c, hgt * (0.02 + h(i, 54) * 0.02), a(bloom, 0.28 * soft));
            }
        }
        Kind::Clouds | Kind::Rain => {
            super::theme::paint_glow(p, at(0.3, 0.3), size * 0.3, shine, 1.2 * calm);
            for k in 0..4 {
                let depth = 0.15 + k as f32 * 0.25;
                land(p, r, layer(depth), fade(layer(depth)), |x| ridge(x, 0.55 + k as f32 * 0.12, 0.1, 60 + k));
            }
        }
        Kind::Bokeh | Kind::Calm => {
            // the soft glows these themes always had
            super::theme::paint_glow(p, r.lerp_inside(vec2(0.2, 0.25)), size * 0.55, shine, calm);
            super::theme::paint_glow(p, r.lerp_inside(vec2(0.85, 0.8)), size * 0.5, shine, calm * 0.8);
            super::theme::paint_glow(p, r.lerp_inside(vec2(0.8, 0.3)), size * 0.45, accent, calm * 0.45);
        }
    }
}
