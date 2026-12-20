//! Winteria design system, in the style of the AOS launcher.
//!
//! One look in two modes (AOS Night / AOS Day): cool graphite surfaces, a bright cyan accent,
//! big rounded pill controls, Segoe UI throughout. Everything in the UI reads its colours / radii from here, so a change in
//! this file restyles the whole program.
//!
//! Surface layers (back to front):  BG  <  SIDE  <  PANEL2 (cards, inputs)  <  PANEL3 (neutral controls)
//! Lines:                           border  <  MID (strong line)  <  LIGHT (faint text / icons)
//! Text:                            TEXT (primary)  >  DIM (secondary)
use egui::{Color32, Context, FontData, FontDefinitions, FontFamily, FontId, Rounding, Stroke, TextStyle};
use super::aos_themes::{AosTheme, AOS_THEMES, GROUPS};
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};

/// UI scale in percent (50..=150), applied as the egui zoom factor
static UI_SCALE: AtomicU8 = AtomicU8::new(100);

// ------------------------------------------------------------------ preferences (theme.txt next to the program)

static DARK_MODE: AtomicBool = AtomicBool::new(true);
static ACCENT: AtomicU8 = AtomicU8::new(0);
static AUTO: AtomicBool = AtomicBool::new(false);
/// 0 = the default AOS Night / AOS Day look, n = AOS_THEMES[n - 1]
static THEME: AtomicU8 = AtomicU8::new(0);
static LANDSCAPE_OCEAN: AtomicBool = AtomicBool::new(false);
/// the light look of the PC album workspace
static OCEAN_LIGHT: AtomicBool = AtomicBool::new(false);

/// Palettes of the album workspace, chosen apart for the dark and the light look.
pub const ALBUM_PALETTES: [&str; 5] = ["Океан", "Красная", "Оранжевая", "Мята", "Фиолет"];
/// The dark look's palette (0 = ocean) and the light look's (2 = orange by default).
static PAL_DARK: AtomicU8 = AtomicU8::new(0);
static PAL_LIGHT: AtomicU8 = AtomicU8::new(2);
/// The neutral grey pack: surfaces of pure grey, no tint of the accent. (name, accent dark, accent light, how light
/// the dark surfaces are: 1 = as the ocean's, less is darker). Kept after the AOS palettes so saved choices stay.
pub const NEUTRAL: [(&str, u32, u32, f32); 10] = [
    ("Графит", 0xD6DADF, 0x3A3F45, 1.0),
    ("Графит · Синий", 0x5AA9FF, 0x1F6FD1, 1.0),
    ("Графит · Оранж", 0xFF9A4D, 0xD9661F, 1.0),
    ("Графит · Мята", 0x3DDC97, 0x12946A, 1.0),
    ("Графит · Красный", 0xFF5C5C, 0xC8373A, 1.0),
    ("Графит · Жёлтый", 0xFFC83D, 0xA87A0A, 1.0),
    ("Уголь", 0xE8E8E8, 0x2E2E2E, 0.70),
    ("Уголь · Фиолет", 0xA597FF, 0x6D4AE0, 0.70),
    ("Уголь · Лайм", 0xB8F25A, 0x5E8E12, 0.70),
    ("Сталь", 0x4FD8F5, 0x0E8FB8, 1.22),
];
/// The first palette of the neutral grey pack.
pub fn neutral_first() -> u8 { (ALBUM_PALETTES.len() + AOS_THEMES.len()) as u8 }
fn neutral(pal: usize) -> Option<(&'static str, u32, u32, f32)> {
    pal.checked_sub(ALBUM_PALETTES.len() + AOS_THEMES.len()).and_then(|k| NEUTRAL.get(k)).copied()
}
/// The five own palettes, one per AOS theme (its accent colours), then the neutral grey pack.
pub fn palette_count() -> u8 { (ALBUM_PALETTES.len() + AOS_THEMES.len() + NEUTRAL.len()) as u8 }
/// The name of palette `n`.
pub fn palette_name(n: u8) -> &'static str {
    let n = n as usize;
    if let Some((name, ..)) = neutral(n) { return name; }
    ALBUM_PALETTES.get(n).copied().unwrap_or_else(|| AOS_THEMES.get(n - ALBUM_PALETTES.len()).map_or("", |t| t.name))
}
/// How light the surfaces of a neutral palette are (for its swatch), None for the coloured palettes.
pub fn neutral_tone(n: u8) -> Option<f32> { neutral(n as usize).map(|(.., tone)| tone) }
/// The colour that shows palette `n` in the settings (its primary accent in the look shown now).
pub fn palette_swatch(n: u8) -> Color32 {
    rgb(palette_accents(n as usize, ocean_light())[0])
}
/// The primary accent of palette `n` in the dark or the light look (for previews of either look).
pub fn palette_accent(n: u8, light: bool) -> Color32 { rgb(palette_accents(n as usize, light)[0]) }

/// The scene of palette `n` as AOS paints it: [top, bottom, glow] of the background, by day or by night.
/// AOS themes with a scene use theirs; the others are made from the accent (the greys from their tone).
pub fn palette_scene(n: u8, light: bool) -> [Color32; 3] {
    let pal = n as usize;
    if let Some((.., tone)) = neutral(pal) {
        let g = |v: f32| Color32::from_gray((v * if light { 1.0 } else { tone }).round().clamp(0.0, 255.0) as u8);
        return if light { [g(236.0), g(214.0), g(198.0)] } else { [g(34.0), g(18.0), g(52.0)] };
    }
    if pal == 0 {
        // the own Ocean is AOS Ocean
        let t = &AOS_THEMES[0];
        if let Some(sc) = t.scene { return if light { [rgb(sc[0]), rgb(sc[1]), rgb(sc[2])] } else { [rgb(sc[3]), rgb(sc[4]), rgb(sc[5])] }; }
    }
    if let Some(sc) = pal.checked_sub(ALBUM_PALETTES.len()).and_then(|k| AOS_THEMES.get(k)).and_then(|t| t.scene) {
        return if light { [rgb(sc[0]), rgb(sc[1]), rgb(sc[2])] } else { [rgb(sc[3]), rgb(sc[4]), rgb(sc[5])] };
    }
    let (h, s, _) = hsv(palette_accents(pal, false)[0]);
    if light {
        [from_hsv(h, s * 0.14, 0.99), from_hsv(h, s * 0.32, 0.93), from_hsv(h, s * 0.5, 0.96)]
    } else {
        [from_hsv(h, s * 0.75, 0.20), from_hsv(h, s * 0.8, 0.09), from_hsv(h, s * 0.85, 0.55)]
    }
}

/// The scene of the theme behind the Playlist (as the AOS wallpaper): on unless switched off in the settings.
static SCENE_FLAG: AtomicU8 = AtomicU8::new(0); // 0 not read yet, 1 on, 2 off (read once, not every frame)
pub fn playlist_scene_on() -> bool {
    if SCENE_FLAG.load(Ordering::Relaxed) == 0 {
        SCENE_FLAG.store(if std::path::Path::new("playlist_scene_off.txt").exists() { 2 } else { 1 }, Ordering::Relaxed);
    }
    SCENE_FLAG.load(Ordering::Relaxed) == 1
}
pub fn set_playlist_scene(on: bool) {
    SCENE_FLAG.store(if on { 1 } else { 2 }, Ordering::Relaxed);
    if on { let _ = std::fs::remove_file("playlist_scene_off.txt"); } else { let _ = std::fs::write("playlist_scene_off.txt", "off"); }
}

