//! The theme gallery of the settings, made like the AOS launcher's: tabs of theme families, a grid of preview cards
//! (the theme's scene with a small playlist on it), a «✓ Выбрана» badge, a star for favourites.

use super::*;
use crate::ui::theme;

/// Favourite palettes, kept next to the program like theme.txt.
const FAVS: &str = "theme_favs.txt";

fn favourites() -> Vec<u8> {
    std::fs::read_to_string(FAVS).unwrap_or_default().split(',').filter_map(|n| n.trim().parse().ok()).collect()
}

fn toggle_favourite(n: u8) {
    let mut favs = favourites();
    if let Some(at) = favs.iter().position(|&f| f == n) { favs.remove(at); } else { favs.push(n); }
    let _ = std::fs::write(FAVS, favs.iter().map(u8::to_string).collect::<Vec<_>>().join(","));
}

/// The tabs, as in AOS (Featured, Nature, Neon, Soft, Minimal, Favourites, All).
// «Энергия» has its own tab: under «Неон» its fire themes looked like a wrong filter
const TABS: [&str; 8] = ["Подборка", "Природа", "Неон", "Энергия", "Мягкие", "Минимал", "Избранное", "Все"];
/// AOS's popular themes (its Top tab).
const TOP: [&str; 10] = ["ocean", "forestowl", "aurora", "neon", "synth", "sakura", "space", "inferno", "meadow", "x_blocks"];

fn family_label(family: &str) -> &'static str {
    match family {
        "own" => "Winteria",
        "grey" => "Серая",
        "nature" => "Природа",
        "calm" => "Спокойная",
        "dreamy" => "Мягкая",
        "cyber" => "Неон",
        "energy" => "Энергия",
        "minimal" => "Минимал",
        _ => "Классика",
    }
}

fn in_tab(tab: usize, n: u8, chosen: u8, favs: &[u8]) -> bool {
    let family = theme::palette_family(n);
    let id = theme::palette_id(n);
    match tab {
        0 => n == chosen || family == "own" || TOP.contains(&id),
        1 => matches!(family, "nature" | "calm") || ["ocean", "blue", "sunrise", "lagoon"].contains(&id),
        2 => family == "cyber",
        3 => family == "energy",
        4 => family == "dreamy",
        5 => matches!(family, "minimal" | "grey"),
        6 => favs.contains(&n),
        _ => true,
    }
}

/// A rectangle filled with a vertical gradient (egui has no gradient fill: a mesh with coloured corners).
fn gradient(p: &egui::Painter, r: Rect, top: Color32, bottom: Color32) {
    let mut mesh = egui::epaint::Mesh::default();
    mesh.colored_vertex(r.left_top(), top);
    mesh.colored_vertex(r.right_top(), top);
    mesh.colored_vertex(r.right_bottom(), bottom);
    mesh.colored_vertex(r.left_bottom(), bottom);
    mesh.add_triangle(0, 1, 2);
    mesh.add_triangle(0, 2, 3);
    p.add(Shape::mesh(mesh));
}

/// A soft round glow: rings of a faint colour, more of them towards the middle.
fn glow(p: &egui::Painter, centre: Pos2, radius: f32, color: Color32, strength: f32) {
    for k in 0..10 {
        let t = 1.0 - k as f32 / 10.0;
        p.circle_filled(centre, radius * t, color.gamma_multiply(strength * 0.11));
    }
}

