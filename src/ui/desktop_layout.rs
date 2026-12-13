use super::*;

/// Only the album layout is offered for now: the vertical and the classic one are hidden, not removed.
/// Set this to `false` to bring the switch back. `VINTERIA_LAYOUT` still opens any of them for checks.
pub(super) const ONLY_ALBUM: bool = true;

#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub(super) enum DesktopLayout {
    #[default]
    Portrait,
    Landscape,
    Classic,
}

impl DesktopLayout {
    fn parse(value: &str) -> Self {
        match value.trim() {
            "landscape" => Self::Landscape,
            "classic" => Self::Classic,
            _ => Self::Portrait,
        }
    }

    pub(super) fn load() -> Self {
        let value = std::env::var("VINTERIA_LAYOUT").ok()
            .or_else(|| std::env::var_os("SYNTHESIA_MOBILE").map(|_| "portrait".to_owned()))
            .or_else(|| if ONLY_ALBUM && cfg!(not(any(target_os = "android", target_arch = "wasm32"))) { Some("landscape".to_owned()) }
                else { std::fs::read_to_string("desktop_layout.txt").ok() });
        value.as_deref().map(Self::parse).unwrap_or_default()
    }

    fn save(self) {
        let value = match self {
            Self::Portrait => "portrait",
            Self::Landscape => "landscape",
            Self::Classic => "classic",
        };
        let _ = std::fs::write("desktop_layout.txt", value);
    }
}