/// A rectangle filled with a vertical gradient (egui has no gradient fill: a mesh with coloured corners).
pub fn paint_gradient(p: &egui::Painter, r: egui::Rect, top: Color32, bottom: Color32) {
    let mut mesh = egui::epaint::Mesh::default();
    mesh.colored_vertex(r.left_top(), top);
    mesh.colored_vertex(r.right_top(), top);
    mesh.colored_vertex(r.right_bottom(), bottom);
    mesh.colored_vertex(r.left_bottom(), bottom);
    mesh.add_triangle(0, 1, 2);
    mesh.add_triangle(0, 2, 3);
    p.add(egui::Shape::mesh(mesh));
}

/// A soft round glow: rings of a faint colour, denser towards the middle.
pub fn paint_glow(p: &egui::Painter, centre: egui::Pos2, radius: f32, color: Color32, strength: f32) {
    // one mesh with the colour fading out from the middle (it looks like 28 stacked faint circles did, at a fraction of
    // the drawing: those covered the whole Playlist 28 times over, every frame)
    const STEPS: f32 = 28.0;
    let per = (strength * 0.04).clamp(0.0, 1.0);
    let at = |f: f32| color.gamma_multiply(1.0 - (1.0 - per).powf(STEPS * (1.0 - f)));
    const RINGS: usize = 10;
    const SEGS: usize = 64;
    let mut mesh = egui::epaint::Mesh::default();
    mesh.colored_vertex(centre, at(0.0));
    for ring in 1..=RINGS {
        let f = ring as f32 / RINGS as f32;
        let colour = at(f);
        for s in 0..SEGS {
            let angle = s as f32 / SEGS as f32 * std::f32::consts::TAU;
            mesh.colored_vertex(centre + egui::vec2(angle.cos(), angle.sin()) * radius * f, colour);
        }
    }
    let idx = |ring: usize, s: usize| if ring == 0 { 0 } else { (1 + (ring - 1) * SEGS + s % SEGS) as u32 };
    for s in 0..SEGS {
        mesh.add_triangle(0, idx(1, s), idx(1, s + 1));
        for ring in 1..RINGS {
            mesh.add_triangle(idx(ring, s), idx(ring + 1, s), idx(ring + 1, s + 1));
            mesh.add_triangle(idx(ring, s), idx(ring + 1, s + 1), idx(ring, s + 1));
        }
    }
    p.add(egui::Shape::mesh(mesh));
}

/// The scene of palette `n` as AOS paints a theme: its gradient, two soft glows and the accent's glow up right.
/// `calm` (0..1) lowers the glows, so a busy view on top stays readable.
pub fn paint_scene(p: &egui::Painter, r: egui::Rect, n: u8, light: bool, calm: f32) {
    let [top, bottom, shine] = palette_scene(n, light);
    let accent = palette_accent(n, light);
    paint_gradient(p, r, top, bottom);
    let size = r.width().max(r.height());
    paint_glow(p, r.lerp_inside(egui::vec2(0.2, 0.25)), size * 0.55, shine, calm);
    paint_glow(p, r.lerp_inside(egui::vec2(0.85, 0.8)), size * 0.5, shine, calm * 0.8);
    paint_glow(p, r.lerp_inside(egui::vec2(0.8, 0.3)), size * 0.45, accent, calm * 0.45);
}

/// The family of palette `n`, as AOS sorts its themes: classic, nature, calm, dreamy, cyber, energy, minimal;
/// "own" for Winteria's five, "grey" for the neutral pack.
pub fn palette_family(n: u8) -> &'static str {
    let pal = n as usize;
    if pal < ALBUM_PALETTES.len() { return "own"; }
    if neutral(pal).is_some() { return "grey"; }
    let id = AOS_THEMES.get(pal - ALBUM_PALETTES.len()).map_or("", |t| t.id);
    match id {
        _ if id.starts_with("flat_") || id == "graphite" => "minimal",
        _ if id.starts_with("bokeh_") || ["aurora", "twilight", "dawn", "sunrise", "rose"].contains(&id) => "dreamy",
        "neon" | "synth" | "matrix" | "circuit" | "space" | "x_blocks" => "cyber",
        "ember" | "volcano" | "inferno" | "hornet" | "royal" => "energy",
        "forest" | "forestowl" | "forest_peaks" | "jungle" | "meadow" | "sakura" | "alps" | "desert" => "nature",
        "fog" | "storm" | "snow" | "glacier" | "lagoon" => "calm",
        _ => "classic",
    }
}

/// The id of an AOS palette ("ocean", "neon"…), empty for the own and the grey ones.
pub fn palette_id(n: u8) -> &'static str {
    (n as usize).checked_sub(ALBUM_PALETTES.len()).and_then(|k| AOS_THEMES.get(k)).map_or("", |t| t.id)
}

