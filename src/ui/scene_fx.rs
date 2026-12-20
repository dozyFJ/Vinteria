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
    Calm,
}

fn kind(id: &str, family: &str) -> Kind {
    match id {
        "ocean" | "lagoon" | "sunrise" | "blue" => Kind::Sea,
        "ember" | "volcano" | "inferno" | "hornet" | "royal" => Kind::Embers,
        "snow" | "glacier" | "alps" => Kind::Snow,
        "storm" => Kind::Rain,
        "fog" => Kind::Clouds,
        "sakura" | "rose" | "dawn" => Kind::Petals,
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
    matches!(kind(super::theme::palette_id(n), super::theme::palette_family(n)), Kind::Code | Kind::Neon | Kind::Snow | Kind::Rain)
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
    match kind(id, family) {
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