/// The card of palette `n`: its scene, a small playlist in its colours, the badge, the star and the name.
/// Returns (picked, starred).
fn card(ui: &mut Ui, rect: Rect, n: u8, chosen: bool, fav: bool, light: bool) -> (bool, bool) {
    let id = egui::Id::new(("theme_card", n));
    let hit = ui.interact(rect, id, Sense::click());
    let p = ui.painter_at(rect.expand(2.0));
    let [top, bottom, shine] = theme::palette_scene(n, light);
    let accent = theme::palette_accent(n, light);
    let round = 12.0;
    // the scene: gradient, two glows (as AOS paints a theme without its own picture), the accent's glow up right
    let inner = rect.shrink(1.0);
    {
        let clip = p.with_clip_rect(inner);
        gradient(&clip, inner, top, bottom);
        glow(&clip, inner.lerp_inside(vec2(0.2, 0.25)), inner.width() * 0.75, shine, 1.0);
        glow(&clip, inner.lerp_inside(vec2(0.85, 0.8)), inner.width() * 0.7, shine, 0.8);
        glow(&clip, inner.lerp_inside(vec2(0.8, 0.3)), inner.width() * 0.6, accent, 0.45);
        // darker towards the bottom, so the name reads
        gradient(&clip, Rect::from_min_max(pos2(inner.left(), inner.center().y), inner.max), Color32::TRANSPARENT,
            Color32::from_black_alpha(if light { 40 } else { 110 }));
    }
    // round corners: the outside of the rounded card painted over with the panel colour
    p.rect_stroke(rect.expand(3.0), round + 3.0, Stroke::new(7.0, bar_fill()));
    let ink_on = if light { Color32::from_rgb(20, 28, 36) } else { Color32::WHITE };
    let soft = ink_on.gamma_multiply(0.75);
    // a small playlist: four lanes of clips in colours turned from the accent, and the playhead
    let area = Rect::from_min_max(rect.min + vec2(14.0, 40.0), pos2(rect.right() - 14.0, rect.bottom() - 52.0));
    if area.height() > 20.0 {
        let (h, s, v) = {
            let [r, g, b, _] = accent.to_array();
            let (r, g, b) = (r as f32 / 255.0, g as f32 / 255.0, b as f32 / 255.0);
            let (max, min) = (r.max(g).max(b), r.min(g).min(b));
            let d = max - min;
            let h = if d < 1e-4 { 0.0 } else if max == r { ((g - b) / d).rem_euclid(6.0) * 60.0 } else if max == g { ((b - r) / d + 2.0) * 60.0 } else { ((r - g) / d + 4.0) * 60.0 };
            (h, if max > 0.0 { d / max } else { 0.0 }, max)
        };
        let lanes = 4;
        let lane_h = area.height() / lanes as f32;
        const TURN: [f32; 4] = [0.0, 32.0, -32.0, 64.0];
        const CLIPS: [&[(f32, f32)]; 4] = [&[(0.0, 0.45), (0.55, 1.0)], &[(0.15, 0.7)], &[(0.0, 0.3), (0.4, 0.62), (0.7, 0.95)], &[(0.3, 1.0)]];
        for lane in 0..lanes {
            let color = theme::from_hsv((h + TURN[lane]).rem_euclid(360.0), s.max(0.25) * 0.85, v.max(0.6));
            let y = area.top() + lane as f32 * lane_h;
            for &(a, b) in CLIPS[lane] {
                let clip = Rect::from_min_max(pos2(area.left() + area.width() * a, y + 2.0), pos2(area.left() + area.width() * b, y + lane_h - 2.0));
                p.rect_filled(clip, 3.0, color.gamma_multiply(0.85));
            }
        }
        let x = area.left() + area.width() * 0.38;
        p.line_segment([pos2(x, area.top() - 3.0), pos2(x, area.bottom() + 3.0)], Stroke::new(1.5, ink_on));
    }
    // the badge: «✓ Выбрана» on the chosen one, the family on the others
    let label = if chosen { "✓ Выбрана".to_owned() } else { family_label(theme::palette_family(n)).to_owned() };
    let font = FontId::proportional(fs(10.5));
    let galley = p.layout_no_wrap(label, font, if chosen { theme::DARK_INK() } else { Color32::WHITE });
    let badge = Rect::from_min_size(rect.min + vec2(10.0, 10.0), galley.size() + vec2(14.0, 8.0));
    p.rect_filled(badge, 8.0, if chosen { accent } else { Color32::from_black_alpha(100) });
    p.galley(badge.min + vec2(7.0, 4.0), galley, Color32::WHITE);
    // the star: a favourite
    let star = Rect::from_center_size(pos2(rect.right() - 20.0, rect.top() + 20.0), vec2(28.0, 28.0));
    let star_hit = ui.interact(star, id.with("star"), Sense::click()).on_hover_text(if fav { "Убрать из избранного" } else { "В избранное" });
    p.text(star.center(), Align2::CENTER_CENTER, if fav { "★" } else { "☆" }, FontId::proportional(fs(19.0)),
        if fav { Color32::from_rgb(255, 200, 60) } else if star_hit.hovered() { ink_on } else { soft });
    // the name and the line under it
    let name_rect = Rect::from_min_max(pos2(rect.left() + 12.0, rect.bottom() - 46.0), pos2(rect.right() - 10.0, rect.bottom() - 24.0));
    fit_label(&p, name_rect, name_rect.center().y, theme::palette_name(n), ink_on, fs(15.0));
    p.text(pos2(rect.left() + 12.0, rect.bottom() - 13.0), Align2::LEFT_CENTER, if light { "День · светлая тема" } else { "Ночь · тёмная тема" },
        FontId::proportional(fs(10.0)), soft);
    // the frame: the accent around the chosen card, a thin line around the others
    let edge = if chosen { Stroke::new(2.5, accent) } else if hit.hovered() { Stroke::new(1.5, ink_on.gamma_multiply(0.6)) } else { Stroke::new(1.0, theme::MID().gamma_multiply(0.6)) };
    p.rect_stroke(rect, round, edge);
    (hit.clicked() && !star_hit.hovered(), star_hit.clicked())
}