fn hsv(colour: u32) -> (f32, f32, f32) {
    let part = |shift: u32| ((colour >> shift) & 0xFF) as f32 / 255.0;
    let (r, g, b) = (part(16), part(8), part(0));
    let (max, min) = (r.max(g).max(b), r.min(g).min(b));
    let d = max - min;
    if d < 1e-4 { return (0.0, 0.0, max); }
    let h = if max == r { ((g - b) / d).rem_euclid(6.0) } else if max == g { (b - r) / d + 2.0 } else { (r - g) / d + 4.0 } * 60.0;
    (h, d / max, max)
}
fn luma(c: u32) -> f32 { (((c >> 16) & 0xFF) as f32 * 0.299 + ((c >> 8) & 0xFF) as f32 * 0.587 + (c & 0xFF) as f32 * 0.114) }
fn mix(a: u32, b: u32, t: f32) -> u32 {
    let ch = |s: u32| (((a >> s) & 0xFF) as f32 * (1.0 - t) + ((b >> s) & 0xFF) as f32 * t).round() as u32;
    (ch(16) << 16) | (ch(8) << 8) | ch(0)
}
/// [primary, secondary, highlight] of palette `pal` in the light or the dark look.
fn palette_accents(pal: usize, light: bool) -> [u32; 3] {
    // the own ones; the light colours are deep enough to read on grey
    const DARK: [[u32; 3]; 5] = [
        [0x4FD8F5, 0x3DDC97, 0xFFB020],
        [0xFF5C5C, 0xFF8A7A, 0xFFB020],
        [0xFF9A4D, 0xFFC27A, 0x4FD8F5],
        [0x3DDC97, 0x4FD8F5, 0xFFB020],
        [0x9A8CFF, 0xC3B8FF, 0xFFB020],
    ];
    const LIGHT: [[u32; 3]; 5] = [
        [0x0E8FB8, 0x1FA97A, 0xD9661F],
        [0xC8373A, 0xE0605A, 0xA8480F],
        [0xD9661F, 0xE8894A, 0xA8480F],
        [0x12946A, 0x0E8FB8, 0xD9661F],
        [0x6D4AE0, 0x8C74F0, 0xD9661F],
    ];
    if pal < DARK.len() { return if light { LIGHT[pal] } else { DARK[pal] }; }
    let mut base = if let Some((_, dark, bright, _)) = neutral(pal) {
        if light { bright } else { dark }
    } else {
        let Some(t) = AOS_THEMES.get(pal - DARK.len()) else { return if light { LIGHT[2] } else { DARK[0] } };
        if light { t.accent_light } else { t.accent_dark }
    };
    // readable on the grounds of the look: a light accent on the grey light look is pulled darker, a dark one on
    // the dark look lighter (grey or yellow themes would vanish otherwise)
    if light {
        while luma(base) > 135.0 { base = mix(base, 0x000000, 0.12); }
    } else {
        while luma(base) < 120.0 { base = mix(base, 0xFFFFFF, 0.12); }
    }
    let second = if light { mix(base, 0x000000, 0.15) } else { mix(base, 0xFFFFFF, 0.30) };
    // the playhead stands apart from the accent: blue next to warm accents, amber next to cool ones
    let (h, s, _) = hsv(base);
    let warm = s > 0.15 && (h < 70.0 || h > 300.0);
    let third = match (warm, light) {
        (true, false) => 0x4FD8F5,
        (true, true) => 0x0E8FB8,
        (false, false) => 0xFFB020,
        (false, true) => 0xD9661F,
    };
    [base, second, third]
}
/// The palette the album workspace shows: one theme for both looks, as in AOS (the day look is the same theme, lighter).
pub fn album_palette() -> u8 {
    PAL_DARK.load(Ordering::Relaxed)
}
/// Choose the theme (for the night and the day look alike).
pub fn set_album_palette(n: u8) {
    let n = n.min(palette_count() - 1);
    PAL_DARK.store(n, Ordering::Relaxed);
    PAL_LIGHT.store(n, Ordering::Relaxed);
    save_prefs();
}
/// Turn the hue of a dark ocean colour to the dark palette's; greys stay grey.
fn redden(colour: u32) -> u32 {
    // hue turn from the ocean blue, and how much colour dark surfaces keep (a red or orange surface looks much
    // stronger than a blue one)
    const TURN: [(f32, f32); 5] = [(0.0, 1.0), (152.0, 0.42), (174.0, 0.40), (309.0, 0.75), (44.0, 0.70)];
    let pal = if landscape_ocean() { PAL_DARK.load(Ordering::Relaxed) as usize } else { 0 };
    if pal == 0 { return colour; }
    // the neutral pack: every surface pure grey of the same brightness, darker or lighter by the palette's tone
    if let Some((.., tone)) = neutral(pal) {
        let part = |shift: u32| ((colour >> shift) & 0xFF) as f32 / 255.0;
        let (r, g, b) = (part(16), part(8), part(0));
        let max = r.max(g).max(b);
        let d = max - r.min(g).min(b);
        // strong colours (meters, marks) stay as they are, the dark surfaces lose their blue
        if max >= 0.75 && d / max.max(1e-4) > 0.3 { return colour; }
        let grey = 0.299 * r + 0.587 * g + 0.114 * b;
        let v = (if max < 0.75 { (grey * 0.55 + max * 0.45) * tone } else { grey }).clamp(0.0, 1.0);
        let c = (v * 255.0).round() as u32;
        return (c << 16) | (c << 8) | c;
    }
    let (turn, keep) = match TURN.get(pal) {
        Some(&t) => t,
        None => {
            // another theme's palette: the surfaces turn to the hue of its accent (211 is the ocean's own blue);
            // a grey accent makes neutral grey surfaces
            let (h, s, _) = hsv(palette_accents(pal, false)[0]);
            let warm = h < 70.0 || h > 300.0;
            (h - 211.0, if s < 0.15 { 0.0 } else if warm { 0.42 } else { 0.70 })
        }
    };
    let part = |shift: u32| ((colour >> shift) & 0xFF) as f32 / 255.0;
    let (r, g, b) = (part(16), part(8), part(0));
    let (max, min) = (r.max(g).max(b), r.min(g).min(b));
    let d = max - min;
    if d < 1e-4 { return colour; }
    let mut h = if max == r { ((g - b) / d).rem_euclid(6.0) } else if max == g { (b - r) / d + 2.0 } else { (r - g) / d + 4.0 } * 60.0;
    h = (h + turn).rem_euclid(360.0);
    let (v, sat) = (max, d / max * if max < 0.75 { keep } else { 1.0 });
    let f = |n: f32| { let k = (n + h / 60.0).rem_euclid(6.0); (v - v * sat * k.min(4.0 - k).clamp(0.0, 1.0)) };
    let to = |x: f32| (x * 255.0).round() as u32;
    (to(f(5.0)) << 16) | (to(f(3.0)) << 8) | to(f(1.0))
}
pub fn ocean_light() -> bool { landscape_ocean() && OCEAN_LIGHT.load(Ordering::Relaxed) }

// ---- day and night as in AOS: Auto follows the system (Windows' light or dark apps), or the look is set by hand;
// the change cross-fades instead of flashing ("theme_fade" of AOS)
static DAY_AUTO: AtomicBool = AtomicBool::new(false);
static DAY_AUTO_READ: std::sync::Once = std::sync::Once::new();
static FADE: std::sync::Mutex<Option<(std::time::Instant, Color32)>> = std::sync::Mutex::new(None);
const FADE_SECONDS: f32 = 0.45;

/// The look follows Windows (file theme_day_auto.txt next to the program).
pub fn day_auto() -> bool {
    DAY_AUTO_READ.call_once(|| DAY_AUTO.store(std::path::Path::new("theme_day_auto.txt").exists(), Ordering::Relaxed));
    DAY_AUTO.load(Ordering::Relaxed)
}
pub fn set_day_auto(on: bool) {
    day_auto();
    DAY_AUTO.store(on, Ordering::Relaxed);
    if on { let _ = std::fs::write("theme_day_auto.txt", "auto"); } else { let _ = std::fs::remove_file("theme_day_auto.txt"); }
}
/// Windows' choice for apps: Some(true) light, Some(false) dark.
#[cfg(windows)]
pub fn windows_light() -> Option<bool> {
    #[link(name = "advapi32")]
    extern "system" {
        fn RegGetValueW(key: isize, sub: *const u16, value: *const u16, flags: u32, ty: *mut u32, data: *mut std::ffi::c_void, len: *mut u32) -> i32;
    }
    const HKCU: isize = 0x8000_0001u32 as i32 as isize;
    const RRF_RT_REG_DWORD: u32 = 0x10;
    let wide = |t: &str| t.encode_utf16().chain(std::iter::once(0)).collect::<Vec<u16>>();
    let (sub, val) = (wide("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize"), wide("AppsUseLightTheme"));
    let (mut data, mut len) = (0u32, 4u32);
    let r = unsafe { RegGetValueW(HKCU, sub.as_ptr(), val.as_ptr(), RRF_RT_REG_DWORD, std::ptr::null_mut(), &mut data as *mut u32 as *mut std::ffi::c_void, &mut len) };
    (r == 0).then_some(data != 0)
}
#[cfg(not(windows))]
pub fn windows_light() -> Option<bool> { None }