impl VinteriaApp {
    pub(super) fn desktop_layout_bar(&mut self, ctx: &egui::Context) {
        let before = self.desktop_layout;
        if self.desktop_layout != DesktopLayout::Landscape {
        egui::TopBottomPanel::top("desktop_layout_switch").show_separator_line(false)
            .frame(egui::Frame::none().fill(SIDE()).inner_margin(egui::Margin::symmetric(12.0, 6.0)))
            .show(ctx, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.label(RichText::new("WINTERIA").strong().color(TEAL()));
                    ui.separator();
                    ui.selectable_value(&mut self.desktop_layout, DesktopLayout::Portrait, "Вертикальный");
                    ui.selectable_value(&mut self.desktop_layout, DesktopLayout::Landscape, "Альбомный");
                    ui.selectable_value(&mut self.desktop_layout, DesktopLayout::Classic, "Классический");
                    ui.separator();
                    ui.menu_button("Проект", |ui| {
                        if ui.button("Открыть…  Ctrl+O").clicked() { self.open_project(); ui.close_menu(); }
                        if ui.button("Сохранить  Ctrl+S").clicked() { self.save_project(false); ui.close_menu(); }
                        if ui.button("Экспорт WAV  Ctrl+E").clicked() { self.export.open = true; ui.close_menu(); }
                        if ui.button("Аудиоустройство").clicked() { self.show_audio = true; ui.close_menu(); }
                    });
                    ui.label(RichText::new(format!("{}{}", self.project.name, if self.dirty() { " *" } else { "" })).color(DIM()));
                });
            });
        }
        self.desktop_layout_changed(ctx, before);
        // The shared workspace uses an explicit orientation on PC, even when
        theme::set_landscape_ocean(self.desktop_layout == DesktopLayout::Landscape);
        // the window's aspect ratio disagrees with the selected mode.
        ctx.data_mut(|d| d.insert_temp(
            egui::Id::new("desktop_workspace_portrait"),
            self.desktop_layout == DesktopLayout::Portrait,
        ));
        if theme::landscape_ocean() { let (fill, text, edge) = theme::title_bar(); crate::paint_title_bar(fill, text, edge); }
        let native_window = self.desktop_layout != DesktopLayout::Classic;
        let id = egui::Id::new("desktop_window_layout");
        if ctx.data(|d| d.get_temp::<DesktopLayout>(id)) != Some(self.desktop_layout) {
            ctx.send_viewport_cmd(egui::ViewportCommand::Decorations(native_window));
            ctx.send_viewport_cmd(egui::ViewportCommand::MinInnerSize(if self.desktop_layout == DesktopLayout::Portrait {
                vec2(420.0, 560.0)
            } else if self.desktop_layout == DesktopLayout::Landscape {
                vec2(960.0, 560.0)
            } else {
                vec2(1100.0, 720.0)
            }));
            ctx.data_mut(|d| d.insert_temp(id, self.desktop_layout));
            // a check window opens without the splash card, so nothing else gives it its size back after the title bar appears
            if std::env::var("SYNTHESIA_SIZE").is_ok() {
                ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(ctx.screen_rect().size()));
                // and `VINTERIA_OPEN` shows one screen of the album in it
                match std::env::var("VINTERIA_OPEN").as_deref() {
                    Ok("home") => { self.tab = Tab::Idle; self.m_tab = 0; }
                    Ok("clip") => if let Some(index) = self.project.arrangement.clips.iter().rposition(|clip| clip.audio) { self.m_open_playlist_clip(ctx, index) },
                    Ok("pitch") => if let Some(index) = self.project.arrangement.clips.iter().rposition(|clip| clip.audio) {
                        self.project.set_clip_pitch(index, -5);
                        self.m_open_playlist_clip(ctx, index);
                    },
                    Ok("keep") => if let Some(index) = self.project.arrangement.clips.iter().rposition(|clip| clip.audio) {
                        self.project.set_clip_keep(index, true);
                        self.project.set_clip_pitch(index, -5);
                        self.m_open_playlist_clip(ctx, index);
                    },
                    Ok("sound") => self.show_audio = true,
                    Ok("synth") => ctx.data_mut(|d| d.insert_temp(egui::Id::new(super::devices_ui::INSTRUMENT_EDITOR), 0usize)),
                    _ => {}
                }
            }
            // the start-up style was made before the album palette was switched on
            apply_visuals(ctx);
        }
    }

    pub(super) fn desktop_layout_changed(&mut self, ctx: &egui::Context, before: DesktopLayout) {
        if self.desktop_layout != before {
            self.desktop_layout.save();
            if before == DesktopLayout::Classic {
                self.m_tab = 1;
                let active = if self.dock_open { self.dock } else { self.main };
                self.m_sec = match active {
                    Tab::PianoRoll => 2,
                    Tab::Sequencer => 1,
                    Tab::Mixer => 4,
                    _ => 0,
                };
            } else if self.desktop_layout == DesktopLayout::Classic {
                self.hub_open = false;
                // the Hand tool belongs to the album playlist
                if self.arr.tool > 1 { self.arr.tool = 0; }
                self.tab = match self.m_sec {
                    1 => Tab::Sequencer,
                    2 => Tab::PianoRoll,
                    4 => Tab::Mixer,
                    _ => Tab::Arrangement,
                };
                theme::set_mobile_accent(None);
                apply_visuals(ctx);
            }
            ctx.request_repaint();
        }
    }

    pub(super) fn mobile_keyboard_view(&mut self) {
        let section = match self.tab {
            Tab::Arrangement => Some(0),
            Tab::Sequencer => Some(1),
            Tab::PianoRoll => Some(2),
            Tab::Mixer => Some(4),
            _ => None,
        };
        if let Some(section) = section {
            self.m_tab = 1;
            self.m_sec = section;
        }
        self.tab = Tab::Idle;
    }
}

#[cfg(test)]
mod tests {
    use super::DesktopLayout;

    #[test]
    fn portrait_is_default_and_saved_landscape_is_restored() {
        assert_eq!(DesktopLayout::default(), DesktopLayout::Portrait);
        assert_eq!(DesktopLayout::parse("landscape\n"), DesktopLayout::Landscape);
        assert_eq!(DesktopLayout::parse("portrait"), DesktopLayout::Portrait);
        assert_eq!(DesktopLayout::parse("classic\n"), DesktopLayout::Classic);
        assert_eq!(DesktopLayout::parse("old-or-corrupt"), DesktopLayout::Portrait);
    }
}