impl WinteriaApp {
    /// The theme part of the settings: the look (dark or light), the AOS-like gallery of palettes.
    pub(in crate::ui) fn album_theme_gallery(&mut self, ui: &mut Ui) {
        let light = theme::ocean_light();
        ui.label(RichText::new("Темы").size(fs(20.0)).strong().color(ink()));
        ui.label(RichText::new("Цвета и атмосфера для дня и ночи").size(fs(12.0)).color(muted()));
        ui.add_space(4.0);
        // day or night, as in AOS: Auto follows Windows; one theme for both, the day look is the same theme lighter
        let wide = ui.available_width() - 12.0;
        let auto = theme::day_auto();
        ui.horizontal(|ui| {
            let cell = vec2((wide - 16.0) / 3.0, 32.0);
            if ui.add_sized(cell, state_button("◐ Авто", auto)).on_hover_text("Как в Windows: светлая или тёмная тема приложений").clicked() {
                theme::set_day_auto(true);
                if let Some(day) = theme::windows_light() { theme::switch_day(ui.ctx(), day); }
            }
            for (value, label) in [(false, "🌙 Ночь"), (true, "☀ День")] {
                if ui.add_sized(cell, state_button(label, !auto && light == value)).clicked() {
                    theme::set_day_auto(false);
                    theme::switch_day(ui.ctx(), value);
                }
            }
        });
        let mut live = crate::ui::scene_fx::live_on();
        if ui.checkbox(&mut live, "Живая сцена").on_hover_text("Звёзды, волны, искры, снег — как живые обои AOS").changed() {
            crate::ui::scene_fx::set_live(live);
        }
        let mut scene = theme::playlist_scene_on();
        if ui.checkbox(&mut scene, "Сцена темы за плейлистом").on_hover_text("Фон темы, как обои в AOS, виден за дорожками").changed() {
            theme::set_playlist_scene(scene);
        }
        ui.add_space(4.0);
        let tab_id = egui::Id::new("theme_gallery_tab");
        let mut tab = ui.data(|d| d.get_temp::<usize>(tab_id)).unwrap_or(0);
        egui::ScrollArea::horizontal().id_salt("theme_tabs").scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden).show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                for (i, name) in TABS.iter().enumerate() {
                    if ui.add(state_button(*name, tab == i).min_size(vec2(0.0, 30.0)).rounding(15.0)).clicked() { tab = i; }
                }
            });
        });
        ui.data_mut(|d| d.insert_temp(tab_id, tab));
        ui.add_space(6.0);
        let chosen = theme::album_palette();
        let favs = favourites();
        let shown: Vec<u8> = (0..theme::palette_count()).filter(|&n| in_tab(tab, n, chosen, &favs)).collect();
        if shown.is_empty() {
            ui.label(RichText::new(if tab == 6 { "Нажми ☆ на карточке темы, и она будет здесь" } else { "Здесь пока пусто" }).color(muted()));
            return;
        }
        let gap = 10.0;
        let card_w = ((wide - gap) / 2.0).max(120.0);
        let card_h = (card_w * 0.95).clamp(150.0, 230.0);
        let mut pick = None;
        let mut star = None;
        for pair in shown.chunks(2) {
            let (row, _) = ui.allocate_exact_size(vec2(wide, card_h), Sense::hover());
            for (k, &n) in pair.iter().enumerate() {
                let rect = Rect::from_min_size(pos2(row.left() + k as f32 * (card_w + gap), row.top()), vec2(card_w, card_h));
                if !ui.is_rect_visible(rect) { continue; }
                let (picked, starred) = card(ui, rect, n, n == chosen, favs.contains(&n), light);
                if picked { pick = Some(n); }
                if starred { star = Some(n); }
            }
            ui.add_space(gap - ui.spacing().item_spacing.y);
        }
        if let Some(n) = star { toggle_favourite(n); }
        if let Some(n) = pick {
            theme::set_album_palette(n);
            theme::apply_visuals(ui.ctx());
        }
    }
}