/// Switch day or night with the cross-fade.
pub fn switch_day(ctx: &Context, light: bool) {
    if light == OCEAN_LIGHT.load(Ordering::Relaxed) { return; }
    if let Ok(mut f) = FADE.lock() { *f = Some((std::time::Instant::now(), BG())); }
    set_ocean_light(light);
    apply_visuals(ctx);
    ctx.request_repaint();
}
/// Every frame: in Auto the look follows Windows (looked up every 2 s); the fade of a change is drawn over everything.
pub fn day_frame(ctx: &Context) {
    if day_auto() {
        let id = egui::Id::new("day_auto_checked");
        // the time is read first: `ctx.input` inside `ctx.data` locks the context twice and hangs the program
        let now = ctx.input(|i| i.time);
        let due = ctx.data(|d| d.get_temp::<f64>(id)).map_or(true, |t| now - t > 2.0);
        if due {
            ctx.data_mut(|d| d.insert_temp(id, now));
            if let Some(light) = windows_light() { switch_day(ctx, light); }
        }
        ctx.request_repaint_after(std::time::Duration::from_secs(2));
    }
    let fade = FADE.lock().ok().and_then(|f| *f);
    if let Some((at, colour)) = fade {
        let t = at.elapsed().as_secs_f32() / FADE_SECONDS;
        if t >= 1.0 {
            if let Ok(mut f) = FADE.lock() { *f = None; }
        } else {
            let k = 1.0 - t * t * (3.0 - 2.0 * t);
            let layer = egui::LayerId::new(egui::Order::Tooltip, egui::Id::new("day_fade"));
            ctx.layer_painter(layer).rect_filled(ctx.screen_rect(), 0.0, colour.gamma_multiply(k));
            ctx.request_repaint();
        }
    }
}
pub fn set_ocean_light(on: bool) {
    OCEAN_LIGHT.store(on, Ordering::Relaxed);
    save_prefs();
}
/// A colour of the album workspace: (dark, light). Dark is the ocean (or its red turn); light is neutral grey with
/// orange accents, whatever palette the dark look has.
fn ocean(dark: u32, light: u32) -> Color32 { if ocean_light() { day_tint(greyed(light)) } else { rgb(redden(dark)) } }
/// The day look is the same theme as the night one, lighter: its greys take a little of the theme's colour (the pale
/// day scene), surfaces more than inks, so text stays neutral and readable.
fn day_tint(grey: u32) -> Color32 {
    let g = rgb(grey);
    let luma = 0.299 * g.r() as f32 + 0.587 * g.g() as f32 + 0.114 * g.b() as f32;
    if luma < 130.0 { return g; }
    let pal = PAL_DARK.load(Ordering::Relaxed);
    if neutral(pal as usize).is_some() { return g; }
    let [top, bottom, _] = palette_scene(pal, true);
    let hue = lerp_rgb(top, bottom, 0.6);
    // keep the brightness of the grey, take the colour of the scene
    let hl = 0.299 * hue.r() as f32 + 0.587 * hue.g() as f32 + 0.114 * hue.b() as f32;
    let scale = if hl > 1.0 { luma / hl } else { 1.0 };
    let shade = |c: u8| (c as f32 * scale).clamp(0.0, 255.0) as u8;
    let toned = Color32::from_rgb(shade(hue.r()), shade(hue.g()), shade(hue.b()));
    lerp_rgb(g, toned, 0.32)
}
/// The light look is grey, not white: a nearly white window glares. Pale surfaces and edges are turned down and
/// lose almost all their blue (a neutral grey); inks and strong colours stay as they are.
pub fn greyed(colour: u32) -> u32 {
    let part = |shift: u32| ((colour >> shift) & 0xFF) as f32;
    let (r, g, b) = (part(16), part(8), part(0));
    let luma = 0.299 * r + 0.587 * g + 0.114 * b;
    if luma < 130.0 {
        // dark inks: neutral too, so no blue text on the warm grey
        let ink = |c: f32| ((c * 0.35 + luma * 0.65).round() as u32).min(255);
        return (ink(r) << 16) | (ink(g) << 8) | ink(b);
    }
    // as AOS's day look: the work area a soft light grey (#E8), panels nearly white, raised parts and edges a step
    // darker each, so the layers stay apart. Mid tones (edges, quiet marks) go down to a calm grey.
    let grey = if luma < 185.0 {
        128.0 + (luma - 130.0) / 55.0 * (0xC6 as f32 - 128.0)
    } else {
        0xC6 as f32 + (luma - 185.0).min(65.0) / 65.0 * (0xFA as f32 - 0xC6 as f32)
    };
    // a breath of AOS's cool green-grey (#F1F3F2), no blue
    let g = grey.round().clamp(0.0, 255.0) as u32;
    let (r, b) = (g.saturating_sub(2), g.saturating_sub(1));
    (r << 16) | (g << 8) | b
}
/// Window title bar of the album workspace: fill, text, edge.
pub fn title_bar() -> (u32, u32, u32) {
    if ocean_light() {
        return (greyed(0xF4F7FA), greyed(0x070E13), greyed(0xB4C4D1));
    }
    (redden(0x1F364A), redden(0xF0F7FB), redden(0x3E6480))
}
/// Text and marks on the accent colour: dark on a bright accent, white on a deep one (as AOS's onAccent).
pub fn ON_ACCENT() -> Color32 {
    if !ocean_light() { return INSET(); }
    let a = palette_accent(album_palette(), true);
    let luma = 0.299 * a.r() as f32 + 0.587 * a.g() as f32 + 0.114 * a.b() as f32;
    if luma > 158.0 { rgb(0x14181B) } else { Color32::WHITE }
}
/// Dark ink for bright fills (clip headers, amber and red buttons) in both looks.
pub fn DARK_INK() -> Color32 { rgb(0x08131D) }
/// Warning and success text, readable on the light look too.
pub fn WARN() -> Color32 { if ocean_light() { rgb(0x4A2A00) } else { AMBER } }
pub fn GOOD() -> Color32 { if ocean_light() { rgb(0x00361F) } else { GREEN } }
/// Glow of hovered and selected clips.
pub fn GLOW() -> Color32 { if ocean_light() { TEAL() } else { Color32::WHITE } }

pub fn landscape_ocean() -> bool { LANDSCAPE_OCEAN.load(Ordering::Relaxed) }
pub fn set_landscape_ocean(on: bool) {
    LANDSCAPE_OCEAN.store(on, Ordering::Relaxed);
    set_mobile_accent(None);
}

pub const ACCENTS: [&str; 6] = ["Cyan", "Mint", "Violet", "Blue", "Pink", "Orange"];

pub fn is_dark() -> bool {
    if landscape_ocean() { return !OCEAN_LIGHT.load(Ordering::Relaxed); }
    DARK_MODE.load(Ordering::Relaxed)
}
pub fn set_dark(on: bool) {
    DARK_MODE.store(on, Ordering::Relaxed);
}
pub fn accent() -> u8 {
    ACCENT.load(Ordering::Relaxed)
}
pub fn set_accent(a: u8) {
    ACCENT.store(a.min(ACCENTS.len() as u8 - 1), Ordering::Relaxed);
    THEME.store(0, Ordering::Relaxed);
    save_prefs();
}
pub fn theme_index() -> u8 {
    THEME.load(Ordering::Relaxed)
}
/// 0 = classic, n = the n-th AOS theme
pub fn set_theme(n: u8) {
    THEME.store(n.min(AOS_THEMES.len() as u8), Ordering::Relaxed);
    save_prefs();
}
fn aos() -> Option<&'static AosTheme> {
    if landscape_ocean() { return AOS_THEMES.iter().find(|t| t.id == "ocean"); }
    AOS_THEMES.get((theme_index() as usize).wrapping_sub(1))
}
/// follow the time of day: dark from 19:00 to 07:00
pub fn auto() -> bool {
    AUTO.load(Ordering::Relaxed)
}
pub fn set_auto(on: bool) {
    AUTO.store(on, Ordering::Relaxed);
    save_prefs();
}

pub const SCALE_MIN: u8 = 50;
pub const SCALE_MAX: u8 = 150;

pub fn ui_scale() -> u8 {
    UI_SCALE.load(Ordering::Relaxed)
}
pub fn set_ui_scale(pct: u8) {
    UI_SCALE.store(pct.clamp(SCALE_MIN, SCALE_MAX), Ordering::Relaxed);
    save_prefs();
}
/// Push the stored scale to egui (call after `set_ui_scale` and at start-up).
pub fn apply_scale(ctx: &Context) {
    let z = ui_scale() as f32 / 100.0;
    if (ctx.zoom_factor() - z).abs() > 1e-3 {
        ctx.set_zoom_factor(z);
    }
}

pub fn theme_name() -> &'static str {
    if let Some(t) = aos() { return t.name; }
    if is_dark() { "AOS Night" } else { "AOS Day" }
}

pub fn save_prefs() {
    let _ = std::fs::write("theme.txt", format!("v3,{},{},{},{},{},{},{},{}", DARK_MODE.load(Ordering::Relaxed) as u8, accent(), auto() as u8, ui_scale(), theme_index(), OCEAN_LIGHT.load(Ordering::Relaxed) as u8, PAL_DARK.load(Ordering::Relaxed), PAL_LIGHT.load(Ordering::Relaxed)));
}

pub fn load_prefs() {
    if let Ok(s) = std::fs::read_to_string("theme.txt") {
        let mut it = s.trim().split(',');
        // only the current format is read; files of the retired themes are ignored (defaults apply)
        let ver = it.next();
        if ver == Some("v2") || ver == Some("v3") {
            let v: Vec<u8> = it.filter_map(|x| x.parse().ok()).collect();
            if ver == Some("v3") && v.len() >= 4 {
                UI_SCALE.store(v[3].clamp(SCALE_MIN, SCALE_MAX), Ordering::Relaxed);
            }
            if ver == Some("v3") && v.len() >= 5 && (v[4] as usize) <= AOS_THEMES.len() {
                THEME.store(v[4], Ordering::Relaxed);
            }
            if ver == Some("v3") && v.len() >= 6 { OCEAN_LIGHT.store(v[5] == 1, Ordering::Relaxed); }
            // the dark palette (the old file's 1 = red stays red), then the light one
            if ver == Some("v3") && v.len() >= 7 { PAL_DARK.store(v[6].min(palette_count() - 1), Ordering::Relaxed); }
            // one theme for both looks now: the day one follows the night one
            PAL_LIGHT.store(PAL_DARK.load(Ordering::Relaxed), Ordering::Relaxed);
            if v.len() >= 3 {
                DARK_MODE.store(v[0] == 1, Ordering::Relaxed);
                ACCENT.store(v[1].min(ACCENTS.len() as u8 - 1), Ordering::Relaxed);
                AUTO.store(v[2] == 1, Ordering::Relaxed);
            }
        }
    }
    if auto() {
        DARK_MODE.store(night_now(), Ordering::Relaxed);
    }
}

/// Seconds passed since the local midnight; off Windows the UTC one.
pub fn since_midnight() -> u64 {
    #[cfg(windows)]
    {
        #[repr(C)]
        struct St {
            y: u16,
            mo: u16,
            dow: u16,
            d: u16,
            h: u16,
            mi: u16,
            s: u16,
            ms: u16,
        }
        extern "system" {
            fn GetLocalTime(t: *mut St);
        }
        let mut st = St { y: 0, mo: 0, dow: 0, d: 0, h: 12, mi: 0, s: 0, ms: 0 };
        unsafe { GetLocalTime(&mut st) };
        return u64::from(st.h % 24) * 3600 + u64::from(st.mi) * 60 + u64::from(st.s);
    }
    #[allow(unreachable_code)]
    web_time::SystemTime::now().duration_since(web_time::UNIX_EPOCH).map_or(0, |passed| passed.as_secs() % 86_400)
}

/// Local hour of the day (0..23).
pub fn local_hour() -> u32 {
    #[cfg(windows)]
    return (since_midnight() / 3600) as u32;
    #[allow(unreachable_code)]
    12
}

/// true between 19:00 and 07:00
pub fn night_now() -> bool {
    let h = local_hour();
    h >= 19 || h < 7
}

// ------------------------------------------------------------------ geometry tokens

/// radius of buttons, inputs, rows and other controls
pub static FLAT: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
fn flat() -> bool { FLAT.load(std::sync::atomic::Ordering::Relaxed) }
pub fn corner() -> f32 {
    if flat() { 0.0 } else { 14.0 }
}
/// radius of cards, panels inside panels
pub fn card() -> f32 {
    if flat() { 0.0 } else { 22.0 }
}
/// radius of notes, clips and step cells
pub fn small() -> f32 {
    0.0
}
/// panel / card outline width
pub fn border_w() -> f32 {
    1.0
}

// ------------------------------------------------------------------ colour tokens

pub fn from_hsv(h: f32, s: f32, v: f32) -> Color32 {
    let c = v * s;
    let x = c * (1.0 - ((h / 60.0) % 2.0 - 1.0).abs());
    let (r, g, b) = match (h / 60.0) as u32 { 0 => (c, x, 0.0), 1 => (x, c, 0.0), 2 => (0.0, c, x), 3 => (0.0, x, c), 4 => (x, 0.0, c), _ => (c, 0.0, x) };
    let m = v - c;
    let ch = |t: f32| ((t + m) * 255.0).round().clamp(0.0, 255.0) as u8;
    Color32::from_rgb(ch(r), ch(g), ch(b))
}
fn rgb(c: u32) -> Color32 {
    Color32::from_rgb((c >> 16) as u8, (c >> 8) as u8, c as u8)
}
fn pk(light: u32, dark: u32) -> Color32 {
    rgb(if is_dark() { dark } else { light })
}

fn mobile_day() -> bool {
    cfg!(target_os = "android") && !is_dark()
}

fn surface(mobile: u32, light: u32, dark: u32) -> Color32 {
    if mobile_day() { rgb(mobile) } else { pk(light, dark) }
}

/// Base surface colour of the chosen AOS theme in the current mode (night scene when dark, day scene when light).
fn aos_base() -> Option<Color32> {
    let t = aos()?;
    Some(match (t.scene, is_dark()) {
        (Some(c), true) => lerp_rgb(rgb(c[3]), rgb(c[4]), 0.35),
        (Some(c), false) => lerp_rgb(lerp_rgb(rgb(c[0]), rgb(c[1]), 0.5), Color32::WHITE, 0.6),
        (None, true) => lerp_rgb(rgb(t.accent_dark), Color32::BLACK, 0.86),
        (None, false) => lerp_rgb(rgb(t.accent_light), Color32::WHITE, 0.88),
    })
}
/// A token of the AOS theme: the base mixed towards white (t > 0) or black (t < 0), one amount per mode.
fn aos_tok(dark_t: f32, light_t: f32) -> Option<Color32> {
    if mobile_day() { return None; }
    let b = aos_base()?;
    let t = if is_dark() { dark_t } else { light_t };
    Some(if t >= 0.0 { lerp_rgb(b, Color32::WHITE, t) } else { lerp_rgb(b, Color32::BLACK, -t) })
}

/// work area behind everything
pub fn BG() -> Color32 { if landscape_ocean() { return ocean(0x0B1520, 0xDCE5EC); } aos_tok(-0.50, -0.05).unwrap_or_else(|| surface(0xB8C2C7, 0xE9EEF2, 0x14181C)) }
/// side panels, header, bars
pub fn SIDE() -> Color32 { if landscape_ocean() { return ocean(0x111F2C, 0xF4F7FA); } aos_tok(-0.30, 0.30).unwrap_or_else(|| surface(0xC2CBCE, 0xF4F7FA, 0x1B2025)) }
pub fn PANEL() -> Color32 { SIDE() }
/// cards, inputs, raised surfaces
pub fn PANEL2() -> Color32 { if landscape_ocean() { return ocean(0x192D3E, 0xE4ECF3); } aos_tok(0.07, 0.65).unwrap_or_else(|| surface(0xCBD2D4, 0xFFFFFF, 0x222830)) }
/// neutral controls (buttons, tracks of sliders)
pub fn PANEL3() -> Color32 { if landscape_ocean() { return ocean(0x25445A, 0xBFE0F2); } aos_tok(0.15, -0.07).unwrap_or_else(|| surface(0xB7C3C9, 0xDDE4EA, 0x2B323A)) }
/// the standard thin outline
pub fn border() -> Color32 { if landscape_ocean() { return ocean(0x33526A, 0xB4C4D1); } aos_tok(0.24, -0.17).unwrap_or_else(|| surface(0x74858D, 0xC5CED7, 0x343C45)) }
/// stronger line (disabled, off-state, grid beats)
pub fn MID() -> Color32 { if landscape_ocean() { return ocean(0x52768D, 0x7C909F); } aos_tok(0.40, -0.40).unwrap_or_else(|| pk(0x8B97A3, 0x56606B)) }
/// faint text, icons, hairlines on top of surfaces
pub fn LIGHT() -> Color32 { if landscape_ocean() { return ocean(0x8EABBD, 0x25343E); } aos_tok(0.55, -0.50).unwrap_or_else(|| pk(0x6B7783, 0x7E8995)) }
pub fn TEXT() -> Color32 { if landscape_ocean() { return ocean(0xF0F7FB, 0x070E13); } aos_tok(0.92, -0.88).unwrap_or_else(|| pk(0x11181E, 0xEEF3F6)) }
pub fn DIM() -> Color32 { if landscape_ocean() { return ocean(0xB6C9D5, 0x5F6368); } aos_tok(0.68, -0.62).unwrap_or_else(|| pk(0x4A5560, 0xA3AEB8)) }
/// "ink": outlines and marks that must contrast with the surfaces
pub fn DARK() -> Color32 { aos_tok(0.92, -0.80).unwrap_or_else(|| pk(0x11181E, 0xEEF3F6)) }
/// dark display used for meters and scopes (both modes)
pub fn INSET() -> Color32 { if landscape_ocean() { return ocean(0x08131D, 0xCBD7E1); } aos_tok(-0.70, -0.78).unwrap_or_else(|| pk(0x1B2127, 0x0C0F12)) }

/// accent colours: (light, dark) per accent set -> [primary, secondary, highlight / playhead]
/// The phone UI's accent (0 = none): shared widgets (knobs, sliders) inside mobile sheets follow the mobile theme
/// instead of the desktop accent. Set every frame by the mobile UI, cleared by the desktop one.
static MOBILE_ACCENT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

pub fn set_mobile_accent(color: Option<Color32>) {
    let v = color.map_or(0, |c| 0xFF00_0000 | (u32::from(c.r()) << 16) | (u32::from(c.g()) << 8) | u32::from(c.b()));
    MOBILE_ACCENT.store(v, Ordering::Relaxed);
}

fn acc(slot: usize) -> Color32 {
    let mobile = MOBILE_ACCENT.load(Ordering::Relaxed);
    if mobile != 0 {
        let base = Color32::from_rgb((mobile >> 16) as u8, (mobile >> 8) as u8, mobile as u8);
        return match slot {
            0 => base,
            1 => lerp_rgb(base, Color32::WHITE, 0.30),
            _ => lerp_rgb(base, Color32::WHITE, 0.55),
        };
    }
    const SETS: [[(u32, u32); 3]; 6] = [
        [(0x0E9FC4, 0x4FD8F5), (0x1FA97A, 0x3DDC97), (0xE59A00, 0xFFB020)],
        [(0x1FA97A, 0x3DDC97), (0x0E9FC4, 0x4FD8F5), (0xE59A00, 0xFFB020)],
        [(0x6D4AE0, 0x9A8CFF), (0x0E9FC4, 0x4FD8F5), (0xE59A00, 0xFFB020)],
        [(0x2563EB, 0x5B93FF), (0x0E9FC4, 0x4FD8F5), (0xE59A00, 0xFFB020)],
        [(0xD6336C, 0xFF6FA0), (0x0E9FC4, 0x4FD8F5), (0xE59A00, 0xFFB020)],
        [(0xE0702A, 0xFF9A5C), (0x0E9FC4, 0x4FD8F5), (0x1FA97A, 0x3DDC97)],
    ];
    // the album workspace: ocean accents in the dark look, orange ones in the light look
    if landscape_ocean() {
        // [primary, secondary, highlight] per palette; the light ones are deep enough to read on grey
        return rgb(palette_accents(album_palette() as usize, ocean_light())[slot.min(2)]);
    }
    if let Some(t) = aos() {
        let base = rgb(if is_dark() { t.accent_dark } else { t.accent_light });
        return match (slot, is_dark()) {
            (0, _) => base,
            (1, true) => lerp_rgb(base, Color32::WHITE, 0.30),
            (1, false) => lerp_rgb(base, Color32::BLACK, 0.15),
            (_, true) => lerp_rgb(base, Color32::WHITE, 0.55),
            (_, false) => lerp_rgb(base, Color32::BLACK, 0.30),
        };
    }
    let (l, d) = SETS[accent() as usize % SETS.len()][slot];
    rgb(if is_dark() { d } else { l })
}
/// primary accent
pub fn TEAL() -> Color32 { acc(0) }
/// secondary accent
pub fn TEAL_HI() -> Color32 { acc(1) }
pub fn GOLD() -> Color32 { TEAL() }
pub fn PURPLE() -> Color32 { TEAL_HI() }
/// highlight accent (playhead, active markers)
pub fn CYAN() -> Color32 { acc(2) }

/// piano-roll surfaces
pub fn ROLL_WHITE() -> Color32 { if landscape_ocean() { return ocean(0x12283A, 0xEDF3F8); } aos_tok(-0.12, 0.45).unwrap_or_else(|| surface(0xC3CDD1, 0xF1F5F8, 0x191E23)) }
pub fn ROLL_BLACK() -> Color32 { if landscape_ocean() { return ocean(0x0E2130, 0xDFE8EF); } aos_tok(-0.40, 0.25).unwrap_or_else(|| surface(0xB2BFC5, 0xE3E9EE, 0x12161A)) }
pub fn ROLL_LINE() -> Color32 { if landscape_ocean() { return ocean(0x2A465A, 0xBCCBD7); } aos_tok(0.10, -0.12).unwrap_or_else(|| pk(0xCBD4DC, 0x2A3139)) }
pub fn KEY_WHITE() -> Color32 { surface(0xD2D8D8, 0xF4F7FA, 0xDDE4EA) }
pub fn KEY_BLACK() -> Color32 { pk(0x1B2127, 0x0C0F12) }

/// bar / panel gradients (kept almost flat on purpose)
pub fn bar_top() -> Color32 { SIDE() }
pub fn bar_bot() -> Color32 { SIDE() }
pub fn side_top() -> Color32 { SIDE() }
pub fn side_bot() -> Color32 { SIDE() }

pub const RED: Color32 = Color32::from_rgb(0xFF, 0x5C, 0x5C);
pub const GREEN: Color32 = Color32::from_rgb(0x3D, 0xDC, 0x97);
pub const AMBER: Color32 = Color32::from_rgb(0xFF, 0xB0, 0x20);
pub const SKY: Color32 = Color32::from_rgb(0x4F, 0xD8, 0xF5);

/// Track colour `i`: the fixed palette, pulled a third of the way towards the accent of an AOS theme so the tracks wear its palette.
pub fn lane_col(i: usize) -> Color32 {
    let base = LANE_COLORS[i % LANE_COLORS.len()];
    // PC: tracks and clips take the colours of the chosen palette: hues around its accent, a grey palette gives
    // quiet greyed colours
    if landscape_ocean() {
        let light = ocean_light();
        let accent = palette_accents(album_palette() as usize, light)[0];
        let (h, s, _) = hsv(accent);
        if s < 0.15 {
            return lerp_rgb(base, Color32::from_gray(if light { 120 } else { 170 }), 0.62);
        }
        const TURN: [f32; 10] = [0.0, 32.0, -32.0, 64.0, -64.0, 16.0, -16.0, 96.0, -96.0, 48.0];
        let hue = (h + TURN[i % TURN.len()]).rem_euclid(360.0);
        let (sat, val) = if light { (0.62, 0.72) } else { (0.55, 0.92) };
        return from_hsv(hue, sat, val);
    }
    match aos() {
        Some(t) => lerp_rgb(base, rgb(if is_dark() { t.accent_dark } else { t.accent_light }), if landscape_ocean() { 0.08 } else { 0.33 }),
        None => base,
    }
}

pub const LANE_COLORS: [Color32; 10] = [
    Color32::from_rgb(0xFF, 0x6B, 0x6B),
    Color32::from_rgb(0xFF, 0xA9, 0x4D),
    Color32::from_rgb(0xFF, 0x7A, 0xB6),
    Color32::from_rgb(0x4F, 0xC3, 0xF7),
    Color32::from_rgb(0xA3, 0xE0, 0x4F),
    Color32::from_rgb(0x3D, 0xDC, 0x97),
    Color32::from_rgb(0xFF, 0x8A, 0x5C),
    Color32::from_rgb(0x9A, 0x8C, 0xFF),
    Color32::from_rgb(0xFF, 0xD4, 0x3B),
    Color32::from_rgb(0x8F, 0xA3, 0xB5),
];

// ------------------------------------------------------------------ applying it to egui

pub fn apply(ctx: &Context) {
    load_prefs();
    // Segoe UI for text and Consolas for numbers, read from the system font folder; egui's built-ins stay as fallback
    let mut fonts = FontDefinitions::default();
    for (key, path, fam) in [("ui", r"C:\Windows\Fonts\segoeui.ttf", FontFamily::Proportional), ("mono", r"C:\Windows\Fonts\consola.ttf", FontFamily::Monospace)] {
        if let Ok(bytes) = std::fs::read(path) {
            fonts.font_data.insert(key.into(), FontData::from_owned(bytes));
            fonts.families.entry(fam).or_default().insert(0, key.into());
        }
    }
    // title face: Georgia italic-style accent like the AOS app titles (falls back to the proportional face)
    let serif = std::fs::read(r"C:\Windows\Fonts\georgiai.ttf").ok();
    let mut chain = vec![];
    if let Some(b) = serif {
        fonts.font_data.insert("serif".into(), FontData::from_owned(b));
        chain.push("serif".to_string());
    }
    chain.extend(fonts.families.get(&FontFamily::Proportional).cloned().unwrap_or_default());
    fonts.families.insert(FontFamily::Name("serif".into()), chain);
    ctx.set_fonts(fonts);
    apply_visuals(ctx);
}

pub fn paint_glass_background(ctx: &Context) {
    let rect = ctx.screen_rect();
    let base = BG();
    let accent = TEAL();
    let violet = if is_dark() { Color32::from_rgb(90, 62, 155) } else { Color32::from_rgb(165, 144, 225) };
    let mut mesh = egui::Mesh::default();
    mesh.colored_vertex(rect.left_top(), lerp_rgb(base, accent, if is_dark() { 0.23 } else { 0.18 }));
    mesh.colored_vertex(rect.right_top(), lerp_rgb(base, violet, 0.37));
    mesh.colored_vertex(rect.right_bottom(), lerp_rgb(base, accent, if is_dark() { 0.10 } else { 0.12 }));
    mesh.colored_vertex(rect.left_bottom(), base);
    mesh.add_triangle(0, 1, 2);
    mesh.add_triangle(0, 2, 3);
    ctx.layer_painter(egui::LayerId::background()).add(egui::Shape::mesh(mesh));
}

pub fn glass_frame() -> egui::Frame {
    let surface = SIDE();
    let line = if is_dark() {
        Color32::from_white_alpha(50)
    } else if mobile_day() {
        border()
    } else {
        Color32::from_white_alpha(170)
    };
    egui::Frame::none()
        .fill(Color32::from_rgba_unmultiplied(surface.r(), surface.g(), surface.b(), 192))
        .stroke(Stroke::new(1.0, line))
        .rounding(12.0)
}

pub fn apply_visuals(ctx: &Context) {
    apply_scale(ctx);
    let dark = is_dark();
    let mut v = if dark { egui::Visuals::dark() } else { egui::Visuals::light() };
    v.panel_fill = BG();
    // windows and menus stay opaque: glass over other windows would show their content through
    v.window_fill = PANEL2();
    v.window_stroke = Stroke::new(border_w(), border());
    v.window_rounding = Rounding::same(card() + 2.0);
    v.menu_rounding = Rounding::same(corner() + 2.0);
    v.extreme_bg_color = aos_tok(-0.65, -0.12).unwrap_or_else(|| surface(0xACB9BF, 0xDCE3E9, 0x0F1316));
    v.faint_bg_color = PANEL3().linear_multiply(0.5);
    v.override_text_color = Some(TEXT());
    v.selection.bg_fill = if dark { TEAL() } else { lerp_rgb(TEAL(), Color32::BLACK, 0.12) };
    v.selection.stroke = Stroke::new(1.0, Color32::WHITE);
    v.hyperlink_color = TEAL();
    v.slider_trailing_fill = true;
    let shadow = |blur: f32, alpha: u8| egui::epaint::Shadow { offset: egui::vec2(0.0, 6.0), blur, spread: 0.0, color: Color32::from_black_alpha(alpha) };
    v.popup_shadow = shadow(10.0, if dark { 150 } else { 40 });
    v.window_shadow = shadow(16.0, if dark { 170 } else { 50 });

    let w = &mut v.widgets;
    for x in [&mut w.noninteractive, &mut w.inactive, &mut w.hovered, &mut w.active, &mut w.open] {
        x.rounding = Rounding::same(corner());
        x.expansion = 0.0;
    }
    w.noninteractive.bg_fill = SIDE();
    w.noninteractive.weak_bg_fill = SIDE();
    w.noninteractive.bg_stroke = Stroke::new(1.0, border());
    w.noninteractive.fg_stroke = Stroke::new(1.0, DIM());
    w.inactive.bg_fill = PANEL3();
    w.inactive.weak_bg_fill = PANEL3();
    w.inactive.bg_stroke = Stroke::new(1.0, border());
    w.inactive.fg_stroke = Stroke::new(1.0, TEXT());
    // hover picks up a hint of the accent, so the whole program glows slightly in its colour
    let hov = lerp_rgb(PANEL3(), TEAL(), if dark { 0.16 } else { 0.10 });
    w.hovered.bg_fill = hov;
    w.hovered.weak_bg_fill = hov;
    w.hovered.bg_stroke = Stroke::new(1.0, TEAL());
    w.hovered.fg_stroke = Stroke::new(1.0, TEXT());
    w.active.bg_fill = lerp_rgb(TEAL(), Color32::BLACK, if dark { 0.18 } else { 0.10 });
    w.active.weak_bg_fill = w.active.bg_fill;
    w.active.bg_stroke = Stroke::new(1.0, TEAL());
    // `strong()` text uses this colour: it has to stay readable on every surface
    w.active.fg_stroke = Stroke::new(1.0, TEXT());
    w.open.bg_fill = PANEL3();
    w.open.weak_bg_fill = PANEL3();
    w.open.bg_stroke = Stroke::new(1.0, border());
    if landscape_ocean() {
        // the same colours as the album panels: menus, tooltips, lists and windows take this style, not the panels' own
        v.window_fill = SIDE();
        v.extreme_bg_color = INSET();
        v.selection.bg_fill = PANEL3();
        v.selection.stroke = Stroke::new(1.0, TEAL());
        for (widget, fill) in [
            (&mut v.widgets.inactive, PANEL2()),
            (&mut v.widgets.hovered, ocean(0x1F384B, 0xA2B4BE)),
            (&mut v.widgets.active, PANEL3()),
            (&mut v.widgets.open, PANEL3()),
        ] {
            widget.bg_fill = fill;
            widget.weak_bg_fill = fill;
            // flat, like every other control of the album
            widget.bg_stroke = Stroke::NONE;
            widget.fg_stroke = Stroke::new(1.5, TEXT());
            widget.rounding = Rounding::same(super::rr(10.0));
        }
        v.menu_rounding = Rounding::same(super::rr(10.0));
        v.window_rounding = Rounding::same(super::rr(14.0));
    }
    ctx.set_visuals(v);

    let mut s = (*ctx.style()).clone();
    // solid scroll bars that take their own lane: they never float over (or flicker against) the content
    s.spacing.scroll = egui::style::ScrollStyle { bar_width: 9.0, handle_min_length: 28.0, ..egui::style::ScrollStyle::solid() };
    s.animation_time = 0.12; // hover / open / close transitions of the standard widgets
    s.spacing.item_spacing = egui::vec2(8.0, 6.0);
    s.spacing.button_padding = egui::vec2(14.0, 6.0);
    s.spacing.interact_size.y = 32.0;
    s.spacing.menu_margin = egui::Margin::same(10.0);
    s.spacing.window_margin = egui::Margin::same(14.0);
    s.text_styles.insert(TextStyle::Body, FontId::proportional(14.5));
    s.text_styles.insert(TextStyle::Button, FontId::proportional(14.5));
    s.text_styles.insert(TextStyle::Small, FontId::proportional(12.0));
    s.text_styles.insert(TextStyle::Heading, FontId::proportional(if landscape_ocean() { 16.0 } else { 21.0 }));
    s.text_styles.insert(TextStyle::Monospace, FontId::monospace(12.5));
    ctx.set_style(s);
}

fn lerp_rgb(a: Color32, b: Color32, t: f32) -> Color32 {
    let m = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).round() as u8;
    Color32::from_rgb(m(a.r(), b.r()), m(a.g(), b.g()), m(a.b(), b.b()))
}

/// Solid control surface: a flat fill with a crisp darker edge (no gradients, no transparency).
pub fn gloss(p: &egui::Painter, r: egui::Rect, rounding: f32, fill: Color32) {
    p.rect_filled(r, rounding, fill);
    p.rect_stroke(r, rounding, Stroke::new(1.0, lerp_rgb(fill, Color32::BLACK, if is_dark() { 0.45 } else { 0.22 })));
}

/// Opaque surface tint: preserves text contrast in both appearances.
pub fn tint(base: Color32, accent: Color32, amount: f32) -> Color32 {
    lerp_rgb(base, accent, amount.clamp(0.0, 1.0))
}

/// A bordered surface: the default container for cards and grouped controls.
pub fn bevel_frame() -> egui::Frame {
    egui::Frame::none().fill(PANEL2()).rounding(Rounding::same(card())).stroke(Stroke::new(border_w(), border())).inner_margin(16.0)
}

/// Theme chooser: the classic look and the 44 AOS launcher themes by group. Applies the choice at once.
pub fn theme_picker(ui: &mut egui::Ui) {
    let ctx = ui.ctx().clone();
    ui.label(egui::RichText::new("Theme").small().color(DIM()));
    if ui.selectable_label(theme_index() == 0, "AOS Default - Night / Day").clicked() {
        set_theme(0);
        apply_visuals(&ctx);
    }
    egui::ScrollArea::vertical().id_salt("aos_theme_scroll").max_height(260.0).auto_shrink([false, true]).show(ui, |ui| {
        for (g, group) in GROUPS.iter().enumerate() {
            ui.label(egui::RichText::new(*group).small().strong().color(DIM()));
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = egui::vec2(4.0, 4.0);
                for (i, t) in AOS_THEMES.iter().enumerate().filter(|(_, t)| t.group as usize == g) {
                    let on = theme_index() as usize == i + 1;
                    let (r, resp) = ui.allocate_exact_size(egui::vec2(104.0, 24.0), egui::Sense::click());
                    let p = ui.painter();
                    p.rect_filled(r, corner(), if on { tint(PANEL2(), TEAL(), 0.3) } else if resp.hovered() { PANEL3() } else { PANEL2() });
                    p.rect_stroke(r, corner(), Stroke::new(border_w(), if on { TEAL() } else { border() }));
                    p.circle_filled(r.left_center() + egui::vec2(12.0, 0.0), 6.0, rgb(if is_dark() { t.accent_dark } else { t.accent_light }));
                    p.text(r.left_center() + egui::vec2(24.0, 0.0), egui::Align2::LEFT_CENTER, t.name, FontId::proportional(11.5), TEXT());
                    if resp.clicked() {
                        set_theme(i as u8 + 1);
                        apply_visuals(&ctx);
                    }
                }
            });
        }
    });
}
